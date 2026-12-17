//! "Koema Comp sem tela": windows, focus and input.

mod common;

use koema_comp::{BTN_LEFT, BTN_RIGHT};
use smithay::{
    backend::input::{Axis, KeyState},
    input::pointer::AxisFrame,
    reexports::wayland_server::protocol::wl_surface::WlSurface as ServerSurface,
    utils::Rectangle,
};
use wayland_client::{
    Proxy,
    protocol::{wl_compositor, wl_shm},
};
use wayland_protocols::xdg::shell::client::{xdg_toplevel, xdg_wm_base};

use common::*;

#[test]
fn headless_compositor_offers_the_globals_a_window_needs() {
    let mut koema_comp = Headless::new();
    let client = koema_comp.connect();

    let globals = client.global_names();
    for needed in ["wl_compositor", "wl_shm", "xdg_wm_base", "wl_seat"] {
        assert!(globals.contains(&needed), "missing {needed} in {globals:?}");
    }
}

#[test]
fn an_app_is_told_koema_comp_maximises_goes_fullscreen_and_minimises_but_has_no_window_menu() {
    let mut koema_comp = Headless::new();
    let app = koema_comp.open_app(400, 300);
    let mut told = app.client.events.wm_capabilities.clone();
    told.sort();
    let expected = [
        xdg_toplevel::WmCapabilities::Maximize,
        xdg_toplevel::WmCapabilities::Fullscreen,
        xdg_toplevel::WmCapabilities::Minimize,
    ];
    assert_eq!(told, expected.map(u32::from));
}

#[test]
fn new_window_gets_initial_configure_and_is_mapped() {
    let mut koema_comp = Headless::new();
    let mut client = koema_comp.connect();
    let compositor: wl_compositor::WlCompositor = client.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = client.bind(6);
    let shm: wl_shm::WlShm = client.bind(1);

    let surface = compositor.create_surface(&client.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &client.qh, ());
    let _toplevel = xdg_surface.get_toplevel(&client.qh, ());
    surface.commit(); // first commit has no buffer: the compositor must answer with a configure
    koema_comp.roundtrip(&mut client);

    assert_eq!(
        client.events.xdg_configures.len(),
        1,
        "expected exactly one initial configure"
    );
    xdg_surface.ack_configure(client.events.xdg_configures[0]);
    surface.attach(Some(&client.shm_buffer(&shm, 100, 80)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut client);

    let server_surface: ServerSurface = client
        .server_client
        .object_from_protocol_id(&koema_comp.state.display_handle, surface.id().protocol_id())
        .unwrap();
    let window = koema_comp
        .state
        .space
        .elements()
        .find(|w| w.toplevel().unwrap().wl_surface() == &server_surface)
        .cloned()
        .expect("window is in the space");
    assert_eq!(
        koema_comp.state.space.element_geometry(&window),
        // in the middle of the monitor
        Some(Rectangle::new((590, 320).into(), (100, 80).into())),
        "the window is mapped with its buffer's size"
    );
}

#[test]
fn clicking_a_window_focuses_and_raises_it_and_keys_reach_only_that_app() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 300, 0);
    koema_comp.place(&b, 0, 0);
    let (window_a, window_b) = (koema_comp.window(&a), koema_comp.window(&b));

    koema_comp.click(350.0, 50.0);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(a.client.events.keyboard_focus.as_ref(), Some(&a.surface));
    assert_eq!(b.client.events.keyboard_focus, None);
    assert_eq!(
        koema_comp.stacking(),
        vec![window_b.clone(), window_a.clone()],
        "A is on top"
    );
    assert_eq!(a.client.events.keys, vec![KEY_A]);
    assert_eq!(
        b.client.events.keys,
        Vec::<u32>::new(),
        "B is not focused and gets no keys"
    );

    koema_comp.click(50.0, 50.0);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        koema_comp.stacking(),
        vec![window_a, window_b],
        "B is back on top"
    );
    assert_eq!(a.client.events.keys, vec![KEY_A]);
    assert_eq!(b.client.events.keys, vec![KEY_B]);
}

