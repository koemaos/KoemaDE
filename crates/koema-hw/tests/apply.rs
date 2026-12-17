//! `install` and `check` against a made-up root folder and made-up commands: the real `pacman`,
//! `mkinitcpio` and `lsinitcpio` are never run.

use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
};

use koema_hw::{
    Bus, Device, Driver, Item, Kind,
    apply::{
        DROP_IN, GRUBENV, System, after_transaction, check, install, screen_came_up, without_32_notice,
        without_boot_notice,
    },
    nvidia::Branch,
};

const RELEASE: &str = "7.3.6-arch1-2";

/// A root with the kernel `linux` installed, and `boot/vmlinuz-linux` (it boots from this root, as an installed system).
fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("koema-hw-apply-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    kernel(&root, RELEASE, "linux");
    fs::create_dir_all(root.join("boot")).unwrap();
    fs::write(root.join("boot/vmlinuz-linux"), "").unwrap();
    root
}

fn kernel(root: &Path, release: &str, package: &str) {
    let dir = root.join("usr/lib/modules").join(release);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("pkgbase"), format!("{package}\n")).unwrap();
}

fn module(root: &Path, release: &str, dir: &str) {
    let dir = root.join("usr/lib/modules").join(release).join(dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("nvidia.ko.zst"), "").unwrap();
}

/// The plan of a machine whose one card gets `driver`.
fn plan(driver: Driver) -> Vec<Item> {
    vec![Item {
        device: Device {
            bus: Bus::Pci,
            address: "0000:01:00.0".to_owned(),
            classes: vec![0x030000],
            vendor: 0x10de,
            device: 0x2882,
            boot_vga: true,
            modaliases: Vec::new(),
            label: None,
        },
        kind: Kind::Video,
        driver,
    }]
}

/// Made-up commands. `installed`: what `pacman -Qq` finds. `pacman -S` and `pacman -U` put the
/// module of `module_for` in the root and the packages in `installed`; `mkinitcpio -P` puts in the
/// boot images what the drop-in asks for. Every command that changes something is in `ran`.
struct Fake {
    root: PathBuf,
    installed: RefCell<Vec<String>>,
    repository_linux: &'static str,
    module_for: &'static str,
    images_have_module: RefCell<bool>,
    ran: RefCell<Vec<String>>,
    /// The repositories have the 32-bit libraries (the `multilib` repository is on).
    multilib: Cell<bool>,
    /// A transaction with a 32-bit package in it fails and does nothing (the repositories out of step).
    refuse_32: bool,
    /// The lists of the repositories were renewed and the system was not updated: `glibc` is older
    /// than the repositories' (`lib32-glibc` pins the very version of it).
    stale: Cell<bool>,
}

impl Fake {
    fn new(root: &Path, installed: &[&str]) -> Self {
        Self {
            root: root.to_owned(),
            installed: RefCell::new(installed.iter().map(|name| name.to_string()).collect()),
            repository_linux: "7.3.6.arch1-2",
            module_for: RELEASE,
            images_have_module: RefCell::new(false),
            ran: RefCell::new(Vec::new()),
            multilib: Cell::new(true),
            refuse_32: false,
            stale: Cell::new(false),
        }
    }
}

