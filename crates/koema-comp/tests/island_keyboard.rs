//! "Koema Comp sem tela": the keyboard gesture for the Ilha, which Koema Comp tells the Koema Shell
//! through `koema_shell_v1` (version 19), the keyboard it then gives a bar of the Ilha, the
//! hand-over from one bar to the next, and the way back from a Painel to the bar it came from.

mod common;

use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::input::keyboard::Keycode;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
};

use common::*;

const KEY_B: Keycode = Keycode::new(48 + 8);
const KEY_X: Keycode = Keycode::new(45 + 8);
// evdev codes, as the clients receive them
const ALT: u32 = 56;
const SHIFT: u32 = 42;
const X: u32 = 45;

/// A bar of the Ilha, or the taskbar, asks for the keyboard, as the Koema Shell does once told.
fn ask(koema_comp: &mut Headless, shell: &mut TestClient, bar: &Bar, interactivity: KeyboardInteractivity) {
    bar.layer.set_keyboard_interactivity(interactivity);
    bar.surface.commit();
    koema_comp.roundtrip(shell);
}

/// The gesture: Mod+Shift+B, with Alt as the Mod of a window.
fn gesture(koema_comp: &mut Headless, shell: &mut TestClient) {
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_B]);
    koema_comp.roundtrip(shell);
}

fn holds(shell: &TestClient, bar: &Bar) -> bool {
    shell.events.keyboard_focus.as_ref() == Some(&bar.surface)
}

#[test]
fn the_gesture_asks_the_shell_and_a_bar_of_the_ilha_then_takes_the_keyboard_and_gives_it_back() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output(OUTPUT_SIZE);
    let (mut shell, outputs) = koema_comp.connect_shell_with_outputs_at(19);
    let bar = open_island_bar_on(&mut koema_comp, &mut shell, Some(&outputs[1]));
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.place(&app, OUTPUT_SIZE.0 + 100, 100);
    let window = koema_comp.window(&app);
    koema_comp.motion(10.0, 10.0);

    // the bar asking for the keyboard unasked gets nothing
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window.clone()),
        "not unasked"
    );
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::None);

    gesture(&mut koema_comp, &mut shell);
    assert_eq!(
        shell.events.island_keyboards,
        [outputs[1].clone()],
        "the window's monitor"
    );
    assert!(
        shell.events.taskbar_keyboards.is_empty(),
        "the taskbar's gesture is another"
    );
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert!(holds(&shell, &bar), "the bar has it");
    koema_comp.chord(&[KEY_X]);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(shell.events.keys.last(), Some(&X), "X reaches the bar");
    assert_eq!(
        app.client.events.keys,
        [ALT, SHIFT],
        "B and X did not reach the app"
    );

    // letting it go gives it back to the window
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::None);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window.clone()),
        "back to the window"
    );

    // the gesture again, with the bar holding the keyboard, gives it back, telling nothing
    gesture(&mut koema_comp, &mut shell);
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert!(holds(&shell, &bar));
    gesture(&mut koema_comp, &mut shell);
    assert_eq!(
        shell.events.island_keyboards.len(),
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

/// The permission lasts a second: a bar that asks later gets nothing.
#[test]
fn a_bar_of_the_ilha_gets_the_keyboard_only_within_a_second_of_the_gesture() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(19);
    let bar = open_island_bar_on(&mut koema_comp, &mut shell, None);
    let app = koema_comp.open_app(200, 100);
    let window = koema_comp.window(&app);

    gesture(&mut koema_comp, &mut shell);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert_eq!(koema_comp.state.focused_window(), Some(window), "too late");
}

/// The gesture of the taskbar gives a bar of the Ilha nothing, and the Ilha's gives the taskbar
/// nothing.
#[test]
fn each_gesture_gives_the_keyboard_only_to_its_own_bar() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(19);
    let island = open_island_bar_on(&mut koema_comp, &mut shell, None);
    let taskbar = open_bar(&mut koema_comp, &mut shell);
    let app = koema_comp.open_app(200, 100);
    let window = koema_comp.window(&app);

    gesture(&mut koema_comp, &mut shell);
    ask(
        &mut koema_comp,
        &mut shell,
        &taskbar,
        KeyboardInteractivity::OnDemand,
    );
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window.clone()),
        "not the taskbar"
    );
    ask(&mut koema_comp, &mut shell, &taskbar, KeyboardInteractivity::None);
    // the Ilha's permission is still good for the Ilha's bar
    ask(
        &mut koema_comp,
        &mut shell,
        &island,
        KeyboardInteractivity::OnDemand,
    );
    assert!(holds(&shell, &island));
    ask(&mut koema_comp, &mut shell, &island, KeyboardInteractivity::None);

    koema_comp.chord(&[KEY_LEFTALT, Keycode::new(48 + 8)]);
    koema_comp.roundtrip(&mut shell);
    ask(
        &mut koema_comp,
        &mut shell,
        &island,
        KeyboardInteractivity::OnDemand,
    );
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window),
        "not the Ilha's bar"
    );
}

#[test]
fn a_click_on_the_ilha_never_takes_the_keyboard() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(19);
    let bar = open_island_bar_on(&mut koema_comp, &mut shell, None);
    let app = koema_comp.open_app(200, 100);
    let window = koema_comp.window(&app);
    let x = f64::from(OUTPUT_SIZE.0) / 2.0;
    koema_comp.click(x, 28.0);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(koema_comp.state.focused_window(), Some(window.clone()));
    // nor while it asks for it, the gesture long past
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    koema_comp.click(x, 28.0);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(koema_comp.state.focused_window(), Some(window));
}

