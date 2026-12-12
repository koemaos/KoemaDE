//! A fake NetworkManager for tests, on a private bus: its objects listed where the real one
//! lists them, with the real one's types, and invented networks. What it does when asked to
//! connect, to switch the Wi-Fi or what a caller may do is scripted.
//!
//! A connection is asked and answered at once; what becomes of it shows later on the objects,
//! as with the real service.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use glib::{
    Variant, VariantTy,
    variant::{ObjectPath, ToVariant},
};

use crate::private_objects::{Behaviour, Call, Interfaces, Properties, Service, Tree};

pub const NAME: &str = "org.freedesktop.NetworkManager";
pub const MANAGER: &str = "/org/freedesktop/NetworkManager";
/// The Wi-Fi device, the second of the machine.
pub const WIFI: &str = "/org/freedesktop/NetworkManager/Devices/2";
/// The cable's device, the first of the machine.
pub const WIRED: &str = "/org/freedesktop/NetworkManager/Devices/1";
/// Before [`WIFI`] in NetworkManager's order, as the first radio of a machine may be.
pub const UNMANAGED_WIFI: &str = "/org/freedesktop/NetworkManager/Devices/0";
const CABLE: &str = "org.freedesktop.NetworkManager.Device.Wired";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const SAVED: &str = "org.freedesktop.NetworkManager.Settings.Connection";

const XML: &str = r#"<node>
<interface name="org.freedesktop.NetworkManager">
  <method name="ActivateConnection">
    <arg type="o" direction="in"/><arg type="o" direction="in"/><arg type="o" direction="in"/>
    <arg type="o" direction="out"/>
  </method>
  <method name="AddAndActivateConnection">
    <arg type="a{sa{sv}}" direction="in"/><arg type="o" direction="in"/><arg type="o" direction="in"/>
    <arg type="o" direction="out"/><arg type="o" direction="out"/>
  </method>
  <method name="DeactivateConnection"><arg type="o" direction="in"/></method>
  <method name="GetPermissions"><arg type="a{ss}" direction="out"/></method>
  <signal name="CheckPermissions"/>
  <property name="WirelessEnabled" type="b" access="readwrite"/>
  <property name="WirelessHardwareEnabled" type="b" access="read"/>
  <property name="PrimaryConnectionType" type="s" access="read"/>
</interface>
<interface name="org.freedesktop.NetworkManager.Device">
  <method name="Disconnect"/>
  <property name="DeviceType" type="u" access="read"/>
  <property name="Managed" type="b" access="read"/>
  <property name="State" type="u" access="read"/>
  <property name="ActiveConnection" type="o" access="read"/>
  <property name="StateReason" type="(uu)" access="read"/>
  <property name="Ip4Config" type="o" access="read"/>
  <property name="Ip6Config" type="o" access="read"/>
</interface>
<interface name="org.freedesktop.NetworkManager.Device.Wired">
  <property name="Carrier" type="b" access="read"/>
</interface>
<interface name="org.freedesktop.NetworkManager.IP4Config">
  <property name="AddressData" type="aa{sv}" access="read"/>
  <property name="Gateway" type="s" access="read"/>
  <property name="NameserverData" type="aa{sv}" access="read"/>
</interface>
<interface name="org.freedesktop.NetworkManager.IP6Config">
  <property name="AddressData" type="aa{sv}" access="read"/>
  <property name="Gateway" type="s" access="read"/>
  <property name="Nameservers" type="aay" access="read"/>
</interface>
<interface name="org.freedesktop.NetworkManager.Device.Wireless">
  <method name="RequestScan"><arg type="a{sv}" direction="in"/></method>
  <property name="AccessPoints" type="ao" access="read"/>
  <property name="ActiveAccessPoint" type="o" access="read"/>
