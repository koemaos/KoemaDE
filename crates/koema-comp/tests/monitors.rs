//! "Koema Comp sem tela": the monitors Koema Comp knows of, registered and removed as a mode's glue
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

fn geometry(koema_comp: &Headless, output: &Output) -> Option<Rectangle<i32, Logical>> {
    koema_comp.state.space.output_geometry(output)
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
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output((1920, 1080));

    assert_eq!(geometry(&koema_comp, &first), Some(rect(0, 0, 1280, 720)));
    assert_eq!(geometry(&koema_comp, &second), Some(rect(1280, 0, 1920, 1080)));
    assert_eq!(koema_comp.state.usable_area(&first), rect(0, 0, 1280, 720));
    assert_eq!(koema_comp.state.usable_area(&second), rect(1280, 0, 1920, 1080));
    assert_eq!(wl_outputs(&koema_comp.connect()), 2);
}

#[test]
fn a_removed_monitor_goes_away_and_the_ones_to_its_right_close_the_gap() {
    let mut koema_comp = Headless::new();
    let mut c = koema_comp.connect();
    let first = koema_comp.output.clone();
    let middle = koema_comp.add_output((1920, 1080));
    let right = koema_comp.add_output((800, 600));
    koema_comp.roundtrip(&mut c);
    assert_eq!(wl_outputs(&c), 3);

    koema_comp.state.remove_output(&middle);
    koema_comp.roundtrip(&mut c);

    let outputs: Vec<Output> = koema_comp.state.space.outputs().cloned().collect();
    assert_eq!(outputs, vec![first.clone(), right.clone()]);
    assert_eq!(geometry(&koema_comp, &first), Some(rect(0, 0, 1280, 720)));
    assert_eq!(geometry(&koema_comp, &right), Some(rect(1280, 0, 800, 600)));
    assert_eq!(wl_outputs(&c), 2, "the client is told the monitor went away");
    assert_eq!(wl_outputs(&koema_comp.connect()), 2);
}

#[test]
fn resizing_a_monitor_moves_the_ones_to_its_right() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output((800, 600));

    koema_comp.state.resize_output(&first, (1600, 900).into());

    assert_eq!(geometry(&koema_comp, &first), Some(rect(0, 0, 1600, 900)));
    assert_eq!(geometry(&koema_comp, &second), Some(rect(1600, 0, 800, 600)));
}

#[test]
fn windows_move_along_with_their_monitor() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    koema_comp.add_output((1280, 720));
    koema_comp.motion(1300.0, 10.0);
    let mut maximized = koema_comp.open_app(400, 300);
    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut maximized]);
    koema_comp.redraw_at_configured_size(&mut maximized);
    let floating = koema_comp.open_app(400, 300);
    koema_comp.place(&floating, 1380, 100);

    // the first monitor at once twice as wide, as when the Koema Comp window is maximized
    koema_comp.state.resize_output(&first, (2560, 720).into());
    koema_comp.sync(&mut [&mut maximized]);

    assert_eq!(koema_comp.geometry(&floating), rect(2660, 100, 400, 300));
    assert_eq!(maximized.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    assert_eq!(koema_comp.geometry(&maximized), rect(2560, 0, 1280, 720));
}

#[test]
fn monitors_are_laid_left_to_right_in_the_order_of_their_names() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let third = koema_comp.add_monitor("2", (1920, 1080));
    let second = koema_comp.add_monitor("1", (800, 600));

    assert_eq!(geometry(&koema_comp, &first), Some(rect(0, 0, 1280, 720)));
    assert_eq!(geometry(&koema_comp, &second), Some(rect(1280, 0, 800, 600)));
    assert_eq!(geometry(&koema_comp, &third), Some(rect(2080, 0, 1920, 1080)));
}

#[test]
fn a_new_window_opens_on_the_monitor_under_the_pointer() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output((1920, 1080));

    koema_comp.motion(1500.0, 500.0);
    let right = koema_comp.open_app(400, 300);
    // in the middle of the second monitor
    assert_eq!(koema_comp.geometry(&right), rect(2040, 390, 400, 300));

    koema_comp.motion(100.0, 100.0);
    let left = koema_comp.open_app(400, 300);
    assert_eq!(koema_comp.geometry(&left), rect(440, 210, 400, 300));
}

