//! "Koema Comp sem tela": a monitor that mirrors another (`mirror` in `koema-comp.toml`).
//! It leaves the layout like an unplugged monitor but stays lit: no Áreas de Trabalho, no
//! `wl_output` for the Shell to put a bar on, no place for the pointer or a window; its frame
//! is the source's picture, as large as fits with its shape kept, on black. Rendering needs
//! Mesa's software EGL device, like tests/blur.rs.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use koema_comp::render::{BackgroundEffects, CLEAR_COLOR};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ExportMem, Offscreen,
            damage::OutputDamageTracker,
            gles::{GlesRenderer, GlesTexture},
        },
    },
    input::keyboard::Keycode,
    output::Output,
    utils::{Logical, Rectangle},
};

// xkb keycodes are evdev codes + 8
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);

/// The mirror's mode: 4:3 under a 16:9 source, so the bars are above and below.
const MIRROR_SIZE: (i32, i32) = (1024, 768);
/// The window's colour as a picture read back has it (red, green, blue).
const ORANGE: [u8; 3] = [255, 128, 0];
const BLACK: [u8; 3] = [0, 0, 0];

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("mirror-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The two monitors (serials 0 and 1) as the file arranges them, the second mirroring the first
/// when `mirrored`; `extra` goes in front of the file.
fn arrange(koema_comp: &mut Headless, dir: &Path, mirrored: bool, extra: &str) {
    let mirror = if mirrored {
        "mirror = { make = \"Koema\", model = \"Headless\", serial = \"0\" }\n"
    } else {
        ""
    };
    let text = format!(
        "{extra}[[arrangement]]\n[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"0\"\n\
         [[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"1\"\nx = 1280\n{mirror}"
    );
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    koema_comp.state.load_config(dir);
    assert_eq!(koema_comp.state.config_errors, vec![]);
}

/// A window of `colour` at (`x`, `y`), `w` x `h`.
fn painted(koema_comp: &mut Headless, (x, y): (i32, i32), (w, h): (i32, i32), colour: [u8; 3]) -> App {
    let mut app = koema_comp.open_app(w, h);
    koema_comp.place(&app, x, y);
    let [r, g, b] = colour;
    let buffer = app
        .client
        .painted_buffer(&app.shm, w, h, Some(move |_, _| [b, g, r, 255]));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, w, h);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

/// What the mirror's frame is, as Koema Comp draws it from scratch: its RGBA pixels, row 0 on top.
fn render_mirror(
    koema_comp: &mut Headless,
    effects: &mut BackgroundEffects,
    renderer: &mut GlesRenderer,
    mirror: &Output,
    source: &Output,
) -> Vec<u8> {
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, MIRROR_SIZE.into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(mirror);
    effects
        .draw_mirror(
            &mut koema_comp.state,
            mirror,
            source,
            renderer,
            |renderer, elements, _| {
                damage_tracker
                    .render_output(renderer, &mut framebuffer, 0, elements, CLEAR_COLOR)
                    .map(|r| r.damage.cloned())
            },
        )
        .unwrap();
    let mapping = renderer
        .copy_framebuffer(
            &framebuffer,
            Rectangle::from_size(MIRROR_SIZE.into()),
            Fourcc::Abgr8888,
        )
        .unwrap();
    renderer.map_texture(&mapping).unwrap().to_vec()
}

fn at(frame: &[u8], x: i32, y: i32) -> [u8; 3] {
    let at = ((y * MIRROR_SIZE.0 + x) * 4) as usize;
    [frame[at], frame[at + 1], frame[at + 2]]
}

/// The two monitors, the second not yet mirroring: (source, second).
fn two(koema_comp: &mut Headless) -> (Output, Output) {
    let source = koema_comp.output.clone();
    let second = koema_comp.add_monitor("1", MIRROR_SIZE);
    assert_eq!(
        koema_comp.state.space.output_geometry(&second),
        Some(rect(1280, 0, 1024, 768))
    );
    (source, second)
}

fn is_gray(pixel: [u8; 3]) -> bool {
    // the clear colour, behind the windows
    pixel.iter().all(|&c| (20..=32).contains(&c))
}

#[test]
fn the_mirror_shows_the_sources_picture_letterboxed_and_follows_it() {
    let dir = dir("pixels");
    let mut koema_comp = Headless::new();
    let (source, mirror) = two(&mut koema_comp);
    let mut app = painted(&mut koema_comp, (0, 0), (100, 60), ORANGE);
    arrange(&mut koema_comp, &dir, true, "");
    let (mut effects, mut renderer) = (BackgroundEffects::default(), software_renderer());

    // 1280x720 into 1024x768: 0.8, so 1024x576 with 96 pixels of black above and below
    let frame = render_mirror(&mut koema_comp, &mut effects, &mut renderer, &mirror, &source);
    for (x, y) in [
        (0, 0),
        (1023, 0),
        (0, 767),
        (1023, 767),
        (500, 10),
        (500, 94),
        (500, 673),
        (500, 760),
    ] {
        assert_eq!(at(&frame, x, y), BLACK, "the bar at ({x}, {y})");
    }
    for (x, y) in [(500, 98), (500, 400), (1023, 100), (1023, 665), (200, 300)] {
        assert!(
            is_gray(at(&frame, x, y)),
            "the picture at ({x}, {y}): {:?}",
            at(&frame, x, y)
        );
    }
    // the window at the source's top left, 0.8 times its size, from the picture's top left
    for (x, y) in [(5, 100), (70, 135), (40, 120)] {
        assert_eq!(at(&frame, x, y), ORANGE, "the window at ({x}, {y})");
    }
    for (x, y) in [(90, 120), (40, 150)] {
        assert!(is_gray(at(&frame, x, y)), "beside the window at ({x}, {y})");
    }

    // drawn again after the source changed: the window is where it moved to (0.8 of 690, 390)
    koema_comp.place(&app, 640, 360);
    koema_comp.roundtrip(&mut app.client);
    let frame = render_mirror(&mut koema_comp, &mut effects, &mut renderer, &mirror, &source);
    assert!(is_gray(at(&frame, 40, 120)), "no more at the old place");
    assert_eq!(at(&frame, 552 + 30, 96 + 312 + 20), ORANGE);
    assert_eq!(at(&frame, 500, 10), BLACK);
}

#[test]
fn the_night_light_tints_the_mirror_once_and_not_its_bars() {
    let dir = dir("night-light");
    let mut koema_comp = Headless::new();
    let (source, mirror) = two(&mut koema_comp);
    let _app = painted(&mut koema_comp, (0, 0), (1280, 720), [255, 255, 255]);
    arrange(
        &mut koema_comp,
        &dir,
        true,
        "[night_light]\nmode = \"on\"\ntemperature = 4000\n\n",
    );
    let frame = render_mirror(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
        &mirror,
        &source,
    );
    let want = koema_comp::night_light::white_of(4000).map(|c| c * 255.0);
    let pixel = at(&frame, 512, 384);
    // the source's picture has no tint of its own to be tinted again
    assert!(
        (0..3).all(|i| (f32::from(pixel[i]) - want[i]).abs() <= 1.5),
        "{pixel:?} want {want:?}"
    );
    assert_eq!(at(&frame, 500, 10), BLACK);
}

#[test]
fn a_mirror_has_no_areas_no_output_for_clients_and_no_place() {
    let dir = dir("layout");
    let mut koema_comp = Headless::new();
    let mut c = koema_comp.connect();
    let (source, mirror) = two(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert_eq!(c.global_names().iter().filter(|n| **n == "wl_output").count(), 2);
    assert_eq!(workspaces(&koema_comp, &mirror), (1, 0));

    arrange(&mut koema_comp, &dir, true, "");
    koema_comp.roundtrip(&mut c);
    // the Shell puts its bar and wallpaper on the `wl_output`s it is told of: this one is gone
    assert_eq!(c.global_names().iter().filter(|n| **n == "wl_output").count(), 1);
    assert_eq!(
        koema_comp.state.space.outputs().collect::<Vec<_>>(),
        vec![&source]
    );
    assert_eq!(koema_comp.state.mirrors, vec![mirror.clone()]);
    assert!(!koema_comp.state.workspaces.contains_key(&mirror));
    // its Área de Trabalho went to the source, as an unplugged monitor's does
    assert_eq!(workspaces(&koema_comp, &source), (2, 0));
    assert_eq!(
        koema_comp.state.space.output_geometry(&source),
        Some(rect(0, 0, 1280, 720))
    );
    // still lit, with the mode it is in
    assert_eq!(mirror.current_mode().unwrap().size, MIRROR_SIZE.into());
    assert_eq!(mirror.current_scale().fractional_scale(), 1.0);

    // and back as the file says
    arrange(&mut koema_comp, &dir, false, "");
    koema_comp.roundtrip(&mut c);
    assert_eq!(c.global_names().iter().filter(|n| **n == "wl_output").count(), 2);
    assert!(koema_comp.state.mirrors.is_empty());
    assert_eq!(
        koema_comp.state.space.output_geometry(&mirror),
        Some(rect(1280, 0, 1024, 768))
    );
    assert_eq!(
        workspaces(&koema_comp, &mirror),
        (1, 0),
        "as a newly enabled monitor gets them"
    );
    assert_eq!(workspaces(&koema_comp, &source), (1, 0));
}

#[test]
fn the_pointer_cannot_enter_a_mirror_and_a_window_on_it_moves() {
    let dir = dir("pointer");
    let mut koema_comp = Headless::new();
    let (source, _mirror) = two(&mut koema_comp);
    let mut app = koema_comp.open_app(300, 200);
    koema_comp.place(&app, 1380, 100);
    koema_comp.motion(1500.0, 300.0);
    let pointer = |koema_comp: &Headless| koema_comp.state.seat.get_pointer().unwrap().current_location();
    assert_eq!(pointer(&koema_comp).x, 1500.0);

    arrange(&mut koema_comp, &dir, true, "");
    koema_comp.sync(&mut [&mut app]);
    // taken back onto the monitor that is left
    assert!(pointer(&koema_comp).x < 1280.0, "{:?}", pointer(&koema_comp));
    // the window went with the mirror's Área de Trabalho to the source's list, as for an
    // unplugged monitor: not shown until that one is
    let surface = koema_comp.server_surface(&app.client, &app.surface);
    let shown = |koema_comp: &Headless| {
        koema_comp
            .state
            .space
            .elements()
            .any(|w| w.toplevel().unwrap().wl_surface() == &surface)
    };
    assert!(!shown(&koema_comp));
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT]);
    koema_comp.sync(&mut [&mut app]);
    assert!(shown(&koema_comp));
    let area = koema_comp.state.space.output_geometry(&source).unwrap();
    assert!(area.contains_rect(koema_comp.geometry(&app)));
    assert_eq!(
        koema_comp.state.output_of(&koema_comp.window(&app)).as_ref(),
        Some(&source)
    );

    koema_comp.motion(100_000.0, 100_000.0);
    let corner = pointer(&koema_comp);
    assert!(corner.x <= 1280.0 && corner.y <= 720.0, "{corner:?}");
    koema_comp.motion(1500.0, 300.0);
    assert!(pointer(&koema_comp).x <= 1280.0);
}

