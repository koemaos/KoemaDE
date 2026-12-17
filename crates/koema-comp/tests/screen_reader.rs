//! The leitor de tela. A stand-in command (`sleep`, `true`) plays Orca, so no real
//! Orca, speech or sound is ever started; time is passed in by hand.

mod common;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;

use std::{
    ffi::OsString,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use common::*;
use koema_comp::{Modifier, screen_reader::ScreenReader, shell::RestartPolicy};
use smithay::{
    backend::input::{InputTime, KeyState},
    input::keyboard::Keycode,
    reexports::rustix::process::{Pid, Signal, kill_process},
};

const KEY_S: Keycode = Keycode::new(31 + 8);

const POLICY: RestartPolicy = RestartPolicy {
    delay: Duration::from_secs(1),
    max_failures: 3,
    window: Duration::from_secs(30),
};

fn reader(program: &str, args: &[&str]) -> ScreenReader {
    ScreenReader::new(
        program.into(),
        args.iter().map(OsString::from).collect(),
        Vec::new(),
        POLICY,
    )
}

fn dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("screen-reader-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Polls at the fixed instant `now` until `done`; only the stand-in takes real time.
fn poll_until(reader: &mut ScreenReader, now: Instant, mut done: impl FnMut(&ScreenReader) -> bool) {
    for _ in 0..200 {
        reader.poll(now);
        if done(reader) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("condition not reached");
}

#[test]
fn it_starts_only_when_wanted_and_ends_when_not() {
    let mut reader = reader("sleep", &["30"]);
    let t0 = Instant::now();
    assert!(!reader.poll(t0), "off: nothing starts");
    assert_eq!(reader.pid(), None);

    reader.set_wanted(true, t0, false);
    assert!(reader.poll(t0), "started now");
    let pid = reader.pid().expect("running");
    assert!(!reader.poll(t0), "already running: not started again");

    reader.set_wanted(false, t0, false);
    assert_eq!(reader.pid(), None);
    // asked to leave, the stand-in is reaped by the reader: the signal finds no such process
    let gone = || kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::TERM).is_err();
    for _ in 0..200 {
        reader.poll(t0);
        if gone() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(gone());
    assert!(!reader.poll(t0 + Duration::from_secs(60)), "off stays off");
}

#[test]
fn a_reader_that_dies_is_started_again_after_the_delay() {
    let mut reader = reader("sleep", &["30"]);
    let t0 = Instant::now();
    reader.set_wanted(true, t0, false);
    reader.poll(t0);
    let first = reader.pid().unwrap();
    kill_process(Pid::from_raw(first as i32).unwrap(), Signal::KILL).unwrap();

    // seen to have ended, but not yet due
    for _ in 0..100 {
        reader.poll(t0);
        if reader.pid().is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(reader.pid(), None, "waiting for the delay");
    poll_until(&mut reader, t0 + Duration::from_secs(2), |r| r.pid().is_some());
    assert_ne!(reader.pid(), Some(first));
}

#[test]
fn a_reader_that_keeps_failing_is_given_up_on_until_it_is_turned_on_again() {
    let mut reader = reader("false", &[]);
    let mut now = Instant::now();
    reader.set_wanted(true, now, false);
    for _ in 0..3 {
        poll_until(&mut reader, now, |r| r.pid().is_some());
        // it exits at once: the end is seen at the next poll, the start waits for the delay
        for _ in 0..200 {
            reader.poll(now);
            if reader.pid().is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        now += Duration::from_secs(2);
    }
    assert!(!reader.poll(now + Duration::from_secs(5)), "gave up");
    assert_eq!(reader.pid(), None);

    reader.set_wanted(false, now, false);
    reader.set_wanted(true, now, false);
    assert!(reader.poll(now), "turned on again, it tries again");
}

#[test]
fn turned_off_it_says_so_first_and_ends_when_the_farewell_is_said() {
    let t0 = Instant::now();
    // the farewell is a program that ends at once
    let mut reader = reader("sleep", &["30"]).with_farewell("true".into(), Vec::new());
    reader.set_wanted(true, t0, false);
    reader.poll(t0);
    assert!(reader.pid().is_some());

    reader.set_wanted(false, t0, true);
    assert!(reader.pid().is_some(), "it stays while the farewell is said");
    poll_until(&mut reader, t0, |r| r.pid().is_none());

    // a farewell that never ends: the reader is ended at the deadline anyway
    let mut reader = self::reader("sleep", &["30"]).with_farewell("sleep".into(), vec!["30".into()]);
    reader.set_wanted(true, t0, false);
    reader.poll(t0);
    reader.set_wanted(false, t0, true);
    reader.poll(t0 + Duration::from_secs(1));
    assert!(reader.pid().is_some());
    reader.poll(t0 + Duration::from_secs(60));
    assert_eq!(reader.pid(), None);
}

#[test]
fn the_shortcut_flips_the_setting_in_the_file_and_the_reader_follows() {
    let dir = dir("shortcut");
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);

    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    let file = std::fs::read_to_string(dir.join("appearance.toml")).unwrap();
    assert!(file.contains("screen_reader = true"), "{file}");
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());

    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    let file = std::fs::read_to_string(dir.join("appearance.toml")).unwrap();
    assert!(file.contains("screen_reader = false"), "{file}");
    assert!(!koema_comp.state.screen_reader.as_ref().unwrap().wanted());
}

#[test]
fn the_file_read_again_turns_the_reader_on_as_the_painel_does() {
    let dir = dir("file");
    let mut koema_comp = Headless::new();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);
    assert!(!koema_comp.state.screen_reader.as_ref().unwrap().wanted());

    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().wanted());

    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = false\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert!(!koema_comp.state.screen_reader.as_ref().unwrap().wanted());
}

#[test]
fn the_shortcut_works_locked_and_on_the_login_screen_and_nothing_else_does_there() {
    let dir = dir("locked");
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);
    let _screen = koema_comp.lock_session();
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    assert!(
        koema_comp.state.screen_reader.as_ref().unwrap().wanted(),
        "locked"
    );
    koema_comp.state.screen_reader = None;

    // the login screen: its own folder and file (made by the package), written in place
    let login = self::dir("login");
    std::fs::write(login.join("appearance.toml"), "").unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(login.clone());
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&self::dir("login-admin"));
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    let file = std::fs::read_to_string(login.join("appearance.toml")).unwrap();
    assert!(file.contains("screen_reader = true"), "{file}");
    assert!(file.contains("text_scale = 1.0"), "{file}");
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().wanted());
    // the next boot reads it
    let next = koema_config::appearance::Accessibility::for_login(&login);
    assert!(next.screen_reader);
}

