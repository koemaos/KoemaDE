//! The system's date and time: what the Painel's Data e hora page shows of `timedated` (read and
//! changed by [`dbus`]): the time zone, the automatic time (NTP) and the time set by hand. The
//! 12 or 24 hours of the bar's clock is not this: it is the Barra de Tarefas page's. What the
//! service says is shown as plain text, cut: it comes from outside.

use gettextrs::gettext;

use crate::notifications::cut;

pub mod dbus;

/// The most letters of an error shown: it comes from the service.
pub const MAX_ERROR: usize = 200;
/// The most letters of a zone's name: they come from the service.
pub const MAX_ZONE: usize = 80;
/// The most zones the search shows at once.
pub const MAX_ZONES: usize = 40;

/// What `timedated` says of the clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    pub timezone: String,
    /// Whether the time is set automatically (`NTP`).
    pub ntp: bool,
    /// Whether there is a service that could set it (`CanNTP`).
    pub can_ntp: bool,
    /// Whether the hardware clock keeps the local time and not UTC (`LocalRTC`).
    pub local_rtc: bool,
}

/// A zone as it is read: its name as the service gave it, cut.
pub fn zone_id(name: &str) -> String {
    cut(&name.replace(['\n', '\r'], " "), MAX_ZONE)
}

/// A zone as it is shown: `America/Sao_Paulo` as `America/Sao Paulo`.
pub fn zone_text(zone: &str) -> String {
    zone.replace('_', " ")
}

/// The zones of `all` that the words in `query` find, in the order of `all`, at most
/// [`MAX_ZONES`]: each word must be somewhere in the name, whatever its case and whether `_` or a
/// space. A search with nothing in it finds nothing.
pub fn find_zones(all: &[String], query: &str) -> Vec<String> {
    let query = query.to_lowercase().replace('_', " ");
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    all.iter()
        .filter(|zone| {
            let name = zone.to_lowercase().replace('_', " ");
            words.iter().all(|word| name.contains(word))
        })
        .take(MAX_ZONES)
        .cloned()
        .collect()
}

/// The moment typed, in microseconds since 1970 UTC, as the wall clock of `zone` says it: `date`
/// is `AAAA-MM-DD` or `DD/MM/AAAA`, `time` is `HH:MM` or `HH:MM:SS`. `None` for anything else.
pub fn parse_moment(date: &str, time: &str, zone: &str) -> Option<i64> {
    let number = |text: &str| text.trim().parse::<u32>().ok().filter(|_| text.trim().len() <= 4);
    let mut date_parts: Vec<&str> = date.trim().split(['-', '/']).collect();
    if date.contains('/') {
        date_parts.reverse();
    }
    let [year, month, day] = date_parts[..] else {
        return None;
    };
    let mut time_parts = time.trim().split(':');
    let hour = number(time_parts.next()?)?;
    let minute = number(time_parts.next()?)?;
    let second = time_parts.next().map_or(Some(0), number)?;
    if time_parts.next().is_some() || second > 59 {
        return None;
    }
    let zone = glib::TimeZone::new(Some(zone)); // shortcut: GLib reads a zone it does not know as UTC; timedated only gives known ones
    let moment = glib::DateTime::new(
        &zone,
        i32::try_from(number(year)?).ok()?,
        i32::try_from(number(month)?).ok()?,
        i32::try_from(number(day)?).ok()?,
        i32::try_from(hour).ok()?,
        i32::try_from(minute).ok()?,
        f64::from(second),
    )
    .ok()?;
    // 0001-01-01 is as far back as the date goes, and the year 9999 as far on
    (1970..=9999)
        .contains(&moment.year())
        .then(|| moment.to_unix() * 1_000_000)
}

/// The date and the time as the page prefills them, in `zone`: `AAAA-MM-DD` and `HH:MM`.
pub fn fields_now(zone: &str) -> Option<(String, String)> {
    let zone = glib::TimeZone::new(Some(zone)); // shortcut: GLib reads a zone it does not know as UTC; timedated only gives known ones
    let now = glib::DateTime::now(&zone).ok()?;
    Some((
        now.format("%Y-%m-%d").ok()?.to_string(),
        now.format("%H:%M").ok()?.to_string(),
    ))
}

/// The time now in `zone`, in a line: `dd/mm/aaaa HH:MM:SS`.
pub fn now_text(zone: &str) -> Option<String> {
    let zone = glib::TimeZone::new(Some(zone)); // shortcut: GLib reads a zone it does not know as UTC; timedated only gives known ones
    Some(
        glib::DateTime::now(&zone)
            .ok()?
            // TRANSLATORS: the date and time now on the Data e hora page, a strftime format
            .format(&gettext("%d/%m/%Y %H:%M:%S"))
            .ok()?
            .to_string(),
    )
}

/// Why the page is dimmed when `timedated` is not there.
pub fn absent_text() -> String {
    gettext("O serviço de data e hora não está instalado ou não está rodando.")
}

/// Why the automatic time cannot be switched on: there is no service to set it.
pub fn no_ntp_text() -> String {
    gettext("Este sistema não tem um serviço de hora automática (como o systemd-timesyncd).")
}

/// What the page says of what it was typed for the time and cannot use.
pub fn bad_moment_text() -> String {
    gettext("Data ou hora que não dá para usar. Escreva a data como 2026-12-31 e a hora como 14:30.")
}

/// What the page says when the service refuses or fails to change the clock: `name` is the error's
/// name (`org.freedesktop.DBus.Error.AccessDenied` when the policy said no) and `reason` the
/// service's own words, which only an error that is not a "no" repeats.
pub fn refusal_text(name: &str, reason: &str) -> String {
    if name == "org.freedesktop.DBus.Error.AccessDenied" {
        return gettext("Não foi possível mudar a data e a hora: o sistema não autorizou.");
    }
    let reason = cut(&reason.replace(['\n', '\r'], " "), MAX_ERROR);
    gettext("Não foi possível mudar a data e a hora. {reason}").replace("{reason}", &reason)
}
