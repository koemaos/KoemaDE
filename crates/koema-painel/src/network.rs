//! The Rede page, the first of the Sistema group: what NetworkManager says of the Wi-Fi and the
//! cable, and what the user changes there. It has no option cards and no file: the model is
//! [`koema_shell::network`] (the Ajustes rápidos' own, read from the system bus by its `dbus`
//! source), and the view of its own is `src/network_view.rs`. What is of a system service is
//! read and changed in the service, nothing is written to `~/.config/koema/` (ADR 0008).

use gettextrs::gettext;

use crate::Page;

pub const ID: &str = "network";

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "network-wireless-symbolic",
        name: gettext("Rede"),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}