</interface>
<interface name="org.freedesktop.NetworkManager.AccessPoint">
  <property name="Ssid" type="ay" access="read"/>
  <property name="Strength" type="y" access="read"/>
  <property name="Flags" type="u" access="read"/>
  <property name="WpaFlags" type="u" access="read"/>
  <property name="RsnFlags" type="u" access="read"/>
</interface>
<interface name="org.freedesktop.NetworkManager.Connection.Active">
  <property name="Type" type="s" access="read"/>
  <property name="State" type="u" access="read"/>
  <property name="SpecificObject" type="o" access="read"/>
  <property name="Connection" type="o" access="read"/>
  <property name="Devices" type="ao" access="read"/>
</interface>
<interface name="org.freedesktop.NetworkManager.Settings.Connection">
  <method name="GetSettings"><arg type="a{sa{sv}}" direction="out"/></method>
  <method name="Delete"/>
  <property name="Unsaved" type="b" access="read"/>
</interface>
</node>"#;

/// What becomes of a connection once it is accepted.
#[derive(Clone, PartialEq)]
pub enum Connect {
    Works,
    /// Stays connecting until the script changes.
    Waits,
    /// Accepted, then fails.
    Fails,
    /// Accepted, then fails for NetworkManager's reason numbered so (5: no address came).
    FailsBecause(u32),
    /// Fails for want of the secret before the call is answered: the active connection has come
    /// and gone by the time the client reads the answer, as when the client is slow.
    GoneBeforeReply,
    /// Refused at the call, with this message.
    Refused(&'static str),
}

pub struct Script {
    pub connect: Connect,
    /// Whether a client may switch the Wi-Fi.
    pub switch_allowed: bool,
    /// What `GetPermissions` answers for every action; `None`: it never answers.
    pub permission: Option<&'static str>,
    /// What a scan asked for is refused with, if anything.
    pub scan_refused: Option<&'static str>,
    /// The password of every network that asks one.
    pub password: &'static str,
    /// What `GetPermissions` answers for `settings.modify.system` instead of `permission`.
    pub system_permission: Option<&'static str>,
}

pub struct Nm {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// The access points in range, by number.
    aps: Vec<u32>,
    /// The saved connections, by path, each with its network's name and whether it has a
    /// password.
    saved: HashMap<String, (Vec<u8>, bool)>,
    /// The saved connections that only the user who added them may use.
    own: HashSet<String>,
    /// The settings each new connection was added with.
    added: Vec<Variant>,
    /// The saved connection each activation named, `/` for none.
    activated: Vec<String>,
    next: u32,
}

fn path(value: &str) -> Variant {
    ObjectPath::try_from(value.to_owned())
        .expect("an object path")
        .to_variant()
}

fn paths(values: &[String]) -> Variant {
    Variant::array_from_iter_with_type(VariantTy::OBJECT_PATH, values.iter().map(|value| path(value)))
}

pub fn ap_path(n: u32) -> String {
    format!("/org/freedesktop/NetworkManager/AccessPoint/{n}")
}

/// A dictionary of a list of them, as an `a{sv}`.
fn dictionary(pairs: &[(&str, Variant)]) -> Variant {
    properties(pairs).to_variant()
}

fn dictionaries(entries: impl IntoIterator<Item = Variant>) -> Variant {
    Variant::array_from_iter_with_type(VariantTy::new("a{sv}").unwrap(), entries)
}

fn addressed(address: &str, prefix: u32) -> Variant {
    dictionary(&[("address", address.to_variant()), ("prefix", prefix.to_variant())])
}

fn properties(pairs: &[(&str, Variant)]) -> Properties {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.clone()))
        .collect()
}

/// An access point as NetworkManager lists it; `secured`: WPA2 personal.
pub fn ap(ssid: &[u8], strength: u8, secured: bool) -> Interfaces {
    let flags = if secured { (1u32, PSK) } else { (0, 0) };
    ap_with(ssid, strength, flags.0, 0, flags.1)
}