impl System for Fake {
    fn query(&self, program: &str, args: &[&str]) -> (bool, String) {
        match (program, args) {
            ("pacman", ["-Qq", package]) => (
                self.installed.borrow().iter().any(|name| name == package),
                String::new(),
            ),
            ("pacman", ["-Q", "linux"]) => (true, "linux 7.3.6.arch1-2\n".to_owned()),
            ("pacman", ["-Sp", "--print-format", "%v", "linux"]) => {
                (true, format!("{}\n", self.repository_linux))
            }
            // the version of a package in the repositories; none for a name they do not have
            ("pacman", ["-Sp", "--print-format", "%v", "lib32-nvidia-utils"]) => (
                self.multilib.get(),
                if self.multilib.get() { "620.85.02-1\n" } else { "" }.to_owned(),
            ),
            // what a 32-bit twin pins: the installed version, and the repositories'
            ("pacman", ["-Q", "glibc"]) => (true, "glibc 2.44-1\n".to_owned()),
            ("pacman", ["-Q", "nvidia-utils"]) => {
                let has = self.installed.borrow().iter().any(|name| name == "nvidia-utils");
                (
                    has,
                    if has { "nvidia-utils 620.85.02-1\n" } else { "" }.to_owned(),
                )
            }
            ("pacman", ["-Sp", "--print-format", "%v", "glibc"]) => (
                true,
                if self.stale.get() { "2.45-1\n" } else { "2.44-1\n" }.to_owned(),
            ),
            ("pacman", ["-Sp", "--print-format", "%v", "nvidia-utils"]) => (true, "620.85.02-1\n".to_owned()),
            ("pacman", ["-Qlp", _]) => (
                true,
                format!(
                    // `pacman -Qlp` lists the folders first: the first line with `modules/` has no release
                    "nvidia-open /usr/\nnvidia-open /usr/lib/modules/\nnvidia-open /usr/lib/modules/{}/extramodules/nvidia.ko.zst\n",
                    self.module_for
                ),
            ),
            ("lsinitcpio", [_]) if *self.images_have_module.borrow() => (
                true,
                "usr/lib/modules/x/extramodules/nvidia.ko.zst\nusr/bin/init\n".to_owned(),
            ),
            ("lsinitcpio", [_]) => (true, "usr/bin/init\n".to_owned()),
            other => panic!("unexpected query: {other:?}"),
        }
    }

    fn run(&self, program: &str, args: &[&str]) -> bool {
        self.ran
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        match (program, args.first().copied()) {
            ("pacman", Some("-S" | "-U")) => {
                let said = |name: &str| args.iter().any(|arg| arg.contains(name));
                if self.refuse_32 && said("lib32-") {
                    return false;
                }
                if said("nvidia-open") {
                    module(&self.root, self.module_for, "extramodules");
                    let names = ["nvidia-open", "nvidia-utils", "libva-nvidia-driver"];
                    self.installed.borrow_mut().extend(names.map(str::to_owned));
                }
                if said("lib32-nvidia-utils") {
                    self.installed.borrow_mut().push("lib32-nvidia-utils".to_owned());
                }
            }
            ("pacman", Some("-R")) => self
                .installed
                .borrow_mut()
                .retain(|name| !args.contains(&name.as_str())),
            ("mkinitcpio", _) => *self.images_have_module.borrow_mut() = self.root.join(DROP_IN).exists(),
            ("grub-editenv", _) => {}
            ("depmod", _) => {}
            other => panic!("unexpected command: {other:?}"),
        }
        true
    }
}