/// "Anda por todas": each bar is a surface of its own. A bar that starts asking while another
/// of the Ilha has the keyboard gets it; the first, letting go after, does not hand the keyboard
/// to the window; a bar that starts asking with no bar of the Ilha holding it gets nothing.
#[test]
fn the_keyboard_walks_from_one_bar_of_the_ilha_to_the_next_and_back_to_the_window() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(19);
    let first = open_island_bar_on(&mut koema_comp, &mut shell, None);
    let second = open_island_bar_on(&mut koema_comp, &mut shell, None);
    let mut app = koema_comp.open_app(200, 100);
    let window = koema_comp.window(&app);

    // asking with nobody holding it, and no gesture: nothing
    ask(
        &mut koema_comp,
        &mut shell,
        &second,
        KeyboardInteractivity::OnDemand,
    );
    assert_eq!(koema_comp.state.focused_window(), Some(window.clone()));
    ask(&mut koema_comp, &mut shell, &second, KeyboardInteractivity::None);

    gesture(&mut koema_comp, &mut shell);
    ask(
        &mut koema_comp,
        &mut shell,
        &first,
        KeyboardInteractivity::OnDemand,
    );
    assert!(holds(&shell, &first));

    // the next bar asks before the first lets go
    ask(
        &mut koema_comp,
        &mut shell,
        &second,
        KeyboardInteractivity::OnDemand,
    );
    assert!(holds(&shell, &second), "the second has it");
    ask(&mut koema_comp, &mut shell, &first, KeyboardInteractivity::None);
    assert!(
        holds(&shell, &second),
        "the first letting go leaves it where it is"
    );
    assert_eq!(koema_comp.state.focused_window(), None, "not the window's");

    // and back, the way a Shift+Tab goes
    ask(
        &mut koema_comp,
        &mut shell,
        &first,
        KeyboardInteractivity::OnDemand,
    );
    assert!(holds(&shell, &first), "the first again");
    ask(&mut koema_comp, &mut shell, &second, KeyboardInteractivity::None);
    assert!(holds(&shell, &first));

    // the one holding it lets go: the window that had it before the gesture gets it
    ask(&mut koema_comp, &mut shell, &first, KeyboardInteractivity::None);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window),
        "the window of before the gesture"
    );
    koema_comp.sync(&mut [&mut app]);
}

/// A Painel that opens from the bar with the keyboard takes it, and gives it back to the bar,
/// not the window, when it goes; the bar's own letting go then gives it to the window.
#[test]
fn a_painel_opened_from_the_ilha_gives_the_keyboard_back_to_the_bar_and_then_the_window() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(19);
    let bar = open_island_bar_on(&mut koema_comp, &mut shell, None);
    let app = koema_comp.open_app(200, 100);
    let window = koema_comp.window(&app);

    gesture(&mut koema_comp, &mut shell);
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    assert!(holds(&shell, &bar));

    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    assert!(holds(&shell, &panel), "the Painel has it");
    // the Painel's Esc: its surface goes
    panel.layer.destroy();
    panel.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    assert!(holds(&shell, &bar), "back to the bar");
    assert_eq!(koema_comp.state.focused_window(), None);

    // a second Painel, and this time the bar is given up first (a click on the desktop)
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    assert!(holds(&shell, &panel));
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::None);
    panel.layer.destroy();
    panel.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window.clone()),
        "a bar that no longer asks is not returned to"
    );

    // a Painel that does not come from the Ilha gives the keyboard to the window, as ever
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    assert!(holds(&shell, &panel));
    panel.layer.destroy();
    panel.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window),
        "from the window, to the window"
    );
}

/// The gesture again, with a Painel of the Ilha holding the keyboard, gives it back to the window
/// and not to the bar, which would have the keyboard from nobody.
#[test]
fn the_gesture_with_a_painel_of_the_ilha_open_gives_the_keyboard_to_the_window() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(19);
    let bar = open_island_bar_on(&mut koema_comp, &mut shell, None);
    let app = koema_comp.open_app(200, 100);
    let window = koema_comp.window(&app);

    gesture(&mut koema_comp, &mut shell);
    ask(&mut koema_comp, &mut shell, &bar, KeyboardInteractivity::OnDemand);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    assert!(holds(&shell, &panel));
    gesture(&mut koema_comp, &mut shell);
    assert_eq!(shell.events.island_keyboards.len(), 1, "nothing told");
    assert_eq!(koema_comp.state.focused_window(), Some(window));
}

#[test]
fn locked_or_with_an_older_shell_the_gesture_does_nothing() {
    let mut koema_comp = Headless::new();
    let mut old = koema_comp.connect_shell();
    let _: KoemaShellV1 = old.bind(18);
    let _ = old.bind_output(0);
    koema_comp.roundtrip(&mut old);
    let mut app = koema_comp.open_app(200, 100);
    gesture(&mut koema_comp, &mut old);
    assert!(
        old.events.island_keyboards.is_empty(),
        "an older Koema Shell is not told"
    );
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keys, [ALT, SHIFT], "B never reached the app");
    drop(old);

    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(19);
    let _lock = koema_comp.lock_session();
    gesture(&mut koema_comp, &mut shell);
    assert!(shell.events.island_keyboards.is_empty(), "nothing while locked");
}
