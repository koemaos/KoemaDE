//! `koema-painel-autologin on <user>` / `off`: the root helper the Painel runs through `pkexec`
//! (policy `org.koema.painel.autologin`). Its whole interface is in [`koema_autologin`]; the files
//! are the system's, fixed here: nothing in the environment or the arguments changes them.

use std::{path::Path, process::ExitCode};

use koema_autologin::{Action, GREETD_FILE, System, apply, parse_args};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result =
        parse_args(&args).and_then(|action: Action| apply(Path::new(GREETD_FILE), &action, &System::real()));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("koema-painel-autologin: {error}");
            ExitCode::from(error.code())
        }
    }
}
