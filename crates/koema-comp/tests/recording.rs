//! "Koema Comp sem tela": the capture bar and the recording of the screen. The encoder is a
//! stand-in the test seam names (a script that writes the raw frames it is given to the file it
//! is asked for, and copies it when it is asked to remux), so that the size, the count, the pace
//! and the content of the frames can be looked at; one test uses the real `ffmpeg`, with video
//! only: no test here opens a sound device.

mod common;

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use common::*;
use koema_comp::render::BackgroundEffects;
use koema_protocol::client::koema_shell_v1::{CaptureKind, CaptureTarget, KoemaShellV1};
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
    utils::Rectangle,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};
use wayland_client::protocol::{wl_compositor, wl_shm, wl_surface::WlSurface};

const PRINT: Keycode = Keycode::new(99 + 8);
const CTRL: Keycode = Keycode::new(29 + 8);
const SHIFT: Keycode = Keycode::new(42 + 8);
const ESCAPE: Keycode = Keycode::new(1 + 8);
const ORANGE: [u8; 4] = [0, 128, 255, 255];
const ORANGE_RGBA: [u8; 4] = [255, 128, 0, 255];
const GREEN: [u8; 4] = [0, 200, 0, 255];
const GREEN_RGBA: [u8; 4] = [0, 200, 0, 255];
/// The reasons of `recording_stopped`.
const SAVED: u32 = 0;
const FAILED: u32 = 1;
const DISK_FULL: u32 = 2;

/// The stand-in for the encoder: it logs its arguments, and writes what it reads to the file it
/// is given last; asked to remux (`-c copy`) it copies the input to the output; asked to probe a
/// sound (`-f null`) it succeeds. `KEEP` as a first argument file makes it ignore its input and
/// sleep, as an encoder that does not read.
const STAND_IN: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo "$@" >> "$dir/args.log"
for last; do :; done
case "$*" in
  *"-c copy"*)
    prev=""; in=""
    for a in "$@"; do [ "$prev" = "-i" ] && in="$a"; prev="$a"; done
    cp "$in" "$last"; exit 0;;
  *"-f null"*) exit 0;;
esac
echo $$ > "$dir/pid"
if [ -e "$dir/null" ]; then cat > /dev/null; exit 0; fi
if [ -e "$dir/slow" ]; then exec sleep 300; fi
if [ -e "$dir/die" ]; then exit 3; fi
cat > "$last"
"#;

struct Rig {
    koema_comp: Headless,
    effects: BackgroundEffects,
    renderer: GlesRenderer,
    root: PathBuf,
    output: Output,
}

