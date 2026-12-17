//! The Efeitos de Fundo page: the strength of the Desfoque, from `shell.toml`; the quality of the
//! effects and the light's direction, from `koema-comp.toml`, with the level Koema Comp draws at.

use std::path::Path;

use gettextrs::gettext;
use koema_config::{
    koema_comp::{KoemaComp, Level, Quality},
    shell::Shell,
};

use crate::{Control, File, Page, query::Running};

pub const ID: &str = "effects";

pub fn page(dir: &Path, running: Option<&Running>) -> Page {
    let shell = File::<Shell>::read(dir);
    let koema_comp = File::<KoemaComp>::read(dir);
    let mut quality = koema_comp.setting(
        &["effects", "quality"],
        "video-display-symbolic",
        gettext("Qualidade dos efeitos"),
        gettext("Alto desenha todo o Vidro Líquido; baixo poupa o computador, sem sombra e com o Desfoque mais fraco."),
        Control::Segmented(vec![
            ("auto", gettext("Automático")),
            ("high", gettext("Alto")),
            ("medium", gettext("Médio")),
            ("low", gettext("Baixo")),
        ]),
    );
    if koema_comp.loaded.config.effects.quality == Quality::Auto {
        quality.description = format!("{} {}", quality.description, automatic(running));
    }
    Page {
        id: ID,
        group: gettext("Personalização"),
        icon: "weather-fog-symbolic",
        name: gettext("Efeitos de Fundo"),
        about: gettext(
            "O Desfoque e o Vidro Líquido atrás dos Painéis e das janelas. Mais efeito pede mais do computador.",
        ),
        settings: vec![
            shell.setting(
                &["blur_strength"],
                "weather-fog-symbolic",
                gettext("Força do Desfoque"),
                gettext("O Desfoque atrás da Barra de Tarefas e dos Painéis; em zero, desligado."),
                // Koema Comp blurs in eighths and the built-in Temas declare 3 of them: thirds are
                // the strengths that look apart, and each still does with a Tema of its own
                Control::Slider {
                    min: 0.0,
                    max: 1.0,
                    step: 1.0 / 3.0,
                },
            ),
            quality,
            koema_comp.setting(
                &["effects", "light"],
                "display-brightness-symbolic",
                gettext("Direção da luz"),
                gettext("A borda do Vidro Líquido brilha deste lado e a sombra cai do lado oposto."),
                Control::Choice(vec![
                    ("top", gettext("De cima")),
                    ("top_right", gettext("De cima, à direita")),
                    ("right", gettext("Da direita")),
                    ("bottom_right", gettext("De baixo, à direita")),
                    ("bottom", gettext("De baixo")),
                    ("bottom_left", gettext("De baixo, à esquerda")),
                    ("left", gettext("Da esquerda")),
                    ("top_left", gettext("De cima, à esquerda")),
                ]),
            ),
        ],
        preview: None,
        tiling: None,
    }
    .in_sections(vec![(0, gettext("Desfoque")), (1, gettext("Vidro Líquido"))])
}

/// The level the automático chose, as Koema Comp answered.
fn automatic(running: Option<&Running>) -> String {
    let Some(running) = running else {
        return gettext("Fora do Koema Comp não dá para saber qual nível o automático escolheu.");
    };
    let Some(level) = running.in_force else {
        return gettext("O Koema Comp não disse qual nível o automático escolheu.");
    };
    // Koema Comp reads the file a moment after the Painel writes it, and keeps the level in force
    // for a value it rejects
    if running.quality != Some(Quality::Auto) {
        return format!(
            "{} {}.",
            gettext("O Koema Comp ainda está no nível da escolha anterior:"),
            level_name(level)
        );
    }
    let why = match (level, &running.renderer) {
        (Level::Low, Some(renderer)) => format!(
            ": {} {renderer}",
            gettext("a tela é desenhada sem placa de vídeo, pelo programa")
        ),
        (Level::High, Some(renderer)) => format!(
            ": {} {renderer}",
            gettext("a tela é desenhada pela placa de vídeo")
        ),
        _ => String::new(),
    };
    format!(
        "{} {}{why}.",
        gettext("Agora o automático está no nível"),
        level_name(level)
    )
}

/// The level in words, as the choices name it.
fn level_name(level: Level) -> String {
    match level {
        Level::High => gettext("alto"),
        Level::Medium => gettext("médio"),
        Level::Low => gettext("baixo"),
    }
}
