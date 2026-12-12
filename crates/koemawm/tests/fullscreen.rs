//! "koemaWM sem tela" and "imagem renderizada": an app's window in tela cheia.

mod common;

use koemawm::render::BackgroundEffects;
use smithay::utils::{Logical, Rectangle};
use wayland_client::protocol::wl_shm;

use common::*;

const MAXIMIZED: u32 = 1;
const FULLSCREEN: u32 = 2;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// The app asks for tela cheia and draws at the size it is told.
fn go_fullscreen(koemawm: &mut Headless, app: &mut App) {
    app.toplevel.set_fullscreen(None);
    koemawm.sync(&mut [app]);
    koemawm.redraw_at_configured_size(app);
}

#[test]
fn a_fullscreen_window_covers_its_monitor_without_a_frame_and_in_front_of_the_bar() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut shell);
    let mut app = koemawm.open_decorated_app(400, 300, None);
    koemawm.place(&app, 100, 100);

    go_fullscreen(&mut koemawm, &mut app);

    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&OUTPUT_SIZE));
    assert!(app.client.events.toplevel_states.contains(&FULLSCREEN));
    assert!(!koemawm.window(&app).has_frame());
    assert_eq!(
        koemawm.geometry(&app),
        rect(0, 0, OUTPUT_SIZE.0, OUTPUT_SIZE.1),
        "the whole monitor, the bar's strip too, with no title bar"
    );
    assert_eq!(
        koemawm.state.surface_under((640.0, 710.0).into()).map(|(s, _)| s),
        Some(koemawm.server_surface(&app.client, &app.surface)),
        "over the bar the pointer reaches the fullscreen window"
    );
}

#[test]
fn fullscreen_uses_the_windows_monitor_or_the_one_the_app_names() {
    let mut koemawm = Headless::new();
    koemawm.add_output((1920, 1080));
    let mut app = koemawm.open_app(400, 300);
    // its centre, (1380, 150), on the second monitor
    koemawm.place(&app, 1180, 0);

    go_fullscreen(&mut koemawm, &mut app);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1920, 1080)));
    assert_eq!(koemawm.geometry(&app), rect(1280, 0, 1920, 1080));

    let mut on_first = koemawm.open_app(400, 300);
    koemawm.place(&on_first, 100, 100);
    koemawm.roundtrip(&mut on_first.client);
    let second = on_first.client.bind_output(1);
    on_first.toplevel.set_fullscreen(Some(&second));
    koemawm.sync(&mut [&mut on_first]);
    koemawm.redraw_at_configured_size(&mut on_first);
    assert_eq!(on_first.client.events.toplevel_sizes.last(), Some(&(1920, 1080)));
    assert_eq!(koemawm.geometry(&on_first), rect(1280, 0, 1920, 1080));
}

#[test]
fn a_fullscreen_window_sent_to_the_neighbouring_monitor_stays_fullscreen_there() {
    let mut koemawm = Headless::new();
    koemawm.add_output((1920, 1080));
    let mut app = koemawm.open_app(400, 300);
    go_fullscreen(&mut koemawm, &mut app);

    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw_at_configured_size(&mut app);

    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(1920, 1080)));
    assert!(app.client.events.toplevel_states.contains(&FULLSCREEN));
    assert_eq!(koemawm.geometry(&app), rect(1280, 0, 1920, 1080));
}

#[test]
fn leaving_fullscreen_puts_the_window_back_where_it_was_at_its_size() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_decorated_app(400, 300, None);
    koemawm.place(&app, 100, 100);
    let before = koemawm.geometry(&app);
    go_fullscreen(&mut koemawm, &mut app);

    app.toplevel.unset_fullscreen();
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw_at_configured_size(&mut app);

    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(400, 300)));
    assert!(!app.client.events.toplevel_states.contains(&FULLSCREEN));
    assert!(koemawm.window(&app).has_frame(), "the frame comes back");
    assert_eq!(koemawm.geometry(&app), before);
}

