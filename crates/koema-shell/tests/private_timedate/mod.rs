//! A fake `timedated` for tests, on a private bus: it keeps the zone, the automatic time and the
//! time it is asked for, notes how the asking was made, and refuses when the script says so. No
//! test reaches the service of the machine it runs on: a zone or a time chosen in a test must never
//! change this computer's clock.

use std::sync::{Arc, Mutex};

use glib::variant::ToVariant;

use crate::private_objects::{Behaviour, Interfaces, Properties, Service, Tree};

const TIMEDATE: &str = "org.freedesktop.timedate1";
const TIMEDATE_PATH: &str = "/org/freedesktop/timedate1";

const XML: &str = r#"<node>
<interface name="org.freedesktop.timedate1">
  <method name="SetTime">
    <arg name="usec_utc" type="x" direction="in"/>
    <arg name="relative" type="b" direction="in"/>
    <arg name="interactive" type="b" direction="in"/>
  </method>
  <method name="SetTimezone">
    <arg name="timezone" type="s" direction="in"/>
    <arg name="interactive" type="b" direction="in"/>
  </method>
  <method name="SetNTP">
    <arg name="use_ntp" type="b" direction="in"/>
    <arg name="interactive" type="b" direction="in"/>
  </method>
  <method name="ListTimezones"><arg name="timezones" type="as" direction="out"/></method>
  <property name="Timezone" type="s" access="read"/>
  <property name="LocalRTC" type="b" access="read"/>
  <property name="CanNTP" type="b" access="read"/>
  <property name="NTP" type="b" access="read"/>
  <property name="NTPSynchronized" type="b" access="read"/>
  <property name="TimeUSec" type="t" access="read"/>
</interface>
</node>"#;

/// What the fake saw of one change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// `SetNTP`, `SetTimezone` or `SetTime`.
    pub method: String,
    /// The first argument: `true`, a zone's name or the microseconds, as text.
    pub argument: String,
}

#[derive(Default)]
pub struct Script {
    /// What a change is refused with, if anything: the D-Bus error's name.
    pub refused: Option<&'static str>,
    pub changes: Vec<Change>,
    /// For each change asked (refused or not), whether the call allowed the interactive
    /// authorization.
    pub interactive: Vec<bool>,
}

pub struct Timedate {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
}

/// The zones the fake lists.
pub const ZONES: &[&str] = &[
    "America/Recife",
    "America/Sao_Paulo",
    "America/New_York",
    "Asia/Tokyo",
    "Europe/Lisbon",
    "UTC",
];

impl Timedate {
    /// The service on the bus at `address`, in the zone `timezone`, with the automatic time `ntp`
    /// (and the service for it there, unless `can_ntp` is not).
    pub fn start(address: &str, timezone: &str, ntp: bool, can_ntp: bool) -> Self {
        let script = Arc::new(Mutex::new(Script::default()));
        let state = script.clone();
        let behaviour = Behaviour {
            call: Box::new(move |service, call| {
                let one = |index: usize| call.args.child_value(index);
                match call.method.as_str() {
                    "ListTimezones" => call
                        .invocation
                        .return_value(Some(&(ZONES.to_vec(),).to_variant())),
                    "SetNTP" | "SetTimezone" | "SetTime" => {
                        let refused = state.lock().unwrap().refused;
                        if let Some(name) = refused {
                            return call.invocation.return_dbus_error(name, "refused by the script");
                        }
                        let argument = match call.method.as_str() {
                            "SetNTP" => {
                                let on = one(0).get::<bool>().unwrap();
                                service.set(&call.path, TIMEDATE, "NTP", on.to_variant());
                                on.to_string()
                            }
                            "SetTimezone" => {
                                let zone = one(0).get::<String>().unwrap();
                                service.set(&call.path, TIMEDATE, "Timezone", zone.to_variant());
                                zone
                            }
                            _ => {
                                let usec = one(0).get::<i64>().unwrap();
                                service.set(&call.path, TIMEDATE, "TimeUSec", (usec as u64).to_variant());
                                usec.to_string()
                            }
                        };
                        state.lock().unwrap().changes.push(Change {
                            method: call.method.clone(),
                            argument,
                        });
                        call.invocation.return_value(None);
                    }
                    other => call
                        .invocation
                        .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", other),
                }
            }),
            set: Box::new(|_, _, _, _, _| false),
        };
        let properties = Properties::from([
            ("Timezone".to_owned(), timezone.to_variant()),
            ("LocalRTC".to_owned(), false.to_variant()),
            ("CanNTP".to_owned(), can_ntp.to_variant()),
            ("NTP".to_owned(), ntp.to_variant()),
            ("NTPSynchronized".to_owned(), false.to_variant()),
            ("TimeUSec".to_owned(), 0u64.to_variant()),
        ]);
        let tree = Tree::from([(
            TIMEDATE_PATH.to_owned(),
            Interfaces::from([(TIMEDATE.to_owned(), properties)]),
        )]);
        let service = Service::start(address, TIMEDATE, "/fake", XML, tree, behaviour);
        // the flags of each change asked, as the message came: only the connection sees them
        let record = script.clone();
        service.run(move |service| {
            service.connection().add_filter(move |_, message, incoming| {
                let member = message.member();
                if incoming && matches!(member.as_deref(), Some("SetNTP" | "SetTimezone" | "SetTime")) {
                    let flags = message.flags();
                    record
                        .lock()
                        .unwrap()
                        .interactive
                        .push(flags.contains(gio::DBusMessageFlags::ALLOW_INTERACTIVE_AUTHORIZATION));
                }
                Some(message.clone())
            });
        });
        Self { service, script }
    }
}

impl Timedate {
    /// The zone the service has now.
    pub fn timezone(&self) -> String {
        self.get("Timezone").get::<String>().unwrap()
    }

    /// Whether the automatic time is on now.
    pub fn ntp(&self) -> bool {
        self.get("NTP").get::<bool>().unwrap()
    }

    fn get(&self, property: &str) -> glib::Variant {
        self.service.get(TIMEDATE_PATH, TIMEDATE, property).unwrap()
    }

    /// Another program changes the zone, and the service says so as it does.
    pub fn move_elsewhere(&self, zone: &str) {
        self.service
            .set(TIMEDATE_PATH, TIMEDATE, "Timezone", zone.to_variant());
    }

    /// Another program changes the automatic time.
    pub fn switch_elsewhere(&self, on: bool) {
        self.service.set(TIMEDATE_PATH, TIMEDATE, "NTP", on.to_variant());
    }
}
