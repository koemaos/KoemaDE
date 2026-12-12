//! The Acessibilidade page: `[accessibility]` of `appearance.toml`, which koemaWM, the Koema Shell,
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
        group: gettext("Aparência do compositor"),
        icon: "preferences-desktop-accessibility-symbolic",
        name: gettext("Acessibilidade"),
        settings: vec![
            file.setting(
                &["accessibility", "text_scale"],
                "format-text-larger-symbolic",
                gettext("Texto grande"),
                gettext(
                    "O tamanho do texto no Koema Shell, no Painel, no login, no bloqueio e nos \
                     aplicativos: 1 é o normal, 1,25 e 1,5 são maiores.",
                ),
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
                    "Texto com contraste alto, bordas visíveis e janelas com a borda mais forte, \
                     sem vidro nem desfoque atrás do texto. Um Tema que é um arquivo seu fica como está.",
                ),
                Control::Switch,
            ),
            file.setting(
                REDUCE_MOTION,
                "media-playback-pause-symbolic",
                gettext("Menos movimento"),
                gettext(
                    "Desliga as animações do koemaWM, do Koema Shell, do Painel e dos aplicativos. \
                     O que está na página Animações fica guardado como está.",
                ),
                Control::Switch,
            ),
            file.setting(
                &["accessibility", "screen_reader"],
                "audio-speakers-symbolic",
                gettext("Leitor de tela"),
                gettext("Liga ou desliga o leitor de tela (Orca) agora, na sessão e na tela de login. Atalho: Super+Alt+S."),
                Control::Switch,
            ),
        ],
        preview: None,
        tiling: None,
    }
}
