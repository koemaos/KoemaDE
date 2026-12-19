//! The device a player (Onda) holds in the exclusive mode, followed on the session bus, and the
//! volume steps it is asked for: the interface `org.koema.Onda.Exclusive` on `/org/koema/Onda`,
//! under the name of Onda's MPRIS player.
//!
//! The bus is the caller's: the shell passes its session bus, tests a private one. The properties
//! are read whole when the name appears and again each time the player says they changed; there
//! is no polling. A call has a short timeout and is asynchronous, so a player that does not answer
//! never holds up a key: the caller then goes to the system volume.

use std::{cell::Cell, cell::RefCell, rc::Rc};

use glib::{Variant, VariantDict, variant::ToVariant};

/// The bus name Onda's connection owns: its MPRIS name.
pub const NAME: &str = "org.mpris.MediaPlayer2.koema-onda";
const PATH: &str = "/org/koema/Onda";
const INTERFACE: &str = "org.koema.Onda.Exclusive";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const NOT_HOLDING: &str = "org.koema.Onda.Error.NotHolding";
const NO_CONTROL: &str = "org.koema.Onda.Error.NoControl";
/// How long the player has to answer; a key waits no longer for it.
const TIMEOUT_MS: i32 = 500;

/// The device held, as the player says it.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    /// The device's name, as the player gives it.
    pub device: String,
    /// Its own volume, 0 to 1; none if it has no control the player can move.
    pub volume: Option<f64>,
}

/// What a volume key came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The player moved the device's volume; it is this now.
    Moved(Held),
    /// The device has no control: nothing changed.
    NoControl(Held),
    /// No device held, or the player is gone or did not answer: the system volume it is.
    NotHeld,
}

struct Inner {
    connection: gio::DBusConnection,
    /// What the player says now; none while the name is not there or was not read.
    now: RefCell<Option<Props>>,
    subscription: RefCell<Option<gio::SignalSubscription>>,
    /// The number of the last read: an answer of an older one is dropped.
    reads: Cell<u64>,
}

#[derive(Debug, Clone, Default)]
struct Props {
    holding: bool,
    device: String,
    has_volume: bool,
    volume: f64,
}

impl Props {
    /// From `a{sv}`; a missing or mistyped property is left empty or false.
    fn from(dict: &Variant) -> Self {
        let dict = VariantDict::new(Some(dict));
        Self {
            holding: dict.lookup::<bool>("Holding").ok().flatten().unwrap_or_default(),
            device: dict.lookup::<String>("Device").ok().flatten().unwrap_or_default(),
            has_volume: dict.lookup::<bool>("HasVolume").ok().flatten().unwrap_or_default(),
            volume: dict.lookup::<f64>("Volume").ok().flatten().unwrap_or_default(),
        }
    }

    fn held(&self) -> Held {
        Held {
            device: self.device.clone(),
            volume: self.has_volume.then_some(self.volume.clamp(0.0, 1.0)),
        }
    }
}

/// The player followed. Cloning gives the same one.
#[derive(Clone)]
pub struct Exclusive(Rc<Inner>);

impl Exclusive {
    /// Starts following the player on `connection`. Runs on the thread-default main context.
    pub fn start(connection: &gio::DBusConnection) -> Self {
        let this = Self(Rc::new(Inner {
            connection: connection.clone(),
            now: RefCell::default(),
            subscription: RefCell::default(),
            reads: Cell::new(0),
        }));
        let (appeared, vanished) = (this.clone(), this.clone());
        // it lives as long as the shell does
        let _watcher = gio::bus_watch_name_on_connection(
            connection,
            NAME,
            gio::BusNameWatcherFlags::NONE,
            move |_, _, _| appeared.appear(),
            move |_, _| vanished.vanish(),
        );
        this
    }

    /// The device held now, if the player says it holds one.
    pub fn held(&self) -> Option<Held> {
        let now = self.0.now.borrow();
        now.as_ref().filter(|props| props.holding).map(Props::held)
    }

    /// One step of the device's volume, up or down, and what it came to, told to `then`: at once
    /// when there is nothing to ask, else when the player has answered or the timeout is over.
    pub fn step(&self, up: bool, then: impl FnOnce(Step) + 'static) {
        let Some(held) = self.held() else {
            return then(Step::NotHeld);
        };
        if held.volume.is_none() {
            return then(Step::NoControl(held));
        }
        let this = self.clone();
        let reply = self.connection().call_future(
            Some(NAME),
            PATH,
            INTERFACE,
            if up { "VolumeUp" } else { "VolumeDown" },
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        );
        glib::spawn_future_local(async move {
            match reply.await {
                Ok(_) => this.moved(then),
                Err(error) => {
                    let name = gio::DBusError::remote_error(&error);
                    match name.as_deref() {
                        Some(NO_CONTROL) => {
                            if let Some(props) = this.0.now.borrow_mut().as_mut() {
                                props.has_volume = false;
                            }
                            then(Step::NoControl(this.held().unwrap_or(held)));
                        }
                        Some(NOT_HOLDING) => {
                            if let Some(props) = this.0.now.borrow_mut().as_mut() {
                                props.holding = false;
                            }
                            then(Step::NotHeld);
                        }
                        // gone, hung or nonsense: not trusted until it says something again
                        _ => {
                            *this.0.now.borrow_mut() = None;
                            this.read();
                            then(Step::NotHeld);
                        }
                    }
                }
            }
        });
    }

    /// The step was made: the level after it is read, so the indicator is not one step behind.
    fn moved(&self, then: impl FnOnce(Step) + 'static) {
        let this = self.clone();
        self.read_then(move || {
            then(match this.held() {
                Some(held) => Step::Moved(held),
                // it let go of the device right after the step
                None => Step::NotHeld,
            });
        });
    }

    fn connection(&self) -> &gio::DBusConnection {
        &self.0.connection
    }

    fn appear(&self) {
        let this = self.clone();
        let subscription = self.connection().subscribe_to_signal(
            Some(NAME),
            Some(PROPERTIES),
            Some("PropertiesChanged"),
            Some(PATH),
            Some(INTERFACE),
            gio::DBusSignalFlags::NONE,
            move |_| this.read(),
        );
        *self.0.subscription.borrow_mut() = Some(subscription);
        self.read();
    }

    fn vanish(&self) {
        *self.0.subscription.borrow_mut() = None;
        *self.0.now.borrow_mut() = None;
        // an answer on its way is of a player that is gone
        self.0.reads.set(self.0.reads.get() + 1);
    }

    fn read(&self) {
        self.read_then(|| {});
    }

    /// Reads every property; `then` runs when the answer was taken in, or dropped.
    fn read_then(&self, then: impl FnOnce() + 'static) {
        let number = self.0.reads.get() + 1;
        self.0.reads.set(number);
        let reply = self.connection().call_future(
            Some(NAME),
            PATH,
            PROPERTIES,
            "GetAll",
            Some(&(INTERFACE,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        );
        let this = self.clone();
        glib::spawn_future_local(async move {
            // only the last read counts; a dictionary is all that is read of the answer
            if this.0.reads.get() == number {
                let dict = reply
                    .await
                    .ok()
                    .and_then(|reply| reply.try_child_value(0))
                    .filter(|dict| dict.is_type(glib::VariantTy::VARDICT));
                *this.0.now.borrow_mut() = dict.as_ref().map(Props::from);
            }
            then();
        });
    }
}
