//! A fake BlueZ for tests, on a private bus: one adapter and its devices, with invented names and
//! addresses. What it does when asked to connect, to turn on or to pair is scripted; a pairing
//! calls back the agent that registered, as BlueZ does.
//!
//! No test with the real shell serves an adapter in `off-blocked`: the shell would answer a
//! switch turned on by writing to the machine's own `/dev/rfkill`. That state is for the tests
//! of the source alone, which give it a file of their own.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use glib::variant::{ObjectPath, ToVariant};

use crate::private_objects::{Behaviour, Call, Interfaces, Properties, Service, Tree};

pub const NAME: &str = "org.bluez";
pub const ADAPTER: &str = "/org/bluez/hci0";
const ADAPTER1: &str = "org.bluez.Adapter1";
const DEVICE1: &str = "org.bluez.Device1";
const BATTERY1: &str = "org.bluez.Battery1";
const AGENT_MANAGER1: &str = "org.bluez.AgentManager1";
const AGENT1: &str = "org.bluez.Agent1";
/// Where BlueZ's agent manager is.
pub const MANAGER: &str = "/org/bluez";

const XML: &str = r#"<node>
<interface name="org.bluez.AgentManager1">
  <method name="RegisterAgent">
    <arg type="o" direction="in"/>
    <arg type="s" direction="in"/>
  </method>
  <method name="UnregisterAgent">
    <arg type="o" direction="in"/>
  </method>
  <method name="RequestDefaultAgent">
    <arg type="o" direction="in"/>
  </method>
</interface>
<interface name="org.bluez.Adapter1">
  <property name="Powered" type="b" access="readwrite"/>
  <property name="PowerState" type="s" access="read"/>
  <property name="Discoverable" type="b" access="readwrite"/>
  <property name="Discovering" type="b" access="read"/>
  <method name="StartDiscovery"/>
  <method name="StopDiscovery"/>
  <method name="RemoveDevice">
    <arg type="o" direction="in"/>
  </method>
</interface>
<interface name="org.bluez.Device1">
  <method name="Connect"/>
  <method name="Disconnect"/>
  <method name="Pair"/>
  <method name="CancelPairing"/>
  <property name="Alias" type="s" access="read"/>
  <property name="Name" type="s" access="read"/>
  <property name="Trusted" type="b" access="readwrite"/>
  <property name="Address" type="s" access="read"/>
  <property name="Class" type="u" access="read"/>
  <property name="Icon" type="s" access="read"/>
  <property name="Paired" type="b" access="read"/>
  <property name="Connected" type="b" access="read"/>
  <property name="RSSI" type="n" access="read"/>
</interface>
<interface name="org.bluez.Battery1">
  <property name="Percentage" type="y" access="read"/>
</interface>
</node>"#;

