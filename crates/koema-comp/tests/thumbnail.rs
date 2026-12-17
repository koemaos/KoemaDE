//! "Koema Comp sem tela": the picture of one window, shrunk, for the Koema Shell's prévia de janela
//!.

mod common;

use std::{
    io::{Read, Seek, Write},
    os::fd::{AsFd, OwnedFd},
    sync::{Arc, Mutex},
    time::Instant,
};

use common::{x11::*, *};
use koema_comp::{
    frame::title_bars_kept,
    render::{BackgroundEffects, thumbnail},
    window::WindowElement,
};
use koema_protocol::client::{
    koema_shell_v1::KoemaShellV1,
    koema_toplevel_capture_v1::{self, KoemaToplevelCaptureV1},
};
use smithay::backend::renderer::gles::GlesRenderer;
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    protocol::{wl_buffer, wl_shm},
};

const ORANGE: [u8; 4] = [0, 128, 255, 255];
const GREEN: [u8; 4] = [0, 200, 0, 255];

/// A 400x300 window with a Moldura, painted `colour` ([B, G, R, A]), at (`x`, `y`).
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

/// The picture of `window` in 200x200 and its pixel in the middle of the content, as red, green,
/// blue and alpha.
fn middle(
    koema_comp: &Headless,
    renderer: &mut GlesRenderer,
    window: &WindowElement,
) -> Option<((i32, i32), [u8; 4])> {
    let (size, rgba) = thumbnail(&koema_comp.state, renderer, window, (200, 200))?;
    assert_eq!(rgba.len(), (size.w * size.h * 4) as usize);
    // below the title bar, which is at the top
    let at = (((size.h * 2 / 3) * size.w + size.w / 2) * 4) as usize;
    Some(((size.w, size.h), rgba[at..at + 4].try_into().unwrap()))
}

