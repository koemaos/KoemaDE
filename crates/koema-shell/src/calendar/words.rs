//! The words of the Painel do calendário that depend on the day and the language: month and day
//! names (the session's locale, through GLib), date orders and the first day of the week (the
//! translation's).

use gettextrs::{gettext, ngettext};
use glib::DateTime;
use koema_config::shell::Clock;

use crate::events::time::{Civil, Date, Weekday};

/// A reading of `date` that formats names, which do not depend on the zone: noon UTC.
fn at(date: Date) -> DateTime {
    DateTime::from_utc(date.year, i32::from(date.month), i32::from(date.day), 12, 0, 0.0)
        .expect("a day of the calendar is within GLib's years")
}

fn format(date: Date, format: &str) -> String {
    at(date).format(format).map(String::from).unwrap_or_default()
}

/// The day the week starts on in the session's language: the translation of
/// `calendar:week_start:0` says it as a number, 0 for Sunday and 1 for Monday up to 6.
pub fn week_start() -> Weekday {
    // TRANSLATORS: do not translate the words: change the last number to the day a week starts on
    // in your language, 0 for Sunday, 1 for Monday up to 6 for Saturday
    week_start_of(&gettext("calendar:week_start:0"))
}

/// [`week_start`] for the translation `text`; Sunday for a text that says nothing.
pub fn week_start_of(text: &str) -> Weekday {
    let number = text
        .rsplit(':')
        .next()
        .and_then(|number| number.trim().parse::<usize>().ok())
        .filter(|number| *number < 7)
        .unwrap_or(0);
    Weekday::ALL[(number + 6) % 7]
}

/// The name of a month, "dezembro".
pub fn month_name(year: i32, month: u8) -> String {
    format(Date { year, month, day: 1 }, "%B")
}

/// The month and the year, "dezembro de 2026".
pub fn month_title(year: i32, month: u8) -> String {
    format(
        Date { year, month, day: 1 },
        // TRANSLATORS: the month and the year, a strftime format as GLib's g_date_time_format
        // takes it: "dezembro de 2026"
        &gettext("%B de %Y"),
    )
}

/// The short name of a weekday for the head of a column, "dom".
pub fn weekday_short(day: Weekday) -> String {
    // the 1st of January 2024 was a Monday
    let name = format(
        Date {
            year: 2024,
            month: 1,
            day: 1 + day.index(),
        },
        "%a",
    );
    name.trim_end_matches('.').to_owned()
}

/// A day in full, "domingo, 13 de dezembro de 2026".
pub fn long_date(date: Date) -> String {
    // TRANSLATORS: a day with the weekday, a strftime format as GLib's g_date_time_format takes
    // it: "domingo, 13 de dezembro de 2026"
    format(date, &gettext("%A, %-d de %B de %Y"))
}

/// The weekday of a day, "domingo".
pub fn weekday_name(date: Date) -> String {
    format(date, "%A")
}

/// A day with its month and year, "13 de dezembro de 2026".
pub fn full_date(date: Date) -> String {
    // TRANSLATORS: a day, a strftime format as GLib's g_date_time_format takes it, the weekday
    // apart: "13 de dezembro de 2026"
    format(date, &gettext("%-d de %B de %Y"))
}

/// A day in a few letters for the Widget of the Ilha, "dom, 13 dez".
pub fn short_date(date: Date) -> String {
    // TRANSLATORS: a day with the weekday, short, a strftime format as GLib's g_date_time_format
    // takes it: "dom, 13 dez"
    format(date, &gettext("%a, %-d %b"))
}

/// A day numerically, as the language writes it: "13/12/2026".
pub fn numeric_date(date: Date) -> String {
    format(date, &gettext("%d/%m/%Y"))
}

/// The time of a reading as the clock of the Barra de Tarefas writes it, without the date.
pub fn clock_time(civil: Civil, clock: Clock) -> String {
    let at = DateTime::from_utc(
        civil.date.year,
        i32::from(civil.date.month),
        i32::from(civil.date.day),
        i32::from(civil.hour),
        i32::from(civil.minute),
        0.0,
    )
    .expect("a time of the calendar is within GLib's years");
    crate::clock::text(
        &at,
        match clock {
            Clock::Hours24 | Clock::Hours24Date => Clock::Hours24,
            Clock::Hours12 | Clock::Hours12Date => Clock::Hours12,
        },
    )
}

/// What a screen reader says of a day of the month: its date in full, that it is today, and how
/// many events it has.
pub fn day_name(date: Date, events: usize, today: bool) -> String {
    let mut parts = vec![long_date(date)];
    if today {
        parts.push(gettext("hoje"));
    }
    if events > 0 {
        parts.push(ngettext("{n} evento", "{n} eventos", events as u32).replace("{n}", &events.to_string()));
    }
    parts.join(", ")
}
