//! "koemaWM sem tela": the Barra de Tarefas, the usable area it reserves and maximised windows.

mod common;

use smithay::utils::Rectangle;
use wayland_client::protocol::{wl_compositor, wl_shm};
use wayland_protocols::xdg::shell::client::xdg_wm_base;

use common::*;

#[test]
fn bar_anchored_to_the_bottom_gets_the_monitor_width() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();

    let _bar = open_bar(&mut koemawm, &mut shell);

    assert_eq!(
        shell.events.layer_configures.first().map(|c| (c.1, c.2)),
        Some((OUTPUT_SIZE.0 as u32, BAR_HEIGHT)),
        "the first configure gives the bar the monitor's width and its own height"
    );
}

#[test]
fn bar_reserves_its_height_from_the_usable_area() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    assert_eq!(
        koemawm.usable_area(),
        Rectangle::new((0, 0).into(), OUTPUT_SIZE.into())
    );

    let _bar = open_bar(&mut koemawm, &mut shell);

    assert_eq!(
        koemawm.usable_area(),
        Rectangle::new((0, 0).into(), (1280, 720 - 48).into())
    );
}

#[test]
fn destroying_the_bar_gives_the_area_back() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let bar = open_bar(&mut koemawm, &mut shell);

    bar.layer.destroy();
    bar.surface.destroy();
    koemawm.roundtrip(&mut shell);

    assert_eq!(
        koemawm.usable_area(),
        Rectangle::new((0, 0).into(), OUTPUT_SIZE.into())
    );
}

#[test]
fn shell_exiting_gives_the_area_back_and_koemawm_keeps_running() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut shell);

    drop(shell); // the shell process ends without destroying anything: its socket closes
    koemawm.dispatch();

    assert_eq!(
        koemawm.usable_area(),
        Rectangle::new((0, 0).into(), OUTPUT_SIZE.into())
    );
    let mut next = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut next);
    assert_eq!(
        koemawm.usable_area(),
        Rectangle::new((0, 0).into(), (1280, 720 - 48).into()),
        "a restarted shell can anchor its bar again"
    );
}

#[test]
fn windows_keep_their_place_and_focus_while_the_shell_falls_and_comes_back() {
    let mut koemawm = Headless::new();
    let mut a = koemawm.open_app(100, 100);
    let mut b = koemawm.open_app(100, 100);
    koemawm.place(&a, 300, 0);
    let mut shell = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut shell);
    let stacking = koemawm.stacking();
    let geometry = |k: &Headless| {
        let space = &k.state.space;
        stacking
            .iter()
            .map(|w| space.element_geometry(w))
            .collect::<Vec<_>>()
    };
    let places = geometry(&koemawm);

    drop(shell);
    koemawm.dispatch();
    koemawm.type_key(KEY_A);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert_eq!(koemawm.stacking(), stacking, "while the shell is down");
    assert_eq!(geometry(&koemawm), places);
    assert_eq!(b.client.events.keyboard_focus.as_ref(), Some(&b.surface));
    assert_eq!(b.client.events.keys, vec![KEY_A]);

    let mut restarted = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut restarted);
    koemawm.type_key(KEY_B);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert_eq!(koemawm.stacking(), stacking, "after the shell is back");
    assert_eq!(geometry(&koemawm), places);
    assert_eq!(b.client.events.keyboard_focus.as_ref(), Some(&b.surface));
    assert_eq!(b.client.events.keys, vec![KEY_A, KEY_B]);
    assert_eq!(a.client.events.keys, Vec::<u32>::new());
}

#[test]
fn maximized_window_fills_the_area_above_the_bar() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut shell);
    let mut app = koemawm.connect();

    let surface = open_maximized_window(&mut koemawm, &mut app);

    assert_eq!(app.events.toplevel_sizes.last(), Some(&(1280, 672)));
    assert_eq!(
        window_geometry(&koemawm, &koemawm.server_surface(&app, &surface)),
        Some(Rectangle::new((0, 0).into(), (1280, 672).into()))
    );
}

#[test]
fn maximized_window_follows_the_bar_coming_and_going() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.connect();
    let _surface = open_maximized_window(&mut koemawm, &mut app);
    assert_eq!(app.events.toplevel_sizes.last(), Some(&(1280, 720)));

    let mut shell = koemawm.connect();
    let bar = open_bar(&mut koemawm, &mut shell);
    koemawm.roundtrip(&mut app);
    assert_eq!(
        app.events.toplevel_sizes.last(),
        Some(&(1280, 672)),
        "the bar appearing shrinks the window"
    );

    bar.layer.destroy();
    bar.surface.destroy();
    koemawm.roundtrip(&mut shell);
    koemawm.roundtrip(&mut app);
    assert_eq!(
        app.events.toplevel_sizes.last(),
        Some(&(1280, 720)),
        "the bar going away gives the window its height back"
    );
}

