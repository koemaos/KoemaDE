//! `koema-hw`: prints the machine's video, network, sound, Bluetooth and camera devices, and any
//! device with no driver, with what each one needs. `koema-hw instalar` installs it; `koema-hw
//! conferir` checks that the next boot has it.

use std::{
    path::Path,
    process::{Command, ExitCode, Stdio},
};

use gettextrs::gettext;
use koema_hw::Names;

const TEXT_DOMAIN: &str = "koema-hw";
const LOCALE_DIR: &str = "/usr/share/locale";

/// Whether a module of the running kernel matches `modalias` (kmod's `modprobe`). Without
/// `modprobe`, or without the modules of the running kernel, nothing can be said, and the device
/// counts as served.
fn claimed(modalias: &str) -> bool {
    // after a kernel update and before the restart, the running kernel's modules are gone from
    // the disk: nothing can be said then either
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    // `KOEMA_HW_MODULES`: another folder in the place of /usr/lib/modules, for the tests
    let modules = std::env::var("KOEMA_HW_MODULES").unwrap_or_else(|_| "/usr/lib/modules".into());
    if !Path::new(&modules)
        .join(release.trim())
        .join("modules.alias")
        .exists()
    {
        return true;
    }
    let status = Command::new("modprobe")
        .args(["--resolve-alias", "--quiet", "--", modalias])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    status.map_or(true, |status| status.success())
}

struct Real;

impl koema_hw::apply::System for Real {
    fn query(&self, program: &str, args: &[&str]) -> (bool, String) {
        match Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            Ok(output) => (
                output.status.success(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
            ),
            Err(_) => (false, String::new()),
        }
    }

    fn run(&self, program: &str, args: &[&str]) -> bool {
        Command::new(program)
            .args(args)
            .status()
            .is_ok_and(|status| status.success())
    }
}

fn main() -> ExitCode {
    // SAFETY: the first thing `main` does; no other thread exists.
    unsafe {
        gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
        koema_config::language::init(TEXT_DOMAIN, LOCALE_DIR);
    }
    let usage = || {
        eprintln!(
            "{}",
            gettext("uso: koema-hw [instalar [--pacotes PASTA] | conferir]")
        );
        ExitCode::from(2)
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // `KOEMA_HW_SYS`, `KOEMA_HW_IDS`: other folders in the place of /sys and of hwdata's lists,
    // for the tests, to read a saved tree, and to try the path of a card the machine does not have
    let var = |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let root = Path::new("/");
    // the unit koema-hw-inicio-ok.service, when Koema Comp says a frame reached the screen
    if args == ["inicio-ok"] {
        let command_line = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
        koema_hw::apply::screen_came_up(root, &Real, &command_line);
        return ExitCode::SUCCESS;
    }
    let sys = var("KOEMA_HW_SYS", "/sys");
    let items = match koema_hw::devices(Path::new(&sys)) {
        Ok(devices) => koema_hw::plan(&devices, &claimed),
        Err(error) => {
            eprintln!("koema-hw: {sys}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut notice = None;
    let outcome = match args.as_slice() {
        [] => {
            let names = Names::read(Path::new(&var("KOEMA_HW_IDS", "/usr/share/hwdata")));
            print!("{}", koema_hw::report(&items, &names));
            return ExitCode::SUCCESS;
        }
        ["conferir"] => {
            Some(koema_hw::apply::check(root, &Real, &items)).filter(|problems| !problems.is_empty())
        }
        // pacman's hook, after a kernel or the driver changed. Inside `koema-hw instalar` it keeps
        // quiet: the boot image is not remade yet, and `instalar` checks and marks at its end.
        ["conferir", "--gancho"] => {
            if std::env::var_os("KOEMA_HW_INSTALANDO").is_some() {
                return ExitCode::SUCCESS;
            }
            let problems = koema_hw::apply::after_transaction(root, &Real, &items);
            if problems.is_empty() {
                return ExitCode::SUCCESS;
            }
            for problem in problems {
                eprintln!("{problem}");
            }
            eprintln!(
                "{}",
                gettext(
                    "O próximo início vai entrar no vídeo seguro. Rode `koema-hw instalar` para consertar."
                )
            );
            return ExitCode::FAILURE;
        }
        ["instalar"] | ["instalar", "--pacotes", _] => {
            use std::os::unix::fs::MetadataExt;
            // the owner of /proc/self is the user the program runs as
            if std::fs::metadata("/proc/self").map_or(true, |meta| meta.uid() != 0) {
                eprintln!(
                    "{}",
                    gettext("koema-hw instalar precisa ser rodado como administrador (root).")
                );
                return ExitCode::FAILURE;
            }
            // SAFETY: no other thread exists. pacman's hook, a child of this process, reads it.
            unsafe { std::env::set_var("KOEMA_HW_INSTALANDO", "1") };
            let folder = args.get(2).map(Path::new);
            let outcome = koema_hw::apply::install(root, &Real, &items, folder)
                .err()
                .map(|error| vec![error]);
            if outcome.is_none() {
                notice = koema_hw::apply::without_32_notice(root, &Real, &items);
            }
            outcome
        }
        _ => return usage(),
    };
    match outcome {
        None => {
            // on the live system the all-clear would promise a boot image that does not exist
            println!(
                "{}",
                koema_hw::apply::without_boot_notice(root).unwrap_or_else(|| gettext(
                    "Tudo certo: o próximo boot tem o driver de cada dispositivo."
                ))
            );
            if let Some(notice) = notice {
                println!("{notice}");
            }
            ExitCode::SUCCESS
        }
        Some(problems) => {
            for problem in problems {
                eprintln!("{problem}");
            }
            ExitCode::FAILURE
        }
    }
}
