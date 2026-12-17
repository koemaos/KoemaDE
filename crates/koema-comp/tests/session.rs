//! The idle times are Koema Comp's own, and logind is its to hear: the lock of
//! the session, the sleep and the inhibitor that holds it back until the lock screen is drawn.
//! logind is a fake on a private bus (the Koema Shell's), and the lock screen is the tests' own
//! client: what asks for the lock here is counted, as the starting of the real lock screen is
//! proved against `fake_lock` in the tests of `koema-lock`.

mod common;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_logind/mod.rs"]
mod private_logind;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use common::{input::User, *};
use glib::variant::ToVariant;
use koema_comp::render::BackgroundEffects;
use private_bus::Bus;
use private_logind::Logind;
use smithay::reexports::calloop::EventLoop;
use wayland_client::delegate_noop;
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};

delegate_noop!(Events: ZwpIdleInhibitManagerV1);
delegate_noop!(Events: ZwpIdleInhibitorV1);

const WHY: &str = "Lock the session before the computer sleeps";

struct Session {
    koema_comp: Headless,
    event_loop: EventLoop<'static, koema_comp::State>,
    logind: Logind,
    /// How many times the lock screen was asked for.
    asked: Rc<Cell<u32>>,
    bus: Option<Bus>,
}

impl Session {
    /// Koema Comp with its loop, on the battery, listening to a fake logind, with a counter where
    /// the lock screen would be started.
    fn new(name: &str) -> Self {
        Self::on(Bus::start(&format!("session-{name}")))
    }

    fn on(bus: Bus) -> Self {
        let logind = Logind::start(&bus.address);
        let event_loop = EventLoop::<koema_comp::State>::try_new().unwrap();
        let mut koema_comp = Headless::new();
        koema_comp.state.set_loop_handle(event_loop.handle());
        koema_comp.state.set_mains_check(|| false);
        let asked = Rc::new(Cell::new(0));
        let counted = asked.clone();
        koema_comp
            .state
            .set_lock_request(Some(Box::new(move || counted.set(counted.get() + 1))));
        koema_comp.state.start_logind(Some(bus.address.clone()));
        koema_comp.state.start_screensaver(Some(bus.address.clone()));
        Self {
            koema_comp,
            event_loop,
            logind,
            asked,
            bus: Some(bus),
        }
    }

    fn pump(&mut self, millis: u64) {
        self.event_loop
            .dispatch(Some(Duration::from_millis(millis)), &mut self.koema_comp.state)
            .unwrap();
        self.koema_comp.dispatch();
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let waiting = Instant::now();
        while !done(self) {
            assert!(waiting.elapsed() < Duration::from_secs(10), "{what}");
            self.pump(10);
        }
    }

    /// Time passes for a moment, and nothing is expected to happen.
    fn quietly(&mut self) {
        for _ in 0..20 {
            self.pump(10);
        }
    }

    /// A program on the bus.
    fn app(&self) -> gio::DBusConnection {
        gio::DBusConnection::for_address_sync(
            &self.bus.as_ref().unwrap().address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            gio::Cancellable::NONE,
        )
        .unwrap()
    }

