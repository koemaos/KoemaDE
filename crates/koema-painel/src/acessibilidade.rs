//! The Acessibilidade page: `[accessibility]` of `appearance.toml`, which Koema Comp, the Koema Shell,
//! the login and the lock screen follow as it is saved.

use std::path::Path;

use gettextrs::gettext;
use koema_config::appearance::Appearance;

use crate::{Control, File, Page};

pub const ID: &str = "acessibilidade";
/// The switch the Animações page leads to.
pub const REDUCE_MOTION: &[&str] = &["accessibility", "reduce_motion"];

pub fn page(dir: &Path) -> Page {
    let file = File::<Appearance>::read(dir);
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "preferences-desktop-accessibility-symbolic",
        name: gettext("Acessibilidade"),
        about: gettext("Texto maior, mais contraste, menos movimento e leitor de tela."),
        settings: vec![
            file.setting(
                &["accessibility", "text_scale"],
                "zoom-in-symbolic",
                gettext("Texto grande"),
                gettext("Aumenta o texto em todo o ambiente: 1 é o normal; 1,25 e 1,5 são maiores."),
                // the file's three values, in quarters
                Control::Slider {
                    min: 1.0,
                    max: 1.5,
                    step: 0.25,
                },
            ),
            file.setting(
                &["accessibility", "high_contrast"],
                "display-brightness-symbolic",
                gettext("Alto contraste"),
                gettext(
                    "Mais contraste no texto e nas bordas, sem vidro nem desfoque. Um Tema seu, em \
                     arquivo, fica como está.",
                ),
                Control::Switch,
            ),
            file.setting(
                REDUCE_MOTION,
                "media-playback-pause-symbolic",
                gettext("Menos movimento"),
                gettext("Desliga as animações de tudo. O que está na página Animações fica guardado."),
                Control::Switch,
            ),
            file.setting(
                &["accessibility", "screen_reader"],
                "audio-speakers-symbolic",
                gettext("Leitor de tela"),
                gettext("Liga o leitor de tela (Orca) na sessão e no login. Atalho: Super+Alt+S."),
                Control::Switch,
            ),
        ],
        preview: None,
        tiling: None,
    }
    .in_sections(vec![
        (0, gettext("Ver melhor")),
        (2, gettext("Movimento")),
        (3, gettext("Ouvir")),
    ])
}
