//! A fake notification service for tests, on a private session bus: it keeps what it is told to
//! show (the title and the body), so that a test can read how a task of the Fila ended while its
//! window was closed. No test reaches the notifications of the machine it runs on.

use std::sync::{Arc, Mutex};

use glib::variant::ToVariant;

use crate::private_objects::{Behaviour, Interfaces, Service, Tree};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

const XML: &str = r#"<node>
<interface name="org.freedesktop.Notifications">
  <method name="GetCapabilities"><arg type="as" name="capabilities" direction="out"/></method>
  <method name="GetServerInformation">
    <arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/>
  </method>
  <method name="Notify">
    <arg type="s" name="app_name" direction="in"/>
    <arg type="u" name="replaces_id" direction="in"/>
    <arg type="s" name="app_icon" direction="in"/>
    <arg type="s" name="summary" direction="in"/>
    <arg type="s" name="body" direction="in"/>
    <arg type="as" name="actions" direction="in"/>
    <arg type="a{sv}" name="hints" direction="in"/>
    <arg type="i" name="expire_timeout" direction="in"/>
    <arg type="u" name="id" direction="out"/>
  </method>
  <method name="CloseNotification"><arg type="u" name="id" direction="in"/></method>
</interface>
</node>"#;

pub struct Notifications {
    pub service: Service,
    shown: Arc<Mutex<Vec<(String, String)>>>,
}

impl Notifications {
    pub fn start(address: &str) -> Self {
        let shown: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        let kept = shown.clone();
        let behaviour = Behaviour {
            call: Box::new(move |_, call| match call.method.as_str() {
                "GetCapabilities" => call.invocation.return_value(Some(&(vec!["body".to_owned()],).to_variant())),
                "GetServerInformation" => call.invocation.return_value(Some(
                    &("fake".to_owned(), "koema".to_owned(), "1".to_owned(), "1.2".to_owned()).to_variant(),
                )),
                "Notify" => {
                    let text = |at: usize| call.args.child_value(at).get::<String>().unwrap_or_default();
                    let mut shown = kept.lock().unwrap();
                    shown.push((text(3), text(4)));
                    call.invocation.return_value(Some(&(shown.len() as u32,).to_variant()));
                }
                _ => call.invocation.return_value(None),
            }),
            set: Box::new(|_, _, _, _, _| false),
        };
        let mut tree = Tree::new();
        tree.insert(PATH.to_owned(), Interfaces::from([(NAME.to_owned(), Default::default())]));
        let service = Service::start(address, NAME, PATH, XML, tree, behaviour);
        Self { service, shown }
    }

    /// What was shown so far, `(title, body)`.
    pub fn shown(&self) -> Vec<(String, String)> {
        self.shown.lock().unwrap().clone()
    }
}
