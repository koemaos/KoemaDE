//! `koema-hw`: which driver each device of the machine needs.
//!
//! The image already carries the microcode, the firmware, Mesa and the guest tools of the virtual
//! machines, and the installer copies them to the disk. So most devices need nothing; what is
//! left to install is the NVIDIA driver and Broadcom's own Wi-Fi driver. A device that no module
//! of the kernel claims is said to have no driver, whatever it is.

pub mod apply;
pub mod names;
pub mod nvidia;

use std::{fs, io, path::Path};

use gettextrs::gettext;

pub use names::Names;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Pci,
    Usb,
}

/// A PCI or USB device, as `/sys/bus/{pci,usb}/devices` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub bus: Bus,
    pub address: String,
    /// What it is, as class, subclass and protocol (`0x030000` is a PCI VGA controller): the one
    /// class of a PCI device, the class of each interface of a USB device.
    pub classes: Vec<u32>,
    pub vendor: u16,
    pub device: u16,
    /// The card the firmware started the screen on.
    pub boot_vga: bool,
    /// What the kernel matches drivers against: one for a PCI device, one per USB interface.
    pub modaliases: Vec<String>,
    /// The name a USB device gives itself.
    pub label: Option<String>,
}

fn text(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

fn hex(path: &Path) -> Option<u32> {
    u32::from_str_radix(text(path)?.trim_start_matches("0x"), 16).ok()
}

/// The PCI and USB devices under `sys` (`/sys` on a real machine), PCI first, in address order.
/// USB hubs are left out. A machine with no USB (or no PCI) folder just has none of those.
///
/// The driver bound now is not read: it says nothing about the driver the device should have.
pub fn devices(sys: &Path) -> io::Result<Vec<Device>> {
    let list = |bus: &str| -> io::Result<Vec<std::path::PathBuf>> {
        let mut dirs = Vec::new();
        match fs::read_dir(sys.join("bus").join(bus).join("devices")) {
            Ok(entries) => {
                for entry in entries {
                    dirs.push(entry?.path());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        dirs.sort();
        Ok(dirs)
    };
    let name = |dir: &Path| dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // a tree with neither folder is not a /sys at all
    if !sys.join("bus/pci/devices").is_dir() && !sys.join("bus/usb/devices").is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no bus/pci/devices and no bus/usb/devices",
        ));
    }
    let mut found = Vec::new();
    for dir in list("pci")? {
        let (Some(class), Some(vendor), Some(device)) = (
            hex(&dir.join("class")),
            hex(&dir.join("vendor")),
            hex(&dir.join("device")),
        ) else {
            continue;
        };
        found.push(Device {
            bus: Bus::Pci,
            address: name(&dir),
            classes: vec![class],
            vendor: vendor as u16,
            device: device as u16,
            boot_vga: hex(&dir.join("boot_vga")) == Some(1),
            modaliases: text(&dir.join("modalias")).into_iter().collect(),
            label: None,
        });
    }
    let usb = list("usb")?;
    for dir in &usb {
        // `1-2.3` is a device and `1-2.3:1.0` one of its interfaces; `usb1` is a root hub
        let address = name(dir);
        let (Some(vendor), Some(device)) = (hex(&dir.join("idVendor")), hex(&dir.join("idProduct"))) else {
            continue;
        };
        if address.contains(':') || hex(&dir.join("bDeviceClass")) == Some(0x09) {
            continue;
        }
        let interfaces = usb
            .iter()
            .filter(|other| name(other).starts_with(&format!("{address}:")));
        let (mut classes, mut modaliases) = (Vec::new(), Vec::new());
        for interface in interfaces {
            let part = |file: &str| hex(&interface.join(file)).unwrap_or(0);
            classes.push(
                part("bInterfaceClass") << 16 | part("bInterfaceSubClass") << 8 | part("bInterfaceProtocol"),
            );
            modaliases.extend(text(&interface.join("modalias")));
        }
        let label = match (text(&dir.join("manufacturer")), text(&dir.join("product"))) {
            (Some(maker), Some(product)) if !product.starts_with(&maker) => {
                Some(format!("{maker} {product}"))
            }
            (_, Some(product)) => Some(product),
            (maker, None) => maker,
        };
        found.push(Device {
            bus: Bus::Usb,
            address,
            classes,
            vendor: vendor as u16,
            device: device as u16,
            boot_vga: false,
            modaliases,
            label,
        });
    }
    Ok(found)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Network,
    Audio,
    Bluetooth,
    Camera,
    /// Anything else: it is in the plan only when it has no driver.
    Other,
}

/// What a device gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    /// What the installed system already has serves it.
    System,
    Nvidia(nvidia::Branch),
    /// Broadcom's own Wi-Fi driver, for the cards the kernel's drivers do not serve.
    BroadcomWl,
    /// No module of the kernel claims it, and Arch has no package that would.
    Missing,
}

