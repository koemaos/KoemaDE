//! "koemaWM sem tela": the keyboard gesture for the Menu Iniciar, which koemaWM tells the Koema
//! Shell through `koema_shell_v1`.

mod common;

use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use koemawm::{BTN_LEFT, Modifier};
use smithay::{backend::input::KeyState, input::keyboard::Keycode};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
};

use common::*;

const KEY_S: Keycode = Keycode::new(31 + 8);

// evdev codes, as the app receives them
const ALT: u32 = 56;
const META: u32 = 125;

#[test]
fn in_the_window_mode_alt_and_s_asks_for_the_menu_on_the_active_windows_monitor_and_alt_alone_reaches_the_app()
 {
    let mut koemawm = Headless::new();
    koemawm.add_output(OUTPUT_SIZE);
    let (mut shell, outputs) = koemawm.connect_shell_with_outputs();
    let mut app = koemawm.open_app(200, 100);
    koemawm.place(&app, OUTPUT_SIZE.0 + 100, 100);
    koemawm.motion(10.0, 10.0);

    koemawm.chord(&[KEY_LEFTALT, KEY_S]);
    koemawm.roundtrip(&mut shell);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(
        shell.events.start_menus,
        [outputs[1].clone()],
        "the window's monitor, not the pointer's"
    );
    assert_eq!(app.client.events.keys, [ALT], "S did not reach the app");
    assert_eq!(app.client.events.key_releases, [ALT], "nor did its release");

    koemawm.chord(&[KEY_LEFTALT]);
    koemawm.roundtrip(&mut shell);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(shell.events.start_menus.len(), 1, "Alt alone is not the gesture");
    assert_eq!(app.client.events.keys, [ALT, ALT], "it reaches the app");
}

#[test]
fn without_an_active_window_the_menu_is_asked_for_on_the_pointers_monitor() {
    let mut koemawm = Headless::new();
    koemawm.add_output(OUTPUT_SIZE);
    let (mut shell, outputs) = koemawm.connect_shell_with_outputs();
    koemawm.motion(f64::from(OUTPUT_SIZE.0) + 10.0, 10.0);

    koemawm.chord(&[KEY_LEFTALT, KEY_S]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.start_menus, [outputs[1].clone()]);
}

#[test]
fn without_a_koema_shell_that_hears_it_the_gesture_does_nothing() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    koemawm.chord(&[KEY_LEFTALT, KEY_S]);

    // a shell that went away
    let (gone, _) = koemawm.connect_shell_with_outputs();
    drop(gone);
    koemawm.dispatch();
    koemawm.chord(&[KEY_LEFTALT, KEY_S]);

    // one bound at the version before the event
    let mut old = koemawm.connect_shell();
    let _: KoemaShellV1 = old.bind(1);
    let _ = old.bind_output(0);
    koemawm.roundtrip(&mut old);
    koemawm.chord(&[KEY_LEFTALT, KEY_S]);
    koemawm.roundtrip(&mut old);
    assert!(old.events.start_menus.is_empty());

    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keys, [ALT, ALT, ALT], "S never reached the app");
}

#[test]
fn with_a_painel_holding_the_keyboard_the_gesture_is_koemawms_and_names_the_windows_monitor() {
    let mut koemawm = Headless::new();
    koemawm.add_output(OUTPUT_SIZE);
    let (mut shell, outputs) = koemawm.connect_shell_with_outputs();
    let app = koemawm.open_app(200, 100);
    koemawm.place(&app, OUTPUT_SIZE.0 + 100, 100);
    koemawm.motion(10.0, 10.0);
    // the Menu, open
    let panel = open_panel(
        &mut koemawm,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));

    koemawm.chord(&[KEY_LEFTALT, KEY_S]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.start_menus,
        [outputs[1].clone()],
        "once, on the monitor of the window the Painel gives the keyboard back to"
    );
    assert_eq!(shell.events.keys, [ALT], "S did not reach the Painel");
}

