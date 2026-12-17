//! The Impressoras page, in the Sistema group after Bluetooth: the printers CUPS knows with their
//! state, the default, the queue of each, and adding and removing one by its address. It has no
//! option cards and no file: the model is [`koema_shell::printers`] (IPP over CUPS' local socket)
//! and the view of its own is `src/impressoras_view.rs`. What is of CUPS is read and changed in
//! CUPS; only the user's own default goes to `~/.cups/lpoptions`, where CUPS' client library and
//! GTK's print dialog read it.

use std::path::PathBuf;

use gettextrs::gettext;

use crate::Page;

pub const ID: &str = "impressoras";

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Dispositivos"),
        icon: "printer-symbolic",
        name: gettext("Impressoras"),
        about: gettext("As impressoras do computador e da sua rede."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}

/// CUPS' socket: `KOEMA_CUPS_SOCKET` names another (the tests' own), else the system's.
pub fn socket() -> PathBuf {
    std::env::var_os("KOEMA_CUPS_SOCKET")
        .unwrap_or_else(|| koema_shell::printers::SOCKET.into())
        .into()
}

/// The user's `lpoptions`, in the home folder (`$HOME`, else the account's); none if there is none.
pub fn lpoptions() -> Option<PathBuf> {
    let home = gtk4::glib::home_dir();
    (!home.as_os_str().is_empty() && home.is_absolute()).then(|| koema_shell::printers::lpoptions_path(&home))
}