impl Rig {
    fn new(name: &str) -> Self {
        let mut koema_comp = Headless::new();
        let root = std::env::temp_dir().join(format!("koema-comp-recording-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let script = root.join("encoder.sh");
        std::fs::write(&script, STAND_IN).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        koema_comp.state.recording.program = script;
        koema_comp.state.recording.folder = Some(root.join("videos"));
        koema_comp.state.screenshots.folder = Some(root.join("pictures"));
        // no Pulse server: the video has no sound, and no device is opened
        koema_comp.state.recording.pulse_socket = Some(root.join("no-pulse"));
        koema_comp.state.cursor.draw(None, 24);
        let output = koema_comp.output.clone();
        Self {
            koema_comp,
            effects: BackgroundEffects::default(),
            renderer: software_renderer(),
            root,
            output,
        }
    }

    /// One frame of the monitor, as the session draws it.
    fn draw(&mut self) -> Vec<u8> {
        let output = self.output.clone();
        self.draw_on(&output)
    }

    fn draw_on(&mut self, output: &Output) -> Vec<u8> {
        let size = output.current_mode().unwrap().size;
        let mut texture: GlesTexture = self
            .renderer
            .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
            .unwrap();
        let mut framebuffer = self.renderer.bind(&mut texture).unwrap();
        let mut tracker = OutputDamageTracker::from_output(output);
        self.effects
            .draw(
                &mut self.koema_comp.state,
                output,
                &mut self.renderer,
                &mut framebuffer,
                &mut tracker,
                0,
            )
            .unwrap();
        let whole = Rectangle::from_size((size.w, size.h).into());
        let mapping = self
            .renderer
            .copy_framebuffer(&framebuffer, whole, Fourcc::Abgr8888)
            .unwrap();
        self.renderer.map_texture(&mapping).unwrap().to_vec()
    }

    /// Frames drawn for `millis`, one about every 35 ms, as a screen that moves.
    fn draw_for(&mut self, millis: u64) {
        let until = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < until {
            self.koema_comp.dispatch();
            self.draw();
            thread::sleep(Duration::from_millis(35));
        }
    }

    fn videos(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(self.root.join("videos/Gravações de tela"))
            .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        files.sort();
        files
    }

    /// The arguments the stand-in was started with, one line for each start.
    fn args(&self) -> Vec<String> {
        std::fs::read_to_string(self.root.join("args.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Waits for `shell` to be told `what`, with the compositor dispatching.
    fn wait(&mut self, shell: &mut TestClient, what: impl Fn(&TestClient) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !what(shell) {
            assert!(Instant::now() < deadline, "the Koema Shell was never told");
            self.koema_comp.roundtrip(shell);
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// The Koema Shell at version 21, with its monitors bound.
    fn shell(&mut self) -> (TestClient, KoemaShellV1, Vec<wayland_client::protocol::wl_output::WlOutput>) {
        self.koema_comp.connect_shell_with_outputs_and_proxy_at(21)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// What the capture bar is, as the Koema Shell makes it: a layer surface of the namespace
/// `koema-capture-bar`, at the bottom of the monitor, asking for the keyboard on demand.
fn open_capture_bar(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    output: &wayland_client::protocol::wl_output::WlOutput,
) -> (WlSurface, ZwlrLayerSurfaceV1) {
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wl_shm::WlShm = c.bind(1);
    let layer_shell: ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        Some(output),
        zwlr_layer_shell_v1::Layer::Overlay,
        "koema-capture-bar".into(),
        &c.qh,
        (),
    );
    layer.set_anchor(Anchor::Bottom);
    layer.set_size(300, 60);
    layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, _width, _height) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    let green = c.painted_buffer(&shm, 300, 60, Some(|_, _| GREEN));
    surface.attach(Some(&green), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    (surface, layer)
}

/// A window of orange, 400x300, at (`x`, `y`).
fn orange_window(koema_comp: &mut Headless, (x, y): (i32, i32)) -> App {
    let mut app = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&app, x, y);
    let buffer = app
        .client
        .painted_buffer(&app.shm, 400, 300, Some(move |_, _| ORANGE));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

fn pictures(root: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(root.join("pictures/Capturas de tela"))
        .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default()
}

#[test]
fn print_opens_the_bar_and_a_picture_of_the_screen_is_taken_when_the_bar_says_so() {
    let mut rig = Rig::new("bar-screen");
    let (mut shell, proxy, outputs) = rig.shell();
    rig.koema_comp.motion(100.0, 100.0);
    rig.koema_comp.chord(&[PRINT]);
    rig.koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.capture_bar_shows, [outputs[0].clone()], "the bar on the pointer's monitor");
    assert!(rig.koema_comp.state.choosing_area(), "the monitor is dimmed and the pointer is its own");
    rig.draw();
    assert!(pictures(&rig.root).is_empty(), "nothing is taken yet");

    // the switches and the target are the bar's to say; the screen is taken at once
    proxy.capture_options(CaptureKind::Photo, 1, 0);
    proxy.capture_target(CaptureTarget::Screen);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.capture_bar_hides, 1);
    assert!(!rig.koema_comp.state.choosing_area());
    rig.draw();
    assert_eq!(pictures(&rig.root).len(), 1);
}

#[test]
fn esc_print_and_the_bars_own_way_out_end_the_choice_and_hide_the_bar() {
    let mut rig = Rig::new("bar-out");
    let (mut shell, proxy, _) = rig.shell();
    let mut hides = 0;
    for how in 0..3 {
        rig.koema_comp.chord(&[PRINT]);
        rig.koema_comp.roundtrip(&mut shell);
        assert!(rig.koema_comp.state.choosing_area(), "{how}");
        match how {
            0 => rig.koema_comp.chord(&[ESCAPE]),
            1 => rig.koema_comp.chord(&[PRINT]),
            _ => {
                proxy.capture_cancel();
                shell.conn.flush().unwrap();
            }
        }
        rig.koema_comp.roundtrip(&mut shell);
        hides += 1;
        assert!(!rig.koema_comp.state.choosing_area(), "{how}");
        assert_eq!(shell.events.capture_bar_hides, hides, "{how}");
    }
    rig.draw();
    assert!(pictures(&rig.root).is_empty(), "nothing was taken");
}

#[test]
fn without_a_shell_at_version_21_print_takes_the_monitor_at_once() {
    let mut rig = Rig::new("print-old");
    let mut old = rig.koema_comp.connect_shell();
    let _: KoemaShellV1 = old.bind(20);
    rig.koema_comp.roundtrip(&mut old);
    rig.koema_comp.chord(&[PRINT]);
    assert!(!rig.koema_comp.state.choosing_area());
    rig.draw();
    assert_eq!(pictures(&rig.root).len(), 1, "the whole monitor, as it always did");
}

#[test]
fn the_choice_always_starts_as_area_photo_and_what_the_bar_says_is_forgotten() {
    let mut rig = Rig::new("bar-start");
    let (mut shell, proxy, outputs) = rig.shell();
    let window = orange_window(&mut rig.koema_comp, (100, 100));
    let _ = &window;
    // the bar is shown, set to video with the microphone, and given up
    rig.koema_comp.chord(&[PRINT]);
    proxy.capture_options(CaptureKind::Video, 0, 1);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    rig.koema_comp.chord(&[ESCAPE]);
    // shown again: a drag takes a picture, not a video
    rig.koema_comp.chord(&[PRINT]);
    rig.koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.capture_bar_shows.len(), 2);
    rig.koema_comp.motion(150.0, 150.0);
    rig.koema_comp.press(0x110);
    rig.koema_comp.motion(350.0, 300.0);
    rig.koema_comp.release(0x110);
    rig.draw();
    assert_eq!(pictures(&rig.root).len(), 1, "a picture");
    assert!(!rig.koema_comp.state.recording.is_recording());
    let _ = outputs;
}

#[test]
fn a_recording_of_the_monitor_starts_with_the_key_runs_and_stops_with_it_and_is_told() {
    let mut rig = Rig::new("record-screen");
    let (mut shell, _, outputs) = rig.shell();
    rig.koema_comp.motion(100.0, 100.0);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    assert!(rig.koema_comp.state.recording.is_recording());
    rig.koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.recordings_started, [(outputs[0].clone(), 0)]);
    rig.draw_for(400);
    // Print stops it and does not open the bar
    rig.koema_comp.chord(&[PRINT]);
    assert!(!rig.koema_comp.state.recording.is_recording());
    assert!(shell.events.capture_bar_shows.is_empty());
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let (path, reason) = shell.events.recordings_stopped[0].clone();
    assert_eq!(reason, SAVED);
    let path = PathBuf::from(path);
    assert!(path.extension().is_some_and(|e| e == "mp4"), "{path:?}");
    assert!(path.starts_with(rig.root.join("videos/Gravações de tela")));
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("Gravação de tela de 20"), "{name}");
    let bytes = std::fs::metadata(&path).unwrap().len();
    assert!(bytes > 0 && bytes % (1280 * 720 * 4) == 0, "whole frames of the monitor: {bytes}");
    assert_eq!(rig.videos(), [path], "the hidden Matroska file is gone");
}

#[test]
fn a_video_chosen_on_the_bar_records_the_dragged_area_at_an_even_size_until_the_shell_stops_it() {
    let mut rig = Rig::new("bar-video");
    let (mut shell, proxy, _) = rig.shell();
    rig.koema_comp.chord(&[PRINT]);
    proxy.capture_options(CaptureKind::Video, 1, 0);
    // a window is never recorded: the target is ignored with a video
    proxy.capture_target(CaptureTarget::Window);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    rig.koema_comp.motion(100.0, 100.0);
    rig.koema_comp.press(0x110);
    rig.koema_comp.motion(401.0, 251.0);
    rig.koema_comp.release(0x110);
    rig.koema_comp.roundtrip(&mut shell);
    assert!(rig.koema_comp.state.recording.is_recording());
    assert_eq!(shell.events.capture_bar_hides, 1);
    let (_, area) = rig.koema_comp.state.recording.target().unwrap();
    assert_eq!((area.loc.x, area.loc.y, area.size.w, area.size.h), (100, 100, 300, 150), "301x151 made even");
    rig.draw_for(300);
    proxy.stop_recording();
    shell.conn.flush().unwrap();
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let (path, reason) = shell.events.recordings_stopped[0].clone();
    assert_eq!(reason, SAVED);
    assert_eq!(std::fs::metadata(path).unwrap().len() % (300 * 150 * 4), 0, "frames of the area");
    assert!(!rig.koema_comp.state.recording.busy());
}

/// The frames the stand-in was given, `width` by `height` pixels of red, green, blue and alpha.
fn frames_of(path: &Path, width: usize, height: usize) -> Vec<Vec<u8>> {
    std::fs::read(path)
        .unwrap()
        .chunks(width * height * 4)
        .map(<[u8]>::to_vec)
        .collect()
}

fn at(frame: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
    let i = (y * width + x) * 4;
    frame[i..i + 4].try_into().unwrap()
}

/// Records the monitor with Ctrl+Print for `millis`, drawing a frame now and then, and returns
/// the frames the encoder was given.
fn record_the_monitor(rig: &mut Rig, shell: &mut TestClient, millis: u64) -> Vec<Vec<u8>> {
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(millis);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.wait(shell, |c| !c.events.recordings_stopped.is_empty());
    let (path, reason) = shell.events.recordings_stopped.last().unwrap().clone();
    assert_eq!(reason, SAVED);
    frames_of(Path::new(&path), 1280, 720)
}

#[test]
fn the_frames_have_the_pointer_and_not_the_bar_the_dimming_the_crosshair_or_the_outline() {
    let mut rig = Rig::new("frames");
    let (mut shell, proxy, outputs) = rig.shell();
    let _ = outputs;
    let window = orange_window(&mut rig.koema_comp, (100, 100));
    let geometry = rig.koema_comp.geometry(&window);
    let (px, py) = (geometry.loc.x + geometry.size.w / 2, geometry.loc.y + geometry.size.h * 2 / 3);
    rig.koema_comp.motion(f64::from(px), f64::from(py));
    let before = rig.draw();

    // the bar is shown by the choice, over the dimming; the choice is video of the screen
    let bar_output = shell.bind_output(0);
    rig.koema_comp.chord(&[PRINT]);
    let (_bar, _layer) = open_capture_bar(&mut rig.koema_comp, &mut shell, &bar_output);
    let shown = rig.draw();
    let px_at = |frame: &[u8], x: usize, y: usize| at(frame, 1280, x, y);
    assert_eq!(px_at(&shown, 640, 700), GREEN_RGBA, "the bar is on the monitor, and above the dimming");
    assert_ne!(px_at(&shown, 1000, 300), px_at(&before, 1000, 300), "the monitor is dimmed");
    proxy.capture_options(CaptureKind::Video, 1, 0);
    proxy.capture_target(CaptureTarget::Screen);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    assert!(rig.koema_comp.state.recording.is_recording());
    // the Shell has not taken its bar down yet: the video must not have it
    rig.draw_for(250);
    // a choice for a picture is dimming the monitor meanwhile
    rig.koema_comp.chord(&[SHIFT, PRINT]);
    rig.draw_for(250);
    let screen_now = rig.draw();
    assert_ne!(px_at(&screen_now, 1000, 300), px_at(&before, 1000, 300), "dimmed on the screen");
    rig.koema_comp.chord(&[ESCAPE]);
    rig.draw_for(100);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let path = shell.events.recordings_stopped[0].0.clone();
    let frames = frames_of(Path::new(&path), 1280, 720);
    assert!(frames.len() >= 10, "{}", frames.len());
    for (i, frame) in frames.iter().enumerate() {
        assert_ne!(px_at(frame, 640, 700), GREEN_RGBA, "no bar in frame {i}");
        assert_eq!(px_at(frame, 1000, 300), px_at(&before, 1000, 300), "no dimming in frame {i}");
        assert_ne!(px_at(frame, px as usize, py as usize), ORANGE_RGBA, "the pointer is in frame {i}");
        assert_eq!(px_at(frame, 300, 200), ORANGE_RGBA, "the window, in frame {i}");
    }
}

#[test]
fn the_size_the_count_and_the_pace_are_a_frame_for_each_thirtieth_of_a_second() {
    let mut rig = Rig::new("pace");
    let (mut shell, _, _) = rig.shell();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    let started = Instant::now();
    // the screen moves for a second and a half, then stands still for another second
    rig.draw_for(1500);
    let still = Instant::now();
    let taken = rig.koema_comp.state.recording.taken();
    while still.elapsed() < Duration::from_millis(1000) {
        rig.koema_comp.dispatch();
        thread::sleep(Duration::from_millis(10));
    }
    let (written, dropped) = rig.koema_comp.state.recording.frames().unwrap();
    let seconds = started.elapsed().as_secs_f64();
    assert_eq!(rig.koema_comp.state.recording.taken(), taken, "a still screen is not read again");
    rig.koema_comp.chord(&[CTRL, PRINT]);
    assert_eq!(dropped, 0);
    let wanted = seconds * 30.0;
    assert!(
        (written as f64 - wanted).abs() <= 6.0,
        "{written} frames in {seconds:.2} s, {wanted:.0} wanted"
    );
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let frames = frames_of(Path::new(&shell.events.recordings_stopped[0].0), 1280, 720);
    assert!(frames.len() as u64 >= written, "the frames are whole: {} of {written}", frames.len());
}

#[test]
fn each_way_of_stopping_saves_the_file_and_tells_why() {
    // the lock
    let mut rig = Rig::new("stop-lock");
    let (mut shell, proxy, _) = rig.shell();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(200);
    let _lock = rig.koema_comp.lock_session();
    assert!(!rig.koema_comp.state.recording.is_recording());
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let (path, reason) = shell.events.recordings_stopped[0].clone();
    assert_eq!((std::fs::metadata(&path).is_ok(), reason), (true, SAVED), "stopped by the lock");
    // nothing is recorded while locked, and nothing the Koema Shell asks is done
    rig.koema_comp.chord(&[CTRL, PRINT]);
    assert!(!rig.koema_comp.state.recording.is_recording());
    rig.koema_comp.chord(&[PRINT]);
    proxy.capture_target(CaptureTarget::Screen);
    proxy.capture_options(CaptureKind::Video, 1, 1);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    assert!(shell.events.capture_bar_shows.is_empty());
    rig.draw();
    assert!(pictures(&rig.root).is_empty());
    assert_eq!(rig.videos().len(), 1);

    // the monitor going away
    let mut rig = Rig::new("stop-gone");
    let (mut shell, _, _) = rig.shell();
    let second = rig.koema_comp.add_output((800, 600));
    rig.koema_comp.motion(1400.0, 100.0);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    assert_eq!(rig.koema_comp.state.recording.target().unwrap().0, &second);
    rig.draw_on(&second);
    rig.koema_comp.state.remove_output(&second);
    assert!(!rig.koema_comp.state.recording.is_recording());
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    assert_eq!(shell.events.recordings_stopped[0].1, SAVED);

    // the free space under the floor
    let mut rig = Rig::new("stop-disk");
    let (mut shell, _, _) = rig.shell();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(100);
    rig.koema_comp.state.recording.free_space = Box::new(|_| Some(100 << 20));
    let until = Instant::now() + Duration::from_secs(8);
    while rig.koema_comp.state.recording.is_recording() {
        assert!(Instant::now() < until, "the free space is looked at every few seconds");
        rig.draw_for(100);
    }
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let (path, reason) = shell.events.recordings_stopped[0].clone();
    assert_eq!((std::fs::metadata(path).is_ok(), reason), (true, DISK_FULL));

    // the encoder dies
    let mut rig = Rig::new("stop-died");
    let (mut shell, _, _) = rig.shell();
    std::fs::write(rig.root.join("die"), "").unwrap();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(300);
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    assert_eq!(shell.events.recordings_stopped[0], (String::new(), FAILED));
    assert!(!rig.koema_comp.state.recording.is_recording());

    // Koema Comp leaves
    let mut rig = Rig::new("stop-exit");
    let (mut shell, _, _) = rig.shell();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(200);
    rig.koema_comp.state.finish_recordings(Duration::from_secs(10));
    assert_eq!(rig.videos().len(), 1, "the file is whole when Koema Comp is done");
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
}

#[test]
fn an_area_is_recorded_with_its_outline_outside_the_video_and_a_whole_monitor_has_none() {
    let mut rig = Rig::new("outline");
    let (mut shell, _, _) = rig.shell();
    let before = rig.draw();
    rig.koema_comp.chord(&[CTRL, SHIFT, PRINT]);
    rig.koema_comp.motion(200.0, 200.0);
    rig.koema_comp.press(0x110);
    rig.koema_comp.motion(520.0, 380.0);
    rig.koema_comp.release(0x110);
    assert!(rig.koema_comp.state.recording.is_recording());
    rig.draw_for(300);
    let shown = rig.draw();
    // the outline is on the screen, just outside the area, in white
    assert_eq!(at(&shown, 1280, 199, 250), [255, 255, 255, 255], "the outline");
    assert_eq!(at(&before, 1280, 199, 250), at(&before, 1280, 198, 250));
    rig.koema_comp.chord(&[CTRL, SHIFT, PRINT]);
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let frames = frames_of(Path::new(&shell.events.recordings_stopped[0].0), 320, 180);
    assert!(frames.len() >= 5);
    for frame in &frames {
        // the corner pixels of the area: the monitor's, and no white line on any edge
        for (x, y) in [(0, 90), (319, 90), (160, 0), (160, 179)] {
            assert_ne!(at(frame, 320, x, y), [255, 255, 255, 255], "{x},{y}");
        }
    }
    // a whole monitor has no outline
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(100);
    let whole = rig.draw();
    assert_eq!(at(&whole, 1280, 0, 100), at(&before, 1280, 0, 100));
    rig.koema_comp.chord(&[CTRL, PRINT]);
}

#[test]
fn the_sounds_asked_for_go_to_the_encoder_and_with_no_pulse_server_the_video_has_none() {
    // no server: the video is made and is not a failed recording
    let mut rig = Rig::new("silent");
    let (mut shell, _, _) = rig.shell();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(200);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    assert_eq!(shell.events.recordings_stopped[0].1, SAVED);
    assert!(!rig.args().concat().contains("pulse"), "no sound input: {:?}", rig.args());

    // a server (a socket that answers) and no microphone: what the computer plays is probed
    // and recorded, by the name the user understands; the stand-in opens no device
    let mut rig = Rig::new("sound");
    let socket = rig.root.join("pulse-native");
    let _server = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    rig.koema_comp.state.recording.pulse_socket = Some(socket);
    let (mut shell, _, _) = rig.shell();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(200);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let args = rig.args().join("\n");
    assert!(args.contains("-f null"), "probed first: {args}");
    assert!(args.contains("-f pulse -name Gravação de tela -stream_name Gravação de tela -i @DEFAULT_MONITOR@"));
    assert!(!args.contains("-i default"), "the microphone is off");
}

#[test]
fn the_child_is_gone_when_the_state_is_dropped_and_a_slow_one_never_holds_the_compositor() {
    let mut rig = Rig::new("slow");
    let (mut shell, _, _) = rig.shell();
    // an encoder that never reads
    std::fs::write(rig.root.join("slow"), "").unwrap();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    let started = Instant::now();
    let mut slowest = Duration::ZERO;
    while started.elapsed() < Duration::from_secs(3) {
        let frame = Instant::now();
        rig.koema_comp.dispatch();
        // each frame is a new one: the pointer moves
        let x = 100.0 + (started.elapsed().as_millis() % 500) as f64;
        rig.koema_comp.motion(x, 200.0);
        rig.draw();
        slowest = slowest.max(frame.elapsed());
        thread::sleep(Duration::from_millis(33));
    }
    let (_, dropped) = rig.koema_comp.state.recording.frames().unwrap();
    assert!(dropped > 20, "the frames that did not fit were dropped, and counted: {dropped}");
    assert!(slowest < Duration::from_millis(500), "a frame took {slowest:?}");
    let pid: i32 = std::fs::read_to_string(rig.root.join("pid")).unwrap().trim().parse().unwrap();
    assert!(Path::new(&format!("/proc/{pid}")).exists(), "the encoder runs");
    drop(shell);
    let old = std::mem::replace(&mut rig.koema_comp, Headless::new());
    drop(old);
    let until = Instant::now() + Duration::from_secs(5);
    // a process that ended is a zombie until its parent, the test, waits: look at its state
    while std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z")) {
        assert!(Instant::now() < until, "the encoder outlived the state");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn while_the_bar_is_shown_the_pointer_and_the_keyboard_reach_it_and_everywhere_else_they_are_the_choosers() {
    let mut rig = Rig::new("bar-input");
    let (mut shell, _, _) = rig.shell();
    let seat: wayland_client::protocol::wl_seat::WlSeat = shell.bind(9);
    seat.get_pointer(&shell.qh, ());
    let mut app = orange_window(&mut rig.koema_comp, (100, 100));
    let bar_output = shell.bind_output(0);
    rig.koema_comp.motion(300.0, 200.0);
    rig.koema_comp.chord(&[PRINT]);
    let (bar, _layer) = open_capture_bar(&mut rig.koema_comp, &mut shell, &bar_output);
    rig.koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&bar), "the keyboard is on the bar");

    // over the bar the pointer is the bar's; over the window it is not the window's
    rig.koema_comp.motion(640.0, 690.0);
    rig.koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.pointer_focus.as_ref(), Some(&bar));
    assert_eq!(rig.koema_comp.state.cursor.imposed(), None, "no crosshair over the bar");
    rig.koema_comp.motion(300.0, 200.0);
    assert_eq!(
        rig.koema_comp.state.cursor.imposed(),
        Some(smithay::input::pointer::CursorIcon::Crosshair),
        "the chooser's crosshair elsewhere"
    );
    rig.koema_comp.roundtrip(&mut shell);
    rig.koema_comp.roundtrip(&mut app.client);
    assert_eq!(shell.events.pointer_focus, None, "left the bar");
    assert_eq!(app.client.events.pointer_focus, None, "the window gets nothing while the choice lasts");
    assert!(rig.koema_comp.state.choosing_area());

    // a key the bar uses (Tab) reaches it; Esc is Koema Comp's and ends the choice
    let keys = shell.events.keys.len();
    rig.koema_comp.type_key(15);
    rig.koema_comp.roundtrip(&mut shell);
    assert!(shell.events.keys.len() > keys, "Tab reached the bar");
    let keys = shell.events.keys.len();
    rig.koema_comp.chord(&[ESCAPE]);
    rig.koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keys.len(), keys, "Esc did not reach the bar");
    assert!(!rig.koema_comp.state.choosing_area());
    assert_eq!(shell.events.capture_bar_hides, 1);
}

