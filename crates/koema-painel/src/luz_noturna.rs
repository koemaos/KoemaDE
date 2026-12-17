//! The Luz noturna page, in the Dispositivos do compositor group after Monitores: `[night_light]`
//! of `koema-comp.toml`, which Koema Comp follows as it is saved.

use std::path::Path;

use gettextrs::gettext;
use koema_config::koema_comp::{KoemaComp, NightLightMode};

use crate::{Control, Dimmed, File, Lead, Page};

pub const ID: &str = koema_shell::brightness::night::PAGE;
const MODE: &[&str] = &["night_light", "mode"];

pub fn page(dir: &Path) -> Page {
    let file = File::<KoemaComp>::read(dir);
    let light = file.loaded.config.night_light;
    let mut settings = vec![
        file.setting(
            MODE,
            "night-light-symbolic",
            gettext("Luz noturna"),
            gettext("Esquenta o tom da tela. Agendada: o tom entra e sai aos poucos, nas horas escolhidas."),
            Control::Segmented(vec![
                ("off", gettext("Desligada")),
                ("on", gettext("Ligada")),
                ("schedule", gettext("Agendada")),
            ]),
        ),
        file.setting(
            &["night_light", "from"],
            "weather-clear-night-symbolic",
            gettext("Ligar às"),
            gettext("A hora em que o tom quente começa a entrar."),
            Control::Names(times(&time_text(light.from))),
        ),
        file.setting(
            &["night_light", "to"],
            "weather-clear-symbolic",
            gettext("Desligar às"),
            gettext("A hora em que o tom começa a sair; pode ser a da manhã seguinte."),
            Control::Names(times(&time_text(light.to))),
        ),
        file.setting(
            &["night_light", "temperature"],
            "preferences-color-symbolic",
            gettext("Intensidade"),
            gettext("Em kelvin: quanto menor, mais quente. 6500 não muda a tela."),
            Control::Slider {
                min: 2500.0,
                max: 6500.0,
                step: 100.0,
            },
        ),
    ];
    let why = |why: String| Dimmed {
        why,
        leads_to: Some(Lead::Setting { page: ID, path: MODE }),
    };
    if light.mode != NightLightMode::Schedule {
        for setting in &mut settings[1..3] {
            setting
                .dimmed
                .get_or_insert_with(|| why(gettext("Vale só com a luz noturna agendada.")));
        }
    }
    if light.mode == NightLightMode::Off {
        settings[3]
            .dimmed
            .get_or_insert_with(|| why(gettext("Vale só com a luz noturna ligada.")));
    }
    Page {
        id: ID,
        group: gettext("Dispositivos"),
        icon: "night-light-symbolic",
        name: gettext("Luz noturna"),
        about: gettext("Deixa a tela mais quente à noite, para cansar menos a vista. Prints saem sem o tom."),
        settings,
        preview: None,
        tiling: None,
    }
    .in_sections(vec![
        (0, gettext("Modo")),
        (1, gettext("Horário")),
        (3, gettext("Cor")),
    ])
}

/// "HH:MM" of `minutes` since midnight.
fn time_text(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Each half hour of the day, and `stored` too when it is none of them: a value of the file is
/// never lost from the list.
fn times(stored: &str) -> Vec<(String, String)> {
    let mut times: Vec<String> = (0..48).map(|half| time_text(half * 30)).collect();
    if !times.iter().any(|time| time == stored) {
        times.push(stored.to_owned());
        times.sort_unstable();
    }
    times.into_iter().map(|time| (time.clone(), time)).collect()
}
