//! The Bluetooth of the Ajustes rápidos and of the Ilha: what they show of the adapter and of
//! the devices already paired, as BlueZ reports them ([`dbus`]), and what a click asks for. The
//! views are [`crate::zones::island_bluetooth`] and the row in the binary.

use gettextrs::gettext;

use crate::notifications::cut;

pub mod agent;
pub mod dbus;

/// The most letters of a device's name shown: it comes from the device.
pub const MAX_NAME: usize = 60;
/// The most letters of an error shown: it comes from the service.
pub const MAX_ERROR: usize = 200;

/// The page of the Painel de Configurações that has the Bluetooth's settings.
pub const PAGE: &str = "bluetooth";

/// The adapter's radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    On,
    Off,
    /// Off, and kept off by the system (rfkill).
    Blocked,
    /// Going on or off.
    Changing,
}

/// The radio from the adapter's `PowerState` and `Powered`; a BlueZ too old to have the first
/// is read by the second.
pub fn power(power_state: Option<&str>, powered: bool) -> Power {
    match power_state {
        Some("on") => Power::On,
        Some("off") => Power::Off,
        Some("off-blocked") => Power::Blocked,
        Some("off-enabling" | "on-disabling") => Power::Changing,
        _ if powered => Power::On,
        _ => Power::Off,
    }
}

/// A paired device, as BlueZ has it: its name and icon are the device's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// What BlueZ knows it by.
    pub path: String,
    pub name: String,
    pub icon: String,
    pub connected: bool,
    /// The device's address, as BlueZ writes it (`AA:BB:CC:DD:EE:FF`).
    pub address: String,
    /// The `Class` of the device, when it has one.
    pub class: Option<u32>,
    /// The battery's percentage, while the device has `org.bluez.Battery1`.
    pub battery: Option<u8>,
}

/// What BlueZ reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Service {
    /// No system bus, or BlueZ not running.
    Absent,
    NoAdapter,
    Adapter {
        power: Power,
        devices: Vec<Device>,
    },
}

/// What was asked and is not answered yet, and the last answer that was an error.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    /// The devices asked to connect or disconnect, by path.
    pub trying: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceShown {
    pub path: String,
    pub name: String,
    pub icon: String,
    pub connected: bool,
    /// "Conectado", "Conectando…", "Desconectando…", or nothing.
    pub state: String,
    /// Asked and not answered: a click does nothing.
    pub trying: bool,
    pub details: Details,
}

/// What the Painel's Bluetooth page says of a device, read only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    /// The kind of device, in words.
    pub kind: String,
    pub address: String,
    /// Only for a device that tells it.
    pub battery: Option<u8>,
}