#[test]
fn the_bar_is_the_koema_shells_alone() {
    use smithay::desktop::layer_map_for_output;
    let mut rig = Rig::new("bar-spoof");
    let named = |rig: &Rig| {
        layer_map_for_output(&rig.output)
            .layers()
            .filter(|layer| layer.namespace() == "koema-capture-bar")
            .count()
    };
    let mut app = rig.koema_comp.connect();
    let compositor: wl_compositor::WlCompositor = app.bind(6);
    let layer_shell: ZwlrLayerShellV1 = app.bind(4);
    let surface = compositor.create_surface(&app.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        None,
        zwlr_layer_shell_v1::Layer::Overlay,
        "koema-capture-bar".into(),
        &app.qh,
        (),
    );
    layer.set_anchor(Anchor::Bottom);
    layer.set_size(300, 60);
    surface.commit();
    rig.koema_comp.roundtrip(&mut app);
    assert_eq!(named(&rig), 0, "another client's surface of that name is closed");
    let (mut shell, _, outputs) = rig.shell();
    open_capture_bar(&mut rig.koema_comp, &mut shell, &outputs[0]);
    assert_eq!(named(&rig), 1, "the Koema Shell's is kept");
}

#[test]
fn a_window_is_marked_under_the_pointer_and_a_click_takes_it_as_alt_print_does_but_never_with_a_video() {
    let mut rig = Rig::new("bar-window");
    let (mut shell, proxy, _) = rig.shell();
    let window = orange_window(&mut rig.koema_comp, (100, 100));
    let geometry = rig.koema_comp.geometry(&window);
    let (x, y) = (geometry.loc.x + geometry.size.w / 2, geometry.loc.y + geometry.size.h / 2);
    rig.koema_comp.chord(&[PRINT]);
    proxy.capture_target(CaptureTarget::Window);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    // nowhere to point yet: all dimmed; over the window it is lit and outlined
    rig.koema_comp.motion(1000.0, 500.0);
    let away = rig.draw();
    rig.koema_comp.motion(f64::from(x), f64::from(y));
    let over = rig.draw();
    let side = x as usize - 80;
    assert_ne!(at(&away, 1280, side, y as usize), ORANGE_RGBA, "dimmed");
    assert_eq!(at(&over, 1280, side, y as usize), ORANGE_RGBA, "the window is not dimmed");
    assert_eq!(at(&over, 1280, geometry.loc.x as usize - 1, y as usize), [255, 255, 255, 255], "outlined");
    // a click takes it
    rig.koema_comp.press(0x110);
    rig.koema_comp.release(0x110);
    rig.koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.capture_bar_hides, 1);
    rig.draw();
    let files = pictures(&rig.root);
    assert_eq!(files.len(), 1);
    // with a video the window target is ignored: the choice is still of an area
    rig.koema_comp.chord(&[PRINT]);
    proxy.capture_options(CaptureKind::Video, 1, 0);
    proxy.capture_target(CaptureTarget::Window);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    rig.koema_comp.motion(f64::from(x), f64::from(y));
    rig.koema_comp.press(0x110);
    rig.koema_comp.release(0x110);
    assert!(!rig.koema_comp.state.recording.is_recording(), "a click is not an area");
    assert!(rig.koema_comp.state.choosing_area());
}

