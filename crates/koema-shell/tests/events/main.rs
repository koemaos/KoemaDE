//! The events of the calendar: the file, the rule, the questions and the changes. Time is the
//! test's: the instants and the zones it says, from the system's tzdata (the zones used here are
//! `America/Sao_Paulo`, `America/New_York`, `Europe/Lisbon`, `Asia/Kolkata`). No translation is
//! installed, so the texts are the pt-BR ones.

mod alarms;
mod changes;
mod file;
mod ics;
mod import;
mod libical;
mod next;
mod occurrences;
mod rule;
mod system;
mod time;
mod valarms;

use glib::{DateTime, TimeZone};
use koema_shell::events::{
    store::{Occurrence, Store},
    time::{Civil, Date},
};

/// A zone of the system's tzdata; the test says so when the machine lacks it.
pub fn zone(name: &str) -> TimeZone {
    let zone = TimeZone::new(Some(name));
    assert_eq!(zone.identifier(), name, "the system's tzdata has no {name}");
    zone
}

pub fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).expect("a real day")
}

pub fn civil(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Civil {
    Civil::new(date(year, month, day), hour, minute, 0).expect("a real time")
}

/// The instant of a UTC reading, from GLib: an oracle that is not the code under test.
pub fn utc(year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32) -> i64 {
    DateTime::from_utc(year, month, day, hour, minute, f64::from(second))
        .expect("a real instant")
        .to_unix()
}

/// `now` for the questions that take it: a reading of `zone`.
pub fn now_in(
    zone: &TimeZone,
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
) -> DateTime {
    DateTime::new(zone, year, month, day, hour, minute, f64::from(second)).expect("a real instant")
}

/// The calendar of an iCalendar text written in a test, `\n` ends of line as for any file.
pub fn store(text: &str) -> Store {
    Store::parse(text.as_bytes()).unwrap_or_else(|error| panic!("{error}\n{text}"))
}

/// A calendar with one `VEVENT` made of `lines` (the fixed ones of a calendar around it).
pub fn one(lines: &str) -> Store {
    store(&format!(
        "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Test//EN\nBEGIN:VEVENT\nUID:test-1\nDTSTAMP:20261201T000000Z\n{lines}\nEND:VEVENT\nEND:VCALENDAR\n"
    ))
}

/// A calendar with an event for each text in `events`, UIDs `test-1`, `test-2` and on.
pub fn many(events: &[&str]) -> Store {
    let mut text = String::from("BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Test//EN\n");
    for (number, lines) in events.iter().enumerate() {
        text.push_str(&format!(
            "BEGIN:VEVENT\nUID:test-{}\nDTSTAMP:20261201T000000Z\n{lines}\nEND:VEVENT\n",
            number + 1
        ));
    }
    text.push_str("END:VCALENDAR\n");
    store(&text)
}

/// "2026-12-14 15:00" style names of the start of each occurrence, on the machine's clock.
pub fn starts(occurrences: &[Occurrence]) -> Vec<String> {
    occurrences
        .iter()
        .map(|occurrence| {
            let start = occurrence.start;
            if occurrence.all_day {
                format!(
                    "{:04}-{:02}-{:02}",
                    start.date.year, start.date.month, start.date.day
                )
            } else {
                format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}",
                    start.date.year, start.date.month, start.date.day, start.hour, start.minute
                )
            }
        })
        .collect()
}

/// The occurrences of a calendar between two days of the machine's clock (the first included,
/// the last not).
pub fn between(store: &Store, zone: &TimeZone, from: Date, to: Date) -> Vec<Occurrence> {
    let zones = koema_shell::events::time::Zones::new(zone);
    store.occurrences(zones.day_start(from), zones.day_start(to), zone)
}