impl Driver {
    /// The packages to install for it (none: nothing to do).
    pub fn packages(self) -> &'static [&'static str] {
        match self {
            Driver::Nvidia(nvidia::Branch::Current) => {
                &["nvidia-open", "nvidia-utils", "libva-nvidia-driver"]
            }
            // DKMS: no ready-made module follows Arch's kernel for this branch
            Driver::Nvidia(nvidia::Branch::Legacy580) => &[
                "nvidia-580xx-dkms",
                "nvidia-580xx-utils",
                "linux-headers",
                "libva-nvidia-driver",
            ],
            Driver::BroadcomWl => &["broadcom-wl-dkms", "linux-headers"],
            Driver::System | Driver::Missing | Driver::Nvidia(nvidia::Branch::Nouveau) => &[],
        }
    }

    /// The 32-bit libraries that go with the driver (Steam and Proton load them next to the 64-bit
    /// ones). They ask for the very version of the driver's utilities: they go in its transaction
    /// and out with it. Not among `packages`: a system without the `multilib` repository, or the
    /// driver files of the image (which carry none), still gets the driver.
    pub fn packages32(self) -> &'static [&'static str] {
        match self {
            Driver::Nvidia(nvidia::Branch::Current) => &["lib32-nvidia-utils"],
            // the 580 branch has no 32-bit package in the repositories yet
            _ => &[],
        }
    }
}

/// One device of the plan and the driver chosen for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub device: Device,
    pub kind: Kind,
    pub driver: Driver,
}

/// The Broadcom cards that need `wl`: the list of chwd's `broadcom-wl` profile (chwd 1.25.0,
/// GPL-3.0-or-later, CachyOS), vendors 14e4 and 14a4.
const BROADCOM_WL: [u16; 20] = [
    0x4311, 0x4312, 0x4315, 0x4727, 0x4328, 0x4329, 0x432a, 0x432b, 0x432c, 0x432d, 0x0576, 0x4353, 0x4357,
    0x4358, 0x4359, 0x4365, 0x4331, 0x43b1, 0x43a0, 0x4360,
];

fn kind(device: &Device) -> Kind {
    let has =
        |test: &dyn Fn(u32, u32) -> bool| device.classes.iter().any(|class| test(class >> 16, class >> 8));
    match device.bus {
        // by class first: an NVIDIA card's HDMI sound (10de too) is not a video card
        Bus::Pci if has(&|base, _| base == 0x03) => Kind::Video,
        Bus::Pci if has(&|base, _| base == 0x02) => Kind::Network,
        Bus::Pci if has(&|_, sub| matches!(sub, 0x0401 | 0x0403)) => Kind::Audio,
        Bus::Pci => Kind::Other,
        // a webcam has sound too, a headset has buttons: the first that fits, in this order
        Bus::Usb if has(&|base, _| base == 0x0e) => Kind::Camera,
        Bus::Usb if has(&|base, _| base == 0x01) => Kind::Audio,
        Bus::Usb if device.classes.contains(&0xe00101) => Kind::Bluetooth,
        // communications, CDC data, and the wireless controllers that are not Bluetooth
        Bus::Usb if has(&|base, _| matches!(base, 0x02 | 0x0a | 0xe0)) => Kind::Network,
        Bus::Usb => Kind::Other,
    }
}

