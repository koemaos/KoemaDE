//! Putting the plan on the system: the packages, the NVIDIA modules in the boot image, and the
//! check that the next boot has a driver for every installed kernel.

use std::{fs, path::Path};

use gettextrs::gettext;

use crate::{Driver, Item, nvidia::Branch, packages, packages32};

/// The commands of the system. The tests have their own: nothing here may reach the real `pacman`.
pub trait System {
    /// Runs it quietly: whether it succeeded, and what it printed.
    fn query(&self, program: &str, args: &[&str]) -> (bool, String);
    /// Runs it with the terminal, for the user to follow: whether it succeeded.
    fn run(&self, program: &str, args: &[&str]) -> bool;
}

/// The packages of every NVIDIA branch: the ones the plan does not want are removed first,
/// because the branches conflict with each other. The 32-bit libraries come first: they ask for
/// the very version of `nvidia-utils`, which cannot go while they stay.
const NVIDIA_PACKAGES: [&str; 5] = [
    "lib32-nvidia-utils",
    "nvidia-open",
    "nvidia-utils",
    "nvidia-580xx-dkms",
    "nvidia-580xx-utils",
];

/// The drop-in that puts the NVIDIA modules in the boot image: the card is then ready before the
/// login screen starts, which otherwise may come up on the firmware's framebuffer.
pub const DROP_IN: &str = "etc/mkinitcpio.conf.d/60-koema-hw.conf";
const DROP_IN_TEXT: &str = "# Written by koema-hw: the NVIDIA modules in the boot image. Do not edit; `koema-hw instalar` rewrites it.\n\
                            MODULES+=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)\n";

/// GRUB's environment, where the mark `koema_hw` lives (see packaging/koema-hw/11_koema-video-seguro).
pub const GRUBENV: &str = "boot/grub/grubenv";

/// Sets the mark GRUB reads at the next boot (`teste`, `seguro`), or clears it. A system with no
/// GRUB environment has no mark.
pub fn mark(root: &Path, system: &dyn System, value: Option<&str>) {
    let file = root.join(GRUBENV);
    if file.is_file() {
        let file = file.to_string_lossy();
        match value {
            Some(value) => system.run("grub-editenv", &[&file, "set", &format!("koema_hw={value}")]),
            None => system.run("grub-editenv", &[&file, "unset", "koema_hw"]),
        };
    }
}

/// After a transaction of pacman that touched a kernel or the driver: the check, and the mark for
/// the next boot. With a problem the next boot starts in the safe video; without, it is a trial.
/// Nothing is done on a machine with no proprietary NVIDIA driver in its plan.
pub fn after_transaction(root: &Path, system: &dyn System, items: &[Item]) -> Vec<String> {
    if !proprietary(items) {
        return Vec::new();
    }
    let problems = check(root, system, items);
    mark(
        root,
        system,
        Some(if problems.is_empty() { "teste" } else { "seguro" }),
    );
    problems
}

/// A frame reached the screen: unless this boot is the safe video itself, the driver works and
/// the mark goes away.
pub fn screen_came_up(root: &Path, system: &dyn System, command_line: &str) {
    if !command_line
        .split_whitespace()
        .any(|word| word == "koema.video=seguro")
    {
        mark(root, system, None);
    }
}

fn proprietary(items: &[Item]) -> bool {
    items
        .iter()
        .any(|item| matches!(item.driver, Driver::Nvidia(Branch::Current | Branch::Legacy580)))
}

/// The installed kernels under `root`: (release, package), as `usr/lib/modules/<release>/pkgbase` says.
pub fn kernels(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root.join("usr/lib/modules"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(package) = fs::read_to_string(entry.path().join("pkgbase")) {
            found.push((
                entry.file_name().to_string_lossy().into_owned(),
                package.trim().to_owned(),
            ));
        }
    }
    found.sort();
    found
}

/// Whether some installed kernel boots from `root`: its `boot/vmlinuz-<package>` is there. The live
/// system has none (its kernel is `usr/lib/modules/<release>/vmlinuz`, loaded from the medium):
/// there is no boot image to remake or to check.
pub fn boots(root: &Path) -> bool {
    kernels(root)
        .iter()
        .any(|(_, package)| root.join(format!("boot/vmlinuz-{package}")).is_file())
}