#[test]
fn a_source_unplugged_leaves_a_normal_monitor_that_takes_the_windows_and_mirrors_again_when_it_is_back() {
    let dir = dir("unplug");
    let mut koema_comp = Headless::new();
    let mut c = koema_comp.connect();
    let (source, mirror) = two(&mut koema_comp);
    let mut app = koema_comp.open_app(300, 200);
    koema_comp.place(&app, 100, 100);
    arrange(&mut koema_comp, &dir, true, "");
    koema_comp.roundtrip(&mut c);
    assert_eq!(koema_comp.state.mirrors.len(), 1);

    koema_comp.state.remove_output(&source);
    koema_comp.sync(&mut [&mut app]);
    // a monitor of its own: in the layout, at 0, with the source's Áreas de Trabalho and windows
    assert!(koema_comp.state.mirrors.is_empty());
    assert_eq!(
        koema_comp.state.space.output_geometry(&mirror),
        Some(rect(0, 0, 1024, 768))
    );
    assert_eq!(workspaces(&koema_comp, &mirror).0, 2);
    assert_eq!(c.global_names().iter().filter(|n| **n == "wl_output").count(), 1);
    // the source's Área de Trabalho is the one before the mirror's own, which stays shown
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT]);
    koema_comp.sync(&mut [&mut app]);
    let area = koema_comp.state.space.output_geometry(&mirror).unwrap();
    assert!(area.contains_rect(koema_comp.geometry(&app)));

    // plugged in again, the file's arrangement holds for the set and it is a mirror again
    let back = koema_comp.add_monitor("0", OUTPUT_SIZE);
    koema_comp.roundtrip(&mut c);
    assert_eq!(koema_comp.state.mirrors, vec![mirror.clone()]);
    assert_eq!(koema_comp.state.space.outputs().collect::<Vec<_>>(), vec![&back]);
    assert_eq!(c.global_names().iter().filter(|n| **n == "wl_output").count(), 1);
    assert!(!koema_comp.state.workspaces.contains_key(&mirror));
}