/// The security flags of a WPA2 personal network: a pair and a group cipher, and the
/// pre-shared key.
pub const PSK: u32 = 0x188;
/// Of a WPA3 personal network that takes nothing older.
pub const SAE: u32 = 0x488;
/// Of a company's network (802.1X).
pub const ENTERPRISE: u32 = 0x288;
/// Of a network encrypted without a password (OWE).
pub const OWE: u32 = 0x888;

/// An access point with these `Flags`, `WpaFlags` and `RsnFlags`.
pub fn ap_with(ssid: &[u8], strength: u8, flags: u32, wpa: u32, rsn: u32) -> Interfaces {
    Interfaces::from([(
        AP.to_owned(),
        properties(&[
            ("Ssid", ssid.to_variant()),
            ("Strength", strength.to_variant()),
            ("Flags", flags.to_variant()),
            ("WpaFlags", wpa.to_variant()),
            ("RsnFlags", rsn.to_variant()),
        ]),
    )])
}

impl Nm {
    /// NetworkManager on the bus at `address`. `wifi`: whether there is a Wi-Fi device, and if
    /// so whether it is switched on; `wired`: whether the machine is on a cable; `aps`: the
    /// access points in range, the first at [`ap_path`]`(1)`; `saved`: the networks with a saved
    /// connection, each its name and whether it is saved with a password.
    pub fn start(
        address: &str,
        wifi: Option<bool>,
        wired: bool,
        aps: Vec<Interfaces>,
        saved: &[(&[u8], bool)],
    ) -> Self {
        let mut tree = Tree::new();
        let mut state = State {
            next: 100,
            ..State::default()
        };
        let manager = properties(&[
            ("WirelessEnabled", (wifi == Some(true)).to_variant()),
            ("WirelessHardwareEnabled", true.to_variant()),
            (
                "PrimaryConnectionType",
                if wired { "802-3-ethernet" } else { "" }.to_variant(),
            ),
        ]);
        tree.insert(MANAGER.to_owned(), Interfaces::from([(NAME.to_owned(), manager)]));
        let device = |kind: u32, state: u32| {
            properties(&[
                ("DeviceType", kind.to_variant()),
                ("Managed", true.to_variant()),
                ("State", state.to_variant()),
                ("ActiveConnection", path("/")),
                ("StateReason", (state, 0u32).to_variant()),
                ("Ip4Config", path("/")),
                ("Ip6Config", path("/")),
            ])
        };
        // a cable, always there, in use or not
        let wired_state = if wired { 100 } else { 20 };
        tree.insert(
            WIRED.to_owned(),
            Interfaces::from([
                (DEVICE.to_owned(), device(1, wired_state)),
                (CABLE.to_owned(), properties(&[("Carrier", wired.to_variant())])),
            ]),
        );
        for (n, interfaces) in aps.into_iter().enumerate() {
            state.aps.push(n as u32 + 1);
            tree.insert(ap_path(n as u32 + 1), interfaces);
        }
        if let Some(on) = wifi {
            let listed: Vec<String> = state.aps.iter().map(|n| ap_path(*n)).collect();
            let wireless = properties(&[
                ("AccessPoints", paths(if on { &listed } else { &[] })),
                ("ActiveAccessPoint", path("/")),
            ]);
            tree.insert(
                WIFI.to_owned(),
                Interfaces::from([
                    (DEVICE.to_owned(), device(2, if on { 30 } else { 20 })),
                    (WIRELESS.to_owned(), wireless),
                ]),
            );
        }
        for (n, (ssid, secured)) in saved.iter().enumerate() {
            let path = format!("/org/freedesktop/NetworkManager/Settings/{}", n + 1);
            let unsaved = properties(&[("Unsaved", false.to_variant())]);
            tree.insert(path.clone(), Interfaces::from([(SAVED.to_owned(), unsaved)]));
            state.saved.insert(path, (ssid.to_vec(), *secured));
        }
        let script = Arc::new(Mutex::new(Script {
            connect: Connect::Works,
            switch_allowed: true,
            permission: Some("yes"),
            scan_refused: None,
            password: "senha-certa",
            system_permission: None,
        }));
        let state = Arc::new(Mutex::new(state));
        let (on_call, on_set, kept, listed) = (script.clone(), script.clone(), state.clone(), state.clone());
        let behaviour = Behaviour {
            call: Box::new(move |service, call| answer(service, call, &on_call, &kept)),
            set: Box::new(move |service, _, _, property, value| {
                if property != "WirelessEnabled" || !on_set.lock().unwrap().switch_allowed {
                    return false;
                }
                // switched off, the device loses its networks; on, it finds them again
                let on = value.get::<bool>() == Some(true);
                let aps: Vec<String> = listed.lock().unwrap().aps.iter().map(|n| ap_path(*n)).collect();
                service.set(WIFI, WIRELESS, "AccessPoints", paths(if on { &aps } else { &[] }));
                service.set(WIFI, DEVICE, "State", if on { 30u32 } else { 20u32 }.to_variant());
                if !on {
                    drop_active(service);
                }
                true
            }),
        };
        Self {
            service: Service::start(address, NAME, "/org/freedesktop", XML, tree, behaviour),
            script,
            state,
        }
    }

