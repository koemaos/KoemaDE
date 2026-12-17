//! The session lock. A lock screen asks for it; until it unlocks, only its
//! surfaces are shown and hear the user, over black, whether it lives or not.

mod common;

/// The key of the shortcut that closes a window.
const KEY_Q: Keycode = Keycode::new(16 + 8);

use common::{
    lock::{LockScreen, told},
    *,
};
use koema_comp::{query::answer, render::BackgroundEffects};
use serde_json::Value;
use smithay::input::keyboard::Keycode;
use smithay::{reexports::wayland_server::Resource, wayland::seat::WaylandFocus};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1};

/// The colour the test lock screen paints its surface.
const LOCK_SCREEN: (u8, u8, u8) = (0, 0, 255);

/// One frame of the first monitor, drawn as Koema Comp draws it.
fn frame(koema_comp: &mut Headless) -> Vec<u8> {
    render(
        koema_comp,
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
fn keyboard_on(koema_comp: &Headless) -> Option<u32> {
    let focus = koema_comp.state.seat.get_keyboard().unwrap().current_focus()?;
    Some(focus.wl_surface()?.id().protocol_id())
}

fn is_on_lock_screen(koema_comp: &Headless, screen: &LockScreen) -> bool {
    let surface = screen.surface.as_ref().unwrap();
    let server = koema_comp.server_surface(&screen.client, surface);
    let focus = koema_comp.state.seat.get_keyboard().unwrap().current_focus();
    focus.and_then(|f| f.wl_surface().map(|s| s.into_owned())) == Some(server)
}

fn command(koema_comp: &mut Headless, request: &str) -> Value {
    serde_json::from_slice(&answer(&mut koema_comp.state, request.as_bytes())).unwrap()
}

#[test]
fn locked_only_the_lock_screen_is_shown_and_hears_the_user_and_the_unlock_gives_the_session_back() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    let window = koema_comp.window(&app);
    assert_eq!(koema_comp.state.focused_window(), Some(window.clone()));
    koema_comp.motion(200.0, 200.0);
    koema_comp.roundtrip(&mut app.client);
    assert!(app.client.events.pointer_focus.is_some());

    // from the request on, before the lock screen draws anything: black, and nobody hears
    let mut screen = koema_comp.ask_for_lock();
    assert!(koema_comp.state.is_locked());
    assert_eq!(told(&screen.told), [""; 0], "not before a locked frame");
    assert_eq!(keyboard_on(&koema_comp), None);
    assert!(koema_comp.state.surface_under((200.0, 200.0).into()).is_none());
    koema_comp.roundtrip(&mut app.client);
    assert!(
        app.client.events.pointer_focus.is_none(),
        "the pointer left the window"
    );
    let image = frame(&mut koema_comp);
    assert_eq!(at(&image, 200, 200), (0, 0, 0), "the window is not drawn");
    assert_eq!(
        at(&image, 900, 600),
        (0, 0, 0),
        "nor Koema Comp's grey behind everything"
    );
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(
        told(&screen.told),
        ["locked"],
        "after a locked frame on every monitor"
    );

    koema_comp.show_lock_surface(&mut screen);
    assert_eq!(screen.size, (1280, 720), "the size of its monitor");
    assert!(is_on_lock_screen(&koema_comp, &screen));
    let image = frame(&mut koema_comp);
    assert_eq!(
        at(&image, 200, 200),
        LOCK_SCREEN,
        "the lock screen, over the window's place"
    );

    // the password goes to the lock screen, never to the app
    koema_comp.type_key(KEY_A);
    koema_comp.motion(210.0, 210.0);
    koema_comp.click(210.0, 210.0);
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(screen.client.events.keys, [KEY_A]);
    assert_eq!(screen.client.events.button_presses.len(), 1);
    assert!(app.client.events.keys.is_empty());
    assert!(app.client.events.button_presses.is_empty());
    assert!(
        is_on_lock_screen(&koema_comp, &screen),
        "a click focuses no window"
    );

    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window),
        "the keyboard is back where it was"
    );
    let image = frame(&mut koema_comp);
    assert_ne!(at(&image, 900, 600), (0, 0, 0));
    koema_comp.type_key(KEY_B);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.keys, [KEY_B]);
}

