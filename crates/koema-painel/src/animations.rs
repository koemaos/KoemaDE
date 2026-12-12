//! The Animações page: `[animations]` of `koemawm.toml`, koemaWM's own animations of the windows.

use std::path::Path;

use gettextrs::gettext;
use koema_config::{
    appearance::Appearance,
    koemawm::{Koemawm, Level, Minimize},
};

use crate::{Control, Dimmed, File, Lead, Page, acessibilidade, query::Running};

pub const ID: &str = "animations";
const ENABLED: &[&str] = &["animations", "enabled"];

pub fn page(dir: &Path, running: Option<&Running>) -> Page {
    let file = File::<Koemawm>::read(dir);
    let animations = &file.loaded.config.animations;
    let mut minimize = file.setting(
        &["animations", "minimize"],
        "window-minimize-symbolic",
        gettext("Animação de minimizar"),
        gettext(
            // never "restaurar": the search for the shortcut "Restaurar a janela" would find this
            // card first
            "Como a janela vai até o ícone dela na Barra de Tarefas ao minimizar, e volta dele. \
             Gênio: a janela afunila até o ícone; no nível de qualidade baixo, ela encolhe.",
        ),
        Control::Segmented(vec![("shrink", gettext("Encolher")), ("genie", gettext("Gênio"))]),
    );
    if animations.minimize == Minimize::Genie
        && running.is_some_and(|running| running.in_force == Some(Level::Low))
    {
        minimize.description = format!(
            "{} {}",
            minimize.description,
            gettext("Agora o nível de qualidade é o baixo: o Gênio aparece como encolhimento.")
        );
    }
    let mut settings = vec![
        file.setting(
            ENABLED,
            "media-playback-start-symbolic",
            gettext("Animações ligadas"),
            gettext(
                "Abrir, fechar, minimizar, trocar de Área de Trabalho e mudar o layout do Tiling \
                 com movimento; desligadas, tudo aparece de uma vez, já no lugar.",
            ),
            Control::Switch,
        ),
        minimize,
        file.setting(
            &["animations", "duration_factor"],
            "preferences-system-time-symbolic",
            gettext("Duração das animações"),
            gettext(
                "Quantas vezes a duração normal, que é 1: em 0,5 as animações levam metade do \
                 tempo, em 2 o dobro, e em 0 não há animação.",
            ),
            // quarters: the halves and doubles a person asks for, and the file's 0 to 4 whole
            Control::Slider {
                min: 0.0,
                max: 4.0,
                step: 0.25,
            },
        ),
    ];
    // what is stored stays as it is; Acessibilidade only overrides it while it is on
    if File::<Appearance>::read(dir)
        .loaded
        .config
        .accessibility
        .reduce_motion
    {
        for setting in &mut settings {
            setting.dimmed = Some(Dimmed {
                why: gettext("Desligadas por Acessibilidade (Menos movimento)."),
                leads_to: Some(Lead::Setting {
                    page: acessibilidade::ID,
                    path: acessibilidade::REDUCE_MOTION,
                }),
            });
        }
    } else if !animations.enabled {
        for setting in &mut settings[1..] {
            setting.dimmed.get_or_insert(Dimmed {
                why: gettext("Vale só com as animações ligadas."),
                leads_to: Some(Lead::Setting {
                    page: ID,
                    path: ENABLED,
                }),
            });
        }
    }
    Page {
        id: ID,
        group: gettext("Aparência do compositor"),
        icon: "media-playback-start-symbolic",
        name: gettext("Animações"),
        settings,
        preview: None,
        tiling: None,
    }
}