#[test]
fn a_session_tells_the_login_screen_what_its_user_chose_but_makes_no_file_of_its_own() {
    let session = dir("mirror-session");
    let login = dir("mirror-login");
    std::fs::write(
        session.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.5\nscreen_reader = true\n",
    )
    .unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.login_state_dir = Some(login.clone());
    koema_comp.state.load_config(&session);
    assert!(
        !login.join("appearance.toml").exists(),
        "the package makes the file, not a session"
    );

    std::fs::write(login.join("appearance.toml"), "").unwrap();
    std::fs::write(
        session.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.25\nhigh_contrast = true\nscreen_reader = true\n",
    )
    .unwrap();
    koema_comp.state.load_config(&session);
    let told = koema_config::appearance::Accessibility::for_login(&login);
    assert_eq!(told.text_scale, 1.25);
    assert!(told.high_contrast && told.screen_reader && !told.reduce_motion);
}

#[test]
fn the_nudge_of_the_lock_screen_is_cancelled_by_the_unlock() {
    let dir = dir("nudge");
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir);
    // the reader runs
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());
    let mut app = koema_comp.open_app(200, 100);
    let focus = |koema_comp: &Headless| {
        koema_comp
            .state
            .seat
            .get_keyboard()
            .unwrap()
            .current_focus()
            .is_some()
    };
    assert!(focus(&koema_comp));

    // locked: the nudge is armed, and when due takes the keyboard from the lock screen for a moment
    let mut screen = koema_comp.lock_session();
    // the frames of the lock screen are drawn: the lock is confirmed, and the nudge armed
    render(
        &mut koema_comp,
        &mut koema_comp::render::BackgroundEffects::default(),
        &mut software_renderer(),
    );
    let due = Instant::now() + Duration::from_secs(10);
    koema_comp.state.poll_screen_reader(due);
    assert!(!focus(&koema_comp), "the keyboard is away for a moment");
    koema_comp.state.poll_screen_reader(due + Duration::from_secs(1));
    assert!(focus(&koema_comp), "and comes back");

    // a nudge asked for, then the unlock before it is due: it never runs
    koema_comp.state.nudge_screen_reader();
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.sync(&mut [&mut app]);
    assert!(!koema_comp.state.is_locked());
    assert!(focus(&koema_comp), "the session has the keyboard back");
    koema_comp.state.poll_screen_reader(due + Duration::from_secs(60));
    assert!(focus(&koema_comp), "no nudge after the unlock");
}