#[test]
fn a_new_window_opens_in_front_with_keyboard_focus() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 300, 0);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        koema_comp.stacking(),
        vec![koema_comp.window(&a), koema_comp.window(&b)]
    );
    assert_eq!(b.client.events.keyboard_focus.as_ref(), Some(&b.surface));
    assert_eq!(a.client.events.keyboard_focus, None, "A lost the focus to B");
    assert_eq!(b.client.events.keys, vec![KEY_B]);
    assert_eq!(a.client.events.keys, Vec::<u32>::new());
}

#[test]
fn closing_the_focused_window_focuses_the_one_right_behind_it() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let mut b = koema_comp.open_app(100, 100);
    let mut c = koema_comp.open_app(100, 100);
    koema_comp.place(&b, 300, 0);
    koema_comp.click(350.0, 50.0); // stacking, bottom to top: A, C, B
    let (window_a, window_c) = (koema_comp.window(&a), koema_comp.window(&c));

    b.toplevel.destroy();
    b.surface.destroy();
    koema_comp.sync(&mut [&mut b]);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);

    assert_eq!(koema_comp.stacking(), vec![window_a, window_c]);
    assert_eq!(c.client.events.keyboard_focus.as_ref(), Some(&c.surface));
    assert_eq!(c.client.events.keys, vec![KEY_A]);
    assert_eq!(a.client.events.keys, Vec::<u32>::new());
}

#[test]
fn an_app_that_exits_passes_the_focus_to_the_window_right_behind_it() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let b = koema_comp.open_app(100, 100);
    let window_a = koema_comp.window(&a);

    drop(b);
    koema_comp.dispatch(); // the server sees the disconnection
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(koema_comp.stacking(), vec![window_a]);
    assert_eq!(a.client.events.keyboard_focus.as_ref(), Some(&a.surface));
    assert_eq!(a.client.events.keys, vec![KEY_A]);
}

#[test]
fn pointer_clicks_and_scroll_reach_the_app_under_the_pointer() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 300, 0);
    koema_comp.place(&b, 0, 0);

    koema_comp.click(350.0, 50.0);
    koema_comp
        .state
        .pointer_axis(AxisFrame::new(time()).value(Axis::Vertical, 10.0));
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(a.client.events.pointer_focus.as_ref(), Some(&a.surface));
    assert_eq!(b.client.events.pointer_focus, None);
    let buttons: Vec<u32> = a.client.events.button_presses.iter().map(|p| p.1).collect();
    assert_eq!(buttons, vec![BTN_LEFT]);
    assert_eq!(a.client.events.vertical_scroll, vec![10.0]);
    assert!(b.client.events.button_presses.is_empty());
    assert!(b.client.events.vertical_scroll.is_empty());

    koema_comp.motion(50.0, 50.0);
    koema_comp.sync(&mut [&mut a, &mut b]);
    assert_eq!(a.client.events.pointer_focus, None, "the pointer left A");
    assert_eq!(b.client.events.pointer_focus.as_ref(), Some(&b.surface));
}

#[test]
fn dragging_the_title_bar_drawn_by_the_app_moves_the_window() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    koema_comp.motion(150.0, 110.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.sync(&mut [&mut a]);
    let (serial, _) = *a
        .client
        .events
        .button_presses
        .last()
        .expect("the app saw the press");
    a.toplevel._move(&a.seat, serial); // what an app does on a press on its title bar
    koema_comp.sync(&mut [&mut a]);
    koema_comp.motion(250.0, 160.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((200, 150).into(), (200, 100).into())
    );
}

