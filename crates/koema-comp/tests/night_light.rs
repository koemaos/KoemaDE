//! The night light. The screen is multiplied by a warm colour at the end of
//! Koema Comp's drawing; the pictures of the screen, of a window and the screen sharing are not.

mod common;

use std::{
    io::{Read, Seek},
    os::fd::{AsFd, OwnedFd},
    sync::{Arc, Mutex},
};

use common::*;
use koema_comp::{
    ClientState,
    night_light::{FADE, strength, until_switch, white_of},
    render::{BackgroundEffects, thumbnail},
};
use koema_config::koema_comp::{NightLight, NightLightMode};
use smithay::input::keyboard::Keycode;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop, protocol::wl_shm};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

const PRINT: Keycode = Keycode::new(99 + 8);
const HOUR: f64 = 3600.0;

fn schedule(from: u16, to: u16) -> NightLight {
    NightLight {
        mode: NightLightMode::Schedule,
        from,
        to,
        temperature: 4000,
    }
}

#[test]
fn a_schedule_across_midnight_fades_in_at_from_and_out_at_to() {
    let night = schedule(20 * 60, 6 * 60);
    let at = |hours: f64| strength(&night, hours * HOUR);
    assert_eq!(at(12.0), (0.0, false), "the day");
    assert_eq!(at(19.99), (0.0, false), "just before");
    assert_eq!(at(20.0), (0.0, true), "the fade starts at from");
    let (half, fading) = strength(&night, 20.0 * HOUR + FADE / 2.0);
    assert!((half - 0.5).abs() < 1e-9 && fading);
    assert_eq!(at(21.0), (1.0, false));
    assert_eq!(at(0.0), (1.0, false), "midnight is inside");
    assert_eq!(at(5.99), (1.0, false));
    let (half, fading) = strength(&night, 6.0 * HOUR + FADE / 2.0);
    assert!((half - 0.5).abs() < 1e-9 && fading, "fading out after to");
    assert_eq!(at(6.5), (0.0, false));
    // the next switch, over midnight too
    assert_eq!(until_switch(&night, 19.0 * HOUR), HOUR);
    assert_eq!(until_switch(&night, 23.0 * HOUR), 7.0 * HOUR);
    assert_eq!(until_switch(&night, 20.0 * HOUR), 10.0 * HOUR);
    // a night inside one day, and an empty one
    let late = schedule(60, 3 * 60);
    assert_eq!(strength(&late, 2.0 * HOUR), (1.0, false));
    assert_eq!(strength(&late, 4.0 * HOUR), (0.0, false));
    assert_eq!(strength(&schedule(60, 60), HOUR), (0.0, false));
    // on and off ignore the clock
    let mut light = night;
    light.mode = NightLightMode::On;
    assert_eq!(strength(&light, 12.0 * HOUR), (1.0, false));
    light.mode = NightLightMode::Off;
    assert_eq!(strength(&light, 23.0 * HOUR), (0.0, false));
}

#[test]
fn the_temperature_makes_white_warmer_and_6500_changes_nothing() {
    assert_eq!(white_of(6500), [1.0, 1.0, 1.0]);
    let warm = white_of(4000);
    assert_eq!(warm[0], 1.0);
    assert!(
        warm[1] < 0.85 && warm[1] > 0.75 && warm[2] < 0.7 && warm[2] > 0.6,
        "{warm:?}"
    );
    let warmest = white_of(2500);
    assert!(warmest[1] < warm[1] && warmest[2] < warm[2], "{warmest:?}");
}