    /// A second Wi-Fi device that NetworkManager leaves alone (an access point of its own, or a
    /// device another program runs), listed before the one it manages and with no networks.
    pub fn add_unmanaged_wifi(&self) {
        let device = properties(&[
            ("DeviceType", 2u32.to_variant()),
            ("Managed", false.to_variant()),
            ("State", 10u32.to_variant()),
            ("ActiveConnection", path("/")),
            ("StateReason", (10u32, 0u32).to_variant()),
            ("Ip4Config", path("/")),
            ("Ip6Config", path("/")),
        ]);
        let wireless = properties(&[("AccessPoints", paths(&[])), ("ActiveAccessPoint", path("/"))]);
        self.service.add(
            UNMANAGED_WIFI,
            Interfaces::from([(DEVICE.to_owned(), device), (WIRELESS.to_owned(), wireless)]),
        );
    }

    /// A new access point comes in range, numbered `n`.
    pub fn add_ap(&self, n: u32, interfaces: Interfaces) {
        self.service.add(&ap_path(n), interfaces);
        self.state.lock().unwrap().aps.push(n);
        self.list_aps();
    }

    pub fn remove_ap(&self, n: u32) {
        self.state.lock().unwrap().aps.retain(|ap| *ap != n);
        self.list_aps();
        self.service.remove(&ap_path(n));
    }

    fn list_aps(&self) {
        let aps: Vec<String> = self
            .state
            .lock()
            .unwrap()
            .aps
            .iter()
            .map(|n| ap_path(*n))
            .collect();
        self.service.set(WIFI, WIRELESS, "AccessPoints", paths(&aps));
    }

    pub fn set_strength(&self, n: u32, strength: u8) {
        self.service
            .set(&ap_path(n), AP, "Strength", strength.to_variant());
    }

    /// The access point in use, by path; `/` for none.
    pub fn active_ap(&self) -> String {
        let active = self.service.get(WIFI, WIRELESS, "ActiveAccessPoint");
        active
            .and_then(|path| path.str().map(str::to_owned))
            .unwrap_or_default()
    }

    pub fn wifi_enabled(&self) -> bool {
        let enabled = self.service.get(MANAGER, NAME, "WirelessEnabled");
        enabled.and_then(|enabled| enabled.get::<bool>()) == Some(true)
    }

    /// The settings each new connection was added with, in order.
    pub fn added(&self) -> Vec<Variant> {
        self.state.lock().unwrap().added.clone()
    }

    /// The saved connection each activation named, in order.
    pub fn activated(&self) -> Vec<String> {
        self.state.lock().unwrap().activated.clone()
    }

