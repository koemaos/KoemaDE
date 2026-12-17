//! "Koema Comp sem tela": each monitor's own scale, what apps are told of it, and logical sizes.

mod common;

use std::time::Instant;

use koema_comp::render::BackgroundEffects;
use smithay::{
    output::{Mode, Output, PhysicalProperties, Subpixel},
    utils::{Rectangle, Transform},
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::wp_fractional_scale_manager_v1, viewporter::client::wp_viewporter,
};

use common::*;

/// The window of `app` asks for its fractional scale, as an app that knows fractional scales
/// does right after creating its surface.
fn ask_for_fractional_scale(koema_comp: &mut Headless, app: &mut App) {
    let manager: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1 = app.client.bind(1);
    manager.get_fractional_scale(&app.surface, &app.client.qh, ());
    koema_comp.roundtrip(&mut app.client);
}

/// A redraw check of every monitor, as each mode's glue runs after drawing.
fn after_redraw(koema_comp: &mut Headless, apps: &mut [&mut App]) {
    let outputs: Vec<Output> = koema_comp.state.space.outputs().cloned().collect();
    for output in outputs {
        koema_comp
            .state
            .send_frame_callbacks(&output, true, Instant::now());
    }
    koema_comp.sync(apps);
}

#[test]
fn apps_are_told_the_scale_of_the_monitor_their_window_is_on() {
    let mut koema_comp = Headless::new();
    koema_comp.state.chosen_scales.insert("headless-1".into(), 1.5);
    let right = koema_comp.add_output((1920, 1080));
    let mut app = koema_comp.open_app(400, 300);
    ask_for_fractional_scale(&mut koema_comp, &mut app);
    assert_eq!(
        app.client.events.preferred_scales,
        [120],
        "1, in 120ths, on the left monitor"
    );

    // apps that only know whole scales are told the next one up
    let output = app.client.bind_output(1);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.output_scales, [2]);
    output.release();

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    after_redraw(&mut koema_comp, &mut [&mut app]);
    assert_eq!(koema_comp.state.output_of(&koema_comp.window(&app)), Some(right));
    assert_eq!(app.client.events.preferred_scales, [120, 180]);
    after_redraw(&mut koema_comp, &mut [&mut app]);
    assert_eq!(app.client.events.preferred_scales, [120, 180], "told once");
}

/// Registers a monitor named `name` of `pixels` that says it is `mm` millimetres big.
fn add_monitor(koema_comp: &mut Headless, name: &str, mm: (i32, i32), pixels: (i32, i32)) -> Output {
    let properties = PhysicalProperties {
        size: mm.into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Teste".into(),
        serial_number: name.into(),
    };
    let mode = Mode {
        size: pixels.into(),
        refresh: 60_000,
    };
    koema_comp
        .state
        .add_output(name.into(), properties, mode, Transform::Normal)
}

fn scale(output: &Output) -> f64 {
    output.current_scale().fractional_scale()
}

#[test]
fn the_automatic_scale_comes_from_the_monitors_size_and_resolution() {
    let mut koema_comp = Headless::new();
    assert_eq!(scale(&koema_comp.output), 1.0, "a monitor that gives no size");
    let monitors = [
        // (what, millimetres, pixels, scale)
        ("24\" 1080p", (531, 299), (1920, 1080), 1.0),
        ("27\" 1440p", (597, 336), (2560, 1440), 1.0),
        ("27\" 4K", (597, 336), (3840, 2160), 1.5),
        ("32\" 4K", (708, 398), (3840, 2160), 1.25),
        ("13,3\" 1080p laptop", (294, 165), (1920, 1080), 1.5),
        ("14\" 2880x1800 laptop", (302, 189), (2880, 1800), 2.25),
        ("15,6\" 4K laptop", (344, 194), (3840, 2160), 2.5),
        ("never above 3", (344, 194), (7680, 4320), 3.0),
        ("no size", (0, 0), (3840, 2160), 1.0),
        (
            "the aspect ratio where the size goes",
            (160, 90),
            (1920, 1080),
            1.0,
        ),
        ("the same, 16:10", (160, 100), (2560, 1600), 1.0),
        (
            "a size that does not fit the picture",
            (600, 150),
            (3840, 2160),
            1.0,
        ),
    ];
    for (index, (what, mm, pixels, expected)) in monitors.into_iter().enumerate() {
        let output = add_monitor(&mut koema_comp, &format!("teste-{index}"), mm, pixels);
        assert_eq!(scale(&output), expected, "{what}");
    }
}

