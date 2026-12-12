//! "koemaWM sem tela": the Áreas de Trabalho of each monitor, switched by shortcut.

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use koemawm::{BTN_LEFT, Modifier, render::BackgroundEffects, workspaces::WindowMode};
use smithay::{
    backend::input::KeyState, desktop::layer_map_for_output, input::keyboard::Keycode,
    reexports::wayland_server::protocol::wl_surface::WlSurface as ServerSurface, utils::Rectangle,
};
use wayland_client::protocol::wl_compositor;
use wayland_protocols::xdg::shell::client::xdg_wm_base;

use common::*;

// xkb keycodes are evdev codes + 8
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const KEY_W: Keycode = Keycode::new(17 + 8);

const NEW: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
const NEXT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT];
const MOVE_PREVIOUS: [Keycode; 4] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_LEFT];
const MOVE_NEXT: [Keycode; 4] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_RIGHT];
// in the window mode; the real session's is Super + Ctrl + F4
const REMOVE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_W];

/// Whether `app`'s window is on screen, in the visible Área de Trabalho of its monitor.
fn shown(koemawm: &Headless, app: &App) -> bool {
    let surface = koemawm.server_surface(&app.client, &app.surface);
    koemawm
        .state
        .space
        .elements()
        .any(|w| w.toplevel().unwrap().wl_surface() == &surface)
}

/// Commits a red width x height buffer.
fn paint_red(koemawm: &mut Headless, app: &mut App, width: i32, height: i32) {
    let red = |_, _| [0, 0, 255, 255];
    let buffer = app.client.painted_buffer(&app.shm, width, height, Some(red));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koemawm.roundtrip(&mut app.client);
}

/// A window of `parent`'s app whose parent it is, mapped at width x height, as a dialog.
fn open_child(koemawm: &mut Headless, parent: &mut App, width: i32, height: i32) -> ServerSurface {
    let c = &parent.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_parent(Some(&parent.toplevel));
    surface.commit();
    koemawm.roundtrip(&mut parent.client);
    xdg_surface.ack_configure(*parent.client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&parent.client.shm_buffer(&parent.shm, width, height)), 0, 0);
    surface.commit();
    koemawm.roundtrip(&mut parent.client);
    koemawm.server_surface(&parent.client, &surface)
}

fn surface_shown(koemawm: &Headless, surface: &ServerSurface) -> bool {
    koemawm
        .state
        .space
        .elements()
        .any(|w| w.toplevel().unwrap().wl_surface() == surface)
}

fn frame_callback(app: &App) -> Arc<AtomicBool> {
    let done = Arc::new(AtomicBool::new(false));
    app.surface.frame(&app.client.qh, done.clone());
    app.surface.commit();
    done
}

fn has_focus(app: &App) -> bool {
    app.client.events.keyboard_focus.as_ref() == Some(&app.surface)
}

#[test]
fn each_monitor_starts_with_one_and_modifier_ctrl_d_creates_one_after_it_and_shows_it() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    assert_eq!(workspaces(&koemawm, &output), (1, 0));
    let app = koemawm.open_app(400, 300);

    koemawm.chord(&NEW);
    assert_eq!(workspaces(&koemawm, &output), (2, 1));
    assert!(!shown(&koemawm, &app), "the new one is empty");

    koemawm.chord(&NEW);
    assert_eq!(workspaces(&koemawm, &output), (3, 2));
}