fn focus(koema_comp: &Headless) -> bool {
    koema_comp
        .state
        .seat
        .get_keyboard()
        .unwrap()
        .current_focus()
        .is_some()
}

fn due() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

/// A session whose reader is `program`, on, with the lock screen up and drawn: the lock is
/// confirmed, and the nudge armed when the reader runs.
fn locked(name: &str, program: &str) -> (Headless, common::lock::LockScreen, std::path::PathBuf) {
    let dir = dir(name);
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.screen_reader = Some(reader(program, &["30"]));
    koema_comp.state.load_config(&dir);
    koema_comp.state.poll_screen_reader(Instant::now());
    let screen = koema_comp.lock_session();
    render(
        &mut koema_comp,
        &mut koema_comp::render::BackgroundEffects::default(),
        &mut software_renderer(),
    );
    (koema_comp, screen, dir)
}

/// The login screen: the reader runs, `app` is the screen and has the keyboard, `other` is a
/// client that must never hear it. The reader was started, so the nudge is armed.
fn login_screen(name: &str) -> (Headless, App, App, Instant) {
    let dir = dir(name);
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(dir.clone());
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&self::dir(&format!("{name}-admin")));
    let mut other = koema_comp.open_app(200, 100);
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut other, &mut app]);
    let t0 = Instant::now();
    // starts the reader: on the login screen that arms the nudge
    koema_comp.state.poll_screen_reader(t0);
    assert!(focus(&koema_comp));
    (koema_comp, other, app, t0)
}

#[test]
fn the_nudge_needs_a_running_reader_when_asked_and_when_due() {
    // the reader is wanted but does not run: no keys are taken for nothing
    let (mut koema_comp, _screen, _dir) = locked("nudge-no-reader", "/nonexistent/orca");
    assert_eq!(koema_comp.state.screen_reader.as_ref().unwrap().pid(), None);
    koema_comp.state.poll_screen_reader(due());
    assert!(focus(&koema_comp), "nothing to tell: the keyboard stays");

    // asked while it ran, turned off before the nudge is due
    let (mut koema_comp, _screen, dir) = locked("nudge-turned-off", "sleep");
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = false\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.state.poll_screen_reader(due());
    assert!(focus(&koema_comp), "turned off meanwhile: the keyboard stays");
}

#[test]
fn a_key_that_reached_the_lock_screen_ends_the_nudge_and_one_asked_for_later_is_not_made() {
    let (mut koema_comp, mut screen, _dir) = locked("nudge-key", "sleep");
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(
        screen.client.events.keys,
        [KEY_A],
        "the key went to the lock screen"
    );
    koema_comp.state.poll_screen_reader(due());
    assert!(focus(&koema_comp), "the user is at the keys: no nudge");
    koema_comp.state.nudge_screen_reader();
    koema_comp
        .state
        .poll_screen_reader(due() + Duration::from_secs(10));
    assert!(focus(&koema_comp), "not asked for again either");
}

