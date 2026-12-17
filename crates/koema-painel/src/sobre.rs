//! The Sobre page, in the Sistema group: what this computer and this KoemaOS are, to read and to
//! copy into a request for help. It has no option cards and no file; the view of its own is
//! `src/sobre_view.rs`, and what it shows is made here, from plain files under a root folder
//! ([`root`]): `/etc/os-release`, `/etc/hostname`, `/proc/cpuinfo`, `/proc/meminfo`,
//! `/proc/sys/kernel/osrelease`, the pacman database for the packages' versions (read as files,
//! never by running pacman) and `/sys/class/drm` for the graphics card.
//!
//! The graphics card is named by its PCI ids in `/sys/class/drm/card*/device/{vendor,device}`,
//! which anyone can read, through the `pci.ids` list of the `hwdata` package; without the list,
//! the ids themselves. What cannot be read is "desconhecido", never an empty field.

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use gtk4::{gio, prelude::*};
use koema_shell::updates::size_text;

use crate::Page;

pub const ID: &str = "sobre";

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "help-about-symbolic",
        name: gettext("Sobre"),
        about: gettext("O que é este computador e esta versão do KoemaOS."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}

/// The folder standing for `/`: `KOEMA_SOBRE_ROOT` names another (the tests' own, with fixtures).
pub fn root() -> PathBuf {
    std::env::var_os("KOEMA_SOBRE_ROOT").map_or_else(|| "/".into(), Into::into)
}

/// The size and the free room of the filesystem of `path`, in bytes.
pub fn disk_of(path: &Path) -> Option<(u64, u64)> {
    let info = gio::File::for_path(path)
        .query_filesystem_info("filesystem::size,filesystem::free", gio::Cancellable::NONE)
        .ok()?;
    Some((
        info.attribute_uint64("filesystem::size"),
        info.attribute_uint64("filesystem::free"),
    ))
}

/// What the page lists, as (name, value), in its order. `disk` is [`disk_of`] the root.
pub fn facts(root: &Path, disk: Option<(u64, u64)>) -> Vec<(String, String)> {
    let read = |path: &str| std::fs::read_to_string(root.join(path)).ok();
    let one_line = |path: &str| {
        read(path)
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    };
    let os_release = read("etc/os-release").unwrap_or_default();
    let cpuinfo = read("proc/cpuinfo").unwrap_or_default();
    let system = value_of(&os_release, "PRETTY_NAME");
    let version = package_version(root, "koemaos").or_else(|| value_of(&os_release, "VERSION_ID"));
    let processor = value_after(&cpuinfo, "model name").map(|name| {
        let threads = cpuinfo
            .lines()
            .filter(|line| line.starts_with("processor"))
            .count();
        match threads {
            0 | 1 => name,
            threads => format!("{name} ({threads} threads)"),
        }
    });
    let memory = (read("proc/meminfo").as_deref())
        .and_then(|meminfo| value_after(meminfo, "MemTotal"))
        .and_then(|kb| kb.trim_end_matches("kB").trim().parse::<u64>().ok())
        .map(|kb| size_text(kb * 1024));
    let disk = disk.map(|(size, free)| {
        gettext("{size} no total, {free} livres")
            .replace("{size}", &size_text(size))
            .replace("{free}", &size_text(free))
    });
    // the version the Painel was built with, when no package of that name is installed
    let own = || Some(env!("CARGO_PKG_VERSION").to_owned());
    let rows = [
        (gettext("Sistema"), system),
        (gettext("Versão do sistema"), version),
        (
            gettext("Nome do computador"),
            one_line("etc/hostname").or_else(|| one_line("proc/sys/kernel/hostname")),
        ),
        (gettext("Processador"), processor),
        (gettext("Memória"), memory),
        (gettext("Placa de vídeo"), graphics_cards(root)),
        (gettext("Disco (/)"), disk),
        (gettext("Kernel"), one_line("proc/sys/kernel/osrelease")),
        (
            gettext("Koema Comp"),
            package_version(root, "koema-comp").or_else(own),
        ),
        (
            gettext("Koema Shell"),
            package_version(root, "koema-shell").or_else(own),
        ),
    ];
    let unknown = gettext("desconhecido");
    rows.into_iter()
        .map(|(name, value)| (name, value.unwrap_or_else(|| unknown.clone())))
        .collect()
}

