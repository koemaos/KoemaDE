//! What the Widget of the Ilha is told to show, as text and icon (the drawing is the Shell's, in
//! `tests/weather_widget`).

use std::time::Duration;

use koema_shell::weather::{
    forecast::Forecast,
    state::{Problem, State},
    units::System,
    view::{Shown, sample, shown as shown_for},
};

use crate::fixture;

fn forecast() -> Forecast {
    Forecast::parse(&fixture("forecast_sao_paulo.json")).unwrap()
}

#[test]
fn without_a_city_the_widget_invites_and_says_how() {
    let shown = shown_for(&State::NoCity, System::Metric, None);
    assert_eq!(shown.text, "Clima");
    assert_eq!(shown.tooltip, "Escolha uma cidade para ver o clima");
    assert!(shown.invites && !shown.old);
    assert_eq!(shown.icon, "weather-few-clouds-symbolic");
}

#[test]
fn a_forecast_is_the_temperature_and_the_tooltip_names_the_city_and_the_sky() {
    let state = State::Ready {
        forecast: forecast(),
        age: Duration::from_secs(120),
    };
    let shown = shown_for(&state, System::Metric, Some("São Paulo"));
    assert_eq!(shown.text, "20°");
    assert_eq!(shown.tooltip, "São Paulo: 20° · Predominantemente limpo");
    assert_eq!(shown.spoken, shown.tooltip);
    assert_eq!(shown.icon, "weather-few-clouds-symbolic");
    assert!(!shown.old && !shown.invites);
    // the same forecast in the other units, with nothing asked of anyone
    assert_eq!(shown_for(&state, System::Imperial, None).text, "68°");
}

#[test]
fn an_old_forecast_says_how_old_and_why_it_is_not_new() {
    let state = State::Old {
        forecast: forecast(),
        age: Duration::from_secs(3 * 3600),
        refreshing: false,
        problem: Some(Problem::Unreachable),
    };
    let shown = shown_for(&state, System::Metric, Some("São Paulo"));
    assert!(shown.old);
    assert_eq!(shown.text, "20°");
    assert_eq!(
        shown.tooltip,
        "São Paulo: 20° · Predominantemente limpo\nAtualizado há 3 h\nSem conexão com o serviço de clima"
    );
    // one line for a screen reader: the lines are sentences
    assert_eq!(
        shown.spoken,
        "São Paulo: 20° · Predominantemente limpo. Atualizado há 3 h. Sem conexão com o serviço de clima"
    );
    // an old forecast with no failure, on its way to be asked again, says only how old it is
    let waiting = State::Old {
        forecast: forecast(),
        age: Duration::from_secs(7200),
        refreshing: true,
        problem: None,
    };
    assert!(
        shown_for(&waiting, System::Metric, None)
            .tooltip
            .ends_with("Atualizado há 2 h")
    );
}

#[test]
fn waiting_and_failing_show_no_temperature_and_say_why() {
    let loading = shown_for(&State::Loading, System::Metric, Some("Lisboa"));
    assert_eq!(
        (loading.text.as_str(), loading.tooltip.as_str()),
        ("--°", "Buscando o clima…")
    );
    assert!(!loading.old && !loading.invites);
    let failed = shown_for(
        &State::Failed {
            problem: Problem::RateLimited,
            retry_in: Some(Duration::from_secs(1800)),
        },
        System::Metric,
        Some("Lisboa"),
    );
    assert_eq!(failed.text, "--°");
    assert_eq!(failed.tooltip, "Limite de consultas ao serviço de clima atingido");
    assert_eq!(failed.icon, "weather-severe-alert-symbolic");
}

#[test]
fn the_sample_for_the_preview_is_a_made_up_forecast() {
    let sample: Shown = sample();
    assert_eq!(sample.text, "23°");
    assert!(!sample.invites && !sample.old);
}
