//! "koemaWM sem tela": the monitors koemaWM knows of, registered and removed as a mode's glue
//! does it.

mod common;

use smithay::{
    output::Output,
    utils::{Logical, Point, Rectangle},
};

use common::*;
use wayland_client::protocol::wl_compositor;
use wayland_protocols::xdg::shell::client::xdg_wm_base;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn geometry(koemawm: &Headless, output: &Output) -> Option<Rectangle<i32, Logical>> {
    koemawm.state.space.output_geometry(output)
}

/// How many monitors the client is told of.
fn wl_outputs(c: &TestClient) -> usize {
    c.global_names()
        .iter()
        .filter(|name| **name == "wl_output")
        .count()
}

#[test]
fn two_monitors_are_side_by_side_each_with_its_own_area() {
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    let second = koemawm.add_output((1920, 1080));

    assert_eq!(geometry(&koemawm, &first), Some(rect(0, 0, 1280, 720)));
    assert_eq!(geometry(&koemawm, &second), Some(rect(1280, 0, 1920, 1080)));
    assert_eq!(koemawm.state.usable_area(&first), rect(0, 0, 1280, 720));
    assert_eq!(koemawm.state.usable_area(&second), rect(1280, 0, 1920, 1080));
    assert_eq!(wl_outputs(&koemawm.connect()), 2);
}

#[test]
fn a_removed_monitor_goes_away_and_the_ones_to_its_right_close_the_gap() {
    let mut koemawm = Headless::new();
    let mut c = koemawm.connect();
    let first = koemawm.output.clone();
    let middle = koemawm.add_output((1920, 1080));
    let right = koemawm.add_output((800, 600));
    koemawm.roundtrip(&mut c);
    assert_eq!(wl_outputs(&c), 3);

    koemawm.state.remove_output(&middle);
    koemawm.roundtrip(&mut c);

    let outputs: Vec<Output> = koemawm.state.space.outputs().cloned().collect();
    assert_eq!(outputs, vec![first.clone(), right.clone()]);
    assert_eq!(geometry(&koemawm, &first), Some(rect(0, 0, 1280, 720)));
    assert_eq!(geometry(&koemawm, &right), Some(rect(1280, 0, 800, 600)));
    assert_eq!(wl_outputs(&c), 2, "the client is told the monitor went away");
    assert_eq!(wl_outputs(&koemawm.connect()), 2);
}

#[test]
fn resizing_a_monitor_moves_the_ones_to_its_right() {
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    let second = koemawm.add_output((800, 600));

    koemawm.state.resize_output(&first, (1600, 900).into());

    assert_eq!(geometry(&koemawm, &first), Some(rect(0, 0, 1600, 900)));
    assert_eq!(geometry(&koemawm, &second), Some(rect(1600, 0, 800, 600)));
}

