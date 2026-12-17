//! The media Widget's real source: the players on the bus (MPRIS), spoken with gio on the GLib
//! main loop, as the tray's source is. A player is a name under `org.mpris.MediaPlayer2`, read
//! whole when it appears and again each time it says it changed.
//!
//! The bus is the caller's: the shell passes its session bus, tests a private one. Every call
//! is asynchronous, with a timeout, so a player that does not answer never holds up the Ilha.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gettextrs::gettext;
use glib::{Variant, VariantDict, variant::ToVariant};

use super::{Button, Media, Player, Shown};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// How long a player has to answer a call.
const TIMEOUT_MS: i32 = 2000;

/// The players on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    connection: gio::DBusConnection,
    media: RefCell<Media>,
    /// The players followed, by well-known name, each with its subscription to its own changes:
    /// gio matches the unique name a signal comes from to the name's owner.
    players: RefCell<HashMap<String, gio::SignalSubscription>>,
    /// The players being read, each with whether it said it changed meanwhile: one read at a
    /// time per player, however many signals it sends.
    reading: RefCell<HashMap<String, bool>>,
    changed: Box<dyn Fn(&Source)>,
    names: RefCell<Option<gio::SignalSubscription>>,
}

impl Source {
    /// Starts following the players on the bus `connection` is on, calling `changed` each time
    /// what the Widget shows changes. Runs on the thread-default main context.
    pub fn start(connection: &gio::DBusConnection, changed: impl Fn(&Source) + 'static) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.clone(),
            media: RefCell::default(),
            players: RefCell::default(),
            reading: RefCell::default(),
            changed: Box::new(changed),
            names: RefCell::default(),
        }));
        // shortcut: a bus that closes leaves the last player shown, its buttons dead; follow the connection's closed signal if the shell ever outlives its session bus
        // followed before listed: a player that comes in between is in both, and added once
        source.follow_names();
        let this = source.clone();
        source.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ListNames",
            None,
            move |reply| {
                let names = reply.and_then(|reply| reply.get::<(Vec<String>,)>());
                for name in names.map(|(names,)| names).unwrap_or_default() {
                    if name.starts_with(PREFIX) {
                        this.add(&name);
                    }
                }
            },
        );
        source
    }

    pub fn shown(&self) -> Option<Shown> {
        self.0.media.borrow().shown()
    }

    /// Asks the player shown for what `button` does, if it can; the answer is not waited for.
    pub fn press(&self, button: Button) {
        let Some((name, method)) = self.0.media.borrow().pressed(button) else {
            return;
        };
        self.call(&name, PATH, PLAYER, method, None, |_| {});
    }

    /// Changes what the Widget shows by `change`, telling the caller if it shows something new.
    fn change(&self, change: impl FnOnce(&mut Media)) {
        let before = self.shown();
        change(&mut self.0.media.borrow_mut());
        if self.shown() != before {
            (self.0.changed)(self);
        }
    }

    /// Calls `method` and passes its reply to `then`: None for an error or a call not answered
    /// in time, which is only printed.
    fn call(
        &self,
        bus: &str,
        path: &str,
        interface: &str,
        method: &str,
        args: Option<Variant>,
        then: impl FnOnce(Option<Variant>) + 'static,
    ) {
        let reply = self.0.connection.call_future(
            Some(bus),
            path,
            interface,
            method,
            args.as_ref(),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        );
        let what = format!("{bus} {method}");
        glib::spawn_future_local(async move {
            match reply.await {
                Ok(reply) => then(Some(reply)),
                // a player that quit while it was asked: gone, as players go
                Err(error) if error.matches(gio::DBusError::NameHasNoOwner) => then(None),
                Err(error) => {
                    eprintln!("{} {what}: {error}", gettext("Koema Shell: mídia:"));
                    then(None);
                }
            }
        });
    }

    /// A player that appears is added, one whose name changes hands is read again, and one
    /// whose name goes leaves.
    fn follow_names(&self) {
        let this = self.clone();
        let subscription = self.0.connection.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            Some("org.mpris.MediaPlayer2"),
            gio::DBusSignalFlags::MATCH_ARG0_NAMESPACE,
            move |signal| {
                let Some((name, _, owner)) = signal.parameters.get::<(String, String, String)>() else {
                    return;
                };
                if !name.starts_with(PREFIX) {
                    return;
                }
                if owner.is_empty() {
                    this.remove(&name);
                } else if this.0.players.borrow().contains_key(&name) {
                    this.read(&name);
                } else {
                    this.add(&name);
                }
            },
        );
        *self.0.names.borrow_mut() = Some(subscription);
    }

    /// A player to follow: read it now, and again each time it says it changed. Its signals are
    /// never read themselves, so one that is malformed is only a reason to read it.
    fn add(&self, name: &str) {
        // a name from the bus is valid, but gio aborts on an invalid one
        if self.0.players.borrow().contains_key(name) || !gio::dbus_is_name(name) {
            return;
        }
        let this = self.clone();
        let player = name.to_owned();
        let subscription = self.0.connection.subscribe_to_signal(
            Some(name),
            Some(PROPERTIES),
            Some("PropertiesChanged"),
            Some(PATH),
            Some(PLAYER),
            gio::DBusSignalFlags::NONE,
            move |_| this.read(&player),
        );
        self.0.players.borrow_mut().insert(name.to_owned(), subscription);
        self.read(name);
    }

    fn read(&self, name: &str) {
        if let Some(changed) = self.0.reading.borrow_mut().get_mut(name) {
            *changed = true;
            return;
        }
        self.0.reading.borrow_mut().insert(name.to_owned(), false);
        let this = self.clone();
        let name = name.to_owned();
        let args = (PLAYER,).to_variant();
        self.call(
            &name.clone(),
            PATH,
            PROPERTIES,
            "GetAll",
            Some(args),
            move |reply| {
                // a player may answer anything; only a dictionary is read
                let properties = reply
                    .and_then(|reply| reply.try_child_value(0))
                    .filter(|properties| properties.is_type(glib::VariantTy::VARDICT));
                // it may have gone while it was read
                let known = this.0.players.borrow().contains_key(&name);
                if known {
                    // one that does not answer, or answers nonsense, is left out until it changes
                    this.change(|media| match properties {
                        Some(properties) => media.update(&name, player(&properties)),
                        None => media.remove(&name),
                    });
                }
                let changed_meanwhile = this.0.reading.borrow_mut().remove(&name);
                if changed_meanwhile == Some(true) && known {
                    this.read(&name);
                }
            },
        );
    }

    fn remove(&self, name: &str) {
        if self.0.players.borrow_mut().remove(name).is_some() {
            self.change(|media| media.remove(name));
        }
    }
}