#[test]
fn a_scale_chosen_by_monitor_name_wins_over_the_automatic_one() {
    let mut koema_comp = Headless::new();
    koema_comp.state.chosen_scales.insert("DP-2".into(), 1.75);
    let chosen = add_monitor(&mut koema_comp, "DP-2", (0, 0), (1920, 1080));
    let other = add_monitor(&mut koema_comp, "DP-3", (597, 336), (3840, 2160));
    assert_eq!(scale(&chosen), 1.75);
    assert_eq!(scale(&other), 1.5, "the other monitor keeps its automatic scale");
    // positions and sizes in the space are logical: 1920 / 1.75 is 1097.14, rounded up; "DP-"
    // comes before "headless-" in name order
    assert_eq!(
        koema_comp.state.space.output_geometry(&chosen),
        Some(Rectangle::new((0, 0).into(), (1098, 618).into()))
    );
    assert_eq!(
        koema_comp.state.space.output_geometry(&other),
        Some(Rectangle::new((1098, 0).into(), (2560, 1440).into()))
    );
}

#[test]
fn a_scale_changed_while_running_lays_out_the_monitors_bars_and_windows_again() {
    let mut koema_comp = Headless::new();
    let left = koema_comp.output.clone();
    let right = koema_comp.add_output((1920, 1080));
    let mut shell = koema_comp.connect_shell();
    let bar = open_bar(&mut koema_comp, &mut shell);
    let mut maximized = koema_comp.connect();
    let maximized_surface = open_maximized_window(&mut koema_comp, &mut maximized);
    let mut near = koema_comp.open_app(400, 300);
    koema_comp.place(&near, 100, 100);
    let mut far = koema_comp.open_app(200, 100);
    koema_comp.place(&far, 900, 500);
    let mut other = koema_comp.open_app(400, 300);
    koema_comp.place(&other, 1380, 100);
    ask_for_fractional_scale(&mut koema_comp, &mut near);
    let output = near.client.bind_output(0);
    koema_comp.roundtrip(&mut near.client);

    koema_comp.state.set_output_scale(&left, 2.0);
    koema_comp.sync(&mut [&mut near, &mut far, &mut other]);
    koema_comp.roundtrip(&mut maximized);
    koema_comp.roundtrip(&mut shell);

    // 1280x720 pixels at 2 are 640x360 logical; the monitor to the right closes up with its window
    assert_eq!(
        koema_comp.state.space.output_geometry(&left),
        Some(Rectangle::new((0, 0).into(), (640, 360).into()))
    );
    assert_eq!(
        koema_comp.state.space.output_geometry(&right).unwrap().loc,
        (640, 0).into()
    );
    assert_eq!(koema_comp.geometry(&other).loc, (740, 100).into());
    // the bar spans the new width and the usable area above it is in logical units
    assert_eq!(shell.events.layer_configures.last().unwrap().1, 640);
    assert_eq!(
        koema_comp.state.usable_area(&left),
        Rectangle::new((0, 0).into(), (640, 360 - BAR_HEIGHT as i32).into())
    );
    assert_eq!(
        maximized.events.toplevel_sizes.last(),
        Some(&(640, 360 - BAR_HEIGHT as i32))
    );
    // a window keeps its place and logical size; one whose centre would fall off the monitor
    // goes to the same relative place in it
    assert_eq!(
        koema_comp.geometry(&near),
        Rectangle::new((100, 100).into(), (400, 300).into())
    );
    // its centre (1000, 550) of 1280x720 goes to (500, 275) of 640x360
    assert_eq!(koema_comp.geometry(&far).loc, (500 - 100, 275 - 50).into());
    assert_eq!(
        koema_comp.state.output_of(&koema_comp.window(&far)),
        Some(left.clone())
    );
    // the apps hear of it
    assert_eq!(near.client.events.output_scales, [1, 2]);
    after_redraw(&mut koema_comp, &mut [&mut near]);
    assert_eq!(near.client.events.preferred_scales, [120, 240]);
    drop((bar, output, maximized_surface));
}

