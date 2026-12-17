//! "Koema Comp sem tela": the screenshots. Print takes the monitor the pointer
//! is on, Shift+Print an area the user drags, Alt+Print the active window; the picture is a PNG in
//! the Pictures folder (here a folder of the test's own: never the real one) and on the
//! clipboard, and the Koema Shell is told. Locked, nothing is taken.

mod common;

use std::{
    io::Read,
    os::fd::AsFd,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use common::*;
use koema_comp::{BTN_LEFT, render::BackgroundEffects};
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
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
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
    protocol::{wl_data_device, wl_data_device_manager, wl_data_offer},
};

const PRINT: Keycode = Keycode::new(99 + 8);
const ESCAPE: Keycode = Keycode::new(1 + 8);
const F10: Keycode = Keycode::new(68 + 8);
const ORANGE: [u8; 4] = [0, 128, 255, 255];
const GREEN: [u8; 4] = [0, 200, 0, 255];
/// The same colours as the PNG has them: red, green, blue and alpha.
const ORANGE_RGBA: [u8; 4] = [255, 128, 0, 255];
const GREEN_RGBA: [u8; 4] = [0, 200, 0, 255];

/// A folder of the test's own for the pictures: nothing is written to the owner's.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("koema-comp-screenshots-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

/// The pictures taken, in the subfolder they go to.
fn taken(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder.join("Capturas de tela"))
        .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    files.sort();
    files
}

struct Picture {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl Picture {
    fn decode(bytes: &[u8]) -> Self {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgba).unwrap();
        assert_eq!(
            (info.color_type, info.bit_depth),
            (png::ColorType::Rgba, png::BitDepth::Eight)
        );
        Self {
            width: info.width as usize,
            height: info.height as usize,
            rgba,
        }
    }

    fn at(&self, x: i32, y: i32) -> [u8; 4] {
        let at = (y as usize * self.width + x as usize) * 4;
        self.rgba[at..at + 4].try_into().unwrap()
    }
}

fn read(path: &Path) -> Picture {
    Picture::decode(&std::fs::read(path).unwrap())
}

/// A window of `colour` ([B, G, R, A]) with a Moldura, 400x300, at (`x`, `y`).
fn painted(koema_comp: &mut Headless, colour: [u8; 4], (x, y): (i32, i32)) -> App {
    let mut app = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&app, x, y);
    let buffer = app
        .client
        .painted_buffer(&app.shm, 400, 300, Some(move |_, _| colour));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

/// The middle of `app`'s content, in logical pixels of the space.
fn middle(koema_comp: &Headless, app: &App) -> (i32, i32) {
    let geometry = koema_comp.geometry(app);
    (
        geometry.loc.x + geometry.size.w / 2,
        geometry.loc.y + geometry.size.h * 2 / 3,
    )
}

/// One frame of `output` as Koema Comp draws it, which is where the screenshots asked for are taken;
/// its pixels (red, green, blue and alpha), row 0 on top.
fn draw(
    koema_comp: &mut Headless,
    effects: &mut BackgroundEffects,
    renderer: &mut GlesRenderer,
    output: &Output,
) -> Vec<u8> {
    let size = output.current_mode().unwrap().size;
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    let mut tracker = OutputDamageTracker::from_output(output);
    effects
        .draw(
            &mut koema_comp.state,
            output,
            renderer,
            &mut framebuffer,
            &mut tracker,
            0,
        )
        .unwrap();
    let whole = Rectangle::from_size((size.w, size.h).into());
    let mapping = renderer
        .copy_framebuffer(&framebuffer, whole, Fourcc::Abgr8888)
        .unwrap();
    renderer.map_texture(&mapping).unwrap().to_vec()
}

fn pixel(frame: &[u8], width: i32, x: i32, y: i32) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    frame[at..at + 4].try_into().unwrap()
}

/// A Wayland app's data device: what the clipboard offers, and the means to paste it.
struct Clipboard {
    _manager: wl_data_device_manager::WlDataDeviceManager,
    device: wl_data_device::WlDataDevice,
}

