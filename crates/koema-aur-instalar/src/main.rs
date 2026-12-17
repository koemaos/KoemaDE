//! `koema-aur-instalar <sha256> <file> [...]`: the root helper the Loja runs through `pkexec` (policy
//! `org.koema.loja.aur`). Its whole interface is in [`koema_aur_instalar`]; the paths are fixed here:
//! nothing in the environment or the arguments moves them. The only variable it reads is `PKEXEC_UID`.

use std::{path::PathBuf, process::ExitCode};

use koema_aur_instalar::{Paths, run};

fn main() -> ExitCode {
    let args: Option<Vec<String>> = std::env::args_os().skip(1).map(|arg| arg.into_string().ok()).collect();
    let paths = Paths {
        cache: PathBuf::from("/var/cache/koema-aur"),
        check_from: PathBuf::from("/"),
        owner: 0,
        pacman: PathBuf::from("/usr/bin/pacman"),
        lock: PathBuf::from("/var/lib/pacman/db.lck"),
        ignore_signals: true,
    };
    let result = match args {
        Some(args) => {
            let uid = std::env::var("PKEXEC_UID").ok();
            run(&args, uid.as_deref(), &paths, &mut std::io::stdin().lock(), &mut std::io::stdout().lock())
        }
        None => Err(koema_aur_instalar::Error::Usage),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("koema-aur-instalar: {error}");
            ExitCode::from(error.code())
        }
    }
}
