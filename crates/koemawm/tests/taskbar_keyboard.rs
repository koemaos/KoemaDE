//! "koemaWM sem tela": the keyboard gesture for the taskbar, which koemaWM
//! tells the Koema Shell through `koema_shell_v1`, and the keyboard it then gives the taskbar.

mod common;

use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use koemawm::BTN_LEFT;
use smithay::input::keyboard::Keycode;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

use common::*;

const KEY_B: Keycode = Keycode::new(48 + 8);
const KEY_X: Keycode = Keycode::new(45 + 8);
// evdev codes, as the clients receive them
const ALT: u32 = 56;
const X: u32 = 45;

/// The taskbar asks for the keyboard, as the Koema Shell does once told.
fn ask(koemawm: &mut Headless, shell: &mut TestClient, bar: &Bar, interactivity: KeyboardInteractivity) {
    bar.layer.set_keyboard_interactivity(interactivity);
    bar.surface.commit();
    koemawm.roundtrip(shell);
}

#[test]
fn the_gesture_asks_the_shell_and_the_taskbar_then_takes_the_keyboard_and_gives_it_back() {
    let mut koemawm = Headless::new();
    koemawm.add_output(OUTPUT_SIZE);
    let (mut shell, outputs) = koemawm.connect_shell_with_outputs_at(12);
    let bar = open_bar_on(&mut koemawm, &mut shell, Some(&outputs[1]));
    let mut app = koemawm.open_app(200, 100);
    koemawm.place(&app, OUTPUT_SIZE.0 + 100, 100);
    let window = koemawm.window(&app);
    koemawm.motion(10.0, 10.0);

    // the taskbar asking for the keyboard unasked gets nothing
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(
        koemawm.state.focused_window(),
        Some(window.clone()),
        "not unasked"
    );
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::None);

    koemawm.chord(&[KEY_LEFTALT, KEY_B]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.taskbar_keyboards,
        [outputs[1].clone()],
        "the window's monitor"
    );
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(
        shell.events.keyboard_focus.as_ref(),
        Some(&bar.surface),
        "the taskbar has it"
    );
    koemawm.chord(&[KEY_X]);
    koemawm.roundtrip(&mut shell);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(shell.events.keys.last(), Some(&X), "X reaches the taskbar");
    assert_eq!(app.client.events.keys, [ALT], "B and X did not reach the app");

    // letting it go gives it back to the window
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::None);
    assert_eq!(
        koemawm.state.focused_window(),
        Some(window.clone()),
        "back to the window"
    );

    // the gesture again, with the taskbar holding the keyboard, gives it back, telling nothing
    koemawm.chord(&[KEY_LEFTALT, KEY_B]);
    koemawm.roundtrip(&mut shell);
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&bar.surface));
    koemawm.chord(&[KEY_LEFTALT, KEY_B]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.taskbar_keyboards.len(),
        2,
        "nothing told the second time"
    );
    assert_eq!(koemawm.state.focused_window(), Some(window.clone()), "given back");
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::None);

    // once only: asking again after letting go, unasked, gets nothing
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(
        koemawm.state.focused_window(),
        Some(window),
        "the permission was used"
    );
}

/// The permission lasts a second: a taskbar that asks later gets nothing; one that still asked
/// from before, as a shell slow to forget, gets the keyboard at its next commit, no change needed.
#[test]
fn a_taskbar_gets_the_keyboard_only_within_a_second_of_the_gesture() {
    let mut koemawm = Headless::new();
    let (mut shell, _) = koemawm.connect_shell_with_outputs_at(12);
    let bar = open_bar(&mut koemawm, &mut shell);
    let app = koemawm.open_app(200, 100);
    let window = koemawm.window(&app);

    koemawm.chord(&[KEY_LEFTALT, KEY_B]);
    koemawm.roundtrip(&mut shell);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(koemawm.state.focused_window(), Some(window.clone()), "too late");

    // still asking: the gesture, then a commit that changes nothing
    koemawm.chord(&[KEY_LEFTALT, KEY_B]);
    koemawm.roundtrip(&mut shell);
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&bar.surface));
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::None);
    assert_eq!(koemawm.state.focused_window(), Some(window));
}

#[test]
fn a_click_on_the_taskbar_never_takes_the_keyboard() {
    let mut koemawm = Headless::new();
    let (mut shell, _) = koemawm.connect_shell_with_outputs_at(12);
    let bar = open_bar(&mut koemawm, &mut shell);
    let app = koemawm.open_app(200, 100);
    let window = koemawm.window(&app);
    let y = f64::from(OUTPUT_SIZE.1) - f64::from(BAR_HEIGHT) / 2.0;
    koemawm.click(300.0, y);
    koemawm.roundtrip(&mut shell);
    assert_eq!(koemawm.state.focused_window(), Some(window.clone()));
    // nor while it asks for it, the gesture long past
    ask(&mut koemawm, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    koemawm.click(300.0, y);
    koemawm.roundtrip(&mut shell);
    assert_eq!(koemawm.state.focused_window(), Some(window));
    let _ = BTN_LEFT;
}

#[test]
fn locked_or_with_an_older_shell_the_gesture_does_nothing() {
    let mut koemawm = Headless::new();
    let mut old = koemawm.connect_shell();
    let _: KoemaShellV1 = old.bind(11);
    let _ = old.bind_output(0);
    koemawm.roundtrip(&mut old);
    let mut app = koemawm.open_app(200, 100);
    koemawm.chord(&[KEY_LEFTALT, KEY_B]);
    koemawm.roundtrip(&mut old);
    assert!(
        old.events.taskbar_keyboards.is_empty(),
        "an older Koema Shell is not told"
    );
    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keys, [ALT], "B never reached the app");
    drop(old);

    let (mut shell, _) = koemawm.connect_shell_with_outputs_at(12);
    let _lock = koemawm.lock_session();
    koemawm.chord(&[KEY_LEFTALT, KEY_B]);
    koemawm.roundtrip(&mut shell);
    assert!(shell.events.taskbar_keyboards.is_empty(), "nothing while locked");
}