impl Details {
    /// One line: the kind, the address and, when there is one, the battery.
    pub fn summary(&self) -> String {
        let battery = (self.battery)
            // TRANSLATORS: a device's battery, {percent} the number
            .map(|percent| gettext("Bateria {percent}%").replace("{percent}", &percent.to_string()));
        [Some(self.kind.clone()), Some(self.address.clone()), battery]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// What a device is, in words: from BlueZ's `Icon` and, for one it has no word for, from the
/// major class of its `Class`.
pub fn kind(icon: &str, class: Option<u32>) -> String {
    match icon {
        "audio-headset" => gettext("Fone com microfone"),
        "audio-headphones" => gettext("Fones de ouvido"),
        "audio-card" => gettext("Áudio"),
        "input-keyboard" => gettext("Teclado"),
        "input-mouse" => gettext("Mouse"),
        "input-gaming" => gettext("Controle de jogo"),
        "input-tablet" => gettext("Mesa digitalizadora"),
        "phone" => gettext("Celular"),
        "computer" => gettext("Computador"),
        "camera-photo" => gettext("Câmera"),
        "camera-video" => gettext("Câmera de vídeo"),
        "printer" => gettext("Impressora"),
        "scanner" => gettext("Scanner"),
        "video-display" => gettext("Tela"),
        "multimedia-player" => gettext("Tocador de mídia"),
        "modem" => gettext("Modem"),
        "network-wireless" => gettext("Rede"),
        _ => match class.map(|class| (class >> 8) & 0x1f) {
            Some(1) => gettext("Computador"),
            Some(2) => gettext("Celular"),
            Some(3) => gettext("Rede"),
            Some(4) => gettext("Áudio e vídeo"),
            Some(5) => gettext("Periférico"),
            Some(6) => gettext("Imagem"),
            Some(7) => gettext("Vestível"),
            Some(8) => gettext("Brinquedo"),
            Some(9) => gettext("Saúde"),
            _ => gettext("Aparelho Bluetooth"),
        },
    }
}

/// What the row of the Ajustes rápidos and the Ilha's Widget show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Whether there is an adapter to switch: without one the row is dimmed.
    pub available: bool,
    pub on: bool,
    /// Whether the switch can be used now.
    pub switchable: bool,
    /// One line: the state, or why there is nothing to switch.
    pub status: String,
    /// The paired devices, while on.
    pub devices: Vec<DeviceShown>,
    pub error: Option<String>,
    /// The icon's name in Adwaita and in Breeze.
    pub icons: [&'static str; 2],
    /// Whether a device is connected.
    pub connected: bool,
    pub tooltip: String,
}

const ICONS_OFF: [&str; 2] = [
    "bluetooth-disabled-symbolic",
    "network-bluetooth-inactive-symbolic",
];
const ICONS_ON: [&str; 2] = ["bluetooth-disconnected-symbolic", "network-bluetooth-symbolic"];
const ICONS_CONNECTED: [&str; 2] = [
    "bluetooth-active-symbolic",
    "network-bluetooth-activated-symbolic",
];

pub fn shown(service: &Service, asked: &Asked) -> Shown {
    let error = asked.error.as_deref().map(|error| cut(error, MAX_ERROR));
    let off = |available: bool, switchable: bool, status: String| Shown {
        available,
        on: false,
        switchable,
        // TRANSLATORS: the Ilha's Bluetooth Widget, {state} as "Desligado"
        tooltip: gettext("Bluetooth: {state}").replace("{state}", &status),
        status,
        devices: Vec::new(),
        error: error.clone(),
        icons: ICONS_OFF,
        connected: false,
    };
    let (power, devices) = match service {
        Service::Absent => return off(false, false, gettext("O serviço de Bluetooth não está rodando")),
        Service::NoAdapter => return off(false, false, gettext("Nenhum adaptador Bluetooth")),
        Service::Adapter { power, devices } => (*power, devices),
    };
    match power {
        Power::On => {}
        Power::Off => return off(true, true, gettext("Desligado")),
        // turning it on unblocks it first
        Power::Blocked => return off(true, true, gettext("Bloqueado pelo sistema")),
        Power::Changing => return off(true, false, gettext("Aguarde…")),
    }
    let mut devices: Vec<DeviceShown> = devices
        .iter()
        .map(|device| {
            let trying = asked.trying.contains(&device.path);
            let state = match (trying, device.connected) {
                (true, false) => gettext("Conectando…"),
                (true, true) => gettext("Desconectando…"),
                (false, true) => gettext("Conectado"),
                (false, false) => String::new(),
            };
            DeviceShown {
                path: device.path.clone(),
                name: cut(&device.name, MAX_NAME),
                icon: device.icon.clone(),
                connected: device.connected,
                state,
                trying,
                details: Details {
                    kind: kind(&device.icon, device.class),
                    address: cut(&device.address, MAX_NAME),
                    battery: device.battery.map(|percent| percent.min(100)),
                },
            }
        })
        .collect();
    devices.sort_by(|a, b| (a.name.to_lowercase(), &a.path).cmp(&(b.name.to_lowercase(), &b.path)));
    let connected: Vec<&str> = (devices.iter())
        .filter(|device| device.connected)
        .map(|device| device.name.as_str())
        .collect();
    let status = match connected.as_slice() {
        [] => gettext("Ligado"),
        // TRANSLATORS: the Bluetooth with one device connected, {device} its name
        [one] => gettext("Conectado a {device}").replace("{device}", one),
        // TRANSLATORS: the Bluetooth with {count} devices connected, two or more
        many => gettext("{count} aparelhos conectados").replace("{count}", &many.len().to_string()),
    };
    Shown {
        available: true,
        on: true,
        switchable: true,
        tooltip: gettext("Bluetooth: {state}").replace("{state}", &status),
        status,
        icons: if connected.is_empty() {
            ICONS_ON
        } else {
            ICONS_CONNECTED
        },
        connected: !connected.is_empty(),
        devices,
        error,
    }
}

/// What a click on a device asks BlueZ for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Connect,
    Disconnect,
}

/// What a click on the device at `path` asks for; nothing while it is being tried, or if it is
/// not listed any more.
pub fn clicked(service: &Service, asked: &Asked, path: &str) -> Option<Ask> {
    let Service::Adapter {
        power: Power::On,
        devices,
    } = service
    else {
        return None;
    };
    let device = devices.iter().find(|device| device.path == path)?;
    if asked.trying.iter().any(|trying| trying == path) {
        return None;
    }
    Some(if device.connected {
        Ask::Disconnect
    } else {
        Ask::Connect
    })
}

/// Whether the device at `path` can be forgotten: BlueZ lists it as paired. BlueZ has no
/// administrator's password for it.
pub fn forgotten(service: &Service, path: &str) -> bool {
    matches!(service, Service::Adapter { devices, .. } if devices.iter().any(|device| device.path == path))
}

/// What switching the Bluetooth to `on` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// Ask BlueZ.
    Power(bool),
    /// Lift the system's block first; BlueZ is asked once it says the radio is free.
    Unblock,
}

