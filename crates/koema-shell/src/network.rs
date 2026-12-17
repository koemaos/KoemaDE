//! The network of the Ajustes rápidos and of the Ilha: what they show of the Wi-Fi, of the
//! networks in range and of the cable, as NetworkManager reports them ([`dbus`]), and what a
//! click asks for. The views are [`crate::zones::island_network`] and the row in the binary.
//!
//! A network is its name's bytes and whether it asks a password, never the text shown: two
//! names that read alike stay two networks, and an open network never stands for a secured one
//! of the same name.

use gettextrs::gettext;

use crate::notifications::cut;

pub mod dbus;
pub mod enterprise;

/// The most letters of a network's name shown: it comes from the air. A name is 32 bytes at
/// most, so this cuts only what is not a name.
pub const MAX_NAME: usize = 32;
/// The most letters of an error shown: it comes from the service.
pub const MAX_ERROR: usize = 200;
/// The most letters of an address or other detail shown: it comes from the service. An IPv6
/// address is 45 letters at most.
pub const MAX_VALUE: usize = 64;
/// The most bytes of a network's name.
pub const MAX_SSID: usize = 32;

/// An access point in range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPoint {
    /// What NetworkManager knows it by.
    pub path: String,
    /// Its network's name, as sent: bytes, not text.
    pub ssid: Vec<u8>,
    /// In percent.
    pub strength: u8,
    /// Whether it asks a password.
    pub secured: bool,
    /// Whether that is a common password (WPA personal), which the Ajustes rápidos can ask:
    /// not a company's login, nor an older or a passwordless kind of protection.
    pub personal: bool,
    /// Personal of the newer kind only (WPA3), whose password may be of any length.
    pub sae_only: bool,
    /// Whether it asks a company's login (802.1X), and no common password does.
    pub enterprise: bool,
}

/// How an access point is protected, from its `Flags`, `WpaFlags` and `RsnFlags`: whether it
/// asks a password, whether a common password does, and whether only the newer kind does.
pub fn protection(flags: u32, wpa: u32, rsn: u32) -> (bool, bool, bool) {
    const PRIVACY: u32 = 0x1;
    const PSK: u32 = 0x100;
    const SAE: u32 = 0x400;
    // an open network that also offers encryption without a password is an open network
    const OWE_TRANSITION: u32 = 0x1000;
    let key = (wpa | rsn) & !OWE_TRANSITION;
    let secured = key != 0 || flags & PRIVACY != 0;
    (secured, key & (PSK | SAE) != 0, key & PSK == 0 && key & SAE != 0)
}

/// Whether an access point asks a company's login (802.1X), from its `WpaFlags` and `RsnFlags`.
pub fn enterprise(wpa: u32, rsn: u32) -> bool {
    const KEY_MGMT_802_1X: u32 = 0x200;
    (wpa | rsn) & KEY_MGMT_802_1X != 0
}

/// Whether `password` can be the password of a personal network: 8 to 63 bytes, of any
/// letters, as NetworkManager's own check counts them (`nm_utils_wpa_psk_valid`), or the key
/// itself in 64 hexadecimal digits; for a network of the newer kind only, anything but nothing.
pub fn acceptable(password: &str, sae_only: bool) -> bool {
    let passphrase = (8..=63).contains(&password.len());
    let key = password.len() == 64 && password.bytes().all(|byte| byte.is_ascii_hexdigit());
    passphrase || key || (sae_only && !password.is_empty())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wifi {
    NoDevice,
    /// `blocked`: by a switch of the machine, which the Wi-Fi's own switch cannot lift.
    Off {
        blocked: bool,
    },
    On {
        aps: Vec<AccessPoint>,
        /// The access point in use, by path: of a connection that is up, not of one on its way.
        active: Option<String>,
        /// The one being connected to, by path.
        connecting: Option<String>,
    },
}

/// What carries the machine's traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primary {
    None,
    Wired,
    Wifi,
    /// A bridge, a modem, a VPN.
    Other,
}

/// The primary connection from NetworkManager's `PrimaryConnectionType`.
pub fn primary(kind: &str) -> Primary {
    match kind {
        "" => Primary::None,
        "802-3-ethernet" => Primary::Wired,
        "802-11-wireless" => Primary::Wifi,
        _ => Primary::Other,
    }
}

