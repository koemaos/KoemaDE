//! The battery and the power plan's D-Bus source, against a fake UPower and a fake
//! power-profiles-daemon on a private D-Bus bus that each test starts and stops (`private_bus`,
//! `private_power`). Nothing here reads `DBUS_SYSTEM_BUS_ADDRESS`: the services of whoever runs
//! the tests are never asked anything, and the machine's power profile is never changed.

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;
#[allow(dead_code)]
mod private_power;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::power::{Battery, Charge, Plans, Profile, dbus::Source};
use private_bus::Bus;
use private_power::{Daemon, Ppd, Upower};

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

/// A source on `bus`, and how often it said it changed.
fn source(bus: Option<&Bus>) -> (Source, Rc<Cell<u32>>) {
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let connection = bus.map(Bus::connect);
    let source = Source::start(connection.as_ref(), move |_| count.set(count.get() + 1));
    (source, notified)
}

fn charging(percentage: f64) -> private_power::Battery {
    private_power::Battery {
        kind: 2,
        state: 1,
        percentage,
        time_to_empty: 0,
        time_to_full: 4800,
    }
}

fn plans(profiles: &[Profile], active: Profile) -> Plans {
    Plans {
        profiles: profiles.to_vec(),
        active: Some(active),
        degraded: None,
    }
}

const ALL: [Profile; 3] = [Profile::PowerSaver, Profile::Balanced, Profile::Performance];

#[test]
fn the_battery_is_read_and_its_changes_are_followed() {
    in_own_context(|context| {
        let bus = Bus::start("upower-battery");
        let upower = Upower::start(&bus.address, Some(charging(72.6)));
        let (source, notified) = source(Some(&bus));
        assert!(!source.ready(), "nothing until the services answer");
        until(context, "the battery", || source.battery().is_some());
        assert!(source.ready());
        assert_eq!(
            source.battery(),
            Some(Battery {
                percentage: 73,
                charge: Charge::Charging,
                time_to_empty: 0,
                time_to_full: 4800,
            })
        );
        // no daemon on this bus: no plans, said once the services are asked
        assert_eq!(source.plans(), None);

        upower.show(Some(private_power::Battery {
            kind: 2,
            state: 2,
            percentage: 40.0,
            time_to_empty: 11_100,
            time_to_full: 0,
        }));
        until(context, "discharging", || {
            source
                .battery()
                .is_some_and(|battery| battery.charge == Charge::Discharging)
        });
        assert_eq!(source.battery().unwrap().percentage, 40);
        assert_eq!(source.battery().unwrap().time_to_empty, 11_100);

        // a battery that went (the display device says it is not there): the section goes
        let before = notified.get();
        upower.show(None);
        until(context, "no battery", || source.battery().is_none());
        assert!(notified.get() > before);
    });
}

#[test]
fn only_a_battery_is_a_battery() {
    in_own_context(|context| {
        let bus = Bus::start("upower-ups");
        // a UPS is the display device's Type 3: no battery section
        let ups = private_power::Battery {
            kind: 3,
            ..charging(90.0)
        };
        let _upower = Upower::start(&bus.address, Some(ups));
        let (source, _) = source(Some(&bus));
        until(context, "asked", || source.ready());
        assert_eq!(source.battery(), None);
    });
}

