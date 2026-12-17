//! "Koema Comp sem tela": the Barra de Tarefas, the usable area it reserves and maximised windows.

mod common;

use smithay::utils::Rectangle;
use wayland_client::protocol::{wl_compositor, wl_shm};
use wayland_protocols::xdg::shell::client::xdg_wm_base;

use common::*;

#[test]
fn bar_anchored_to_the_bottom_gets_the_monitor_width() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();

    let _bar = open_bar(&mut koema_comp, &mut shell);

    assert_eq!(
        shell.events.layer_configures.first().map(|c| (c.1, c.2)),
        Some((OUTPUT_SIZE.0 as u32, BAR_HEIGHT)),
        "the first configure gives the bar the monitor's width and its own height"
    );
}

#[test]
fn bar_reserves_its_height_from_the_usable_area() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    assert_eq!(
        koema_comp.usable_area(),
        Rectangle::new((0, 0).into(), OUTPUT_SIZE.into())
    );

    let _bar = open_bar(&mut koema_comp, &mut shell);

    assert_eq!(
        koema_comp.usable_area(),
        Rectangle::new((0, 0).into(), (1280, 720 - 48).into())
    );
}

#[test]
fn destroying_the_bar_gives_the_area_back() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let bar = open_bar(&mut koema_comp, &mut shell);

    bar.layer.destroy();
    bar.surface.destroy();
    koema_comp.roundtrip(&mut shell);

    assert_eq!(
        koema_comp.usable_area(),
        Rectangle::new((0, 0).into(), OUTPUT_SIZE.into())
    );
}

#[test]
fn shell_exiting_gives_the_area_back_and_koema_comp_keeps_running() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);

    drop(shell); // the shell process ends without destroying anything: its socket closes
    koema_comp.dispatch();

    assert_eq!(
        koema_comp.usable_area(),
        Rectangle::new((0, 0).into(), OUTPUT_SIZE.into())
    );
    let mut next = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut next);
    assert_eq!(
        koema_comp.usable_area(),
        Rectangle::new((0, 0).into(), (1280, 720 - 48).into()),
        "a restarted shell can anchor its bar again"
    );
}

#[test]
fn windows_keep_their_place_and_focus_while_the_shell_falls_and_comes_back() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(100, 100);
    let mut b = koema_comp.open_app(100, 100);
    koema_comp.place(&a, 300, 0);
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let stacking = koema_comp.stacking();
    let geometry = |k: &Headless| {
        let space = &k.state.space;
        stacking
            .iter()
            .map(|w| space.element_geometry(w))
            .collect::<Vec<_>>()
    };
    let places = geometry(&koema_comp);

    drop(shell);
    koema_comp.dispatch();
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut a, &mut b]);
    assert_eq!(koema_comp.stacking(), stacking, "while the shell is down");
    assert_eq!(geometry(&koema_comp), places);
    assert_eq!(b.client.events.keyboard_focus.as_ref(), Some(&b.surface));
    assert_eq!(b.client.events.keys, vec![KEY_A]);

    let mut restarted = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut restarted);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut a, &mut b]);
    assert_eq!(koema_comp.stacking(), stacking, "after the shell is back");
    assert_eq!(geometry(&koema_comp), places);
    assert_eq!(b.client.events.keyboard_focus.as_ref(), Some(&b.surface));
    assert_eq!(b.client.events.keys, vec![KEY_A, KEY_B]);
    assert_eq!(a.client.events.keys, Vec::<u32>::new());
}

#[test]
fn maximized_window_fills_the_area_above_the_bar() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let mut app = koema_comp.connect();

    let surface = open_maximized_window(&mut koema_comp, &mut app);

    assert_eq!(app.events.toplevel_sizes.last(), Some(&(1280, 672)));
    assert_eq!(
        window_geometry(&koema_comp, &koema_comp.server_surface(&app, &surface)),
        Some(Rectangle::new((0, 0).into(), (1280, 672).into()))
    );
}

#[test]
fn maximized_window_follows_the_bar_coming_and_going() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.connect();
    let _surface = open_maximized_window(&mut koema_comp, &mut app);
    assert_eq!(app.events.toplevel_sizes.last(), Some(&(1280, 720)));

    let mut shell = koema_comp.connect();
    let bar = open_bar(&mut koema_comp, &mut shell);
    koema_comp.roundtrip(&mut app);
    assert_eq!(
        app.events.toplevel_sizes.last(),
        Some(&(1280, 672)),
        "the bar appearing shrinks the window"
    );

    bar.layer.destroy();
    bar.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    koema_comp.roundtrip(&mut app);
    assert_eq!(
        app.events.toplevel_sizes.last(),
        Some(&(1280, 720)),
        "the bar going away gives the window its height back"
    );
}