/// A saved connection of a Wi-Fi network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// What NetworkManager knows the connection by.
    pub path: String,
    /// The network's name.
    pub ssid: Vec<u8>,
    /// Whether it is saved with a password.
    pub secured: bool,
    /// Whether only this user may use it: forgetting it asks `settings.modify.own`, any other
    /// asks `settings.modify.system`.
    pub own: bool,
}

/// What a connection that is up is told by the service, as text to read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Details {
    /// Each with its prefix length, as in `192.168.0.5/24`.
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    /// The router, of either kind.
    pub gateway: Vec<String>,
    pub dns: Vec<String>,
}

/// The wired device, as its `Carrier` and its state say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cable {
    /// The machine has no wired device.
    NoDevice,
    /// There is one, with nothing plugged in.
    Unplugged,
    /// Plugged in; `up`: the connection is active.
    Plugged { up: bool, details: Option<Details> },
}

/// What NetworkManager reports.
#[derive(Debug, Clone, PartialEq, Eq)]
// one value at a time, read on each change: boxing the details would only clutter the tests
#[allow(clippy::large_enum_variant)]
pub enum Service {
    /// No system bus, or NetworkManager not running.
    Absent,
    Present {
        wifi: Wifi,
        primary: Primary,
        saved: Vec<Saved>,
        cable: Cable,
        /// Of the Wi-Fi connection in use, if there is one.
        wifi_details: Option<Details>,
    },
}

/// What NetworkManager lets this user do without asking a password. Until it has answered,
/// nothing is free.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Permissions {
    /// Switch the Wi-Fi.
    pub switch: bool,
    /// Connect and disconnect.
    pub connect: bool,
    /// Save a connection of the user's own.
    pub add: bool,
    pub scan: bool,
    /// Change or forget a connection that every user may use.
    pub system: bool,
}

