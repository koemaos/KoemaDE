//! What the Painel do calendário decides, with no window: the month, the list of a day, the
//! form of an event, the next event and the source the three places share. The time, the zone and
//! the calendar file are the test's (a folder of its own per test). The Rust test program never
//! sets the locale, so the names of months and days are GLib's in the C locale, and no translation
//! is installed, so the texts are the pt-BR ones.

#![allow(deprecated)]

mod agenda;
mod cost;
mod fields;
mod form;
mod month;
mod reminders;
mod source;
mod upcoming;
mod words;

use std::path::PathBuf;

use glib::{DateTime, MainContext, TimeZone};
use koema_shell::events::{store::Store, time::Date};

pub fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).expect("a real day")
}

/// A zone of the system's tzdata.
pub fn zone(name: &str) -> TimeZone {
    let zone = TimeZone::new(Some(name));
    assert_eq!(zone.identifier(), name, "the system's tzdata has no {name}");
    zone
}

pub fn sao_paulo() -> TimeZone {
    zone("America/Sao_Paulo")
}

/// A reading of `zone`, as the clock of the machine would have it.
pub fn at(zone: &TimeZone, year: i32, month: i32, day: i32, hour: i32, minute: i32) -> DateTime {
    DateTime::new(zone, year, month, day, hour, minute, 0.0).expect("a real instant")
}

/// The calendar of the events written in a test, `\n` ends of line as for any file.
pub fn store(events: &[&str]) -> Store {
    Store::parse(file(events).as_bytes()).expect("a calendar")
}

/// The text of a calendar file with an event for each of `events` (its lines), UIDs `test-1` up.
pub fn file(events: &[&str]) -> String {
    let mut text = String::from("BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Test//EN\n");
    for (number, lines) in events.iter().enumerate() {
        text.push_str(&format!(
            "BEGIN:VEVENT\nUID:test-{}\nDTSTAMP:20261201T000000Z\n{lines}\nEND:VEVENT\n",
            number + 1
        ));
    }
    text.push_str("END:VCALENDAR\n");
    text
}

/// A folder of the test's own, empty.
pub fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("calendar-view-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `test` with a main context of its own as the thread's, where the monitor and the timers
/// of the calendar are. One test at a time: the alarm of the calendar attaches to GLib's default
/// context, which only one thread may hold at a time, and the tests run on several.
pub fn in_a_loop(test: impl FnOnce(&MainContext)) {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let context = MainContext::new();
    context
        .with_thread_default(|| test(&context))
        .expect("the context is ours");
}