#[test]
fn modifier_ctrl_and_an_arrow_go_to_the_neighbour_without_wrapping_around() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut a = koemawm.open_app(400, 300);
    let mut b = koemawm.open_app(400, 300);
    koemawm.place(&b, 500, 0);
    koemawm.chord(&NEW);
    let mut c = koemawm.open_app(400, 300);

    koemawm.chord(&NEXT);
    assert_eq!(workspaces(&koemawm, &output), (2, 1), "no wrap past the last");
    koemawm.chord(&PREVIOUS);
    assert_eq!(workspaces(&koemawm, &output), (2, 0));
    assert!(shown(&koemawm, &a) && shown(&koemawm, &b) && !shown(&koemawm, &c));
    koemawm.chord(&PREVIOUS);
    assert_eq!(workspaces(&koemawm, &output), (2, 0), "no wrap past the first");

    // a new one goes right after the current, before the one that held C
    koemawm.chord(&NEW);
    assert_eq!(workspaces(&koemawm, &output), (3, 1));
    koemawm.chord(&NEXT);
    assert_eq!(workspaces(&koemawm, &output), (3, 2));
    assert!(shown(&koemawm, &c) && !shown(&koemawm, &a) && !shown(&koemawm, &b));
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(has_focus(&c));
}

#[test]
fn each_keeps_its_stacking_order_and_active_window_and_switching_focuses_it_or_none() {
    let mut koemawm = Headless::new();
    let mut a = koemawm.open_app(400, 300);
    let mut b = koemawm.open_app(400, 300);
    koemawm.place(&b, 500, 0);
    // A in front of B and active
    koemawm.click(10.0, 40.0);
    let stacking = vec![koemawm.window(&b), koemawm.window(&a)];
    assert_eq!(koemawm.stacking(), stacking);

    koemawm.chord(&NEW);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert!(
        !has_focus(&a) && !has_focus(&b),
        "the new one has no window to focus"
    );
    assert_eq!(koemawm.stacking(), vec![]);

    koemawm.chord(&PREVIOUS);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert_eq!(koemawm.stacking(), stacking);
    assert!(has_focus(&a) && !has_focus(&b));
    assert!(koemawm.window(&a).is_activated() && !koemawm.window(&b).is_activated());

    // a click on the empty desktop leaves it with no active window
    koemawm.click(1000.0, 600.0);
    koemawm.chord(&NEW);
    koemawm.chord(&PREVIOUS);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert!(!has_focus(&a) && !has_focus(&b));
}

#[test]
fn while_a_window_is_dragged_they_do_nothing() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let app = koemawm.open_app(400, 300);
    koemawm.state.key(KEY_LEFTALT, KeyState::Pressed, time());
    koemawm.motion(50.0, 50.0);
    koemawm.press(BTN_LEFT);
    koemawm.chord(&[KEY_LEFTCTRL, KEY_D]);
    koemawm.motion(150.0, 50.0);
    koemawm.release(BTN_LEFT);
    koemawm.state.key(KEY_LEFTALT, KeyState::Released, time());

    assert_eq!(workspaces(&koemawm, &output), (1, 0));
    assert_eq!(koemawm.geometry(&app).loc, (100, 0).into());
}

#[test]
fn modifier_ctrl_shift_and_an_arrow_move_the_active_window_to_the_neighbour_and_follow_it() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut a = koemawm.open_app(400, 300);
    koemawm.chord(&NEW);
    let mut b = koemawm.open_app(400, 300);
    koemawm.place(&b, 100, 50);
    let mut c = koemawm.open_app(200, 200);

    koemawm.chord(&MOVE_NEXT);
    assert_eq!(
        workspaces(&koemawm, &output),
        (2, 1),
        "no neighbour past the last"
    );
    assert!(shown(&koemawm, &c));

    koemawm.chord(&MOVE_PREVIOUS);
    assert_eq!(workspaces(&koemawm, &output), (2, 0));
    assert!(shown(&koemawm, &a) && shown(&koemawm, &c) && !shown(&koemawm, &b));
    assert_eq!(koemawm.stacking(), vec![koemawm.window(&a), koemawm.window(&c)]);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(has_focus(&c), "the moved window stays active");

    koemawm.chord(&NEXT);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(shown(&koemawm, &b) && !shown(&koemawm, &c));
    assert_eq!(koemawm.geometry(&b).loc, (100, 50).into(), "B kept its place");
    assert!(has_focus(&b), "what was left is active");
}