pub fn switched(service: &Service, on: bool) -> Option<Switch> {
    let Service::Adapter { power, .. } = service else {
        return None;
    };
    match (power, on) {
        (Power::Blocked, true) => Some(Switch::Unblock),
        (Power::Off, true) | (Power::On, false) => Some(Switch::Power(on)),
        _ => None,
    }
}

/// How long after the block is lifted BlueZ may still be asked to turn the radio on: a block
/// that stays (a switch on the machine) must not turn the Bluetooth on by itself hours later.
pub const UNBLOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether the radio, free `waited` after the block was lifted, is still turned on.
pub fn turned_on_after(waited: std::time::Duration) -> bool {
    waited <= UNBLOCK_WAIT
}

/// The kernel's rfkill device, or `KOEMA_RFKILL`: the tests' file of their own, so that no test
/// ever lifts the block of the machine's radio.
pub fn rfkill_device() -> std::path::PathBuf {
    std::env::var_os("KOEMA_RFKILL").map_or_else(|| "/dev/rfkill".into(), Into::into)
}

/// The event that, written to `/dev/rfkill`, lifts the soft block of every Bluetooth radio:
/// `struct rfkill_event` of the kernel, `idx` (unused), `type` Bluetooth, `op` change all,
/// `soft` 0, `hard` 0.
pub const UNBLOCK: [u8; 8] = [0, 0, 0, 0, 2, 3, 0, 0];

/// What a sample of the Ilha's Widget shows, with no BlueZ read: on, nothing connected.
pub fn sample() -> Shown {
    let service = Service::Adapter {
        power: Power::On,
        devices: Vec::new(),
    };
    shown(&service, &Asked::default())
}

/// A device BlueZ found that is not paired, as BlueZ has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: String,
    /// BlueZ's `Alias`, which is the device's name or, for one with no name, its address.
    pub alias: String,
    /// BlueZ's `Name`, which a device that never told its name does not have.
    pub name: String,
    pub address: String,
    pub icon: String,
    pub class: Option<u32>,
}

