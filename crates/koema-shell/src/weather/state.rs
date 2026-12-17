//! What the interface is told: where the weather is, as a [`State`], with a short text for the
//! Widget and a longer one for its Painel, in the session language. Every text here is
//! translatable; the numbers are written in the units the interface says.

use std::time::Duration;

use gettextrs::gettext;

use super::{
    fetch::FetchError,
    forecast::Forecast,
    units::{System, temperature_text},
};

/// Why there is no new forecast, as far as a person needs to be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// No connection to the service: no network, the name did not resolve, the server refused,
    /// or the secure connection failed.
    Unreachable,
    /// The service did not answer in time.
    Timeout,
    /// The service answered that it is out of order, or in a way it should not.
    ServiceDown,
    /// What the service sent is not a forecast (or a list of cities).
    BadResponse,
    /// The service says too many questions were asked from this address (HTTP 429).
    RateLimited,
}

impl Problem {
    /// The problem a failed request is, none for a request that was only cancelled.
    pub fn of(error: &FetchError) -> Option<Problem> {
        match error {
            FetchError::Unreachable(_) => Some(Problem::Unreachable),
            FetchError::Timeout => Some(Problem::Timeout),
            FetchError::Status { code: 429, .. } => Some(Problem::RateLimited),
            FetchError::Status { code, .. } if *code >= 500 => Some(Problem::ServiceDown),
            // any other status is an answer that is not the one asked for
            FetchError::Status { .. } | FetchError::TooBig => Some(Problem::BadResponse),
            FetchError::Cancelled => None,
        }
    }

    /// A short sentence for it.
    pub fn text(self) -> String {
        match self {
            Problem::Unreachable => gettext("Sem conexão com o serviço de clima"),
            Problem::Timeout => gettext("O serviço de clima demorou demais para responder"),
            Problem::ServiceDown => gettext("O serviço de clima está fora do ar"),
            Problem::BadResponse => gettext("Resposta inválida do serviço de clima"),
            Problem::RateLimited => gettext("Limite de consultas ao serviço de clima atingido"),
        }
    }
}

/// Where the weather is.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// No city is chosen: the Widget invites to choose one, and nothing is asked of anyone.
    NoCity,
    /// A city is chosen and there is no forecast yet.
    Loading,
    /// A forecast that is not old, and how old it is.
    Ready { forecast: Forecast, age: Duration },
    /// A forecast that is old ([`super::updater::OLD_AFTER`] or more), shown marked as such with
    /// how old it is. `refreshing` says a new one is being asked for; `problem` why the last try
    /// did not bring one.
    Old {
        forecast: Forecast,
        age: Duration,
        refreshing: bool,
        problem: Option<Problem>,
    },
    /// A city is chosen, there is no forecast, and the last try failed. `retry_in` is the wait
    /// until the next, none when nobody is looking and so none is planned.
    Failed {
        problem: Problem,
        retry_in: Option<Duration>,
    },
}

impl State {
    /// The forecast there is to show, old or not.
    pub fn forecast(&self) -> Option<&Forecast> {
        match self {
            State::Ready { forecast, .. } | State::Old { forecast, .. } => Some(forecast),
            _ => None,
        }
    }

    /// Whether what shows is marked old.
    pub fn is_old(&self) -> bool {
        matches!(self, State::Old { .. })
    }

    /// How old the forecast shown is.
    pub fn age(&self) -> Option<Duration> {
        match self {
            State::Ready { age, .. } | State::Old { age, .. } => Some(*age),
            _ => None,
        }
    }

    /// The problem to tell, with a forecast or without.
    pub fn problem(&self) -> Option<Problem> {
        match self {
            State::Failed { problem, .. } => Some(*problem),
            State::Old { problem, .. } => *problem,
            _ => None,
        }
    }

    /// The Widget's text: "23°", with the temperature in `system`; a word where there is none
    /// to show.
    pub fn short_text(&self, system: System) -> String {
        match self.forecast() {
            Some(forecast) => temperature_text(forecast.now.temperature, system),
            None => match self {
                State::NoCity => gettext("Clima"),
                _ => "--°".to_owned(),
            },
        }
    }

    /// The Widget's text when there is room: "23° · Chuva fraca", or what the state says.
    pub fn long_text(&self, system: System) -> String {
        match (self.forecast(), self) {
            (Some(forecast), _) => format!(
                "{} · {}",
                temperature_text(forecast.now.temperature, system),
                forecast.now.condition().text()
            ),
            (None, State::NoCity) => gettext("Escolha uma cidade para ver o clima"),
            (None, State::Failed { problem, .. }) => problem.text(),
            (None, _) => gettext("Buscando o clima…"),
        }
    }

    /// The name of the symbolic icon for the Widget: the sky's when there is a forecast.
    pub fn icon(&self) -> &'static str {
        match self {
            State::Ready { forecast, .. } | State::Old { forecast, .. } => forecast.now.icon(),
            State::Failed { .. } => "weather-severe-alert-symbolic",
            State::NoCity | State::Loading => "weather-few-clouds-symbolic",
        }
    }
}

/// How long ago, as a few characters: "agora", "há 12 min", "há 3 h", "há 2 d".
pub fn age_text(age: Duration) -> String {
    let seconds = age.as_secs();
    let (key, number) = match seconds {
        0..=59 => return gettext("agora"),
        60..=3599 => (gettext("há {n} min"), seconds / 60),
        3600..=86_399 => (gettext("há {n} h"), seconds / 3600),
        _ => (gettext("há {n} d"), seconds / 86_400),
    };
    key.replace("{n}", &number.to_string())
}

/// "Nova tentativa em 5 min" or "em 2 h": the wait before the next try, rounded up to whole
/// minutes, or hours from two hours.
pub fn retry_text(wait: Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60).max(1);
    match minutes {
        0..=119 => gettext("Nova tentativa em {n} min").replace("{n}", &minutes.to_string()),
        _ => gettext("Nova tentativa em {n} h").replace("{n}", &minutes.div_ceil(60).to_string()),
    }
}