#[test]
fn a_nudge_asked_for_in_the_gap_gives_the_keyboard_back_first_and_a_repeated_lock_makes_one() {
    let (mut koema_comp, _screen, _dir) = locked("nudge-gap", "sleep");
    let far = due();
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    // the reader came up again meanwhile (login screen) or the lock was asked again
    koema_comp.state.nudge_screen_reader();
    assert!(focus(&koema_comp), "the keyboard is not left with nobody");
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(60));
    assert!(!focus(&koema_comp), "the new nudge is made");
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(61));
    assert!(focus(&koema_comp), "and ends");

    // asked three times before it is due: one nudge
    for _ in 0..3 {
        koema_comp.state.nudge_screen_reader();
    }
    let later = far + Duration::from_secs(120);
    koema_comp.state.poll_screen_reader(later);
    assert!(!focus(&koema_comp));
    koema_comp
        .state
        .poll_screen_reader(later + Duration::from_secs(1));
    assert!(focus(&koema_comp));
    koema_comp
        .state
        .poll_screen_reader(later + Duration::from_secs(60));
    assert!(focus(&koema_comp), "no second one");
}

#[test]
fn the_unlock_in_the_gap_gives_the_keyboard_to_the_session_and_a_dead_surface_is_not_restored() {
    let (mut koema_comp, mut screen, _dir) = locked("nudge-unlock", "sleep");
    let mut app = koema_comp.open_app(200, 100);
    let far = due();
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.sync(&mut [&mut app]);
    assert!(!koema_comp.state.is_locked());
    let who = koema_comp.state.seat.get_keyboard().unwrap().current_focus();
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(60));
    assert_eq!(
        koema_comp.state.seat.get_keyboard().unwrap().current_focus(),
        who,
        "the keyboard is where the unlock put it"
    );
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut app]);
    assert!(
        screen.client.events.keys.is_empty(),
        "nothing reached the lock screen"
    );
}

#[test]
fn keys_pressed_in_the_gap_wait_and_reach_the_same_surface_in_order_and_nobody_else() {
    let (mut koema_comp, mut other, mut app, t0) = login_screen("gap-keys");
    let far = t0 + Duration::from_secs(10);
    let (shift, c, b) = (42, 46, KEY_B);
    // Shift goes down before the gap (a lone modifier is no typing: the nudge still comes)
    koema_comp
        .state
        .key(KEY_LEFTSHIFT, KeyState::Pressed, InputTime::from_millis(1));
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    // Shift+C, with Shift let go inside the gap, then B
    koema_comp
        .state
        .key(Keycode::new(c + 8), KeyState::Pressed, InputTime::from_millis(2));
    koema_comp
        .state
        .key(Keycode::new(c + 8), KeyState::Released, InputTime::from_millis(3));
    koema_comp
        .state
        .key(KEY_LEFTSHIFT, KeyState::Released, InputTime::from_millis(4));
    koema_comp.type_key(b);
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(
        app.client.events.key_log,
        [(shift, true)],
        "only what came before the gap went through, the rest is held"
    );
    assert!(other.client.events.key_log.is_empty());
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(1));
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(
        app.client.events.key_log,
        [
            (shift, true),
            (c, true),
            (c, false),
            (shift, false),
            (b, true),
            (b, false)
        ],
        "to the login screen, every press and release in order"
    );
    assert!(other.client.events.key_log.is_empty(), "to no other client");
    // and a key now goes straight
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(app.client.events.keys, [shift, c, b, KEY_A]);
}

#[test]
fn a_window_that_took_the_keyboard_in_the_gap_keeps_it_and_the_held_keys_are_dropped() {
    let (mut koema_comp, mut other, mut app, t0) = login_screen("gap-moved");
    let far = t0 + Duration::from_secs(10);
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    koema_comp.type_key(KEY_A);
    let mut third = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut other, &mut app, &mut third]);
    assert!(
        third.client.events.keyboard_focus.is_some(),
        "the new window has the keyboard"
    );
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(1));
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut other, &mut app, &mut third]);
    assert!(third.client.events.keyboard_focus.is_some(), "and keeps it");
    assert!(app.client.events.keyboard_focus.is_none());
    assert!(app.client.events.keys.is_empty(), "the old screen got nothing");
    assert_eq!(third.client.events.keys, [KEY_B], "the held key went to nobody");
}