    /// NetworkManager starts connecting by itself to the access point numbered `n`: such a
    /// connection names no access point of its own, only the device does.
    pub fn connects_by_itself(&self, n: u32) {
        let active = "/org/freedesktop/NetworkManager/ActiveConnection/1";
        let activating = properties(&[
            ("Type", "802-11-wireless".to_variant()),
            ("State", 1u32.to_variant()),
            ("SpecificObject", path("/")),
            ("Connection", path("/org/freedesktop/NetworkManager/Settings/1")),
            ("Devices", paths(&[WIFI.to_owned()])),
        ]);
        self.service
            .add(active, Interfaces::from([(ACTIVE.to_owned(), activating)]));
        self.service
            .set(WIFI, WIRELESS, "ActiveAccessPoint", path(&ap_path(n)));
        self.service.set(WIFI, DEVICE, "State", 40u32.to_variant());
        self.service.set(WIFI, DEVICE, "ActiveConnection", path(active));
    }

    /// How many saved connections there are.
    pub fn saved(&self) -> usize {
        self.state.lock().unwrap().saved.len()
    }

    /// What a caller may do changes: the service says so, to be asked again.
    pub fn permissions_change(&self, permission: Option<&'static str>) {
        self.script.lock().unwrap().permission = permission;
        self.service.signal(MANAGER, NAME, "CheckPermissions", None);
    }

    /// The machine goes on or off its cable.
    pub fn set_wired(&self, wired: bool) {
        let kind = if wired { "802-3-ethernet" } else { "" };
        self.service
            .set(MANAGER, NAME, "PrimaryConnectionType", kind.to_variant());
        self.plug(wired, wired);
    }

    /// The cable is plugged in or not, and its connection up or not.
    pub fn plug(&self, carrier: bool, up: bool) {
        self.service.set(WIRED, CABLE, "Carrier", carrier.to_variant());
        let state = if up {
            100u32
        } else if carrier {
            30
        } else {
            20
        };
        self.service.set(WIRED, DEVICE, "State", state.to_variant());
    }

    /// The machine has no cable's device at all.
    pub fn remove_cable(&self) {
        self.service.remove(WIRED);
    }

    /// The `device`'s IPv4 configuration is this: one address with its prefix, a router and
    /// the servers.
    pub fn give_ipv4(&self, device: &str, address: &str, prefix: u32, gateway: &str, dns: &[&str]) {
        let servers = dns.iter().map(|dns| dictionary(&[("address", dns.to_variant())]));
        let config = properties(&[
            ("AddressData", dictionaries([addressed(address, prefix)])),
            ("Gateway", gateway.to_variant()),
            ("NameserverData", dictionaries(servers)),
        ]);
        self.give(device, "Ip4Config", "IP4Config", config);
    }

    /// The same for IPv6, the servers as the 16 bytes each of them is.
    pub fn give_ipv6(&self, device: &str, address: &str, prefix: u32, gateway: &str, dns: &[[u8; 16]]) {
        let servers = dns.iter().map(|dns| dns.to_vec().to_variant());
        let config = properties(&[
            ("AddressData", dictionaries([addressed(address, prefix)])),
            ("Gateway", gateway.to_variant()),
            (
                "Nameservers",
                Variant::array_from_iter_with_type(VariantTy::new("ay").unwrap(), servers),
            ),
        ]);
        self.give(device, "Ip6Config", "IP6Config", config);
    }

    /// An IP configuration object, which `device` names by `property`.
    fn give(&self, device: &str, property: &str, kind: &str, config: Properties) {
        let object = format!("/org/freedesktop/NetworkManager/{kind}/{}", self.next());
        let interface = format!("org.freedesktop.NetworkManager.{kind}");
        self.service.add(&object, Interfaces::from([(interface, config)]));
        self.service.set(device, DEVICE, property, path(&object));
    }

    fn next(&self) -> u32 {
        let mut state = self.state.lock().unwrap();
        state.next += 1;
        state.next
    }