#[test]
fn windows_move_along_with_their_monitor() {
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    koemawm.add_output((1280, 720));
    koemawm.motion(1300.0, 10.0);
    let mut maximized = koemawm.open_app(400, 300);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    koemawm.sync(&mut [&mut maximized]);
    koemawm.redraw_at_configured_size(&mut maximized);
    let floating = koemawm.open_app(400, 300);
    koemawm.place(&floating, 1380, 100);

    // the first monitor at once twice as wide, as when the koemaWM window is maximized
    koemawm.state.resize_output(&first, (2560, 720).into());
    koemawm.sync(&mut [&mut maximized]);

    assert_eq!(koemawm.geometry(&floating), rect(2660, 100, 400, 300));
    assert_eq!(maximized.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    assert_eq!(koemawm.geometry(&maximized), rect(2560, 0, 1280, 720));
}

#[test]
fn monitors_are_laid_left_to_right_in_the_order_of_their_names() {
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    let third = koemawm.add_monitor("2", (1920, 1080));
    let second = koemawm.add_monitor("1", (800, 600));

    assert_eq!(geometry(&koemawm, &first), Some(rect(0, 0, 1280, 720)));
    assert_eq!(geometry(&koemawm, &second), Some(rect(1280, 0, 800, 600)));
    assert_eq!(geometry(&koemawm, &third), Some(rect(2080, 0, 1920, 1080)));
}

#[test]
fn a_new_window_opens_on_the_monitor_under_the_pointer() {
    let mut koemawm = Headless::new();
    koemawm.add_output((1920, 1080));

    koemawm.motion(1500.0, 500.0);
    let right = koemawm.open_app(400, 300);
    assert_eq!(koemawm.geometry(&right), rect(1280, 0, 400, 300));

    koemawm.motion(100.0, 100.0);
    let left = koemawm.open_app(400, 300);
    assert_eq!(koemawm.geometry(&left), rect(0, 0, 400, 300));
}

fn pointer(koemawm: &Headless) -> Point<f64, Logical> {
    koemawm.state.seat.get_pointer().unwrap().current_location()
}

#[test]
fn the_pointer_crosses_the_shared_edge_and_stays_inside_the_monitors() {
    let mut koemawm = Headless::new();
    let second = koemawm.add_output((1920, 1080));
    koemawm.motion(1500.0, 500.0);
    let mut app = koemawm.open_app(400, 300);

    koemawm.motion(1270.0, 50.0);
    koemawm.motion(1290.0, 50.0);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(pointer(&koemawm), (1290.0, 50.0).into());
    assert_eq!(
        app.client.events.pointer_focus.as_ref(),
        Some(&app.surface),
        "the window on the second monitor gets the pointer"
    );

    // past every edge of the area the monitors cover, the pointer stops at it
    let outside = [(5000.0, 100.0), (100.0, 1000.0), (-50.0, -50.0), (2000.0, 5000.0)];
    for (x, y) in outside {
        koemawm.motion(x, y);
        let at = pointer(&koemawm);
        assert!(
            koemawm.state.space.output_under(at).next().is_some(),
            "({x}, {y}) leaves the pointer at {at:?}, on no monitor"
        );
    }
    koemawm.motion(5000.0, 100.0);
    let at = pointer(&koemawm);
    assert!(at.x > 3199.0 && at.y == 100.0, "{at:?}");
    assert_eq!(koemawm.state.space.output_under(at).next(), Some(&second));
    koemawm.motion(100.0, 1000.0);
    let at = pointer(&koemawm);
    assert!(at.x == 100.0 && at.y > 719.0 && at.y < 720.0, "{at:?}");
    koemawm.motion(-50.0, -50.0);
    assert_eq!(pointer(&koemawm), (0.0, 0.0).into());
}

/// A mouse or touchpad in the real session reports how far it moved, not where to.
fn moved_by(koemawm: &mut Headless, dx: f64, dy: f64) -> Point<f64, Logical> {
    koemawm.state.pointer_motion_relative((dx, dy).into(), time());
    pointer(koemawm)
}

#[test]
fn a_mouse_moves_the_pointer_by_its_motion_across_monitors_and_stops_at_their_edges() {
    let mut koemawm = Headless::new();
    let second = koemawm.add_output((1920, 1080));
    koemawm.motion(1500.0, 500.0);
    let mut app = koemawm.open_app(400, 300);
    koemawm.motion(100.0, 100.0);

    assert_eq!(moved_by(&mut koemawm, 30.0, -20.5), (130.0, 79.5).into());
    assert_eq!(moved_by(&mut koemawm, 1200.0, 0.0), (1330.0, 79.5).into());
    koemawm.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.pointer_focus.as_ref(),
        Some(&app.surface),
        "the window on the second monitor gets the pointer"
    );

    assert_eq!(moved_by(&mut koemawm, -2000.0, -2000.0), (0.0, 0.0).into());
    let at = moved_by(&mut koemawm, 9000.0, 0.0);
    assert!(at.x > 3199.0 && at.x < 3200.0 && at.y == 0.0, "{at:?}");
    assert_eq!(koemawm.state.space.output_under(at).next(), Some(&second));
    // level with no part of the shorter first monitor, the pointer stops at the second's edge
    koemawm.motion(1500.0, 1000.0);
    assert_eq!(moved_by(&mut koemawm, -400.0, 0.0), (1280.0, 1000.0).into());
}

#[test]
fn a_window_belongs_to_the_monitor_holding_its_centre_and_is_maximized_there() {
    let mut koemawm = Headless::new();
    koemawm.add_output((1920, 1080));
    let mut app = koemawm.open_app(400, 300);

    // mostly on the second monitor: the centre, (1380, 150), is there
    koemawm.place(&app, 1180, 0);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1920, 1080)));
    koemawm.redraw_at_configured_size(&mut app);
    assert_eq!(koemawm.geometry(&app), rect(1280, 0, 1920, 1080));

    koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]);
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw(&mut app, 400, 300);
    // across the shared edge, centre (1200, 150) on the first monitor
    koemawm.place(&app, 1000, 0);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    koemawm.redraw_at_configured_size(&mut app);
    assert_eq!(koemawm.geometry(&app), rect(0, 0, 1280, 720));
}