/// What names a found device: its alias, or its name when the alias is only its address (BlueZ
/// writes the address with dashes there). `None` for a device with no name at all: it is not
/// listed, as GNOME does not list it, since nobody can tell which of them to pair with.
pub fn found_name(device: &Found) -> Option<String> {
    let dashed = device.address.replace(':', "-");
    [&device.alias, &device.name]
        .into_iter()
        .map(|name| name.trim())
        .find(|name| !name.is_empty() && *name != dashed && *name != device.address)
        .map(str::to_owned)
}

/// A device of the list "Aparelhos por perto".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearbyShown {
    pub path: String,
    pub name: String,
    /// The kind of device, in words.
    pub kind: String,
    /// "Pareando…" or nothing.
    pub state: String,
    /// Asked to pair and not answered yet: a click does nothing.
    pub pairing: bool,
}

/// The found devices to list, by name: the ones with a name, with `pairing` (paths) saying so.
pub fn nearby(found: &[Found], pairing: &[String]) -> Vec<NearbyShown> {
    let mut listed: Vec<NearbyShown> = found
        .iter()
        .filter_map(|device| {
            let pairing = pairing.contains(&device.path);
            Some(NearbyShown {
                path: device.path.clone(),
                name: cut(&found_name(device)?, MAX_NAME),
                kind: kind(&device.icon, device.class),
                state: if pairing {
                    gettext("Pareando…")
                } else {
                    String::new()
                },
                pairing,
            })
        })
        .collect();
    listed.sort_by(|a, b| (a.name.to_lowercase(), &a.path).cmp(&(b.name.to_lowercase(), &b.path)));
    listed
}

/// Whether a click on the found device at `path` pairs it: it is listed and not being paired.
pub fn pairable(found: &[Found], pairing: &[String], path: &str) -> bool {
    found
        .iter()
        .any(|device| device.path == path && found_name(device).is_some())
        && !pairing.iter().any(|pairing| pairing == path)
}

/// What the agent was asked, and so what the page asks of the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// Whether the code on both devices is the same.
    Confirm(u32),
    /// Whether to let a device that starts a pairing with no code do it.
    Authorize,
    /// A PIN of 1 to 16 characters.
    Pin,
    /// A number from 0 to 999999.
    Passkey,
    /// Nothing to answer: a PIN to type on the device.
    DisplayPin(String),
    /// Nothing to answer: a passkey to type on the device.
    DisplayPasskey(u32),
}

/// A question about the device at `path`, called `device` (cut: it comes from the device).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub path: String,
    pub device: String,
    pub question: Question,
}

/// The six digits BlueZ's passkeys are written with.
pub fn code(passkey: u32) -> String {
    format!("{passkey:06}")
}

impl Asking {
    /// What the page says above the buttons.
    pub fn text(&self) -> String {
        let device = &self.device;
        let said = match &self.question {
            // TRANSLATORS: pairing, {code} the six digits both devices show, {device} the other one
            Question::Confirm(passkey) => {
                gettext("Confirme que o código {code} aparece em {device}").replace("{code}", &code(*passkey))
            }
            // TRANSLATORS: pairing, {device} asks to pair with this computer
            Question::Authorize => gettext("{device} quer parear com este computador"),
            // TRANSLATORS: pairing, {device} wants a PIN typed here
            Question::Pin => gettext("Digite o PIN de {device}"),
            // TRANSLATORS: pairing, {device} wants a number typed here
            Question::Passkey => gettext("Digite o código de {device}"),
            // TRANSLATORS: pairing, {code} to type on {device}, then Enter there
            Question::DisplayPin(pin) => {
                gettext("Digite {code} em {device} e aperte Enter").replace("{code}", pin)
            }
            Question::DisplayPasskey(passkey) => {
                gettext("Digite {code} em {device} e aperte Enter").replace("{code}", &code(*passkey))
            }
        };
        said.replace("{device}", device)
    }

    /// Whether the user has a field to type in.
    pub fn typed(&self) -> bool {
        matches!(self.question, Question::Pin | Question::Passkey)
    }