/// `facts` as the text the button copies: a line for each, "name: value".
pub fn as_text(facts: &[(String, String)]) -> String {
    facts
        .iter()
        .map(|(name, value)| format!("{name}: {value}\n"))
        .collect()
}

/// The value of `KEY=value` (quotes off) in an `os-release`.
fn value_of(text: &str, key: &str) -> Option<String> {
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))?;
    Some(value.trim().trim_matches(['"', '\'']).to_owned()).filter(|value| !value.is_empty())
}

/// The first `key : value` line of `/proc`'s files.
fn value_after(text: &str, key: &str) -> Option<String> {
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix(key)?.trim_start().strip_prefix(':'))?;
    Some(value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// The version of the package `name` the pacman database lists, as "version-release": its folder
/// is `name-version-release`.
fn package_version(root: &Path, name: &str) -> Option<String> {
    std::fs::read_dir(root.join("var/lib/pacman/local"))
        .ok()?
        .flatten()
        .find_map(|entry| {
            let entry = entry.file_name().into_string().ok()?;
            let mut parts = entry.rsplitn(3, '-');
            let (release, version) = (parts.next()?, parts.next()?);
            (parts.next()? == name).then(|| format!("{version}-{release}"))
        })
}

/// The graphics cards the kernel knows (`card0`, `card1`, not their outputs), by name.
fn graphics_cards(root: &Path) -> Option<String> {
    let ids = ["usr/share/hwdata/pci.ids", "usr/share/misc/pci.ids"]
        .iter()
        .find_map(|path| std::fs::read_to_string(root.join(path)).ok())
        .unwrap_or_default();
    let mut cards: Vec<String> = std::fs::read_dir(root.join("sys/class/drm"))
        .ok()?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            name.strip_prefix("card")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    cards.sort();
    let id = |card: &str, file: &str| {
        let text =
            std::fs::read_to_string(root.join("sys/class/drm").join(card).join("device").join(file)).ok()?;
        Some(text.trim().trim_start_matches("0x").to_lowercase()).filter(|id| !id.is_empty())
    };
    let names: Vec<String> = cards
        .iter()
        .filter_map(|card| {
            let (vendor, device) = (id(card, "vendor")?, id(card, "device")?);
            Some(match pci_names(&ids, &vendor, &device) {
                (Some(vendor), Some(device)) => format!("{vendor} {device}"),
                _ => format!("{vendor}:{device}"),
            })
        })
        .collect();
    Some(names.join(", ")).filter(|names| !names.is_empty())
}

/// The names `pci.ids` gives the vendor and the device (hexadecimal, lowercase, no `0x`).
fn pci_names<'a>(ids: &'a str, vendor: &str, device: &str) -> (Option<&'a str>, Option<&'a str>) {
    let mut found = None;
    let mut in_vendor = false;
    for line in ids.lines().filter(|line| !line.starts_with('#')) {
        match line.strip_prefix('\t') {
            // a device of the vendor; the lines with two tabs are its subsystems
            Some(device_line) if in_vendor && !device_line.starts_with('\t') => {
                if let Some((_, name)) = device_line.split_once("  ").filter(|(id, _)| *id == device) {
                    return (found, Some(name.trim()));
                }
            }
            Some(_) => {}
            None => {
                in_vendor = false;
                if let Some((_, name)) = line.split_once("  ").filter(|(id, _)| *id == vendor) {
                    found = Some(name.trim());
                    in_vendor = true;
                }
            }
        }
    }
    (found, None)
}
