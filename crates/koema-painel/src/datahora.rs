//! The Data e hora page, in the Sistema group after Atualizações: the system's time zone, the
//! automatic time and the time set by hand, which are `timedated`'s. It has no option cards and no
//! file: the model is [`koema_shell::timedate`], and the view of its own is `src/datahora_view.rs`.
//! What is of a system service is read and changed in the service, nothing is written to
//! `~/.config/koema/` (ADR 0008). The 12 or 24 hours of the bar's clock is the Barra de Tarefas
//! page's; this one points to it.

use gettextrs::gettext;

use crate::Page;

pub const ID: &str = "datahora";

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "preferences-system-time-symbolic",
        name: gettext("Data e hora"),
        about: gettext("A data, a hora e o fuso horário."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}