/// What `Connect` does.
#[derive(Clone, PartialEq)]
pub enum Connect {
    Works,
    /// Not answered until the script changes.
    Waits,
    /// Refused with this message.
    Fails(&'static str),
}

/// What `Pair` of a device does; a device not listed pairs with no question.
#[derive(Clone, PartialEq)]
pub enum Pairing {
    Silent,
    /// Asks the agent to confirm this passkey.
    Confirm(u32),
    /// Asks the agent for a PIN, and pairs only for this one.
    Pin(&'static str),
    /// Asks the agent for a passkey, and pairs only for this one.
    Passkey(u32),
    /// Shows this passkey through the agent, and pairs when [`Bluez::finish_display`] says so.
    Display(u32),
    /// Refused with this error (`org.bluez.Error.AuthenticationFailed`).
    Fails(&'static str),
    /// Not answered until `CancelPairing`.
    Waits,
}

pub struct Script {
    pub connect: Connect,
    /// What `Pair` does, by device path.
    pub pairing: HashMap<String, Pairing>,
    /// Devices that appear when a client starts discovery.
    pub appear: Vec<(String, Interfaces)>,
    /// Whether a client may turn the adapter on and off.
    pub power_allowed: bool,
    /// `RemoveDevice` is refused with this message.
    pub remove_fails: Option<&'static str>,
}

/// What the fake saw of the agent and of the adapter, in order.
#[derive(Default)]
pub struct Log {
    /// The agent registered: its sender, its path and its capability.
    pub agent: Option<(String, String, String)>,
    /// Whether the registered agent was made the default one.
    pub default: bool,
    /// `RegisterAgent KeyboardDisplay`, `StartDiscovery`, `Discoverable true`, `Pair <path>`...
    pub events: Vec<String>,
    /// What the agent answered to each of BlueZ's calls: `<method> ok` or `<method> <error>`.
    pub answers: Vec<String>,
    /// Devices whose `Pair` is asked to end.
    cancelled: Vec<String>,
    /// Devices whose displayed code is done with.
    displayed: Vec<String>,
}

pub struct Bluez {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
    pub log: Arc<Mutex<Log>>,
}

/// The path of the device numbered `n`.
pub fn device_path(n: u8) -> String {
    format!("{ADAPTER}/dev_00_00_00_00_00_{n:02X}")
}

/// A device as BlueZ lists it.
pub fn device(alias: &str, icon: &str, paired: bool, connected: bool) -> Interfaces {
    let properties = Properties::from([
        ("Alias".to_owned(), alias.to_variant()),
        ("Icon".to_owned(), icon.to_variant()),
        ("Paired".to_owned(), paired.to_variant()),
        ("Connected".to_owned(), connected.to_variant()),
    ]);
    Interfaces::from([(DEVICE1.to_owned(), properties)])
}

/// `device` with one more property of its `Device1`, as `Address` or `Class`.
pub fn with(mut device: Interfaces, property: &str, value: glib::Variant) -> Interfaces {
    (device.get_mut(DEVICE1).expect("a device")).insert(property.to_owned(), value);
    device
}

/// What a device that tells its battery adds to its object.
pub fn battery(percentage: u8) -> Properties {
    Properties::from([("Percentage".to_owned(), percentage.to_variant())])
}

impl Bluez {
    /// The device `n` tells its battery, or stops telling it.
    pub fn set_battery(&self, n: u8, percentage: Option<u8>) {
        let path = device_path(n);
        match percentage {
            Some(percentage) => self.service.add_interface(&path, BATTERY1, battery(percentage)),
            None => self.service.remove_interface(&path, BATTERY1),
        }
    }

    /// An adapter in `state`, as BlueZ lists it.
    pub fn adapter(state: &str) -> Interfaces {
        adapter(state)
    }
}

fn adapter(state: &str) -> Interfaces {
    let properties = Properties::from([
        ("Powered".to_owned(), (state == "on").to_variant()),
        ("PowerState".to_owned(), state.to_variant()),
        ("Discoverable".to_owned(), false.to_variant()),
        ("Discovering".to_owned(), false.to_variant()),
    ]);
    Interfaces::from([(ADAPTER1.to_owned(), properties)])
}

impl Bluez {
    /// BlueZ on the bus at `address`: an adapter in `power_state` (`on`, `off`, `off-blocked`),
    /// or none, and `devices`, the first at [`device_path`]`(1)`.
    pub fn start(address: &str, power_state: Option<&str>, devices: Vec<Interfaces>) -> Self {
        let mut tree = Tree::new();
        tree.insert(
            MANAGER.to_owned(),
            Interfaces::from([(AGENT_MANAGER1.to_owned(), Properties::new())]),
        );
        if let Some(state) = power_state {
            tree.insert(ADAPTER.to_owned(), adapter(state));
        }
        for (n, device) in devices.into_iter().enumerate() {
            tree.insert(device_path(n as u8 + 1), device);
        }
        let script = Arc::new(Mutex::new(Script {
            connect: Connect::Works,
            pairing: HashMap::new(),
            appear: Vec::new(),
            power_allowed: true,
            remove_fails: None,
        }));
        let log = Arc::new(Mutex::new(Log::default()));
        let (on_call, on_set) = (script.clone(), script.clone());
        let (call_log, set_log) = (log.clone(), log.clone());
        let behaviour = Behaviour {
            call: Box::new(move |service, call| answer(service, call, on_call.clone(), call_log.clone())),
            set: Box::new(move |service, path, _, property, value| match property {
                "Powered" if on_set.lock().unwrap().power_allowed => {
                    let state = if value.get::<bool>() == Some(true) {
                        "on"
                    } else {
                        "off"
                    };
                    service.set(path, ADAPTER1, "PowerState", state.to_variant());
                    true
                }
                "Discoverable" | "Trusted" => {
                    let on = value.get::<bool>() == Some(true);
                    let event = match property {
                        "Trusted" => format!("Trusted {path}"),
                        _ => format!("Discoverable {on}"),
                    };
                    set_log.lock().unwrap().events.push(event);
                    true
                }
                _ => false,
            }),
        };
        Self {
            service: Service::start(address, NAME, "/", XML, tree, behaviour),
            script,
            log,
        }
    }

    pub fn connected(&self, n: u8) -> bool {
        let connected = self.service.get(&device_path(n), DEVICE1, "Connected");
        connected.and_then(|connected| connected.get::<bool>()) == Some(true)
    }

    pub fn powered(&self) -> bool {
        let powered = self.service.get(ADAPTER, ADAPTER1, "Powered");
        powered.and_then(|powered| powered.get::<bool>()) == Some(true)
    }

    /// How the device `n` pairs.
    pub fn pairing(&self, n: u8, pairing: Pairing) {
        (self.script.lock().unwrap().pairing).insert(device_path(n), pairing);
    }

    /// What the fake saw so far, in order.
    pub fn events(&self) -> Vec<String> {
        self.log.lock().unwrap().events.clone()
    }

    /// What the agent answered to BlueZ's calls so far.
    pub fn answers(&self) -> Vec<String> {
        self.log.lock().unwrap().answers.clone()
    }

    /// Whether an agent is registered, and is the default one.
    pub fn agent(&self) -> (bool, bool) {
        let log = self.log.lock().unwrap();
        (log.agent.is_some(), log.default)
    }

    /// Where the registered agent is: its connection's unique name and its object.
    pub fn agent_at(&self) -> Option<(String, String)> {
        let log = self.log.lock().unwrap();
        (log.agent.as_ref()).map(|(sender, path, _)| (sender.clone(), path.clone()))
    }

    pub fn discovering(&self) -> bool {
        let discovering = self.service.get(ADAPTER, ADAPTER1, "Discovering");
        discovering.and_then(|discovering| discovering.get::<bool>()) == Some(true)
    }

    /// BlueZ's `DiscoverableTimeout` running out: the adapter hidden again by itself.
    pub fn discoverable_times_out(&self) {
        self.service
            .set(ADAPTER, ADAPTER1, "Discoverable", false.to_variant());
    }

    pub fn discoverable(&self) -> bool {
        let discoverable = self.service.get(ADAPTER, ADAPTER1, "Discoverable");
        discoverable.and_then(|discoverable| discoverable.get::<bool>()) == Some(true)
    }

    /// Another program makes the adapter visible, or not.
    pub fn set_discoverable(&self, on: bool) {
        self.service
            .set(ADAPTER, ADAPTER1, "Discoverable", on.to_variant());
    }

    /// The code shown for the device `n` is done with: its pairing goes on.
    pub fn finish_display(&self, n: u8) {
        self.log.lock().unwrap().displayed.push(device_path(n));
    }

    /// A device `n` that starts a pairing with no code: the agent is asked to authorize it.
    pub fn incoming_authorization(&self, n: u8) {
        let device = device_path(n);
        let log = self.log.clone();
        self.service.run(move |service| {
            let service = service.clone();
            glib::spawn_future_local(async move {
                ask_agent(
                    &service,
                    &log,
                    "RequestAuthorization",
                    (object(&device),).to_variant(),
                )
                .await
                .ok();
            });
        });
    }

    /// BlueZ calls the agent's `method` (`Release`, `Cancel`) with nothing but the device.
    pub fn tell_agent(&self, method: &'static str) {
        let log = self.log.clone();
        self.service.run(move |service| {
            let service = service.clone();
            glib::spawn_future_local(async move {
                let _ = ask_agent(&service, &log, method, ().to_variant()).await;
            });
        });
    }

    /// BlueZ asks the agent to authorize a service of the device `n`.
    pub fn authorize_service(&self, n: u8, uuid: &'static str) {
        let device = device_path(n);
        let log = self.log.clone();
        self.service.run(move |service| {
            let service = service.clone();
            glib::spawn_future_local(async move {
                let params = (object(&device), uuid).to_variant();
                let _ = ask_agent(&service, &log, "AuthorizeService", params).await;
            });
        });
    }

    /// The adapter changes by itself, as when another program turns it on or off.
    pub fn set_power_state(&self, state: &str) {
        self.service
            .set(ADAPTER, ADAPTER1, "PowerState", state.to_variant());
        self.service
            .set(ADAPTER, ADAPTER1, "Powered", (state == "on").to_variant());
    }
}

fn object(path: &str) -> ObjectPath {
    ObjectPath::try_from(path.to_owned()).expect("an object path")
}

/// BlueZ calls the registered agent's `method`; the error's name when it is refused. What the
/// agent answered is kept in the log.
async fn ask_agent(
    service: &Service,
    log: &Arc<Mutex<Log>>,
    method: &str,
    params: glib::Variant,
) -> Result<glib::Variant, String> {
    let agent = log.lock().unwrap().agent.clone();
    let Some((sender, path, _)) = agent else {
        return Err("no agent".to_owned());
    };
    let reply = service
        .connection()
        .call_future(
            Some(&sender),
            &path,
            AGENT1,
            method,
            Some(&params),
            None,
            gio::DBusCallFlags::NONE,
            20_000,
        )
        .await;
    let reply = reply.map_err(|error| {
        gio::DBusError::remote_error(&error)
            .map(|name| name.to_string())
            .unwrap_or_else(|| error.message().to_owned())
    });
    let said = match &reply {
        Ok(_) => "ok".to_owned(),
        Err(name) => name.clone(),
    };
    log.lock().unwrap().answers.push(format!("{method} {said}"));
    reply
}

/// What `Pair` of the device at `path` does by its script, and how it ends.
async fn pair(service: Service, log: Arc<Mutex<Log>>, path: String, pairing: Pairing) -> Result<(), String> {
    let device = object(&path);
    // what was said of an earlier pairing of this device is not about this one
    {
        let mut log = log.lock().unwrap();
        log.cancelled.retain(|cancelled| *cancelled != path);
        log.displayed.retain(|displayed| *displayed != path);
    }
    // as a real BlueZ 5.88 does (seen in a VM): an agent's Rejected fails the pairing with
    // AuthenticationFailed, the same as a code that does not match
    let refused = |name: String| match name.as_str() {
        "org.bluez.Error.Canceled" => "org.bluez.Error.AuthenticationCanceled".to_owned(),
        _ => "org.bluez.Error.AuthenticationFailed".to_owned(),
    };
    // until the code shown is done with (true) or the pairing is cancelled (false)
    let wait = || {
        let (log, path) = (log.clone(), path.clone());
        async move {
            loop {
                {
                    let log = log.lock().unwrap();
                    if log.displayed.contains(&path) {
                        return true;
                    }
                    if log.cancelled.contains(&path) {
                        return false;
                    }
                }
                glib::timeout_future(Duration::from_millis(5)).await;
            }
        }
    };
    match pairing {
        Pairing::Silent => Ok(()),
        Pairing::Fails(error) => Err(error.to_owned()),
        Pairing::Confirm(passkey) => {
            let params = (device, passkey).to_variant();
            ask_agent(&service, &log, "RequestConfirmation", params)
                .await
                .map(|_| ())
                .map_err(refused)
        }
        Pairing::Pin(expected) => {
            let reply = ask_agent(&service, &log, "RequestPinCode", (device,).to_variant()).await;
            match reply.map_err(refused)?.get::<(String,)>() {
                Some((pin,)) if pin == expected => Ok(()),
                _ => Err("org.bluez.Error.AuthenticationFailed".to_owned()),
            }
        }
        Pairing::Passkey(expected) => {
            let reply = ask_agent(&service, &log, "RequestPasskey", (device,).to_variant()).await;
            match reply.map_err(refused)?.get::<(u32,)>() {
                Some((passkey,)) if passkey == expected => Ok(()),
                _ => Err("org.bluez.Error.AuthenticationFailed".to_owned()),
            }
        }
        Pairing::Display(passkey) => {
            let params = (device, passkey, 0u16).to_variant();
            let _ = ask_agent(&service, &log, "DisplayPasskey", params).await;
            let done = wait().await;
            // BlueZ ends what it showed
            let _ = ask_agent(&service, &log, "Cancel", ().to_variant()).await;
            if done {
                Ok(())
            } else {
                Err("org.bluez.Error.AuthenticationCanceled".to_owned())
            }
        }
        Pairing::Waits => {
            wait().await;
            Err("org.bluez.Error.AuthenticationCanceled".to_owned())
        }
    }
}

fn answer(service: &Service, call: Call, script: Arc<Mutex<Script>>, log: Arc<Mutex<Log>>) {
    let connect = script.lock().unwrap().connect.clone();
    let said = |event: String| log.lock().unwrap().events.push(event);
    match (call.method.as_str(), connect) {
        ("RegisterAgent", _) => {
            let (path, capability) = (call.args.child_value(0), call.args.child_value(1));
            let mut kept = log.lock().unwrap();
            if kept.agent.is_some() {
                return call
                    .invocation
                    .return_dbus_error("org.bluez.Error.AlreadyExists", "");
            }
            let capability = capability.str().unwrap_or_default().to_owned();
            kept.events.push(format!("RegisterAgent {capability}"));
            let sender = call.invocation.sender().map(|sender| sender.to_string());
            kept.agent = Some((
                sender.unwrap_or_default(),
                path.str().unwrap_or_default().to_owned(),
                capability,
            ));
            call.invocation.return_value(None);
        }
        ("RequestDefaultAgent", _) => {
            let mut kept = log.lock().unwrap();
            if kept.agent.is_none() {
                return call
                    .invocation
                    .return_dbus_error("org.bluez.Error.DoesNotExist", "");
            }
            kept.default = true;
            kept.events.push("RequestDefaultAgent".to_owned());
            call.invocation.return_value(None);
        }
        ("UnregisterAgent", _) => {
            let mut kept = log.lock().unwrap();
            if kept.agent.take().is_none() {
                return call
                    .invocation
                    .return_dbus_error("org.bluez.Error.DoesNotExist", "");
            }
            kept.default = false;
            kept.events.push("UnregisterAgent".to_owned());
            call.invocation.return_value(None);
        }
        ("StartDiscovery", _) => {
            said("StartDiscovery".to_owned());
            service.set(&call.path, ADAPTER1, "Discovering", true.to_variant());
            // BlueZ keeps what it found: a second discovery finds them again, not anew
            for (path, device) in script.lock().unwrap().appear.clone() {
                if !service.tree().contains_key(&path) {
                    service.add(&path, device);
                }
            }
            call.invocation.return_value(None);
        }
        ("StopDiscovery", _) => {
            said("StopDiscovery".to_owned());
            service.set(&call.path, ADAPTER1, "Discovering", false.to_variant());
            call.invocation.return_value(None);
        }
        ("CancelPairing", _) => {
            said("CancelPairing".to_owned());
            log.lock().unwrap().cancelled.push(call.path.clone());
            call.invocation.return_value(None);
        }
        ("Pair", _) => {
            said(format!("Pair {}", call.path));
            let pairing = script.lock().unwrap().pairing.get(&call.path).cloned();
            let (service, path) = (service.clone(), call.path.clone());
            glib::spawn_future_local(async move {
                let ended = pair(
                    service.clone(),
                    log,
                    path.clone(),
                    pairing.unwrap_or(Pairing::Silent),
                )
                .await;
                match ended {
                    Ok(()) => {
                        service.set(&path, DEVICE1, "Paired", true.to_variant());
                        call.invocation.return_value(None);
                    }
                    Err(error) => call.invocation.return_dbus_error(&error, "refused"),
                }
            });
        }
        ("RemoveDevice", _) => {
            if let Some(message) = script.lock().unwrap().remove_fails {
                return call
                    .invocation
                    .return_dbus_error("org.bluez.Error.Failed", message);
            }
            let device = call.args.child_value(0);
            service.remove(device.str().unwrap_or_default());
            call.invocation.return_value(None);
        }
        ("Disconnect", _) => {
            service.set(&call.path, DEVICE1, "Connected", false.to_variant());
            call.invocation.return_value(None);
        }
        ("Connect", Connect::Works) => {
            service.set(&call.path, DEVICE1, "Connected", true.to_variant());
            call.invocation.return_value(None);
        }
        ("Connect", Connect::Fails(message)) => {
            (call.invocation).return_dbus_error("org.bluez.Error.Failed", message);
        }
        // asked again when the script may have changed; on this thread's own context
        ("Connect", Connect::Waits) => {
            let service = service.clone();
            glib::spawn_future_local(async move {
                glib::timeout_future(Duration::from_millis(5)).await;
                answer(&service, call, script, log);
            });
        }
        _ => (call.invocation).return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", &call.method),
    }
}
