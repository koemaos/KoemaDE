//! "koemaWM sem tela": minimising a window and bringing it back.

mod common;

use koemawm::{frame::TITLE_BAR_HEIGHT, window::WindowElement};
use smithay::{
    input::keyboard::Keycode,
    utils::{Point, Rectangle},
    wayland::seat::WaylandFocus,
};
use wayland_client::protocol::wl_compositor;
use wayland_protocols::xdg::{activation::v1::client::xdg_activation_v1, shell::client::xdg_wm_base};

use common::*;

const KEY_M: Keycode = Keycode::new(50 + 8);
/// Restores the window minimised last on the monitor, in the window mode (Meta + Shift + M in the real session).
const RESTORE_LAST: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_M];
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
const NEXT_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT];

/// A 400x300 framed window whose title bar starts at (100, 100).
fn framed_window(koemawm: &mut Headless) -> App {
    let app = koemawm.open_decorated_app(400, 300, None);
    koemawm.place(&app, 100, 100);
    app
}

/// The middle of the minimise button of [`framed_window`]'s bar, left of maximise and close.
const MINIMIZE: (f64, f64) = (100.0 + 400.0 - 2.0 * 46.0 - 23.0, 116.0);

fn has_focus(app: &App) -> bool {
    app.client.events.keyboard_focus.as_ref() == Some(&app.surface)
}

fn focused(koemawm: &Headless) -> Option<WindowElement> {
    koemawm.state.focused_window()
}

#[test]
fn the_minimise_button_takes_the_window_off_screen_and_the_focus_goes_to_the_one_behind() {
    let mut koemawm = Headless::new();
    let mut behind = koemawm.open_app(300, 200);
    let mut app = framed_window(&mut koemawm);
    let window = koemawm.window(&app);
    koemawm.sync(&mut [&mut behind, &mut app]);
    assert!(has_focus(&app));

    koemawm.click(MINIMIZE.0, MINIMIZE.1);
    koemawm.sync(&mut [&mut behind, &mut app]);

    assert!(koemawm.state.is_minimized(&window));
    assert!(!koemawm.stacking().contains(&window), "off screen");
    assert!(has_focus(&behind), "the window behind gets the focus");
    assert!(!has_focus(&app));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&behind)));
}

#[test]
fn with_no_other_window_on_its_area_nobody_gets_the_focus_not_even_one_on_another_monitor() {
    let mut koemawm = Headless::new();
    let second = koemawm.add_output(OUTPUT_SIZE);
    let origin = koemawm.state.space.output_geometry(&second).unwrap().loc;
    assert_ne!(origin, (0, 0).into());
    let mut other = koemawm.open_app(300, 200);
    koemawm.place(&other, origin.x + 100, origin.y + 100);
    let mut app = framed_window(&mut koemawm);
    let window = koemawm.window(&app);

    koemawm.state.minimize_window(&window);
    koemawm.sync(&mut [&mut other, &mut app]);

    assert_eq!(focused(&koemawm), None);
    assert!(!has_focus(&other) && !has_focus(&app));
}

#[test]
fn a_window_that_asks_to_start_minimised_opens_normally() {
    let mut koemawm = Headless::new();
    // open_app_with waits for the first configure, which a window out of the space never got
    let app = koemawm.open_app_with(400, 300, |_, toplevel| toplevel.set_minimized());
    assert!(!koemawm.state.is_minimized(&koemawm.window(&app)));
}

#[test]
fn a_window_restored_on_an_area_not_shown_comes_back_with_that_area() {
    let mut koemawm = Headless::new();
    let mut app = framed_window(&mut koemawm);
    let window = koemawm.window(&app);
    koemawm.state.minimize_window(&window);
    koemawm.chord(&NEW_WORKSPACE);

    koemawm.state.unminimize_window(&window);
    assert!(!koemawm.state.is_minimized(&window));
    assert!(!koemawm.stacking().contains(&window), "its Área is not shown");

    koemawm.chord(&PREVIOUS_WORKSPACE);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(koemawm.geometry(&app).loc, (100, 100).into());
    assert!(has_focus(&app));
}

