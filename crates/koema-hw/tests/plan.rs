//! The plan for trees of devices written as `/sys` has them, and the program over one of them.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use koema_hw::{Bus, Driver, Kind, devices, nvidia::Branch, packages, packages32, plan};

/// A modalias no kernel has a module for, and what `claimed` below says of it.
const UNCLAIMED: &str = "usb:vFFFFpFFFFd0000dcFFdscFFdpFFicFFiscFFipFFin00";

fn claimed(modalias: &str) -> bool {
    modalias != UNCLAIMED
}

fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("koema-hw-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("bus/pci/devices")).unwrap();
    root
}

fn files(dir: &Path, list: &[(&str, &str)]) {
    fs::create_dir_all(dir).unwrap();
    for (file, value) in list {
        fs::write(dir.join(file), format!("{value}\n")).unwrap();
    }
}

/// A PCI device: (address, class, vendor, device, boot_vga).
fn pci(root: &Path, list: &[(&str, &str, &str, &str, Option<&str>)]) {
    for (address, class, vendor, device, boot_vga) in list {
        let dir = root.join("bus/pci/devices").join(address);
        files(&dir, &[("class", class), ("vendor", vendor), ("device", device)]);
        if let Some(value) = boot_vga {
            files(&dir, &[("boot_vga", value)]);
        }
    }
}

/// A USB device with its interfaces, each (class, subclass, protocol, modalias).
fn usb(root: &Path, address: &str, ids: (&str, &str), class: &str, interfaces: &[(&str, &str, &str, &str)]) {
    let devices = root.join("bus/usb/devices");
    files(
        &devices.join(address),
        &[("idVendor", ids.0), ("idProduct", ids.1), ("bDeviceClass", class)],
    );
    for (number, (class, sub, protocol, modalias)) in interfaces.iter().enumerate() {
        files(
            &devices.join(format!("{address}:1.{number}")),
            &[
                ("bInterfaceClass", class),
                ("bInterfaceSubClass", sub),
                ("bInterfaceProtocol", protocol),
            ],
        );
        // no modalias file: nothing to ask the kernel about, and the device counts as served (the
        // program asks the real `modprobe`, which knows none of this tree's devices)
        if !modalias.is_empty() {
            files(
                &devices.join(format!("{address}:1.{number}")),
                &[("modalias", modalias)],
            );
        }
    }
}

/// A desktop: a current NVIDIA card with its HDMI sound, the board's sound, a wired card, a Wi-Fi
/// card, and a device of no interest (the SMBus).
const DESKTOP: [(&str, &str, &str, &str, Option<&str>); 6] = [
    ("0000:05:00.0", "0x028000", "0x8086", "0x2725", None),
    ("0000:00:1f.3", "0x040300", "0x8086", "0x7a50", None),
    ("0000:01:00.0", "0x030000", "0x10de", "0x2882", Some("1")),
    ("0000:01:00.1", "0x040300", "0x10de", "0x22be", None),
    ("0000:04:00.0", "0x020000", "0x10ec", "0x8125", None),
    ("0000:00:1f.4", "0x0c0500", "0x8086", "0x7a23", None),
];

/// The desktop's USB side: a root hub and a hub, a keyboard, a Bluetooth adapter, a webcam with a
/// microphone, and a Wi-Fi stick no module claims.
fn desktop_usb(root: &Path) {
    usb(root, "usb1", ("1d6b", "0002"), "09", &[("09", "00", "00", "")]);
    usb(root, "1-2", ("05e3", "0610"), "09", &[("09", "00", "02", "")]);
    usb(root, "1-4", ("0db0", "ea43"), "00", &[("03", "01", "01", "")]);
    usb(
        root,
        "1-14",
        ("8087", "0029"),
        "e0",
        &[("e0", "01", "01", ""), ("e0", "01", "01", "")],
    );
    usb(
        root,
        "1-2.3",
        ("291a", "3369"),
        "ef",
        &[
            ("0e", "01", "00", ""),
            ("01", "01", "00", ""),
            ("03", "00", "00", ""),
        ],
    );
    usb(
        root,
        "1-9",
        ("0bda", "b812"),
        "00",
        &[("ff", "ff", "ff", UNCLAIMED)],
    );
    files(
        &root.join("bus/usb/devices/1-9"),
        &[("manufacturer", "Realtek"), ("product", "802.11ac NIC")],
    );
}

