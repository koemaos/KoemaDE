//! The session lock. A lock screen asks for it; until it unlocks, only its
//! surfaces are shown and hear the user, over black, whether it lives or not.

mod common;

/// The key of the shortcut that closes a window.
const KEY_Q: Keycode = Keycode::new(16 + 8);

use common::{
    lock::{LockScreen, told},
    *,
};
use koemawm::{query::answer, render::BackgroundEffects};
use serde_json::Value;
use smithay::input::keyboard::Keycode;
use smithay::{reexports::wayland_server::Resource, wayland::seat::WaylandFocus};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1};

/// The colour the test lock screen paints its surface.
const LOCK_SCREEN: (u8, u8, u8) = (0, 0, 255);

/// One frame of the first monitor, drawn as koemaWM draws it.
fn frame(koemawm: &mut Headless) -> Vec<u8> {
    render(
        koemawm,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    )
}

/// (red, green, blue) at (x, y) of a frame.
fn at(image: &[u8], x: i32, y: i32) -> (u8, u8, u8) {
    let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    (image[i], image[i + 1], image[i + 2])
}

/// Who has the keyboard: the id of its surface, to tell an app's from the lock screen's.
fn keyboard_on(koemawm: &Headless) -> Option<u32> {
    let focus = koemawm.state.seat.get_keyboard().unwrap().current_focus()?;
    Some(focus.wl_surface()?.id().protocol_id())
}

fn is_on_lock_screen(koemawm: &Headless, screen: &LockScreen) -> bool {
    let surface = screen.surface.as_ref().unwrap();
    let server = koemawm.server_surface(&screen.client, surface);
    let focus = koemawm.state.seat.get_keyboard().unwrap().current_focus();
    focus.and_then(|f| f.wl_surface().map(|s| s.into_owned())) == Some(server)
}

fn command(koemawm: &mut Headless, request: &str) -> Value {
    serde_json::from_slice(&answer(&mut koemawm.state, request.as_bytes())).unwrap()
}

#[test]
fn locked_only_the_lock_screen_is_shown_and_hears_the_user_and_the_unlock_gives_the_session_back() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(400, 300);
    koemawm.place(&app, 100, 100);
    let window = koemawm.window(&app);
    assert_eq!(koemawm.state.focused_window(), Some(window.clone()));
    koemawm.motion(200.0, 200.0);
    koemawm.roundtrip(&mut app.client);
    assert!(app.client.events.pointer_focus.is_some());

    // from the request on, before the lock screen draws anything: black, and nobody hears
    let mut screen = koemawm.ask_for_lock();
    assert!(koemawm.state.is_locked());
    assert_eq!(told(&screen.told), [""; 0], "not before a locked frame");
    assert_eq!(keyboard_on(&koemawm), None);
    assert!(koemawm.state.surface_under((200.0, 200.0).into()).is_none());
    koemawm.roundtrip(&mut app.client);
    assert!(
        app.client.events.pointer_focus.is_none(),
        "the pointer left the window"
    );
    let image = frame(&mut koemawm);
    assert_eq!(at(&image, 200, 200), (0, 0, 0), "the window is not drawn");
    assert_eq!(
        at(&image, 900, 600),
        (0, 0, 0),
        "nor koemaWM's grey behind everything"
    );
    koemawm.roundtrip(&mut screen.client);
    assert_eq!(
        told(&screen.told),
        ["locked"],
        "after a locked frame on every monitor"
    );

    koemawm.show_lock_surface(&mut screen);
    assert_eq!(screen.size, (1280, 720), "the size of its monitor");
    assert!(is_on_lock_screen(&koemawm, &screen));
    let image = frame(&mut koemawm);
    assert_eq!(
        at(&image, 200, 200),
        LOCK_SCREEN,
        "the lock screen, over the window's place"
    );

    // the password goes to the lock screen, never to the app
    koemawm.type_key(KEY_A);
    koemawm.motion(210.0, 210.0);
    koemawm.click(210.0, 210.0);
    koemawm.roundtrip(&mut screen.client);
    koemawm.roundtrip(&mut app.client);
    assert_eq!(screen.client.events.keys, [KEY_A]);
    assert_eq!(screen.client.events.button_presses.len(), 1);
    assert!(app.client.events.keys.is_empty());
    assert!(app.client.events.button_presses.is_empty());
    assert!(is_on_lock_screen(&koemawm, &screen), "a click focuses no window");

    screen.lock.unlock_and_destroy();
    koemawm.roundtrip(&mut screen.client);
    assert!(!koemawm.state.is_locked());
    assert_eq!(
        koemawm.state.focused_window(),
        Some(window),
        "the keyboard is back where it was"
    );
    let image = frame(&mut koemawm);
    assert_ne!(at(&image, 900, 600), (0, 0, 0));
    koemawm.type_key(KEY_B);
    koemawm.roundtrip(&mut app.client);
    assert_eq!(app.client.events.keys, [KEY_B]);
}