#[test]
fn dragging_the_border_drawn_by_the_app_resizes_the_window() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    koema_comp.motion(298.0, 198.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.sync(&mut [&mut a]);
    let (serial, _) = *a
        .client
        .events
        .button_presses
        .last()
        .expect("the app saw the press");
    a.toplevel
        .resize(&a.seat, serial, xdg_toplevel::ResizeEdge::BottomRight);
    koema_comp.sync(&mut [&mut a]);
    koema_comp.motion(348.0, 228.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.sync(&mut [&mut a]);
    koema_comp.redraw_at_configured_size(&mut a);

    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&(250, 130)));
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((100, 100).into(), (250, 130).into())
    );
}

#[test]
fn modifier_and_left_drag_moves_any_window_without_clicking_the_app() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 100, 100);
    koema_comp.place(&b, 400, 400);

    koema_comp.modifier_drag(BTN_LEFT, (150.0, 150.0), (180.0, 110.0));
    koema_comp.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((130, 60).into(), (200, 100).into())
    );
    assert_eq!(
        koema_comp.stacking().last(),
        Some(&koema_comp.window(&a)),
        "A was raised"
    );
    assert_eq!(a.client.events.keyboard_focus.as_ref(), Some(&a.surface));
    assert!(
        a.client.events.button_presses.is_empty(),
        "the drag is not a click in the app"
    );
}

#[test]
fn keys_held_when_koema_comp_loses_the_host_focus_are_released() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    // Alt+Tab out of the nested Koema Comp: the host never delivers the Alt release
    koema_comp.state.key(KEY_LEFTALT, KeyState::Pressed, time());
    koema_comp.state.host_focus_lost();
    koema_comp.click(150.0, 150.0);
    koema_comp.motion(180.0, 110.0);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((100, 100).into(), (200, 100).into())
    );
    assert_eq!(
        a.client.events.button_presses.len(),
        1,
        "a plain click reaches the app"
    );
}

/// A press on the background unfocuses the window (the host's window then looks inactive); the
/// host never delivers the release of a button still held when it loses the focus, and with it
/// left, no click would reach the window nor focus it again.
#[test]
fn buttons_held_when_koema_comp_loses_the_host_focus_are_released() {
    for button in [BTN_LEFT, BTN_RIGHT, 0x112] {
        let mut koema_comp = Headless::new();
        let mut a = koema_comp.open_app(200, 100);
        koema_comp.place(&a, 100, 100);
        let window = koema_comp.window(&a);
        koema_comp.motion(900.0, 600.0);
        koema_comp.press(button);
        assert!(!window.is_activated(), "a press on the background unfocuses it");

        koema_comp.state.host_focus_lost();
        koema_comp.click(150.0, 150.0);
        koema_comp.sync(&mut [&mut a]);

        assert!(
            window.is_activated(),
            "button {button:#x}: the click focuses it again"
        );
        assert_eq!(
            a.client.events.button_presses.len(),
            1,
            "button {button:#x}: the click reaches the app"
        );
    }
}

#[test]
fn modifier_and_right_drag_resizes_any_window_from_the_nearest_corner() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    // near the bottom-right corner: the top-left stays put
    koema_comp.modifier_drag(BTN_RIGHT, (280.0, 180.0), (330.0, 200.0));
    koema_comp.sync(&mut [&mut a]);
    koema_comp.redraw_at_configured_size(&mut a);
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((100, 100).into(), (250, 120).into())
    );

    // near the top-left corner: the bottom-right stays put
    koema_comp.modifier_drag(BTN_RIGHT, (110.0, 110.0), (150.0, 90.0));
    koema_comp.sync(&mut [&mut a]);
    koema_comp.redraw_at_configured_size(&mut a);
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((140, 80).into(), (210, 140).into())
    );
    assert!(
        a.client.events.button_presses.is_empty(),
        "the drag is not a click in the app"
    );
}

#[test]
fn a_surface_is_handed_to_the_early_import_as_it_commits() {
    let mut koema_comp = Headless::new();
    let committed = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = committed.clone();
    koema_comp.state.early_import = Some(Box::new(move |_| count.set(count.get() + 1)));
    let _app = koema_comp.open_app(100, 100);
    assert!(committed.get() > 0, "the window's content came before any frame");
}