#[test]
fn nothing_that_gives_the_keyboard_away_takes_it_from_the_lock_screen() {
    let mut koema_comp = Headless::new();
    let mut first = koema_comp.open_app(400, 300);
    let screen = koema_comp.lock_session();
    assert!(is_on_lock_screen(&koema_comp, &screen));

    // a window that opens, a Painel that asks for the keyboard, the focused window closing
    let mut opened = koema_comp.open_app(300, 200);
    assert!(is_on_lock_screen(&koema_comp, &screen), "a new window");
    let mut shell = koema_comp.connect_shell();
    let interactive = zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand;
    let _painel = open_panel(&mut koema_comp, &mut shell, Layer::Top, interactive);
    assert!(is_on_lock_screen(&koema_comp, &screen), "a Painel");
    first.toplevel.destroy();
    first.xdg_surface.destroy();
    first.surface.destroy();
    koema_comp.roundtrip(&mut first.client);
    assert!(is_on_lock_screen(&koema_comp, &screen), "a window closing");

    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut opened]);
    koema_comp.roundtrip(&mut shell);
    assert!(opened.client.events.keys.is_empty());
    assert!(shell.events.keys.is_empty());

    // at the unlock, whoever was last given it and still lives
    let mut screen = screen;
    frame(&mut koema_comp);
    koema_comp.roundtrip(&mut screen.client);
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(keyboard_on(&koema_comp).is_some());
    assert!(!is_on_lock_screen(&koema_comp, &screen));
}

