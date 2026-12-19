//! The media Widget's real source: the players on the bus (MPRIS), spoken with gio on the GLib
//! main loop, as the tray's source is. A player is a name under `org.mpris.MediaPlayer2`, read
//! whole when it appears and again each time it says it changed.
//!
//! The bus is the caller's: the shell passes its session bus, tests a private one. Every call
//! is asynchronous, with a timeout, so a player that does not answer never holds up the Ilha.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gettextrs::gettext;
use glib::{Variant, VariantDict, variant::ToVariant};

use koema_config::media::Options;

#[path = "dbus_lyrics.rs"]
mod lyrics;

use super::{
    Button, Media, Player, Shown,
    net::{self, Net},
};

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
    net: Net,
    options: RefCell<Options>,
    /// The cover being fetched or fetched, by its address: one at a time, for the song shown.
    cover: RefCell<Option<(String, Cover)>>,
    /// Each player's `Seeked`, followed.
    seeked: RefCell<HashMap<String, gio::SignalSubscription>>,
    /// Each player's application, from the root interface: its desktop file, else its name.
    apps: RefCell<HashMap<String, String>>,
    lyrics: RefCell<lyrics::Engine>,
    /// Told when the list of applications seen changes, to be written down.
    apps_sink: RefCell<Option<Box<dyn Fn(&[String])>>>,
}

enum Cover {
    Loading,
    Failed,
    Ready(glib::Bytes),
}

impl Source {
    /// Starts following the players on the bus `connection` is on, calling `changed` each time
    /// what the Widget shows changes. Runs on the thread-default main context.
    pub fn start(connection: &gio::DBusConnection, changed: impl Fn(&Source) + 'static) -> Self {
        Self::start_with(connection, Net::real(), Options::default(), changed)
    }

    /// [`Source::start`] with the ways to the network and the options given.
    pub fn start_with(
        connection: &gio::DBusConnection,
        net: Net,
        options: Options,
        changed: impl Fn(&Source) + 'static,
    ) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.clone(),
            media: RefCell::default(),
            players: RefCell::default(),
            reading: RefCell::default(),
            changed: Box::new(changed),
            names: RefCell::default(),
            net,
            options: RefCell::new(options),
            cover: RefCell::default(),
            seeked: RefCell::default(),
            apps: RefCell::default(),
            lyrics: RefCell::default(),
            apps_sink: RefCell::default(),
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
        let mut shown = self.0.media.borrow().shown()?;
        if let Some((url, Cover::Ready(bytes))) = &*self.0.cover.borrow() {
            if shown.cover_url.as_ref() == Some(url) {
                shown.fetched = Some(bytes.clone());
            }
        }
        shown.lyrics = self.lyrics_shown();
        Some(shown)
    }

    pub fn options(&self) -> Options {
        self.0.options.borrow().clone()
    }

    /// The options as they are now: a switch turned off stops what it asked for, at once.
    pub fn set_options(&self, options: Options) {
        if *self.0.options.borrow() != options {
            *self.0.options.borrow_mut() = options;
            self.change(|_| {});
        }
    }

    /// Fetches the cover the song shown names, once, if the switch is on; forgets the one of a
    /// song that is gone or whose switch went off.
    fn sync_cover(&self) {
        let wanted = (self.0.options.borrow().cover)
            .then(|| self.0.media.borrow().shown().and_then(|shown| shown.cover_url))
            .flatten();
        let Some(url) = wanted else {
            *self.0.cover.borrow_mut() = None;
            return;
        };
        if self.0.cover.borrow().as_ref().is_some_and(|(known, _)| *known == url) {
            return;
        }
        *self.0.cover.borrow_mut() = Some((url.clone(), Cover::Loading));
        let (client, address) = (self.0.net.cover.clone(), url.clone());
        let this = self.clone();
        net::run(
            self.0.net.cover_limit,
            move |cancel| net::fetch_cover(&client, &address, cancel).ok(),
            move |body| {
                // a song that came meanwhile has asked for its own
                let mut cover = this.0.cover.borrow_mut();
                let Some((known, state)) = cover.as_mut().filter(|(known, _)| *known == url) else {
                    return;
                };
                let _ = known;
                *state = match body {
                    Some(body) => Cover::Ready(glib::Bytes::from_owned(body)),
                    None => Cover::Failed,
                };
                drop(cover);
                (this.0.changed)(&this);
            },
        );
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
        self.sync_cover();
        self.sync_lyrics();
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
        let this = self.clone();
        let player = name.to_owned();
        let seeked = self.0.connection.subscribe_to_signal(
            Some(name),
            Some(PLAYER),
            Some("Seeked"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| this.seeked(&player, &signal.parameters),
        );
        self.0.seeked.borrow_mut().insert(name.to_owned(), seeked);
        self.read_root(name);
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
                        Some(properties) => {
                            let mut player = player(&properties);
                            player.app = this.app_key(&name);
                            player.read_at_us = glib::monotonic_time();
                            media.update(&name, player)
                        }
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
        self.0.seeked.borrow_mut().remove(name);
        self.0.apps.borrow_mut().remove(name);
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
        app: String::new(),
        as_text: metadata.lookup::<String>("xesam:asText").ok().flatten().filter(|t| !t.is_empty()),
        length_us: metadata_number(&metadata, "mpris:length"),
        position_us: number(properties.lookup_value("Position", None)),
        read_at_us: 0,
        rate: properties.lookup::<f64>("Rate").ok().flatten().filter(|r| r.is_finite()).unwrap_or(0.0),
    }
}

