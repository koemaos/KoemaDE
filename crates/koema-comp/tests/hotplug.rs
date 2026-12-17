//! "Koema Comp sem tela": monitors plugged in and out while Koema Comp runs, their Áreas de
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
fn shown(koema_comp: &Headless, app: &App) -> bool {
    let surface = koema_comp.server_surface(&app.client, &app.surface);
    koema_comp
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
fn external_with_two(koema_comp: &mut Headless) -> (Output, App, App) {
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.motion(1500.0, 100.0);
    let a = koema_comp.open_app(400, 300);
    koema_comp.place(&a, 1380, 100);
    koema_comp.chord(&NEW);
    let b = koema_comp.open_app(300, 200);
    koema_comp.place(&b, 1480, 200);
    koema_comp.click(1500.0, 250.0);
    assert_eq!(workspaces(koema_comp, &external), (2, 1));
    (external, a, b)
}

#[test]
fn a_monitor_plugged_in_comes_right_of_the_others_with_one_area() {
    let mut koema_comp = Headless::new();
    let mut c = koema_comp.connect();
    let mut app = koema_comp.open_app(400, 300);
    let external = koema_comp.add_monitor("ext", (1920, 1080));
    koema_comp.roundtrip(&mut c);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(
        koema_comp.state.space.output_geometry(&external),
        Some(rect(1280, 0, 1920, 1080))
    );
    assert_eq!(workspaces(&koema_comp, &external), (1, 0));
    assert_eq!(c.global_names().iter().filter(|n| **n == "wl_output").count(), 2);
    assert!(has_focus(&app), "the focus stays where it was");
}

#[test]
fn a_removed_monitors_areas_go_whole_to_the_end_of_a_staying_ones_list() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let stays = koema_comp.open_app(200, 200);
    let (external, mut a, mut b) = external_with_two(&mut koema_comp);

    koema_comp.state.remove_output(&external);
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        workspaces(&koema_comp, &laptop),
        (3, 0),
        "the laptop still shows its own"
    );
    assert!(shown(&koema_comp, &stays));
    assert!(!shown(&koema_comp, &a) && !shown(&koema_comp, &b));
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(
        koema_comp.geometry(&a),
        rect(100, 100, 400, 300),
        "at its place on the monitor"
    );
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut b]);
    assert_eq!(koema_comp.geometry(&b), rect(200, 200, 300, 200));
    assert!(has_focus(&b), "its active window again");
}

#[test]
fn the_surfaces_anchored_on_a_removed_monitor_are_closed() {
    let mut koema_comp = Headless::new();
    let mut c = koema_comp.connect();
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.roundtrip(&mut c);
    let laptop = c.bind_output(0);
    let laptop_bar = open_bar_on(&mut koema_comp, &mut c, Some(&laptop));
    let mut shell = koema_comp.connect();
    let output = shell.bind_output(1);
    let external_bar = open_bar_on(&mut koema_comp, &mut shell, Some(&output));
    let mut late = koema_comp.connect();
    let (name, _, _) = late
        .events
        .globals
        .iter()
        .filter(|g| g.1 == "wl_output")
        .nth(1)
        .cloned()
        .unwrap();

    koema_comp.state.remove_output(&external);
    koema_comp.roundtrip(&mut shell);
    koema_comp.roundtrip(&mut c);

    assert_eq!(shell.events.layers_closed, 1);
    assert_eq!(c.events.layers_closed, 0, "the other monitor's bar stays");
    let layers = smithay::desktop::layer_map_for_output(&koema_comp.output)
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
    koema_comp.roundtrip(&mut late);
    assert_eq!(late.events.layers_closed, 1);
}