#[test]
fn a_key_that_is_held_too_long_ends_the_gap() {
    let (mut koema_comp, mut other, mut app, t0) = login_screen("gap-cap");
    koema_comp.state.poll_screen_reader(t0 + Duration::from_secs(10));
    assert!(!focus(&koema_comp), "in the gap");
    // 128 presses and releases: the cap is 256 events, one more ends the gap
    for _ in 0..128 {
        koema_comp.type_key(KEY_A);
    }
    assert!(!focus(&koema_comp), "256 events are held");
    koema_comp.state.key(
        Keycode::new(KEY_A + 8),
        KeyState::Pressed,
        InputTime::from_millis(5),
    );
    assert!(focus(&koema_comp), "the cap ended the gap");
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(
        app.client.events.key_log.len(),
        257,
        "all of them, in order, to the screen"
    );
    assert!(other.client.events.key_log.is_empty());
}

/// The login screen with the reader off, `typed` letters typed on it first.
fn chord_on_the_login_screen(name: &str, typed: bool) {
    let dir = dir(name);
    std::fs::write(dir.join("appearance.toml"), "").unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(dir);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&self::dir(&format!("{name}-admin")));
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut app]);
    if typed {
        koema_comp.type_key(KEY_A);
    }
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "the login screen is nudged to be announced");
}

#[test]
fn the_chord_that_turns_the_reader_on_gets_the_login_screen_announced() {
    chord_on_the_login_screen("chord-login", false);
}

#[test]
fn the_chord_after_a_typed_letter_still_gets_the_login_screen_announced() {
    chord_on_the_login_screen("chord-typed", true);
}

#[test]
fn the_chord_that_turns_the_reader_on_gets_the_lock_screen_announced() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&dir("chord-lock"));
    let _screen = koema_comp.lock_session();
    render(
        &mut koema_comp,
        &mut koema_comp::render::BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTALT, KEY_S]);
    koema_comp.state.poll_screen_reader(Instant::now());
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().pid().is_some());
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "the lock screen is nudged to be announced");
}

#[test]
fn a_lone_modifier_or_a_key_with_no_surface_is_no_typing() {
    // the Super and Alt of a shortcut went to the screen, nothing else
    let (mut koema_comp, mut other, mut app, t0) = login_screen("lone-modifier");
    koema_comp
        .state
        .key(KEY_LEFTMETA, KeyState::Pressed, InputTime::from_millis(1));
    koema_comp
        .state
        .key(KEY_LEFTALT, KeyState::Pressed, InputTime::from_millis(2));
    koema_comp
        .state
        .key(KEY_LEFTALT, KeyState::Released, InputTime::from_millis(3));
    koema_comp
        .state
        .key(KEY_LEFTMETA, KeyState::Released, InputTime::from_millis(4));
    koema_comp.sync(&mut [&mut other, &mut app]);
    koema_comp.state.nudge_screen_reader();
    koema_comp.state.poll_screen_reader(t0 + Duration::from_secs(10));
    assert!(!focus(&koema_comp), "no letter was typed: the nudge is made");

    // a key at boot, before the login window has the keyboard
    let dir = self::dir("no-focus");
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(dir.clone());
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nscreen_reader = true\n",
    )
    .unwrap();
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&self::dir("no-focus-admin"));
    let t0 = Instant::now();
    koema_comp.state.poll_screen_reader(t0);
    assert!(!focus(&koema_comp));
    koema_comp.type_key(KEY_A);
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut app]);
    assert!(focus(&koema_comp));
    koema_comp.state.nudge_screen_reader();
    koema_comp.state.poll_screen_reader(t0 + Duration::from_secs(10));
    assert!(
        !focus(&koema_comp),
        "the key had no surface to type in: the nudge is made"
    );
}

