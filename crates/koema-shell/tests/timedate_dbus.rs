//! The clock's D-Bus source, against a fake `timedated` on a private D-Bus bus that each test
//! starts and stops (`private_bus`, `private_timedate`). Nothing here reads
//! `DBUS_SYSTEM_BUS_ADDRESS`: the time and the zone of whoever runs the tests are never asked
//! anything, and never changed.

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;
#[allow(dead_code)]
mod private_timedate;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::timedate::{Clock, dbus::Source};
use private_bus::Bus;
use private_timedate::{Change, Timedate, ZONES};

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// Runs the main context until `done` holds; fails after a few seconds.
fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A source on `bus`, asked once, and how often it said it changed.
fn source(bus: Option<&Bus>) -> (Source, Rc<Cell<u32>>) {
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let connection = bus.map(Bus::connect);
    let source = Source::start(connection.as_ref(), move |_| count.set(count.get() + 1));
    source.refresh();
    (source, notified)
}

fn clock(timezone: &str, ntp: bool, can_ntp: bool) -> Clock {
    Clock {
        timezone: timezone.to_owned(),
        ntp,
        can_ntp,
        local_rtc: false,
    }
}

#[test]
fn the_clock_and_the_zones_are_read_and_its_changes_are_followed() {
    in_own_context(|context| {
        let bus = Bus::start("timedate-read");
        let timedate = Timedate::start(&bus.address, "America/Recife", true, true);
        let (source, notified) = source(Some(&bus));
        assert!(!source.ready(), "nothing until the service answers");
        until(context, "the clock", || source.clock().is_some());
        assert!(source.ready());
        assert_eq!(source.clock(), Some(clock("America/Recife", true, true)));
        until(context, "the zones", || !source.zones().is_empty());
        assert_eq!(source.zones(), ZONES);
        // another program moves the zone and switches the automatic time off
        timedate.move_elsewhere("Asia/Tokyo");
        timedate.switch_elsewhere(false);
        until(context, "the new clock", || {
            source.clock() == Some(clock("Asia/Tokyo", false, true))
        });
        assert!(notified.get() >= 2);
        assert_eq!(source.error(), None);
    });
}

#[test]
fn a_change_reaches_the_service_allowing_the_password_prompt() {
    in_own_context(|context| {
        let bus = Bus::start("timedate-change");
        let timedate = Timedate::start(&bus.address, "UTC", true, true);
        let (source, _) = source(Some(&bus));
        until(context, "the clock", || source.clock().is_some());
        source.set_ntp(false);
        until(context, "the automatic time off", || {
            source.clock().is_some_and(|clock| !clock.ntp)
        });
        source.set_timezone("America/Sao_Paulo");
        until(context, "the new zone", || {
            source
                .clock()
                .is_some_and(|clock| clock.timezone == "America/Sao_Paulo")
        });
        source.set_time(1_800_000_000_000_000);
        until(context, "the time asked", || {
            timedate.script.lock().unwrap().changes.len() == 3
        });
        let script = timedate.script.lock().unwrap();
        let change = |method: &str, argument: &str| Change {
            method: method.to_owned(),
            argument: argument.to_owned(),
        };
        assert_eq!(
            script.changes,
            [
                change("SetNTP", "false"),
                change("SetTimezone", "America/Sao_Paulo"),
                change("SetTime", "1800000000000000"),
            ]
        );
        assert_eq!(script.interactive, [true, true, true]);
        assert!(!timedate.ntp());
    });
}

#[test]
fn a_refused_change_is_said_and_leaves_the_clock_as_it_was() {
    in_own_context(|context| {
        let bus = Bus::start("timedate-refused");
        let timedate = Timedate::start(&bus.address, "UTC", true, true);
        let (source, _) = source(Some(&bus));
        until(context, "the clock", || source.clock().is_some());
        timedate.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
        source.set_timezone("Asia/Tokyo");
        until(context, "the refusal", || source.error().is_some());
        assert_eq!(
            source.error().as_deref(),
            Some("Não foi possível mudar a data e a hora: o sistema não autorizou.")
        );
        assert_eq!(timedate.timezone(), "UTC");
        assert_eq!(source.clock(), Some(clock("UTC", true, true)));
        // another error is said with the service's words; the next change forgets the old one
        timedate.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.Failed");
        source.set_ntp(false);
        until(context, "the other refusal", || {
            source
                .error()
                .is_some_and(|error| error.contains("refused by the script"))
        });
        timedate.script.lock().unwrap().refused = None;
        source.set_ntp(false);
        until(context, "the error gone", || source.error().is_none());
    });
}

#[test]
fn without_the_service_there_is_no_clock_and_with_no_bus_nothing_is_asked() {
    in_own_context(|context| {
        let bus = Bus::start("timedate-absent");
        let (source, notified) = source(Some(&bus));
        assert!(!source.ready());
        until(context, "the question answered", || source.ready());
        assert_eq!(source.clock(), None);
        assert!(notified.get() >= 1, "the page is told that the service is absent");
        source.set_timezone("Asia/Tokyo");
        assert_eq!(
            source.error(),
            None,
            "nothing is asked of a service that is not there"
        );

        let (source, _) = self::source(None);
        assert!(source.ready(), "no bus: absent at once");
        assert_eq!(source.clock(), None);
    });
}

#[test]
fn the_service_coming_and_going_is_followed() {
    in_own_context(|context| {
        let bus = Bus::start("timedate-comes-and-goes");
        let (source, _) = source(Some(&bus));
        until(context, "absent", || source.ready());
        let timedate = Timedate::start(&bus.address, "UTC", true, true);
        until(context, "the clock", || source.clock().is_some());
        timedate.service.quit();
        until(context, "gone", || source.clock().is_none());
    });
}

#[test]
fn a_zone_longer_than_the_most_is_cut_and_text_from_outside_is_plain() {
    use koema_shell::timedate::{MAX_ZONE, zone_id};
    assert_eq!(
        zone_id(&"a".repeat(MAX_ZONE + 50)).chars().count(),
        MAX_ZONE + 1,
        "cut, with its ellipsis"
    );
    assert!(!zone_id("Asia\nTokyo").contains('\n'));
}