#[test]
fn plugged_in_again_the_same_monitor_gets_back_the_areas_that_came_from_it() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let mut stays = koema_comp.open_app(200, 200);
    let (external, mut a, mut b) = external_with_two(&mut koema_comp);
    koema_comp.state.remove_output(&external);
    // the laptop shows the one that came with b
    koema_comp.chord(&NEXT);
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut b]);
    assert_eq!(workspaces(&koema_comp, &laptop), (3, 2));
    assert!(has_focus(&b));

    let other = koema_comp.add_monitor("other", OUTPUT_SIZE);
    assert_eq!(
        workspaces(&koema_comp, &other),
        (1, 0),
        "another monitor gets a new one"
    );
    assert_eq!(workspaces(&koema_comp, &laptop), (3, 2));
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.sync(&mut [&mut a, &mut b, &mut stays]);

    assert_eq!(workspaces(&koema_comp, &laptop), (1, 0), "its own one again");
    assert!(shown(&koema_comp, &stays));
    assert_eq!(
        workspaces(&koema_comp, &external),
        (2, 1),
        "showing the one it showed"
    );
    assert_eq!(koema_comp.geometry(&b), rect(1280 + 200, 200, 300, 200));
    assert!(!shown(&koema_comp, &a));
    assert!(has_focus(&b), "the focus went along with its window");
    koema_comp.chord(&PREVIOUS);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(koema_comp.geometry(&a), rect(1280 + 100, 100, 400, 300));
}

#[test]
fn the_left_of_two_monitors_plugged_in_again_is_on_the_left_again_with_its_windows() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);

    koema_comp.state.remove_output(&laptop);
    let laptop = koema_comp.add_monitor("0", OUTPUT_SIZE);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(
        koema_comp.state.space.output_geometry(&laptop),
        Some(rect(0, 0, 1280, 720))
    );
    assert_eq!(
        koema_comp.state.space.output_geometry(&external),
        Some(rect(1280, 0, 1280, 720))
    );
    assert_eq!(
        koema_comp.geometry(&app),
        rect(100, 100, 400, 300),
        "back in place"
    );

    // the neighbours are the ones on screen, whatever order they were plugged in
    koema_comp.motion(1500.0, 100.0);
    let mut other = koema_comp.open_app(300, 200);
    koema_comp.place(&other, 1280 + 200, 200);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    koema_comp.sync(&mut [&mut other]);
    assert_eq!(
        koema_comp.geometry(&other),
        rect(1280 + 200, 200, 300, 200),
        "no monitor right of it"
    );
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT]);
    koema_comp.sync(&mut [&mut other]);
    assert_eq!(koema_comp.geometry(&other), rect(200, 200, 300, 200));
}

#[test]
fn a_larger_monitors_windows_stay_on_the_smaller_one_they_go_to_and_come_back_in_place() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let external = koema_comp.add_monitor("ext", (1920, 1080));
    koema_comp.add_monitor("right", (800, 600));
    koema_comp.motion(1300.0, 10.0);
    let mut app = koema_comp.open_app(300, 200);
    koema_comp.place(&app, 1280 + 1500, 800);

    koema_comp.state.remove_output(&external);
    koema_comp.motion(10.0, 10.0);
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut app]);
    // its centre at the same place relative to the monitor
    assert_eq!(koema_comp.geometry(&app), rect(950, 500, 300, 200));
    assert_eq!(koema_comp.state.output_of(&koema_comp.window(&app)), Some(laptop));

    koema_comp.add_monitor("ext", (1920, 1080));
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(
        koema_comp.geometry(&app),
        rect(1280 + 1500, 800, 300, 200),
        "between the two again"
    );
}

#[test]
fn a_maximized_window_fills_the_monitor_it_goes_to_and_the_one_it_comes_back_to() {
    let mut koema_comp = Headless::new();
    let external = koema_comp.add_monitor("ext", (1920, 1080));
    koema_comp.add_monitor("right", (800, 600));
    koema_comp.motion(1300.0, 10.0);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(koema_comp.geometry(&app), rect(1280, 0, 1920, 1080));

    koema_comp.state.remove_output(&external);
    koema_comp.motion(10.0, 10.0);
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(koema_comp.geometry(&app), rect(0, 0, 1280, 720));

    koema_comp.add_monitor("ext", (1920, 1080));
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1920, 1080)));
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(koema_comp.geometry(&app), rect(1280, 0, 1920, 1080));
}

