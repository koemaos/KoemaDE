//! The names of the devices, from the lists of the `hwdata` package (`pci.ids`, `usb.ids`).

use std::{fs, path::Path};

use crate::{Bus, Device};

/// The two lists, as text. A list that is not there gives no names.
#[derive(Debug, Default)]
pub struct Names {
    pci: String,
    usb: String,
}

impl Names {
    /// Reads `pci.ids` and `usb.ids` of `dir` (`/usr/share/hwdata`).
    pub fn read(dir: &Path) -> Self {
        // usb.ids has names that are not UTF-8
        let read =
            |file: &str| String::from_utf8_lossy(&fs::read(dir.join(file)).unwrap_or_default()).into_owned();
        Self {
            pci: read("pci.ids"),
            usb: read("usb.ids"),
        }
    }

    /// "Maker Model", or the maker alone when the list has no such model.
    pub fn of(&self, device: &Device) -> Option<String> {
        let list = match device.bus {
            Bus::Pci => &self.pci,
            Bus::Usb => &self.usb,
        };
        // a maker is `vvvv  Name` at the start of a line, its models `\tdddd  Name` under it; the
        // lists of classes and the rest, after the makers, begin with a letter and a space
        let entry = |line: &str, code: u16| {
            let (id, name) = line.split_once("  ")?;
            (id.len() == 4 && u16::from_str_radix(id, 16) == Ok(code)).then(|| name.trim().to_owned())
        };
        let mut lines = list.lines().filter(|line| !line.starts_with('#'));
        let maker = lines.by_ref().find_map(|line| entry(line, device.vendor))?;
        let model = lines
            .take_while(|line| line.starts_with('\t'))
            .filter(|line| !line.starts_with("\t\t"))
            .find_map(|line| entry(&line[1..], device.device));
        Some(match model {
            Some(model) => format!("{maker} {model}"),
            None => maker,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(bus: Bus, vendor: u16, device: u16) -> Device {
        Device {
            bus,
            address: String::new(),
            classes: Vec::new(),
            vendor,
            device,
            boot_vga: false,
            modaliases: Vec::new(),
            label: None,
        }
    }

    #[test]
    fn a_name_is_the_maker_and_the_model_of_its_own_list() {
        let names = Names {
            pci: "# a comment\n10de  NVIDIA Corporation\n\t2882  AD107 [GeForce RTX 4060]\n\t\t1043 8a01  A subsystem\n\
                  \t2900  Another\n10ec  Realtek\n\t2882  Not this one\nC 03  Display controller\n\t00  VGA\n"
                .to_owned(),
            usb: "0bda  Realtek Semiconductor Corp.\n\tb812  RTL88x2bu [AC1200 Techkey]\n".to_owned(),
        };
        let of = |bus, vendor, model| names.of(&device(bus, vendor, model));
        assert_eq!(
            of(Bus::Pci, 0x10de, 0x2882).as_deref(),
            Some("NVIDIA Corporation AD107 [GeForce RTX 4060]")
        );
        assert_eq!(
            of(Bus::Pci, 0x10de, 0x2900).as_deref(),
            Some("NVIDIA Corporation Another")
        );
        assert_eq!(
            of(Bus::Pci, 0x10de, 0x8a01).as_deref(),
            Some("NVIDIA Corporation"),
            "a subsystem is no model"
        );
        assert_eq!(
            of(Bus::Pci, 0x10de, 0x1111).as_deref(),
            Some("NVIDIA Corporation"),
            "the next maker's models are not its"
        );
        assert_eq!(of(Bus::Pci, 0x0003, 0x0000), None, "a class line is no maker");
        assert_eq!(
            of(Bus::Pci, 0x0bda, 0xb812),
            None,
            "the USB list is not asked about a PCI device"
        );
        assert_eq!(
            of(Bus::Usb, 0x0bda, 0xb812).as_deref(),
            Some("Realtek Semiconductor Corp. RTL88x2bu [AC1200 Techkey]")
        );
        assert_eq!(Names::default().of(&device(Bus::Pci, 0x10de, 0x2882)), None);
    }
}