type CurrentOffer = Mutex<Option<wl_data_offer::WlDataOffer>>;
type OfferTypes = Mutex<Vec<String>>;

impl Clipboard {
    fn of(koema_comp: &mut Headless, app: &mut App) -> Self {
        let manager: wl_data_device_manager::WlDataDeviceManager = app.client.bind(3);
        let device = manager.get_data_device(&app.seat, &app.client.qh, CurrentOffer::default());
        koema_comp.roundtrip(&mut app.client);
        Self {
            _manager: manager,
            device,
        }
    }

    /// The types offered now, none while nothing is.
    fn offered(&self, koema_comp: &mut Headless, app: &mut App) -> Vec<String> {
        koema_comp.roundtrip(&mut app.client);
        let current = self.device.data::<CurrentOffer>().unwrap().lock().unwrap();
        current
            .as_ref()
            .map(|offer| offer.data::<OfferTypes>().unwrap().lock().unwrap().clone())
            .unwrap_or_default()
    }

    /// Pastes `mime`: Koema Comp writes it, from a thread of its own.
    fn paste(&self, koema_comp: &mut Headless, app: &mut App, mime: &str) -> Vec<u8> {
        let (reader, writer) = std::io::pipe().unwrap();
        {
            let current = self.device.data::<CurrentOffer>().unwrap().lock().unwrap();
            current.as_ref().unwrap().receive(mime.to_owned(), writer.as_fd());
        }
        app.client.conn.flush().unwrap();
        drop(writer);
        let reading = thread::spawn(move || {
            let (mut reader, mut content) = (reader, Vec::new());
            reader.read_to_end(&mut content).unwrap();
            content
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while !reading.is_finished() {
            assert!(Instant::now() < deadline, "the paste ended");
            koema_comp.dispatch();
            app.client.read();
            thread::sleep(Duration::from_millis(2));
        }
        reading.join().unwrap()
    }
}

delegate_noop!(Events: ignore wl_data_device_manager::WlDataDeviceManager);

impl Dispatch<wl_data_device::WlDataDevice, CurrentOffer> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        current: &CurrentOffer,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Selection { id } = event {
            *current.lock().unwrap() = id;
        }
    }

    event_created_child!(Events, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, OfferTypes::default()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, OfferTypes> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        types: &OfferTypes,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            types.lock().unwrap().push(mime_type);
        }
    }
}

/// A compositor with its pictures going to `name`'s folder, and a software renderer.
fn start(name: &str) -> (Headless, PathBuf, BackgroundEffects, GlesRenderer) {
    let mut koema_comp = Headless::new();
    let folder = folder(name);
    koema_comp.state.screenshots.folder = Some(folder.clone());
    (
        koema_comp,
        folder,
        BackgroundEffects::default(),
        software_renderer(),
    )
}