#[test]
fn each_monitors_usable_area_leaves_out_only_the_bars_anchored_on_it() {
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    let second = koemawm.add_output((1920, 1080));
    let mut left = koemawm.connect();
    koemawm.motion(100.0, 100.0);
    open_maximized_window(&mut koemawm, &mut left);
    let mut right = koemawm.connect();
    koemawm.motion(1500.0, 100.0);
    open_maximized_window(&mut koemawm, &mut right);
    assert_eq!(left.events.toplevel_sizes.last(), Some(&(1280, 720)));
    assert_eq!(right.events.toplevel_sizes.last(), Some(&(1920, 1080)));

    let mut shell = koemawm.connect_shell();
    let on_second = shell.bind_output(1);
    open_bar_on(&mut koemawm, &mut shell, Some(&on_second));
    koemawm.roundtrip(&mut left);
    koemawm.roundtrip(&mut right);

    let bar = BAR_HEIGHT as i32;
    assert_eq!(koemawm.state.usable_area(&first), rect(0, 0, 1280, 720));
    assert_eq!(
        koemawm.state.usable_area(&second),
        rect(1280, 0, 1920, 1080 - bar)
    );
    assert_eq!(left.events.toplevel_sizes.last(), Some(&(1280, 720)));
    assert_eq!(right.events.toplevel_sizes.last(), Some(&(1920, 1080 - bar)));
}

const EVDEV_LEFT: u32 = 105;
const EVDEV_RIGHT: u32 = 106;

#[test]
fn modifier_shift_and_an_arrow_send_the_active_window_to_the_neighbouring_monitor() {
    let mut koemawm = Headless::new();
    koemawm.add_output((1920, 1080));
    let other = koemawm.open_app(200, 200);
    let mut app = koemawm.open_app(400, 300);
    koemawm.place(&app, 100, 100);
    let send_right = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT];
    let send_left = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT];

    // the centre, (300, 250), keeps its place relative to the monitor: (1280 + 450, 375)
    koemawm.chord(&send_right);
    assert_eq!(koemawm.geometry(&app), rect(1530, 225, 400, 300));
    assert_eq!(
        koemawm.geometry(&other),
        rect(0, 0, 200, 200),
        "only the active window"
    );

    koemawm.chord(&send_right);
    assert_eq!(
        koemawm.geometry(&app),
        rect(1530, 225, 400, 300),
        "no monitor further right: the window stays"
    );

    koemawm.chord(&send_left);
    assert_eq!(koemawm.geometry(&app), rect(100, 100, 400, 300));
    koemawm.chord(&send_left);
    assert_eq!(koemawm.geometry(&app), rect(100, 100, 400, 300));

    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw_at_configured_size(&mut app);
    koemawm.chord(&send_right);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.toplevel_sizes.last(),
        Some(&(1920, 1080)),
        "a maximized window stays maximized, on the new monitor"
    );
    koemawm.redraw_at_configured_size(&mut app);
    assert_eq!(koemawm.geometry(&app), rect(1280, 0, 1920, 1080));

    koemawm.chord(&send_left);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    koemawm.redraw_at_configured_size(&mut app);
    assert_eq!(koemawm.geometry(&app), rect(0, 0, 1280, 720));

    let keys = &app.client.events.keys;
    assert!(
        !keys.contains(&EVDEV_LEFT) && !keys.contains(&EVDEV_RIGHT),
        "the arrows of the shortcut do not reach the app: {keys:?}"
    );
}

#[test]
fn with_no_monitor_windows_open_and_the_pointer_moves_without_taking_koemawm_down() {
    let mut koemawm = Headless::new();
    let only = koemawm.output.clone();
    koemawm.state.remove_output(&only);

    koemawm.motion(300.0, 200.0);
    let mut app = koemawm.open_app(400, 300);
    koemawm.click(50.0, 50.0);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    koemawm.sync(&mut [&mut app]);
    let mut maximized = koemawm.connect();
    maximized.events.toplevel_sizes.clear();
    let wm_base: xdg_wm_base::XdgWmBase = maximized.bind(6);
    let compositor: wl_compositor::WlCompositor = maximized.bind(6);
    let surface = compositor.create_surface(&maximized.qh, ());
    let toplevel = wm_base
        .get_xdg_surface(&surface, &maximized.qh, ())
        .get_toplevel(&maximized.qh, ());
    toplevel.set_maximized();
    surface.commit();
    koemawm.roundtrip(&mut maximized);

    assert_eq!(koemawm.stacking().len(), 2, "both windows are kept");
    assert_eq!(koemawm.geometry(&app).size, (400, 300).into());
}
