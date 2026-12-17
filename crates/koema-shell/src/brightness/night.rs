//! The luz noturna the Ilha's brightness Painel switches: `[night_light]` of `koema-comp.toml`,
//! which Koema Comp follows as it is saved. Only the mode is written, the one key; the hours and the
//! temperature are the Painel de Configurações' page, and what the file says of them stays.

use std::path::Path;

use gettextrs::gettext;
use koema_config::{
    Model,
    koema_comp::{KoemaComp, NightLight, NightLightMode},
    toml_edit::value,
};

/// The Painel de Configurações' page of the luz noturna, which the Painel leads to.
pub const PAGE: &str = "luz-noturna";

/// Each mode and its name, in the order of the page's control.
pub fn modes() -> Vec<(NightLightMode, String)> {
    vec![
        (NightLightMode::Off, gettext("Desligada")),
        (NightLightMode::On, gettext("Ligada")),
        (NightLightMode::Schedule, gettext("Agendada")),
    ]
}

/// The luz noturna `koema-comp.toml` in `dir` says: the defaults without the file, and what is in
/// force of a file with an error in it (its other keys are not this one's).
pub fn read(dir: &Path) -> NightLight {
    koema_config::load(dir, &KoemaComp::default()).config.night_light
}

/// "20:00 às 06:00", the hours a scheduled luz noturna is on.
pub fn schedule_text(light: &NightLight) -> String {
    let clock = |minutes: u16| format!("{:02}:{:02}", minutes / 60, minutes % 60);
    // TRANSLATORS: the hours the luz noturna is on, {from} and {to} as "20:00" and "06:00"
    gettext("{from} às {to}")
        .replace("{from}", &clock(light.from))
        .replace("{to}", &clock(light.to))
}

/// Sets the mode in the `koema-comp.toml` of `dir`: the file is made when there is none, and a file
/// that is not TOML is left as it is, with the reason as the error.
pub fn set(dir: &Path, mode: NightLightMode) -> Result<(), String> {
    let file = koema_config::file_in(dir, KoemaComp::FILE);
    koema_config::set(&file, &["night_light", "mode"], Some(value(mode.name())))
        .map_err(|error| error.to_string())
}
