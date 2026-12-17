use std::{ffi::OsString, path::PathBuf};

use gettextrs::{LocaleCategory, gettext};
use koema_login::{theme, ui};

const TEXT_DOMAIN: &str = "koema-login";
// shortcut: fixed system locale dir, as Koema Comp's and the shell's
const LOCALE_DIR: &str = "/usr/share/locale";

struct Options {
    /// The folder of the administrator's files (`login.toml`, `themes/`).
    config_dir: PathBuf,
    /// What greetd starts once the login is done.
    session: Vec<String>,
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options {
        config_dir: theme::SYSTEM_DIR.into(),
        session: vec!["koema-comp".into(), "--real-session".into()],
    };
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!(
                    "{}",
                    gettext("uso: koema-login [--config-dir PASTA] [--session-command COMANDO...]")
                );
                std::process::exit(0);
            }
            Some("--config-dir") => {
                options.config_dir = args
                    .next()
                    .ok_or_else(|| gettext("--config-dir precisa de um valor"))?
                    .into();
            }
            // the rest is the command: greetd joins it with spaces and runs it with `sh -c`
            Some("--session-command") => {
                options.session = args.map(|word| word.to_string_lossy().into_owned()).collect();
                if options.session.is_empty() {
                    return Err(gettext("--session-command precisa de um comando"));
                }
                break;
            }
            _ => {
                return Err(
                    gettext("opção desconhecida: {option}").replace("{option}", &arg.display().to_string())
                );
            }
        }
    }
    Ok(options)
}

fn main() -> gtk4::glib::ExitCode {
    // The language of the system, which is the one greetd (and so PAM) runs in too.
    // SAFETY: first thing in `main`, before any other thread exists.
    unsafe {
        gettextrs::setlocale(LocaleCategory::LcAll, "");
    }
    // SAFETY: first thing in `main`, before any thread exists.
    unsafe { koema_config::language::init(TEXT_DOMAIN, LOCALE_DIR) };

    let options = parse_args(std::env::args_os().skip(1)).unwrap_or_else(|error| {
        eprintln!(
            "koema-login: {error}\n{}",
            gettext("uso: koema-login [--config-dir PASTA] [--session-command COMANDO...]")
        );
        std::process::exit(2);
    });
    let Some(socket) = std::env::var_os("GREETD_SOCK").filter(|socket| !socket.is_empty()) else {
        eprintln!(
            "koema-login: {}",
            gettext("GREETD_SOCK não está definida; esta tela só roda como tela de login do greetd.")
        );
        std::process::exit(1);
    };
    let accessibility = theme::accessibility_with_state(
        &options.config_dir,
        std::path::Path::new(koema_config::appearance::LOGIN_STATE_DIR),
    );
    let (tema, wrong) = theme::tema_with(&options.config_dir, accessibility);
    if let Some(wrong) = wrong {
        eprintln!(
            "koema-login: {} {wrong}",
            gettext("o Tema do sistema não vale; seguindo com o Koema Escuro:")
        );
    }
    ui::run(ui::Config {
        socket: socket.into(),
        session: options.session,
        css: tema.css,
        scheme: tema.scheme,
        accessibility,
    })
}
