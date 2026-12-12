//! "koemaWM sem tela": monitors plugged in and out while koemaWM runs, their Áreas de
//! Trabalho going to a monitor that stays and back.

mod common;

use std::time::{Duration, Instant};

use smithay::{
    input::keyboard::Keycode,
    output::Output,
    utils::{Logical, Rectangle},
};

use common::*;
use wayland_client::protocol::{wl_compositor, wl_output};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1;

// xkb keycodes are evdev codes + 8
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);

const NEW: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
const NEXT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT];

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// Whether `app`'s window is on screen.
fn shown(koemawm: &Headless, app: &App) -> bool {
    let surface = koemawm.server_surface(&app.client, &app.surface);
    koemawm
        .state
        .space
        .elements()
        .any(|w| w.toplevel().unwrap().wl_surface() == &surface)
}

fn has_focus(app: &App) -> bool {
    app.client.events.keyboard_focus.as_ref() == Some(&app.surface)
}

/// The external monitor "ext" plugged in right of the first one, showing the second of its two
/// Áreas de Trabalho: `a` in the first, `b` (focused) in the second.
fn external_with_two(koemawm: &mut Headless) -> (Output, App, App) {
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.motion(1500.0, 100.0);
    let a = koemawm.open_app(400, 300);
    koemawm.place(&a, 1380, 100);
    koemawm.chord(&NEW);
    let b = koemawm.open_app(300, 200);
    koemawm.place(&b, 1480, 200);
    koemawm.click(1500.0, 250.0);
    assert_eq!(workspaces(koemawm, &external), (2, 1));
    (external, a, b)
}

#[test]
fn a_monitor_plugged_in_comes_right_of_the_others_with_one_area() {
    let mut koemawm = Headless::new();
    let mut c = koemawm.connect();
    let mut app = koemawm.open_app(400, 300);
    let external = koemawm.add_monitor("ext", (1920, 1080));
    koemawm.roundtrip(&mut c);
    koemawm.sync(&mut [&mut app]);

    assert_eq!(
        koemawm.state.space.output_geometry(&external),
        Some(rect(1280, 0, 1920, 1080))
    );
    assert_eq!(workspaces(&koemawm, &external), (1, 0));
    assert_eq!(c.global_names().iter().filter(|n| **n == "wl_output").count(), 2);
    assert!(has_focus(&app), "the focus stays where it was");
}

#[test]
fn a_removed_monitors_areas_go_whole_to_the_end_of_a_staying_ones_list() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let stays = koemawm.open_app(200, 200);
    let (external, mut a, mut b) = external_with_two(&mut koemawm);

    koemawm.state.remove_output(&external);
    koemawm.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        workspaces(&koemawm, &laptop),
        (3, 0),
        "the laptop still shows its own"
    );
    assert!(shown(&koemawm, &stays));
    assert!(!shown(&koemawm, &a) && !shown(&koemawm, &b));
    koemawm.chord(&NEXT);
    koemawm.sync(&mut [&mut a]);
    assert_eq!(
        koemawm.geometry(&a),
        rect(100, 100, 400, 300),
        "at its place on the monitor"
    );
    koemawm.chord(&NEXT);
    koemawm.sync(&mut [&mut b]);
    assert_eq!(koemawm.geometry(&b), rect(200, 200, 300, 200));
    assert!(has_focus(&b), "its active window again");
}

#[test]
fn the_surfaces_anchored_on_a_removed_monitor_are_closed() {
    let mut koemawm = Headless::new();
    let mut c = koemawm.connect();
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.roundtrip(&mut c);
    let laptop = c.bind_output(0);
    let laptop_bar = open_bar_on(&mut koemawm, &mut c, Some(&laptop));
    let mut shell = koemawm.connect();
    let output = shell.bind_output(1);
    let external_bar = open_bar_on(&mut koemawm, &mut shell, Some(&output));
    let mut late = koemawm.connect();
    let (name, _, _) = late
        .events
        .globals
        .iter()
        .filter(|g| g.1 == "wl_output")
        .nth(1)
        .cloned()
        .unwrap();

    koemawm.state.remove_output(&external);
    koemawm.roundtrip(&mut shell);
    koemawm.roundtrip(&mut c);

    assert_eq!(shell.events.layers_closed, 1);
    assert_eq!(c.events.layers_closed, 0, "the other monitor's bar stays");
    let layers = smithay::desktop::layer_map_for_output(&koemawm.output)
        .layers()
        .count();
    assert_eq!(layers, 1);
    drop((laptop_bar, external_bar));

    // a client binds the monitor before it reads that it went away, and asks for a bar on it:
    // it is not disconnected, and the bar is closed
    let output: wl_output::WlOutput = late.registry.bind(name, 4, &late.qh, ());
    let compositor: wl_compositor::WlCompositor = late.bind(6);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = late.bind(4);
    let surface = compositor.create_surface(&late.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        Some(&output),
        zwlr_layer_shell_v1::Layer::Top,
        "koema-taskbar".into(),
        &late.qh,
        (),
    );
    layer.set_size(100, BAR_HEIGHT);
    surface.commit();
    koemawm.roundtrip(&mut late);
    assert_eq!(late.events.layers_closed, 1);
}

