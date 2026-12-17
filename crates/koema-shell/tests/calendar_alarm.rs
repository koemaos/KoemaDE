//! The alarm of the calendar's source, on the system's clock and the default main context, as
//! [`boottime`'s tests](boottime.rs) run theirs: alone in its own program, so no other test's
//! source answers on the same context.

#![allow(deprecated)]

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use glib::DateTime;
use koema_config::shell::Clock;
use koema_shell::{
    calendar::source::{Now, Source},
    events::{
        event::Event,
        time::{Civil, Date, When, Zone},
    },
};

fn reading(unix: i64) -> When {
    let at = DateTime::from_unix_utc(unix).unwrap();
    When::Time(
        Civil::new(
            Date::new(at.year(), at.month() as u8, at.day_of_month() as u8).unwrap(),
            at.hour() as u8,
            at.minute() as u8,
            at.seconds() as u8,
        )
        .unwrap(),
        Zone::Utc,
    )
}

/// An event 62 s from now says "em 2 min", and a second or two later, when the alarm rings the
/// source by itself, "em 1 min": the listener is told with nobody asking.
#[test]
fn the_alarm_wakes_the_source_at_the_next_change_of_the_text() {
    let _turn = alone();
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("calendar-alarm");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = Source::start(dir.join("calendar.ics"), Now::system(), || Clock::Hours24);
    let told = Rc::new(Cell::new(0));
    let heard = told.clone();
    source.listen(move || {
        heard.set(heard.get() + 1);
        true
    });
    let context = glib::MainContext::default();

    let now = DateTime::now_utc().unwrap().to_unix();
    let start = now + 62;
    let event = Event::new("Reunião", reading(start), reading(start + 3600), now);
    source.calendar().change(|store| store.add(event)).unwrap();
    let said = || source.upcoming().map(|upcoming| upcoming.text);
    assert_eq!(said().as_deref(), Some("Reunião em 2 min"));
    let before = told.get();
    // the changes the calendar's own change told of have run by now; what comes next is the alarm's
    let deadline = Instant::now() + Duration::from_secs(10);
    while said().as_deref() != Some("Reunião em 1 min") {
        context.iteration(false);
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the alarm to change the text"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        told.get() > before,
        "the listener is told when the alarm changes the text"
    );
}

/// The boot-clock alarms this program holds that are set, as the seconds each has left, from the
/// kernel's own account of the descriptors (`/proc/self/fdinfo`): an alarm that is not set has
/// none left.
fn armed() -> Vec<u64> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc/self/fdinfo").unwrap().flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let field = |name: &str| {
            text.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.trim() == name).then(|| value.trim().to_owned())
            })
        };
        // CLOCK_BOOTTIME is 7
        if field("clockid").as_deref() != Some("7") {
            continue;
        }
        let value = field("it_value").unwrap_or_default();
        let numbers: Vec<u64> = value
            .trim_matches(|c| c == '(' || c == ')')
            .split(',')
            .filter_map(|number| number.trim().parse().ok())
            .collect();
        if numbers.iter().any(|number| *number != 0) {
            found.push(numbers[0]);
        }
    }
    found
}

/// The alarm of a source is on this program's one main context: one test at a time.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// With no event and no reminder nothing is armed; with an event whose reminder comes before the
/// text of the next event would first change, one alarm is armed, for the reminder; once the
/// reminder was told and the event is over, none is again. Nothing asks in between.
#[test]
fn the_source_arms_no_alarm_with_nothing_to_wait_for_and_one_for_the_next_reminder() {
    let _turn = alone();
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("calendar-alarm-cost");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let zone = glib::TimeZone::new(Some("America/Sao_Paulo"));
    let at = |day: i32, hour: i32| DateTime::new(&zone, 2026, 12, day, hour, 0, 0.0).unwrap();
    let time = Rc::new(std::cell::RefCell::new(at(10, 9)));
    let read = time.clone();
    let source = Source::start(
        dir.join("calendar.ics"),
        Now::by_hand(move || read.borrow().clone()),
        || Clock::Hours24,
    );
    let told = Rc::new(Cell::new(0));
    let heard = told.clone();
    source.remind(None, move |_, done| {
        heard.set(heard.get() + 1);
        done(true);
    });
    assert_eq!(
        armed(),
        Vec::<u64>::new(),
        "nothing in the calendar, nothing armed"
    );

    // an event on the 13th at 15:00 with a reminder 70 hours before it: the 10th at
    // 17:00, eight hours from now, before the turn of the day that the next event is looked at
    // again on, and before the day the text of the next event would first show it
    let named = |day: u8, hour: u8| {
        When::Time(
            Civil::new(Date::new(2026, 12, day).unwrap(), hour, 0, 0).unwrap(),
            Zone::Named("America/Sao_Paulo".into()),
        )
    };
    let mut event = Event::new("Voo", named(13, 15), named(13, 16), 0);
    event.set_reminder(Some(252_000));
    source.calendar().change(|store| store.add(event)).unwrap();
    let left = armed();
    assert_eq!(left.len(), 1, "one alarm: {left:?}");
    let expected = 8 * 3600; // from the 10th at 9:00 to 17:00
    assert!(
        left[0].abs_diff(expected) <= 5,
        "armed for the reminder, {} s from now and not {expected}",
        left[0]
    );

    // the reminder comes and is told of; the text of the event is what the alarm is for now
    *time.borrow_mut() = at(10, 17);
    source.tick();
    assert_eq!(told.get(), 1);
    assert_eq!(armed().len(), 1);
    // the event is over: nothing to wait for
    *time.borrow_mut() = at(13, 17);
    source.tick();
    assert_eq!(told.get(), 1, "once");
    assert_eq!(armed(), Vec::<u64>::new());
}

/// The alarm rings a reminder by itself: an event three seconds from now with a reminder at its
/// start, on the system's own clock, and nobody asks. The reminder is told of once.
#[test]
fn the_alarm_tells_of_a_reminder_by_itself_when_it_comes_due_and_only_once() {
    let _turn = alone();
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("calendar-alarm-reminder");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = Source::start(dir.join("calendar.ics"), Now::system(), || Clock::Hours24);
    let told = Rc::new(Cell::new(0));
    let heard = told.clone();
    source.remind(None, move |notice, done| {
        assert_eq!(notice.title, "Chamada");
        heard.set(heard.get() + 1);
        done(true);
    });
    let now = DateTime::now_utc().unwrap().to_unix();
    let mut event = Event::new("Chamada", reading(now + 3), reading(now + 3600), now);
    event.set_reminder(Some(0));
    source.calendar().change(|store| store.add(event)).unwrap();
    assert_eq!(told.get(), 0, "three seconds ahead");
    let context = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(12);
    while told.get() == 0 {
        context.iteration(false);
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the alarm to ring the reminder"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let rang = Instant::now();
    while rang.elapsed() < Duration::from_millis(1500) {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(told.get(), 1, "once");
}
