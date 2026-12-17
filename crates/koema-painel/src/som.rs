//! The Som page, in the Sistema group after Bluetooth: the outputs, the microphones and the volume
//! of each program that plays sound, as the session's sound server says. It has no option cards and
//! no file: the model is [`koema_shell::volume`] (the Ilha's own source, which also lists what this
//! page shows), and the view of its own is `src/som_view.rs`. What is of a system service is read
//! and changed in the service, nothing is written to `~/.config/koema/` (ADR 0008).

use gettextrs::gettext;

use crate::Page;

pub const ID: &str = koema_shell::volume::PAGE;

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Dispositivos"),
        icon: "audio-volume-high-symbolic",
        name: gettext("Som"),
        about: gettext("A saída e a entrada de som, o volume e quem está tocando."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}