#[test]
fn a_current_card_gets_its_packages_from_the_repositories_and_the_modules_in_the_boot_image() {
    let root = root("online");
    let fake = Fake::new(&root, &[]);
    let items = plan(Driver::Nvidia(Branch::Current));
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert_eq!(
        *fake.ran.borrow(),
        [
            "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver lib32-nvidia-utils",
            "mkinitcpio -P"
        ]
    );
    let drop_in = fs::read_to_string(root.join(DROP_IN)).unwrap();
    assert!(
        drop_in.ends_with("MODULES+=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)\n"),
        "{drop_in}"
    );

    // again: everything is there already, nothing is run
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());

    // again, with the boot image without the module (a kernel update remade it wrong): the image
    // is remade, though no package and no file changed
    *fake.images_have_module.borrow_mut() = false;
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert_eq!(*fake.ran.borrow(), ["mkinitcpio -P"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_kernel_that_is_not_the_one_of_the_repositories_stops_it_before_anything_is_installed() {
    let root = root("stale");
    let mut fake = Fake::new(&root, &[]);
    fake.repository_linux = "7.3.8.arch1-1";
    let error = install(&root, &fake, &plan(Driver::Nvidia(Branch::Current)), None).unwrap_err();
    assert!(
        error.contains("7.3.6.arch1-2") && error.contains("7.3.8.arch1-1"),
        "{error}"
    );
    assert!(fake.ran.borrow().is_empty() && !root.join(DROP_IN).exists());

    // a system just installed: pacman has no list of the repositories to answer from
    fake.repository_linux = "";
    let error = install(&root, &fake, &plan(Driver::Nvidia(Branch::Current)), None).unwrap_err();
    assert!(error.starts_with("As listas de pacotes"), "{error}");
    assert!(fake.ran.borrow().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_folder_of_the_image_is_used_when_it_has_every_package_and_its_kernel_is_the_installed_one() {
    let root = root("offline");
    let folder = root.join("pacotes");
    fs::create_dir_all(&folder).unwrap();
    let names = [
        "nvidia-open-620.85.02-1-x86_64.pkg.tar.zst",
        "nvidia-utils-620.85.02-1-x86_64.pkg.tar.zst",
        "libva-nvidia-driver-0.0.18-1-x86_64.pkg.tar.zst",
        "egl-wayland-4:1.1.24-1-x86_64.pkg.tar.zst",
        "nvidia-utils-620.85.02-1-x86_64.pkg.tar.zst.sig",
    ];
    for name in names {
        fs::write(folder.join(name), "").unwrap();
    }
    let items = plan(Driver::Nvidia(Branch::Current));
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &items, Some(&folder)), Ok(()));
    let ran = fake.ran.borrow().clone();
    assert_eq!(ran.len(), 2, "{ran:?}");
    // every package file of the folder (the dependencies too), and no signature file
    assert!(
        ran[0].starts_with("pacman -U --needed --noconfirm ") && ran[0].matches(".pkg.tar.zst").count() == 4
    );
    assert!(
        ran[0].contains("egl-wayland") && !ran[0].contains(".sig"),
        "{}",
        ran[0]
    );

    // a folder whose module is for another kernel: refused, nothing installed
    let mut fake = Fake::new(&root, &[]);
    fake.module_for = "7.3.8-arch1-1";
    fs::remove_file(root.join(DROP_IN)).unwrap();
    let error = install(&root, &fake, &items, Some(&folder)).unwrap_err();
    assert!(
        error.contains("7.3.8-arch1-1") && error.contains(RELEASE),
        "{error}"
    );
    assert!(fake.ran.borrow().is_empty() && !root.join(DROP_IN).exists());

    // a folder that lacks a package of the plan: the repositories
    fs::remove_file(folder.join(names[2])).unwrap();
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &items, Some(&folder)), Ok(()));
    assert!(
        fake.ran.borrow()[0].starts_with("pacman -S "),
        "{:?}",
        fake.ran.borrow()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_card_that_no_longer_wants_the_proprietary_driver_loses_it_and_the_drop_in() {
    let root = root("switch");
    fs::create_dir_all(root.join(DROP_IN).parent().unwrap()).unwrap();
    fs::write(root.join(DROP_IN), "MODULES+=(nvidia)\n").unwrap();
    let fake = Fake::new(&root, &["nvidia-open", "nvidia-utils", "libva-nvidia-driver"]);
    assert_eq!(
        install(&root, &fake, &plan(Driver::Nvidia(Branch::Nouveau)), None),
        Ok(())
    );
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -R --noconfirm nvidia-open nvidia-utils", "mkinitcpio -P"]
    );
    assert!(!root.join(DROP_IN).exists());

    // and a machine with no NVIDIA card and nothing installed: nothing at all is run
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &plan(Driver::System), None), Ok(()));
    assert!(fake.ran.borrow().is_empty());
    fs::remove_dir_all(root).unwrap();
}

/// The folder of the image with the 64-bit driver (as `scripts/pacotes-nvidia.sh` leaves it), and the
/// files of the 32-bit libraries when `with_32`.
fn folder_of_the_image(root: &Path, with_32: bool) -> PathBuf {
    let folder = root.join("pacotes");
    fs::create_dir_all(&folder).unwrap();
    let mut names = vec![
        "nvidia-open-620.85.02-1-x86_64.pkg.tar.zst",
        "nvidia-utils-620.85.02-1-x86_64.pkg.tar.zst",
        "libva-nvidia-driver-0.0.18-1-x86_64.pkg.tar.zst",
    ];
    if with_32 {
        names.extend([
            "lib32-nvidia-utils-620.85.02-1-x86_64.pkg.tar.zst",
            "lib32-libglvnd-1.7.1-1-x86_64.pkg.tar.zst",
        ]);
    }
    for name in names {
        fs::write(folder.join(name), "").unwrap();
    }
    folder
}