#[test]
fn the_active_window_can_be_sent_to_the_neighbour_without_going_along() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    koemawm.configure(
        "send",
        "[shortcuts]\nsend_window_to_next_workspace = \"Mod+Ctrl+Shift+Down\"\n",
    );
    koemawm.chord(&NEW);
    koemawm.chord(&PREVIOUS);
    let mut a = koemawm.open_app(400, 300);
    let mut b = koemawm.open_app(200, 200);

    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_DOWN]);
    assert_eq!(workspaces(&koemawm, &output), (2, 0), "it stays where it was");
    assert!(shown(&koemawm, &a) && !shown(&koemawm, &b));
    koemawm.sync(&mut [&mut a, &mut b]);
    assert!(has_focus(&a), "what was left is active");

    koemawm.chord(&NEXT);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert!(shown(&koemawm, &b) && !shown(&koemawm, &a));
    assert!(has_focus(&b), "it is in front there");
}

#[test]
fn the_key_that_removes_is_w_in_the_window_mode_and_f4_in_the_real_session() {
    // Ctrl + Alt + F4 switches to TTY 4 before a nested koemaWM ever sees it
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    koemawm.chord(&NEW);
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_F4]);
    assert_eq!(workspaces(&koemawm, &output), (2, 1), "not F4 in the window mode");
    koemawm.chord(&REMOVE);
    assert_eq!(workspaces(&koemawm, &output), (1, 0));

    koemawm.state.set_modifier(Modifier::Super);
    koemawm.chord(&[KEY_LEFTMETA, KEY_LEFTCTRL, KEY_D]);
    koemawm.chord(&[KEY_LEFTMETA, KEY_LEFTCTRL, KEY_W]);
    assert_eq!(workspaces(&koemawm, &output), (2, 1), "not W in the real session");
    koemawm.chord(&[KEY_LEFTMETA, KEY_LEFTCTRL, KEY_F4]);
    assert_eq!(workspaces(&koemawm, &output), (1, 0));
}

#[test]
fn removing_the_current_one_sends_its_windows_to_the_neighbour() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut a = koemawm.open_app(400, 300);
    koemawm.chord(&REMOVE);
    assert_eq!(workspaces(&koemawm, &output), (1, 0), "the last one stays");
    assert!(shown(&koemawm, &a));

    koemawm.chord(&NEW);
    let mut b = koemawm.open_app(400, 300);
    koemawm.chord(&NEW);
    let mut c = koemawm.open_app(400, 300);
    koemawm.chord(&PREVIOUS);
    koemawm.chord(&REMOVE);
    assert_eq!(workspaces(&koemawm, &output), (2, 0), "into the one before");
    assert!(shown(&koemawm, &a) && shown(&koemawm, &b) && !shown(&koemawm, &c));
    assert_eq!(koemawm.stacking(), vec![koemawm.window(&a), koemawm.window(&b)]);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(has_focus(&b));

    koemawm.chord(&REMOVE);
    assert_eq!(
        workspaces(&koemawm, &output),
        (1, 0),
        "the first goes into the one after it"
    );
    assert!(shown(&koemawm, &a) && shown(&koemawm, &b) && shown(&koemawm, &c));
    assert_eq!(
        koemawm.stacking(),
        vec![koemawm.window(&c), koemawm.window(&a), koemawm.window(&b)]
    );
}

#[test]
fn they_act_on_the_active_windows_monitor_or_else_the_pointers_and_the_other_monitor_stays() {
    let mut koemawm = Headless::new();
    let left = koemawm.output.clone();
    let right = koemawm.add_output(OUTPUT_SIZE);
    let mut a = koemawm.open_app(400, 300);
    koemawm.motion(1300.0, 10.0);
    let mut b = koemawm.open_app(400, 300);
    koemawm.click(20.0, 40.0);

    // A is active: the pointer's monitor does not count
    koemawm.chord(&NEW);
    assert_eq!(workspaces(&koemawm, &left), (2, 1));
    assert_eq!(workspaces(&koemawm, &right), (1, 0));
    assert!(!shown(&koemawm, &a) && shown(&koemawm, &b));
    koemawm.sync(&mut [&mut a, &mut b]);
    assert!(!has_focus(&b), "the other monitor's window is not focused");

    // no active window now: the pointer's monitor
    koemawm.motion(1300.0, 600.0);
    koemawm.chord(&NEW);
    assert_eq!(workspaces(&koemawm, &left), (2, 1));
    assert_eq!(workspaces(&koemawm, &right), (2, 1));
    assert!(!shown(&koemawm, &b));

    koemawm.chord(&PREVIOUS);
    assert_eq!(workspaces(&koemawm, &right), (2, 0));
    assert_eq!(workspaces(&koemawm, &left), (2, 1));
    assert!(shown(&koemawm, &b) && !shown(&koemawm, &a));
}

