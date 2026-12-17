//! `koema-lock`: locks the session of the user who runs it, with a screen on each monitor, and
//! exits 0 once the right password unlocks it. It takes no option: what is checked is the
//! password of the user, with PAM, and nothing here can change that.

// gtk4-layer-shell has to be loaded before libwayland-client, or the lock windows become plain
// windows (the shell does the same in its `main.rs`; `scripts/build-package.sh` checks the order).
#[link(name = "gtk4-layer-shell")]
unsafe extern "C" {}

use std::sync::Arc;

use gettextrs::{LocaleCategory, gettext};
use koema_lock::{
    pam::{self, Pam},
    ui,
};

const TEXT_DOMAIN: &str = "koema-lock";
// shortcut: fixed system locale dir, as Koema Comp's and the shell's
const LOCALE_DIR: &str = "/usr/share/locale";

fn main() -> gtk4::glib::ExitCode {
    // SAFETY: first thing in `main`, before any other thread exists.
    unsafe {
        gettextrs::setlocale(LocaleCategory::LcAll, "");
    }
    // SAFETY: first thing in `main`, before any thread exists.
    unsafe { koema_config::language::init(TEXT_DOMAIN, LOCALE_DIR) };
    if std::env::args_os().len() > 1 {
        // `--help` too: a lock screen with options is a lock screen with a way around it
        eprintln!("{}", gettext("uso: koema-lock (sem opções)"));
        std::process::exit(2);
    }
    // before asking the compositor to lock: with no PAM service PAM denies every password
    let files = pam::SERVICE_FILES.map(std::path::Path::new);
    if !pam::service_installed(&files) {
        eprintln!(
            "{}",
            gettext(
                "koema-lock: falta o arquivo do PAM (/etc/pam.d/koema-lock); sem ele nenhuma senha seria aceita, e a sessão não é bloqueada."
            )
        );
        std::process::exit(3);
    }
    ui::run(Arc::new(Pam))
}