    /// The `device` has no IP configuration any more.
    pub fn drop_ip(&self, device: &str) {
        self.service.set(device, DEVICE, "Ip4Config", path("/"));
        self.service.set(device, DEVICE, "Ip6Config", path("/"));
    }

    /// What `GetPermissions` answers for a connection that every user may use changes, alone.
    pub fn system_permission_changes(&self, permission: Option<&'static str>) {
        self.script.lock().unwrap().system_permission = permission;
        self.service.signal(MANAGER, NAME, "CheckPermissions", None);
    }
}

/// The Wi-Fi device has no connection any more.
fn drop_active(service: &Service) {
    let active = service.get(WIFI, DEVICE, "ActiveConnection");
    let active = active
        .and_then(|path| path.str().map(str::to_owned))
        .unwrap_or_default();
    service.set(WIFI, DEVICE, "ActiveConnection", path("/"));
    service.set(WIFI, WIRELESS, "ActiveAccessPoint", path("/"));
    if service
        .get(WIFI, DEVICE, "State")
        .and_then(|state| state.get::<u32>())
        != Some(20)
    {
        service.set(WIFI, DEVICE, "State", 30u32.to_variant());
    }
    if active != "/" {
        service.set(&active, ACTIVE, "State", 4u32.to_variant());
        service.remove(&active);
    }
}

/// What `GetPermissions` answers, and for the system's action alone; `None`: never.
fn answers(script: &Mutex<Script>) -> Option<(&'static str, &'static str)> {
    let script = script.lock().unwrap();
    (script.permission).map(|answer| (answer, script.system_permission.unwrap_or(answer)))
}

fn text(args: &Variant, index: usize) -> String {
    args.child_value(index).str().unwrap_or_default().to_owned()
}