#[test]
fn the_lock_screen_gets_the_keyboard_at_once_as_production_gives_it_and_nothing_is_held() {
    let (mut koema_comp, mut screen, _dir) = locked("nudge-production", "sleep");
    let entered = screen.client.events.keyboard_entered.len();
    koema_comp.state.poll_screen_reader(due());
    assert!(!focus(&koema_comp), "left");
    // a key in the moment between, then the loop's `after_dispatch`, which gives the lock screen
    // the keyboard in the same pass
    koema_comp.type_key(KEY_A);
    koema_comp.state.after_dispatch();
    assert!(focus(&koema_comp), "entered");
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(
        screen.client.events.keyboard_entered.len(),
        entered + 1,
        "left and entered once, no gap"
    );
    assert_eq!(
        screen.client.events.key_log,
        [(KEY_A, true), (KEY_A, false)],
        "the key was not kept waiting for a gap that is not there"
    );
    // so a later key goes straight
    koema_comp.type_key(KEY_B);
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(screen.client.events.keys, [KEY_A, KEY_B]);
}

#[test]
fn a_nudge_is_not_made_after_a_key_of_the_login_screen() {
    let (mut koema_comp, mut other, mut app, t0) = login_screen("login-typed");
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut other, &mut app]);
    assert_eq!(app.client.events.keys, [KEY_A]);
    // the reader asked again while the user types the name (not a restart, which would clear the mark)
    koema_comp.state.nudge_screen_reader();
    koema_comp.state.poll_screen_reader(t0 + Duration::from_secs(10));
    assert!(focus(&koema_comp), "no key is taken from someone who types");
}

/// Waits for a file a stand-in program writes when it is set up.
fn wait_for(file: &std::path::Path) {
    for _ in 0..1000 {
        if file.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{} never came", file.display());
}

#[test]
fn the_unlock_in_the_gap_leaves_the_keyboard_with_nobody_when_the_session_has_no_window() {
    let (mut koema_comp, mut screen, _dir) = locked("nudge-unlock-empty", "sleep");
    let far = due();
    koema_comp.state.poll_screen_reader(far);
    assert!(!focus(&koema_comp), "in the gap");
    // the lock screen's surface lives on in its client after the unlock
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
    koema_comp.state.poll_screen_reader(far + Duration::from_secs(60));
    assert!(
        !focus(&koema_comp),
        "the unlock ended the nudge: the old screen does not get the keyboard"
    );
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut screen.client);
    assert!(screen.client.events.keys.is_empty());
}

#[test]
fn the_reader_is_asked_to_leave_and_killed_only_when_it_does_not() {
    let dir = dir("term");
    // leaves when asked, and says so
    let polite = dir.join("polite");
    let marker = dir.join("asked-to-leave");
    let ready = dir.join("polite-ready");
    executable_file::write_executable(
        &polite,
        format!(
            "#!/bin/sh\ntrap 'echo bye > {}; exit 0' TERM\necho > {}\nwhile :; do sleep 0.05; done\n",
            marker.display(),
            ready.display()
        ),
    );
    let mut polite = reader(polite.to_str().unwrap(), &[]);
    let t0 = Instant::now();
    polite.set_wanted(true, t0, false);
    polite.poll(t0);
    let pid = polite.pid().expect("runs");
    // the trap is set a moment after the start: the program says when
    wait_for(&ready);
    polite.set_wanted(false, t0, false);
    assert_eq!(polite.pid(), None);
    let began = Instant::now();
    let gone = || kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::TERM).is_err();
    // `now` stays before the deadline: it left because it was asked, not because it was killed
    while !marker.exists() || !gone() {
        polite.poll(t0);
        assert!(began.elapsed() < Duration::from_secs(60), "it was asked to leave");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "bye\n");

    // ignores it: still there before the second is over, killed after, and the call never blocks
    let stubborn = dir.join("stubborn");
    executable_file::write_executable(
        &stubborn,
        format!(
            "#!/bin/sh\ntrap '' TERM\necho > {}\nwhile :; do sleep 0.05; done\n",
            dir.join("stubborn-ready").display()
        ),
    );
    let mut stubborn = reader(stubborn.to_str().unwrap(), &[]);
    stubborn.set_wanted(true, t0, false);
    stubborn.poll(t0);
    let pid = stubborn.pid().expect("runs");
    wait_for(&dir.join("stubborn-ready"));
    stubborn.set_wanted(false, t0, false);
    let alive = || kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::CONT).is_ok();
    // the call did not wait for it (it would have killed it at the end of the second): time is
    // passed in, not measured
    assert!(alive(), "the loop is not held");
    stubborn.poll(t0 + Duration::from_millis(500));
    assert!(alive(), "given its second to leave");
    stubborn.poll(t0 + Duration::from_millis(1100));
    for _ in 0..200 {
        stubborn.poll(t0 + Duration::from_millis(1100));
        if !alive() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!alive(), "killed after it");
}