#[test]
fn nothing_that_gives_the_keyboard_away_takes_it_from_the_lock_screen() {
    let mut koemawm = Headless::new();
    let mut first = koemawm.open_app(400, 300);
    let screen = koemawm.lock_session();
    assert!(is_on_lock_screen(&koemawm, &screen));

    // a window that opens, a Painel that asks for the keyboard, the focused window closing
    let mut opened = koemawm.open_app(300, 200);
    assert!(is_on_lock_screen(&koemawm, &screen), "a new window");
    let mut shell = koemawm.connect_shell();
    let interactive = zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand;
    let _painel = open_panel(&mut koemawm, &mut shell, Layer::Top, interactive);
    assert!(is_on_lock_screen(&koemawm, &screen), "a Painel");
    first.toplevel.destroy();
    first.xdg_surface.destroy();
    first.surface.destroy();
    koemawm.roundtrip(&mut first.client);
    assert!(is_on_lock_screen(&koemawm, &screen), "a window closing");

    koemawm.type_key(KEY_A);
    koemawm.sync(&mut [&mut opened]);
    koemawm.roundtrip(&mut shell);
    assert!(opened.client.events.keys.is_empty());
    assert!(shell.events.keys.is_empty());

    // at the unlock, whoever was last given it and still lives
    let mut screen = screen;
    frame(&mut koemawm);
    koemawm.roundtrip(&mut screen.client);
    screen.lock.unlock_and_destroy();
    koemawm.roundtrip(&mut screen.client);
    assert!(keyboard_on(&koemawm).is_some());
    assert!(!is_on_lock_screen(&koemawm, &screen));
}