/// The devices worth showing among `devices`, each with its driver: video, network, sound,
/// Bluetooth and cameras, and whatever else has no driver (but for the board's own plumbing). `claimed` says whether some module of
/// the kernel matches a modalias; a device with no modalias to ask about counts as served.
pub fn plan(devices: &[Device], claimed: &dyn Fn(&str) -> bool) -> Vec<Item> {
    devices
        .iter()
        .filter_map(|device| {
            let kind = kind(device);
            let served = device.modaliases.is_empty() || device.modaliases.iter().any(|alias| claimed(alias));
            let driver = match (device.bus, kind, device.vendor) {
                (Bus::Pci, Kind::Video, 0x10de) => Driver::Nvidia(nvidia::branch(device.device)),
                (Bus::Pci, Kind::Network, 0x14e4 | 0x14a4) if BROADCOM_WL.contains(&device.device) => {
                    Driver::BroadcomWl
                }
                _ if served => Driver::System,
                _ => Driver::Missing,
            };
            // parts of the board that have no driver on any system and need none: memory and
            // bridges, the processor's own devices, system and signal-processing peripherals
            let plumbing = device.bus == Bus::Pci
                && device
                    .classes
                    .iter()
                    .any(|class| matches!(class >> 16, 0x00 | 0x05 | 0x06 | 0x08 | 0x0b | 0x11 | 0xff));
            let shown = kind != Kind::Other || (driver == Driver::Missing && !plumbing);
            shown.then(|| Item {
                device: device.clone(),
                kind,
                driver,
            })
        })
        .collect()
}

/// The packages of the whole plan, each once, in the order they first appear.
pub fn packages(items: &[Item]) -> Vec<&'static str> {
    each_once(items.iter().flat_map(|item| item.driver.packages()))
}

/// The 32-bit libraries of the whole plan (see `Driver::packages32`), each once.
pub fn packages32(items: &[Item]) -> Vec<&'static str> {
    each_once(items.iter().flat_map(|item| item.driver.packages32()))
}

fn each_once<'a>(packages: impl Iterator<Item = &'a &'static str>) -> Vec<&'static str> {
    let mut all = Vec::new();
    for package in packages {
        if !all.contains(package) {
            all.push(*package);
        }
    }
    all
}

/// The plan as the text `koema-hw` prints.
pub fn report(items: &[Item], names: &Names) -> String {
    if items.is_empty() {
        return gettext("Nenhum dispositivo de vídeo, rede, som, Bluetooth ou câmera foi encontrado.") + "\n";
    }
    let mut text = String::new();
    for item in items {
        let kind = match item.kind {
            Kind::Video if item.device.boot_vga => gettext("Vídeo (a placa da tela)"),
            Kind::Video => gettext("Vídeo"),
            Kind::Network => gettext("Rede"),
            Kind::Audio => gettext("Som"),
            Kind::Bluetooth => gettext("Bluetooth"),
            Kind::Camera => gettext("Câmera"),
            Kind::Other => gettext("Outro dispositivo"),
        };
        let driver = match item.driver {
            Driver::System => gettext("já atendido pelo sistema"),
            Driver::Nvidia(nvidia::Branch::Current) => gettext("driver proprietário mais novo da NVIDIA"),
            Driver::Nvidia(nvidia::Branch::Legacy580) => {
                gettext("driver proprietário da NVIDIA do ramo 580, o último que atende esta placa")
            }
            Driver::Nvidia(nvidia::Branch::Nouveau) => gettext(
                "driver aberto (nouveau): o driver proprietário desta placa é antigo e não abre a área de trabalho do Koema",
            ),
            Driver::BroadcomWl => gettext("driver de Wi-Fi da própria Broadcom (wl)"),
            Driver::Missing => gettext("sem driver: o sistema não tem um para este dispositivo"),
        };
        let bus = match item.device.bus {
            Bus::Pci => "",
            Bus::Usb => "USB ",
        };
        let codes = format!("{bus}{:04x}:{:04x}", item.device.vendor, item.device.device);
        // the list of names first; a USB device not in it says its own name
        let name = names.of(&item.device).or_else(|| item.device.label.clone());
        text += &match name {
            Some(name) => format!("{kind}: {name} ({codes}): {driver}\n"),
            None => format!("{kind}: {codes}: {driver}\n"),
        };
    }
    let packages = packages(items);
    text += "\n";
    text += &if packages.is_empty() {
        gettext("Nada a instalar.")
    } else {
        gettext("A instalar: {packages}").replace("{packages}", &packages.join(" "))
    };
    text + "\n"
}