/// The player from its properties, `a{sv}`; a missing or mistyped one is left empty or false.
fn player(properties: &Variant) -> Player {
    let properties = VariantDict::new(Some(properties));
    let flag = |key| properties.lookup::<bool>(key).ok().flatten().unwrap_or_default();
    let metadata = properties
        .lookup_value("Metadata", Some(glib::VariantTy::VARDICT))
        .unwrap_or_else(|| VariantDict::new(None).end());
    let has_metadata = metadata.n_children() > 0;
    let metadata = VariantDict::new(Some(&metadata));
    Player {
        playing: properties
            .lookup::<String>("PlaybackStatus")
            .ok()
            .flatten()
            .as_deref()
            == Some("Playing"),
        title: metadata
            .lookup::<String>("xesam:title")
            .ok()
            .flatten()
            .unwrap_or_default(),
        artists: metadata
            .lookup::<Vec<String>>("xesam:artist")
            .ok()
            .flatten()
            .unwrap_or_default(),
        has_metadata,
        can_control: flag("CanControl"),
        can_play: flag("CanPlay"),
        can_pause: flag("CanPause"),
        can_go_previous: flag("CanGoPrevious"),
        can_go_next: flag("CanGoNext"),
        art_url: metadata
            .lookup::<String>("mpris:artUrl")
            .ok()
            .flatten()
            .unwrap_or_default(),
    }
}