#[test]
fn plugged_in_again_the_same_monitor_gets_back_the_areas_that_came_from_it() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let mut stays = koemawm.open_app(200, 200);
    let (external, mut a, mut b) = external_with_two(&mut koemawm);
    koemawm.state.remove_output(&external);
    // the laptop shows the one that came with b
    koemawm.chord(&NEXT);
    koemawm.chord(&NEXT);
    koemawm.sync(&mut [&mut b]);
    assert_eq!(workspaces(&koemawm, &laptop), (3, 2));
    assert!(has_focus(&b));

    let other = koemawm.add_monitor("other", OUTPUT_SIZE);
    assert_eq!(
        workspaces(&koemawm, &other),
        (1, 0),
        "another monitor gets a new one"
    );
    assert_eq!(workspaces(&koemawm, &laptop), (3, 2));
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.sync(&mut [&mut a, &mut b, &mut stays]);

    assert_eq!(workspaces(&koemawm, &laptop), (1, 0), "its own one again");
    assert!(shown(&koemawm, &stays));
    assert_eq!(
        workspaces(&koemawm, &external),
        (2, 1),
        "showing the one it showed"
    );
    assert_eq!(koemawm.geometry(&b), rect(1280 + 200, 200, 300, 200));
    assert!(!shown(&koemawm, &a));
    assert!(has_focus(&b), "the focus went along with its window");
    koemawm.chord(&PREVIOUS);
    koemawm.sync(&mut [&mut a]);
    assert_eq!(koemawm.geometry(&a), rect(1280 + 100, 100, 400, 300));
}

#[test]
fn the_left_of_two_monitors_plugged_in_again_is_on_the_left_again_with_its_windows() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    let mut app = koemawm.open_app(400, 300);
    koemawm.place(&app, 100, 100);

    koemawm.state.remove_output(&laptop);
    let laptop = koemawm.add_monitor("0", OUTPUT_SIZE);
    koemawm.sync(&mut [&mut app]);

    assert_eq!(
        koemawm.state.space.output_geometry(&laptop),
        Some(rect(0, 0, 1280, 720))
    );
    assert_eq!(
        koemawm.state.space.output_geometry(&external),
        Some(rect(1280, 0, 1280, 720))
    );
    assert_eq!(koemawm.geometry(&app), rect(100, 100, 400, 300), "back in place");

    // the neighbours are the ones on screen, whatever order they were plugged in
    koemawm.motion(1500.0, 100.0);
    let mut other = koemawm.open_app(300, 200);
    koemawm.place(&other, 1280 + 200, 200);
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    koemawm.sync(&mut [&mut other]);
    assert_eq!(
        koemawm.geometry(&other),
        rect(1280 + 200, 200, 300, 200),
        "no monitor right of it"
    );
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT]);
    koemawm.sync(&mut [&mut other]);
    assert_eq!(koemawm.geometry(&other), rect(200, 200, 300, 200));
}

#[test]
fn a_larger_monitors_windows_stay_on_the_smaller_one_they_go_to_and_come_back_in_place() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let external = koemawm.add_monitor("ext", (1920, 1080));
    koemawm.add_monitor("right", (800, 600));
    koemawm.motion(1300.0, 10.0);
    let mut app = koemawm.open_app(300, 200);
    koemawm.place(&app, 1280 + 1500, 800);

    koemawm.state.remove_output(&external);
    koemawm.motion(10.0, 10.0);
    koemawm.chord(&NEXT);
    koemawm.sync(&mut [&mut app]);
    // its centre at the same place relative to the monitor
    assert_eq!(koemawm.geometry(&app), rect(950, 500, 300, 200));
    assert_eq!(koemawm.state.output_of(&koemawm.window(&app)), Some(laptop));

    koemawm.add_monitor("ext", (1920, 1080));
    koemawm.sync(&mut [&mut app]);
    assert_eq!(
        koemawm.geometry(&app),
        rect(1280 + 1500, 800, 300, 200),
        "between the two again"
    );
}