#[test]
fn a_window_dragged_when_its_monitor_goes_is_let_go() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let (external, mut a, mut b) = external_with_two(&mut koema_comp);
    koema_comp
        .state
        .key(KEY_LEFTALT, smithay::backend::input::KeyState::Pressed, time());
    koema_comp.motion(1500.0, 250.0);
    koema_comp.press(koema_comp::BTN_LEFT);

    koema_comp.state.remove_output(&external);
    koema_comp.motion(600.0, 300.0);
    koema_comp.release(koema_comp::BTN_LEFT);
    koema_comp
        .state
        .key(KEY_LEFTALT, smithay::backend::input::KeyState::Released, time());
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert!(!shown(&koema_comp, &b), "it stays in its Área de Trabalho");
    assert_eq!(workspaces(&koema_comp, &laptop), (3, 0));
}

#[test]
fn with_no_monitor_koema_comp_keeps_the_windows_until_one_comes() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let mut a = koema_comp.open_app(400, 300);
    koema_comp.place(&a, 100, 100);
    koema_comp.chord(&NEW);
    let mut b = koema_comp.open_app(300, 200);
    koema_comp.place(&b, 200, 200);

    koema_comp.state.remove_output(&laptop);
    koema_comp.motion(300.0, 200.0);
    let mut c = koema_comp.open_app(200, 100);
    koema_comp.chord(&NEXT);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(!shown(&koema_comp, &a) && !shown(&koema_comp, &b));

    // another monitor than the one that went away
    let monitor = koema_comp.add_monitor("other", (1920, 1080));
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        workspaces(&koema_comp, &monitor),
        (2, 1),
        "showing the one shown last"
    );
    assert!(shown(&koema_comp, &b) && shown(&koema_comp, &c));
    // its centre from (350, 300) on 1280 x 720 to (525, 450) on 1920 x 1080
    assert_eq!(koema_comp.geometry(&b), rect(375, 350, 300, 200));
    koema_comp.click(1900.0, 1000.0);
    koema_comp.chord(&PREVIOUS);
    koema_comp.sync(&mut [&mut a]);
    assert!(shown(&koema_comp, &a) && !shown(&koema_comp, &b));
}

#[test]
fn the_focus_and_the_pointer_stay_on_a_monitor_that_is_there() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let mut back = koema_comp.open_app(200, 200);
    koema_comp.place(&back, 0, 0);
    let mut front = koema_comp.open_app(200, 200);
    koema_comp.place(&front, 300, 0);
    let (external, mut a, mut b) = external_with_two(&mut koema_comp);

    // the focused window on the monitor that goes, the pointer over it
    koema_comp.state.remove_output(&external);
    koema_comp.sync(&mut [&mut a, &mut b, &mut front, &mut back]);
    let pointer = koema_comp.state.seat.get_pointer().unwrap().current_location();
    assert_eq!(koema_comp.state.space.output_under(pointer).next(), Some(&laptop));
    assert!(has_focus(&front), "the front window of the pointer's monitor");

    // the focused window on a monitor that stays
    let external = koema_comp.add_monitor("other", OUTPUT_SIZE);
    koema_comp.click(50.0, 50.0);
    koema_comp.motion(1500.0, 100.0);
    koema_comp.state.remove_output(&external);
    koema_comp.sync(&mut [&mut front, &mut back]);
    assert!(has_focus(&back));
    let pointer = koema_comp.state.seat.get_pointer().unwrap().current_location();
    assert!(pointer.x < 1280.0, "{pointer:?}");
}

#[test]
fn a_removed_monitors_held_back_frame_callbacks_are_never_due_again() {
    let mut koema_comp = Headless::new();
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    let start = Instant::now();
    assert_eq!(
        koema_comp.state.send_frame_callbacks(&external, true, start),
        None
    );
    let held_back = start + Duration::from_millis(1);
    assert!(
        koema_comp
            .state
            .send_frame_callbacks(&external, false, held_back)
            .is_some(),
        "held back: a timer calls again"
    );

    koema_comp.state.remove_output(&external);
    // the timer's calls, from when it fires on
    for ms in [17, 18] {
        let now = start + Duration::from_millis(ms);
        assert_eq!(
            koema_comp.state.send_frame_callbacks(&external, false, now),
            None,
            "{ms} ms"
        );
    }
}