    /// The reply of `org.freedesktop.ScreenSaver` to `method`, once the name is there; then the
    /// loop runs once, as it does when a client is heard.
    fn call(
        &mut self,
        app: &gio::DBusConnection,
        path: &str,
        method: &str,
        args: glib::Variant,
    ) -> Result<glib::Variant, glib::Error> {
        let waiting = Instant::now();
        let reply = loop {
            let reply = app.call_sync(
                Some("org.freedesktop.ScreenSaver"),
                path,
                "org.freedesktop.ScreenSaver",
                method,
                Some(&args),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                gio::Cancellable::NONE,
            );
            // the thread of Koema Comp may not own the name yet
            let early = reply.as_ref().is_err_and(|error| {
                error.message().contains("ServiceUnknown") || error.message().contains("not provided")
            });
            if !early || waiting.elapsed() > Duration::from_secs(10) {
                break reply;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        self.pump(20);
        reply
    }

    fn inhibit(&mut self, app: &gio::DBusConnection, path: &str, who: &str) -> u32 {
        let reply = self.call(app, path, "Inhibit", (who, "playing a video").to_variant());
        reply.unwrap().child_value(0).get::<u32>().unwrap()
    }

    /// Whether the lock time ran out `seconds` from now with no one at the computer.
    fn locks_after(&mut self, seconds: u64) -> bool {
        let before = self.asked.get();
        self.koema_comp.state.tick_session(after(seconds));
        self.asked.get() > before
    }

    fn held(&self) -> usize {
        self.logind.inhibitors_held()
    }

    /// The lock screen: shown on the monitor, and the monitor drawn.
    fn lock_screen_drawn(&mut self) -> common::lock::LockScreen {
        let screen = self.koema_comp.lock_session();
        render(
            &mut self.koema_comp,
            &mut BackgroundEffects::default(),
            &mut software_renderer(),
        );
        screen
    }
}

fn after(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds)
}

#[test]
fn after_the_lock_time_the_session_locks_and_the_screen_goes_off_and_activity_starts_the_count_again() {
    let mut s = Session::new("idle");
    // 300 s by default
    s.koema_comp.state.tick_session(after(290));
    assert_eq!(s.asked.get(), 0);
    assert!(!s.koema_comp.state.monitors_off());
    s.koema_comp.state.tick_session(after(301));
    assert_eq!(s.asked.get(), 1);
    assert!(s.koema_comp.state.monitors_off());
    s.koema_comp.state.tick_session(after(310));
    assert_eq!(s.asked.get(), 1, "once for the time that ran out");

    // the first touch turns the screen on, and counts from there
    s.koema_comp.user(User::KeyDown);
    s.koema_comp.dispatch();
    assert!(!s.koema_comp.state.monitors_off());
    s.koema_comp.state.tick_session(after(200));
    assert_eq!(s.asked.get(), 1);
    s.koema_comp.state.tick_session(after(301));
    assert_eq!(s.asked.get(), 2);
    assert!(s.koema_comp.state.monitors_off());
}

#[test]
fn the_suspend_time_suspends_on_battery_only_and_never_on_mains() {
    let mut s = Session::new("suspend");
    s.until("logind", |s| s.held() == 1);
    s.koema_comp.state.tick_session(after(890));
    s.quietly();
    assert_eq!(s.logind.acted(), []);
    s.koema_comp.state.tick_session(after(901));
    s.until("the suspend asked of logind", |s| !s.logind.acted().is_empty());
    assert_eq!(s.logind.acted(), [("Suspend".to_owned(), false)]);

    let mut mains = Session::new("suspend-mains");
    mains.until("logind", |s| s.held() == 1);
    mains.koema_comp.state.set_mains_check(|| true);
    mains.koema_comp.state.tick_session(after(901));
    mains.quietly();
    assert_eq!(
        mains.logind.acted(),
        [],
        "on mains the computer never suspends by itself"
    );
    assert_eq!(mains.asked.get(), 1, "but it locks");
}

#[test]
fn a_times_of_zero_is_never() {
    let mut s = Session::new("never");
    s.koema_comp.configure(
        "idle-never",
        "[idle]\nlock_after = 0\nsuspend_on_battery_after = 0\n",
    );
    s.koema_comp.state.tick_session(after(100_000));
    s.quietly();
    assert_eq!(s.asked.get(), 0);
    assert!(!s.koema_comp.state.monitors_off());
    assert_eq!(s.logind.acted(), []);
}

#[test]
fn without_a_lock_screen_to_start_the_screen_neither_goes_dark_nor_suspends() {
    let mut s = Session::new("no-locker");
    s.koema_comp.state.set_lock_request(None);
    assert!(!s.koema_comp.state.can_lock());
    s.koema_comp.state.tick_session(after(100_000));
    s.quietly();
    assert!(!s.koema_comp.state.monitors_off());
    assert_eq!(s.logind.acted(), []);
}

#[test]
fn an_app_holding_the_screen_on_holds_the_times_and_they_run_again_when_it_lets_go() {
    let mut s = Session::new("inhibit");
    let mut app = s.koema_comp.open_app(400, 300);
    let manager: ZwpIdleInhibitManagerV1 = app.client.bind(1);
    let inhibitor = manager.create_inhibitor(&app.surface, &app.client.qh, ());
    s.koema_comp.roundtrip(&mut app.client);
    s.koema_comp.state.tick_session(after(1000));
    s.koema_comp.state.tick_session(after(2000));
    assert_eq!(s.asked.get(), 0, "held");
    assert!(!s.koema_comp.state.monitors_off());

    inhibitor.destroy();
    s.koema_comp.roundtrip(&mut app.client);
    s.koema_comp.state.tick_session(after(2200));
    assert_eq!(s.asked.get(), 0, "from the last time it held");
    s.koema_comp.state.tick_session(after(2400));
    assert_eq!(s.asked.get(), 1);
    assert!(s.koema_comp.state.monitors_off());
}

#[test]
fn logind_asking_for_the_lock_of_the_session_asks_for_the_lock_screen() {
    let mut s = Session::new("lock-signal");
    s.until("logind", |s| s.held() == 1);
    s.logind.lock_session();
    s.until("the lock asked", |s| s.asked.get() == 1);
}

#[test]
fn a_sleep_is_held_until_the_lock_screen_is_drawn_and_held_again_at_the_wake() {
    let mut s = Session::new("sleep");
    s.until("the inhibitor", |s| s.held() == 1);
    assert_eq!(s.logind.inhibitions(), [["sleep", "Koema Comp", WHY, "delay"]]);

    s.logind.prepare_for_sleep(true);
    s.until("the lock asked", |s| s.asked.get() == 1);
    s.quietly();
    assert_eq!(s.held(), 1, "no lock screen yet");

    // the lock screen is up, and drawn
    let _screen = s.lock_screen_drawn();
    s.until("the inhibitor released", |s| s.held() == 0);

    s.logind.prepare_for_sleep(false);
    s.until("the inhibitor taken again", |s| s.held() == 1);
    assert_eq!(s.logind.inhibitions().len(), 2);
}

/// The leitor de tela of a session, running, for the nudge of the lock screen (`sleep` plays it).
fn with_a_reader(s: &mut Session, name: &str) {
    use koema_comp::{screen_reader::ScreenReader, shell::RestartPolicy};
    let dir = config_dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    s.koema_comp.state.screen_reader = Some(ScreenReader::new(
        "sleep".into(),
        vec!["30".into()],
        Vec::new(),
        RestartPolicy::default(),
    ));
    s.koema_comp.state.load_config(&dir);
    s.koema_comp.state.poll_screen_reader(Instant::now());
}

fn has_the_keyboard(s: &Session) -> bool {
    s.koema_comp
        .state
        .seat
        .get_keyboard()
        .unwrap()
        .current_focus()
        .is_some()
}

#[test]
fn the_screen_reader_nudge_does_not_wait_out_a_sleep_and_comes_after_the_wake_if_nobody_types() {
    // the lock before the sleep: the nudge's clock stops with the computer and would end as the
    // user wakes it and types, so it is not armed then
    let mut s = Session::new("sleep-nudge");
    with_a_reader(&mut s, "sleep-nudge");
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    s.until("the lock asked", |s| s.asked.get() == 1);
    let _screen = s.lock_screen_drawn();
    s.until("the inhibitor released", |s| s.held() == 0);
    s.koema_comp.state.poll_screen_reader(after(60));
    assert!(has_the_keyboard(&s), "no nudge before the sleep");

    // the wake: the lock screen is announced, after the delay, if no key came first
    s.logind.prepare_for_sleep(false);
    s.until("the inhibitor taken again", |s| s.held() == 1);
    s.koema_comp.state.poll_screen_reader(after(60));
    assert!(!has_the_keyboard(&s), "the nudge after the wake");

    // already locked, the nudge asked for and not yet made when the computer goes to sleep: gone
    let mut s = Session::new("sleep-nudge-pending");
    with_a_reader(&mut s, "sleep-nudge-pending");
    s.until("the inhibitor", |s| s.held() == 1);
    let _screen = s.lock_screen_drawn();
    s.logind.prepare_for_sleep(true);
    s.until("the inhibitor released", |s| s.held() == 0);
    s.koema_comp.state.poll_screen_reader(after(60));
    assert!(has_the_keyboard(&s), "the pending nudge went with the sleep");
}

#[test]
fn a_sleep_does_not_wait_for_a_lock_screen_that_does_not_come_for_long() {
    let mut s = Session::new("sleep-late");
    s.until("the inhibitor", |s| s.held() == 1);
    s.logind.prepare_for_sleep(true);
    s.until("the lock asked", |s| s.asked.get() == 1);
    s.koema_comp
        .state
        .tick_session(Instant::now() + Duration::from_millis(500));
    s.quietly();
    assert_eq!(s.held(), 1, "not yet");
    s.koema_comp.state.tick_session(after(4));
    s.until("the inhibitor released", |s| s.held() == 0);
}

#[test]
fn a_sleep_already_locked_or_with_nothing_to_lock_with_goes_on_at_once() {
    let mut s = Session::new("sleep-locked");
    s.until("the inhibitor", |s| s.held() == 1);
    let _screen = s.lock_screen_drawn();
    s.logind.prepare_for_sleep(true);
    s.until("the inhibitor released", |s| s.held() == 0);
    assert_eq!(s.asked.get(), 0, "nothing to ask: it is locked");

    let mut s = Session::new("sleep-unlockable");
    s.until("the inhibitor", |s| s.held() == 1);
    s.koema_comp.state.set_lock_request(None);
    s.logind.prepare_for_sleep(true);
    s.until("the inhibitor released", |s| s.held() == 0);
}

#[test]
fn logind_is_told_the_session_is_locked_once_the_lock_screen_is_drawn_and_not_after_the_unlock() {
    let mut s = Session::new("hint");
    s.until("the inhibitor", |s| s.held() == 1);
    s.quietly();
    assert!(
        s.logind.locked_hints().is_empty(),
        "nothing is told while unlocked"
    );

    let mut screen = s.lock_screen_drawn();
    s.until("the hint yes", |s| s.logind.locked_hints() == [true]);

    screen.lock.unlock_and_destroy();
    s.koema_comp.roundtrip(&mut screen.client);
    s.until("the hint no", |s| s.logind.locked_hints() == [true, false]);
}

#[test]
fn without_logind_locking_and_unlocking_work_as_before() {
    let mut koema_comp = Headless::new();
    let mut screen = koema_comp.lock_session();
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    assert!(koema_comp.state.is_locked());
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
}

/// A lock screen that cannot check a password locks the session for good (PAM falls back to
/// denying): Koema Comp finds none unless the PAM service file of `koema-lock` exists.
#[test]
fn the_lock_screen_is_found_only_with_its_pam_service_file() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("find-locker");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("koema-comp");
    let locker = dir.join("koema-lock");
    std::fs::write(&locker, "").unwrap();
    let (first, second) = (dir.join("etc-koema-lock"), dir.join("usr-koema-lock"));
    let find = || koema_comp::locker::find_locker(&exe, None, &[&first, &second]);
    assert_eq!(find(), None, "the program is there, the PAM file is not");
    std::fs::write(&second, "").unwrap();
    assert_eq!(find(), Some(locker.clone()), "the second place counts");
    std::fs::remove_file(&locker).unwrap();
    assert_eq!(find(), None, "the PAM file is there, the program is not");
    // in PATH, not beside the executable
    std::fs::write(&locker, "").unwrap();
    let path = Some(dir.clone().into_os_string());
    let elsewhere = dir.join("sub/koema-comp");
    let found = koema_comp::locker::find_locker(&elsewhere, path, &[&first, &second]);
    assert_eq!(found, Some(locker));
}

