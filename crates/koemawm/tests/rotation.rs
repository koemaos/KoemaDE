//! "koemaWM sem tela": a monitor's `rotation` in `koemawm.toml`. The output tells
//! its transform, everything laid out follows the size the user sees, and what is drawn or
//! captured comes out the way the user sees the monitor. Rendering needs Mesa's software EGL
//! device, like tests/blur.rs.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use koemawm::render::BackgroundEffects;
use smithay::{
    input::keyboard::Keycode,
    output::Output,
    utils::{Logical, Rectangle, Transform},
};

const PRINT: Keycode = Keycode::new(99 + 8);
/// The window's colour as the buffer's pixels have it (blue, green, red, alpha).
const ORANGE: [u8; 4] = [0, 128, 255, 255];
/// And as a picture read back has it (red, green, blue).
const ORANGE_RGB: [u8; 3] = [255, 128, 0];

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn geometry(koemawm: &Headless, output: &Output) -> Rectangle<i32, Logical> {
    koemawm.state.space.output_geometry(output).unwrap()
}

fn dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("rotation-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The first monitor (1280x720) with `rotation`, as the file says it, saved and read.
fn rotate(koemawm: &mut Headless, dir: &Path, rotation: u16) {
    let text = format!(
        "[[arrangement]]\n[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"0\"\nrotation = {rotation}\n"
    );
    std::fs::write(dir.join("koemawm.toml"), text).unwrap();
    koemawm.state.load_config(dir);
    assert_eq!(koemawm.state.config_errors, vec![]);
}

/// A window of `ORANGE` at (`x`, `y`), `w` x `h`.
fn orange(koemawm: &mut Headless, (x, y): (i32, i32), (w, h): (i32, i32)) -> App {
    let mut app = koemawm.open_app(w, h);
    koemawm.place(&app, x, y);
    let buffer = app.client.painted_buffer(&app.shm, w, h, Some(|_, _| ORANGE));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, w, h);
    app.surface.commit();
    koemawm.roundtrip(&mut app.client);
    app
}

fn is_orange(frame: &[u8], x: i32, y: i32) -> bool {
    let at = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    frame[at..at + 3] == ORANGE_RGB
}

#[test]
fn a_quarter_turn_swaps_the_logical_size_and_moves_the_neighbours() {
    let dir = dir("size");
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    let second = koemawm.add_monitor("1", (1920, 1080));
    assert_eq!(geometry(&koemawm, &second), rect(1280, 0, 1920, 1080));

    for (rotation, size) in [
        (90, (720, 1280)),
        (180, (1280, 720)),
        (270, (720, 1280)),
        (0, (1280, 720)),
    ] {
        let text = format!(
            "[[arrangement]]\n[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"0\"\nrotation = {rotation}\n\
             [[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"1\"\nx = {}\n",
            size.0
        );
        std::fs::write(dir.join("koemawm.toml"), text).unwrap();
        koemawm.state.load_config(&dir);
        assert_eq!(koemawm.state.config_errors, vec![], "{rotation}");
        assert_eq!(
            geometry(&koemawm, &first),
            rect(0, 0, size.0, size.1),
            "{rotation}"
        );
        // the neighbour is where the turned monitor ends, not where its mode did
        assert_eq!(
            geometry(&koemawm, &second),
            rect(size.0, 0, 1920, 1080),
            "{rotation}"
        );
    }
}

#[test]
fn the_bar_a_maximized_window_and_the_usable_area_follow_the_rotation() {
    let dir = dir("areas");
    let mut koemawm = Headless::new();
    let mut c = koemawm.connect();
    let bar = open_bar(&mut koemawm, &mut c);
    let window = open_maximized_window(&mut koemawm, &mut c);
    let server = koemawm.server_surface(&c, &window);
    assert_eq!(koemawm.usable_area(), rect(0, 0, 1280, 720 - BAR_HEIGHT as i32));
    assert_eq!(window_geometry(&koemawm, &server), Some(koemawm.usable_area()));

    rotate(&mut koemawm, &dir, 90);
    koemawm.roundtrip(&mut c);
    // the bar is as wide as the monitor the user sees, along its bottom edge
    let (_, width, height) = *c.events.layer_configures.last().unwrap();
    assert_eq!((width, height), (720, BAR_HEIGHT));
    assert_eq!(koemawm.usable_area(), rect(0, 0, 720, 1280 - BAR_HEIGHT as i32));
    // the window is told to fill it (it draws that size when it next commits)
    assert_eq!(
        *c.events.toplevel_sizes.last().unwrap(),
        (720, 1280 - BAR_HEIGHT as i32)
    );

    // and back
    rotate(&mut koemawm, &dir, 0);
    koemawm.roundtrip(&mut c);
    assert_eq!(koemawm.output.current_transform(), Transform::Normal);
    assert_eq!(koemawm.usable_area(), rect(0, 0, 1280, 720 - BAR_HEIGHT as i32));
    assert_eq!(
        *c.events.toplevel_sizes.last().unwrap(),
        (1280, 720 - BAR_HEIGHT as i32)
    );
    drop(bar);
}