#[test]
fn in_the_real_session_a_tap_of_super_alone_asks_for_the_menu_and_super_in_a_shortcut_or_a_drag_does_not() {
    let mut koemawm = Headless::new();
    koemawm.state.set_modifier(Modifier::Super);
    let (mut shell, outputs) = koemawm.connect_shell_with_outputs();
    let mut app = koemawm.open_app(200, 100);
    koemawm.place(&app, 100, 100);
    let mut asked = |koemawm: &mut Headless| {
        koemawm.roundtrip(&mut shell);
        std::mem::take(&mut shell.events.start_menus)
    };

    koemawm.chord(&[KEY_LEFTMETA]);
    assert_eq!(asked(&mut koemawm), [outputs[0].clone()], "a tap");
    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keys, [META], "the app still sees Super");
    assert_eq!(app.client.events.key_releases, [META]);

    koemawm.state.key(KEY_LEFTMETA, KeyState::Pressed, time());
    koemawm.motion(150.0, 150.0);
    koemawm.press(BTN_LEFT);
    koemawm.motion(250.0, 200.0);
    koemawm.release(BTN_LEFT);
    koemawm.state.key(KEY_LEFTMETA, KeyState::Released, time());
    assert_eq!(
        koemawm.geometry(&app).loc,
        (200, 150).into(),
        "Super + drag moved it"
    );
    assert!(asked(&mut koemawm).is_empty(), "and asked for nothing");

    koemawm.chord(&[KEY_LEFTMETA, KEY_S]);
    assert!(asked(&mut koemawm).is_empty(), "Super + S is the app's");
    koemawm.chord(&[KEY_LEFTSHIFT, KEY_LEFTMETA]);
    assert!(asked(&mut koemawm).is_empty(), "Shift + Super is not Super alone");
    koemawm.chord(&[KEY_LEFTALT, KEY_S]);
    assert!(asked(&mut koemawm).is_empty(), "Alt + S is the window mode's");
    koemawm.chord(&[KEY_LEFTMETA, KEY_UP]);
    assert!(asked(&mut koemawm).is_empty(), "Super + Up is a shortcut");

    koemawm.chord(&[KEY_LEFTMETA]);
    assert_eq!(asked(&mut koemawm).len(), 1, "a tap after all that still counts");
}

/// From version 7 the Koema Shell is told the monitor the user is on, the
/// one the gesture above would name, once it can name it and whenever it is another one.
#[test]
fn the_shell_is_told_the_monitor_the_user_is_on_whenever_it_is_another_one() {
    let mut koemawm = Headless::new();
    koemawm.add_output(OUTPUT_SIZE);
    let mut old = koemawm.connect_shell();
    let _: KoemaShellV1 = old.bind(6);
    old.bind_output(0);
    let mut shell = koemawm.connect_shell();
    let _: KoemaShellV1 = shell.bind(7);
    koemawm.motion(10.0, 10.0);
    koemawm.roundtrip(&mut shell);
    assert!(
        shell.events.active_outputs.is_empty(),
        "not before it can name the monitor"
    );
    let outputs = [shell.bind_output(0), shell.bind_output(1)];
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.active_outputs,
        [outputs[0].clone()],
        "the pointer's, with no window"
    );

    koemawm.motion(f64::from(OUTPUT_SIZE.0) + 10.0, 10.0);
    koemawm.roundtrip(&mut shell);
    koemawm.motion(f64::from(OUTPUT_SIZE.0) + 20.0, 20.0);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.active_outputs[1..],
        [outputs[1].clone()],
        "once for each change"
    );

    // the active window's monitor, wherever the pointer is
    let mut app = koemawm.open_app(200, 100);
    koemawm.place(&app, 100, 100);
    koemawm.sync(&mut [&mut app]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.active_outputs[2..], [outputs[0].clone()]);

    koemawm.roundtrip(&mut old);
    assert!(
        old.events.active_outputs.is_empty(),
        "a shell bound at an older version hears none"
    );
}