#[test]
fn unplugging_the_mirror_itself_changes_nothing_for_the_source() {
    let dir = dir("unplug-mirror");
    let mut koema_comp = Headless::new();
    let (source, mirror) = two(&mut koema_comp);
    arrange(&mut koema_comp, &dir, true, "");
    let before = workspaces(&koema_comp, &source);

    koema_comp.state.remove_output(&mirror);
    assert!(koema_comp.state.mirrors.is_empty());
    assert_eq!(workspaces(&koema_comp, &source), before);
    assert_eq!(
        koema_comp.state.space.output_geometry(&source),
        Some(rect(0, 0, 1280, 720))
    );
}

/// A monitor as the real session's glue finds it: connector `headless-<serial>`, the one mode.
fn connected(serial: &str, size: (i32, i32)) -> koema_comp::arrangement::Connected {
    use smithay::output::{Mode, PhysicalProperties, Subpixel};
    koema_comp::arrangement::Connected {
        name: format!("headless-{serial}"),
        properties: PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Koema".into(),
            model: "Headless".into(),
            serial_number: serial.into(),
        },
        modes: vec![Mode {
            size: size.into(),
            refresh: 60_000,
        }],
        preferred: 0,
    }
}

#[test]
fn the_sources_unplug_in_the_real_sessions_order_leaves_a_normal_monitor_at_once() {
    let dir = dir("real-unplug");
    let mut koema_comp = Headless::new();
    let (source, mirror) = two(&mut koema_comp);
    let mut app = koema_comp.open_app(300, 200);
    koema_comp.place(&app, 100, 100);
    koema_comp
        .state
        .set_connected(vec![connected("0", OUTPUT_SIZE), connected("1", MIRROR_SIZE)]);
    arrange(&mut koema_comp, &dir, true, "");
    assert_eq!(koema_comp.state.mirrors, vec![mirror.clone()]);

    // `scan` pulls the output out first, while the list of monitors plugged in is the old one,
    // and only then gives the new list
    koema_comp.state.remove_output(&source);
    assert!(koema_comp.state.mirrors.is_empty());
    assert_eq!(
        koema_comp.state.space.output_geometry(&mirror),
        Some(rect(0, 0, 1024, 768))
    );
    assert_eq!(workspaces(&koema_comp, &mirror).0, 2);
    koema_comp.state.set_connected(vec![connected("1", MIRROR_SIZE)]);
    koema_comp.sync(&mut [&mut app]);
    assert!(koema_comp.state.mirrors.is_empty());
    assert_eq!(
        koema_comp.state.space.outputs().collect::<Vec<_>>(),
        vec![&mirror]
    );
    assert_eq!(workspaces(&koema_comp, &mirror).0, 2);
    let pointer = koema_comp.state.seat.get_pointer().unwrap().current_location();
    assert!(pointer.x < 1024.0 && pointer.y < 768.0, "{pointer:?}");
}