#[test]
fn an_inhibit_over_dbus_holds_the_times_and_uninhibit_lets_them_run_again_from_zero() {
    let mut s = Session::new("screensaver");
    let app = s.app();
    // each path answers
    let cookie = s.inhibit(&app, "/org/freedesktop/ScreenSaver", "Firefox");
    assert_ne!(cookie, 0);
    assert!(!s.locks_after(1000));
    assert!(!s.locks_after(2000), "held");
    assert!(!s.koema_comp.state.monitors_off());

    s.call(&app, "/ScreenSaver", "UnInhibit", (cookie,).to_variant())
        .unwrap();
    assert!(!s.locks_after(2200), "from the last time it held");
    assert!(s.locks_after(2400));
    assert!(s.koema_comp.state.monitors_off());

    let other = s.inhibit(&app, "/ScreenSaver", "mpv");
    assert_ne!(other, cookie);
}

#[test]
fn a_caller_that_leaves_the_bus_releases_its_inhibition() {
    let mut s = Session::new("screensaver-gone");
    let app = s.app();
    s.inhibit(&app, "/ScreenSaver", "Firefox");
    assert!(!s.locks_after(1000));
    app.close_sync(gio::Cancellable::NONE).unwrap();
    // each try is 400 s after the last: it locks once the bus has told Koema Comp it left
    let locked = (1..200).any(|i| {
        s.pump(10);
        s.locks_after(1000 + 400 * i)
    });
    assert!(locked, "released when the caller left");
}