fn answer(service: &Service, call: Call, script: &Arc<Mutex<Script>>, state: &Arc<Mutex<State>>) {
    let refuse = |call: Call, message: &str| {
        (call.invocation).return_dbus_error("org.freedesktop.NetworkManager.Failed", message);
    };
    match call.method.as_str() {
        "GetPermissions" => match answers(script) {
            Some((answer, system)) => {
                let actions = [
                    "enable-disable-wifi",
                    "network-control",
                    "wifi.scan",
                    "settings.modify.own",
                    "settings.modify.system",
                ];
                let all: HashMap<String, String> = (actions.iter())
                    .map(|action| {
                        let answer = if action.ends_with("system") {
                            system
                        } else {
                            answer
                        };
                        (format!("{NAME}.{action}"), answer.to_owned())
                    })
                    .collect();
                call.invocation.return_value(Some(&(all,).to_variant()));
            }
            // never answered
            None => std::mem::forget(call.invocation),
        },
        "RequestScan" => match script.lock().unwrap().scan_refused {
            Some(message) => refuse(call, message),
            None => call.invocation.return_value(None),
        },
        "GetSettings" => {
            let (ssid, secured, own) = {
                let state = state.lock().unwrap();
                let (ssid, secured) = state.saved.get(&call.path).cloned().unwrap_or_default();
                (ssid, secured, state.own.contains(&call.path))
            };
            let wireless = properties(&[("ssid", ssid.to_variant())]);
            let mut connection = properties(&[("type", "802-11-wireless".to_variant())]);
            if own {
                let user = format!("user:{}:", glib::user_name().to_string_lossy());
                connection.insert("permissions".to_owned(), vec![user].to_variant());
            }
            let mut settings = HashMap::from([
                ("connection".to_owned(), connection),
                ("802-11-wireless".to_owned(), wireless),
            ]);
            if secured {
                let security = properties(&[("key-mgmt", "wpa-psk".to_variant())]);
                settings.insert("802-11-wireless-security".to_owned(), security);
            }
            call.invocation.return_value(Some(&(settings,).to_variant()));
        }
        "Delete" => {
            state.lock().unwrap().saved.remove(&call.path);
            service.remove(&call.path);
            call.invocation.return_value(None);
        }
        "Disconnect" | "DeactivateConnection" => {
            drop_active(service);
            call.invocation.return_value(None);
        }
        "ActivateConnection" | "AddAndActivateConnection" => {
            if let Connect::Refused(message) = script.lock().unwrap().connect.clone() {
                return refuse(call, message);
            }
            let adds = call.method == "AddAndActivateConnection";
            // NetworkManager connects only through a device it manages
            if text(&call.args, 1) != WIFI {
                return refuse(call, "Device is not managed");
            }
            // a password comes as NetworkManager takes it, or the connection is refused; a
            // wrong one is accepted, and fails
            let mut wrong = false;
            if adds {
                let settings = call.args.child_value(0).get::<HashMap<String, Properties>>();
                let mut settings = settings.unwrap_or_default();
                let security = settings.remove("802-11-wireless-security");
                let company = security
                    .as_ref()
                    .and_then(|security| security.get("key-mgmt")?.get::<String>())
                    == Some("wpa-eap".to_owned());
                if company {
                    // a company's login is taken as sent, with its settings and no password check
                    if !settings.contains_key("802-1x") {
                        return refuse(call, "no 802-1x settings");
                    }
                } else if let Some(security) = security {
                    let word = |name: &str| security.get(name).and_then(|value| value.get::<String>());
                    let kept_by_the_service = security.get("psk-flags").and_then(|flags| flags.get::<u32>());
                    let (Some(kind), Some(password), Some(0)) =
                        (word("key-mgmt"), word("psk"), kept_by_the_service)
                    else {
                        return refuse(call, "invalid security settings");
                    };
                    if !["wpa-psk", "sae"].contains(&kind.as_str()) {
                        return refuse(call, "invalid key management");
                    }
                    wrong = password != script.lock().unwrap().password;
                }
            }
            let mut ap = text(&call.args, 2);
            // a hidden network: no access point names it until it is joined, then one does
            let mut settings = None;
            if adds {
                settings = call.args.child_value(0).get::<HashMap<String, Properties>>();
            }
            let own = (settings.as_ref())
                .and_then(|settings| {
                    settings
                        .get("connection")?
                        .get("permissions")?
                        .get::<Vec<String>>()
                })
                .is_some_and(|users| !users.is_empty());
            if adds && ap == "/" {
                let wireless = settings
                    .as_ref()
                    .and_then(|settings| settings.get("802-11-wireless"));
                let hidden = wireless.and_then(|wireless| wireless.get("hidden")?.get::<bool>());
                let ssid = wireless.and_then(|wireless| wireless.get("ssid")?.get::<Vec<u8>>());
                let kind = (settings.as_ref()).and_then(|settings| {
                    settings
                        .get("802-11-wireless-security")?
                        .get("key-mgmt")?
                        .get::<String>()
                });
                let (Some(true), Some(ssid)) = (hidden, ssid) else {
                    return refuse(call, "no such access point");
                };
                let (flags, rsn) = match kind.as_deref() {
                    None => (0, 0),
                    Some("sae") => (1, SAE),
                    Some(_) => (1, PSK),
                };
                let n = {
                    let mut state = state.lock().unwrap();
                    state.next += 1;
                    let n = state.next;
                    state.aps.push(n);
                    n
                };
                service.add(&ap_path(n), ap_with(&ssid, 60, flags, 0, rsn));
                let listed: Vec<String> = state.lock().unwrap().aps.iter().map(|n| ap_path(*n)).collect();
                service.set(WIFI, WIRELESS, "AccessPoints", paths(&listed));
                ap = ap_path(n);
            }
            let ssid = service
                .get(&ap, AP, "Ssid")
                .and_then(|ssid| ssid.get::<Vec<u8>>());
            let Some(ssid) = ssid else {
                return refuse(call, "no such access point");
            };
            let flags = service
                .get(&ap, AP, "RsnFlags")
                .and_then(|flags| flags.get::<u32>());
            let network = (ssid, flags != Some(0));
            let (connection, active) = {
                let mut state = state.lock().unwrap();
                state.next += 1;
                let active = format!("/org/freedesktop/NetworkManager/ActiveConnection/{}", state.next);
                let connection = if adds {
                    state.added.push(call.args.child_value(0));
                    let connection = format!("/org/freedesktop/NetworkManager/Settings/{}", state.next);
                    state.saved.insert(connection.clone(), network);
                    if own {
                        state.own.insert(connection.clone());
                    }
                    Some(connection)
                } else {
                    // `/`: the saved connection of that network, if there is one
                    let given = text(&call.args, 0);
                    state.activated.push(given.clone());
                    let found = state.saved.iter().find(|(_, saved)| **saved == network);
                    (given != "/")
                        .then_some(given)
                        .or(found.map(|(path, _)| path.clone()))
                };
                (connection, active)
            };
            let Some(connection) = connection else {
                return refuse(call, "no suitable connection found");
            };
            if adds {
                let unsaved = properties(&[("Unsaved", false.to_variant())]);
                service.add(&connection, Interfaces::from([(SAVED.to_owned(), unsaved)]));
            }
            drop_active(service);
            let activating = properties(&[
                ("Type", "802-11-wireless".to_variant()),
                ("State", 1u32.to_variant()),
                ("SpecificObject", path(&ap)),
                ("Connection", path(&connection)),
                ("Devices", paths(&[WIFI.to_owned()])),
            ]);
            service.add(&active, Interfaces::from([(ACTIVE.to_owned(), activating)]));
            // the device names the access point from the start, as the real one may
            service.set(WIFI, WIRELESS, "ActiveAccessPoint", path(&ap));
            service.set(WIFI, DEVICE, "State", 40u32.to_variant());
            service.set(WIFI, DEVICE, "ActiveConnection", path(&active));
            if script.lock().unwrap().connect == Connect::GoneBeforeReply {
                service.set(WIFI, DEVICE, "StateReason", (120u32, 7u32).to_variant());
                service.set(WIFI, DEVICE, "State", 120u32.to_variant());
                drop_active(service);
            }
            let reply = match adds {
                true => Variant::tuple_from_iter([path(&connection), path(&active)]),
                false => Variant::tuple_from_iter([path(&active)]),
            };
            call.invocation.return_value(Some(&reply));
            finish(service.clone(), script.clone(), active, wrong);
        }
        _ => refuse(call, "unknown method"),
    }
}