#[test]
fn a_mirror_whose_source_is_not_lit_is_a_monitor_of_its_own_until_it_is() {
    let dir = dir("not-lit");
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    koema_comp.state.remove_output(&first);
    koema_comp
        .state
        .set_connected(vec![connected("0", OUTPUT_SIZE), connected("1", MIRROR_SIZE)]);
    let second = koema_comp.add_monitor("1", MIRROR_SIZE);
    arrange(&mut koema_comp, &dir, true, "");
    // the source is plugged in but has not come on: nothing to show, so a monitor like any
    assert!(koema_comp.state.mirrors.is_empty());
    assert_eq!(
        koema_comp.state.space.output_geometry(&second),
        Some(rect(0, 0, 1024, 768))
    );
    assert_eq!(workspaces(&koema_comp, &second), (1, 0));

    let source = koema_comp.add_monitor("0", OUTPUT_SIZE);
    assert_eq!(koema_comp.state.mirrors, vec![second.clone()]);
    assert_eq!(
        koema_comp.state.space.outputs().collect::<Vec<_>>(),
        vec![&source]
    );
    assert_eq!(
        koema_comp.state.space.output_geometry(&source),
        Some(rect(0, 0, 1280, 720))
    );
    assert_eq!(workspaces(&koema_comp, &source).0, 2);
}