#[test]
fn locked_the_shortcuts_the_shell_and_the_socket_do_nothing_to_the_session() {
    let mut koema_comp = Headless::new();
    // `--screen-pictures-for-all-apps`: the lock, not the option, is what refuses the picture
    koema_comp.state.screen_pictures_for_all_apps = true;
    let mut app = koema_comp.open_app(400, 300);
    let (mut shell, koema_shell) = koema_comp.connect_shell_at(8);
    let mut screen = koema_comp.lock_session();

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    assert!(
        !koema_comp.state.quit_requested,
        "the shortcut that ends the session"
    );
    koema_shell.quit();
    koema_comp.roundtrip(&mut shell);
    assert!(
        !koema_comp.state.quit_requested,
        "the Koema Shell asking the same"
    );
    koema_comp.chord(&[KEY_LEFTALT, KEY_Q]);
    koema_comp.roundtrip(&mut app.client);
    assert!(!app.client.events.close_requested, "a window's shortcut");
    // and the keys of a refused shortcut are the lock screen's
    koema_comp.roundtrip(&mut screen.client);
    assert!(screen.client.events.keys.contains(&(KEY_Q.raw() - 8)));

    let refused = |reply: Value| reply["error"] == koema_comp::query::LOCKED;
    assert!(refused(command(&mut koema_comp, r#"{"query":"windows"}"#)));
    assert!(refused(command(
        &mut koema_comp,
        r#"{"query":"picture","path":"/tmp/x.ppm"}"#
    )));
    assert!(koema_comp.state.picture_asked.is_none());
    assert!(refused(command(&mut koema_comp, r#"{"query":"events"}"#)));
    assert!(refused(command(&mut koema_comp, r#"{"command":"close-window"}"#)));
    koema_comp.roundtrip(&mut app.client);
    assert!(!app.client.events.close_requested);
    // the idleness program turns the monitors off right after locking
    let reply = command(&mut koema_comp, r#"{"command":"power-off-monitors"}"#);
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(koema_comp.state.monitors_off());
    let reply = command(&mut koema_comp, r#"{"command":"power-on-monitors"}"#);
    assert_eq!(reply["ok"], Value::Null, "{reply}");

    frame(&mut koema_comp);
    koema_comp.roundtrip(&mut screen.client);
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    assert!(koema_comp.state.quit_requested, "unlocked, they work again");
}

#[test]
fn a_live_lock_screen_is_not_taken_over_and_a_dead_one_leaves_the_session_black_until_another_comes() {
    let mut koema_comp = Headless::new();
    let _app = koema_comp.open_app(400, 300);
    let mut screen = koema_comp.lock_session();
    frame(&mut koema_comp);
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(told(&screen.told), ["locked"]);

    // any app could otherwise lock over the lock screen and then unlock
    let mut intruder = koema_comp.ask_for_lock();
    assert_eq!(told(&intruder.told), ["finished"]);
    koema_comp.show_lock_surface(&mut intruder);
    assert!(intruder.surface.is_none(), "its surface is given no size");
    intruder.lock.destroy();
    koema_comp.roundtrip(&mut intruder.client);
    assert!(koema_comp.state.is_locked());
    assert!(is_on_lock_screen(&koema_comp, &screen));

    // the lock screen dies: locked still, black, nobody with the keyboard
    drop(screen);
    koema_comp.dispatch();
    koema_comp.dispatch();
    assert!(koema_comp.state.is_locked());
    assert_eq!(keyboard_on(&koema_comp), None);
    let image = frame(&mut koema_comp);
    assert_eq!(at(&image, 200, 200), (0, 0, 0));
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    assert!(!koema_comp.state.quit_requested);

    // and now another may lock, and unlock
    let mut second = koema_comp.lock_session();
    frame(&mut koema_comp);
    koema_comp.roundtrip(&mut second.client);
    assert_eq!(told(&second.told), ["locked"]);
    assert!(is_on_lock_screen(&koema_comp, &second));
    second.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut second.client);
    assert!(!koema_comp.state.is_locked());
}

#[test]
fn with_the_monitors_off_the_lock_screen_is_told_locked_without_a_frame() {
    let mut koema_comp = Headless::new();
    koema_comp.state.power_off_monitors().unwrap();
    let screen = koema_comp.ask_for_lock();
    assert_eq!(told(&screen.told), ["locked"]);
    assert!(koema_comp.state.monitors_off());
}

/// A lock surface is neither a window nor a layer surface: without its frame callbacks a lock
/// screen draws once and stops, and the hidden windows are asked for none.
#[test]
fn locked_the_lock_screen_is_asked_for_frames_and_the_hidden_windows_are_not() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let mut app = koema_comp.open_app(400, 300);
    let mut screen = koema_comp.lock_session();

    let of_the_app = Arc::new(AtomicBool::new(false));
    app.surface.frame(&app.client.qh, of_the_app.clone());
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let surface = screen.surface.clone().unwrap();
    let of_the_lock_screen = Arc::new(AtomicBool::new(false));
    surface.frame(&screen.client.qh, of_the_lock_screen.clone());
    surface.commit();
    koema_comp.roundtrip(&mut screen.client);

    koema_comp
        .state
        .send_frame_callbacks(&output, true, std::time::Instant::now());
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.roundtrip(&mut app.client);
    assert!(of_the_lock_screen.load(Ordering::SeqCst));
    assert!(!of_the_app.load(Ordering::SeqCst));
}

#[test]
fn locked_a_tap_of_super_opens_no_menu() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(koema_comp::Modifier::Super);
    let (mut shell, _outputs) = koema_comp.connect_shell_with_outputs();
    koema_comp.chord(&[KEY_LEFTMETA]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.start_menus.len(), 1, "unlocked, it does");
    let _screen = koema_comp.lock_session();
    koema_comp.chord(&[KEY_LEFTMETA]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.start_menus.len(), 1);
}

/// What Koema Comp does when asked for the lock is handed to it; here it
/// counts.
fn counts_the_lock_requests(koema_comp: &mut Headless) -> std::rc::Rc<std::cell::Cell<u32>> {
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = asked.clone();
    koema_comp
        .state
        .set_lock_request(Some(Box::new(move || counted.set(counted.get() + 1))));
    asked
}

/// A configuration folder whose koema-comp.toml gives the lock the keys Mod + F9: the window mode,
/// which the tests run in, has no default for it.
fn lock_on_f9(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("koema-comp.toml"), "[shortcuts]\nlock = \"Mod+F9\"\n").unwrap();
    dir
}

const KEY_F9: Keycode = Keycode::new(67 + 8);

#[test]
fn the_shortcut_asks_for_the_lock_unlocked_locked_and_with_the_lock_screen_dead() {
    let mut koema_comp = Headless::new();
    koema_comp.state.load_config(&lock_on_f9("lock-shortcut"));
    // nothing to ask: as in a window of another session
    assert!(!koema_comp.state.can_lock());
    koema_comp.chord(&[KEY_LEFTALT, KEY_F9]);

    let asked = counts_the_lock_requests(&mut koema_comp);
    assert!(koema_comp.state.can_lock());
    koema_comp.chord(&[KEY_LEFTALT, KEY_F9]);
    assert_eq!(asked.get(), 1, "unlocked");

    let mut screen = koema_comp.lock_session();
    koema_comp.chord(&[KEY_LEFTALT, KEY_F9]);
    assert_eq!(
        asked.get(),
        2,
        "locked: the program that starts the lock screen decides"
    );
    koema_comp.roundtrip(&mut screen.client);
    assert!(
        !screen.client.events.keys.contains(&(KEY_F9.raw() - 8)),
        "the shortcut's key is not typed into the password"
    );

    // the lock screen died: the shortcut is how the user brings another
    drop(screen);
    koema_comp.dispatch();
    koema_comp.dispatch();
    assert!(koema_comp.state.is_locked());
    koema_comp.chord(&[KEY_LEFTALT, KEY_F9]);
    assert_eq!(asked.get(), 3);

    koema_comp.state.set_lock_request(None);
    koema_comp.chord(&[KEY_LEFTALT, KEY_F9]);
    assert_eq!(asked.get(), 3, "taken back: nothing is asked");
}

#[test]
fn the_shell_is_told_whether_a_lock_will_be_answered_and_asks_for_it() {
    let mut koema_comp = Headless::new();
    let (mut old, old_shell) = koema_comp.connect_shell_at(8);
    let (mut shell, koema_shell) = koema_comp.connect_shell_at(9);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.lock_available, [0], "told once it binds");

    // asked for while nothing answers: nothing
    koema_shell.lock();
    koema_comp.roundtrip(&mut shell);

    let asked = counts_the_lock_requests(&mut koema_comp);
    koema_comp.dispatch();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.lock_available, [0, 1]);
    koema_comp.dispatch();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.lock_available, [0, 1], "not again while it stands");

    koema_shell.lock();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(asked.get(), 1);

    // the program that starts the lock screen is given up on
    koema_comp.state.set_lock_request(None);
    koema_comp.dispatch();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.lock_available, [0, 1, 0]);

    // a shell of before the lock is told nothing of it
    koema_comp.roundtrip(&mut old);
    assert!(old.events.lock_available.is_empty());
    drop(old_shell);
}

#[test]
fn the_shell_is_told_when_the_session_is_locked_from_the_request_and_when_it_is_not() {
    let mut koema_comp = Headless::new();
    let (mut old, _old_shell) = koema_comp.connect_shell_at(16);
    let (mut shell, _koema_shell) = koema_comp.connect_shell_at(17);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.session_locked, [0], "told once it binds");

    // from the request, before anything of the lock screen is drawn
    let mut screen = koema_comp.ask_for_lock();
    koema_comp.dispatch();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.session_locked, [0, 1]);
    koema_comp.show_lock_surface(&mut screen);
    koema_comp.dispatch();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.session_locked, [0, 1], "once");

    // told `locked` once drawn, and then it may unlock
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koema_comp.roundtrip(&mut screen.client);
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    koema_comp.dispatch();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.session_locked, [0, 1, 0]);

    // a shell of before it is told nothing of it
    koema_comp.roundtrip(&mut old);
    assert!(old.events.session_locked.is_empty());
}