/// The top-level boxes of an MP4, in order.
fn boxes(bytes: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        found.push(String::from_utf8_lossy(&bytes[at + 4..at + 8]).into_owned());
        if size < 8 {
            break;
        }
        at += size;
    }
    found
}

#[test]
fn the_real_encoder_makes_an_h264_mp4_of_the_area_at_thirty_frames_with_its_index_first() {
    let ffmpeg = Path::new(koema_comp::recording::FFMPEG);
    let ffprobe = Path::new("/usr/bin/ffprobe");
    if !ffmpeg.exists() || !ffprobe.exists() {
        eprintln!("no ffmpeg on this machine: nothing to prove here");
        return;
    }
    let mut rig = Rig::new("real");
    rig.koema_comp.state.recording.program = ffmpeg.into();
    let (mut shell, _, _) = rig.shell();
    let _window = orange_window(&mut rig.koema_comp, (100, 100));
    rig.koema_comp.chord(&[CTRL, SHIFT, PRINT]);
    rig.koema_comp.motion(150.0, 150.0);
    rig.koema_comp.press(0x110);
    rig.koema_comp.motion(471.0, 331.0);
    rig.koema_comp.release(0x110);
    assert!(rig.koema_comp.state.recording.is_recording());
    rig.draw_for(2500);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let (path, reason) = shell.events.recordings_stopped[0].clone();
    assert_eq!(reason, SAVED, "{path}");
    let probe = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", "stream=codec_name,profile,width,height,r_frame_rate,pix_fmt,has_b_frames"])
        .args(["-show_entries", "format=duration", "-of", "default=nw=1"])
        .arg(&path)
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&probe.stdout).into_owned();
    for wanted in ["codec_name=h264", "profile=Main", "width=320", "height=180", "r_frame_rate=30/1", "pix_fmt=yuv420p"] {
        assert!(report.contains(wanted), "{wanted} in\n{report}");
    }
    assert_eq!(report.matches("codec_name").count(), 1, "video only: no sound stream\n{report}");
    let seconds: f64 = report
        .lines()
        .find_map(|line| line.strip_prefix("duration="))
        .unwrap()
        .parse()
        .unwrap();
    assert!((1.8..3.6).contains(&seconds), "{seconds} s for 2.5 s of recording");
    let bytes = std::fs::read(&path).unwrap();
    let order = boxes(&bytes);
    let (moov, mdat) = (order.iter().position(|b| b == "moov"), order.iter().position(|b| b == "mdat"));
    assert!(moov < mdat && moov.is_some(), "the index first: {order:?}");
    assert_eq!(rig.videos().len(), 1, "no hidden file is left");
}