#[test]
fn print_takes_the_monitor_the_pointer_is_on_without_the_pointer_and_offers_it_as_the_clipboard() {
    let (mut koema_comp, folder, mut effects, mut renderer) = start("print");
    // Koema Comp draws the pointer (a window of its own on the host would draw it otherwise)
    koema_comp.state.cursor.draw(None, 24);
    let output = koema_comp.output.clone();
    let right = koema_comp.add_output((800, 600));
    let orange = painted(&mut koema_comp, ORANGE, (100, 100));
    let mut green = koema_comp.open_app(300, 200);
    koema_comp.place(&green, 1400, 100);
    let buffer = green
        .client
        .painted_buffer(&green.shm, 300, 200, Some(|_, _| GREEN));
    green.surface.attach(Some(&buffer), 0, 0);
    green.surface.damage_buffer(0, 0, 300, 200);
    green.surface.commit();
    koema_comp.roundtrip(&mut green.client);
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(14);
    let mut old_shell = koema_comp.connect_shell();
    let _: KoemaShellV1 = old_shell.bind(13);
    koema_comp.roundtrip(&mut old_shell);
    let mut clipboard_app = koema_comp.open_app(100, 100);
    koema_comp.place(&clipboard_app, 600, 600);
    let clipboard = Clipboard::of(&mut koema_comp, &mut clipboard_app);
    assert_eq!(
        clipboard.offered(&mut koema_comp, &mut clipboard_app),
        Vec::<String>::new()
    );

    // the pointer is over the orange window, on the first monitor: that monitor, whole
    let (x, y) = middle(&koema_comp, &orange);
    koema_comp.motion(f64::from(x), f64::from(y));
    let shown = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_ne!(
        pixel(&shown, 1280, x, y),
        ORANGE_RGBA,
        "the pointer is in what the monitor shows (or the test says nothing of it)"
    );
    koema_comp.chord(&[PRINT]);
    assert!(
        taken(&folder).is_empty(),
        "nothing is taken before a frame is drawn"
    );
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    let files = taken(&folder);
    assert_eq!(files.len(), 1, "{files:?}");
    let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("Captura de tela de 20") && name.ends_with(".png"),
        "a dated name: {name}"
    );
    let picture = read(&files[0]);
    assert_eq!((picture.width, picture.height), (1280, 720));
    assert_eq!(
        picture.at(x, y),
        ORANGE_RGBA,
        "the window, and no pointer over it"
    );
    assert_eq!(
        picture.at(1200, 650),
        picture.at(1201, 651),
        "the wallpaper's empty part"
    );

    // the clipboard offers it, and what is pasted is the file
    assert_eq!(
        clipboard.offered(&mut koema_comp, &mut clipboard_app),
        ["image/png"]
    );
    let pasted = clipboard.paste(&mut koema_comp, &mut clipboard_app, "image/png");
    assert_eq!(pasted, std::fs::read(&files[0]).unwrap());

    // the Koema Shell is told the file; one that does not know the event is not
    koema_comp.roundtrip(&mut shell);
    koema_comp.roundtrip(&mut old_shell);
    assert_eq!(shell.events.screenshots, [files[0].to_string_lossy()]);
    assert!(old_shell.events.screenshots.is_empty());

    // the pointer on the second monitor, which is smaller: that one
    koema_comp.motion(1500.0, 300.0);
    koema_comp.chord(&[PRINT]);
    draw(&mut koema_comp, &mut effects, &mut renderer, &right);
    let files = taken(&folder);
    assert_eq!(files.len(), 2, "{files:?}");
    let second = files
        .iter()
        .find(|f| read(f).width == 800)
        .expect("a picture of 800 pixels");
    let second = read(second);
    assert_eq!((second.width, second.height), (800, 600));
    assert_eq!(
        second.at(1500 - 1280 + 150, 100 + 150),
        GREEN_RGBA,
        "the green window of that monitor"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_monitor_at_scale_two_gives_a_picture_in_real_pixels() {
    let (mut koema_comp, folder, mut effects, mut renderer) = start("scale");
    koema_comp.state.chosen_scales.insert("headless-1".into(), 2.0);
    let right = koema_comp.add_output((1280, 720));
    let app = painted(&mut koema_comp, ORANGE, (1400, 100));
    koema_comp.motion(1500.0, 300.0);
    koema_comp.chord(&[PRINT]);
    draw(&mut koema_comp, &mut effects, &mut renderer, &right);
    let files = taken(&folder);
    assert_eq!(files.len(), 1, "{files:?}");
    let picture = read(&files[0]);
    assert_eq!(
        (picture.width, picture.height),
        (1280, 720),
        "the mode, not the 640x360 logical size"
    );
    let (x, y) = middle(&koema_comp, &app);
    assert_eq!(picture.at((x - 1280) * 2, y * 2), ORANGE_RGBA);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn alt_print_takes_the_active_window_with_its_moldura_whatever_covers_it() {
    let (mut koema_comp, folder, mut effects, mut renderer) = start("window");
    let output = koema_comp.output.clone();
    let _orange = painted(&mut koema_comp, ORANGE, (100, 100));
    let green = painted(&mut koema_comp, GREEN, (150, 150));
    koema_comp.chord(&[KEY_LEFTALT, PRINT]);
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    let files = taken(&folder);
    assert_eq!(files.len(), 1, "{files:?}");
    let picture = read(&files[0]);
    let frame = koema_comp.geometry(&green).size;
    assert_eq!(
        (picture.width as i32, picture.height as i32),
        (frame.w, frame.h),
        "its Moldura too"
    );
    assert!(frame.h > 300, "the title bar is part of it");
    assert_eq!(picture.at(frame.w / 2, frame.h * 2 / 3), GREEN_RGBA);
    assert_ne!(picture.at(frame.w / 2, 3), GREEN_RGBA, "the title bar on top");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn shift_print_dims_the_monitor_and_the_drag_takes_the_rectangle_and_the_app_hears_nothing() {
    let (mut koema_comp, folder, mut effects, mut renderer) = start("area");
    let mut orange = painted(&mut koema_comp, ORANGE, (100, 100));
    let (mx, my) = middle(&koema_comp, &orange);
    koema_comp.motion(f64::from(mx), f64::from(my));
    let output = koema_comp.output.clone();
    let before = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    koema_comp.chord(&[KEY_LEFTSHIFT, PRINT]);
    assert!(
        crosshair(&koema_comp),
        "the pointer is a crosshair while the area is chosen"
    );
    let dimmed = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_ne!(
        pixel(&dimmed, 1280, mx, my),
        pixel(&before, 1280, mx, my),
        "the monitor dims"
    );
    assert!(taken(&folder).is_empty());
    // a click with no drag chooses nothing
    koema_comp.click(300.0, 250.0);
    assert!(taken(&folder).is_empty());
    // the drag: the band shows the chosen part as it is, and dims what is around it
    koema_comp.motion(200.0, 150.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(500.0, 400.0);
    let band = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_eq!(
        pixel(&band, 1280, 300, 300),
        pixel(&before, 1280, 300, 300),
        "inside: as it is"
    );
    assert_ne!(
        pixel(&band, 1280, 700, 500),
        pixel(&before, 1280, 700, 500),
        "outside: dimmed"
    );
    assert!(taken(&folder).is_empty(), "nothing until the button is let go");
    koema_comp.release(BTN_LEFT);
    assert!(!crosshair(&koema_comp), "the pointer is the apps again");
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    let files = taken(&folder);
    assert_eq!(files.len(), 1, "{files:?}");
    let picture = read(&files[0]);
    assert_eq!((picture.width, picture.height), (300, 250));
    assert_eq!(
        picture.at(150, 125),
        ORANGE_RGBA,
        "the window, with no band or dimming in it"
    );
    // over: the dimming is gone, and the app got no click
    let after = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_eq!(pixel(&after, 1280, 700, 500), pixel(&before, 1280, 700, 500));
    koema_comp.sync(&mut [&mut orange]);
    assert!(
        !orange.client.events.keys.contains(&99),
        "Print never reached the app"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn escape_cancels_the_area_and_takes_nothing() {
    let (mut koema_comp, folder, mut effects, mut renderer) = start("escape");
    let _orange = painted(&mut koema_comp, ORANGE, (100, 100));
    let output = koema_comp.output.clone();
    koema_comp.motion(300.0, 300.0);
    let before = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    koema_comp.chord(&[KEY_LEFTSHIFT, PRINT]);
    koema_comp.motion(200.0, 150.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(500.0, 400.0);
    koema_comp.chord(&[ESCAPE]);
    assert!(!crosshair(&koema_comp), "the pointer is the apps again");
    // the button let go after Esc takes nothing either
    koema_comp.release(BTN_LEFT);
    let after = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_eq!(after, before, "no dimming, no band");
    assert!(taken(&folder).is_empty());
    // and the shortcut can be used again
    koema_comp.chord(&[KEY_LEFTSHIFT, PRINT]);
    let dimmed = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_ne!(dimmed, before);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_keys_come_from_the_file_and_the_locked_session_cannot_be_captured() {
    let (mut koema_comp, folder, mut effects, mut renderer) = start("keys");
    let output = koema_comp.output.clone();
    koema_comp.configure("screenshots-remapped", "[shortcuts]\nscreenshot = \"F10\"\n");
    koema_comp.chord(&[PRINT]);
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert!(taken(&folder).is_empty(), "Print is no longer the shortcut");
    koema_comp.chord(&[F10]);
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_eq!(taken(&folder).len(), 1, "F10 is");

    // the socket has no command for a screenshot: no program takes the screen through it
    for command in ["screenshot", "screenshot-area", "screenshot-window"] {
        let request = format!(r#"{{"command":"{command}"}}"#);
        let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
        assert!(
            String::from_utf8_lossy(&reply).contains("unknown command"),
            "{command}"
        );
    }
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_eq!(taken(&folder).len(), 1);

    // locked: not by the keys, nor by the socket's command, nor a request that was waiting
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(14);
    koema_comp.chord(&[F10]);
    let _lock = koema_comp.lock_session();
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    koema_comp.chord(&[F10]);
    koema_comp.chord(&[KEY_LEFTSHIFT, F10]);
    let reply = koema_comp::query::answer(&mut koema_comp.state, br#"{"command":"screenshot"}"#);
    assert!(
        String::from_utf8_lossy(&reply).contains("locked"),
        "the socket refuses too"
    );
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    assert_eq!(taken(&folder).len(), 1, "the locked session was not captured");
    koema_comp.roundtrip(&mut shell);
    assert!(
        shell.events.screenshots.is_empty(),
        "and the Koema Shell was told of none"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_folder_that_cannot_be_made_leaves_the_picture_on_the_clipboard_and_tells_so() {
    let (mut koema_comp, folder, mut effects, mut renderer) = start("blocked");
    // a file where the folder would be
    std::fs::write(&folder, "not a folder").unwrap();
    let (mut shell, _) = koema_comp.connect_shell_with_outputs_at(14);
    let mut app = koema_comp.open_app(100, 100);
    let clipboard = Clipboard::of(&mut koema_comp, &mut app);
    koema_comp.chord(&[PRINT]);
    let output = koema_comp.output.clone();
    draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screenshots, [""], "no file");
    assert_eq!(clipboard.offered(&mut koema_comp, &mut app), ["image/png"]);
    let pasted = clipboard.paste(&mut koema_comp, &mut app, "image/png");
    assert_eq!((read_png(&pasted).width, read_png(&pasted).height), (1280, 720));
    let _ = std::fs::remove_file(&folder);
}

fn read_png(bytes: &[u8]) -> Picture {
    Picture::decode(bytes)
}

#[test]
fn an_ordinary_client_still_does_not_see_the_capture_protocol() {
    let mut koema_comp = Headless::new();
    let client = koema_comp.connect();
    assert!(!client.global_names().contains(&"zwlr_screencopy_manager_v1"));
}

/// The area being chosen, to look at: run with `KOEMA_PICTURES` naming a folder, and
/// `--ignored`. Koema Comp draws the overlay itself (no Tema is involved, so one picture).
#[test]
#[ignore = "pictures to look at: run with KOEMA_PICTURES set"]
fn pictures_of_the_area_overlay() {
    let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").expect("KOEMA_PICTURES"));
    let (mut koema_comp, _, mut effects, mut renderer) = start("pictures");
    koema_comp.state.cursor.draw(None, 24);
    let _orange = painted(&mut koema_comp, ORANGE, (100, 100));
    let _green = painted(&mut koema_comp, GREEN, (450, 250));
    let output = koema_comp.output.clone();
    koema_comp.motion(300.0, 200.0);
    koema_comp.chord(&[KEY_LEFTSHIFT, PRINT]);
    let waiting = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    reference::write_png(&folder.join("captura-area-espera.png"), (1280, 720), &waiting);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(700.0, 450.0);
    let dragging = draw(&mut koema_comp, &mut effects, &mut renderer, &output);
    reference::write_png(
        &folder.join("captura-area-arrastando.png"),
        (1280, 720),
        &dragging,
    );
}

fn crosshair(koema_comp: &Headless) -> bool {
    use smithay::input::pointer::{CursorIcon, CursorImageStatus};
    matches!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::Crosshair)
    )
}