#[test]
fn a_new_window_goes_into_the_visible_one_of_the_monitor_it_opens_on() {
    let mut koemawm = Headless::new();
    let right = koemawm.add_output(OUTPUT_SIZE);
    koemawm.motion(1300.0, 10.0);
    koemawm.chord(&NEW);
    let a = koemawm.open_app(400, 300);

    koemawm.chord(&PREVIOUS);
    assert_eq!(workspaces(&koemawm, &right), (2, 0));
    assert!(!shown(&koemawm, &a));
    koemawm.chord(&NEXT);
    assert!(shown(&koemawm, &a));
}

#[test]
fn a_window_sent_to_the_neighbouring_monitor_goes_into_its_visible_one() {
    let mut koemawm = Headless::new();
    let right = koemawm.add_output(OUTPUT_SIZE);
    koemawm.motion(1300.0, 10.0);
    koemawm.chord(&NEW);
    let a = koemawm.open_app(400, 300);
    koemawm.chord(&PREVIOUS);
    let b = koemawm.open_app(400, 300);
    koemawm.motion(10.0, 10.0);
    let c = koemawm.open_app(400, 300);

    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    assert!(shown(&koemawm, &c) && shown(&koemawm, &b));
    // C is active, on the right monitor now
    koemawm.chord(&NEXT);
    assert_eq!(workspaces(&koemawm, &right), (2, 1));
    assert!(shown(&koemawm, &a) && !shown(&koemawm, &b) && !shown(&koemawm, &c));
    koemawm.chord(&PREVIOUS);
    assert!(shown(&koemawm, &b) && shown(&koemawm, &c));
}

#[test]
fn hidden_windows_are_not_drawn_and_get_no_input_nor_frame_callbacks() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    let mut a = koemawm.open_app(400, 300);
    paint_red(&mut koemawm, &mut a, 400, 300);
    assert_eq!(
        red_at(&render(&mut koemawm, &mut effects, &mut renderer), 50, 50),
        255
    );
    koemawm.chord(&NEW);
    // transparent, where A is
    let mut b = koemawm.open_app(400, 300);

    assert_ne!(
        red_at(&render(&mut koemawm, &mut effects, &mut renderer), 50, 50),
        255,
        "A is not drawn"
    );
    let a_done = frame_callback(&a);
    koemawm.sync(&mut [&mut a]);
    koemawm.state.send_frame_callbacks(&output, true, Instant::now());
    koemawm.sync(&mut [&mut a, &mut b]);
    assert!(
        !a_done.load(Ordering::SeqCst),
        "no frame callback for a hidden window"
    );

    // with the pointer still over where both are, input goes to the shown one only
    koemawm.motion(50.0, 50.0);
    koemawm.chord(&PREVIOUS);
    koemawm.press(BTN_LEFT);
    koemawm.release(BTN_LEFT);
    koemawm.type_key(KEY_A);
    koemawm.chord(&NEXT);
    koemawm.press(BTN_LEFT);
    koemawm.release(BTN_LEFT);
    koemawm.type_key(KEY_B);
    koemawm.sync(&mut [&mut a, &mut b]);
    let presses = |app: &App| app.client.events.button_presses.len();
    assert_eq!((presses(&a), presses(&b)), (1, 1));
    // the shortcuts' modifiers reach the apps too
    let typed = |app: &App| {
        app.client
            .events
            .keys
            .iter()
            .filter(|&&k| k == KEY_A || k == KEY_B)
            .copied()
            .collect::<Vec<_>>()
    };
    assert_eq!((typed(&a), typed(&b)), (vec![KEY_A], vec![KEY_B]));

    koemawm.chord(&PREVIOUS);
    koemawm.state.send_frame_callbacks(&output, true, Instant::now());
    koemawm.sync(&mut [&mut a]);
    assert!(a_done.load(Ordering::SeqCst), "shown again, it gets them");
}