/// Measures what a frame costs to take, headless, on the software renderer, which is an upper
/// bound for a real card: with a pointer moving over a still screen, and with the whole monitor
/// changing every frame (a video playing full screen). Run with `--ignored --nocapture`.
#[test]
#[ignore = "measures; run with --ignored --nocapture"]
fn cost_of_a_frame_at_1080p_and_2160p() {
    for (w, h) in [(1920, 1080), (3840, 2160)] {
        for (whole, fps) in [(false, 30), (true, 30), (false, 60), (true, 60)] {
            let mut rig = Rig::new(&format!("cost-{w}-{whole}-{fps}"));
            // the frames of a 4K monitor would fill the temporary folder: the stand-in drops them
            std::fs::write(rig.root.join("null"), "").unwrap();
            let output = rig.koema_comp.add_output((w, h));
            rig.koema_comp.motion(1380.0, 100.0);
            let mut app = rig.koema_comp.open_app(w, h);
            rig.koema_comp.place(&app, 1280, 0);
            let mut paint = |rig: &mut Rig, app: &mut App, n: i32| {
                let colour = if n % 2 == 0 { ORANGE } else { GREEN };
                let buffer = app.client.painted_buffer(&app.shm, w, h, Some(move |_, _| colour));
                app.surface.attach(Some(&buffer), 0, 0);
                app.surface.damage_buffer(0, 0, w, h);
                app.surface.commit();
                rig.koema_comp.roundtrip(&mut app.client);
            };
            paint(&mut rig, &mut app, 0);
            rig.koema_comp
                .state
                .start_recording(&output, None, koema_comp::recording::Sound::default(), fps);
            let started = Instant::now();
            for i in 0..(fps * 2) as i32 {
                rig.koema_comp.motion(f64::from(1380 + i * 7), 100.0 + f64::from(i * 3));
                if whole {
                    paint(&mut rig, &mut app, i);
                }
                rig.draw_on(&output);
                thread::sleep(Duration::from_millis(1000 / u64::from(fps)));
            }
            let seconds = started.elapsed().as_secs_f64();
            let mean = rig.koema_comp.state.recording.mean_cost_of_a_frame().unwrap();
            println!(
                "COST {w}x{h} at {fps} {}: {:.1} ms a frame, {:.0} ms of each second ({} taken in {seconds:.1} s)",
                if whole { "whole monitor changing" } else { "pointer moving" },
                mean.as_secs_f64() * 1000.0,
                mean.as_secs_f64() * 1000.0 * rig.koema_comp.state.recording.taken() as f64 / seconds,
                rig.koema_comp.state.recording.taken()
            );
            rig.koema_comp.state.stop_recording(koema_comp::recording::End::Saved);
        }
    }
}

