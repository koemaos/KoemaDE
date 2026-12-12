//! The real source of the battery and of the power plan: UPower's display device and
//! power-profiles-daemon on the system bus. Neither lists objects by an ObjectManager, so each
//! change of what they say (their `PropertiesChanged`, or one of them coming or going) reads the
//! properties again.
//!
//! The bus is the caller's: the shell passes the system bus, tests a private one, so that no test
//! can change the power plan of the machine it runs on. The services are never started by this.
//! The plan is changed with the interactive authorization allowed: when the daemon's policy asks
//! an administrator's password, the session's polkit agent (the Koema's own prompt) asks it.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use glib::{Variant, variant::ToVariant};

use super::{Battery, Charge, PROFILES, Plans, Profile, refusal_text};
use crate::system_objects::TIMEOUT_MS;

const UPOWER: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE: &str = "org.freedesktop.UPower.Device";
/// `Type` of a battery.
const BATTERY: u32 = 2;
/// The daemon's name, path and interface (the same as the name): UPower's own, then the older
/// `net.hadess` one, which only an old daemon has alone.
const DAEMONS: [(&str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
    ),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// How long a change of plan is waited for: an administrator may be typing a password.
const CHANGE_TIMEOUT_MS: i32 = 120_000;

type Values = HashMap<String, Variant>;

/// UPower and power-profiles-daemon on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    /// `None` without a system bus.
    connection: Option<gio::DBusConnection>,
    battery: Cell<Option<Battery>>,
    plans: RefCell<Option<Plans>>,
    /// Which of [`DAEMONS`] answered.
    daemon: Cell<usize>,
    /// Whether both services were asked once.
    ready: Cell<bool>,
    /// How many times they were read: only the last reading counts.
    asked: Cell<u64>,
    error: RefCell<Option<String>>,
    changed: Box<dyn Fn(&Source)>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Source {
    /// Starts following the services on the bus `connection` is on, calling `changed` each time
    /// what they say, or the last error, changes. Without a bus there is nothing to follow.
    pub fn start(connection: Option<&gio::DBusConnection>, changed: impl Fn(&Source) + 'static) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            battery: Cell::default(),
            plans: RefCell::default(),
            daemon: Cell::default(),
            ready: Cell::new(connection.is_none()),
            asked: Cell::default(),
            error: RefCell::default(),
            changed: Box::new(changed),
            subscriptions: RefCell::default(),
        }));
        let Some(connection) = connection else {
            return source;
        };
        let mut subscriptions = Vec::new();
        let mut follow = |sender: &str, interface: &str, member: &str, path: &str, arg0: Option<&str>| {
            let weak = Rc::downgrade(&source.0);
            subscriptions.push(connection.subscribe_to_signal(
                Some(sender),
                Some(interface),
                Some(member),
                Some(path),
                arg0,
                gio::DBusSignalFlags::NONE,
                move |_| {
                    if let Some(inner) = weak.upgrade() {
                        Source(inner).refresh();
                    }
                },
            ));
        };
        let bus = "org.freedesktop.DBus";
        for name in [UPOWER, DAEMONS[0].0, DAEMONS[1].0] {
            follow(bus, bus, "NameOwnerChanged", "/org/freedesktop/DBus", Some(name));
        }
        follow(UPOWER, PROPERTIES, "PropertiesChanged", DISPLAY_DEVICE, None);
        for (name, path) in DAEMONS {
            follow(name, PROPERTIES, "PropertiesChanged", path, None);
        }
        *source.0.subscriptions.borrow_mut() = subscriptions;
        source.refresh();
        source
    }

    /// The battery, or `None` when the machine has none (or UPower is not there).
    pub fn battery(&self) -> Option<Battery> {
        self.0.battery.get()
    }

    /// The plans, or `None` when the daemon is not there.
    pub fn plans(&self) -> Option<Plans> {
        self.0.plans.borrow().clone()
    }

    /// Whether the services were asked once: before that, "absent" is only not known yet.
    pub fn ready(&self) -> bool {
        self.0.ready.get()
    }

    /// What the daemon said of the last change of plan it refused, in a sentence.
    pub fn error(&self) -> Option<String> {
        self.0.error.borrow().clone()
    }

    /// Reads both services again.
    pub fn refresh(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let asked = self.0.asked.get() + 1;
        self.0.asked.set(asked);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let battery = read_battery(&connection).await;
            let plans = read_plans(&connection).await;
            // an older reading may end after a newer one
            if this.0.asked.get() != asked {
                return;
            }
            let first = !this.0.ready.replace(true);
            let mut changed = first;
            changed |= this.0.battery.replace(battery) != battery;
            let plans = plans.map(|(daemon, plans)| {
                this.0.daemon.set(daemon);
                plans
            });
            changed |= this.0.plans.replace(plans.clone()) != plans;
            if changed {
                (this.0.changed)(&this);
            }
        });
    }

    /// Asks the daemon for `profile`. A refusal is [`error`](Self::error) and a change of the
    /// source; the plan itself is the one the daemon says after.
    pub fn set_profile(&self, profile: Profile) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        if self.0.error.take().is_some() {
            (self.0.changed)(self);
        }
        let (name, path) = DAEMONS[self.0.daemon.get()];
        let args = Variant::tuple_from_iter([
            name.to_variant(),
            "ActiveProfile".to_variant(),
            profile.id().to_variant().to_variant(),
        ]);
        let reply = connection.call_future(
            Some(name),
            path,
            PROPERTIES,
            "Set",
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START | gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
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
                        gettextrs::gettext("Koema Shell: energia:"),
                        error.message()
                    );
                    *this.0.error.borrow_mut() = Some(refusal_text(&name, error.message()));
                    (this.0.changed)(&this);
                    // the card shows the plan the daemon has, which it may have kept
                    this.refresh();
                }
            }
        });
    }
}