#[test]
fn resizing_the_monitor_moves_the_bar_and_refits_maximized_windows() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut shell);
    let mut app = koemawm.connect();
    let surface = open_maximized_window(&mut koemawm, &mut app);

    let output = koemawm.output.clone();
    koemawm.state.resize_output(&output, (1600, 900).into());
    koemawm.roundtrip(&mut shell);
    koemawm.roundtrip(&mut app);

    assert_eq!(
        shell.events.layer_configures.last().map(|c| (c.1, c.2)),
        Some((1600, BAR_HEIGHT)),
        "the bar takes the new width"
    );
    assert_eq!(
        koemawm.usable_area(),
        Rectangle::new((0, 0).into(), (1600, 900 - 48).into()),
        "the bar stays on the new bottom edge"
    );
    assert_eq!(app.events.toplevel_sizes.last(), Some(&(1600, 852)));
    assert_eq!(
        window_geometry(&koemawm, &koemawm.server_surface(&app, &surface)).map(|g| g.loc),
        Some((0, 0).into())
    );
}

#[test]
fn bar_stays_in_front_of_a_window_that_overlaps_it() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let bar = open_bar(&mut koemawm, &mut shell);
    let mut app = koemawm.connect();
    let compositor: wl_compositor::WlCompositor = app.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = app.bind(6);
    let shm: wl_shm::WlShm = app.bind(1);
    let window = compositor.create_surface(&app.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&window, &app.qh, ());
    let _toplevel = xdg_surface.get_toplevel(&app.qh, ());
    window.commit();
    koemawm.roundtrip(&mut app);
    xdg_surface.ack_configure(app.events.xdg_configures[0]);
    window.attach(Some(&app.shm_buffer(&shm, 1280, 720)), 0, 0); // a floating window as big as the monitor
    window.commit();
    koemawm.roundtrip(&mut app);

    let in_the_bar = (640.0, 720.0 - 10.0).into();
    let above_the_bar = (640.0, 300.0).into();
    assert_eq!(
        koemawm.state.surface_under(in_the_bar).map(|(s, _)| s),
        Some(koemawm.server_surface(&shell, &bar.surface)),
        "the pointer over the bar reaches the bar, not the window under it"
    );
    assert_eq!(
        koemawm.state.surface_under(above_the_bar).map(|(s, _)| s),
        Some(koemawm.server_surface(&app, &window))
    );
}

#[test]
fn clicking_the_bar_does_not_raise_or_focus_the_window_under_it() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut shell);
    let mut behind = koemawm.open_app(1280, 720); // reaches under the bar
    let mut front = koemawm.open_app(200, 100);
    koemawm.sync(&mut [&mut behind, &mut front]);
    let stacking = koemawm.stacking();

    koemawm.click(640.0, 710.0);
    koemawm.sync(&mut [&mut behind, &mut front]);

    assert_eq!(
        koemawm.stacking(),
        stacking,
        "the window under the bar stays behind"
    );
    assert_eq!(front.client.events.keyboard_focus, Some(front.surface.clone()));
    assert_eq!(behind.client.events.keyboard_focus, None);
}

/// KoemaWM points a still pointer again when a layer surface changes under
/// it, and only then: the bar drawing again does not wake the app under the pointer, on its
/// content or on its title bar.
#[test]
fn the_bar_drawing_again_sends_no_motion_to_the_app_under_a_still_pointer() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let bar = open_bar(&mut koemawm, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    let mut app = koemawm.open_app(300, 200);
    koemawm.place(&app, 100, 100);

    for (x, y) in [(200.0, 200.0), (200.0, 90.0)] {
        koemawm.motion(x, y);
        koemawm.roundtrip(&mut app.client);
        let before = app.client.events.pointer_motions;
        for _ in 0..3 {
            let buffer = shell.shm_buffer(&shm, OUTPUT_SIZE.0, BAR_HEIGHT as i32);
            bar.surface.attach(Some(&buffer), 0, 0);
            bar.surface.commit();
            koemawm.roundtrip(&mut shell);
        }
        koemawm.roundtrip(&mut app.client);
        assert_eq!(app.client.events.pointer_motions, before, "at {x}, {y}");
    }
}