#[test]
fn a_window_in_tela_cheia_comes_back_in_tela_cheia() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(400, 300);
    app.toplevel.set_fullscreen(None);
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw_at_configured_size(&mut app);
    let window = koemawm.window(&app);
    let monitor = koemawm.state.space.output_geometry(&koemawm.output).unwrap();
    assert_eq!(koemawm.geometry(&app), monitor);

    koemawm.state.minimize_window(&window);
    koemawm.chord(&RESTORE_LAST);
    koemawm.sync(&mut [&mut app]);

    assert!(window.is_fullscreen());
    assert_eq!(koemawm.geometry(&app), monitor);
    assert_eq!(koemawm.state.fullscreen_on(&koemawm.output), Some(window));
}

#[test]
fn the_shortcut_restores_the_last_minimised_window_as_it_was_and_focuses_it() {
    let mut koemawm = Headless::new();
    let mut first = framed_window(&mut koemawm);
    let mut last = koemawm.open_decorated_app(400, 300, None);
    last.toplevel.set_maximized();
    koemawm.sync(&mut [&mut last]);
    koemawm.redraw_at_configured_size(&mut last);
    let (first_window, last_window) = (koemawm.window(&first), koemawm.window(&last));
    let maximized = koemawm.geometry(&last);
    assert_eq!(maximized, koemawm.usable_area());

    koemawm.state.minimize_window(&first_window);
    koemawm.state.minimize_window(&last_window);
    koemawm.chord(&RESTORE_LAST);
    koemawm.sync(&mut [&mut first, &mut last]);

    assert!(!koemawm.state.is_minimized(&last_window));
    assert!(koemawm.state.is_minimized(&first_window), "only the last one");
    assert_eq!(koemawm.geometry(&last), maximized, "still maximised");
    assert!(last_window.is_maximized());
    assert!(has_focus(&last));

    koemawm.chord(&RESTORE_LAST);
    koemawm.sync(&mut [&mut first, &mut last]);
    assert_eq!(
        koemawm.geometry(&first),
        Rectangle::new((100, 100).into(), (400, 300 + TITLE_BAR_HEIGHT).into()),
        "its place and size"
    );
    assert_eq!(koemawm.stacking().last(), Some(&first_window), "in front");
    assert!(has_focus(&first));
}

#[test]
fn the_shortcut_restores_the_window_minimised_last_on_the_monitor_from_another_area() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let first = koemawm.open_app(300, 200);
    let first = koemawm.window(&first);
    koemawm.chord(&NEW_WORKSPACE);
    let second = koemawm.open_app(300, 200);
    let second = koemawm.window(&second);
    koemawm.state.minimize_window(&second);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    koemawm.state.minimize_window(&first);
    koemawm.chord(&NEXT_WORKSPACE);
    assert_eq!(workspaces(&koemawm, &output), (2, 1));

    koemawm.chord(&RESTORE_LAST);
    assert!(!koemawm.state.is_minimized(&first));
    assert_eq!(workspaces(&koemawm, &output), (2, 0), "its Área is shown");
    assert_eq!(focused(&koemawm), Some(first));

    koemawm.chord(&RESTORE_LAST);
    assert!(!koemawm.state.is_minimized(&second));
    assert_eq!(workspaces(&koemawm, &output), (2, 1));
    assert_eq!(focused(&koemawm), Some(second));
}

