//! "Koema Comp sem tela": the keyboard gesture for the taskbar, which Koema Comp
//! tells the Koema Shell through `koema_shell_v1`, and the keyboard it then gives the taskbar.

mod common;

use koema_comp::BTN_LEFT;
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::input::keyboard::Keycode;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

use common::*;

const KEY_B: Keycode = Keycode::new(48 + 8);
const KEY_X: Keycode = Keycode::new(45 + 8);
// evdev codes, as the clients receive them
const ALT: u32 = 56;
const X: u32 = 45;

/// The taskbar asks for the keyboard, as the Koema Shell does once told.
fn ask(koema_comp: &mut Headless, shell: &mut TestClient, bar: &Bar, interactivity: KeyboardInteractivity) {
    bar.layer.set_keyboard_interactivity(interactivity);
    bar.surface.commit();
    koema_comp.roundtrip(shell);
}

#[test]
fn the_gesture_asks_the_shell_and_the_taskbar_then_takes_the_keyboard_and_gives_it_back() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output(OUTPUT_SIZE);
    let (mut shell, outputs) = koema_comp.connect_shell_with_outputs_at(12);
    let bar = open_bar_on(&mut koema_comp, &mut shell, Some(&outputs[1]));
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.place(&app, OUTPUT_SIZE.0 + 100, 100);
    let window = koema_comp.window(&app);
    koema_comp.motion(10.0, 10.0);

    // the taskbar asking for the keyboard unasked gets nothing
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window.clone()),
        "not unasked"
    );
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::None);

    koema_comp.chord(&[KEY_LEFTALT, KEY_B]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        shell.events.taskbar_keyboards,
        [outputs[1].clone()],
        "the window's monitor"
    );
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(
        shell.events.keyboard_focus.as_ref(),
        Some(&bar.surface),
        "the taskbar has it"
    );
    koema_comp.chord(&[KEY_X]);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(shell.events.keys.last(), Some(&X), "X reaches the taskbar");
    assert_eq!(app.client.events.keys, [ALT], "B and X did not reach the app");

    // letting it go gives it back to the window
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::None);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window.clone()),
        "back to the window"
    );

    // the gesture again, with the taskbar holding the keyboard, gives it back, telling nothing
    koema_comp.chord(&[KEY_LEFTALT, KEY_B]);
    koema_comp.roundtrip(&mut shell);
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&bar.surface));
    koema_comp.chord(&[KEY_LEFTALT, KEY_B]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        shell.events.taskbar_keyboards.len(),
        2,
        "nothing told the second time"
    );
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window.clone()),
        "given back"
    );
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::None);

    // once only: asking again after letting go, unasked, gets nothing
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window),
        "the permission was used"
    );
}

/// The permission lasts a second: a taskbar that asks later gets nothing; one that still asked
/// from before, as a shell slow to forget, gets the keyboard at its next commit, no change needed.
#[test]
fn a_taskbar_gets_the_keyboard_only_within_a_second_of_the_gesture() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(12);
    let bar = open_bar(&mut koema_comp, &mut shell);
    let app = koema_comp.open_app(200, 100);
    let window = koema_comp.window(&app);

    koema_comp.chord(&[KEY_LEFTALT, KEY_B]);
    koema_comp.roundtrip(&mut shell);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window.clone()),
        "too late"
    );

    // still asking: the gesture, then a commit that changes nothing
    koema_comp.chord(&[KEY_LEFTALT, KEY_B]);
    koema_comp.roundtrip(&mut shell);
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&bar.surface));
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::None);
    assert_eq!(koema_comp.state.focused_window(), Some(window));
}

#[test]
fn a_click_on_the_taskbar_never_takes_the_keyboard() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(12);
    let bar = open_bar(&mut koema_comp, &mut shell);
    let app = koema_comp.open_app(200, 100);
    let window = koema_comp.window(&app);
    let y = f64::from(OUTPUT_SIZE.1) - f64::from(BAR_HEIGHT) / 2.0;
    koema_comp.click(300.0, y);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(koema_comp.state.focused_window(), Some(window.clone()));
    // nor while it asks for it, the gesture long past
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    koema_comp.click(300.0, y);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(koema_comp.state.focused_window(), Some(window));
    let _ = BTN_LEFT;
}

#[test]
fn locked_or_with_an_older_shell_the_gesture_does_nothing() {
    let mut koema_comp = Headless::new();
    let mut old = koema_comp.connect_shell();
    let _: KoemaShellV1 = old.bind(11);
    let _ = old.bind_output(0);
    koema_comp.roundtrip(&mut old);
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.chord(&[KEY_LEFTALT, KEY_B]);
    koema_comp.roundtrip(&mut old);
    assert!(
        old.events.taskbar_keyboards.is_empty(),
        "an older Koema Shell is not told"
    );
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keys, [ALT], "B never reached the app");
    drop(old);

    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(12);
    let _lock = koema_comp.lock_session();
    koema_comp.chord(&[KEY_LEFTALT, KEY_B]);
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.taskbar_keyboards.is_empty(), "nothing while locked");
}