/// What becomes of the connection `active`, as the script says, once it says.
fn finish(service: Service, script: Arc<Mutex<Script>>, active: String, wrong_password: bool) {
    glib::spawn_future_local(async move {
        loop {
            glib::timeout_future(Duration::from_millis(5)).await;
            // replaced or dropped meanwhile
            if service.get(&active, ACTIVE, "State").is_none() {
                return;
            }
            let connect = script.lock().unwrap().connect.clone();
            if wrong_password && connect != Connect::Waits {
                // 7: secrets were required, but not provided
                service.set(WIFI, DEVICE, "StateReason", (120u32, 7u32).to_variant());
                service.set(WIFI, DEVICE, "State", 120u32.to_variant());
                drop_active(&service);
                return;
            }
            match connect {
                Connect::Waits => continue,
                Connect::Works => {
                    service.set(&active, ACTIVE, "State", 2u32.to_variant());
                    service.set(WIFI, DEVICE, "State", 100u32.to_variant());
                }
                Connect::Fails
                | Connect::FailsBecause(_)
                | Connect::Refused(_)
                | Connect::GoneBeforeReply => {
                    if let Connect::FailsBecause(reason) = connect {
                        service.set(WIFI, DEVICE, "StateReason", (120u32, reason).to_variant());
                    }
                    service.set(WIFI, DEVICE, "State", 120u32.to_variant());
                    drop_active(&service);
                }
            }
            return;
        }
    });
}
