//! The real source of the clock: `timedated` on the system bus (`org.freedesktop.timedate1`). It
//! reads the time zone, the automatic time and the list of zones, and reads them again at each
//! change the service announces (`PropertiesChanged`) or when it comes back.
//!
//! The bus is the caller's: the shell passes the system bus, tests a private one, so that no test
//! can change the time or the zone of the machine it runs on. The calls do not forbid activation:
//! `timedated` quits when idle and the bus starts it at the next call, so "absent" is the bus
//! answering that nothing provides the name. The changes are made with the interactive
//! authorization allowed: the policy asks an administrator's password of whoever is not freed by a
//! rule (the KoemaOS's polkit rule frees `wheel`), and the session's polkit agent (the Koema's own
//! prompt) is who asks.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use glib::{Variant, variant::ToVariant};

use super::{Clock, refusal_text, zone_id};
use crate::system_objects::TIMEOUT_MS;

const TIMEDATE: &str = "org.freedesktop.timedate1";
const TIMEDATE_PATH: &str = "/org/freedesktop/timedate1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BUS: &str = "org.freedesktop.DBus";
/// How long a change is waited for: an administrator may be typing a password.
const CHANGE_TIMEOUT_MS: i32 = 120_000;

type Values = HashMap<String, Variant>;

/// `timedated`. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    /// `None` without a system bus.
    connection: Option<gio::DBusConnection>,
    clock: RefCell<Option<Clock>>,
    zones: RefCell<Vec<String>>,
    /// Whether the service was asked once.
    ready: Cell<bool>,
    /// How many times it was read: only the last reading counts.
    asked: Cell<u64>,
    error: RefCell<Option<String>>,
    changed: Box<dyn Fn(&Source)>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Source {
    /// Starts following `timedated` on the bus `connection` is on, calling `changed` each time what
    /// the service says, or the last error, changes. Nothing is asked until [`Source::refresh`]:
    /// the bus would start the service for it. Without a bus there is nothing to follow.
    pub fn start(connection: Option<&gio::DBusConnection>, changed: impl Fn(&Source) + 'static) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            clock: RefCell::default(),
            zones: RefCell::default(),
            ready: Cell::new(connection.is_none()),
            asked: Cell::default(),
            error: RefCell::default(),
            changed: Box::new(changed),
            subscriptions: RefCell::default(),
        }));
        let Some(connection) = connection else {
            return source;
        };
        let weak = Rc::downgrade(&source.0);
        let on_properties = connection.subscribe_to_signal(
            Some(TIMEDATE),
            Some(PROPERTIES),
            Some("PropertiesChanged"),
            Some(TIMEDATE_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    Source(inner).refresh();
                }
            },
        );
        let weak = Rc::downgrade(&source.0);
        let on_owner = connection.subscribe_to_signal(
            Some(BUS),
            Some(BUS),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            Some(TIMEDATE),
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some(inner) = weak.upgrade() else { return };
                let owner = signal.parameters.get::<(String, String, String)>();
                let source = Source(inner);
                match owner {
                    // back, or started by the bus for this very source: only an absent page needs to ask
                    Some((_, _, owner)) if !owner.is_empty() => {
                        if source.0.clock.borrow().is_none() {
                            source.refresh();
                        }
                    }
                    // idle: `timedated` quits when it has nothing to do and the bus starts it again
                    _ => source.forget_unless_activatable(),
                }
            },
        );
        *source.0.subscriptions.borrow_mut() = vec![on_properties, on_owner];
        source
    }

    /// The clock, or `None` when the service is not there (or has not been read).
    pub fn clock(&self) -> Option<Clock> {
        self.0.clock.borrow().clone()
    }

    /// The zones the service lists, empty until it answered.
    pub fn zones(&self) -> Vec<String> {
        self.0.zones.borrow().clone()
    }

    /// Whether the service was asked once: before that, "absent" is only not known yet.
    pub fn ready(&self) -> bool {
        self.0.ready.get()
    }

    /// What the service said of the last change it refused, in a sentence.
    pub fn error(&self) -> Option<String> {
        self.0.error.borrow().clone()
    }

    /// Reads the clock (and, once, the zones) again.
    pub fn refresh(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let asked = self.0.asked.get() + 1;
        self.0.asked.set(asked);
        let need_zones = self.0.zones.borrow().is_empty();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let clock = read_clock(&connection).await;
            let zones = match (&clock, need_zones) {
                (Some(_), true) => list_zones(&connection).await,
                _ => None,
            };
            // an older reading may end after a newer one
            if this.0.asked.get() != asked {
                return;
            }
            let first = !this.0.ready.replace(true);
            if let Some(zones) = zones {
                *this.0.zones.borrow_mut() = zones;
            }
            let changed = first | (this.0.clock.replace(clock.clone()) != clock);
            if changed {
                (this.0.changed)(&this);
            }
        });
    }

    /// Asks for the automatic time on or off.
    pub fn set_ntp(&self, on: bool) {
        self.change("SetNTP", (on, true).to_variant());
    }

    /// Asks for the time zone `zone`.
    pub fn set_timezone(&self, zone: &str) {
        self.change("SetTimezone", (zone, true).to_variant());
    }

    /// Asks for the time to be `usec` microseconds since 1970 UTC.
    pub fn set_time(&self, usec: i64) {
        self.change("SetTime", (usec, false, true).to_variant());
    }

    /// A refusal that is no D-Bus reply: said, as a change of the source.
    pub fn fail(&self, text: String) {
        *self.0.error.borrow_mut() = Some(text);
        (self.0.changed)(self);
    }

    /// Forgets the last error said.
    pub fn clear_error(&self) {
        if self.0.error.take().is_some() {
            (self.0.changed)(self);
        }
    }

    /// Calls `method` of the service with `arguments`.
    fn change(&self, method: &'static str, arguments: Variant) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        self.clear_error();
        let reply = connection.call_future(
            Some(TIMEDATE),
            TIMEDATE_PATH,
            TIMEDATE,
            method,
            Some(&arguments),
            None,
            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
            CHANGE_TIMEOUT_MS,
        );
        let this = self.clone();
        glib::spawn_future_local(async move {
            match reply.await {
                Ok(_) => this.refresh(),
                Err(mut error) => {
                    let name = gio::DBusError::remote_error(&error).unwrap_or_default();
                    gio::DBusError::strip_remote_error(&mut error);
                    eprintln!(
                        "{} {}",
                        gettextrs::gettext("Koema Shell: data e hora:"),
                        error.message()
                    );
                    this.fail(refusal_text(&name, error.message()));
                    // the page shows what the service has, which it may have kept
                    this.refresh();
                }
            }
        });
    }

    /// The service went while nothing was going on: it is absent unless the bus can start it.
    fn forget_unless_activatable(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        if !self.0.ready.get() {
            return;
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            let activatable = connection
                .call_future(
                    Some(BUS),
                    "/org/freedesktop/DBus",
                    BUS,
                    "ListActivatableNames",
                    None,
                    None,
                    gio::DBusCallFlags::NONE,
                    TIMEOUT_MS,
                )
                .await
                .ok()
                .and_then(|reply| reply.get::<(Vec<String>,)>())
                .is_some_and(|(names,)| names.iter().any(|name| name == TIMEDATE));
            if !activatable && this.0.clock.borrow_mut().take().is_some() {
                (this.0.changed)(&this);
            }
        });
    }
}