#[test]
fn two_callers_hold_until_both_let_go_and_a_wrong_cookie_changes_nothing() {
    let mut s = Session::new("screensaver-two");
    let (one, two) = (s.app(), s.app());
    let first = s.inhibit(&one, "/ScreenSaver", "Firefox");
    let second = s.inhibit(&two, "/org/freedesktop/ScreenSaver", "mpv");
    assert_ne!(first, second);

    let wrong = s.call(
        &one,
        "/ScreenSaver",
        "UnInhibit",
        (first + second + 100,).to_variant(),
    );
    assert!(wrong.is_err(), "no such cookie");
    assert!(!s.locks_after(1000));

    s.call(&one, "/ScreenSaver", "UnInhibit", (first,).to_variant())
        .unwrap();
    assert!(!s.locks_after(2000), "the other still holds");
    assert!(
        s.call(&one, "/ScreenSaver", "UnInhibit", (first,).to_variant())
            .is_err(),
        "a cookie is let go once"
    );
    s.call(&two, "/ScreenSaver", "UnInhibit", (second,).to_variant())
        .unwrap();
    assert!(!s.locks_after(2100));
    assert!(s.locks_after(2400));
}

#[test]
fn what_holds_the_times_does_not_stop_the_lock_by_request() {
    let mut s = Session::new("screensaver-lock");
    let app = s.app();
    s.inhibit(&app, "/ScreenSaver", "Firefox");
    s.until("logind", |s| s.held() == 1);
    s.logind.lock_session();
    s.until("the lock asked", |s| s.asked.get() == 1);
}