#[test]
fn a_mirror_draws_nothing_when_its_source_did_not_change_and_is_asked_when_it_did() {
    let dir = dir("damage");
    let mut koema_comp = Headless::new();
    let (source, mirror) = two(&mut koema_comp);
    let mut app = painted(&mut koema_comp, (0, 0), (100, 60), ORANGE);
    arrange(&mut koema_comp, &dir, true, "");
    let (mut effects, mut renderer) = (BackgroundEffects::default(), software_renderer());
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, MIRROR_SIZE.into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    let mut tracker = OutputDamageTracker::from_output(&mirror);
    let mut draw = |koema_comp: &mut Headless, renderer: &mut GlesRenderer, age: usize| {
        effects
            .draw_mirror(
                &mut koema_comp.state,
                &mirror,
                &source,
                renderer,
                |renderer, elements, _| {
                    tracker
                        .render_output(renderer, &mut framebuffer, age, elements, CLEAR_COLOR)
                        .map(|r| r.damage.cloned())
                },
            )
            .unwrap()
    };

    assert!(draw(&mut koema_comp, &mut renderer, 0).is_some());
    // the source drew a frame: the mirror is asked to check, and finds nothing new
    let _ = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert!(koema_comp.state.redraw_queued_on(&mirror));
    assert_eq!(draw(&mut koema_comp, &mut renderer, 1), None);
    assert!(!koema_comp.state.redraw_queued_on(&mirror));
    // the window moves: that, and only that, is drawn
    koema_comp.place(&app, 640, 360);
    koema_comp.roundtrip(&mut app.client);
    let damage = draw(&mut koema_comp, &mut renderer, 1).expect("the window moved");
    assert!(!damage.is_empty());
    assert!(
        damage.iter().all(|rect| rect.size.w < 600 && rect.size.h < 400),
        "{damage:?}"
    );
    assert_eq!(draw(&mut koema_comp, &mut renderer, 1), None);
}

/// A window of the second monitor, mirrored away and un-mirrored in a smaller mode.
#[test]
fn a_window_back_on_a_smaller_monitor_keeps_its_title_bar_inside() {
    let dir = dir("window-back");
    let mut koema_comp = Headless::new();
    let (_source, second) = two(&mut koema_comp);
    koema_comp.motion(1400.0, 100.0);
    let app = painted(&mut koema_comp, (1280 + 20, 243), (640, 300), ORANGE);
    let window = koema_comp.window(&app);
    let relative = |koema_comp: &Headless, output: &Output| {
        koema_comp.state.space.element_location(&window).unwrap()
            - koema_comp.state.space.output_geometry(output).unwrap().loc
    };
    arrange(&mut koema_comp, &dir, true, "");
    // the monitor comes back smaller than the source it was hosted on: keeping the centre alone
    // would put the window's left edge off the screen
    let mode = smithay::output::Mode {
        size: (800, 600).into(),
        refresh: 60_000,
    };
    koema_comp.state.change_output_mode(&second, mode);
    arrange(&mut koema_comp, &dir, false, "");
    let at = relative(&koema_comp, &second);
    assert!(at.x >= 0 && at.x + 640 <= 800, "{at:?}");
}

/// A window near the far corner of the second monitor, which then gets a smaller mode: its centre
/// is on no monitor now, and it must not be taken for a window of the first one.
#[test]
fn a_window_of_the_second_monitor_stays_on_it_when_it_shrinks() {
    let mut koema_comp = Headless::new();
    let (_source, second) = two(&mut koema_comp);
    koema_comp.motion(1400.0, 100.0);
    let app = painted(&mut koema_comp, (1280 + 600, 400), (640, 300), ORANGE);
    let window = koema_comp.window(&app);
    let mode = smithay::output::Mode {
        size: (800, 600).into(),
        refresh: 60_000,
    };
    koema_comp.state.change_output_mode(&second, mode);
    let area = koema_comp.state.space.output_geometry(&second).unwrap();
    let at = koema_comp.state.space.element_geometry(&window).unwrap();
    assert!(
        area.contains(at.loc) && at.loc.y + 64 <= area.loc.y + area.size.h,
        "{at:?} in {area:?}"
    );
    assert_eq!(koema_comp.state.output_of(&window).as_ref(), Some(&second));
}