#[test]
fn an_app_minimises_its_own_window_and_its_activation_request_brings_it_back_behind() {
    let mut koemawm = Headless::new();
    let mut behind = koemawm.open_app(300, 200);
    let mut app = framed_window(&mut koemawm);
    let window = koemawm.window(&app);

    app.toplevel.set_minimized();
    koemawm.sync(&mut [&mut app, &mut behind]);
    assert!(koemawm.state.is_minimized(&window));
    assert!(has_focus(&behind));

    // as an app that is run again asks for its open window
    let activation: xdg_activation_v1::XdgActivationV1 = app.client.bind(1);
    let token = activation.get_activation_token(&app.client.qh, ());
    token.set_surface(&app.surface);
    token.commit();
    koemawm.roundtrip(&mut app.client);
    let token = app.client.events.activation_token.clone().expect("a token");
    activation.activate(token, &app.surface);
    koemawm.sync(&mut [&mut app, &mut behind]);

    assert!(!koemawm.state.is_minimized(&window));
    // its own token grants nothing: minimising first is no way to take the keyboard
    let behind = koemawm.window(&behind);
    assert_eq!(koemawm.stacking(), [window, behind.clone()]);
    assert_eq!(koemawm.state.focused_window(), Some(behind));
}

#[test]
fn a_dialog_of_a_minimised_window_shows_and_its_parent_stays_minimised() {
    let mut koemawm = Headless::new();
    let mut parent = framed_window(&mut koemawm);
    let window = koemawm.window(&parent);
    koemawm.state.minimize_window(&window);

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
    surface.attach(Some(&parent.client.shm_buffer(&parent.shm, 200, 100)), 0, 0);
    surface.commit();
    koemawm.roundtrip(&mut parent.client);

    let dialog = koemawm.server_surface(&parent.client, &surface);
    assert!(
        koemawm
            .stacking()
            .iter()
            .any(|w| w.wl_surface().as_deref() == Some(&dialog)),
        "the dialog is on screen"
    );
    assert_eq!(parent.client.events.keyboard_focus.as_ref(), Some(&surface));
    assert!(koemawm.state.is_minimized(&window));
}

#[test]
fn a_minimised_window_goes_along_with_its_area_when_its_monitor_is_unplugged_and_comes_back() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    let origin = koemawm.state.space.output_geometry(&external).unwrap().loc;
    let mut app = koemawm.open_decorated_app(400, 300, None);
    koemawm.place(&app, origin.x + 100, origin.y + 100);
    let window = koemawm.window(&app);
    koemawm.state.minimize_window(&window);

    koemawm.state.remove_output(&external);
    assert!(koemawm.state.is_minimized(&window));
    assert_eq!(workspaces(&koemawm, &laptop), (2, 0), "its Área came along");
    // it counts for the laptop now: the shortcut brings it, and its Área, back
    koemawm.chord(&RESTORE_LAST);
    assert!(!koemawm.state.is_minimized(&window));
    assert_eq!(workspaces(&koemawm, &laptop), (2, 1));
    assert_eq!(focused(&koemawm), Some(window.clone()));
    koemawm.state.minimize_window(&window);

    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.state.unminimize_window(&window);
    koemawm.sync(&mut [&mut app]);
    let origin = koemawm.state.space.output_geometry(&external).unwrap().loc;
    assert_eq!(
        koemawm.geometry(&app).loc,
        origin + Point::from((100, 100)),
        "back on its monitor, at its place"
    );
    assert!(has_focus(&app));
}

#[test]
fn a_window_closed_while_minimised_is_not_brought_back() {
    let mut koemawm = Headless::new();
    let mut kept = framed_window(&mut koemawm);
    let closed = koemawm.open_app(300, 200);
    let (kept_window, closed_window) = (koemawm.window(&kept), koemawm.window(&closed));
    koemawm.state.minimize_window(&kept_window);
    koemawm.state.minimize_window(&closed_window);

    closed.toplevel.destroy();
    closed.surface.destroy();
    let mut closed = closed;
    koemawm.roundtrip(&mut closed.client);
    assert!(!koemawm.state.is_minimized(&closed_window));

    koemawm.chord(&RESTORE_LAST);
    koemawm.sync(&mut [&mut kept]);
    assert!(has_focus(&kept), "the one minimised before it comes back");
}
