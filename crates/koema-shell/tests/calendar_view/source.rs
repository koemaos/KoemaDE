//! The source the Painel, the Widget and the clock share: the next event, who is told, and the
//! alarm that wakes it at the right instant.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use glib::{DateTime, MainContext};
use koema_config::shell::Clock;
use koema_shell::{
    calendar::{
        form::{Choice, Draft, create},
        source::{Now, Source, day_of},
    },
    events::time::Civil,
};

use crate::{at, date, folder, in_a_loop, sao_paulo};

fn until(context: &MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        context.iteration(false);
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A clock the test moves by hand.
fn by_hand(start: DateTime) -> (Now, Rc<RefCell<DateTime>>) {
    let time = Rc::new(RefCell::new(start));
    let read = time.clone();
    (Now::by_hand(move || read.borrow().clone()), time)
}

fn event(source: &Source, title: &str, start: Civil, end: Civil, now: &DateTime) {
    let mut draft = Draft::fresh(start.date, start);
    (draft.title, draft.start, draft.end, draft.repeat) = (title.into(), start, end, Choice::Never);
    create(source.calendar(), &draft, now).unwrap();
}

fn civil(day: u8, hour: u8, minute: u8) -> Civil {
    Civil::new(date(2026, 12, day), hour, minute, 0).unwrap()
}

/// A counter of how many times a listener was called, and the listener.
fn counted() -> (Rc<Cell<u32>>, impl Fn() -> bool + 'static) {
    let calls = Rc::new(Cell::new(0));
    let heard = calls.clone();
    (calls, move || {
        heard.set(heard.get() + 1);
        true
    })
}

#[test]
fn the_next_event_follows_the_calendar_and_the_listeners_are_told_of_each_change() {
    in_a_loop(|context| {
        let (now, _) = by_hand(at(&sao_paulo(), 2026, 12, 13, 10, 0));
        let source = Source::start(folder("source-follows").join("calendar.ics"), now, || {
            Clock::Hours24
        });
        assert_eq!(source.upcoming(), None);
        let (told, listener) = counted();
        source.listen(listener);
        event(
            &source,
            "Dentista",
            civil(13, 15, 0),
            civil(13, 16, 0),
            &source.now(),
        );
        until(context, "the listener", || told.get() >= 1);
        assert_eq!(source.upcoming().unwrap().text, "Dentista às 15:00");
        assert_eq!(source.upcoming().unwrap().day, date(2026, 12, 13));
    });
}

#[test]
fn the_text_changes_at_the_instant_it_should_by_the_clock_it_is_given() {
    in_a_loop(|_| {
        let zone = sao_paulo();
        let (now, time) = by_hand(at(&zone, 2026, 12, 13, 10, 0));
        let source = Source::start(folder("source-instant").join("calendar.ics"), now, || {
            Clock::Hours24
        });
        event(
            &source,
            "Reunião",
            civil(13, 15, 0),
            civil(13, 16, 0),
            &source.now(),
        );
        let (told, listener) = counted();
        source.listen(listener);
        let said = || source.upcoming().map(|upcoming| upcoming.text);
        assert_eq!(said().as_deref(), Some("Reunião às 15:00"));
        // nothing changes while the text is the same: a minute passing tells nobody
        *time.borrow_mut() = at(&zone, 2026, 12, 13, 13, 59);
        source.tick();
        assert_eq!(said().as_deref(), Some("Reunião às 15:00"));
        assert_eq!(told.get(), 0);
        // the hour before, to the second: it counts the minutes
        *time.borrow_mut() = at(&zone, 2026, 12, 13, 14, 0);
        source.tick();
        assert_eq!(said().as_deref(), Some("Reunião em 60 min"));
        assert_eq!(told.get(), 1);
        *time.borrow_mut() = at(&zone, 2026, 12, 13, 14, 59);
        source.tick();
        assert_eq!(said().as_deref(), Some("Reunião em 1 min"));
        *time.borrow_mut() = at(&zone, 2026, 12, 13, 15, 0);
        source.tick();
        assert_eq!(said().as_deref(), Some("Reunião agora"));
        // when it has ended there is nothing to show
        *time.borrow_mut() = at(&zone, 2026, 12, 13, 16, 0);
        source.tick();
        assert_eq!(said(), None);
        assert_eq!(told.get(), 4);
    });
}

#[test]
fn an_event_shows_from_a_day_before_and_the_source_is_told_when_it_does() {
    in_a_loop(|_| {
        let zone = sao_paulo();
        let (now, time) = by_hand(at(&zone, 2026, 12, 13, 10, 0));
        let source = Source::start(folder("source-horizon").join("calendar.ics"), now, || {
            Clock::Hours24
        });
        event(
            &source,
            "Dentista",
            civil(14, 15, 0),
            civil(14, 16, 0),
            &source.now(),
        );
        let (told, listener) = counted();
        source.listen(listener);
        assert_eq!(source.upcoming(), None, "29 hours away");
        *time.borrow_mut() = at(&zone, 2026, 12, 13, 15, 1);
        source.tick();
        assert_eq!(source.upcoming().unwrap().text, "Dentista amanhã às 15:00");
        assert_eq!(told.get(), 1);
    });
}

#[test]
fn a_new_day_is_told_though_the_next_event_is_the_same() {
    in_a_loop(|_| {
        let zone = sao_paulo();
        let (now, time) = by_hand(at(&zone, 2026, 12, 13, 23, 59));
        let source = Source::start(folder("source-midnight").join("calendar.ics"), now, || {
            Clock::Hours24
        });
        let (told, listener) = counted();
        source.listen(listener);
        assert_eq!(day_of(&source.now()), date(2026, 12, 13));
        *time.borrow_mut() = at(&zone, 2026, 12, 14, 0, 0);
        source.tick();
        assert_eq!(told.get(), 1, "the Painel's today moved");
        source.tick();
        assert_eq!(told.get(), 1, "and only once");
    });
}

#[test]
fn a_listener_that_says_it_is_gone_is_not_called_again() {
    in_a_loop(|_| {
        let zone = sao_paulo();
        let (now, time) = by_hand(at(&zone, 2026, 12, 13, 10, 0));
        let source = Source::start(folder("source-gone").join("calendar.ics"), now, || Clock::Hours24);
        let calls = Rc::new(Cell::new(0));
        let heard = calls.clone();
        source.listen(move || {
            heard.set(heard.get() + 1);
            false
        });
        for day in [14, 15, 16] {
            *time.borrow_mut() = at(&zone, 2026, 12, day, 10, 0);
            source.tick();
        }
        assert_eq!(calls.get(), 1);
    });
}

#[test]
fn a_clock_moved_to_a_time_reads_that_time_and_goes_on_from_it() {
    let zone = sao_paulo();
    let moved_to = at(&zone, 2030, 1, 2, 3, 4);
    let now = Now::shifted_to(&moved_to);
    let read = now.get();
    assert!((read.to_unix() - moved_to.to_unix()).abs() <= 1, "{read:?}");
    assert!(now.offset().is_some());
    assert!(Now::system().offset().is_none());
    std::thread::sleep(Duration::from_millis(1100));
    assert!(now.get().to_unix() > read.to_unix(), "it ticks");
}