fn pointer(koema_comp: &Headless) -> Point<f64, Logical> {
    koema_comp.state.seat.get_pointer().unwrap().current_location()
}

#[test]
fn the_pointer_crosses_the_shared_edge_and_stays_inside_the_monitors() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output((1920, 1080));
    koema_comp.motion(1500.0, 500.0);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 1280, 0);

    koema_comp.motion(1270.0, 50.0);
    koema_comp.motion(1290.0, 50.0);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(pointer(&koema_comp), (1290.0, 50.0).into());
    assert_eq!(
        app.client.events.pointer_focus.as_ref(),
        Some(&app.surface),
        "the window on the second monitor gets the pointer"
    );

    // past every edge of the area the monitors cover, the pointer stops at it
    let outside = [(5000.0, 100.0), (100.0, 1000.0), (-50.0, -50.0), (2000.0, 5000.0)];
    for (x, y) in outside {
        koema_comp.motion(x, y);
        let at = pointer(&koema_comp);
        assert!(
            koema_comp.state.space.output_under(at).next().is_some(),
            "({x}, {y}) leaves the pointer at {at:?}, on no monitor"
        );
    }
    koema_comp.motion(5000.0, 100.0);
    let at = pointer(&koema_comp);
    assert!(at.x > 3199.0 && at.y == 100.0, "{at:?}");
    assert_eq!(koema_comp.state.space.output_under(at).next(), Some(&second));
    koema_comp.motion(100.0, 1000.0);
    let at = pointer(&koema_comp);
    assert!(at.x == 100.0 && at.y > 719.0 && at.y < 720.0, "{at:?}");
    koema_comp.motion(-50.0, -50.0);
    assert_eq!(pointer(&koema_comp), (0.0, 0.0).into());
}

/// A mouse or touchpad in the real session reports how far it moved, not where to.
fn moved_by(koema_comp: &mut Headless, dx: f64, dy: f64) -> Point<f64, Logical> {
    koema_comp.state.pointer_motion_relative((dx, dy).into(), time());
    pointer(koema_comp)
}

#[test]
fn a_mouse_moves_the_pointer_by_its_motion_across_monitors_and_stops_at_their_edges() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output((1920, 1080));
    koema_comp.motion(1500.0, 500.0);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 1280, 0);
    koema_comp.motion(100.0, 100.0);

    assert_eq!(moved_by(&mut koema_comp, 30.0, -20.5), (130.0, 79.5).into());
    assert_eq!(moved_by(&mut koema_comp, 1200.0, 0.0), (1330.0, 79.5).into());
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.pointer_focus.as_ref(),
        Some(&app.surface),
        "the window on the second monitor gets the pointer"
    );

    assert_eq!(moved_by(&mut koema_comp, -2000.0, -2000.0), (0.0, 0.0).into());
    let at = moved_by(&mut koema_comp, 9000.0, 0.0);
    assert!(at.x > 3199.0 && at.x < 3200.0 && at.y == 0.0, "{at:?}");
    assert_eq!(koema_comp.state.space.output_under(at).next(), Some(&second));
    // level with no part of the shorter first monitor, the pointer stops at the second's edge
    koema_comp.motion(1500.0, 1000.0);
    assert_eq!(moved_by(&mut koema_comp, -400.0, 0.0), (1280.0, 1000.0).into());
}

#[test]
fn a_window_belongs_to_the_monitor_holding_its_centre_and_is_maximized_there() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output((1920, 1080));
    let mut app = koema_comp.open_app(400, 300);

    // mostly on the second monitor: the centre, (1380, 150), is there
    koema_comp.place(&app, 1180, 0);
    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1920, 1080)));
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(koema_comp.geometry(&app), rect(1280, 0, 1920, 1080));

    koema_comp.chord(&[KEY_LEFTALT, KEY_DOWN]);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw(&mut app, 400, 300);
    // across the shared edge, centre (1200, 150) on the first monitor
    koema_comp.place(&app, 1000, 0);
    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(koema_comp.geometry(&app), rect(0, 0, 1280, 720));
}

