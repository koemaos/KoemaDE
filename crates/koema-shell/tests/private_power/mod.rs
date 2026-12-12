//! A fake UPower and a fake power-profiles-daemon for tests, on a private bus: the first says
//! what the battery is doing as scripted, the second keeps the plan it is asked for, and notes
//! how the asking was made. No test reaches the services of the machine it runs on: a click on
//! a plan in a test must never change this computer's power profile.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use glib::{Variant, variant::ToVariant};

use crate::private_objects::{Behaviour, Interfaces, Properties, Service, Tree};

pub const UPOWER: &str = "org.freedesktop.UPower";
pub const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE: &str = "org.freedesktop.UPower.Device";

const UPOWER_XML: &str = r#"<node>
<interface name="org.freedesktop.UPower.Device">
  <property name="Type" type="u" access="read"/>
  <property name="State" type="u" access="read"/>
  <property name="Percentage" type="d" access="read"/>
  <property name="TimeToEmpty" type="x" access="read"/>
  <property name="TimeToFull" type="x" access="read"/>
  <property name="IsPresent" type="b" access="read"/>
</interface>
</node>"#;

/// What UPower says of its display device.
#[derive(Clone, Copy)]
pub struct Battery {
    /// UPower's `Type`: 2 a battery, 3 a UPS.
    pub kind: u32,
    /// UPower's `State`: 1 charging, 2 discharging, 4 fully charged.
    pub state: u32,
    pub percentage: f64,
    pub time_to_empty: i64,
    pub time_to_full: i64,
}

pub struct Upower {
    pub service: Service,
}

impl Upower {
    /// UPower on the bus at `address`; `None`: a machine without a battery.
    pub fn start(address: &str, battery: Option<Battery>) -> Self {
        let behaviour = Behaviour {
            call: Box::new(|_, call| {
                call.invocation
                    .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", &call.method)
            }),
            set: Box::new(|_, _, _, _, _| false),
        };
        let tree = Tree::from([(
            DISPLAY_DEVICE.to_owned(),
            Interfaces::from([(DEVICE.to_owned(), properties(battery))]),
        )]);
        Self {
            service: Service::start(address, UPOWER, "/fake", UPOWER_XML, tree, behaviour),
        }
    }

    /// The display device changes to `battery`, and says so.
    pub fn show(&self, battery: Option<Battery>) {
        for (name, value) in properties(battery) {
            self.service.set(DISPLAY_DEVICE, DEVICE, &name, value);
        }
    }
}

fn properties(battery: Option<Battery>) -> Properties {
    let battery = battery.unwrap_or(Battery {
        kind: 0,
        state: 0,
        percentage: 0.0,
        time_to_empty: 0,
        time_to_full: 0,
    });
    let present = battery.kind != 0;
    Properties::from([
        ("Type".to_owned(), battery.kind.to_variant()),
        ("State".to_owned(), battery.state.to_variant()),
        ("Percentage".to_owned(), battery.percentage.to_variant()),
        ("TimeToEmpty".to_owned(), battery.time_to_empty.to_variant()),
        ("TimeToFull".to_owned(), battery.time_to_full.to_variant()),
        ("IsPresent".to_owned(), present.to_variant()),
    ])
}

/// Which of the daemon's two names the fake has.
#[derive(Clone, Copy, PartialEq)]
pub enum Daemon {
    /// `org.freedesktop.UPower.PowerProfiles`.
    Upower,
    /// The older `net.hadess.PowerProfiles`, alone.
    Hadess,
}

impl Daemon {
    fn name(self) -> &'static str {
        match self {
            Self::Upower => "org.freedesktop.UPower.PowerProfiles",
            Self::Hadess => "net.hadess.PowerProfiles",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Upower => "/org/freedesktop/UPower/PowerProfiles",
            Self::Hadess => "/net/hadess/PowerProfiles",
        }
    }
}

pub struct Script {
    /// What a change of plan is refused with, if anything.
    pub refused: bool,
}

pub struct Ppd {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
    daemon: Daemon,
    /// For each change of plan asked: whether the call allowed the interactive authorization.
    interactive: Arc<Mutex<Vec<bool>>>,
}

impl Ppd {
    /// The daemon on the bus at `address`, listing `profiles` with `active` in force.
    pub fn start(address: &str, daemon: Daemon, profiles: &[&str], active: &str) -> Self {
        let xml = format!(
            r#"<node><interface name="{0}">
  <property name="ActiveProfile" type="s" access="readwrite"/>
  <property name="PerformanceDegraded" type="s" access="read"/>
  <property name="Profiles" type="aa{{sv}}" access="read"/>
</interface></node>"#,
            daemon.name()
        );
        let script = Arc::new(Mutex::new(Script { refused: false }));
        let allowed = script.clone();
        let behaviour = Behaviour {
            call: Box::new(|_, call| {
                call.invocation
                    .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", &call.method)
            }),
            set: Box::new(move |_, _, _, property, _| {
                property == "ActiveProfile" && !allowed.lock().unwrap().refused
            }),
        };
        let listed: Vec<HashMap<String, Variant>> = profiles
            .iter()
            .map(|profile| {
                HashMap::from([
                    ("Profile".to_owned(), profile.to_variant()),
                    ("Driver".to_owned(), "fake".to_variant()),
                ])
            })
            .collect();
        let properties = Properties::from([
            ("ActiveProfile".to_owned(), active.to_variant()),
            ("PerformanceDegraded".to_owned(), "".to_variant()),
            ("Profiles".to_owned(), listed.to_variant()),
        ]);
        let tree = Tree::from([(
            daemon.path().to_owned(),
            Interfaces::from([(daemon.name().to_owned(), properties)]),
        )]);
        let service = Service::start(address, daemon.name(), "/fake", &xml, tree, behaviour);
        // the flags of each `Set` of the plan, as the message came: only the connection sees them
        let interactive: Arc<Mutex<Vec<bool>>> = Arc::default();
        let record = interactive.clone();
        service.run(move |service| {
            service.connection().add_filter(move |_, message, incoming| {
                let asks = message.member().as_deref() == Some("Set")
                    && message
                        .body()
                        .and_then(|body| body.child_value(1).get::<String>())
                        .as_deref()
                        == Some("ActiveProfile");
                if incoming && asks {
                    let flags = message.flags();
                    record
                        .lock()
                        .unwrap()
                        .push(flags.contains(gio::DBusMessageFlags::ALLOW_INTERACTIVE_AUTHORIZATION));
                }
                Some(message.clone())
            });
        });
        Self {
            service,
            script,
            daemon,
            interactive,
        }
    }

    /// The plan in force.
    pub fn active(&self) -> String {
        self.service
            .get(self.daemon.path(), self.daemon.name(), "ActiveProfile")
            .and_then(|plan| plan.get::<String>())
            .unwrap()
    }

    /// Another program changes the plan, or the daemon reduces the performance: it says so.
    pub fn set_active(&self, profile: &str) {
        self.service.set(
            self.daemon.path(),
            self.daemon.name(),
            "ActiveProfile",
            profile.to_variant(),
        );
    }

    pub fn set_degraded(&self, reason: &str) {
        self.service.set(
            self.daemon.path(),
            self.daemon.name(),
            "PerformanceDegraded",
            reason.to_variant(),
        );
    }

    /// For each change of plan the source asked, whether it allowed the interactive authorization.
    pub fn asked_interactively(&self) -> Vec<bool> {
        self.interactive.lock().unwrap().clone()
    }
}