#[test]
fn resizing_the_monitor_moves_the_bar_and_refits_maximized_windows() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let mut app = koema_comp.connect();
    let surface = open_maximized_window(&mut koema_comp, &mut app);

    let output = koema_comp.output.clone();
    koema_comp.state.resize_output(&output, (1600, 900).into());
    koema_comp.roundtrip(&mut shell);
    koema_comp.roundtrip(&mut app);

    assert_eq!(
        shell.events.layer_configures.last().map(|c| (c.1, c.2)),
        Some((1600, BAR_HEIGHT)),
        "the bar takes the new width"
    );
    assert_eq!(
        koema_comp.usable_area(),
        Rectangle::new((0, 0).into(), (1600, 900 - 48).into()),
        "the bar stays on the new bottom edge"
    );
    assert_eq!(app.events.toplevel_sizes.last(), Some(&(1600, 852)));
    assert_eq!(
        window_geometry(&koema_comp, &koema_comp.server_surface(&app, &surface)).map(|g| g.loc),
        Some((0, 0).into())
    );
}

#[test]
fn bar_stays_in_front_of_a_window_that_overlaps_it() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let bar = open_bar(&mut koema_comp, &mut shell);
    let mut app = koema_comp.connect();
    let compositor: wl_compositor::WlCompositor = app.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = app.bind(6);
    let shm: wl_shm::WlShm = app.bind(1);
    let window = compositor.create_surface(&app.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&window, &app.qh, ());
    let _toplevel = xdg_surface.get_toplevel(&app.qh, ());
    window.commit();
    koema_comp.roundtrip(&mut app);
    xdg_surface.ack_configure(app.events.xdg_configures[0]);
    window.attach(Some(&app.shm_buffer(&shm, 1280, 720)), 0, 0); // a floating window as big as the monitor
    window.commit();
    koema_comp.roundtrip(&mut app);

    let in_the_bar = (640.0, 720.0 - 10.0).into();
    let above_the_bar = (640.0, 300.0).into();
    assert_eq!(
        koema_comp.state.surface_under(in_the_bar).map(|(s, _)| s),
        Some(koema_comp.server_surface(&shell, &bar.surface)),
        "the pointer over the bar reaches the bar, not the window under it"
    );
    assert_eq!(
        koema_comp.state.surface_under(above_the_bar).map(|(s, _)| s),
        Some(koema_comp.server_surface(&app, &window))
    );
}

#[test]
fn clicking_the_bar_does_not_raise_or_focus_the_window_under_it() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let mut behind = koema_comp.open_app(1280, 720); // reaches under the bar
    let mut front = koema_comp.open_app(200, 100);
    koema_comp.sync(&mut [&mut behind, &mut front]);
    let stacking = koema_comp.stacking();

    koema_comp.click(640.0, 710.0);
    koema_comp.sync(&mut [&mut behind, &mut front]);

    assert_eq!(
        koema_comp.stacking(),
        stacking,
        "the window under the bar stays behind"
    );
    assert_eq!(front.client.events.keyboard_focus, Some(front.surface.clone()));
    assert_eq!(behind.client.events.keyboard_focus, None);
}

/// Koema Comp points a still pointer again when a layer surface changes under
/// it, and only then: the bar drawing again does not wake the app under the pointer, on its
/// content or on its title bar.
#[test]
fn the_bar_drawing_again_sends_no_motion_to_the_app_under_a_still_pointer() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect();
    let bar = open_bar(&mut koema_comp, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    let mut app = koema_comp.open_app(300, 200);
    koema_comp.place(&app, 100, 100);

    for (x, y) in [(200.0, 200.0), (200.0, 90.0)] {
        koema_comp.motion(x, y);
        koema_comp.roundtrip(&mut app.client);
        let before = app.client.events.pointer_motions;
        for _ in 0..3 {
            let buffer = shell.shm_buffer(&shm, OUTPUT_SIZE.0, BAR_HEIGHT as i32);
            bar.surface.attach(Some(&buffer), 0, 0);
            bar.surface.commit();
            koema_comp.roundtrip(&mut shell);
        }
        koema_comp.roundtrip(&mut app.client);
        assert_eq!(app.client.events.pointer_motions, before, "at {x}, {y}");
    }
}