/// The clock `timedated` has, or `None` if it does not answer.
async fn read_clock(connection: &gio::DBusConnection) -> Option<Clock> {
    let reply = connection
        .call_future(
            Some(TIMEDATE),
            TIMEDATE_PATH,
            PROPERTIES,
            "GetAll",
            Some(&(TIMEDATE,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            TIMEOUT_MS,
        )
        .await
        .ok()?;
    let values: Values = reply.get::<(Values,)>()?.0;
    let flag = |name: &str| values.get(name).and_then(Variant::get::<bool>);
    Some(Clock {
        timezone: zone_id(&values.get("Timezone").and_then(Variant::get::<String>)?),
        ntp: flag("NTP").unwrap_or(false),
        can_ntp: flag("CanNTP").unwrap_or(false),
        local_rtc: flag("LocalRTC").unwrap_or(false),
    })
}

/// `ListTimezones`, each name cut.
async fn list_zones(connection: &gio::DBusConnection) -> Option<Vec<String>> {
    let reply = connection
        .call_future(
            Some(TIMEDATE),
            TIMEDATE_PATH,
            TIMEDATE,
            "ListTimezones",
            None,
            None,
            gio::DBusCallFlags::NONE,
            TIMEOUT_MS,
        )
        .await
        .ok()?;
    let (zones,) = reply.get::<(Vec<String>,)>()?;
    Some(zones.iter().map(|zone| zone_id(zone)).collect())
}