#[test]
fn what_is_drawn_at_the_logical_top_left_is_at_the_corner_the_user_sees_it_in() {
    let dir = dir("pixels");
    let mut koemawm = Headless::new();
    let _app = orange(&mut koemawm, (0, 0), (100, 60));
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();

    // the buffer is the monitor's own, 1280x720; the picture turns clockwise, so the logical top
    // left goes to the top right at 90, to the bottom right at 180 and to the bottom left at 270.
    // The window's middle (50, 30) of the logical picture, and a point of each other corner
    let (w, h) = OUTPUT_SIZE;
    let cases = [
        (0, (50, 30)),
        (90, (w - 1 - 30, 50)),
        (180, (w - 1 - 50, h - 1 - 30)),
        (270, (30, h - 1 - 50)),
    ];
    for (rotation, (x, y)) in cases {
        rotate(&mut koemawm, &dir, rotation);
        let frame = render(&mut koemawm, &mut effects, &mut renderer);
        assert!(
            is_orange(&frame, x, y),
            "at {rotation}°: the window's middle is at ({x}, {y})"
        );
        let lit = (0..w)
            .flat_map(|x| (0..h).map(move |y| (x, y)))
            .filter(|&(x, y)| is_orange(&frame, x, y))
            .count();
        // a 100x60 window and nothing else: its picture is turned, not stretched or repeated
        assert_eq!(lit, 100 * 60, "at {rotation}°");
        // the turned window is 60 wide and 100 tall at a quarter turn
        let (sw, sh) = if rotation % 180 == 0 { (100, 60) } else { (60, 100) };
        let (left, top) = match rotation {
            0 => (0, 0),
            90 => (w - sw, 0),
            180 => (w - sw, h - sh),
            _ => (0, h - sh),
        };
        for (x, y) in [(left, top), (left + sw - 1, top + sh - 1)] {
            assert!(is_orange(&frame, x, y), "at {rotation}°: the corner ({x}, {y})");
        }
    }
}

#[test]
fn the_pointer_reaches_the_far_logical_corner_and_not_beyond() {
    let dir = dir("pointer");
    let mut koemawm = Headless::new();
    let at = |koemawm: &Headless| koemawm.state.seat.get_pointer().unwrap().current_location();
    koemawm.motion(100_000.0, 100_000.0);
    let corner = at(&koemawm);

    rotate(&mut koemawm, &dir, 90);
    // 720 wide and 1280 tall: the corner is where the monitor ends, in each direction
    koemawm.motion(100_000.0, 100_000.0);
    let turned = at(&koemawm);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    assert!(
        near(turned.x, corner.x - 560.0) && near(turned.y, corner.y + 560.0),
        "{turned:?}"
    );
    // a point only the turned monitor has
    koemawm.motion(100.0, 1000.0);
    assert_eq!((at(&koemawm).x, at(&koemawm).y), (100.0, 1000.0));
    // and one only the monitor before had is no more
    koemawm.motion(1000.0, 100.0);
    assert_eq!(at(&koemawm).x, turned.x);
}