/// A window whose centre is past the left edge of every monitor, on the Área de Trabalho the
/// monitor that stays shows again when the left one comes back: that one is not ready yet when
/// the window gets the focus, which must not take Koema Comp down.
#[test]
fn a_window_focused_over_a_monitor_coming_back_before_its_areas_do() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.state.remove_output(&laptop);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, -300, 100);
    koema_comp.click(50.0, 200.0);
    assert!(has_focus(&app));
    // the laptop's own Área, which went to the other monitor
    koema_comp.chord(&NEXT);
    assert_eq!(workspaces(&koema_comp, &external), (2, 1));

    koema_comp.add_monitor("0", OUTPUT_SIZE);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(workspaces(&koema_comp, &external), (1, 0));
    assert_eq!(koema_comp.geometry(&app), rect(1280 - 300, 100, 400, 300));
}

const SEND_RIGHT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT];
const SEND_LEFT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT];

/// A monitor at scale 2 (1920x1080 logical) with a smaller one at scale 1 (1280x800) to its right.
fn big_and_small(koema_comp: &mut Headless) {
    let first = koema_comp.output.clone();
    koema_comp.add_monitor("small", (1280, 800));
    koema_comp.state.change_output_mode(
        &first,
        smithay::output::Mode {
            size: (3840, 2160).into(),
            refresh: 60_000,
        },
    );
    koema_comp.state.set_output_scale(&first, 2.0);
}

/// A floating window of `size` at `at`, the pointer at `pointer`, sent one monitor over by
/// the shortcut `chord`; where it is after.
fn sent(
    koema_comp: &mut Headless,
    size: (i32, i32),
    at: (i32, i32),
    pointer: (f64, f64),
    chord: &[Keycode],
) -> Rectangle<i32, Logical> {
    koema_comp.motion(pointer.0, pointer.1);
    let mut app = koema_comp.open_app(size.0, size.1);
    koema_comp.place(&app, at.0, at.1);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.chord(chord);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.geometry(&app)
}

#[test]
fn a_window_from_the_left_of_a_big_monitor_arrives_whole_on_a_smaller_one() {
    let mut koema_comp = Headless::new();
    big_and_small(&mut koema_comp);
    let at = sent(&mut koema_comp, (640, 400), (0, 0), (100.0, 100.0), &SEND_RIGHT);
    assert_eq!(at.size.w, 640);
    assert!(rect(1920, 0, 1280, 800).contains_rect(at), "{at:?}");
}

#[test]
fn a_window_from_the_right_of_a_big_monitor_arrives_whole_on_a_smaller_one() {
    let mut koema_comp = Headless::new();
    big_and_small(&mut koema_comp);
    let at = sent(
        &mut koema_comp,
        (640, 400),
        (1280, 680),
        (1400.0, 700.0),
        &SEND_RIGHT,
    );
    assert!(rect(1920, 0, 1280, 800).contains_rect(at), "{at:?}");
}

#[test]
fn a_window_from_a_small_monitor_arrives_whole_on_a_bigger_one() {
    let mut koema_comp = Headless::new();
    big_and_small(&mut koema_comp);
    let at = sent(
        &mut koema_comp,
        (640, 400),
        (1920 + 640, 400),
        (2000.0, 100.0),
        &SEND_LEFT,
    );
    assert!(rect(0, 0, 1920, 1080).contains_rect(at), "{at:?}");
}

#[test]
fn a_window_bigger_than_the_monitor_it_is_sent_to_has_its_corner_inside() {
    let mut koema_comp = Headless::new();
    big_and_small(&mut koema_comp);
    let at = sent(
        &mut koema_comp,
        (1500, 900),
        (200, 100),
        (100.0, 100.0),
        &SEND_RIGHT,
    );
    assert!(at.loc.x >= 1920 && at.loc.y >= 0, "{at:?}");
    assert!(at.loc.x < 3200 && at.loc.y < 800, "{at:?}");
}