#[test]
fn the_32_bit_libraries_of_the_current_driver_come_with_it_or_when_the_repositories_have_them() {
    let root = root("x32-online");
    let items = plan(Driver::Nvidia(Branch::Current));

    // no multilib repository: the driver alone, no error, and a notice that says what to do
    let fake = Fake::new(&root, &[]);
    fake.multilib.set(false);
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver"
    );
    let notice = without_32_notice(&root, &fake, &items).expect("the libraries are not there");
    assert!(
        notice.contains("lib32-nvidia-utils")
            && notice.contains("multilib")
            && notice.contains("pacman -Syu")
            && notice.contains("koema-hw instalar"),
        "{notice}"
    );

    // the repository is on and the lists are renewed: only the libraries are installed, the driver
    // and the boot image are left alone
    fake.multilib.set(true);
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -S --needed --noconfirm lib32-nvidia-utils"]
    );
    assert_eq!(without_32_notice(&root, &fake, &items), None);

    // and a machine that has them all runs nothing
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert!(fake.ran.borrow().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_32_bit_libraries_wait_for_an_updated_system_and_the_driver_does_not() {
    let root = root("x32-stale");
    let items = plan(Driver::Nvidia(Branch::Current));

    // a system just installed, its lists renewed and not updated: `lib32-glibc` would upgrade
    // `glibc` alone. The driver goes in, the libraries stay out and the notice says why
    let fake = Fake::new(&root, &[]);
    fake.stale.set(true);
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver"
    );
    assert!(without_32_notice(&root, &fake, &items).is_some_and(|notice| notice.contains("pacman -Syu")));

    // the driver on the disk, the libraries asked for alone: nothing is run until the system is current
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert!(fake.ran.borrow().is_empty(), "{:?}", fake.ran.borrow());
    fake.stale.set(false);
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -S --needed --noconfirm lib32-nvidia-utils"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_transaction_that_cannot_take_the_32_bit_libraries_still_installs_the_driver() {
    let root = root("x32-refused");
    let items = plan(Driver::Nvidia(Branch::Current));
    let mut fake = Fake::new(&root, &[]);
    fake.refuse_32 = true;
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert_eq!(
        *fake.ran.borrow(),
        [
            // the first one is refused as a whole: the second is the driver alone
            "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver lib32-nvidia-utils",
            "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver",
            "mkinitcpio -P"
        ]
    );
    assert!(without_32_notice(&root, &fake, &items).is_some());

    // the driver already there: the libraries are tried once, and their failure is not the driver's
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    assert_eq!(
        *fake.ran.borrow(),
        ["pacman -S --needed --noconfirm lib32-nvidia-utils"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_folder_of_the_image_installs_the_driver_without_the_32_bit_files_and_with_them_when_it_has_them() {
    let root = root("x32-folder");
    let items = plan(Driver::Nvidia(Branch::Current));

    // the folder of today has the 64-bit driver only: offline, with no network and no list of the
    // repositories (nothing may ask them), and the libraries wait for a networked run
    let folder = folder_of_the_image(&root, false);
    let fake = Fake::new(&root, &[]);
    fake.multilib.set(false);
    assert_eq!(install(&root, &fake, &items, Some(&folder)), Ok(()));
    let ran = fake.ran.borrow().clone();
    assert!(
        ran[0].starts_with("pacman -U --needed --noconfirm ") && ran[0].matches(".pkg.tar.zst").count() == 3,
        "{ran:?}"
    );
    assert!(!ran[0].contains("lib32-"), "{ran:?}");
    assert!(without_32_notice(&root, &fake, &items).is_some());
    fs::remove_dir_all(&root).unwrap();

    // a folder that has them: the same transaction, one `-U`
    let root = self::root("x32-folder-with");
    let folder = folder_of_the_image(&root, true);
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &items, Some(&folder)), Ok(()));
    let ran = fake.ran.borrow().clone();
    assert_eq!(
        ran.iter().filter(|command| command.starts_with("pacman")).count(),
        1,
        "{ran:?}"
    );
    assert!(
        ran[0].matches(".pkg.tar.zst").count() == 5 && ran[0].contains("lib32-nvidia-utils-620"),
        "{ran:?}"
    );
    assert_eq!(without_32_notice(&root, &fake, &items), None);

    // the live system (no kernel in /boot) has no room for them: its folder's 32-bit files stay out
    let live = self::root("x32-live");
    fs::remove_file(live.join("boot/vmlinuz-linux")).unwrap();
    let folder = folder_of_the_image(&live, true);
    let fake = Fake::new(&live, &[]);
    assert_eq!(install(&live, &fake, &items, Some(&folder)), Ok(()));
    let ran = fake.ran.borrow().clone();
    assert!(
        ran[0].matches(".pkg.tar.zst").count() == 3 && !ran[0].contains("lib32-"),
        "{ran:?}"
    );
    // and from the repositories likewise, with no notice: nothing is promised there
    let fake = Fake::new(&live, &[]);
    assert_eq!(install(&live, &fake, &items, None), Ok(()));
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver"
    );
    assert_eq!(without_32_notice(&live, &fake, &items), None);
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(live).unwrap();
}