/// The permissions from what `GetPermissions` answers: an action is free only on `yes`.
pub fn permissions(answer: impl Fn(&str) -> Option<String>) -> Permissions {
    let free =
        |action: &str| answer(&format!("org.freedesktop.NetworkManager.{action}")).as_deref() == Some("yes");
    Permissions {
        switch: free("enable-disable-wifi"),
        connect: free("network-control"),
        add: free("settings.modify.own"),
        scan: free("wifi.scan"),
        system: free("settings.modify.system"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkShown {
    pub ssid: Vec<u8>,
    pub secured: bool,
    /// The name as text: bytes that are no text, and what is not printed, replaced.
    pub name: String,
    /// The signal's icon, of five levels.
    pub icon: &'static str,
    pub in_use: bool,
    /// "Conectada", "Conectando…", or nothing.
    pub state: String,
    /// Whether a click does something; if not, `why`.
    pub clickable: bool,
    pub why: String,
    /// Whether what a click does is ask the network's password, in the row.
    pub asks_password: bool,
    /// Whether that password may be of any length ([`acceptable`]).
    pub sae_only: bool,
    /// Whether it is a new network of a company, which the Rede page joins with a login
    /// ([`joined_enterprise`]) and the Ajustes rápidos do not: their row still says so in `why`.
    pub enterprise: bool,
}

/// A saved connection, to forget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedShown {
    pub path: String,
    /// The network's name as text.
    pub name: String,
    pub secured: bool,
    pub forgettable: bool,
    /// Why not, when it is not.
    pub why: String,
}

/// What the Painel's cable card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CableShown {
    /// Without a wired device the card is not there.
    pub visible: bool,
    /// Without the service the card is dimmed.
    pub dimmed: bool,
    pub status: String,
    pub details: Option<Details>,
}

/// What the row of the Ajustes rápidos and the Ilha's Widget show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Whether there is a Wi-Fi to switch: without one the row is dimmed.
    pub available: bool,
    pub on: bool,
    /// Whether the switch can be used now; if not though there is a Wi-Fi, `why`.
    pub switchable: bool,
    pub why: String,
    /// One line: the state, or why there is nothing to switch.
    pub status: String,
    /// The networks in range, while on, the strongest first.
    pub networks: Vec<NetworkShown>,
    pub error: Option<String>,
    /// The saved Wi-Fi connections, in range or not, by name.
    pub saved: Vec<SavedShown>,
    /// Whether joining a hidden network can be asked now; if not though the Wi-Fi is on, `hidden_why`.
    pub hidden: bool,
    pub hidden_why: String,
    /// Of the network in use.
    pub details: Option<Details>,
    pub cable: CableShown,
    /// The Widget's icon, by its name in Adwaita and in Breeze.
    pub icons: [&'static str; 2],
    pub tooltip: String,
}

impl Shown {
    /// There is no connection of any kind to show: the Widget has the icon of that.
    pub fn offline(&self) -> bool {
        self.icons == OFFLINE
    }
}

const LEVELS: [&str; 5] = [
    "network-wireless-signal-none-symbolic",
    "network-wireless-signal-weak-symbolic",
    "network-wireless-signal-ok-symbolic",
    "network-wireless-signal-good-symbolic",
    "network-wireless-signal-excellent-symbolic",
];
const WIRED: [&str; 2] = ["network-wired-symbolic", "network-wired-activated-symbolic"];
const OFFLINE: [&str; 2] = ["network-offline-symbolic", "network-wired-disconnected-symbolic"];
const WIFI_OFF: [&str; 2] = [
    "network-wireless-disabled-symbolic",
    "network-wireless-disconnected-symbolic",
];
const WIFI_IDLE: [&str; 2] = [
    "network-wireless-offline-symbolic",
    "network-wireless-disconnected-symbolic",
];

/// The level of a signal of `strength` percent, 0 to 4. A signal moves all the time: within a
/// level nothing shown changes.
pub fn level(strength: u8) -> usize {
    match strength {
        80.. => 4,
        55.. => 3,
        30.. => 2,
        5.. => 1,
        _ => 0,
    }
}

/// A network's name as text.
pub fn name(ssid: &[u8]) -> String {
    let text: String = String::from_utf8_lossy(ssid)
        .chars()
        .map(|letter| {
            if letter.is_control() {
                char::REPLACEMENT_CHARACTER
            } else {
                letter
            }
        })
        .collect();
    cut(&text, MAX_NAME)
}

/// The networks in range, each once: its strongest access point stands for it.
fn networks(aps: &[AccessPoint]) -> Vec<&AccessPoint> {
    let mut best: Vec<&AccessPoint> = Vec::new();
    for ap in aps.iter().filter(|ap| !ap.ssid.is_empty()) {
        match best
            .iter_mut()
            .find(|other| other.ssid == ap.ssid && other.secured == ap.secured)
        {
            Some(other) if other.strength < ap.strength => *other = ap,
            Some(_) => {}
            None => best.push(ap),
        }
    }
    best.sort_by(|a, b| {
        (
            level(b.strength),
            name(&a.ssid).to_lowercase(),
            &a.ssid,
            a.secured,
        )
            .cmp(&(
                level(a.strength),
                name(&b.ssid).to_lowercase(),
                &b.ssid,
                b.secured,
            ))
    });
    best
}

/// Whether `ap`, by path, is of the network `of`.
fn of_network(aps: &[AccessPoint], path: Option<&String>, of: &AccessPoint) -> bool {
    path.and_then(|path| aps.iter().find(|ap| ap.path == *path))
        .is_some_and(|ap| ap.ssid == of.ssid && ap.secured == of.secured)
}

pub fn shown(service: &Service, permissions: Option<Permissions>, error: Option<&str>) -> Shown {
    let error = error.map(|error| cut(error, MAX_ERROR));
    let cable = cable_shown(service);
    let plain = |available: bool, status: String, icons: [&'static str; 2], tooltip: String| Shown {
        available,
        on: false,
        switchable: false,
        why: String::new(),
        status,
        networks: Vec::new(),
        error: error.clone(),
        saved: Vec::new(),
        hidden: false,
        hidden_why: String::new(),
        details: None,
        cable: cable.clone(),
        icons,
        tooltip,
    };
    let Service::Present {
        wifi,
        primary,
        saved,
        wifi_details,
        ..
    } = service
    else {
        let status = gettext("O serviço de rede não está rodando");
        // TRANSLATORS: the Ilha's network Widget without NetworkManager
        return plain(
            false,
            status.clone(),
            OFFLINE,
            gettext("Rede: {state}").replace("{state}", &status),
        );
    };
    // what the Widget says when the Wi-Fi carries nothing
    let (other_icons, other_tooltip) = match primary {
        Primary::Wired => (Some(WIRED), gettext("Rede cabeada")),
        Primary::Other => (Some(WIRED), gettext("Rede conectada")),
        Primary::None | Primary::Wifi => (None, String::new()),
    };
    let wired = *primary == Primary::Wired;
    let needs_password = gettext("Esta ação pede a senha de administrador");
    let waiting = gettext("Aguardando o serviço de rede");
    let why_not = |free: fn(&Permissions) -> bool| match permissions {
        None => waiting.clone(),
        Some(permissions) if !free(&permissions) => needs_password.clone(),
        Some(_) => String::new(),
    };
    // each saved connection asks what forgetting it asks: the own or the system action
    let saved_shown = || {
        let mut listed: Vec<SavedShown> = (saved.iter())
            .map(|saved| {
                let free = |permissions: &Permissions| {
                    if saved.own {
                        permissions.add
                    } else {
                        permissions.system
                    }
                };
                let why = match permissions {
                    None => waiting.clone(),
                    Some(permissions) if !free(&permissions) => needs_password.clone(),
                    Some(_) => String::new(),
                };
                SavedShown {
                    path: saved.path.clone(),
                    name: name(&saved.ssid),
                    secured: saved.secured,
                    forgettable: why.is_empty(),
                    why,
                }
            })
            .collect();
        listed.sort_by(|a, b| (a.name.to_lowercase(), &a.path).cmp(&(b.name.to_lowercase(), &b.path)));
        listed
    };
    let (aps, active, connecting) = match wifi {
        Wifi::NoDevice => {
            let status = match wired {
                true => gettext("Rede cabeada em uso. Nenhum aparelho de Wi-Fi"),
                false => gettext("Nenhum aparelho de Wi-Fi"),
            };
            let tooltip = other_icons.map_or_else(|| gettext("Sem rede"), |_| other_tooltip.clone());
            return plain(false, status, other_icons.unwrap_or(OFFLINE), tooltip);
        }
        Wifi::Off { blocked } => {
            let status = match (blocked, wired) {
                (true, _) => gettext("Bloqueado por uma chave do aparelho"),
                (false, true) => gettext("Desligado. Rede cabeada em uso"),
                (false, false) => gettext("Desligado"),
            };
            let why = if *blocked {
                String::new()
            } else {
                why_not(|p| p.switch)
            };
            let tooltip = other_icons.map_or_else(|| gettext("Wi-Fi desligado"), |_| other_tooltip.clone());
            return Shown {
                switchable: !blocked && why.is_empty(),
                why,
                saved: saved_shown(),
                ..plain(true, status, other_icons.unwrap_or(WIFI_OFF), tooltip)
            };
        }
        Wifi::On {
            aps,
            active,
            connecting,
        } => (aps, active, connecting),
    };
    let connect_why = why_not(|p| p.connect);
    let add_why = why_not(|p| p.connect && p.add);
    let listed: Vec<NetworkShown> = networks(aps)
        .into_iter()
        .map(|ap| {
            let in_use = of_network(aps, active.as_ref(), ap);
            let trying = !in_use && of_network(aps, connecting.as_ref(), ap);
            let known = connection(saved, &ap.ssid, ap.secured).is_some();
            // the access point a new network with a password is joined through: the strongest
            // of the network's that takes a common password
            let personal = personal_ap(aps, &ap.ssid);
            let new = !(in_use || trying || known);
            let why = match (new, ap.secured, personal) {
                (false, _, _) => connect_why.clone(),
                (true, false, _) | (true, true, Some(_)) => add_why.clone(),
                (true, true, None) => gettext("Este tipo de rede fica para a página Rede"),
            };
            let asks_password = new && ap.secured && personal.is_some() && why.is_empty();
            let state = match (in_use, trying) {
                (true, _) => gettext("Conectada"),
                (false, true) => gettext("Conectando…"),
                (false, false) => String::new(),
            };
            NetworkShown {
                ssid: ap.ssid.clone(),
                secured: ap.secured,
                name: name(&ap.ssid),
                icon: LEVELS[level(ap.strength)],
                in_use,
                state,
                clickable: why.is_empty(),
                why,
                asks_password,
                sae_only: personal.is_some_and(|ap| ap.sae_only),
                enterprise: new
                    && ap.secured
                    && personal.is_none()
                    && add_why.is_empty()
                    && enterprise_ap(aps, &ap.ssid).is_some(),
            }
        })
        .collect();
    let in_use = listed.iter().find(|network| network.in_use);
    let connected = in_use.is_some();
    let trying = listed
        .iter()
        .find(|network| !network.state.is_empty() && !network.in_use);
    let (status, icons, tooltip) = match (in_use, trying) {
        (Some(network), _) => (
            // TRANSLATORS: the Wi-Fi connected, {network} the network's name
            gettext("Conectado a {network}").replace("{network}", &network.name),
            [network.icon; 2],
            gettext("Wi-Fi: {network}").replace("{network}", &network.name),
        ),
        (None, Some(network)) => {
            // TRANSLATORS: the Wi-Fi connecting, {network} the network's name
            let status = gettext("Conectando a {network}…").replace("{network}", &network.name);
            (status.clone(), other_icons.unwrap_or(WIFI_IDLE), status)
        }
        (None, None) => {
            let status = match wired {
                true => gettext("Rede cabeada em uso"),
                false => gettext("Sem conexão"),
            };
            let tooltip =
                other_icons.map_or_else(|| gettext("Wi-Fi: sem conexão"), |_| other_tooltip.clone());
            (status, other_icons.unwrap_or(WIFI_IDLE), tooltip)
        }
    };
    let why = why_not(|p| p.switch);
    Shown {
        available: true,
        on: true,
        switchable: why.is_empty(),
        why,
        status,
        networks: listed,
        error,
        saved: saved_shown(),
        hidden: add_why.is_empty(),
        hidden_why: add_why,
        details: wifi_details.clone().filter(|_| connected),
        cable,
        icons,
        tooltip,
    }
}

/// What the cable card shows.
fn cable_shown(service: &Service) -> CableShown {
    let (visible, dimmed, status, details) = match service {
        Service::Absent => (true, true, gettext("O serviço de rede não está rodando"), None),
        Service::Present { cable, .. } => match cable {
            Cable::NoDevice => (false, false, String::new(), None),
            Cable::Unplugged => (true, false, gettext("Desconectado"), None),
            Cable::Plugged { up: true, details } => (true, false, gettext("Conectado"), details.clone()),
            Cable::Plugged { up: false, .. } => (true, false, gettext("Cabo ligado, sem conexão"), None),
        },
    };
    CableShown {
        visible,
        dimmed,
        status,
        details,
    }
}

/// Whether forgetting the saved connection at `path` asks NetworkManager for it: it is listed
/// and the action it needs is free.
pub fn forgotten(service: &Service, permissions: Option<Permissions>, path: &str) -> bool {
    (shown(service, permissions, None).saved.iter()).any(|saved| saved.path == path && saved.forgettable)
}

/// How a hidden network is protected, as the user says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// No password.
    Open,
    /// WPA and WPA2 personal.
    Wpa,
    /// WPA3 personal, whose password may be of any length.
    Wpa3,
}

