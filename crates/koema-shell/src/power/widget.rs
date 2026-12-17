//! The Ilha's battery Widget and the Painel it opens: what they say of the battery UPower
//! describes, as [`super::dbus::Source`] follows it. The Widget shows the charge and no time (a
//! time has no fixed width, and UPower often has none to give); the time is in the tip and in the
//! Painel. Its view is [`super::view`].

use gettextrs::gettext;

use super::{Battery, Charge, battery_text, duration_text};

/// A battery on its own at this charge or less is low: the Widget takes the colour of a warning.
pub const LOW: u32 = 20;
/// A battery on its own at this charge or less is critical.
pub const CRITICAL: u32 = 10;

/// How the battery stands, which the Widget and the Painel colour by: the Tema's `.charging`,
/// `.full`, `.low` and `.critical`, and nothing for a normal one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Normal,
    /// Plugged in, charging or about to.
    Charging,
    Full,
    Low,
    Critical,
}

impl Level {
    /// The Tema's name for it.
    pub fn class(self) -> Option<&'static str> {
        match self {
            Level::Normal => None,
            Level::Charging => Some("charging"),
            Level::Full => Some("full"),
            Level::Low => Some("low"),
            Level::Critical => Some("critical"),
        }
    }

    /// Every name a Widget may carry, for taking the old one off.
    pub const CLASSES: [&'static str; 4] = ["charging", "full", "low", "critical"];
}

/// How `battery` stands. Low and critical are for a battery known to be on its own: one that is
/// charging, full or in a state UPower does not know is never a warning.
pub fn level(battery: &Battery) -> Level {
    match battery.charge {
        Charge::Charging | Charge::PendingCharge => Level::Charging,
        Charge::Full => Level::Full,
        Charge::Unknown => Level::Normal,
        Charge::Empty => Level::Critical,
        Charge::Discharging | Charge::PendingDischarge => match battery.percentage {
            percentage if percentage <= CRITICAL => Level::Critical,
            percentage if percentage <= LOW => Level::Low,
            _ => Level::Normal,
        },
    }
}

/// What is said of a battery that is low or critical, so that the colour is not the only sign.
fn warning(level: Level) -> Option<String> {
    match level {
        Level::Low => Some(gettext("Bateria baixa.")),
        Level::Critical => Some(gettext("Bateria crítica.")),
        _ => None,
    }
}

/// What the Widget shows of the battery.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// "73%".
    pub text: String,
    /// How full the icon is, from 0 to 1.
    pub fraction: f64,
    pub level: Level,
    /// The icon has a bolt: the battery is coming in.
    pub bolt: bool,
    /// The Widget's tip, which is also what a screen reader is told of it.
    pub tooltip: String,
}

/// What the Widget shows of `battery`.
pub fn shown(battery: &Battery) -> Shown {
    let level = level(battery);
    let line = battery_text(battery);
    let tooltip = match warning(level) {
        Some(warning) => format!("{line}. {warning}"),
        None => line,
    };
    Shown {
        text: format!("{}%", battery.percentage),
        fraction: f64::from(battery.percentage.min(100)) / 100.0,
        level,
        bolt: matches!(battery.charge, Charge::Charging | Charge::PendingCharge),
        tooltip,
    }
}

/// What the Painel says of the battery, in its parts.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    /// "73%".
    pub percent: String,
    /// "carregando"; empty when UPower does not say.
    pub state: String,
    /// "1 h 20 min para encher" or "45 min restantes"; none when UPower has no estimate.
    pub time: Option<String>,
    /// "Bateria baixa." or "Bateria crítica."; none for a battery that is not one or the other.
    pub warning: Option<String>,
    pub fraction: f64,
    pub level: Level,
}

/// What the Painel says of `battery`.
pub fn panel(battery: &Battery) -> Panel {
    let state = match battery.charge {
        Charge::Charging => gettext("carregando"),
        Charge::Discharging => gettext("descarregando"),
        Charge::Empty => gettext("vazia"),
        Charge::Full => gettext("cheia"),
        Charge::PendingCharge => gettext("na tomada"),
        Charge::PendingDischarge => gettext("na bateria"),
        Charge::Unknown => String::new(),
    };
    // only the time of what the battery is doing: the other one is not a promise
    let time = match battery.charge {
        Charge::Charging => (battery.time_to_full > 0)
            .then(|| gettext("{time} para encher").replace("{time}", &duration_text(battery.time_to_full))),
        Charge::Discharging => (battery.time_to_empty > 0)
            .then(|| gettext("{time} restantes").replace("{time}", &duration_text(battery.time_to_empty))),
        _ => None,
    };
    let level = level(battery);
    Panel {
        percent: format!("{}%", battery.percentage),
        state,
        time,
        warning: warning(level),
        fraction: f64::from(battery.percentage.min(100)) / 100.0,
        level,
    }
}

/// A battery for the Painel de Configurações' preview of the Ilha, which never asks UPower.
pub fn sample() -> Shown {
    shown(&Battery {
        percentage: 73,
        charge: Charge::Charging,
        time_to_empty: 0,
        time_to_full: 4800,
    })
}