/// A whole number a player says in whatever size it chose: `x`, `t`, `i` or `u`; 0 for anything else.
fn number(value: Option<Variant>) -> i64 {
    let Some(value) = value else { return 0 };
    value
        .get::<i64>()
        .or_else(|| value.get::<u64>().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| value.get::<i32>().map(i64::from))
        .or_else(|| value.get::<u32>().map(i64::from))
        .unwrap_or(0)
}

fn metadata_number(metadata: &VariantDict, key: &str) -> i64 {
    number(metadata.lookup_value(key, None)).max(0)
}

impl Source {
    /// The name the list of applications knows `name`'s player by.
    fn app_key(&self, name: &str) -> String {
        self.0.apps.borrow().get(name).cloned().unwrap_or_else(|| name.trim_start_matches(PREFIX).to_owned())
    }

    /// The root interface says which application the player is: its desktop file, else its name.
    fn read_root(&self, name: &str) {
        let (this, player) = (self.clone(), name.to_owned());
        self.call(
            name,
            PATH,
            PROPERTIES,
            "GetAll",
            Some(("org.mpris.MediaPlayer2",).to_variant()),
            move |reply| {
                let Some(properties) = reply
                    .and_then(|reply| reply.try_child_value(0))
                    .filter(|properties| properties.is_type(glib::VariantTy::VARDICT))
                else {
                    return;
                };
                let properties = VariantDict::new(Some(&properties));
                let text = |key: &str| properties.lookup::<String>(key).ok().flatten().filter(|t| !t.trim().is_empty());
                let key = text("DesktopEntry").or_else(|| text("Identity"));
                if let Some(key) = key.filter(|key| key.chars().count() <= 120)
                    && this.0.players.borrow().contains_key(&player)
                {
                    this.0.apps.borrow_mut().insert(player.clone(), key.clone());
                    this.change(|media| media.set_app(&player, &key));
                }
            },
        );
    }

    /// A player says the song jumped: where it is now. Not read with the lyrics off.
    fn seeked(&self, name: &str, parameters: &Variant) {
        if !self.0.options.borrow().lyrics {
            return;
        }
        if let Some((position,)) = parameters.get::<(i64,)>() {
            self.change(|media| media.set_position(name, position, glib::monotonic_time()));
        }
    }
}
