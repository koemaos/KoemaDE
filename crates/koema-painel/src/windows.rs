//! The Janelas e Áreas de Trabalho page: the Moldura and the Áreas de Trabalho a monitor starts
//! with, from `koema-comp.toml`. The tap of Super is on the Atalhos page ([`crate::shortcuts`]).

use std::path::Path;

use gettextrs::gettext;
use koema_config::koema_comp::KoemaComp;

use crate::{Control, File, Page};

pub const ID: &str = "windows";

pub fn page(dir: &Path) -> Page {
    let file = File::<KoemaComp>::read(dir);
    Page {
        id: ID,
        group: gettext("Janelas"),
        icon: "focus-windows-symbolic",
        name: gettext("Janelas e Áreas de Trabalho"),
        about: gettext("Os cantos e a sombra das janelas, e quantas Áreas de Trabalho cada monitor começa."),
        settings: vec![
            file.setting(
                &["frame", "corner_radius"],
                "view-restore-symbolic",
                gettext("Cantos das janelas"),
                gettext("O raio dos cantos, de retos (0) a bem redondos (16 pixels)."),
                Control::Slider {
                    min: 0.0,
                    max: 16.0,
                    step: 1.0,
                },
            ),
            file.setting(
                &["frame", "shadow"],
                "window-new-symbolic",
                gettext("Sombra das janelas"),
                gettext("Uma sombra em volta de cada janela."),
                Control::Switch,
            ),
            file.setting(
                &["workspaces", "initial"],
                "view-grid-symbolic",
                gettext("Áreas de Trabalho ao começar"),
                gettext("Com quantas cada monitor começa; vale ao entrar e para um monitor ligado depois."),
                Control::Slider {
                    min: 1.0,
                    max: 10.0,
                    step: 1.0,
                },
            ),
        ],
        preview: None,
        tiling: None,
    }
    .in_sections(vec![
        (0, gettext("Aparência das janelas")),
        (2, gettext("Áreas de Trabalho")),
    ])
}
