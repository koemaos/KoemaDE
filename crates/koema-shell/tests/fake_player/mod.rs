//! A fake media player for tests: an MPRIS player on a private bus, on a thread of its own, so
//! that it answers whatever the test thread is busy with (its own main context, or Koema Comp).

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use glib::{Variant, variant::ToVariant};

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

const PLAYER_XML: &str = r#"<node><interface name="org.mpris.MediaPlayer2.Player">
  <method name="Next"/>
  <method name="Previous"/>
  <method name="Pause"/>
  <method name="PlayPause"/>
  <method name="Stop"/>
  <method name="Play"/>
  <property name="PlaybackStatus" type="s" access="read"/>
  <property name="Metadata" type="a{sv}" access="read"/>
  <property name="CanGoNext" type="b" access="read"/>
  <property name="CanGoPrevious" type="b" access="read"/>
  <property name="CanPlay" type="b" access="read"/>
  <property name="CanPause" type="b" access="read"/>
  <property name="CanControl" type="b" access="read"/>
</interface></node>"#;

/// What the player says about itself.
#[derive(Clone)]
pub struct State {
    /// `Playing`, `Paused` or `Stopped`.
    pub status: &'static str,
    pub metadata: HashMap<String, Variant>,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_control: bool,
}

/// A song with `title` by `artists`, which the player can play, pause and skip.
pub fn song(title: &str, artists: &[&str], status: &'static str) -> State {
    let artists: Vec<String> = artists.iter().map(|artist| artist.to_string()).collect();
    State {
        status,
        metadata: HashMap::from([
            ("xesam:title".to_owned(), title.to_variant()),
            ("xesam:artist".to_owned(), artists.to_variant()),
        ]),
        can_go_next: true,
        can_go_previous: true,
        can_play: true,
        can_pause: true,
        can_control: true,
    }
}

/// What a browser keeps on the bus while no page plays: stopped, empty, unable to play.
pub fn idle_browser() -> State {
    State {
        status: "Stopped",
        metadata: HashMap::new(),
        can_go_next: false,
        can_go_previous: false,
        can_play: false,
        can_pause: false,
        can_control: true,
    }
}

pub struct FakePlayer {
    connection: gio::DBusConnection,
    state: Arc<Mutex<State>>,
    /// While set, the player answers nothing.
    hung: Arc<AtomicBool>,
    /// The methods it was called with, in order.
    calls: Arc<Mutex<Vec<String>>>,
}

impl FakePlayer {
    /// The player `name` (`org.mpris.MediaPlayer2.…`) on the bus at `address`, with `state`.
    pub fn start(address: &str, name: &str, state: State) -> Self {
        let state = Arc::new(Mutex::new(state));
        let hung = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (sent, connection) = mpsc::channel();
        let (address, name) = (address.to_owned(), name.to_owned());
        let (state_, hung_, calls_) = (state.clone(), hung.clone(), calls.clone());
        std::thread::spawn(move || {
            let context = glib::MainContext::new();
            context
                .with_thread_default(|| {
                    let connection = connect(&address);
                    register(&connection, state_, calls_);
                    // the object before the name, as a real player has it
                    let owned = connection
                        .call_sync(
                            Some("org.freedesktop.DBus"),
                            "/org/freedesktop/DBus",
                            "org.freedesktop.DBus",
                            "RequestName",
                            Some(&(name.as_str(), 4u32).to_variant()), // DO_NOT_QUEUE
                            None,
                            gio::DBusCallFlags::NONE,
                            1000,
                            None::<&gio::Cancellable>,
                        )
                        .unwrap();
                    assert_eq!(owned.get::<(u32,)>(), Some((1,)), "{name} was free");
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

    /// The player changes and says so, with every property in the signal, as players do.
    pub fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap());
        let changed = properties(&self.state.lock().unwrap());
        self.emit(Variant::tuple_from_iter([
            PLAYER.to_variant(),
            changed,
            Vec::<String>::new().to_variant(),
        ]));
    }

    /// A `PropertiesChanged` that is no such thing: its second argument is a string.
    pub fn emit_malformed(&self) {
        self.emit((PLAYER, "nonsense").to_variant());
    }

    fn emit(&self, body: Variant) {
        self.connection
            .emit_signal(
                None,
                PATH,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                Some(&body),
            )
            .unwrap();
    }

    /// From now on, until told otherwise, it answers nothing; what it is asked waits.
    pub fn hang(&self, hung: bool) {
        self.hung.store(hung, Ordering::SeqCst);
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// The player quits: its connection goes, and its name with it.
    pub fn quit(&self) {
        self.connection.close_sync(None::<&gio::Cancellable>).unwrap();
    }
}

fn connect(address: &str) -> gio::DBusConnection {
    gio::DBusConnection::for_address_sync(
        address,
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        None::<&gio::Cancellable>,
    )
    .unwrap()
}

fn register(connection: &gio::DBusConnection, state: Arc<Mutex<State>>, calls: Arc<Mutex<Vec<String>>>) {
    let info = gio::DBusNodeInfo::for_xml(PLAYER_XML)
        .unwrap()
        .lookup_interface(PLAYER)
        .unwrap();
    connection
        .register_object(PATH, &info)
        .method_call(move |_, _, _, _, method, _, invocation| {
            calls.lock().unwrap().push(method.to_owned());
            invocation.return_value(None);
        })
        .property(move |_, _, _, _, property| {
            let all = properties(&state.lock().unwrap());
            glib::VariantDict::new(Some(&all))
                .lookup_value(property, None)
                .expect("a property of the XML")
        })
        .build()
        .unwrap();
}

/// Every property, as `a{sv}`.
fn properties(state: &State) -> Variant {
    let all = glib::VariantDict::new(None);
    all.insert_value("PlaybackStatus", &state.status.to_variant());
    all.insert_value("Metadata", &state.metadata.to_variant());
    all.insert_value("CanGoNext", &state.can_go_next.to_variant());
    all.insert_value("CanGoPrevious", &state.can_go_previous.to_variant());
    all.insert_value("CanPlay", &state.can_play.to_variant());
    all.insert_value("CanPause", &state.can_pause.to_variant());
    all.insert_value("CanControl", &state.can_control.to_variant());
    all.end()
}