#[test]
fn the_plans_are_read_followed_and_changed_with_the_interactive_authorization_allowed() {
    in_own_context(|context| {
        let bus = Bus::start("upower-plans");
        let ppd = Ppd::start(
            &bus.address,
            Daemon::Upower,
            &["power-saver", "balanced"],
            "balanced",
        );
        let (source, _) = source(Some(&bus));
        until(context, "the plans", || source.plans().is_some());
        // only the plans the daemon lists, in the page's order
        assert_eq!(
            source.plans(),
            Some(plans(
                &[Profile::PowerSaver, Profile::Balanced],
                Profile::Balanced
            ))
        );
        assert_eq!(source.battery(), None, "no UPower here: no battery");

        // another program changes the plan, and the daemon reduces the performance
        ppd.set_active("power-saver");
        until(context, "the other program's plan", || {
            source
                .plans()
                .is_some_and(|plans| plans.active == Some(Profile::PowerSaver))
        });
        ppd.set_degraded("high-operating-temperature");
        until(context, "the reason", || {
            source
                .plans()
                .is_some_and(|plans| plans.degraded.as_deref() == Some("high-operating-temperature"))
        });

        // a click: the daemon is asked, allowing the password prompt
        source.set_profile(Profile::Balanced);
        until(context, "balanced", || ppd.active() == "balanced");
        until(context, "balanced shown", || {
            source
                .plans()
                .is_some_and(|plans| plans.active == Some(Profile::Balanced))
        });
        assert_eq!(ppd.asked_interactively(), [true]);
        assert_eq!(source.error(), None);
    });
}

#[test]
fn a_refusal_is_an_error_in_plain_words_and_the_plan_stays() {
    in_own_context(|context| {
        let bus = Bus::start("upower-refused");
        let ppd = Ppd::start(
            &bus.address,
            Daemon::Upower,
            &["power-saver", "balanced", "performance"],
            "balanced",
        );
        let (source, notified) = source(Some(&bus));
        until(context, "the plans", || source.plans().is_some());
        assert_eq!(source.plans().unwrap().profiles, ALL);
        ppd.script.lock().unwrap().refused = true;
        let before = notified.get();
        source.set_profile(Profile::Performance);
        until(context, "the refusal", || source.error().is_some());
        assert!(notified.get() > before);
        assert!(
            source
                .error()
                .unwrap()
                .starts_with("Não foi possível mudar o plano de energia."),
            "{:?}",
            source.error()
        );
        assert_eq!(ppd.active(), "balanced");
        assert_eq!(source.plans().unwrap().active, Some(Profile::Balanced));
        assert_eq!(ppd.asked_interactively(), [true]);

        // the next asking takes the error away, and works once the daemon lets it
        ppd.script.lock().unwrap().refused = false;
        source.set_profile(Profile::Performance);
        until(context, "performance", || ppd.active() == "performance");
        until(context, "no error", || source.error().is_none());
    });
}

#[test]
fn the_older_net_hadess_daemon_alone_is_used() {
    in_own_context(|context| {
        let bus = Bus::start("upower-hadess");
        let ppd = Ppd::start(
            &bus.address,
            Daemon::Hadess,
            &["balanced", "performance"],
            "balanced",
        );
        let (source, _) = source(Some(&bus));
        until(context, "the plans", || source.plans().is_some());
        assert_eq!(
            source.plans(),
            Some(plans(
                &[Profile::Balanced, Profile::Performance],
                Profile::Balanced
            ))
        );
        source.set_profile(Profile::Performance);
        until(context, "performance", || ppd.active() == "performance");
        assert_eq!(ppd.asked_interactively(), [true]);
    });
}

#[test]
fn absent_services_are_no_battery_and_no_plans_and_their_coming_and_going_is_followed() {
    in_own_context(|context| {
        let bus = Bus::start("upower-absent");
        let (source, notified) = source(Some(&bus));
        until(context, "asked", || source.ready());
        assert_eq!((source.battery(), source.plans()), (None, None));
        assert_eq!(notified.get(), 1, "the first answer, absent, is a change once");
        // the daemon comes
        let ppd = Ppd::start(&bus.address, Daemon::Upower, &["balanced"], "balanced");
        until(context, "the daemon coming", || source.plans().is_some());
        // and goes: the plan card is dimmed again
        ppd.service.quit();
        until(context, "the daemon going", || source.plans().is_none());
        drop(ppd);
    });
}

#[test]
fn without_a_bus_there_is_nothing_to_follow() {
    in_own_context(|_| {
        let (source, notified) = source(None);
        assert!(source.ready());
        source.set_profile(Profile::Balanced);
        source.refresh();
        assert_eq!(
            (source.battery(), source.plans(), source.error()),
            (None, None, None)
        );
        assert_eq!(notified.get(), 0);
    });
}