#[test]
fn the_32_bit_libraries_leave_with_the_driver_they_belong_to() {
    let all = [
        "nvidia-open",
        "nvidia-utils",
        "libva-nvidia-driver",
        "lib32-nvidia-utils",
    ];
    // to the open driver: `nvidia-utils` cannot go while the libraries ask for its version
    let root = root("x32-switch");
    fs::create_dir_all(root.join(DROP_IN).parent().unwrap()).unwrap();
    fs::write(root.join(DROP_IN), "MODULES+=(nvidia)\n").unwrap();
    let fake = Fake::new(&root, &all);
    assert_eq!(
        install(&root, &fake, &plan(Driver::Nvidia(Branch::Nouveau)), None),
        Ok(())
    );
    assert_eq!(
        fake.ran.borrow()[0],
        "pacman -R --noconfirm lib32-nvidia-utils nvidia-open nvidia-utils"
    );
    assert!(
        fake.installed
            .borrow()
            .iter()
            .all(|name| name == "libva-nvidia-driver"),
        "{:?}",
        fake.installed.borrow()
    );

    // to the 580 branch, which has no 32-bit package of its own yet
    let fake = Fake::new(&root, &all);
    let _ = install(&root, &fake, &plan(Driver::Nvidia(Branch::Legacy580)), None);
    let ran = fake.ran.borrow().clone();
    assert_eq!(
        ran[0],
        "pacman -R --noconfirm lib32-nvidia-utils nvidia-open nvidia-utils"
    );
    assert!(
        ran[1..].iter().all(|command| !command.contains("lib32-")),
        "{ran:?}"
    );

    // no card of NVIDIA's, nothing installed: nothing at all, and no notice
    fs::remove_file(root.join(DROP_IN)).unwrap();
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &plan(Driver::System), None), Ok(()));
    assert!(fake.ran.borrow().is_empty());
    assert_eq!(without_32_notice(&root, &fake, &plan(Driver::System)), None);
    assert_eq!(
        without_32_notice(&root, &fake, &plan(Driver::Nvidia(Branch::Nouveau))),
        None
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_check_names_the_kernel_with_no_module_and_the_boot_image_without_it() {
    let root = root("check");
    let items = plan(Driver::Nvidia(Branch::Legacy580));
    let fake = Fake::new(&root, &[]);
    assert!(
        check(&root, &fake, &plan(Driver::System)).is_empty(),
        "nothing to check without the driver"
    );

    // DKMS built it for `linux`, but a second kernel has none
    module(&root, RELEASE, "updates/dkms");
    kernel(&root, "6.18.66-1-lts", "linux-lts");
    let problems = check(&root, &fake, &items);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        problems[0].contains("6.18.66-1-lts") && problems[0].starts_with("Falta o módulo"),
        "{problems:?}"
    );
    assert!(
        problems[1].contains(RELEASE) && problems[1].starts_with("A imagem de boot"),
        "{problems:?}"
    );

    module(&root, "6.18.66-1-lts", "updates/dkms");
    *fake.images_have_module.borrow_mut() = true;
    assert!(check(&root, &fake, &items).is_empty());
    fs::remove_dir_all(root).unwrap();
}

/// A root that has GRUB's environment file, and the start of the commands that touch it.
fn with_grubenv(root: &Path) -> String {
    let file = root.join(GRUBENV);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "").unwrap();
    format!("grub-editenv {}", file.display())
}