/// The session bus going away (a logout under way, a bus restarted) is not Koema Comp's end: GLib
/// then tells the owner of a name that it lost it with no connection at all.
#[test]
fn the_session_bus_going_away_does_not_end_koema_comp() {
    let mut s = Session::new("screensaver-bus-gone");
    let app = s.app();
    // the name is owned: the service answers
    assert_ne!(s.inhibit(&app, "/ScreenSaver", "Firefox"), 0);
    drop(app);
    drop(s.bus.take());
    // nothing to wait for but the end of the test's process, were Koema Comp to abort
    s.pump(500);
    assert!(!s.koema_comp.state.monitors_off());
}

/// The session bus restarted (same address, another daemon): Koema Comp connects again and owns the
/// name again, and what the first bus's clients held is not held any more.
#[test]
fn a_session_bus_that_comes_back_gets_the_name_of_koema_comp_again() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screensaver-bus-back");
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::on(Bus::session(&dir));
    let app = s.app();
    s.inhibit(&app, "/ScreenSaver", "Firefox");
    assert!(!s.locks_after(1000), "held");
    drop(app);
    drop(s.bus.take());
    // the owners are gone with their bus: the screen is not held for ever
    let locked = (1..200).any(|i| {
        s.pump(10);
        s.locks_after(1000 + 400 * i)
    });
    assert!(locked, "released when the bus went away");
    s.koema_comp.user(User::KeyDown);
    s.koema_comp.dispatch();

    s.bus = Some(Bus::session(&dir));
    let app = s.app();
    // `call` waits for the name: Koema Comp must have connected again to the new bus
    let cookie = s.inhibit(&app, "/ScreenSaver", "mpv");
    assert_ne!(cookie, 0);
    assert!(!s.locks_after(5000), "held on the new bus");
    s.call(&app, "/ScreenSaver", "UnInhibit", (cookie,).to_variant())
        .unwrap();
}