#[test]
fn locked_the_shortcuts_the_shell_and_the_socket_do_nothing_to_the_session() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(400, 300);
    let (mut shell, koema_shell) = koemawm.connect_shell_at(8);
    let mut screen = koemawm.lock_session();

    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    assert!(
        !koemawm.state.quit_requested,
        "the shortcut that ends the session"
    );
    koema_shell.quit();
    koemawm.roundtrip(&mut shell);
    assert!(!koemawm.state.quit_requested, "the Koema Shell asking the same");
    koemawm.chord(&[KEY_LEFTALT, KEY_Q]);
    koemawm.roundtrip(&mut app.client);
    assert!(!app.client.events.close_requested, "a window's shortcut");
    // and the keys of a refused shortcut are the lock screen's
    koemawm.roundtrip(&mut screen.client);
    assert!(screen.client.events.keys.contains(&(KEY_Q.raw() - 8)));

    let refused = |reply: Value| reply["error"] == koemawm::query::LOCKED;
    assert!(refused(command(&mut koemawm, r#"{"query":"windows"}"#)));
    assert!(refused(command(
        &mut koemawm,
        r#"{"query":"picture","path":"/tmp/x.ppm"}"#
    )));
    assert!(koemawm.state.picture_asked.is_none());
    assert!(refused(command(&mut koemawm, r#"{"query":"events"}"#)));
    assert!(refused(command(&mut koemawm, r#"{"command":"close-window"}"#)));
    koemawm.roundtrip(&mut app.client);
    assert!(!app.client.events.close_requested);
    // the idleness program turns the monitors off right after locking
    let reply = command(&mut koemawm, r#"{"command":"power-off-monitors"}"#);
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(koemawm.state.monitors_off());
    let reply = command(&mut koemawm, r#"{"command":"power-on-monitors"}"#);
    assert_eq!(reply["ok"], Value::Null, "{reply}");

    frame(&mut koemawm);
    koemawm.roundtrip(&mut screen.client);
    screen.lock.unlock_and_destroy();
    koemawm.roundtrip(&mut screen.client);
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    assert!(koemawm.state.quit_requested, "unlocked, they work again");
}

#[test]
fn a_live_lock_screen_is_not_taken_over_and_a_dead_one_leaves_the_session_black_until_another_comes() {
    let mut koemawm = Headless::new();
    let _app = koemawm.open_app(400, 300);
    let mut screen = koemawm.lock_session();
    frame(&mut koemawm);
    koemawm.roundtrip(&mut screen.client);
    assert_eq!(told(&screen.told), ["locked"]);

    // any app could otherwise lock over the lock screen and then unlock
    let mut intruder = koemawm.ask_for_lock();
    assert_eq!(told(&intruder.told), ["finished"]);
    koemawm.show_lock_surface(&mut intruder);
    assert!(intruder.surface.is_none(), "its surface is given no size");
    intruder.lock.destroy();
    koemawm.roundtrip(&mut intruder.client);
    assert!(koemawm.state.is_locked());
    assert!(is_on_lock_screen(&koemawm, &screen));

    // the lock screen dies: locked still, black, nobody with the keyboard
    drop(screen);
    koemawm.dispatch();
    koemawm.dispatch();
    assert!(koemawm.state.is_locked());
    assert_eq!(keyboard_on(&koemawm), None);
    let image = frame(&mut koemawm);
    assert_eq!(at(&image, 200, 200), (0, 0, 0));
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    assert!(!koemawm.state.quit_requested);

    // and now another may lock, and unlock
    let mut second = koemawm.lock_session();
    frame(&mut koemawm);
    koemawm.roundtrip(&mut second.client);
    assert_eq!(told(&second.told), ["locked"]);
    assert!(is_on_lock_screen(&koemawm, &second));
    second.lock.unlock_and_destroy();
    koemawm.roundtrip(&mut second.client);
    assert!(!koemawm.state.is_locked());
}

#[test]
fn with_the_monitors_off_the_lock_screen_is_told_locked_without_a_frame() {
    let mut koemawm = Headless::new();
    koemawm.state.power_off_monitors().unwrap();
    let screen = koemawm.ask_for_lock();
    assert_eq!(told(&screen.told), ["locked"]);
    assert!(koemawm.state.monitors_off());
}

/// A lock surface is neither a window nor a layer surface: without its frame callbacks a lock
/// screen draws once and stops, and the hidden windows are asked for none.
#[test]
fn locked_the_lock_screen_is_asked_for_frames_and_the_hidden_windows_are_not() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut app = koemawm.open_app(400, 300);
    let mut screen = koemawm.lock_session();

    let of_the_app = Arc::new(AtomicBool::new(false));
    app.surface.frame(&app.client.qh, of_the_app.clone());
    app.surface.commit();
    koemawm.roundtrip(&mut app.client);
    let surface = screen.surface.clone().unwrap();
    let of_the_lock_screen = Arc::new(AtomicBool::new(false));
    surface.frame(&screen.client.qh, of_the_lock_screen.clone());
    surface.commit();
    koemawm.roundtrip(&mut screen.client);

    koemawm
        .state
        .send_frame_callbacks(&output, true, std::time::Instant::now());
    koemawm.roundtrip(&mut screen.client);
    koemawm.roundtrip(&mut app.client);
    assert!(of_the_lock_screen.load(Ordering::SeqCst));
    assert!(!of_the_app.load(Ordering::SeqCst));
}

#[test]
fn locked_a_tap_of_super_opens_no_menu() {
    let mut koemawm = Headless::new();
    koemawm.state.set_modifier(koemawm::Modifier::Super);
    let (mut shell, _outputs) = koemawm.connect_shell_with_outputs();
    koemawm.chord(&[KEY_LEFTMETA]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.start_menus.len(), 1, "unlocked, it does");
    let _screen = koemawm.lock_session();
    koemawm.chord(&[KEY_LEFTMETA]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.start_menus.len(), 1);
}

/// What koemaWM does when asked for the lock is handed to it; here it
/// counts.
fn counts_the_lock_requests(koemawm: &mut Headless) -> std::rc::Rc<std::cell::Cell<u32>> {
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = asked.clone();
    koemawm
        .state
        .set_lock_request(Some(Box::new(move || counted.set(counted.get() + 1))));
    asked
}

/// A configuration folder whose koemawm.toml gives the lock the keys Mod + F9: the window mode,
/// which the tests run in, has no default for it.
fn lock_on_f9(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("koemawm.toml"), "[shortcuts]\nlock = \"Mod+F9\"\n").unwrap();
    dir
}

const KEY_F9: Keycode = Keycode::new(67 + 8);

#[test]
fn the_shortcut_asks_for_the_lock_unlocked_locked_and_with_the_lock_screen_dead() {
    let mut koemawm = Headless::new();
    koemawm.state.load_config(&lock_on_f9("lock-shortcut"));
    // nothing to ask: as in a window of another session
    assert!(!koemawm.state.can_lock());
    koemawm.chord(&[KEY_LEFTALT, KEY_F9]);

    let asked = counts_the_lock_requests(&mut koemawm);
    assert!(koemawm.state.can_lock());
    koemawm.chord(&[KEY_LEFTALT, KEY_F9]);
    assert_eq!(asked.get(), 1, "unlocked");

    let mut screen = koemawm.lock_session();
    koemawm.chord(&[KEY_LEFTALT, KEY_F9]);
    assert_eq!(
        asked.get(),
        2,
        "locked: the program that starts the lock screen decides"
    );
    koemawm.roundtrip(&mut screen.client);
    assert!(
        !screen.client.events.keys.contains(&(KEY_F9.raw() - 8)),
        "the shortcut's key is not typed into the password"
    );

    // the lock screen died: the shortcut is how the user brings another
    drop(screen);
    koemawm.dispatch();
    koemawm.dispatch();
    assert!(koemawm.state.is_locked());
    koemawm.chord(&[KEY_LEFTALT, KEY_F9]);
    assert_eq!(asked.get(), 3);

    koemawm.state.set_lock_request(None);
    koemawm.chord(&[KEY_LEFTALT, KEY_F9]);
    assert_eq!(asked.get(), 3, "taken back: nothing is asked");
}

#[test]
fn the_shell_is_told_whether_a_lock_will_be_answered_and_asks_for_it() {
    let mut koemawm = Headless::new();
    let (mut old, old_shell) = koemawm.connect_shell_at(8);
    let (mut shell, koema_shell) = koemawm.connect_shell_at(9);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.lock_available, [0], "told once it binds");

    // asked for while nothing answers: nothing
    koema_shell.lock();
    koemawm.roundtrip(&mut shell);

    let asked = counts_the_lock_requests(&mut koemawm);
    koemawm.dispatch();
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.lock_available, [0, 1]);
    koemawm.dispatch();
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.lock_available, [0, 1], "not again while it stands");

    koema_shell.lock();
    koemawm.roundtrip(&mut shell);
    assert_eq!(asked.get(), 1);

    // the program that starts the lock screen is given up on
    koemawm.state.set_lock_request(None);
    koemawm.dispatch();
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.lock_available, [0, 1, 0]);

    // a shell of before the lock is told nothing of it
    koemawm.roundtrip(&mut old);
    assert!(old.events.lock_available.is_empty());
    drop(old_shell);
}

#[test]
fn the_shell_is_told_when_the_session_is_locked_from_the_request_and_when_it_is_not() {
    let mut koemawm = Headless::new();
    let (mut old, _old_shell) = koemawm.connect_shell_at(16);
    let (mut shell, _koema_shell) = koemawm.connect_shell_at(17);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.session_locked, [0], "told once it binds");

    // from the request, before anything of the lock screen is drawn
    let mut screen = koemawm.ask_for_lock();
    koemawm.dispatch();
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.session_locked, [0, 1]);
    koemawm.show_lock_surface(&mut screen);
    koemawm.dispatch();
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.session_locked, [0, 1], "once");

    // told `locked` once drawn, and then it may unlock
    render(
        &mut koemawm,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koemawm.roundtrip(&mut screen.client);
    screen.lock.unlock_and_destroy();
    koemawm.roundtrip(&mut screen.client);
    koemawm.dispatch();
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.session_locked, [0, 1, 0]);

    // a shell of before it is told nothing of it
    koemawm.roundtrip(&mut old);
    assert!(old.events.session_locked.is_empty());
}

/// A lock screen that draws nothing is told `locked` all the same, within
/// a second, and the session is black meanwhile and after.
#[test]
fn a_lock_screen_that_draws_nothing_is_told_locked_within_a_second() {
    use std::time::{Duration, Instant};
    let mut event_loop = smithay::reexports::calloop::EventLoop::<koemawm::State>::try_new().unwrap();
    let mut koemawm = Headless::new();
    koemawm.state.set_loop_handle(event_loop.handle());
    let _app = koemawm.open_app(400, 300);
    let asked = Instant::now();
    let mut screen = koemawm.ask_for_lock();
    assert_eq!(told(&screen.told), [""; 0], "not before a frame, or the deadline");
    assert!(koemawm.state.is_locked(), "hidden at the request");
    while told(&screen.told).is_empty() {
        assert!(asked.elapsed() < Duration::from_secs(5));
        event_loop
            .dispatch(Some(Duration::from_millis(20)), &mut koemawm.state)
            .unwrap();
        koemawm.roundtrip(&mut screen.client);
    }
    assert_eq!(told(&screen.told), ["locked"]);
    assert!(
        asked.elapsed() >= Duration::from_millis(900),
        "{:?}",
        asked.elapsed()
    );
    let image = frame(&mut koemawm);
    assert_eq!(at(&image, 640, 360), (0, 0, 0));
}

/// A monitor plugged in with the session locked shows nothing of it.
#[test]
fn a_monitor_plugged_in_with_the_session_locked_is_black() {
    let mut koemawm = Headless::new();
    let _app = koemawm.open_app(400, 300);
    let mut screen = koemawm.lock_session();
    frame(&mut koemawm);
    koemawm.roundtrip(&mut screen.client);
    let first = koemawm.output.clone();
    koemawm.output = koemawm.add_output(OUTPUT_SIZE);
    koemawm.dispatch();
    assert!(koemawm.state.is_locked());
    // `frame` draws `koemawm.output`: the new one, which the lock screen has no surface on
    let image = frame(&mut koemawm);
    for (x, y) in [(10, 10), (640, 360), (1270, 710)] {
        assert_eq!(at(&image, x, y), (0, 0, 0), "at ({x}, {y})");
    }
    koemawm.output = first;
    assert!(
        is_on_lock_screen(&koemawm, &screen),
        "the keyboard stays on the lock screen"
    );
}

/// Only the lock screen koemaWM started is offered the lock; a window, the
/// Koema Shell and any other client are not, by the name of a program or by anything else.
#[test]
fn only_the_client_koemawm_marked_as_the_lock_screen_is_offered_the_lock() {
    const GLOBAL: &str = "ext_session_lock_manager_v1";
    let mut koemawm = Headless::new();
    let other = koemawm.connect();
    assert!(!other.global_names().contains(&GLOBAL), "any client");
    let shell = koemawm.connect_shell();
    assert!(!shell.global_names().contains(&GLOBAL), "the Koema Shell");
    let painel = koemawm.connect_with(koemawm::ClientState {
        may_inhibit_shortcuts: true,
        may_capture: true,
        ..Default::default()
    });
    assert!(
        !painel.global_names().contains(&GLOBAL),
        "a trusted client is not the lock screen"
    );
    let locker = koemawm.connect_with(koemawm::ClientState {
        is_locker: true,
        ..Default::default()
    });
    assert!(locker.global_names().contains(&GLOBAL), "the lock screen");
    assert!(!koemawm.state.is_locked());
}

/// A notice of the Koema Shell, on the overlay layer, is shown over the
/// session and never over the lock screen.
#[test]
fn a_notice_on_the_overlay_layer_is_not_drawn_while_locked() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let _notice = open_panel(
        &mut koemawm,
        &mut shell,
        Layer::Overlay,
        zwlr_layer_surface_v1::KeyboardInteractivity::None,
    );
    let image = frame(&mut koemawm);
    assert_eq!(at(&image, 100, 600), (0, 255, 0), "unlocked, it is shown");
    let _screen = koemawm.lock_session();
    let image = frame(&mut koemawm);
    assert_eq!(
        at(&image, 100, 600),
        LOCK_SCREEN,
        "locked, the lock screen is what is shown"
    );
}

/// Locked, Ctrl+Alt+F4 still goes to another
/// TTY, and the lock screen never hears it.
#[test]
fn locked_the_tty_switch_still_works() {
    let mut koemawm = Headless::new();
    let switched = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = switched.clone();
    koemawm.state.switch_vt = Some(Box::new(move |vt| record.borrow_mut().push(vt)));
    let mut screen = koemawm.lock_session();
    koemawm.chord(&[Keycode::new(29 + 8), KEY_LEFTALT, KEY_F4]);
    koemawm.roundtrip(&mut screen.client);
    assert_eq!(*switched.borrow(), [4]);
    assert!(
        !screen.client.events.keys.contains(&62),
        "the function key is not typed into the password"
    );
}