impl Security {
    /// NetworkManager's name for the kind of protection; none for an open network.
    pub fn key_mgmt(self) -> Option<&'static str> {
        match self {
            Security::Open => None,
            Security::Wpa => Some("wpa-psk"),
            Security::Wpa3 => Some("sae"),
        }
    }
}

/// Whether `name` can be a network's name: 1 to 32 bytes, as plain text with nothing unprinted.
pub fn hidden_name_acceptable(name: &str) -> bool {
    (1..=MAX_SSID).contains(&name.len()) && !name.chars().any(char::is_control)
}

/// Whether a hidden network of this `name` and `security` can be joined with `password`.
pub fn hidden_acceptable(name: &str, security: Security, password: &str) -> bool {
    hidden_name_acceptable(name)
        && match security {
            Security::Open => password.is_empty(),
            Security::Wpa => acceptable(password, false),
            Security::Wpa3 => acceptable(password, true),
        }
}

/// Whether joining a hidden network asks NetworkManager for it: the Wi-Fi is on and what it
/// asks is free.
pub fn joins_hidden(service: &Service, permissions: Option<Permissions>) -> bool {
    shown(service, permissions, None).hidden
}

/// What a click on a network asks NetworkManager for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Disconnect,
    /// Connect with the saved connection at `connection`, through the access point at `ap`.
    Activate {
        connection: String,
        ap: String,
    },
    /// Save a connection for this open network, of the user's own, and connect.
    Add {
        ap: String,
    },
    /// Ask the network's password, in the row; [`joined`] is then what it asks for.
    Password,
}