#[test]
fn a_window_keeps_its_logical_size_across_monitors_of_different_scales() {
    let mut koema_comp = Headless::new();
    koema_comp.state.chosen_scales.insert("headless-1".into(), 2.0);
    let dense = koema_comp.add_output((2560, 1440));
    let mut shell = koema_comp.connect_shell();
    let on_dense = shell.bind_output(1);
    let bar = open_bar_on(&mut koema_comp, &mut shell, Some(&on_dense));
    // the bar is told the scale of the monitor it is anchored on, not of the one under the pointer
    let manager: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1 = shell.bind(1);
    manager.get_fractional_scale(&bar.surface, &shell.qh, ());
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.preferred_scales, [240]);
    // its usable area is in logical units: 2560x1440 pixels at 2, less the bar
    assert_eq!(
        koema_comp.state.usable_area(&dense),
        Rectangle::new((1280, 0).into(), (1280, 720 - BAR_HEIGHT as i32).into())
    );

    let mut app = koema_comp.open_app(400, 300);
    let configures = app.client.events.toplevel_sizes.clone();
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    after_redraw(&mut koema_comp, &mut [&mut app]);
    assert_eq!(koema_comp.state.output_of(&koema_comp.window(&app)), Some(dense));
    assert_eq!(koema_comp.geometry(&app).size, (400, 300).into());
    assert_eq!(
        app.client.events.toplevel_sizes, configures,
        "the app is not asked for another size"
    );
}

#[test]
fn the_pointer_is_always_on_a_monitor_across_a_border_at_a_fractional_position() {
    let mut koema_comp = Headless::new();
    let left = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&left, 1.5);
    // chosen, so that plugging the next one in, which may change the scales, keeps it
    koema_comp.state.chosen_scales.insert(left.name(), 1.5);
    let right = koema_comp.add_output((1920, 1080));
    // 1280 / 1.5 is 853.33 logical pixels, rounded up
    assert_eq!(
        koema_comp.state.space.output_geometry(&right).unwrap().loc,
        (854, 0).into()
    );
    for step in 0..=40 {
        let x = 852.0 + step as f64 * 0.05;
        koema_comp.motion(x, 500.0);
        let at = koema_comp.state.seat.get_pointer().unwrap().current_location();
        assert!(
            koema_comp.state.space.output_under(at).next().is_some(),
            "moving to {x} leaves the pointer at {at:?}, on no monitor"
        );
    }
}

#[test]
fn a_point_in_the_koema_comp_window_is_on_the_monitor_drawn_there_at_its_scale() {
    let mut koema_comp = Headless::new();
    koema_comp.state.chosen_scales.insert("headless-1".into(), 2.0);
    // the window is 1280 + 1920 pixels wide; the second monitor is 960 logical pixels wide
    koema_comp.add_output((1920, 1080));
    let point = |x: f64, y: f64| koema_comp.state.window_point((x, y).into());
    assert_eq!(point(100.0, 100.0), Some((100.0, 100.0).into()));
    assert_eq!(point(1279.0, 700.0), Some((1279.0, 700.0).into()));
    assert_eq!(point(1280.0, 100.0), Some((1280.0, 50.0).into()));
    assert_eq!(point(3199.0, 1079.0), Some((1280.0 + 959.5, 539.5).into()));
}