/// The properties of `interface` of the object at `path` of `name`, or `None` if the service
/// does not answer.
async fn get_all(
    connection: &gio::DBusConnection,
    name: &str,
    path: &str,
    interface: &str,
) -> Option<Values> {
    let reply = connection
        .call_future(
            Some(name),
            path,
            PROPERTIES,
            "GetAll",
            Some(&(interface,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        )
        .await
        .ok()?;
    Some(reply.get::<(Values,)>()?.0)
}

async fn read_battery(connection: &gio::DBusConnection) -> Option<Battery> {
    let values = get_all(connection, UPOWER, DISPLAY_DEVICE, DEVICE).await?;
    let present = values.get("IsPresent")?.get::<bool>()?;
    if !present || values.get("Type")?.get::<u32>()? != BATTERY {
        return None;
    }
    let percentage = values.get("Percentage")?.get::<f64>()?;
    let seconds = |name: &str| {
        let seconds = values.get(name).and_then(Variant::get::<i64>).unwrap_or_default();
        u64::try_from(seconds).unwrap_or_default()
    };
    Some(Battery {
        percentage: if percentage.is_finite() {
            percentage.round().clamp(0.0, 100.0) as u32
        } else {
            0
        },
        charge: Charge::from_upower(values.get("State")?.get::<u32>()?),
        time_to_empty: seconds("TimeToEmpty"),
        time_to_full: seconds("TimeToFull"),
    })
}

/// The plans of the first daemon that answers, and which it is.
async fn read_plans(connection: &gio::DBusConnection) -> Option<(usize, Plans)> {
    for (index, (name, path)) in DAEMONS.into_iter().enumerate() {
        let Some(values) = get_all(connection, name, path, name).await else {
            continue;
        };
        let Some(active) = values.get("ActiveProfile").and_then(Variant::str) else {
            continue;
        };
        let listed: Vec<Values> = values.get("Profiles").and_then(Variant::get).unwrap_or_default();
        let ids: Vec<String> = (listed.iter())
            .filter_map(|profile| profile.get("Profile")?.get::<String>())
            .collect();
        let degraded = (values.get("PerformanceDegraded"))
            .and_then(Variant::str)
            .filter(|reason| !reason.is_empty())
            .map(str::to_owned);
        return Some((
            index,
            Plans {
                profiles: PROFILES
                    .into_iter()
                    .filter(|profile| ids.iter().any(|id| id == profile.id()))
                    .collect(),
                active: Profile::from_id(active),
                degraded,
            },
        ));
    }
    None
}
