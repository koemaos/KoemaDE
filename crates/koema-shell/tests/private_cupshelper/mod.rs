//! A fake `cups-pk-helper` for tests, on a private bus: it notes each call and whether the call
//! allowed the interactive authorization, and refuses (as polkit does without the password) or
//! answers an error text when the script says so. Nothing here reaches the helper, or the CUPS, of
//! the machine the tests run on.

use std::sync::{Arc, Mutex};

use glib::variant::ToVariant;

use crate::private_objects::{Behaviour, Interfaces, Properties, Service, Tree};

const NAME: &str = "org.opensuse.CupsPkHelper.Mechanism";

const XML: &str = r#"<node>
<interface name="org.opensuse.CupsPkHelper.Mechanism">
  <method name="PrinterAdd">
    <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
    <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="out"/>
  </method>
  <method name="PrinterSetEnabled">
    <arg type="s" direction="in"/><arg type="b" direction="in"/><arg type="s" direction="out"/>
  </method>
  <method name="PrinterSetAcceptJobs">
    <arg type="s" direction="in"/><arg type="b" direction="in"/><arg type="s" direction="in"/>
    <arg type="s" direction="out"/>
  </method>
  <method name="PrinterDelete">
    <arg type="s" direction="in"/><arg type="s" direction="out"/>
  </method>
</interface>
</node>"#;

#[derive(Default)]
pub struct Script {
    /// What every call is refused with, if anything: the D-Bus error's name.
    pub refused: Option<&'static str>,
    /// What `PrinterAdd` answers with (the service's own error text): empty is success.
    pub answers: String,
    /// What `PrinterSetEnabled` answers with: empty is success.
    pub enable_answers: String,
    /// Each call, as `Method(args…)`.
    pub calls: Vec<String>,
    /// For each call, whether it allowed the interactive authorization.
    pub interactive: Vec<bool>,
}

pub struct Helper {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
}

impl Helper {
    pub fn start(address: &str) -> Self {
        let script = Arc::new(Mutex::new(Script::default()));
        let state = script.clone();
        let behaviour = Behaviour {
            call: Box::new(move |_, call| {
                let mut script = state.lock().unwrap();
                if let Some(name) = script.refused {
                    let text = if name.ends_with("Failed") {
                        "the service broke"
                    } else {
                        "Not Authorized for action: printer-remote-edit"
                    };
                    return call.invocation.return_dbus_error(name, text);
                }
                let args = call.args.print(false).to_string();
                script.calls.push(format!("{}{args}", call.method));
                let answer = match call.method.as_str() {
                    "PrinterAdd" => script.answers.clone(),
                    "PrinterSetEnabled" => script.enable_answers.clone(),
                    _ => String::new(),
                };
                call.invocation.return_value(Some(&(answer,).to_variant()));
            }),
            set: Box::new(|_, _, _, _, _| false),
        };
        let tree = Tree::from([(
            "/".to_owned(),
            Interfaces::from([(NAME.to_owned(), Properties::new())]),
        )]);
        let service = Service::start(address, NAME, "/fake", XML, tree, behaviour);
        let record = script.clone();
        // the filter is in place before the first call can come: the start waits for it
        let (installed, wait) = std::sync::mpsc::channel();
        service.run(move |service| {
            service.connection().add_filter(move |_, message, incoming| {
                if incoming && message.member().is_some_and(|m| m.starts_with("Printer")) {
                    record.lock().unwrap().interactive.push(
                        message
                            .flags()
                            .contains(gio::DBusMessageFlags::ALLOW_INTERACTIVE_AUTHORIZATION),
                    );
                }
                Some(message.clone())
            });
            let _ = installed.send(());
        });
        wait.recv().expect("the filter was installed");
        Self { service, script }
    }
}
