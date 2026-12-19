//! Onda's side of the contract `org.koema.Onda.Exclusive`, made up: a player on a private bus, on a
//! thread of its own, so it answers whatever the test thread is busy with.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use glib::{Variant, variant::ToVariant};

/// The bus name Onda's connection owns.
pub const NAME: &str = "org.mpris.MediaPlayer2.koema-onda";
const PATH: &str = "/org/koema/Onda";
const INTERFACE: &str = "org.koema.Onda.Exclusive";
const XML: &str = r#"<node><interface name="org.koema.Onda.Exclusive">
  <method name="VolumeUp"/>
  <method name="VolumeDown"/>
  <property name="Holding" type="b" access="read"/>
  <property name="Device" type="s" access="read"/>
  <property name="HasVolume" type="b" access="read"/>
  <property name="Volume" type="d" access="read"/>
</interface></node>"#;

#[derive(Clone)]
pub struct State {
    pub holding: bool,
    pub device: String,
    pub has_volume: bool,
    pub volume: f64,
    /// An error the steps answer with, whatever the properties say.
    pub refuse: Option<&'static str>,
}

pub fn holding(device: &str, volume: Option<f64>) -> State {
    State {
        holding: true,
        device: device.to_owned(),
        has_volume: volume.is_some(),
        volume: volume.unwrap_or(0.0),
        refuse: None,
    }
}

fn all(state: &State) -> Variant {
    let all = glib::VariantDict::new(None);
    all.insert_value("Holding", &state.holding.to_variant());
    all.insert_value("Device", &state.device.to_variant());
    all.insert_value("HasVolume", &state.has_volume.to_variant());
    all.insert_value("Volume", &state.volume.to_variant());
    all.end()
}

/// Onda's side of the contract, made up: on a thread of its own, so it answers whatever the test
/// thread is busy with.
pub struct FakeOnda {
    connection: gio::DBusConnection,
    state: Arc<Mutex<State>>,
    hung: Arc<AtomicBool>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl FakeOnda {
    pub fn start(address: &str, state: State) -> Self {
        let state = Arc::new(Mutex::new(state));
        let hung = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (sent, connection) = mpsc::channel();
        let address = address.to_owned();
        let (state_, hung_, calls_) = (state.clone(), hung.clone(), calls.clone());
        std::thread::spawn(move || {
            let context = glib::MainContext::new();
            context
                .with_thread_default(|| {
                    let connection = gio::DBusConnection::for_address_sync(
                        &address,
                        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                        None,
                        None::<&gio::Cancellable>,
                    )
                    .unwrap();
                    register(&connection, state_, calls_);
                    let owned = connection
                        .call_sync(
                            Some("org.freedesktop.DBus"),
                            "/org/freedesktop/DBus",
                            "org.freedesktop.DBus",
                            "RequestName",
                            Some(&(NAME, 4u32).to_variant()),
                            None,
                            gio::DBusCallFlags::NONE,
                            1000,
                            None::<&gio::Cancellable>,
                        )
                        .unwrap();
                    assert_eq!(owned.get::<(u32,)>(), Some((1,)), "the name was free");
                    sent.send(connection.clone()).unwrap();
                    while !connection.is_closed() {
                        if !hung_.load(Ordering::SeqCst) {
                            while context.iteration(false) {}
                        }
                        std::thread::sleep(Duration::from_millis(2));
                    }
                })
                .unwrap();
        });
        Self {
            connection: connection.recv().unwrap(),
            state,
            hung,
            calls,
        }
    }

    /// It changes and says so, as Onda does.
    pub fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap());
        emit(&self.connection, &self.state.lock().unwrap());
    }

    /// It was not held to a thing it said: the properties change and nothing is signalled.
    pub fn set_silently(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap());
    }

    pub fn volume(&self) -> f64 {
        self.state.lock().unwrap().volume
    }

    pub fn hang(&self, hung: bool) {
        self.hung.store(hung, Ordering::SeqCst);
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    pub fn quit(&self) {
        self.connection.close_sync(None::<&gio::Cancellable>).unwrap();
    }
}

fn emit(connection: &gio::DBusConnection, state: &State) {
    connection
        .emit_signal(
            None,
            PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            Some(&Variant::tuple_from_iter([
                INTERFACE.to_variant(),
                all(state),
                Vec::<String>::new().to_variant(),
            ])),
        )
        .unwrap();
}

fn register(connection: &gio::DBusConnection, state: Arc<Mutex<State>>, calls: Arc<Mutex<Vec<String>>>) {
    let info = gio::DBusNodeInfo::for_xml(XML).unwrap().lookup_interface(INTERFACE).unwrap();
    let (on_call, on_get) = (state.clone(), state);
    connection
        .register_object(PATH, &info)
        .method_call(move |connection, _, _, _, method, _, invocation| {
            calls.lock().unwrap().push(method.to_owned());
            let mut state = on_call.lock().unwrap();
            if let Some(error) = state.refuse {
                return invocation.return_dbus_error(error, "refused");
            }
            if !state.holding {
                return invocation.return_dbus_error("org.koema.Onda.Error.NotHolding", "not holding");
            }
            if !state.has_volume {
                return invocation.return_dbus_error("org.koema.Onda.Error.NoControl", "no control");
            }
            let step = if method == "VolumeUp" { 0.05 } else { -0.05 };
            state.volume = (state.volume + step).clamp(0.0, 1.0);
            emit(&connection, &state);
            invocation.return_value(None);
        })
        .property(move |_, _, _, _, property| {
            let all = all(&on_get.lock().unwrap());
            glib::VariantDict::new(Some(&all))
                .lookup_value(property, None)
                .expect("a property of the XML")
        })
        .build()
        .unwrap();
}

