//! What the interface is told: the states, their words and their icons.

use std::time::Duration;

use koema_shell::weather::{
    fetch::FetchError,
    forecast::Forecast,
    state::{Problem, State, age_text, retry_text},
    units::System,
};

use crate::fixture;

fn forecast() -> Forecast {
    Forecast::parse(&fixture("forecast_sao_paulo.json")).unwrap()
}

fn rainy() -> Forecast {
    // Tokyo by night: 8 °C, code 51 (light drizzle)
    Forecast::parse(&fixture("forecast_tokyo_night.json")).unwrap()
}

const AGE: Duration = Duration::from_secs(600);

fn ready(forecast: Forecast) -> State {
    State::Ready { forecast, age: AGE }
}

#[test]
fn the_widget_says_the_degrees_and_with_room_the_sky() {
    // São Paulo: 20.2 °C, mainly clear
    let state = ready(forecast());
    assert_eq!(state.short_text(System::Metric), "20°");
    assert_eq!(state.long_text(System::Metric), "20° · Predominantemente limpo");
    assert_eq!(state.short_text(System::Imperial), "68°");
    assert_eq!(state.long_text(System::Imperial), "68° · Predominantemente limpo");
    // Tokyo: 8 °C, drizzle, night
    let state = ready(rainy());
    assert_eq!(state.short_text(System::Metric), "8°");
    assert_eq!(state.long_text(System::Metric), "8° · Garoa fraca");
    assert_eq!(state.icon(), "weather-showers-scattered-symbolic");
}

#[test]
fn an_old_forecast_reads_the_same_and_is_marked_old() {
    let old = State::Old {
        forecast: forecast(),
        age: Duration::from_secs(7200),
        refreshing: false,
        problem: Some(Problem::Unreachable),
    };
    assert!(old.is_old());
    assert!(!ready(forecast()).is_old());
    assert_eq!(old.short_text(System::Metric), "20°");
    assert_eq!(old.age(), Some(Duration::from_secs(7200)));
    assert_eq!(old.problem(), Some(Problem::Unreachable));
    assert_eq!(ready(forecast()).problem(), None);
    assert_eq!(old.icon(), "weather-few-clouds-symbolic");
}

#[test]
fn without_a_city_the_widget_invites_and_without_a_forecast_it_waits_or_says_why() {
    assert_eq!(State::NoCity.short_text(System::Metric), "Clima");
    assert_eq!(
        State::NoCity.long_text(System::Metric),
        "Escolha uma cidade para ver o clima"
    );
    assert_eq!(State::Loading.short_text(System::Metric), "--°");
    assert_eq!(State::Loading.long_text(System::Metric), "Buscando o clima…");
    let failed = State::Failed {
        problem: Problem::Timeout,
        retry_in: Some(Duration::from_secs(60)),
    };
    assert_eq!(failed.short_text(System::Metric), "--°");
    assert_eq!(
        failed.long_text(System::Metric),
        "O serviço de clima demorou demais para responder"
    );
    assert_eq!(failed.problem(), Some(Problem::Timeout));
    for state in [State::NoCity, State::Loading, failed] {
        assert_eq!(state.forecast(), None);
        assert_eq!(state.age(), None);
        assert!(!state.is_old());
    }
}

#[test]
fn the_icon_of_a_state_is_one_of_the_themes() {
    assert_eq!(State::NoCity.icon(), "weather-few-clouds-symbolic");
    assert_eq!(State::Loading.icon(), "weather-few-clouds-symbolic");
    let failed = State::Failed {
        problem: Problem::ServiceDown,
        retry_in: None,
    };
    assert_eq!(failed.icon(), "weather-severe-alert-symbolic");
}

#[test]
fn every_problem_has_a_short_sentence_of_its_own() {
    let table = [
        (Problem::Unreachable, "Sem conexão com o serviço de clima"),
        (
            Problem::Timeout,
            "O serviço de clima demorou demais para responder",
        ),
        (Problem::ServiceDown, "O serviço de clima está fora do ar"),
        (Problem::BadResponse, "Resposta inválida do serviço de clima"),
        (
            Problem::RateLimited,
            "Limite de consultas ao serviço de clima atingido",
        ),
    ];
    for (problem, text) in table {
        assert_eq!(problem.text(), text);
    }
}

#[test]
fn a_failed_request_is_the_problem_it_says() {
    let status = |code| FetchError::Status {
        code,
        retry_after: None,
    };
    for (error, problem) in [
        (FetchError::Unreachable("x".into()), Some(Problem::Unreachable)),
        (FetchError::Timeout, Some(Problem::Timeout)),
        (status(429), Some(Problem::RateLimited)),
        (status(500), Some(Problem::ServiceDown)),
        (status(599), Some(Problem::ServiceDown)),
        (status(499), Some(Problem::BadResponse)),
        (status(404), Some(Problem::BadResponse)),
        (status(301), Some(Problem::BadResponse)),
        (FetchError::TooBig, Some(Problem::BadResponse)),
        (FetchError::Cancelled, None),
    ] {
        assert_eq!(Problem::of(&error), problem, "{error:?}");
    }
}

#[test]
fn how_long_ago_is_a_few_characters() {
    for (seconds, text) in [
        (0, "agora"),
        (59, "agora"),
        (60, "há 1 min"),
        (125, "há 2 min"),
        (3599, "há 59 min"),
        (3600, "há 1 h"),
        (7200 + 59, "há 2 h"),
        (86_399, "há 23 h"),
        (86_400, "há 1 d"),
        (3 * 86_400 + 5, "há 3 d"),
        (u64::MAX, &format!("há {} d", u64::MAX / 86_400)),
    ] {
        assert_eq!(age_text(Duration::from_secs(seconds)), text, "{seconds}");
    }
}

#[test]
fn the_wait_for_the_next_try_is_in_minutes_and_from_two_hours_in_hours() {
    for (seconds, text) in [
        (0, "Nova tentativa em 1 min"),
        (1, "Nova tentativa em 1 min"),
        (60, "Nova tentativa em 1 min"),
        (61, "Nova tentativa em 2 min"),
        (30 * 60, "Nova tentativa em 30 min"),
        (119 * 60, "Nova tentativa em 119 min"),
        (120 * 60, "Nova tentativa em 2 h"),
        (121 * 60, "Nova tentativa em 3 h"),
        (6 * 3600, "Nova tentativa em 6 h"),
    ] {
        assert_eq!(retry_text(Duration::from_secs(seconds)), text, "{seconds}");
    }
}