/// What joining a new network with its password asks for. The password is not in it: it goes
/// from the field to the call, and is kept nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Join {
    pub ap: String,
    /// NetworkManager's name for the kind of protection.
    pub key_mgmt: &'static str,
    pub sae_only: bool,
}

/// What joining the network of `ssid` with a password asks for; nothing unless a click on it
/// asks its password ([`NetworkShown::asks_password`]).
pub fn joined(service: &Service, permissions: Option<Permissions>, ssid: &[u8]) -> Option<Join> {
    clicked(service, permissions, ssid, true).filter(|ask| *ask == Ask::Password)?;
    let Service::Present {
        wifi: Wifi::On { aps, .. },
        ..
    } = service
    else {
        return None;
    };
    let ap = personal_ap(aps, ssid)?;
    Some(Join {
        ap: ap.path.clone(),
        key_mgmt: if ap.sae_only { "sae" } else { "wpa-psk" },
        sae_only: ap.sae_only,
    })
}

/// The access point of the network of `ssid` that a company's login joins through, if the
/// Rede page can ask it now: the network is new, and saving is free. Of several, the strongest.
pub fn joined_enterprise(service: &Service, permissions: Option<Permissions>, ssid: &[u8]) -> Option<String> {
    let shown = shown(service, permissions, None);
    (shown.networks.iter()).find(|network| network.ssid == ssid && network.enterprise)?;
    let Service::Present {
        wifi: Wifi::On { aps, .. },
        ..
    } = service
    else {
        return None;
    };
    Some(enterprise_ap(aps, ssid)?.path.clone())
}