#[test]
fn the_desktop_with_a_current_nvidia_card_gets_its_driver_and_nothing_else() {
    let root = root("desktop");
    pci(&root, &DESKTOP);
    let items = plan(&devices(&root).unwrap(), &claimed);
    let seen: Vec<_> = items
        .iter()
        .map(|item| (item.device.address.as_str(), item.kind, item.driver))
        .collect();
    assert_eq!(
        seen,
        [
            ("0000:00:1f.3", Kind::Audio, Driver::System),
            ("0000:01:00.0", Kind::Video, Driver::Nvidia(Branch::Current)),
            // 10de and above the floor of the table, but sound: by class it is no video card
            ("0000:01:00.1", Kind::Audio, Driver::System),
            ("0000:04:00.0", Kind::Network, Driver::System),
            ("0000:05:00.0", Kind::Network, Driver::System),
        ]
    );
    assert!(items[1].device.boot_vga);
    assert_eq!(
        packages(&items),
        ["nvidia-open", "nvidia-utils", "libva-nvidia-driver"]
    );
    assert_eq!(packages32(&items), ["lib32-nvidia-utils"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn usb_devices_are_in_the_plan_by_what_they_are_and_one_with_no_driver_always_is() {
    let root = root("usb");
    desktop_usb(&root);
    // two PCI devices of no interest that no module claims: a disk controller, which matters, and
    // the chipset's shared memory, which has no driver anywhere
    pci(
        &root,
        &[
            ("0000:00:14.0", "0x010802", "0x8086", "0x7a27", None),
            ("0000:00:14.2", "0x050000", "0x8086", "0x7a27", None),
        ],
    );
    for address in ["0000:00:14.0", "0000:00:14.2"] {
        files(
            &root.join("bus/pci/devices").join(address),
            &[("modalias", UNCLAIMED)],
        );
    }
    let found = devices(&root).unwrap();
    assert!(
        found
            .iter()
            .all(|device| device.address != "usb1" && device.address != "1-2"),
        "no hubs"
    );
    let items = plan(&found, &claimed);
    let seen: Vec<_> = items
        .iter()
        .map(|item| {
            (
                item.device.bus,
                item.device.address.as_str(),
                item.kind,
                item.driver,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (Bus::Pci, "0000:00:14.0", Kind::Other, Driver::Missing),
            (Bus::Usb, "1-14", Kind::Bluetooth, Driver::System),
            // a camera before anything else it also is (sound, buttons)
            (Bus::Usb, "1-2.3", Kind::Camera, Driver::System),
            // the keyboard (1-4) is served and of no interest: not here
            (Bus::Usb, "1-9", Kind::Other, Driver::Missing),
        ]
    );
    assert_eq!(items[3].device.label.as_deref(), Some("Realtek 802.11ac NIC"));
    assert!(packages(&items).is_empty());
    assert!(
        packages32(&items).is_empty(),
        "no NVIDIA card, no NVIDIA library of 32 bits"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_laptop_with_two_cards_has_both_in_the_plan() {
    let root = root("laptop");
    pci(
        &root,
        &[
            ("0000:00:02.0", "0x030000", "0x8086", "0x46a6", Some("1")),
            // a 3D controller (0302), as the second card of a laptop is
            ("0000:01:00.0", "0x030200", "0x10de", "0x1c8d", Some("0")),
        ],
    );
    let items = plan(&devices(&root).unwrap(), &claimed);
    assert_eq!(items[0].driver, Driver::System);
    assert!(items[0].device.boot_vga && !items[1].device.boot_vga);
    assert_eq!(
        items[1].driver,
        Driver::Nvidia(Branch::Legacy580),
        "GeForce GTX 1050"
    );
    assert_eq!(
        packages(&items),
        [
            "nvidia-580xx-dkms",
            "nvidia-580xx-utils",
            "linux-headers",
            "libva-nvidia-driver"
        ]
    );
    assert!(
        packages32(&items).is_empty(),
        "the 580 branch has no 32-bit package yet"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_old_nvidia_card_and_a_broadcom_wifi() {
    let root = root("old");
    pci(
        &root,
        &[
            ("0000:01:00.0", "0x030000", "0x10de", "0x11c0", Some("1")),
            ("0000:02:00.0", "0x028000", "0x14e4", "0x43a0", None),
            // a Broadcom card the kernel serves
            ("0000:03:00.0", "0x020000", "0x14e4", "0x1682", None),
        ],
    );
    let items = plan(&devices(&root).unwrap(), &claimed);
    assert_eq!(
        items[0].driver,
        Driver::Nvidia(Branch::Nouveau),
        "GeForce GTX 660"
    );
    assert_eq!(items[1].driver, Driver::BroadcomWl);
    assert_eq!(items[2].driver, Driver::System);
    assert_eq!(packages(&items), ["broadcom-wl-dkms", "linux-headers"]);
    assert!(
        packages32(&items).is_empty(),
        "nothing of 32 bits for the open driver"
    );
    fs::remove_dir_all(root).unwrap();
}

fn koema_hw(sys: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let ids = sys.join("ids");
    // the machine's kernel and `modprobe` are left out of the test: a `modprobe` that knows no
    // module, and a list of modules that exists for the running kernel (a container has none)
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap();
    files(
        &sys.join("modules").join(release.trim()),
        &[("modules.alias", "")],
    );
    let bin = sys.join("bin");
    files(&bin, &[("modprobe", "#!/bin/sh\nexit 1\n")]);
    let modprobe = bin.join("modprobe");
    fs::set_permissions(&modprobe, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let output = Command::new(env!("CARGO_BIN_EXE_koema-hw"))
        .args(args)
        .env("PATH", path)
        .env("KOEMA_HW_MODULES", sys.join("modules"))
        .env("KOEMA_HW_SYS", sys)
        .env("KOEMA_HW_IDS", &ids)
        .env("LC_ALL", "C")
        .env_remove("LANGUAGE")
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn the_program_prints_the_plan_with_names_and_refuses_arguments() {
    let root = root("program");
    pci(&root, &DESKTOP);
    desktop_usb(&root);
    files(
        &root.join("ids"),
        &[
            (
                "pci.ids",
                "10de  NVIDIA Corporation\n\t2882  AD107 [GeForce RTX 4060]",
            ),
            ("usb.ids", "8087  Intel Corp.\n\t0029  AX200 Bluetooth"),
        ],
    );
    let (code, out, _) = koema_hw(&root, &[]);
    assert_eq!(code, Some(0));
    let expected = "\
Som: 8086:7a50: já atendido pelo sistema
Vídeo (a placa da tela): NVIDIA Corporation AD107 [GeForce RTX 4060] (10de:2882): driver proprietário mais novo da NVIDIA
Som: NVIDIA Corporation (10de:22be): já atendido pelo sistema
Rede: 10ec:8125: já atendido pelo sistema
Rede: 8086:2725: já atendido pelo sistema
Bluetooth: Intel Corp. AX200 Bluetooth (USB 8087:0029): já atendido pelo sistema
Câmera: USB 291a:3369: já atendido pelo sistema
Outro dispositivo: Realtek 802.11ac NIC (USB 0bda:b812): sem driver: o sistema não tem um para este dispositivo

A instalar: nvidia-open nvidia-utils libva-nvidia-driver
";
    assert_eq!(out, expected);

    // never `instalar` here: run as root (in a container) it would call the real pacman
    let (code, out, err) = koema_hw(&root, &["mostrar"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(err.starts_with("uso: koema-hw"), "{err}");
    fs::remove_dir_all(&root).unwrap();

    let (code, _, err) = koema_hw(&root, &[]);
    assert_eq!(code, Some(1), "a tree that is not there");
    assert!(err.starts_with("koema-hw: "), "{err}");
}

#[test]
fn a_machine_with_nothing_to_show_says_so() {
    let root = root("empty");
    pci(&root, &[("0000:00:1f.4", "0x0c0500", "0x8086", "0x7a23", None)]);
    let (code, out, _) = koema_hw(&root, &[]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out,
        "Nenhum dispositivo de vídeo, rede, som, Bluetooth ou câmera foi encontrado.\n"
    );
    fs::remove_dir_all(root).unwrap();
}