#[test]
fn a_reader_that_is_dropped_leaves_nothing_running() {
    let t0 = Instant::now();
    let mut dropped = reader("sleep", &["30"]);
    dropped.set_wanted(true, t0, false);
    dropped.poll(t0);
    let pid = dropped.pid().unwrap();
    drop(dropped);
    assert!(kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::TERM).is_err());
}

#[test]
fn a_session_does_not_touch_the_login_screen_until_its_user_changes_an_option() {
    let session = dir("mirror-start");
    let login = dir("mirror-start-login");
    let told = "[accessibility]\ntext_scale = 1.0\nhigh_contrast = false\nreduce_motion = false\nscreen_reader = true\n";
    std::fs::write(login.join("appearance.toml"), told).unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.login_state_dir = Some(login.clone());
    // no file of the user: the defaults, which would silence the login screen
    koema_comp.state.load_config(&session);
    assert_eq!(
        std::fs::read_to_string(login.join("appearance.toml")).unwrap(),
        told
    );
    // a file with options already at the start (another session, not a change)
    let mut koema_comp = Headless::new();
    koema_comp.state.login_state_dir = Some(login.clone());
    std::fs::write(
        session.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.5\n",
    )
    .unwrap();
    koema_comp.state.load_config(&session);
    assert_eq!(
        std::fs::read_to_string(login.join("appearance.toml")).unwrap(),
        told,
        "a file the session found is not a change"
    );
    // the same again: nothing changed
    koema_comp.state.load_config(&session);
    assert_eq!(
        std::fs::read_to_string(login.join("appearance.toml")).unwrap(),
        told
    );

    // a change while it runs
    std::fs::write(
        session.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.25\n",
    )
    .unwrap();
    koema_comp.state.load_config(&session);
    let after = koema_config::appearance::Accessibility::for_login(&login);
    assert_eq!(after.text_scale, 1.25);
    assert!(!after.screen_reader, "the user's choice, written whole");
}

#[test]
fn on_the_login_screen_only_the_four_options_of_the_shared_file_count_and_the_administrators_file_stays() {
    let state = dir("login-four");
    let admin = dir("login-four-admin");
    std::fs::write(
        state.join("appearance.toml"),
        "color_scheme = \"light\"\n[wallpaper]\nimage = \"/etc/shadow\"\nmode = \"x\"\n\
         [accessibility]\nscreen_reader = true\nhigh_contrast = true\ntext_scale = 9.0\nother = 1\n",
    )
    .unwrap();
    // what an administrator could always put in the greeter user's configuration folder
    std::fs::write(admin.join("koema-comp.toml"), "[keyboard]\nnumlock = true\n").unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    koema_comp.state.login_state_dir = Some(state);
    koema_comp.state.screen_reader = Some(reader("sleep", &["30"]));
    koema_comp.state.load_config(&admin);
    assert!(koema_comp.state.screen_reader.as_ref().unwrap().wanted());
    koema_comp.state.lock_numlock_as_configured();
    assert!(
        koema_comp
            .state
            .seat
            .get_keyboard()
            .unwrap()
            .modifier_state()
            .num_lock,
        "the administrator's koema-comp.toml still counts"
    );
}