/// The strongest access point of the network of `ssid` that asks a company's login and no
/// common password.
fn enterprise_ap<'a>(aps: &'a [AccessPoint], ssid: &[u8]) -> Option<&'a AccessPoint> {
    (aps.iter())
        .filter(|ap| ap.ssid == ssid && ap.enterprise && !ap.personal)
        .max_by_key(|ap| (ap.strength, std::cmp::Reverse(&ap.path)))
}

/// The strongest access point of the network of `ssid` that takes a common password.
fn personal_ap<'a>(aps: &'a [AccessPoint], ssid: &[u8]) -> Option<&'a AccessPoint> {
    (aps.iter())
        .filter(|ap| ap.ssid == ssid && ap.personal)
        .max_by_key(|ap| (ap.strength, std::cmp::Reverse(&ap.path)))
}

/// What a click on the network of `ssid` asks for; nothing for one not listed, or whose click
/// does nothing ([`NetworkShown::clickable`]).
pub fn clicked(
    service: &Service,
    permissions: Option<Permissions>,
    ssid: &[u8],
    secured: bool,
) -> Option<Ask> {
    let shown = shown(service, permissions, None);
    let network =
        (shown.networks.iter()).find(|network| network.ssid == ssid && network.secured == secured)?;
    let Service::Present {
        wifi: Wifi::On { aps, .. },
        saved,
        ..
    } = service
    else {
        return None;
    };
    if !network.clickable {
        return None;
    }
    if !network.state.is_empty() {
        return Some(Ask::Disconnect);
    }
    if network.asks_password {
        return Some(Ask::Password);
    }
    // shortcut: a saved network goes through the strongest access point of its name, of whatever kind; choose by the saved connection's kind if one name with personal and company access points ever fails to connect
    let ap = (networks(aps).into_iter())
        .find(|ap| ap.ssid == ssid && ap.secured == secured)?
        .path
        .clone();
    Some(match connection(saved, ssid, secured) {
        Some(connection) => Ask::Activate { connection, ap },
        None => Ask::Add { ap },
    })
}

/// The saved connection of the network of `ssid`, by path; of several, the first by path.
fn connection(saved: &[Saved], ssid: &[u8], secured: bool) -> Option<String> {
    (saved.iter())
        .filter(|saved| saved.ssid == ssid && saved.secured == secured)
        .map(|saved| saved.path.clone())
        .min()
}

/// Whether switching the Wi-Fi to `on` asks NetworkManager for it.
pub fn switched(service: &Service, permissions: Option<Permissions>, on: bool) -> bool {
    let shown = shown(service, permissions, None);
    shown.switchable && shown.on != on
}

/// Whether opening the Ajustes rápidos asks for a search of networks.
pub fn scans(service: &Service, permissions: Option<Permissions>) -> bool {
    let on = matches!(
        service,
        Service::Present {
            wifi: Wifi::On { .. },
            ..
        }
    );
    on && permissions.is_some_and(|permissions| permissions.scan)
}

/// What a sample of the Ilha's Widget shows, with no NetworkManager read: on a cable.
pub fn sample() -> Shown {
    let service = Service::Present {
        wifi: Wifi::NoDevice,
        primary: Primary::Wired,
        saved: Vec::new(),
        cable: Cable::NoDevice,
        wifi_details: None,
    };
    shown(&service, None, None)
}