// "Imagem renderizada": the monitor stays 1280x720 pixels, so the helpers of `common` draw it
// unchanged; only its logical size shrinks with the scale.

/// One-pixel black and white stripes: sharp only if drawn pixel for pixel.
fn fine_stripes(x: i32, _: i32) -> [u8; 4] {
    if x % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] }
}

/// The shell's bar on the monitor, with a Desfoque over all of it of `corner_radius` and
/// strength 3, in logical units.
fn blurred_bar(koema_comp: &mut Headless) -> (TestClient, Bar) {
    let mut shell = koema_comp.connect_shell();
    let (bar, effects) = open_bar_with_effects(koema_comp, &mut shell);
    let width = shell.events.layer_configures.last().unwrap().1 as i32;
    effects.set_blur(0, 0, width, BAR_HEIGHT as i32, 12, 3);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    (shell, bar)
}

/// The `width` x `height` part of `image` at (`x`, `y`).
fn crop(image: &[u8], x: i32, y: i32, width: i32, height: i32) -> Vec<u8> {
    (y..y + height)
        .flat_map(|row| {
            let start = ((row * OUTPUT_SIZE.0 + x) * 4) as usize;
            image[start..start + width as usize * 4].to_vec()
        })
        .collect()
}

fn red(image: &[u8], x: i32, y: i32) -> u8 {
    image[((y * OUTPUT_SIZE.0 + x) * 4) as usize]
}

#[test]
fn at_scale_2_an_app_drawing_at_twice_the_size_is_sharp_and_the_bar_blurs_it() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 2.0);
    // a 200x150 window drawn at buffer scale 2, partly behind the bar (y 312 to 360)
    let mut app = koema_comp.open_app(200, 150);
    koema_comp.place(&app, 100, 200);
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(fine_stripes));
    app.surface.set_buffer_scale(2);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let (_shell, _bar) = blurred_bar(&mut koema_comp);

    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    // the window starts at (200, 400) pixels; the bar at y 624
    assert_eq!((red(&image, 300, 500), red(&image, 301, 500)), (255, 0), "sharp");
    let grey = red(&image, 300, 680);
    assert!((96..=160).contains(&grey), "behind the bar: {grey}");
    assert_eq!(red(&image, 300, 380), red(&image, 1000, 100), "above the window");
    reference::assert_matches_reference("scale-2", (480, 360), &crop(&image, 160, 360, 480, 360));
}

#[test]
fn at_scale_1_25_an_app_drawing_through_a_viewport_is_sharp_and_the_bar_blurs_it() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 1.25);
    // 1024x576 logical: a 200x192 window drawn at 250x240 pixels, partly behind the bar (y 528)
    let mut app = koema_comp.open_app(200, 192);
    koema_comp.place(&app, 100, 380);
    let viewporter: wp_viewporter::WpViewporter = app.client.bind(1);
    let viewport = viewporter.get_viewport(&app.surface, &app.client.qh, ());
    viewport.set_destination(200, 192);
    let buffer = app.client.painted_buffer(&app.shm, 250, 240, Some(fine_stripes));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(koema_comp.geometry(&app).size, (200, 192).into());
    let (_shell, _bar) = blurred_bar(&mut koema_comp);

    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    // the window is at (125, 475) to (375, 715) pixels; the bar from y 660
    assert_eq!((red(&image, 200, 550), red(&image, 201, 550)), (0, 255), "sharp");
    let grey = red(&image, 200, 690);
    assert!((96..=160).contains(&grey), "behind the bar: {grey}");
    reference::assert_matches_reference("scale-1.25", (320, 280), &crop(&image, 100, 440, 320, 280));
}