#[test]
fn a_screenshot_of_a_turned_monitor_is_upright() {
    let dir = dir("screenshot");
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("rotation-screenshot-pictures");
    let _ = std::fs::remove_dir_all(&folder);
    let mut koemawm = Headless::new();
    koemawm.state.screenshots.folder = Some(folder.clone());
    rotate(&mut koemawm, &dir, 90);
    // the window sits at the logical top left, and wide: upright it stays wide
    let _app = orange(&mut koemawm, (0, 0), (300, 100));
    koemawm.motion(600.0, 1000.0);
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    koemawm.chord(&[PRINT]);
    render(&mut koemawm, &mut effects, &mut renderer);

    let file = std::fs::read_dir(folder.join("Capturas de tela"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut reader = png::Decoder::new(std::io::Cursor::new(std::fs::read(file).unwrap()))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    // as the user sees the monitor: 720 wide and 1280 tall, the window at the top left, wide
    assert_eq!((info.width, info.height), (720, 1280));
    let at = |x: usize, y: usize| rgba[(y * 720 + x) * 4..][..3].to_vec();
    assert_eq!(at(10, 10), ORANGE_RGB);
    assert_eq!(at(290, 90), ORANGE_RGB);
    assert_ne!(at(290, 110), ORANGE_RGB, "not as tall as it is wide");
    assert_ne!(at(310, 90), ORANGE_RGB);
    assert_ne!(at(700, 1200), ORANGE_RGB);
}

#[test]
fn a_thumbnail_does_not_depend_on_the_monitors_rotation() {
    let dir = dir("thumbnail");
    let mut koemawm = Headless::new();
    let app = orange(&mut koemawm, (0, 0), (300, 100));
    let window = koemawm.window(&app);
    let mut renderer = software_renderer();
    let upright = koemawm::render::thumbnail(&koemawm.state, &mut renderer, &window, (150, 150)).unwrap();
    rotate(&mut koemawm, &dir, 270);
    let turned = koemawm::render::thumbnail(&koemawm.state, &mut renderer, &window, (150, 150)).unwrap();
    // 150 wide and 50 tall, as the window is
    assert_eq!(upright.0, (150, 50).into());
    assert_eq!(turned, upright);
}

#[test]
fn reloading_the_file_turns_and_takes_the_turn_back() {
    let dir = dir("reload");
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    assert_eq!(output.current_transform(), Transform::Normal);
    // the user's clockwise quarter turn is the other quarter of a wl_output transform
    for (rotation, transform) in [
        (90, Transform::_270),
        (180, Transform::_180),
        (270, Transform::_90),
        (0, Transform::Normal),
    ] {
        rotate(&mut koemawm, &dir, rotation);
        assert_eq!(output.current_transform(), transform, "{rotation}");
    }
    // a file without the key is no rotation
    rotate(&mut koemawm, &dir, 90);
    std::fs::write(dir.join("koemawm.toml"), "").unwrap();
    koemawm.state.load_config(&dir);
    assert_eq!(output.current_transform(), Transform::Normal);
    assert_eq!(geometry(&koemawm, &output), rect(0, 0, 1280, 720));
}

#[test]
fn an_invalid_rotation_is_an_error_and_the_monitor_keeps_its_turn() {
    let dir = dir("invalid");
    let mut koemawm = Headless::new();
    rotate(&mut koemawm, &dir, 90);
    let text = "[[arrangement]]\n[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"0\"\nrotation = 45\n";
    std::fs::write(dir.join("koemawm.toml"), text).unwrap();
    koemawm.state.load_config(&dir);
    assert_eq!(koemawm.state.config_errors.len(), 1);
    assert!(koemawm.state.config_errors[0].reason.contains("rotation"));
    assert_eq!(koemawm.output.current_transform(), Transform::_270);
}

#[test]
fn the_night_light_tints_the_whole_of_a_turned_monitor() {
    let dir = dir("night-light");
    let mut koemawm = Headless::new();
    // a white window over the whole monitor as the user sees it: 720 wide and 1280 tall
    let mut app = koemawm.open_app(720, 1280);
    koemawm.place(&app, 0, 0);
    let buffer = app
        .client
        .painted_buffer(&app.shm, 720, 1280, Some(|_, _| [255, 255, 255, 255]));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 720, 1280);
    app.surface.commit();
    let text = "[night_light]\nmode = \"on\"\ntemperature = 4000\n\n[[arrangement]]\n[[arrangement.monitor]]\n\
                make = \"Koema\"\nmodel = \"Headless\"\nserial = \"0\"\nrotation = 90\n";
    std::fs::write(dir.join("koemawm.toml"), text).unwrap();
    koemawm.state.load_config(&dir);
    koemawm.roundtrip(&mut app.client);
    assert_eq!(koemawm.state.config_errors, vec![]);

    let frame = render(
        &mut koemawm,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    let want = koemawm::night_light::white_of(4000).map(|c| c * 255.0);
    let (w, h) = OUTPUT_SIZE;
    for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1), (w / 2, h / 2)] {
        let at = ((y * w + x) * 4) as usize;
        let pixel = &frame[at..at + 3];
        assert!(
            (0..3).all(|i| (f32::from(pixel[i]) - want[i]).abs() <= 1.5),
            "({x}, {y}) is {pixel:?}, not the warm white {want:?}"
        );
    }
}

#[test]
fn a_floating_window_stays_inside_a_monitor_that_turns_or_shrinks() {
    let dir = dir("window-inside");
    let mut koemawm = Headless::new();
    let app = orange(&mut koemawm, (600, 400), (500, 300));
    let window = koemawm.window(&app);
    rotate(&mut koemawm, &dir, 90);
    let output = koemawm.output.clone();
    let area = geometry(&koemawm, &output);
    assert_eq!(area, rect(0, 0, 720, 1280));
    let at = koemawm.state.space.element_geometry(&window).unwrap();
    assert!(area.contains(at.loc), "{at:?}");
    let mode = smithay::output::Mode {
        size: (200, 150).into(),
        refresh: 60_000,
    };
    koemawm.state.change_output_mode(&output, mode);
    let at = koemawm.state.space.element_geometry(&window).unwrap();
    // its top left corner is on the monitor, with some of it in sight
    let area = geometry(&koemawm, &output);
    assert_eq!(area, rect(0, 0, 150, 200));
    assert!(
        area.contains(at.loc) && at.loc.x + 64 <= 150 && at.loc.y + 64 <= 200,
        "{at:?}"
    );
}