#[test]
fn a_maximized_window_fills_the_monitor_it_goes_to_and_the_one_it_comes_back_to() {
    let mut koemawm = Headless::new();
    let external = koemawm.add_monitor("ext", (1920, 1080));
    koemawm.add_monitor("right", (800, 600));
    koemawm.motion(1300.0, 10.0);
    let mut app = koemawm.open_app(400, 300);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw_at_configured_size(&mut app);
    assert_eq!(koemawm.geometry(&app), rect(1280, 0, 1920, 1080));

    koemawm.state.remove_output(&external);
    koemawm.motion(10.0, 10.0);
    koemawm.chord(&NEXT);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    koemawm.redraw_at_configured_size(&mut app);
    assert_eq!(koemawm.geometry(&app), rect(0, 0, 1280, 720));

    koemawm.add_monitor("ext", (1920, 1080));
    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1920, 1080)));
    koemawm.redraw_at_configured_size(&mut app);
    assert_eq!(koemawm.geometry(&app), rect(1280, 0, 1920, 1080));
}

#[test]
fn a_window_dragged_when_its_monitor_goes_is_let_go() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let (external, mut a, mut b) = external_with_two(&mut koemawm);
    koemawm
        .state
        .key(KEY_LEFTALT, smithay::backend::input::KeyState::Pressed, time());
    koemawm.motion(1500.0, 250.0);
    koemawm.press(koemawm::BTN_LEFT);

    koemawm.state.remove_output(&external);
    koemawm.motion(600.0, 300.0);
    koemawm.release(koemawm::BTN_LEFT);
    koemawm
        .state
        .key(KEY_LEFTALT, smithay::backend::input::KeyState::Released, time());
    koemawm.sync(&mut [&mut a, &mut b]);

    assert!(!shown(&koemawm, &b), "it stays in its Área de Trabalho");
    assert_eq!(workspaces(&koemawm, &laptop), (3, 0));
}

#[test]
fn with_no_monitor_koemawm_keeps_the_windows_until_one_comes() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let mut a = koemawm.open_app(400, 300);
    koemawm.place(&a, 100, 100);
    koemawm.chord(&NEW);
    let mut b = koemawm.open_app(300, 200);
    koemawm.place(&b, 200, 200);

    koemawm.state.remove_output(&laptop);
    koemawm.motion(300.0, 200.0);
    let mut c = koemawm.open_app(200, 100);
    koemawm.chord(&NEXT);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(!shown(&koemawm, &a) && !shown(&koemawm, &b));

    // another monitor than the one that went away
    let monitor = koemawm.add_monitor("other", (1920, 1080));
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        workspaces(&koemawm, &monitor),
        (2, 1),
        "showing the one shown last"
    );
    assert!(shown(&koemawm, &b) && shown(&koemawm, &c));
    // its centre from (350, 300) on 1280 x 720 to (525, 450) on 1920 x 1080
    assert_eq!(koemawm.geometry(&b), rect(375, 350, 300, 200));
    koemawm.click(1900.0, 1000.0);
    koemawm.chord(&PREVIOUS);
    koemawm.sync(&mut [&mut a]);
    assert!(shown(&koemawm, &a) && !shown(&koemawm, &b));
}

#[test]
fn the_focus_and_the_pointer_stay_on_a_monitor_that_is_there() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let mut back = koemawm.open_app(200, 200);
    let mut front = koemawm.open_app(200, 200);
    koemawm.place(&front, 300, 0);
    let (external, mut a, mut b) = external_with_two(&mut koemawm);

    // the focused window on the monitor that goes, the pointer over it
    koemawm.state.remove_output(&external);
    koemawm.sync(&mut [&mut a, &mut b, &mut front, &mut back]);
    let pointer = koemawm.state.seat.get_pointer().unwrap().current_location();
    assert_eq!(koemawm.state.space.output_under(pointer).next(), Some(&laptop));
    assert!(has_focus(&front), "the front window of the pointer's monitor");

    // the focused window on a monitor that stays
    let external = koemawm.add_monitor("other", OUTPUT_SIZE);
    koemawm.click(50.0, 50.0);
    koemawm.motion(1500.0, 100.0);
    koemawm.state.remove_output(&external);
    koemawm.sync(&mut [&mut front, &mut back]);
    assert!(has_focus(&back));
    let pointer = koemawm.state.seat.get_pointer().unwrap().current_location();
    assert!(pointer.x < 1280.0, "{pointer:?}");
}