/// What `instalar` and `conferir` did not do on a system that does not boot from `root` (the live
/// system), to be said instead of the all-clear; nothing for an installed system.
pub fn without_boot_notice(root: &Path) -> Option<String> {
    (!boots(root)).then(|| {
        gettext(
            "Este sistema não tem kernel em /boot (é o sistema vivo?): a imagem de boot (mkinitcpio) não foi refeita nem conferida, e nenhuma marca de teste foi posta no GRUB. Os pacotes e os módulos estão instalados; `modprobe nvidia` já os carrega.",
        )
    })
}

/// What `instalar` says after the all-clear when the plan's 32-bit libraries are not on the disk
/// (no `multilib` repository, no network, the repositories out of step, a folder of the image
/// that has none): the driver works without them, so it is a notice and not an error. Nothing for
/// the live system, which does not get them, nor for a plan with no such library.
pub fn without_32_notice(root: &Path, system: &dyn System, items: &[Item]) -> Option<String> {
    (boots(root)
        && packages32(items)
            .iter()
            .any(|package| !system.query("pacman", &["-Qq", package]).0))
    .then(|| {
        gettext(
            "As bibliotecas de 32 bits da NVIDIA (lib32-nvidia-utils), de que o Steam e o Proton precisam, não estão instaladas. Com rede, ligue o repositório multilib em /etc/pacman.conf, atualize o sistema inteiro (`sudo pacman -Syu`) e rode `sudo koema-hw instalar` de novo.",
        )
    })
}

/// The packages whose very version a 32-bit twin asks for (`lib32-glibc` the `glibc`,
/// `lib32-nvidia-utils` the `nvidia-utils`).
const PINNED_BY_32: [&str; 2] = ["glibc", "nvidia-utils"];

/// The 32-bit packages that can go in now: the repositories have them (the `multilib` repository on
/// and its list loaded; asking `pacman` for one it lacks fails the whole transaction, the driver
/// with it), and the system is not behind them. A system whose lists were renewed and not updated
/// has older versions of what the twins pin, and `pacman` would upgrade those alone to satisfy them.
fn available32<'a>(system: &dyn System, packages: &[&'a str]) -> Vec<&'a str> {
    let repository = |package: &str| {
        let (_, version) = system.query("pacman", &["-Sp", "--print-format", "%v", package]);
        version.trim().to_owned()
    };
    let current = PINNED_BY_32.iter().all(|package| {
        let (found, line) = system.query("pacman", &["-Q", package]);
        // one that is not installed comes with the transaction, in the repositories' version
        !found || line.split_whitespace().nth(1) == Some(repository(package).as_str())
    });
    if !current {
        return Vec::new();
    }
    packages
        .iter()
        .copied()
        .filter(|package| !repository(package).is_empty())
        .collect()
}

/// What is wrong for the next boot, one line each; nothing when the plan has no proprietary
/// NVIDIA driver. For every installed kernel: the module is there, and it is in the boot image.
pub fn check(root: &Path, system: &dyn System, items: &[Item]) -> Vec<String> {
    let mut problems = Vec::new();
    if !proprietary(items) {
        return problems;
    }
    let is_module = |name: &str| name == "nvidia.ko" || name.starts_with("nvidia.ko.");
    let boots = boots(root);
    for (release, package) in kernels(root) {
        // Arch's ready-made modules, then DKMS's
        let module = ["extramodules", "updates/dkms"].iter().any(|dir| {
            let dir = root.join("usr/lib/modules").join(&release).join(dir);
            fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .any(|file| is_module(&file.file_name().to_string_lossy()))
        });
        if !module {
            problems.push(
                gettext("Falta o módulo da NVIDIA para o kernel {kernel}.").replace("{kernel}", &release),
            );
            continue;
        }
        if !boots {
            continue;
        }
        let image = root.join(format!("boot/initramfs-{package}.img"));
        let (listed, files) = system.query("lsinitcpio", &[&image.to_string_lossy()]);
        let inside = files
            .lines()
            .any(|line| is_module(line.rsplit('/').next().unwrap_or_default()));
        if !listed || !inside {
            problems.push(
                gettext("A imagem de boot do kernel {kernel} não tem o módulo da NVIDIA.")
                    .replace("{kernel}", &release),
            );
        }
    }
    problems
}