/// Print, the bar's video of the screen at `rate` (none: not asked), then the recording runs
/// for `millis` and stops; the arguments the encoder got and the frames written.
fn bar_video(name: &str, rates: &[u32], millis: u64) -> (Vec<String>, u64, f64) {
    let mut rig = Rig::new(name);
    let (mut shell, proxy, _) = rig.shell();
    rig.koema_comp.chord(&[PRINT]);
    for rate in rates {
        proxy.capture_rate(*rate);
    }
    proxy.capture_options(CaptureKind::Video, 0, 0);
    proxy.capture_target(CaptureTarget::Screen);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    assert!(rig.koema_comp.state.recording.is_recording());
    let started = Instant::now();
    rig.draw_for(millis);
    let (written, _) = rig.koema_comp.state.recording.frames().unwrap();
    let seconds = started.elapsed().as_secs_f64();
    proxy.stop_recording();
    shell.conn.flush().unwrap();
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    (rig.args(), written, seconds)
}

#[test]
fn the_rate_of_the_bar_is_60_or_30_starts_at_30_each_time_and_the_direct_keys_are_30() {
    let (args, written, seconds) = bar_video("rate-60", &[60], 1500);
    let line = args.iter().find(|l| l.contains("rawvideo")).unwrap();
    assert!(line.contains("-framerate 60") && line.contains("-r 60"), "{line}");
    assert!((written as f64 - seconds * 60.0).abs() <= 10.0, "{written} frames in {seconds:.2} s at 60");
    // a bad number is 30; nothing said is 30, as the bar starts again
    for rates in [&[45][..], &[60, 61][..], &[][..]] {
        let (args, written, seconds) = bar_video("rate-30", rates, 800);
        let line = args.iter().find(|l| l.contains("rawvideo")).unwrap();
        assert!(line.contains("-framerate 30") && line.contains("-r 30"), "{rates:?}: {line}");
        assert!((written as f64 - seconds * 30.0).abs() <= 6.0, "{written} in {seconds:.2} s");
    }
    // 60 asked in one showing of the bar is forgotten in the next
    let mut rig = Rig::new("rate-forgot");
    let (mut shell, proxy, _) = rig.shell();
    rig.koema_comp.chord(&[PRINT]);
    proxy.capture_rate(60);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    rig.koema_comp.chord(&[ESCAPE]);
    rig.koema_comp.chord(&[PRINT]);
    proxy.capture_options(CaptureKind::Video, 0, 0);
    proxy.capture_target(CaptureTarget::Screen);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    rig.draw_for(100);
    proxy.stop_recording();
    shell.conn.flush().unwrap();
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    assert!(rig.args().iter().any(|l| l.contains("-framerate 30")));
    // the direct key
    let mut rig = Rig::new("rate-key");
    let (mut shell, _, _) = rig.shell();
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.draw_for(100);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    assert!(rig.args().iter().any(|l| l.contains("-framerate 30")));
}