#[test]
fn a_removed_monitors_held_back_frame_callbacks_are_never_due_again() {
    let mut koemawm = Headless::new();
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    let start = Instant::now();
    assert_eq!(koemawm.state.send_frame_callbacks(&external, true, start), None);
    let held_back = start + Duration::from_millis(1);
    assert!(
        koemawm
            .state
            .send_frame_callbacks(&external, false, held_back)
            .is_some(),
        "held back: a timer calls again"
    );

    koemawm.state.remove_output(&external);
    // the timer's calls, from when it fires on
    for ms in [17, 18] {
        let now = start + Duration::from_millis(ms);
        assert_eq!(
            koemawm.state.send_frame_callbacks(&external, false, now),
            None,
            "{ms} ms"
        );
    }
}

/// A window whose centre is past the left edge of every monitor, on the Área de Trabalho the
/// monitor that stays shows again when the left one comes back: that one is not ready yet when
/// the window gets the focus, which must not take koemaWM down.
#[test]
fn a_window_focused_over_a_monitor_coming_back_before_its_areas_do() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.state.remove_output(&laptop);
    let mut app = koemawm.open_app(400, 300);
    koemawm.place(&app, -300, 100);
    koemawm.click(50.0, 200.0);
    assert!(has_focus(&app));
    // the laptop's own Área, which went to the other monitor
    koemawm.chord(&NEXT);
    assert_eq!(workspaces(&koemawm, &external), (2, 1));

    koemawm.add_monitor("0", OUTPUT_SIZE);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(workspaces(&koemawm, &external), (1, 0));
    assert_eq!(koemawm.geometry(&app), rect(1280 - 300, 100, 400, 300));
}

const SEND_RIGHT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT];
const SEND_LEFT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT];

/// A monitor at scale 2 (1920x1080 logical) with a smaller one at scale 1 (1280x800) to its right.
fn big_and_small(koemawm: &mut Headless) {
    let first = koemawm.output.clone();
    koemawm.add_monitor("small", (1280, 800));
    koemawm.state.change_output_mode(
        &first,
        smithay::output::Mode {
            size: (3840, 2160).into(),
            refresh: 60_000,
        },
    );
    koemawm.state.set_output_scale(&first, 2.0);
}

/// A floating window of `size` at `at`, the pointer at `pointer`, sent one monitor over by
/// the shortcut `chord`; where it is after.
fn sent(
    koemawm: &mut Headless,
    size: (i32, i32),
    at: (i32, i32),
    pointer: (f64, f64),
    chord: &[Keycode],
) -> Rectangle<i32, Logical> {
    koemawm.motion(pointer.0, pointer.1);
    let mut app = koemawm.open_app(size.0, size.1);
    koemawm.place(&app, at.0, at.1);
    koemawm.sync(&mut [&mut app]);
    koemawm.chord(chord);
    koemawm.sync(&mut [&mut app]);
    koemawm.geometry(&app)
}

#[test]
fn a_window_from_the_left_of_a_big_monitor_arrives_whole_on_a_smaller_one() {
    let mut koemawm = Headless::new();
    big_and_small(&mut koemawm);
    let at = sent(&mut koemawm, (640, 400), (0, 0), (100.0, 100.0), &SEND_RIGHT);
    assert_eq!(at.size.w, 640);
    assert!(rect(1920, 0, 1280, 800).contains_rect(at), "{at:?}");
}

#[test]
fn a_window_from_the_right_of_a_big_monitor_arrives_whole_on_a_smaller_one() {
    let mut koemawm = Headless::new();
    big_and_small(&mut koemawm);
    let at = sent(
        &mut koemawm,
        (640, 400),
        (1280, 680),
        (1400.0, 700.0),
        &SEND_RIGHT,
    );
    assert!(rect(1920, 0, 1280, 800).contains_rect(at), "{at:?}");
}

#[test]
fn a_window_from_a_small_monitor_arrives_whole_on_a_bigger_one() {
    let mut koemawm = Headless::new();
    big_and_small(&mut koemawm);
    let at = sent(
        &mut koemawm,
        (640, 400),
        (1920 + 640, 400),
        (2000.0, 100.0),
        &SEND_LEFT,
    );
    assert!(rect(0, 0, 1920, 1080).contains_rect(at), "{at:?}");
}

#[test]
fn a_window_bigger_than_the_monitor_it_is_sent_to_has_its_corner_inside() {
    let mut koemawm = Headless::new();
    big_and_small(&mut koemawm);
    let at = sent(&mut koemawm, (1500, 900), (200, 100), (100.0, 100.0), &SEND_RIGHT);
    assert!(at.loc.x >= 1920 && at.loc.y >= 0, "{at:?}");
    assert!(at.loc.x < 3200 && at.loc.y < 800, "{at:?}");
}