#[test]
fn each_monitors_usable_area_leaves_out_only_the_bars_anchored_on_it() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output((1920, 1080));
    let mut left = koema_comp.connect();
    koema_comp.motion(100.0, 100.0);
    open_maximized_window(&mut koema_comp, &mut left);
    let mut right = koema_comp.connect();
    koema_comp.motion(1500.0, 100.0);
    open_maximized_window(&mut koema_comp, &mut right);
    assert_eq!(left.events.toplevel_sizes.last(), Some(&(1280, 720)));
    assert_eq!(right.events.toplevel_sizes.last(), Some(&(1920, 1080)));

    let mut shell = koema_comp.connect_shell();
    let on_second = shell.bind_output(1);
    open_bar_on(&mut koema_comp, &mut shell, Some(&on_second));
    koema_comp.roundtrip(&mut left);
    koema_comp.roundtrip(&mut right);

    let bar = BAR_HEIGHT as i32;
    assert_eq!(koema_comp.state.usable_area(&first), rect(0, 0, 1280, 720));
    assert_eq!(
        koema_comp.state.usable_area(&second),
        rect(1280, 0, 1920, 1080 - bar)
    );
    assert_eq!(left.events.toplevel_sizes.last(), Some(&(1280, 720)));
    assert_eq!(right.events.toplevel_sizes.last(), Some(&(1920, 1080 - bar)));
}

const EVDEV_LEFT: u32 = 105;
const EVDEV_RIGHT: u32 = 106;

#[test]
fn modifier_shift_and_an_arrow_send_the_active_window_to_the_neighbouring_monitor() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output((1920, 1080));
    let other = koema_comp.open_app(200, 200);
    koema_comp.place(&other, 0, 0);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    let send_right = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT];
    let send_left = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT];

    // the centre, (300, 250), keeps its place relative to the monitor: (1280 + 450, 375)
    koema_comp.chord(&send_right);
    assert_eq!(koema_comp.geometry(&app), rect(1530, 225, 400, 300));
    assert_eq!(
        koema_comp.geometry(&other),
        rect(0, 0, 200, 200),
        "only the active window"
    );

    koema_comp.chord(&send_right);
    assert_eq!(
        koema_comp.geometry(&app),
        rect(1530, 225, 400, 300),
        "no monitor further right: the window stays"
    );

    koema_comp.chord(&send_left);
    assert_eq!(koema_comp.geometry(&app), rect(100, 100, 400, 300));
    koema_comp.chord(&send_left);
    assert_eq!(koema_comp.geometry(&app), rect(100, 100, 400, 300));

    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw_at_configured_size(&mut app);
    koema_comp.chord(&send_right);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.toplevel_sizes.last(),
        Some(&(1920, 1080)),
        "a maximized window stays maximized, on the new monitor"
    );
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(koema_comp.geometry(&app), rect(1280, 0, 1920, 1080));

    koema_comp.chord(&send_left);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(koema_comp.geometry(&app), rect(0, 0, 1280, 720));

    let keys = &app.client.events.keys;
    assert!(
        !keys.contains(&EVDEV_LEFT) && !keys.contains(&EVDEV_RIGHT),
        "the arrows of the shortcut do not reach the app: {keys:?}"
    );
}

#[test]
fn with_no_monitor_windows_open_and_the_pointer_moves_without_taking_koema_comp_down() {
    let mut koema_comp = Headless::new();
    let only = koema_comp.output.clone();
    koema_comp.state.remove_output(&only);

    koema_comp.motion(300.0, 200.0);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.click(50.0, 50.0);
    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    koema_comp.sync(&mut [&mut app]);
    let mut maximized = koema_comp.connect();
    maximized.events.toplevel_sizes.clear();
    let wm_base: xdg_wm_base::XdgWmBase = maximized.bind(6);
    let compositor: wl_compositor::WlCompositor = maximized.bind(6);
    let surface = compositor.create_surface(&maximized.qh, ());
    let toplevel = wm_base
        .get_xdg_surface(&surface, &maximized.qh, ())
        .get_toplevel(&maximized.qh, ());
    toplevel.set_maximized();
    surface.commit();
    koema_comp.roundtrip(&mut maximized);

    assert_eq!(koema_comp.stacking().len(), 2, "both windows are kept");
    assert_eq!(koema_comp.geometry(&app).size, (400, 300).into());
}