#[test]
fn a_window_is_pictured_shrunk_with_its_shape_whether_in_sight_covered_minimised_or_on_a_hidden_area() {
    let mut koema_comp = Headless::new();
    let mut renderer = software_renderer();
    let mut orange = painted(&mut koema_comp, ORANGE, (100, 100));
    let window = koema_comp.window(&orange);
    let frame = window.geometry().size;
    // its Moldura counts: 400 wide, 300 and the title bar high, shrunk to 200 wide
    let size = (
        200,
        (f64::from(frame.h) * 200.0 / f64::from(frame.w)).round() as i32,
    );
    let shown = Some((size, [255, 128, 0, 255]));
    assert_eq!(middle(&koema_comp, &mut renderer, &window), shown, "in sight");
    let (_, rgba) = thumbnail(&koema_comp.state, &mut renderer, &window, (200, 200)).unwrap();
    assert_ne!(
        rgba[(100 * 4)..(100 * 4 + 3)],
        [255, 128, 0],
        "the title bar on top, not the content"
    );

    // never grown
    let (whole, _) = thumbnail(&koema_comp.state, &mut renderer, &window, (4000, 4000)).unwrap();
    assert_eq!((whole.w, whole.h), (frame.w, frame.h));

    // covered by another: the picture is the window's own, without what is over it
    let mut green = painted(&mut koema_comp, GREEN, (100, 100));
    let over = koema_comp.window(&green);
    assert_eq!(middle(&koema_comp, &mut renderer, &window), shown, "covered");
    assert_eq!(
        middle(&koema_comp, &mut renderer, &over),
        Some((size, [0, 200, 0, 255]))
    );

    koema_comp.state.minimize_window(&window);
    koema_comp.sync(&mut [&mut orange, &mut green]);
    assert_eq!(
        middle(&koema_comp, &mut renderer, &window),
        shown,
        "minimised: as it last was"
    );

    // on an Área de Trabalho not shown
    let reply = koema_comp::query::answer(&mut koema_comp.state, br#"{"command":"new-workspace"}"#);
    assert!(String::from_utf8(reply).unwrap().contains("ok"));
    koema_comp.sync(&mut [&mut orange, &mut green]);
    assert!(koema_comp.stacking().is_empty(), "the new Área is shown, empty");
    assert_eq!(
        middle(&koema_comp, &mut renderer, &over),
        Some((size, [0, 200, 0, 255])),
        "hidden Área"
    );
    assert_eq!(
        middle(&koema_comp, &mut renderer, &window),
        shown,
        "minimised on a hidden Área"
    );
}

#[test]
fn a_hundred_pictures_of_a_window_keep_no_more_title_bars_and_one_is_quick_enough() {
    let mut koema_comp = Headless::new();
    let mut renderer = software_renderer();
    let _app = painted(&mut koema_comp, ORANGE, (100, 100));
    let window = koema_comp.window(&_app);
    thumbnail(&koema_comp.state, &mut renderer, &window, (240, 150)).unwrap();
    let kept = title_bars_kept(&window);
    let started = Instant::now();
    for size in 0..100 {
        // a different size each time: none of them is a scale of its own for the title bar
        thumbnail(&koema_comp.state, &mut renderer, &window, (140 + size, 150)).unwrap();
    }
    let each = started.elapsed() / 100;
    assert_eq!(title_bars_kept(&window), kept);
    eprintln!("one thumbnail of a 400x300 window on the software renderer: {each:?}");
    assert!(each.as_millis() < 50, "{each:?}");
}

/// A window of a Pilha that is not the one shown, and a big window with fine lines, to look at
/// with `KOEMA_PICTURES` set.
#[test]
fn the_hidden_windows_of_a_pilha_are_pictured_and_a_big_window_takes_a_few_milliseconds() {
    let mut koema_comp = Headless::new();
    koema_comp.without_tiling_room();
    let mut renderer = software_renderer();
    let mut apps = [ORANGE, GREEN, [255, 0, 0, 255]].map(|colour| painted(&mut koema_comp, colour, (50, 50)));
    let windows: Vec<_> = apps.iter().map(|app| koema_comp.window(app)).collect();
    for command in ["toggle-tiling", "stack-all"] {
        let request = format!(r#"{{"command":"{command}"}}"#);
        let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
        assert!(String::from_utf8(reply).unwrap().contains("ok"), "{command}");
        let [a, b, c] = &mut apps;
        koema_comp.sync(&mut [a, b, c]);
    }
    let seen: Vec<_> = windows
        .iter()
        .map(|window| middle(&koema_comp, &mut renderer, window).map(|(_, pixel)| pixel))
        .collect();
    // each its own colour, the ones the Pilha hides too
    assert_eq!(
        seen,
        [
            Some([255, 128, 0, 255]),
            Some([0, 200, 0, 255]),
            Some([0, 0, 255, 255])
        ]
    );

    let mut koema_comp = Headless::new();
    let mut big = koema_comp.open_decorated_app(1600, 900, None);
    koema_comp.place(&big, 0, 0);
    // lines one pixel wide, 8 apart: what shrinking 8 times makes of them
    let lines = |x: i32, y: i32| {
        if x % 8 == 0 || y % 8 == 0 {
            [255, 255, 255, 255]
        } else {
            [40, 40, 40, 255]
        }
    };
    let buffer = big.client.painted_buffer(&big.shm, 1600, 900, Some(lines));
    big.surface.attach(Some(&buffer), 0, 0);
    big.surface.damage_buffer(0, 0, 1600, 900);
    big.surface.commit();
    koema_comp.roundtrip(&mut big.client);
    let window = koema_comp.window(&big);
    let started = Instant::now();
    let (size, rgba) = thumbnail(&koema_comp.state, &mut renderer, &window, (240, 150)).unwrap();
    let took = started.elapsed();
    eprintln!("one thumbnail of a 1600x900 window on the software renderer: {took:?}, {size:?}");
    assert!(took.as_millis() < 200, "{took:?}");
    if let Some(dir) = std::env::var_os("KOEMA_PICTURES") {
        let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let mut ppm = format!("P6\n{} {}\n255\n", size.w, size.h).into_bytes();
        ppm.extend(rgb);
        std::fs::write(std::path::Path::new(&dir).join("miniatura-linhas.ppm"), ppm).unwrap();
    }
}

/// An X11 window, through XWayland: in sight and minimised.
#[test]
fn an_x11_window_is_pictured_in_sight_and_minimised() {
    let mut renderer = software_renderer();
    let mut koema_comp = XHeadless::new();
    let app = koema_comp.open_x11_app("X11", true);
    let window = koema_comp.x11_window(&app).expect("the X11 window");
    // the harness paints its background red
    let red = |koema_comp: &XHeadless, renderer: &mut GlesRenderer| {
        middle(koema_comp, renderer, &window).map(|(_, pixel)| pixel)
    };
    assert_eq!(
        red(&koema_comp, &mut renderer),
        Some([255, 0, 0, 255]),
        "in sight"
    );

    koema_comp.state.minimize_window(&window);
    for _ in 0..20 {
        koema_comp.pump();
    }
    assert!(koema_comp.state.is_minimized(&window));
    eprintln!("an X11 window, minimised: {:?}", red(&koema_comp, &mut renderer));
    assert_eq!(
        red(&koema_comp, &mut renderer),
        Some([255, 0, 0, 255]),
        "minimised: as it last was"
    );
}

/// What a capture was told: `ready` with its size, or `failed`.
type Told = Arc<Mutex<Vec<Option<(u32, u32)>>>>;

impl Dispatch<KoemaToplevelCaptureV1, Told> for Events {
    fn event(
        _: &mut Self,
        _: &KoemaToplevelCaptureV1,
        event: koema_toplevel_capture_v1::Event,
        told: &Told,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use koema_toplevel_capture_v1::Event;
        told.lock().unwrap().push(match event {
            Event::Ready { width, height } => Some((width, height)),
            Event::Failed => None,
            _ => return,
        });
    }
}

/// The room the Koema Shell gives a picture: 240x150, with rows 8 bytes longer than they need.
const ROOM: (i32, i32, i32) = (240, 150, 240 * 4 + 8);

/// A buffer of [`ROOM`] in `format`, every byte 0x77, kept open to be read afterwards.
fn room(c: &TestClient, format: wl_shm::Format) -> (OwnedFd, wl_buffer::WlBuffer) {
    let shm: wl_shm::WlShm = c.bind(1);
    let size = ROOM.2 * ROOM.1;
    let fd = rustix::fs::memfd_create("koema-test-thumbnail", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    std::fs::File::from(fd.try_clone().unwrap())
        .write_all(&vec![0x77; size as usize])
        .unwrap();
    let pool = shm.create_pool(fd.as_fd(), size, &c.qh, ());
    let buffer = pool.create_buffer(0, ROOM.0, ROOM.1, ROOM.2, format, &c.qh, ());
    pool.destroy();
    (fd, buffer)
}

/// [B, G, R, A] at (x, y) of a buffer of [`ROOM`].
fn copied(fd: &OwnedFd, x: i32, y: i32) -> [u8; 4] {
    let mut file = std::fs::File::from(fd.try_clone().unwrap());
    let mut pixel = [0; 4];
    file.seek(std::io::SeekFrom::Start((y * ROOM.2 + x * 4) as u64))
        .unwrap();
    file.read_exact(&mut pixel).unwrap();
    pixel
}

/// The Koema Shell with the window list, and an orange window titled "Laranja".
fn shell_and_window(koema_comp: &mut Headless) -> (TestClient, KoemaShellV1, App) {
    let (mut shell, koema_shell) = koema_comp.connect_shell_with_lists_at(11, false);
    let mut app = painted(koema_comp, ORANGE, (100, 100));
    app.toplevel.set_title("Laranja".into());
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut shell);
    (shell, koema_shell, app)
}

/// What the real session does at each redraw check, here with nothing drawn on the monitor.
fn redraw_check(koema_comp: &mut Headless) {
    let output = koema_comp.output.clone();
    BackgroundEffects::default().picture_without_a_frame(
        &mut koema_comp.state,
        &output,
        &mut software_renderer(),
    );
}

#[test]
fn the_koema_shell_gets_a_windows_picture_at_the_top_left_of_its_buffer_and_the_rest_cleared() {
    let mut koema_comp = Headless::new();
    let (mut shell, koema_shell, app) = shell_and_window(&mut koema_comp);
    let frame = koema_comp.window(&app).geometry().size;
    let (fd, buffer) = room(&shell, wl_shm::Format::Argb8888);
    let told = Told::default();
    let handle = shell.toplevel("Laranja").handle.clone();
    koema_shell.capture_toplevel(&handle, &buffer, &shell.qh, told.clone());
    koema_comp.roundtrip(&mut shell);
    assert!(told.lock().unwrap().is_empty(), "not before a redraw check");
    assert!(koema_comp.state.redraw_queued, "which it asks for");
    assert_eq!(copied(&fd, 10, 10), [0x77; 4], "the buffer untouched until then");

    redraw_check(&mut koema_comp);
    koema_comp.roundtrip(&mut shell);
    // as high as the room, as wide as its shape then gives
    let width = (f64::from(frame.w) * 150.0 / f64::from(frame.h)).round() as u32;
    assert_eq!(*told.lock().unwrap(), [Some((width, 150))]);
    assert_eq!(
        copied(&fd, width as i32 / 2, 100),
        ORANGE,
        "the content, blue first"
    );
    assert_eq!(
        copied(&fd, width as i32 + 2, 100),
        [0; 4],
        "beside the picture, cleared"
    );
    assert_eq!(copied(&fd, ROOM.0 - 1, ROOM.1 - 1), [0; 4]);

    // nothing more is drawn or said until it is asked again
    redraw_check(&mut koema_comp);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(told.lock().unwrap().len(), 1);
}

#[test]
fn a_picture_fails_locked_when_the_window_closes_and_at_the_lock_and_none_is_taken_once_destroyed() {
    let mut koema_comp = Headless::new();
    let (mut shell, koema_shell, app) = shell_and_window(&mut koema_comp);
    let handle = shell.toplevel("Laranja").handle.clone();
    let ask = |shell: &TestClient| {
        let (fd, buffer) = room(shell, wl_shm::Format::Argb8888);
        let told = Told::default();
        let capture = koema_shell.capture_toplevel(&handle, &buffer, &shell.qh, told.clone());
        (fd, told, capture)
    };

    // destroyed before the redraw check: no picture, no event
    let (fd, told, capture) = ask(&shell);
    capture.destroy();
    koema_comp.roundtrip(&mut shell);
    redraw_check(&mut koema_comp);
    koema_comp.roundtrip(&mut shell);
    assert!(told.lock().unwrap().is_empty());
    assert_eq!(copied(&fd, 10, 100), [0x77; 4]);

    // waiting when the session locks: failed, and nothing of the session copied
    let (fd, told, _capture) = ask(&shell);
    koema_comp.roundtrip(&mut shell);
    let _lock = koema_comp.lock_session();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(*told.lock().unwrap(), [None]);
    redraw_check(&mut koema_comp);
    assert_eq!(copied(&fd, 10, 100), [0x77; 4]);

    // asked while locked: failed at once
    let (fd, told, _capture) = ask(&shell);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(*told.lock().unwrap(), [None]);
    redraw_check(&mut koema_comp);
    assert_eq!(copied(&fd, 10, 100), [0x77; 4]);
    drop(app);
}

#[test]
fn a_window_closed_before_its_picture_is_taken_fails_it() {
    let mut koema_comp = Headless::new();
    let (mut shell, koema_shell, app) = shell_and_window(&mut koema_comp);
    let handle = shell.toplevel("Laranja").handle.clone();
    let (_fd, buffer) = room(&shell, wl_shm::Format::Argb8888);
    let told = Told::default();
    koema_shell.capture_toplevel(&handle, &buffer, &shell.qh, told.clone());
    koema_comp.roundtrip(&mut shell);
    app.decoration.as_ref().unwrap().destroy();
    app.toplevel.destroy();
    app.surface.destroy();
    let mut client = app.client;
    koema_comp.roundtrip(&mut client);
    redraw_check(&mut koema_comp);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(*told.lock().unwrap(), [None]);
}

#[test]
fn a_buffer_in_another_format_is_a_protocol_error_and_no_other_client_sees_the_protocol() {
    let mut koema_comp = Headless::new();
    let (shell, koema_shell, _app) = shell_and_window(&mut koema_comp);
    let handle = shell.toplevel("Laranja").handle.clone();
    let (_fd, buffer) = room(&shell, wl_shm::Format::Xrgb8888);
    koema_shell.capture_toplevel(&handle, &buffer, &shell.qh, Told::default());
    shell.conn.flush().unwrap();
    koema_comp.dispatch();
    let _ = shell.queue.prepare_read().map(|guard| guard.read());
    let error = shell.conn.protocol_error().expect("a protocol error");
    assert_eq!(error.object_interface.as_str(), "koema_toplevel_capture_v1");
    assert_eq!(error.code, koema_toplevel_capture_v1::Error::InvalidBuffer as u32);

    let other = koema_comp.connect();
    assert!(
        other
            .events
            .globals
            .iter()
            .all(|global| global.1 != "koema_shell_v1")
    );
}
