//! A fake `systemd-localed` for tests, on a private bus: it keeps the `LANG` it is asked for,
//! notes how the asking was made, and refuses when the script says so. No test reaches the service
//! of the machine it runs on: a language chosen in a test must never change this computer's.

use std::sync::{Arc, Mutex};

use glib::variant::ToVariant;

use crate::private_objects::{Behaviour, Interfaces, Properties, Service, Tree};

const LOCALE1: &str = "org.freedesktop.locale1";
const LOCALE1_PATH: &str = "/org/freedesktop/locale1";

const XML: &str = r#"<node>
<interface name="org.freedesktop.locale1">
  <method name="SetLocale">
    <arg name="locale" type="as" direction="in"/>
    <arg name="interactive" type="b" direction="in"/>
  </method>
  <property name="Locale" type="as" access="read"/>
</interface>
</node>"#;

#[derive(Default)]
pub struct Script {
    /// What a change is refused with, if anything: the D-Bus error's name.
    pub refused: Option<&'static str>,
    /// The locale lines of each change asked, refused or not.
    pub changes: Vec<Vec<String>>,
    /// For each change asked, whether the call allowed the interactive authorization.
    pub interactive: Vec<bool>,
}

pub struct Locale1 {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
}

impl Locale1 {
    /// The service on the bus at `address`, with the system in the language `lang`.
    pub fn start(address: &str, lang: &str) -> Self {
        Self::start_with(address, vec![format!("LANG={lang}")])
    }

    /// The service with `locale` as its `Locale` property (`KEY=value` lines).
    pub fn start_with(address: &str, locale: Vec<String>) -> Self {
        let script = Arc::new(Mutex::new(Script::default()));
        let state = script.clone();
        let behaviour = Behaviour {
            call: Box::new(move |service, call| match call.method.as_str() {
                "SetLocale" => {
                    let sent = call.args.child_value(0).get::<Vec<String>>().unwrap();
                    let mut script = state.lock().unwrap();
                    script.changes.push(sent.clone());
                    if let Some(name) = script.refused {
                        return call.invocation.return_dbus_error(name, "refused by the script");
                    }
                    drop(script);
                    // as systemd-localed does (locale_context_merge): a variable that is not
                    // sent keeps what the service had
                    let key = |line: &str| line.split('=').next().unwrap_or_default().to_owned();
                    let mut locale = service
                        .get(&call.path, LOCALE1, "Locale")
                        .and_then(|value| value.get::<Vec<String>>())
                        .unwrap_or_default();
                    locale.retain(|line| !sent.iter().any(|new| key(new) == key(line)));
                    locale.extend(sent);
                    service.set(&call.path, LOCALE1, "Locale", locale.to_variant());
                    call.invocation.return_value(None);
                }
                other => call
                    .invocation
                    .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", other),
            }),
            set: Box::new(|_, _, _, _, _| false),
        };
        let properties = Properties::from([("Locale".to_owned(), locale.to_variant())]);
        let tree = Tree::from([(
            LOCALE1_PATH.to_owned(),
            Interfaces::from([(LOCALE1.to_owned(), properties)]),
        )]);
        let service = Service::start(address, LOCALE1, "/fake", XML, tree, behaviour);
        let record = script.clone();
        service.run(move |service| {
            service.connection().add_filter(move |_, message, incoming| {
                if incoming && message.member().as_deref() == Some("SetLocale") {
                    record.lock().unwrap().interactive.push(
                        message
                            .flags()
                            .contains(gio::DBusMessageFlags::ALLOW_INTERACTIVE_AUTHORIZATION),
                    );
                }
                Some(message.clone())
            });
        });
        Self { service, script }
    }

    /// The `LANG` the service has now.
    pub fn lang(&self) -> String {
        let locale = self
            .service
            .get(LOCALE1_PATH, LOCALE1, "Locale")
            .unwrap()
            .get::<Vec<String>>()
            .unwrap();
        locale
            .iter()
            .find_map(|line| line.strip_prefix("LANG="))
            .unwrap_or_default()
            .to_owned()
    }
}