#[test]
fn the_mark_for_the_next_boot_follows_what_happened() {
    let root = root("mark");
    let editenv = with_grubenv(&root);
    let current = plan(Driver::Nvidia(Branch::Current));

    // installed and checked: the next boot is a trial
    let fake = Fake::new(&root, &[]);
    assert_eq!(install(&root, &fake, &current, None), Ok(()));
    assert_eq!(
        fake.ran.borrow().last().unwrap(),
        &format!("{editenv} set koema_hw=teste")
    );
    // run again by hand, as the login screen of the safe video says to: a trial again, which is
    // what takes the default away from the safe video
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &current, None), Ok(()));
    assert_eq!(*fake.ran.borrow(), [format!("{editenv} set koema_hw=teste")]);
    // and with a kernel that has no module: safe video, and the error says what to do
    kernel(&root, "6.18.66-1-lts", "linux-lts");
    fake.ran.borrow_mut().clear();
    let error = install(&root, &fake, &current, None).unwrap_err();
    assert!(
        error.contains("6.18.66-1-lts") && error.contains("atualize o sistema inteiro"),
        "{error}"
    );
    assert_eq!(
        *fake.ran.borrow(),
        [
            "mkinitcpio -P".to_owned(),
            format!("{editenv} set koema_hw=seguro")
        ]
    );
    fs::remove_dir_all(root.join("usr/lib/modules/6.18.66-1-lts")).unwrap();

    // pacman brought a kernel with no module for it: the next boot is the safe video
    kernel(&root, "7.4.1-arch1-1", "linux-zen");
    fake.ran.borrow_mut().clear();
    let problems = after_transaction(&root, &fake, &current);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(*fake.ran.borrow(), [format!("{editenv} set koema_hw=seguro")]);
    // and with the module there, a trial again
    module(&root, "7.4.1-arch1-1", "extramodules");
    fake.ran.borrow_mut().clear();
    assert!(after_transaction(&root, &fake, &current).is_empty());
    assert_eq!(*fake.ran.borrow(), [format!("{editenv} set koema_hw=teste")]);

    // a machine with no proprietary driver: the hook does nothing
    fake.ran.borrow_mut().clear();
    assert!(after_transaction(&root, &fake, &plan(Driver::System)).is_empty());
    assert!(fake.ran.borrow().is_empty());

    // the screen came up: the trial is over, unless this boot is the safe video
    screen_came_up(
        &root,
        &fake,
        "root=UUID=1 rw koema.video=seguro koema.motivo=tentado\n",
    );
    assert!(fake.ran.borrow().is_empty());
    screen_came_up(&root, &fake, "root=UUID=1 rw\n");
    assert_eq!(*fake.ran.borrow(), [format!("{editenv} unset koema_hw")]);

    // the driver taken away: nothing left to try
    fake.ran.borrow_mut().clear();
    assert_eq!(install(&root, &fake, &plan(Driver::System), None), Ok(()));
    assert_eq!(
        fake.ran.borrow().last().unwrap(),
        &format!("{editenv} unset koema_hw")
    );

    // a system with no GRUB environment: no mark, no command
    fs::remove_file(root.join(GRUBENV)).unwrap();
    fake.ran.borrow_mut().clear();
    screen_came_up(&root, &fake, "root=UUID=1 rw\n");
    assert!(fake.ran.borrow().is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn on_the_live_system_there_is_no_boot_image_to_remake_and_the_modules_are_indexed_instead() {
    // the live system: the kernel is only in usr/lib/modules, nothing in /boot
    let root = root("live");
    fs::remove_file(root.join("boot/vmlinuz-linux")).unwrap();
    let fake = Fake::new(&root, &[]);
    let items = plan(Driver::Nvidia(Branch::Current));
    assert_eq!(install(&root, &fake, &items, None), Ok(()));
    let base = root.to_string_lossy().into_owned();
    assert_eq!(
        *fake.ran.borrow(),
        [
            "pacman -S --needed --noconfirm nvidia-open nvidia-utils libva-nvidia-driver".to_owned(),
            format!("depmod -b {base} {RELEASE}"),
        ]
    );
    assert!(root.join(DROP_IN).exists());
    // the check looks at the module, not at a boot image that cannot exist
    assert!(check(&root, &fake, &items).is_empty());
    assert!(without_boot_notice(&root).is_some_and(|notice| notice.contains("/boot")));

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_installed_system_has_no_notice_and_still_remakes_its_boot_image() {
    let root = root("installed-notice");
    assert_eq!(without_boot_notice(&root), None);

    let fake = Fake::new(&root, &[]);
    assert_eq!(
        install(&root, &fake, &plan(Driver::Nvidia(Branch::Current)), None),
        Ok(())
    );
    assert!(fake.ran.borrow().iter().any(|command| command == "mkinitcpio -P"));
    assert!(
        !fake
            .ran
            .borrow()
            .iter()
            .any(|command| command.starts_with("depmod"))
    );
    fs::remove_dir_all(root).unwrap();
}
