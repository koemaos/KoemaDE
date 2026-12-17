//! The Bluetooth page, in the Sistema group after Rede: what BlueZ says of the adapter and the
//! paired devices, and what the user changes there. It has no option cards and no file: the model
//! is [`koema_shell::bluetooth`] (the Ajustes rápidos' own, read from the system bus by its `dbus`
//! source), and the view of its own is `src/bluetooth_view.rs`. What is of a system service is
//! read and changed in the service, nothing is written to `~/.config/koema/` (ADR 0008).

use gettextrs::gettext;

use crate::Page;

pub const ID: &str = "bluetooth";

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Rede"),
        icon: "bluetooth-symbolic",
        name: gettext("Bluetooth"),
        about: gettext("Ligue o Bluetooth e conecte fones, teclado, mouse e outros aparelhos."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}
