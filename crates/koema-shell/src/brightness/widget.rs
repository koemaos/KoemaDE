//! The Ilha's brightness Widget and the Painel it opens: what they say of the screen the system
//! dims, as [`super::system::Source`] reads it. The wheel and the slider ask the source, by the
//! rules of the brightness keys; this is only what is shown. Its view is [`super::view`].

use gettextrs::gettext;

/// What the Widget shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// "30%"; empty without a screen the system dims.
    pub text: String,
    /// The Widget's tip, which is also what a screen reader is told of it.
    pub tooltip: String,
    /// There is a screen to speak of: without one the Widget is dimmed and says why.
    pub present: bool,
}

/// The sentence of a Widget without a screen the system dims.
fn nothing_to_dim() -> String {
    gettext("Nenhuma tela com brilho regulável pelo sistema")
}

/// What the Widget shows of the screen, `None` when the system dims none.
pub fn shown(light: Option<&super::Shown>) -> Shown {
    let Some(light) = light else {
        return Shown {
            text: String::new(),
            tooltip: nothing_to_dim(),
            present: false,
        };
    };
    // the wheel is told of while it works, and the reason when it will not
    let about = match light.enabled {
        true => gettext("A roda do mouse muda o brilho."),
        false => light.why.clone(),
    };
    // TRANSLATORS: the Ilha's brightness, {brightness} as "40%" and {about} what the wheel does
    let tooltip = gettext("Brilho: {brightness}. {about}")
        .replace("{brightness}", &light.text)
        .replace("{about}", &about);
    Shown {
        text: light.text.clone(),
        tooltip,
        present: true,
    }
}

/// What the Painel's slider shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slider {
    pub percent: u32,
    /// "50%"; empty without a screen.
    pub text: String,
    /// Whether the slider takes the finger; if not, `why`.
    pub enabled: bool,
    pub why: String,
}

/// What the Painel's slider shows of the screen, `None` when the system dims none.
pub fn slider(light: Option<&super::Shown>) -> Slider {
    match light {
        Some(light) => Slider {
            percent: light.percent,
            text: light.text.clone(),
            enabled: light.enabled,
            why: light.why.clone(),
        },
        None => Slider {
            percent: 0,
            text: String::new(),
            enabled: false,
            why: gettext(
                "Nenhuma tela com brilho regulável pelo sistema. Os monitores externos, quando respondem, \
                 ficam nos Ajustes rápidos.",
            ),
        },
    }
}

/// For the Painel de Configurações' preview of the Ilha, which never asks the screen.
pub fn sample() -> Shown {
    shown(Some(&super::shown(
        &super::Backlight {
            name: String::new(),
            value: 60,
            max: 100,
        },
        true,
        false,
    )))
}
