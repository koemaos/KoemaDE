//! The clock on the Barra de Tarefas. Its source is the system clock, read as a
//! [`glib::DateTime`] in the local zone; tests pass a fixed one. Its format is `shell.toml`'s.

use gettextrs::gettext;
use glib::{DateTime, TimeSpan};
use koema_config::shell::Clock;

/// What the clock shows at `now` in the format `clock`: the time, over the date when it has one,
/// in the session language's format.
pub fn text(now: &DateTime, clock: Clock) -> String {
    let format = |format: &str| now.format(format).map(String::from).unwrap_or_default();
    let time = match clock {
        Clock::Hours24Date | Clock::Hours24 => format("%H:%M"),
        // not GLib's %p: Brazilian Portuguese has no AM and PM of its own, so it gives nothing
        Clock::Hours12Date | Clock::Hours12 => format!(
            "{}:{} {}",
            (now.hour() + 11) % 12 + 1,
            format("%M"),
            // TRANSLATORS: before and after noon on the 12-hour clock of the Barra de Tarefas
            if now.hour() < 12 {
                gettext("AM")
            } else {
                gettext("PM")
            }
        ),
    };
    match clock {
        // TRANSLATORS: the date under the time on the clock of the Barra de Tarefas, a strftime
        // format as GLib's g_date_time_format takes it. Keep it numeric where the language allows.
        Clock::Hours24Date | Clock::Hours12Date => format!("{time}\n{}", format(&gettext("%d/%m/%Y"))),
        Clock::Hours24 | Clock::Hours12 => time,
    }
}

/// When the text changes next: the turn of the minute after `now`, as an instant.
pub fn next_update(now: &DateTime) -> DateTime {
    // whole microseconds added to the instant: exact, and right across a daylight saving change
    let into_minute = i64::from(now.second()) * 1_000_000 + i64::from(now.microsecond());
    now.add(TimeSpan::from_microseconds(60_000_000 - into_minute))
        .expect("a minute after now is within GLib's years")
}