/// Installs the plan's packages (from `folder` when it has them all, else from the repositories),
/// removes the NVIDIA packages the plan does not want, sets the boot image up and checks the
/// result. The error is the text to show.
pub fn install(
    root: &Path,
    system: &dyn System,
    items: &[Item],
    folder: Option<&Path>,
) -> Result<(), String> {
    let wanted = packages(items);
    // The 32-bit libraries go only where the system boots from this root: the live system's memory
    // for writing barely holds the 64-bit driver.
    let wanted32 = if boots(root) {
        packages32(items)
    } else {
        Vec::new()
    };
    let installed = |package: &str| system.query("pacman", &["-Qq", package]).0;
    let list = |packages: &[&str]| packages.join(" ");

    let unwanted: Vec<&str> = NVIDIA_PACKAGES
        .into_iter()
        .filter(|package| !wanted.contains(package) && !wanted32.contains(package) && installed(package))
        .collect();
    if !unwanted.is_empty() && !system.run("pacman", &[&["-R", "--noconfirm"], unwanted.as_slice()].concat())
    {
        return Err(
            gettext("O pacman não conseguiu remover: {packages}").replace("{packages}", &list(&unwanted))
        );
    }

    let missing: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|package| !installed(package))
        .collect();
    let missing32: Vec<&str> = wanted32
        .iter()
        .copied()
        .filter(|package| !installed(package))
        .collect();
    if !missing.is_empty() {
        let mut files: Vec<String> = Vec::new();
        for entry in folder
            .and_then(|folder| fs::read_dir(folder).ok())
            .into_iter()
            .flatten()
            .flatten()
        {
            if entry.file_name().to_string_lossy().ends_with(".pkg.tar.zst") {
                files.push(entry.path().to_string_lossy().into_owned());
            }
        }
        files.sort();
        // a folder of the image may carry the 32-bit files too; they go only where the libraries do
        if wanted32.is_empty() {
            files.retain(|file| !file.rsplit('/').next().unwrap_or_default().starts_with("lib32-"));
        }
        // `nvidia-open-620…` is the file of nvidia-open; `nvidia-open-dkms-…` is not
        let file_of = |package: &str| {
            files.iter().find(|file| {
                let name = file.rsplit('/').next().unwrap_or_default();
                name.strip_prefix(package)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
            })
        };
        let offline = missing.iter().all(|package| file_of(package).is_some());
        // A module for a kernel that is not the installed one is the black screen itself: refuse
        // before anything is installed.
        let releases: Vec<String> = kernels(root).into_iter().map(|(release, _)| release).collect();
        if offline {
            if let Some(file) = file_of("nvidia-open") {
                let (_, listing) = system.query("pacman", &["-Qlp", file]);
                let theirs = listing.lines().find_map(|line| {
                    line.split("usr/lib/modules/")
                        .nth(1)?
                        .split('/')
                        .next()
                        .filter(|release| !release.is_empty())
                });
                if let Some(theirs) = theirs.filter(|theirs| !releases.iter().any(|ours| ours == theirs)) {
                    return Err(gettext(
                        "O driver guardado é para o kernel {theirs}, e o sistema tem {ours}. Nada foi instalado.",
                    )
                    .replace("{theirs}", theirs)
                    .replace("{ours}", &releases.join(" ")));
                }
            }
        } else if missing
            .iter()
            .any(|package| matches!(*package, "nvidia-open" | "linux-headers"))
        {
            // nvidia-open and linux-headers are built for the `linux` of the same day of the repositories
            let (_, ours) = system.query("pacman", &["-Q", "linux"]);
            let ours = ours.split_whitespace().nth(1).unwrap_or_default().to_owned();
            let (_, theirs) = system.query("pacman", &["-Sp", "--print-format", "%v", "linux"]);
            let theirs = theirs.trim();
            // a system just installed has not fetched the lists of the repositories yet
            if theirs.is_empty() {
                return Err(gettext(
                    "As listas de pacotes dos repositórios ainda não foram baixadas. Atualize o sistema inteiro primeiro; nada foi instalado.",
                ));
            }
            if ours.is_empty() || ours != theirs {
                return Err(gettext(
                    "O kernel instalado ({ours}) não é o dos repositórios ({theirs}). Atualize o sistema inteiro primeiro; nada foi instalado.",
                )
                .replace("{ours}", &ours)
                .replace("{theirs}", theirs));
            }
        }
        let done = if offline {
            // the 32-bit files of the folder, if it has any, are in the same transaction; if it has
            // none the libraries wait (the folder is the way to install with no network)
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            system.run(
                "pacman",
                &[&["-U", "--needed", "--noconfirm"], files.as_slice()].concat(),
            )
        } else {
            let libraries = available32(system, &missing32);
            let sync = |targets: &[&str]| {
                system.run("pacman", &[&["-S", "--needed", "--noconfirm"], targets].concat())
            };
            // the driver needs nothing of the 32-bit libraries: a transaction they spoil (the
            // repositories out of step with each other) is made again without them
            sync(&[missing.as_slice(), libraries.as_slice()].concat())
                || (!libraries.is_empty() && sync(missing.as_slice()))
        };
        if !done {
            return Err(
                gettext("O pacman não conseguiu instalar: {packages}").replace("{packages}", &list(&missing))
            );
        }
    } else if !missing32.is_empty() {
        // the driver is on the disk already: the libraries alone, from the repositories. Their
        // failure is not the driver's, and the notice says they are missing.
        let libraries = available32(system, &missing32);
        if !libraries.is_empty() {
            system.run(
                "pacman",
                &[&["-S", "--needed", "--noconfirm"], libraries.as_slice()].concat(),
            );
        }
    }

    let drop_in = root.join(DROP_IN);
    let before = fs::read_to_string(&drop_in).ok();
    let after = proprietary(items).then_some(DROP_IN_TEXT);
    let write = |error: std::io::Error| format!("{}: {error}", drop_in.display());
    match after {
        Some(text) if before.as_deref() != Some(text) => {
            fs::create_dir_all(drop_in.parent().unwrap_or(root)).map_err(write)?;
            fs::write(&drop_in, text).map_err(write)?;
        }
        None if before.is_some() => fs::remove_file(&drop_in).map_err(write)?,
        _ => {}
    }
    // pacman remakes the boot image only for some packages: do it whenever something changed
    let changed =
        before.as_deref() != after || !unwanted.is_empty() || (!missing.is_empty() && after.is_some());
    let boots = boots(root);
    if !boots {
        // nothing to remake (see `boots`), but the live system's module index must know the new modules
        for (release, _) in kernels(root) {
            system.run("depmod", &["-b", &root.to_string_lossy(), &release]);
        }
    } else if changed && !system.run("mkinitcpio", &["-P"]) {
        return Err(gettext("O mkinitcpio falhou ao refazer a imagem de boot."));
    }

    let mut problems = check(root, system, items);
    // asked for by hand on a system that has it all, with the boot image wrong (it is what the
    // login screen of the safe video tells the user to run): remake the image and look again
    if boots && !problems.is_empty() && !changed && after.is_some() && system.run("mkinitcpio", &["-P"]) {
        problems = check(root, system, items);
    }
    // the next boot: a trial of the driver, the safe video if the check failed, nothing to try
    // without the driver
    match (after.is_some(), problems.is_empty()) {
        (true, true) => mark(root, system, Some("teste")),
        (true, false) => {
            mark(root, system, Some("seguro"));
            // Arch's ready-made module comes with the kernel of the same day
            problems.push(gettext(
                "Se falta o módulo para um kernel, atualize o sistema inteiro e rode `koema-hw instalar` de novo.",
            ));
        }
        // no proprietary driver in the plan: no mark has a reason to stay
        (false, _) => mark(root, system, None),
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}
