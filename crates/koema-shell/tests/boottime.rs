//! The clock that goes on while the machine sleeps, and an alarm on it: what the timer's
//! deadlines are set to. The alarm is a file descriptor GLib watches, on the default main context,
//! which one thread can run at a time: the tests take turns.

use std::{
    cell::Cell,
    rc::Rc,
    sync::Mutex,
    time::{Duration, Instant},
};

use koema_shell::boottime::{Alarm, now};

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const MS: Duration = Duration::from_millis(1);

/// An alarm and how many times it rang.
fn alarm() -> (Alarm, Rc<Cell<u32>>) {
    let rang = Rc::new(Cell::new(0));
    let counted = rang.clone();
    (Alarm::new(move || counted.set(counted.get() + 1)), rang)
}

/// Runs the default main context for `time`, for what must not happen.
fn a_while(time: Duration) {
    let context = glib::MainContext::default();
    let end = Instant::now() + time;
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(MS);
    }
}

/// Runs it until `done` holds; fails after a few seconds.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let context = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        context.iteration(false);
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(MS);
    }
}

#[test]
fn the_clock_never_goes_back_and_is_not_the_one_that_stops_in_sleep() {
    let first = now();
    std::thread::sleep(5 * MS);
    let second = now();
    assert!(second >= first + 5 * MS, "{first:?} then {second:?}");
    // the monotonic clock stops while the machine sleeps, this one does not: never behind it
    let monotonic = Duration::from_micros(glib::monotonic_time() as u64);
    assert!(now() >= monotonic);
}

#[test]
fn the_alarm_rings_once_at_its_instant_and_not_before() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (alarm, rang) = alarm();
    let at = now() + 60 * MS;
    alarm.set(Some(at));
    a_while(20 * MS);
    assert_eq!(rang.get(), 0, "not before");
    until("the alarm", || rang.get() == 1);
    assert!(now() >= at, "rang before its instant");
    a_while(30 * MS);
    assert_eq!(rang.get(), 1, "once");
}

#[test]
fn an_instant_that_has_passed_rings_at_once() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (alarm, rang) = alarm();
    alarm.set(Some(Duration::ZERO));
    until("the alarm", || rang.get() == 1);
    alarm.set(Some(now().saturating_sub(Duration::from_secs(600))));
    until("the alarm again", || rang.get() == 2);
}

#[test]
fn setting_it_again_replaces_the_instant_and_none_turns_it_off() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (alarm, rang) = alarm();
    // later, then sooner: the sooner is the one that rings, and the later does not ring after it
    alarm.set(Some(now() + Duration::from_secs(3600)));
    alarm.set(Some(now() + 30 * MS));
    until("the sooner", || rang.get() == 1);
    a_while(30 * MS);
    assert_eq!(rang.get(), 1);
    // turned off before it rings
    alarm.set(Some(now() + 40 * MS));
    alarm.set(None);
    a_while(100 * MS);
    assert_eq!(rang.get(), 1);
}

#[test]
fn an_alarm_that_goes_away_does_not_ring() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (alarm, rang) = alarm();
    alarm.set(Some(now() + 30 * MS));
    drop(alarm);
    a_while(100 * MS);
    assert_eq!(rang.get(), 0);
}

#[test]
fn a_test_moves_the_clock_with_the_milliseconds_of_a_file() {
    use koema_shell::boottime::read_skew;
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("boottime-skew");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("skew");
    let _ = std::fs::remove_file(&file);
    assert_eq!(read_skew(&file), Duration::ZERO, "no file, no skew");
    std::fs::write(&file, "300000\n").unwrap();
    assert_eq!(read_skew(&file), Duration::from_secs(300));
    std::fs::write(&file, "1500").unwrap();
    assert_eq!(read_skew(&file), Duration::from_millis(1500));
    for not_a_time in ["", "soon", "-5", "1.5"] {
        std::fs::write(&file, not_a_time).unwrap();
        assert_eq!(read_skew(&file), Duration::ZERO, "{not_a_time:?}");
    }
}