/// A lock screen that draws nothing is told `locked` all the same, within
/// a second, and the session is black meanwhile and after.
#[test]
fn a_lock_screen_that_draws_nothing_is_told_locked_within_a_second() {
    use std::time::{Duration, Instant};
    let mut event_loop = smithay::reexports::calloop::EventLoop::<koema_comp::State>::try_new().unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_loop_handle(event_loop.handle());
    let _app = koema_comp.open_app(400, 300);
    let asked = Instant::now();
    let mut screen = koema_comp.ask_for_lock();
    assert_eq!(told(&screen.told), [""; 0], "not before a frame, or the deadline");
    assert!(koema_comp.state.is_locked(), "hidden at the request");
    while told(&screen.told).is_empty() {
        assert!(asked.elapsed() < Duration::from_secs(5));
        event_loop
            .dispatch(Some(Duration::from_millis(20)), &mut koema_comp.state)
            .unwrap();
        koema_comp.roundtrip(&mut screen.client);
    }
    assert_eq!(told(&screen.told), ["locked"]);
    assert!(
        asked.elapsed() >= Duration::from_millis(900),
        "{:?}",
        asked.elapsed()
    );
    let image = frame(&mut koema_comp);
    assert_eq!(at(&image, 640, 360), (0, 0, 0));
}