#[test]
fn hidden_windows_keep_their_place_size_and_state() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let mut maximized = koemawm.open_app(400, 300);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    koemawm.sync(&mut [&mut maximized]);
    koemawm.redraw_at_configured_size(&mut maximized);
    let mut floating = koemawm.open_app(200, 100);
    koemawm.place(&floating, 300, 200);
    koemawm.chord(&NEW);

    // the usable area shrinks while they are hidden
    open_bar(&mut koemawm, &mut shell);
    koemawm.chord(&PREVIOUS);
    koemawm.sync(&mut [&mut maximized, &mut floating]);
    assert_eq!(
        koemawm.geometry(&floating),
        Rectangle::new((300, 200).into(), (200, 100).into())
    );
    assert!(koemawm.window(&maximized).is_maximized());
    assert_eq!(
        maximized.client.events.toplevel_sizes.last(),
        Some(&(1280, 720 - BAR_HEIGHT as i32)),
        "a maximised window still fills the usable area"
    );
}

#[test]
fn child_windows_go_along_with_their_parent() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let right = koemawm.add_output(OUTPUT_SIZE);
    let mut parent = koemawm.open_app(400, 300);
    let child = open_child(&mut koemawm, &mut parent, 200, 100);
    let child_window = koemawm
        .state
        .space
        .elements()
        .find(|w| w.toplevel().unwrap().wl_surface() == &child)
        .cloned()
        .unwrap();
    // even on the other monitor
    koemawm.state.space.map_element(child_window, (1400, 400), false);
    koemawm.chord(&NEW);
    assert!(!shown(&koemawm, &parent) && !surface_shown(&koemawm, &child));
    koemawm.chord(&PREVIOUS);
    assert!(shown(&koemawm, &parent) && surface_shown(&koemawm, &child));

    // the active parent moves with its child
    koemawm.click(10.0, 10.0);
    koemawm.chord(&MOVE_NEXT);
    assert_eq!(workspaces(&koemawm, &output), (2, 1));
    assert!(shown(&koemawm, &parent) && surface_shown(&koemawm, &child));
    // and the active child with its parent
    koemawm.click(1410.0, 410.0);
    koemawm.chord(&MOVE_PREVIOUS);
    assert_eq!(workspaces(&koemawm, &output), (2, 0));
    assert_eq!(workspaces(&koemawm, &right), (1, 0));
    assert!(shown(&koemawm, &parent) && surface_shown(&koemawm, &child));
    koemawm.chord(&NEXT);
    assert!(!shown(&koemawm, &parent) && !surface_shown(&koemawm, &child));
}

#[test]
fn a_window_sent_to_the_neighbouring_monitor_takes_its_parent_and_children_along() {
    let mut koemawm = Headless::new();
    let left = koemawm.output.clone();
    let right = koemawm.add_output(OUTPUT_SIZE);
    let mut parent = koemawm.open_app(400, 300);
    koemawm.place(&parent, 100, 100);
    let child = open_child(&mut koemawm, &mut parent, 200, 100);
    let child_window = koemawm
        .state
        .space
        .elements()
        .find(|w| w.toplevel().unwrap().wl_surface() == &child)
        .cloned()
        .unwrap();
    let outputs = |koemawm: &Headless| {
        (
            koemawm.state.output_of(&koemawm.window(&parent)),
            koemawm.state.output_of(&child_window),
        )
    };

    // the child is active
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    assert_eq!(outputs(&koemawm), (Some(right.clone()), Some(right.clone())));
    koemawm.chord(&NEW);
    assert!(!shown(&koemawm, &parent) && !surface_shown(&koemawm, &child));
    koemawm.motion(1300.0, 600.0);
    koemawm.chord(&PREVIOUS);

    // and now the parent
    koemawm.click(1500.0, 300.0);
    assert!(koemawm.state.focused_window() == Some(koemawm.window(&parent)));
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT]);
    assert_eq!(outputs(&koemawm), (Some(left.clone()), Some(left)));

    // a child the user put on the other monitor already stays where it is
    koemawm
        .state
        .space
        .map_element(child_window.clone(), (1400, 400), false);
    koemawm.click(300.0, 300.0);
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    assert_eq!(outputs(&koemawm), (Some(right.clone()), Some(right)));
    assert_eq!(
        koemawm.state.space.element_location(&child_window),
        Some((1400, 400).into())
    );
}

