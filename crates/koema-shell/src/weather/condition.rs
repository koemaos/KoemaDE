//! What the sky is doing: the WMO weather code the service gives, as a short text in the session
//! language and the name of a symbolic icon of the Adwaita theme. A code this program does not
//! know is [`Condition::Unknown`], neutral, never an error.

use gettextrs::gettext;

/// One WMO weather interpretation code (the ones the forecast service uses).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Condition {
    /// 0
    Clear,
    /// 1
    MainlyClear,
    /// 2
    PartlyCloudy,
    /// 3
    Overcast,
    /// 45
    Fog,
    /// 48
    RimeFog,
    /// 51
    LightDrizzle,
    /// 53
    Drizzle,
    /// 55
    HeavyDrizzle,
    /// 56
    LightFreezingDrizzle,
    /// 57
    HeavyFreezingDrizzle,
    /// 61
    LightRain,
    /// 63
    Rain,
    /// 65
    HeavyRain,
    /// 66
    LightFreezingRain,
    /// 67
    HeavyFreezingRain,
    /// 71
    LightSnow,
    /// 73
    Snow,
    /// 75
    HeavySnow,
    /// 77
    SnowGrains,
    /// 80
    LightShowers,
    /// 81
    Showers,
    /// 82
    HeavyShowers,
    /// 85
    LightSnowShowers,
    /// 86
    HeavySnowShowers,
    /// 95
    Thunderstorm,
    /// 96
    ThunderstormWithHail,
    /// 99
    ThunderstormWithHeavyHail,
    /// A code that is not one of the above, or none.
    Unknown,
}

impl Condition {
    /// Every condition but [`Condition::Unknown`], with the code that means it.
    pub const KNOWN: [(u16, Condition); 28] = [
        (0, Condition::Clear),
        (1, Condition::MainlyClear),
        (2, Condition::PartlyCloudy),
        (3, Condition::Overcast),
        (45, Condition::Fog),
        (48, Condition::RimeFog),
        (51, Condition::LightDrizzle),
        (53, Condition::Drizzle),
        (55, Condition::HeavyDrizzle),
        (56, Condition::LightFreezingDrizzle),
        (57, Condition::HeavyFreezingDrizzle),
        (61, Condition::LightRain),
        (63, Condition::Rain),
        (65, Condition::HeavyRain),
        (66, Condition::LightFreezingRain),
        (67, Condition::HeavyFreezingRain),
        (71, Condition::LightSnow),
        (73, Condition::Snow),
        (75, Condition::HeavySnow),
        (77, Condition::SnowGrains),
        (80, Condition::LightShowers),
        (81, Condition::Showers),
        (82, Condition::HeavyShowers),
        (85, Condition::LightSnowShowers),
        (86, Condition::HeavySnowShowers),
        (95, Condition::Thunderstorm),
        (96, Condition::ThunderstormWithHail),
        (99, Condition::ThunderstormWithHeavyHail),
    ];

    /// The condition of a WMO code; `None` and a code that is not known are [`Condition::Unknown`].
    pub fn from_code(code: Option<u16>) -> Condition {
        code.and_then(|code| {
            Self::KNOWN
                .iter()
                .find(|(known, _)| *known == code)
                .map(|(_, condition)| *condition)
        })
        .unwrap_or(Condition::Unknown)
    }

    /// A few words in the session language: "Céu limpo", "Chuva fraca", "Trovoada".
    pub fn text(self) -> String {
        match self {
            Condition::Clear => gettext("Céu limpo"),
            Condition::MainlyClear => gettext("Predominantemente limpo"),
            Condition::PartlyCloudy => gettext("Parcialmente nublado"),
            Condition::Overcast => gettext("Nublado"),
            Condition::Fog => gettext("Nevoeiro"),
            Condition::RimeFog => gettext("Nevoeiro com geada"),
            Condition::LightDrizzle => gettext("Garoa fraca"),
            Condition::Drizzle => gettext("Garoa"),
            Condition::HeavyDrizzle => gettext("Garoa forte"),
            Condition::LightFreezingDrizzle => gettext("Garoa congelante fraca"),
            Condition::HeavyFreezingDrizzle => gettext("Garoa congelante forte"),
            Condition::LightRain => gettext("Chuva fraca"),
            Condition::Rain => gettext("Chuva"),
            Condition::HeavyRain => gettext("Chuva forte"),
            Condition::LightFreezingRain => gettext("Chuva congelante fraca"),
            Condition::HeavyFreezingRain => gettext("Chuva congelante forte"),
            Condition::LightSnow => gettext("Neve fraca"),
            Condition::Snow => gettext("Neve"),
            Condition::HeavySnow => gettext("Neve forte"),
            Condition::SnowGrains => gettext("Grãos de neve"),
            Condition::LightShowers => gettext("Pancadas de chuva fracas"),
            Condition::Showers => gettext("Pancadas de chuva"),
            Condition::HeavyShowers => gettext("Pancadas de chuva fortes"),
            Condition::LightSnowShowers => gettext("Pancadas de neve fracas"),
            Condition::HeavySnowShowers => gettext("Pancadas de neve fortes"),
            Condition::Thunderstorm => gettext("Trovoada"),
            Condition::ThunderstormWithHail => gettext("Trovoada com granizo"),
            Condition::ThunderstormWithHeavyHail => gettext("Trovoada com granizo forte"),
            Condition::Unknown => gettext("Condição desconhecida"),
        }
    }

    /// The name of the symbolic icon of the Adwaita theme, at night when `night` and the theme
    /// has one for it (clear and few clouds do; the rest look the same by night).
    pub fn icon(self, night: bool) -> &'static str {
        match (self, night) {
            (Condition::Clear, false) => "weather-clear-symbolic",
            (Condition::Clear, true) => "weather-clear-night-symbolic",
            (Condition::MainlyClear | Condition::PartlyCloudy, false) => "weather-few-clouds-symbolic",
            (Condition::MainlyClear | Condition::PartlyCloudy, true) => "weather-few-clouds-night-symbolic",
            (Condition::Overcast, _) => "weather-overcast-symbolic",
            (Condition::Fog | Condition::RimeFog, _) => "weather-fog-symbolic",
            (
                Condition::LightDrizzle
                | Condition::Drizzle
                | Condition::HeavyDrizzle
                | Condition::LightFreezingDrizzle
                | Condition::HeavyFreezingDrizzle
                | Condition::LightRain
                | Condition::LightShowers,
                _,
            ) => "weather-showers-scattered-symbolic",
            (
                Condition::Rain
                | Condition::HeavyRain
                | Condition::LightFreezingRain
                | Condition::HeavyFreezingRain
                | Condition::Showers
                | Condition::HeavyShowers,
                _,
            ) => "weather-showers-symbolic",
            (
                Condition::LightSnow
                | Condition::Snow
                | Condition::HeavySnow
                | Condition::SnowGrains
                | Condition::LightSnowShowers
                | Condition::HeavySnowShowers,
                _,
            ) => "weather-snow-symbolic",
            (
                Condition::Thunderstorm
                | Condition::ThunderstormWithHail
                | Condition::ThunderstormWithHeavyHail,
                _,
            ) => "weather-storm-symbolic",
            (Condition::Unknown, _) => "dialog-question-symbolic",
        }
    }
}
