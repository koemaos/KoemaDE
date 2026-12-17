//! The battery and the power plan: what the Painel's Energia page shows of UPower and of
//! power-profiles-daemon ([`dbus`]), and what a click asks for. The Ilha may use the same source
//! later. What the services say is shown as plain text, cut: it comes from outside.

use gettextrs::gettext;

use crate::notifications::cut;

pub mod dbus;
pub mod view;
pub mod widget;

/// The Painel de Configurações' page of the battery and the power plan, which the Ilha's battery
/// Painel leads to.
pub const PAGE: &str = "energia";

/// The most letters of an error or of a reason shown: it comes from the service.
pub const MAX_ERROR: usize = 200;

/// What UPower says the battery is doing (`State` of its display device).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charge {
    Charging,
    Discharging,
    Empty,
    Full,
    /// Plugged in and not charging yet.
    PendingCharge,
    /// On the battery and not discharging yet.
    PendingDischarge,
    Unknown,
}

impl Charge {
    pub fn from_upower(state: u32) -> Self {
        match state {
            1 => Self::Charging,
            2 => Self::Discharging,
            3 => Self::Empty,
            4 => Self::Full,
            5 => Self::PendingCharge,
            6 => Self::PendingDischarge,
            _ => Self::Unknown,
        }
    }
}

/// The battery of the machine, as its display device tells it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    /// 0 to 100.
    pub percentage: u32,
    pub charge: Charge,
    /// In seconds; 0: UPower does not know.
    pub time_to_empty: u64,
    pub time_to_full: u64,
}

/// `seconds` as "1 h 20 min", "45 min" or "2 h", rounded to the minute.
pub fn duration_text(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60).max(1);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// The battery in a line: "73% · carregando · 1 h 20 min para encher".
pub fn battery_text(battery: &Battery) -> String {
    let percent = format!("{}%", battery.percentage);
    let line = |state: String, time: Option<String>| {
        [Some(percent.clone()), Some(state), time]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let time =
        |seconds: u64, text: String| (seconds > 0).then(|| text.replace("{time}", &duration_text(seconds)));
    match battery.charge {
        Charge::Full => gettext("Bateria cheia"),
        Charge::Charging => line(
            gettext("carregando"),
            time(battery.time_to_full, gettext("{time} para encher")),
        ),
        Charge::Discharging => line(
            gettext("descarregando"),
            time(battery.time_to_empty, gettext("{time} restantes")),
        ),
        Charge::Empty => line(gettext("vazia"), None),
        Charge::PendingCharge => line(gettext("na tomada, sem carregar"), None),
        Charge::PendingDischarge => line(gettext("na bateria"), None),
        Charge::Unknown => percent,
    }
}

/// The three plans of power-profiles-daemon, in the order the page lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    PowerSaver,
    Balanced,
    Performance,
}

/// Every plan, in the page's order.
pub const PROFILES: [Profile; 3] = [Profile::PowerSaver, Profile::Balanced, Profile::Performance];

impl Profile {
    /// The daemon's name of it.
    pub fn id(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        PROFILES.into_iter().find(|profile| profile.id() == id)
    }

    pub fn name(self) -> String {
        match self {
            Self::PowerSaver => gettext("Economia"),
            Self::Balanced => gettext("Equilibrado"),
            Self::Performance => gettext("Desempenho"),
        }
    }
}

/// The daemon's plans: which exist, which is in force, and why the performance is reduced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plans {
    /// The ones the daemon lists, in the page's order; the others are not shown.
    pub profiles: Vec<Profile>,
    pub active: Option<Profile>,
    /// `PerformanceDegraded`, as the daemon says it; `None` when it says nothing.
    pub degraded: Option<String>,
}

/// Why the performance is reduced, in words: the daemon's two reasons, or its own word, cut.
pub fn degraded_text(reason: &str) -> String {
    reason
        .split(',')
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(|reason| match reason {
            "lap-detected" => gettext("o computador está no colo"),
            "high-operating-temperature" => gettext("a temperatura está alta"),
            other => cut(&other.replace(['\n', '\r'], " "), MAX_ERROR),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The card's note about a reduced performance: "Desempenho reduzido: a temperatura está alta."
pub fn degraded_note(reason: &str) -> String {
    gettext("Desempenho reduzido: {reason}.").replace("{reason}", &degraded_text(reason))
}

/// What the page says when the daemon refuses or fails to change the plan: `name` is the error's
/// name (`org.freedesktop.DBus.Error.AccessDenied` when the policy, or the password prompt, said
/// no) and `reason` the service's own words, which only an error that is not a "no" repeats.
pub fn refusal_text(name: &str, reason: &str) -> String {
    if name == "org.freedesktop.DBus.Error.AccessDenied" {
        return gettext("Não foi possível mudar o plano de energia: o sistema não autorizou.");
    }
    let reason = cut(&reason.replace(['\n', '\r'], " "), MAX_ERROR);
    gettext("Não foi possível mudar o plano de energia. {reason}").replace("{reason}", &reason)
}

/// Why the plan card is dimmed when the daemon is not there.
pub fn absent_text() -> String {
    gettext("O serviço de planos de energia não está instalado ou não está rodando.")
}
