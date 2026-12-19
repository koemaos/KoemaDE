//! The indicator the volume, microphone and brightness keys show on screen: an icon, a few
//! words and, for a level, a bar. It is not a Notificação: it never enters the Histórico.

use gettextrs::gettext;

use crate::{
    exclusive::Held,
    volume::{self, Output},
};

/// What the indicator shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Indicator {
    /// The icon's name in the icon theme.
    pub icon: &'static str,
    /// "Volume: 45%", "Microfone mudo".
    pub text: String,
    /// How full the bar is, from 0 to 1; none for what is not a level.
    pub level: Option<f64>,
}

/// The volume of the default output after a key; the sentence that says so without one.
pub fn volume(output: Option<&Output>) -> Indicator {
    let shown = volume::shown(output);
    let (text, level) = match output {
        None => (shown.tooltip, None),
        Some(output) if output.muted => (gettext("Volume: mudo"), Some(0.0)),
        Some(output) => (
            // TRANSLATORS: the indicator of the volume keys, {volume} as "40%"
            gettext("Volume: {volume}").replace("{volume}", &shown.text),
            Some(f64::from(output.percent.min(100)) / 100.0),
        ),
    };
    Indicator {
        icon: shown.icon,
        text,
        level,
    }
}

/// The volume of the device a player holds in the exclusive mode, after a key: its level, or the
/// sentence that says the volume is the device's own where it has no control.
pub fn device_volume(held: &Held) -> Indicator {
    match held.volume {
        Some(level) => {
            let percent = (level * 100.0).round() as u32;
            Indicator {
                icon: volume::level_icon(percent, false, false),
                // TRANSLATORS: the indicator of the volume keys while a player holds a device in the
                // exclusive mode, {device} as its name, {volume} as "40%"
                text: gettext("Volume do aparelho ({device}): {volume}")
                    .replace("{device}", &held.device)
                    .replace("{volume}", &volume::percent_text(percent)),
                level: Some(level),
            }
        }
        None => Indicator {
            icon: "audio-card-symbolic",
            // TRANSLATORS: the indicator of the volume keys while a player holds a device in the
            // exclusive mode and the device has no volume control, {device} as its name
            text: gettext("O volume é o do aparelho ({device})").replace("{device}", &held.device),
            level: None,
        },
    }
}

/// The default microphone after a key: `muted`, or none found (`None`).
pub fn microphone(muted: Option<bool>) -> Indicator {
    let (icon, text) = match muted {
        Some(true) => ("microphone-disabled-symbolic", gettext("Microfone mudo")),
        Some(false) => ("audio-input-microphone-symbolic", gettext("Microfone ligado")),
        None => ("microphone-disabled-symbolic", gettext("Nenhum microfone")),
    };
    Indicator {
        icon,
        text,
        level: None,
    }
}

/// The brightness, in percent, after a key.
pub fn brightness(percent: u32) -> Indicator {
    Indicator {
        icon: "display-brightness-symbolic",
        // TRANSLATORS: the indicator of the brightness keys, {brightness} as "40%"
        text: gettext("Brilho: {brightness}").replace("{brightness}", &format!("{percent}%")),
        level: Some(f64::from(percent.min(100)) / 100.0),
    }
}
