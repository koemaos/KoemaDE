//! A fake logind for tests, on a private bus: it says what is free, as scripted, and records
//! what it was asked to do, doing nothing. No test reaches the logind of the machine it runs
//! on: a click on Desligar in a test must never power the computer off.

use std::{
    io::Read,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use gio::prelude::UnixFDListExtManual;
use glib::variant::ToVariant;

use crate::private_objects::{Behaviour, Call, Interfaces, Properties, Service, Tree};

pub const NAME: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
/// The caller's own session, as the real logind names it.
const SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const SESSION: &str = "org.freedesktop.login1.Session";
/// What the real logind answers to for the caller's own session.
const SESSION_SELF_PATH: &str = "/org/freedesktop/login1/session/self";

const XML: &str = r#"<node>
<interface name="org.freedesktop.login1.Manager">
  <method name="CanSuspend"><arg type="s" direction="out"/></method>
  <method name="CanReboot"><arg type="s" direction="out"/></method>
  <method name="CanPowerOff"><arg type="s" direction="out"/></method>
  <method name="Suspend"><arg type="b" direction="in"/></method>
  <method name="Reboot"><arg type="b" direction="in"/></method>
  <method name="PowerOff"><arg type="b" direction="in"/></method>
  <method name="Inhibit">
    <arg type="s" direction="in"/><arg type="s" direction="in"/>
    <arg type="s" direction="in"/><arg type="s" direction="in"/>
    <arg type="h" direction="out"/>
  </method>
  <method name="GetSessionByPID"><arg type="u" direction="in"/><arg type="o" direction="out"/></method>
</interface>
<interface name="org.freedesktop.login1.Session">
  <method name="SetLockedHint"><arg type="b" direction="in"/></method>
  <method name="Terminate"/>
  <method name="SetBrightness">
    <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="u" direction="in"/>
  </method>
</interface>
</node>"#;

pub struct Script {
    /// logind's answers: `yes`, `challenge`, `no`, `na`, `inhibited`.
    pub can_suspend: &'static str,
    pub can_reboot: &'static str,
    pub can_power_off: &'static str,
    /// What an action is refused with, if anything.
    pub refused: Option<&'static str>,
    /// The folder of backlights `SetBrightness` writes into, as the real one writes into
    /// `/sys/class/backlight`; without one, no device is found.
    pub backlights: Option<PathBuf>,
    /// Whether the session is the one in front: only that one may change the brightness.
    pub in_foreground: bool,
    /// While set, a change of brightness is not answered: the real one answers only once the
    /// write is done, and a backlight can be slow to write.
    pub brightness_waits: bool,
}

/// Each `Inhibit` asked, with the end of its file that the fake keeps.
type Inhibited = Arc<Mutex<Vec<(Vec<String>, UnixStream)>>>;

pub struct Logind {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
    acted: Arc<Mutex<Vec<(String, bool)>>>,
    dimmed: Arc<Mutex<Vec<(String, String, u32)>>>,
    /// Each `SetLockedHint` of the session, in order.
    hints: Arc<Mutex<Vec<bool>>>,
    /// What each `Inhibit` was asked (what, who, why, mode), and the end of its file that stays
    /// here: it reads end of file once the client lets go of the inhibitor.
    inhibited: Inhibited,
}

impl Logind {
    /// logind on the bus at `address`, with every action free.
    pub fn start(address: &str) -> Self {
        let script = Arc::new(Mutex::new(Script {
            can_suspend: "yes",
            can_reboot: "yes",
            can_power_off: "yes",
            refused: None,
            backlights: None,
            in_foreground: true,
            brightness_waits: false,
        }));
        let acted: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let dimmed: Arc<Mutex<Vec<(String, String, u32)>>> = Arc::default();
        let inhibited = Inhibited::default();
        let hints: Arc<Mutex<Vec<bool>>> = Arc::default();
        let record_hints = hints.clone();
        let (on_call, record, record_dimmed, record_inhibited) =
            (script.clone(), acted.clone(), dimmed.clone(), inhibited.clone());
        let behaviour = Behaviour {
            call: Box::new(move |_, call| {
                if call.method == "SetBrightness" {
                    let asked = call
                        .args
                        .get::<(String, String, u32)>()
                        .expect("two names and a value");
                    record_dimmed.lock().unwrap().push(asked);
                    return dim(call, on_call.clone());
                }
                if call.method == "SetLockedHint" {
                    let (locked,) = call.args.get::<(bool,)>().expect("one boolean");
                    record_hints.lock().unwrap().push(locked);
                    return call.invocation.return_value(None);
                }
                if call.method == "Inhibit" {
                    let (what, who, why, mode) = call
                        .args
                        .get::<(String, String, String, String)>()
                        .expect("four strings");
                    let (kept, given) = UnixStream::pair().unwrap();
                    kept.set_nonblocking(true).unwrap();
                    record_inhibited
                        .lock()
                        .unwrap()
                        .push((vec![what, who, why, mode], kept));
                    let files = gio::UnixFDList::new();
                    let index = files.append(&given).unwrap();
                    let reply = (glib::variant::Handle(index),).to_variant();
                    return call
                        .invocation
                        .return_value_with_unix_fd_list(Some(&reply), Some(&files));
                }
                if call.method == "Terminate" {
                    // recorded, never done: the one who asks is a program of the test
                    record.lock().unwrap().push((call.method.clone(), false));
                    return match on_call.lock().unwrap().refused {
                        Some(message) => (call.invocation)
                            .return_dbus_error("org.freedesktop.login1.NoSuchSession", message),
                        None => call.invocation.return_value(None),
                    };
                }
                if call.method == "GetSessionByPID" {
                    let path = glib::variant::ObjectPath::try_from(SESSION_PATH.to_owned()).unwrap();
                    return call.invocation.return_value(Some(&(path,).to_variant()));
                }
                let script = on_call.lock().unwrap();
                let says = |answer: &str| {
                    call.invocation
                        .clone()
                        .return_value(Some(&(answer,).to_variant()))
                };
                match call.method.as_str() {
                    "CanSuspend" => says(script.can_suspend),
                    "CanReboot" => says(script.can_reboot),
                    "CanPowerOff" => says(script.can_power_off),
                    "Suspend" | "Reboot" | "PowerOff" => {
                        let (interactive,) = call.args.get::<(bool,)>().expect("one boolean");
                        record.lock().unwrap().push((call.method.clone(), interactive));
                        match script.refused {
                            Some(message) => (call.invocation)
                                .return_dbus_error("org.freedesktop.login1.OperationInProgress", message),
                            None => call.invocation.return_value(None),
                        }
                    }
                    _ => (call.invocation)
                        .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", &call.method),
                }
            }),
            set: Box::new(|_, _, _, _, _| false),
        };
        let manager = Interfaces::from([(MANAGER.to_owned(), Properties::new())]);
        let session = Interfaces::from([(SESSION.to_owned(), Properties::new())]);
        let tree = Tree::from([
            (PATH.to_owned(), manager),
            (SESSION_PATH.to_owned(), session.clone()),
            (SESSION_SELF_PATH.to_owned(), session),
        ]);
        // the fake's list of objects, which logind does not have, is out of the way
        let service = Service::start(address, NAME, "/fake", XML, tree, behaviour);
        Self {
            service,
            script,
            acted,
            dimmed,
            hints,
            inhibited,
        }
    }

    /// What each `Inhibit` was asked, in order: what, who, why and the mode.
    pub fn inhibitions(&self) -> Vec<Vec<String>> {
        self.inhibited
            .lock()
            .unwrap()
            .iter()
            .map(|(asked, _)| asked.clone())
            .collect()
    }

    /// How many inhibitors are still held: a client that let go of one closed its file.
    pub fn inhibitors_held(&self) -> usize {
        let mut held = self.inhibited.lock().unwrap();
        let open = |(_, kept): &mut (Vec<String>, UnixStream)| matches!(kept.read(&mut [0u8; 1]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock);
        held.iter_mut()
            .filter_map(|entry| open(entry).then_some(()))
            .count()
    }

    /// logind asks for the lock of the session (`loginctl lock-session`).
    pub fn lock_session(&self) {
        self.service.signal(SESSION_PATH, SESSION, "Lock", None);
    }

    /// Each `SetLockedHint` the session was told, in order.
    pub fn locked_hints(&self) -> Vec<bool> {
        self.hints.lock().unwrap().clone()
    }

    /// The computer is about to sleep, or has woken.
    pub fn prepare_for_sleep(&self, going: bool) {
        self.service
            .signal(PATH, MANAGER, "PrepareForSleep", Some((going,).to_variant()));
    }

    /// Each brightness it was asked for, in order: the subsystem, the device and the value.
    pub fn dimmed(&self) -> Vec<(String, String, u32)> {
        self.dimmed.lock().unwrap().clone()
    }

    /// What it was asked to do, in order: the method, and whether with interaction.
    pub fn acted(&self) -> Vec<(String, bool)> {
        self.acted.lock().unwrap().clone()
    }
}

/// Answers `SetBrightness`: refused for what the real one refuses, written where it writes,
/// and held back while the script says to wait.
fn dim(call: Call, script: Arc<Mutex<Script>>) {
    if script.lock().unwrap().brightness_waits {
        // asked again when the script may have changed; on this thread's own context
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(5)).await;
            dim(call, script);
        });
        return;
    }
    let script = script.lock().unwrap();
    let (subsystem, name, value) = call
        .args
        .get::<(String, String, u32)>()
        .expect("two names and a value");
    let refuse = |error: &str, message: &str| call.invocation.clone().return_dbus_error(error, message);
    let file = (script.backlights.as_ref()).map(|folder| folder.join(&name).join("brightness"));
    if !["backlight", "leds"].contains(&subsystem.as_str()) {
        refuse(
            "org.freedesktop.DBus.Error.NotSupported",
            "Subsystem type not supported",
        );
    } else if name.is_empty() || name.contains('/') || name.starts_with('.') {
        refuse(
            "org.freedesktop.DBus.Error.InvalidArgs",
            "Not a valid device name, refusing.",
        );
    } else if !script.in_foreground {
        refuse(
            "org.freedesktop.login1.NotYourDevice",
            "Session is not in foreground, refusing.",
        );
    } else if let Some(file) = file.filter(|file| subsystem == "backlight" && file.exists()) {
        std::fs::write(file, format!("{value}\n")).unwrap();
        call.invocation.return_value(None);
    } else {
        refuse(
            "org.freedesktop.DBus.Error.FileNotFound",
            "Failed to open device: No such device",
        );
    }
}