#[test]
fn a_maximised_window_leaves_fullscreen_maximised_and_then_restores_to_its_place() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let _bar = open_bar(&mut koemawm, &mut shell);
    let mut app = koemawm.open_decorated_app(400, 300, None);
    koemawm.place(&app, 100, 100);
    let before = koemawm.geometry(&app);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw_at_configured_size(&mut app);
    go_fullscreen(&mut koemawm, &mut app);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&OUTPUT_SIZE));

    app.toplevel.unset_fullscreen();
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw_at_configured_size(&mut app);
    assert!(app.client.events.toplevel_states.contains(&MAXIMIZED));
    assert_eq!(koemawm.geometry(&app), koemawm.usable_area(), "maximised again");

    koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]);
    koemawm.sync(&mut [&mut app]);
    koemawm.redraw_at_configured_size(&mut app);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(400, 300)));
    assert_eq!(
        koemawm.geometry(&app),
        before,
        "back where it was before maximising"
    );
}

#[test]
fn a_window_that_takes_the_focus_comes_in_front_of_the_fullscreen_one_and_so_does_the_bar() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let bar = open_bar(&mut koemawm, &mut shell);
    let mut app = koemawm.open_app(400, 300);
    go_fullscreen(&mut koemawm, &mut app);

    koemawm.click(640.0, 710.0);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.button_presses.len(),
        1,
        "a press over the bar goes to the fullscreen window"
    );

    let mut other = koemawm.open_app(200, 100);
    koemawm.sync(&mut [&mut app, &mut other]);
    assert_eq!(other.client.events.keyboard_focus, Some(other.surface.clone()));
    assert_eq!(koemawm.stacking().last(), Some(&koemawm.window(&other)));
    assert_eq!(
        koemawm.state.surface_under((640.0, 710.0).into()).map(|(s, _)| s),
        Some(koemawm.server_surface(&shell, &bar.surface)),
        "the bar is in front of the fullscreen window again"
    );
    assert_eq!(
        app.client.events.toplevel_sizes.last(),
        Some(&OUTPUT_SIZE),
        "and that one stays fullscreen behind"
    );
}

#[test]
fn the_shadow_of_a_window_on_the_neighbouring_monitor_does_not_take_the_fullscreen_one_out_of_the_front() {
    let mut koemawm = Headless::new();
    let left = koemawm.output.clone();
    koemawm.add_output(OUTPUT_SIZE);
    let mut app = koemawm.open_app(400, 300);
    go_fullscreen(&mut koemawm, &mut app);

    let other = koemawm.open_decorated_app(400, 300, None);
    // right at the edge: only its shadow crosses onto the fullscreen window's monitor
    koemawm.place(&other, 1280, 100);
    assert!(koemawm.window(&other).has_frame());
    assert!(koemawm.window(&other).bbox().loc.x < 0, "the shadow reaches out");
    assert_eq!(koemawm.stacking().last(), Some(&koemawm.window(&other)));

    assert_eq!(koemawm.state.fullscreen_on(&left), Some(koemawm.window(&app)));
}

// "Imagem renderizada": needs Mesa's software EGL device, like tests/blur.rs.
#[test]
fn the_fullscreen_window_is_drawn_over_the_bar_until_another_window_comes_in_front() {
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect();
    let bar = open_bar(&mut koemawm, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    let red = |_, _| [0, 0, 255, 255];
    bar.surface
        .attach(Some(&shell.painted_buffer(&shm, 1280, 48, Some(red))), 0, 0);
    bar.surface.commit();
    koemawm.roundtrip(&mut shell);
    let mut app = koemawm.open_app(400, 300);
    app.toplevel.set_fullscreen(None);
    koemawm.sync(&mut [&mut app]);
    app.xdg_surface
        .ack_configure(*app.client.events.xdg_configures.last().unwrap());
    let blue = |_, _| [255, 0, 0, 255];
    let buffer = app.client.painted_buffer(&app.shm, 1280, 720, Some(blue));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koemawm.roundtrip(&mut app.client);
    let in_the_bar = (640, 700);

    let fullscreen = render(&mut koemawm, &mut effects, &mut renderer);
    let _other = koemawm.open_app(200, 100);
    let behind = render(&mut koemawm, &mut effects, &mut renderer);

    assert_eq!(
        red_at(&fullscreen, in_the_bar.0, in_the_bar.1),
        0,
        "the window, not the bar"
    );
    assert_eq!(red_at(&behind, in_the_bar.0, in_the_bar.1), 255, "the bar again");
}