#[test]
fn the_real_encoder_reads_a_recording_at_60_as_60() {
    let (ffmpeg, ffprobe) = (Path::new(koema_comp::recording::FFMPEG), Path::new("/usr/bin/ffprobe"));
    if !ffmpeg.exists() || !ffprobe.exists() {
        return;
    }
    let mut rig = Rig::new("real-60");
    rig.koema_comp.state.recording.program = ffmpeg.into();
    let (mut shell, proxy, _) = rig.shell();
    rig.koema_comp.chord(&[PRINT]);
    proxy.capture_rate(60);
    proxy.capture_options(CaptureKind::Video, 0, 0);
    shell.conn.flush().unwrap();
    rig.koema_comp.roundtrip(&mut shell);
    rig.koema_comp.motion(150.0, 150.0);
    rig.koema_comp.press(0x110);
    rig.koema_comp.motion(470.0, 330.0);
    rig.koema_comp.release(0x110);
    rig.draw_for(2000);
    rig.koema_comp.chord(&[CTRL, PRINT]);
    rig.wait(&mut shell, |c| !c.events.recordings_stopped.is_empty());
    let path = shell.events.recordings_stopped[0].0.clone();
    let out = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", "stream=r_frame_rate,width", "-of", "default=nw=1"])
        .arg(&path)
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(report.contains("r_frame_rate=60/1") && report.contains("width=320"), "{report}");
}