/// A 400x300 white window at (100, 100): its content, at (150, 350), is white.
fn white_window(koema_comp: &mut Headless) -> App {
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    let buffer = app
        .client
        .painted_buffer(&app.shm, 400, 300, Some(|_, _| [255, 255, 255, 255]));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

fn rgb(image: &[u8], x: i32, y: i32) -> [u8; 3] {
    let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    [image[i], image[i + 1], image[i + 2]]
}

/// The pixel `white_of(4000)` makes of white, a unit either way.
fn is_warm(pixel: [u8; 3]) -> bool {
    let want = white_of(4000).map(|c| c * 255.0);
    (0..3).all(|i| (f32::from(pixel[i]) - want[i]).abs() <= 1.5)
}

#[test]
fn the_screen_is_warmer_with_the_light_on_and_as_before_with_it_off() {
    let mut koema_comp = Headless::new();
    let _app = white_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let output = koema_comp.output.clone();

    assert!(koema_comp.state.tint().is_none(), "off: no element, no cost");
    let off = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!(rgb(&off, 150, 350), [255, 255, 255]);

    koema_comp.configure(
        "night-light-on",
        "[night_light]\nmode = \"on\"\ntemperature = 4000\n",
    );
    let on = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert!(is_warm(rgb(&on, 150, 350)), "{:?}", rgb(&on, 150, 350));
    assert!(
        !koema_comp.state.animating_on(&output),
        "steady: nothing to animate"
    );

    // follows the file: off again
    koema_comp.configure("night-light-on", "[night_light]\nmode = \"off\"\n");
    let off = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!(rgb(&off, 150, 350), [255, 255, 255]);
}

#[test]
fn a_schedule_tints_by_the_clock_and_keeps_drawing_while_it_fades() {
    let mut koema_comp = Headless::new();
    let _app = white_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let output = koema_comp.output.clone();
    koema_comp.configure(
        "night-light-schedule",
        "[night_light]\nmode = \"schedule\"\nfrom = \"20:00\"\nto = \"06:00\"\ntemperature = 4000\n",
    );
    koema_comp.state.local_clock = || 12.0 * 3600.0;
    let day = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!(rgb(&day, 150, 350), [255, 255, 255]);
    koema_comp.state.local_clock = || 23.0 * 3600.0;
    let night = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert!(is_warm(rgb(&night, 150, 350)));
    assert!(!koema_comp.state.animating_on(&output));
    // in the middle of the fade: between, and the monitor is told to keep drawing
    koema_comp.state.local_clock = || 20.0 * 3600.0 + 15.0;
    let fading = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    let blue = |image: &[u8]| rgb(image, 150, 350)[2];
    assert!(blue(&night) < blue(&fading) && blue(&fading) < blue(&day));
    assert!(koema_comp.state.animating_on(&output));
}

fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("night-light-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn a_screenshot_has_no_tint_though_the_screen_has() {
    let mut koema_comp = Headless::new();
    let folder = folder("screenshot");
    koema_comp.state.screenshots.folder = Some(folder.clone());
    let _app = white_window(&mut koema_comp);
    koema_comp.configure("night-light-screenshot", "[night_light]\nmode = \"on\"\n");
    koema_comp.motion(1000.0, 600.0);
    koema_comp.chord(&[PRINT]);
    let mut renderer = software_renderer();
    let shown = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert!(is_warm(rgb(&shown, 150, 350)), "the screen is warm");
    let mut files: Vec<_> = std::fs::read_dir(folder.join("Capturas de tela"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    files.sort();
    assert_eq!(files.len(), 1, "{files:?}");
    let mut reader = png::Decoder::new(std::io::Cursor::new(std::fs::read(&files[0]).unwrap()))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut rgba).unwrap();
    assert_eq!(rgb(&rgba, 150, 350), [255, 255, 255], "the picture is white");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_window_thumbnail_has_no_tint() {
    let mut koema_comp = Headless::new();
    let app = white_window(&mut koema_comp);
    koema_comp.configure("night-light-thumbnail", "[night_light]\nmode = \"on\"\n");
    let window = koema_comp.window(&app);
    let (size, rgba) = thumbnail(&koema_comp.state, &mut software_renderer(), &window, (200, 200)).unwrap();
    let at = (((size.h * 2 / 3) * size.w + size.w / 2) * 4) as usize;
    assert_eq!(rgba[at..at + 3], [255, 255, 255]);
}

#[derive(Default, Debug)]
struct Told {
    buffer: Option<(wl_shm::Format, u32, u32, u32)>,
    ready: bool,
}

type Frame = Arc<Mutex<Told>>;

impl Dispatch<ZwlrScreencopyFrameV1, Frame> for Events {
    fn event(
        _: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        told: &Frame,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut told = told.lock().unwrap();
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => told.buffer = Some((format, width, height, stride)),
            zwlr_screencopy_frame_v1::Event::Ready { .. } => told.ready = true,
            _ => {}
        }
    }
}

delegate_noop!(Events: ZwlrScreencopyManagerV1);

#[test]
fn the_screen_sharing_has_no_tint() {
    let mut koema_comp = Headless::new();
    let _app = white_window(&mut koema_comp);
    koema_comp.configure("night-light-screencopy", "[night_light]\nmode = \"on\"\n");
    let mut c = koema_comp.connect_with(ClientState {
        may_capture: true,
        ..ClientState::default()
    });
    let manager: ZwlrScreencopyManagerV1 = c.bind(3);
    let output = c.bind_output(0);
    let told = Frame::default();
    let frame = manager.capture_output(0, &output, &c.qh, told.clone());
    koema_comp.roundtrip(&mut c);
    let (format, width, height, stride) = told.lock().unwrap().buffer.expect("a buffer to give");
    let shm: wl_shm::WlShm = c.bind(1);
    let size = (stride * height) as i32;
    let fd: OwnedFd =
        rustix::fs::memfd_create("koema-test-night-light", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    rustix::fs::ftruncate(&fd, size as u64).unwrap();
    let pool = shm.create_pool(fd.as_fd(), size, &c.qh, ());
    let buffer = pool.create_buffer(0, width as i32, height as i32, stride as i32, format, &c.qh, ());
    frame.copy(&buffer);
    koema_comp.roundtrip(&mut c);
    let shown = render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koema_comp.roundtrip(&mut c);
    assert!(told.lock().unwrap().ready);
    assert!(is_warm(rgb(&shown, 150, 350)), "the screen is warm");
    let mut file = std::fs::File::from(fd.try_clone().unwrap());
    let mut pixel = [0; 4];
    file.seek(std::io::SeekFrom::Start(((350 * OUTPUT_SIZE.0 + 150) * 4) as u64))
        .unwrap();
    file.read_exact(&mut pixel).unwrap();
    assert_eq!([pixel[2], pixel[1], pixel[0]], [255, 255, 255]);
}

#[test]
fn the_loop_wakes_at_the_switch_time_of_a_schedule_and_only_then() {
    let mut event_loop = smithay::reexports::calloop::EventLoop::<koema_comp::State>::try_new().unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_loop_handle(event_loop.handle());
    // 50 ms before 20:00
    koema_comp.state.local_clock = || 20.0 * 3600.0 - 0.05;
    koema_comp.configure("night-light-timer", "[night_light]\nmode = \"off\"\n");
    koema_comp.state.redraw_queued = false;
    event_loop
        .dispatch(Some(std::time::Duration::from_millis(150)), &mut koema_comp.state)
        .unwrap();
    assert!(!koema_comp.state.redraw_queued, "off: nothing wakes it");

    koema_comp.configure(
        "night-light-timer",
        "[night_light]\nmode = \"schedule\"\nfrom = \"20:00\"\n",
    );
    koema_comp.state.redraw_queued = false;
    event_loop
        .dispatch(Some(std::time::Duration::from_millis(150)), &mut koema_comp.state)
        .unwrap();
    assert!(koema_comp.state.redraw_queued, "the switch time woke it");
}