    /// Whether there is a Parear to press: the display questions only wait for the device.
    pub fn answerable(&self) -> bool {
        !matches!(
            self.question,
            Question::DisplayPin(_) | Question::DisplayPasskey(_)
        )
    }
}

/// The most characters of a PIN.
pub const MAX_PIN: usize = 16;

/// Whether `typed` can be sent as a PIN: 1 to 16 characters, none of them a control character.
pub fn pin_acceptable(typed: &str) -> bool {
    let count = typed.chars().count();
    (1..=MAX_PIN).contains(&count) && !typed.chars().any(char::is_control)
}

/// The number `typed` is, when it can be sent as a passkey: digits only, from 0 to 999999.
pub fn passkey(typed: &str) -> Option<u32> {
    if typed.is_empty() || typed.len() > 6 || !typed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    typed.parse().ok()
}

/// What was asked of BlueZ and failed, for [`failure`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    Connect,
    Disconnect,
    Forget,
    PowerOn,
    PowerOff,
}

/// What a failed request says, in plain words, of the device called `name` (empty for the
/// radio): BlueZ's own message (`br-connection-page-timeout`, ...) is for the log, and only
/// picks the words of a failed connection.
pub fn failure(failed: Failed, name: &str, message: &str) -> String {
    let reason = (message.strip_prefix("br-connection-"))
        .or_else(|| message.strip_prefix("le-connection-"))
        .unwrap_or("");
    let text = match failed {
        Failed::Connect => match reason {
            "profile-unavailable" | "not-suppported" | "not-supported" => {
                // TRANSLATORS: a Bluetooth device offers nothing this computer can use, {device} its name
                gettext(
                    "Não foi possível conectar a {device}: ele não oferece nada que este computador saiba usar.",
                )
            }
            "refused" | "key-missing" => {
                // TRANSLATORS: a paired Bluetooth device refused to connect, {device} its name
                gettext("{device} recusou a conexão. Se continuar, esqueça o aparelho e pareie de novo.")
            }
            "busy" | "concurrent-connection-limit" => {
                gettext("O Bluetooth está ocupado. Tente de novo em instantes.")
            }
            // TRANSLATORS: a Bluetooth device did not connect, {device} its name
            _ => gettext("Não foi possível conectar a {device}. Deixe-o ligado e perto, e tente de novo."),
        },
        // TRANSLATORS: a Bluetooth device did not disconnect, {device} its name
        Failed::Disconnect => gettext("Não foi possível desconectar {device}."),
        // TRANSLATORS: a paired Bluetooth device could not be forgotten, {device} its name
        Failed::Forget => gettext("Não foi possível esquecer {device}."),
        Failed::PowerOn => gettext("Não foi possível ligar o Bluetooth."),
        Failed::PowerOff => gettext("Não foi possível desligar o Bluetooth."),
    };
    text.replace("{device}", name)
}

/// What a failed pairing says, in plain words, from the name of the error BlueZ answered with: its
/// own message is for the log, not for the page.
pub fn pairing_failure(error: &str) -> String {
    match error.strip_prefix("org.bluez.Error.").unwrap_or(error) {
        "AuthenticationFailed" => {
            gettext("Não foi possível parear: o código não confere ou o aparelho recusou.")
        }
        "AuthenticationCanceled" | "AuthenticationRejected" | "Rejected" | "Canceled" => {
            gettext("O pareamento foi cancelado.")
        }
        "AuthenticationTimeout" => gettext("O aparelho não respondeu a tempo. Tente de novo."),
        "ConnectionAttemptFailed" | "Failed" | "NotReady" => {
            gettext("Não foi possível falar com o aparelho. Deixe-o ligado e perto, e tente de novo.")
        }
        "AlreadyExists" => gettext("Este aparelho já está pareado."),
        "InProgress" => gettext("Já há um pareamento em andamento."),
        _ => gettext("Não foi possível parear."),
    }
}