#[test]
fn anchored_surfaces_show_on_every_one_of_their_monitor() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut shell = koemawm.connect_shell();
    let bar = open_bar(&mut koemawm, &mut shell);
    let bar_surface = koemawm.server_surface(&shell, &bar.surface);
    let in_bar = (640.0, 700.0).into();
    koemawm.chord(&NEW);
    koemawm.chord(&NEW);

    assert_eq!(layer_map_for_output(&output).layers().count(), 1);
    assert_eq!(
        koemawm.state.surface_under(in_bar).map(|(s, _)| s),
        Some(bar_surface)
    );
    assert_eq!(koemawm.usable_area().size.h, 720 - BAR_HEIGHT as i32);
}

#[test]
fn each_keeps_its_window_mode_floating_and_switching_is_at_once() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let app = koemawm.open_app(400, 300);
    koemawm.chord(&NEW);
    let modes: Vec<WindowMode> = koemawm.state.workspaces[&output]
        .list
        .iter()
        .map(|w| w.mode)
        .collect();
    assert_eq!(modes, vec![WindowMode::Floating; 2]);

    // nothing in between: the next redraw already shows the other one
    koemawm.state.redraw_queued = false;
    koemawm.chord(&PREVIOUS);
    assert!(koemawm.state.redraw_queued_on(&output));
    assert!(shown(&koemawm, &app));
}

#[test]
fn a_window_closed_while_hidden_is_gone_when_its_area_shows_again() {
    let mut koemawm = Headless::new();
    let mut a = koemawm.open_app(400, 300);
    let mut b = koemawm.open_app(400, 300);
    koemawm.chord(&NEW);
    b.toplevel.destroy();
    b.surface.destroy();
    koemawm.sync(&mut [&mut b]);

    koemawm.chord(&PREVIOUS);
    koemawm.sync(&mut [&mut a]);
    assert_eq!(koemawm.stacking(), vec![koemawm.window(&a)]);
    assert!(has_focus(&a));
}

#[test]
fn with_no_monitor_the_shortcuts_do_nothing() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    koemawm.open_app(400, 300);
    koemawm.state.remove_output(&output);
    for chord in [&NEW[..], &NEXT, &MOVE_NEXT, &REMOVE] {
        koemawm.chord(chord);
    }
}

/// `[workspaces] initial` is how many Áreas de Trabalho a monitor gets
/// when it comes in; changing it later takes none away.
#[test]
fn a_monitor_comes_in_with_the_initial_areas_and_a_change_takes_none_away() {
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    koemawm.configure("initial-areas", "[workspaces]\ninitial = 3\n");
    assert_eq!(workspaces(&koemawm, &first), (1, 0), "one already in");
    let external = koemawm.add_monitor("ext", (1920, 1080));
    assert_eq!(workspaces(&koemawm, &external), (3, 0), "the first one shown");

    koemawm.configure("initial-areas", "[workspaces]\ninitial = 1\n");
    assert_eq!(workspaces(&koemawm, &external), (3, 0));
    let other = koemawm.add_monitor("other", (1920, 1080));
    assert_eq!(workspaces(&koemawm, &other), (1, 0));
}