/// A monitor plugged in with the session locked shows nothing of it.
#[test]
fn a_monitor_plugged_in_with_the_session_locked_is_black() {
    let mut koema_comp = Headless::new();
    let _app = koema_comp.open_app(400, 300);
    let mut screen = koema_comp.lock_session();
    frame(&mut koema_comp);
    koema_comp.roundtrip(&mut screen.client);
    let first = koema_comp.output.clone();
    koema_comp.output = koema_comp.add_output(OUTPUT_SIZE);
    koema_comp.dispatch();
    assert!(koema_comp.state.is_locked());
    // `frame` draws `koema-comp.output`: the new one, which the lock screen has no surface on
    let image = frame(&mut koema_comp);
    for (x, y) in [(10, 10), (640, 360), (1270, 710)] {
        assert_eq!(at(&image, x, y), (0, 0, 0), "at ({x}, {y})");
    }
    koema_comp.output = first;
    assert!(
        is_on_lock_screen(&koema_comp, &screen),
        "the keyboard stays on the lock screen"
    );
}

/// Only the lock screen Koema Comp started is offered the lock; a window, the
/// Koema Shell and any other client are not, by the name of a program or by anything else.
#[test]
fn only_the_client_koema_comp_marked_as_the_lock_screen_is_offered_the_lock() {
    const GLOBAL: &str = "ext_session_lock_manager_v1";
    let mut koema_comp = Headless::new();
    let other = koema_comp.connect();
    assert!(!other.global_names().contains(&GLOBAL), "any client");
    let shell = koema_comp.connect_shell();
    assert!(!shell.global_names().contains(&GLOBAL), "the Koema Shell");
    let painel = koema_comp.connect_with(koema_comp::ClientState {
        may_inhibit_shortcuts: true,
        may_capture: true,
        ..Default::default()
    });
    assert!(
        !painel.global_names().contains(&GLOBAL),
        "a trusted client is not the lock screen"
    );
    let locker = koema_comp.connect_with(koema_comp::ClientState {
        is_locker: true,
        ..Default::default()
    });
    assert!(locker.global_names().contains(&GLOBAL), "the lock screen");
    assert!(!koema_comp.state.is_locked());
}

/// A notice of the Koema Shell, on the overlay layer, is shown over the
/// session and never over the lock screen.
#[test]
fn a_notice_on_the_overlay_layer_is_not_drawn_while_locked() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let _notice = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Overlay,
        zwlr_layer_surface_v1::KeyboardInteractivity::None,
    );
    let image = frame(&mut koema_comp);
    assert_eq!(at(&image, 100, 600), (0, 255, 0), "unlocked, it is shown");
    let _screen = koema_comp.lock_session();
    let image = frame(&mut koema_comp);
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
    let mut koema_comp = Headless::new();
    let switched = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = switched.clone();
    koema_comp.state.switch_vt = Some(Box::new(move |vt| record.borrow_mut().push(vt)));
    let mut screen = koema_comp.lock_session();
    koema_comp.chord(&[Keycode::new(29 + 8), KEY_LEFTALT, KEY_F4]);
    koema_comp.roundtrip(&mut screen.client);
    assert_eq!(*switched.borrow(), [4]);
    assert!(
        !screen.client.events.keys.contains(&62),
        "the function key is not typed into the password"
    );
}
