//! The power menu's D-Bus source, against a fake logind on a private D-Bus bus that each test
//! starts and stops (`private_bus`, `private_logind`). Nothing here reads
//! `DBUS_SYSTEM_BUS_ADDRESS`: the logind of whoever runs the tests is never asked anything.

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_logind;
#[allow(dead_code)]
mod private_objects;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const QUITS: koema_shell::power_menu::Session = koema_shell::power_menu::Session {
    can_quit: true,
    can_lock: false,
};

use koema_shell::power_menu::{Action, Can, dbus::Source};
use private_bus::Bus;
use private_logind::Logind;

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

/// Runs the context for a while, for what must not happen.
fn a_while(context: &glib::MainContext) {
    for _ in 0..20 {
        while context.iteration(false) {}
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

fn acted(logind: &Logind) -> Vec<(String, bool)> {
    logind.acted()
}

#[test]
fn what_is_free_is_asked_of_logind_and_an_action_is_asked_without_interaction() {
    in_own_context(|context| {
        let bus = Bus::start("power-free");
        let logind = Logind::start(&bus.address);
        let (source, notified) = source(Some(&bus));
        assert_eq!(source.service(), None, "nothing until logind answers");
        until(context, "all free", || source.service() == Some([Can::Free; 3]));
        assert_eq!(notified.get(), 1);

        // each action once, never with interaction: logind would refuse before a password
        for (action, method) in [
            (Action::Suspend, "Suspend"),
            (Action::Restart, "Reboot"),
            (Action::PowerOff, "PowerOff"),
        ] {
            let before = acted(&logind).len();
            source.act(action);
            until(context, method, || acted(&logind).len() == before + 1);
            assert_eq!(acted(&logind).last(), Some(&(method.to_owned(), false)));
        }
        // quitting is not logind's, and the same action again at once, as by the second click
        // of a double click, is not asked twice
        source.act(Action::Quit);
        source.act(Action::Lock);
        source.act(Action::PowerOff);
        a_while(context);
        assert_eq!(acted(&logind).len(), 3);
        assert_eq!(source.shown(QUITS).error, None);

        // free a moment ago and refused all the same: the error, in logind's words
        logind.script.lock().unwrap().refused =
            Some("There's already a shutdown or sleep operation in progress");
        source.act(Action::Suspend);
        until(context, "the refusal", || source.shown(QUITS).error.is_some());
        assert_eq!(
            source.shown(QUITS).error.as_deref(),
            Some("There's already a shutdown or sleep operation in progress")
        );
        // asking anew, as when the row is made, takes it away
        source.refresh();
        assert_eq!(source.shown(QUITS).error, None);
    });
}

#[test]
fn what_would_ask_a_password_or_is_not_allowed_is_never_asked_for() {
    in_own_context(|context| {
        let bus = Bus::start("power-not-free");
        let logind = Logind::start(&bus.address);
        {
            let mut script = logind.script.lock().unwrap();
            script.can_suspend = "na";
            script.can_reboot = "challenge";
            script.can_power_off = "inhibited";
        }
        let (source, _) = source(Some(&bus));
        until(context, "none free", || {
            source.service() == Some([Can::No, Can::NeedsPassword, Can::No])
        });
        for action in [Action::Suspend, Action::Restart, Action::PowerOff] {
            source.act(action);
        }
        a_while(context);
        assert_eq!(acted(&logind), vec![], "nothing asked of logind");

        // it changes its mind without a word: seen when asked anew
        logind.script.lock().unwrap().can_reboot = "yes";
        a_while(context);
        assert_eq!(source.service(), Some([Can::No, Can::NeedsPassword, Can::No]));
        source.refresh();
        until(context, "restart free", || {
            source.service() == Some([Can::No, Can::Free, Can::No])
        });
        source.act(Action::Restart);
        until(context, "restarted", || {
            acted(&logind) == vec![("Reboot".to_owned(), false)]
        });
    });
}

#[test]
fn logind_absent_coming_and_going() {
    in_own_context(|context| {
        // no system bus at all
        let (none, _) = source(None);
        none.refresh();
        none.act(Action::PowerOff);
        assert_eq!(none.service(), None);
        assert!(!none.shown(QUITS).available);

        // a bus, and nobody there
        let bus = Bus::start("power-absent");
        let (source, notified) = source(Some(&bus));
        a_while(context);
        assert_eq!(source.service(), None);
        assert_eq!(notified.get(), 0, "absent as it started: nothing to tell");
        source.act(Action::PowerOff);

        // logind comes: followed; and goes: absent again
        let logind = Logind::start(&bus.address);
        until(context, "logind", || source.service() == Some([Can::Free; 3]));
        logind.service.quit();
        until(context, "absent again", || source.service().is_none());
        source.act(Action::PowerOff);
        a_while(context);
        assert_eq!(acted(&logind), vec![]);
        let again = Logind::start(&bus.address);
        until(context, "back", || source.service().is_some());
        source.act(Action::Suspend);
        until(context, "and answering", || {
            acted(&again) == vec![("Suspend".to_owned(), false)]
        });
    });
}
