//! A picture of the screen for the lock screen's background, and for the
//! lock screen alone (`zwlr_screencopy_manager_v1`). For the screen-sharing
//! portal too (`lock_screen` below stands for either), and the Koema Shell is told while it
//! takes pictures.

mod common;

use std::{
    io::{Read, Seek},
    os::fd::{AsFd, OwnedFd},
    sync::{Arc, Mutex},
};

use common::*;
use koema_comp::{ClientState, render::BackgroundEffects};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    protocol::{wl_buffer, wl_shm},
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

/// What a frame was told.
#[derive(Default, Debug)]
struct Told {
    /// (format, width, height, stride) of the buffer to give.
    buffer: Option<(wl_shm::Format, u32, u32, u32)>,
    buffer_done: bool,
    /// The bits of `flags`: 1 would be rows from the bottom.
    flags: Option<u32>,
    ready: bool,
    failed: bool,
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
        use zwlr_screencopy_frame_v1::Event;
        let mut told = told.lock().unwrap();
        match event {
            Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => told.buffer = Some((format, width, height, stride)),
            Event::BufferDone => told.buffer_done = true,
            Event::Flags { flags } => told.flags = Some(flags.into()),
            Event::Ready { .. } => told.ready = true,
            Event::Failed => told.failed = true,
            _ => {}
        }
    }
}

delegate_noop!(Events: ZwlrScreencopyManagerV1);

/// A client Koema Comp marked as one that may take pictures: it marks none itself today.
fn lock_screen(koema_comp: &mut Headless) -> TestClient {
    koema_comp.connect_with(ClientState {
        may_capture: true,
        ..ClientState::default()
    })
}

/// Asks for a picture of the first monitor and gives the buffer the frame asks for, kept open
/// to be read afterwards.
fn ask(koema_comp: &mut Headless, c: &mut TestClient) -> (Frame, OwnedFd, wl_buffer::WlBuffer) {
    let manager: ZwlrScreencopyManagerV1 = c.bind(3);
    let output = c.bind_output(0);
    let told = Frame::default();
    let frame = manager.capture_output(0, &output, &c.qh, told.clone());
    koema_comp.roundtrip(c);
    let (format, width, height, stride) = told.lock().unwrap().buffer.expect("a buffer to give");
    assert!(told.lock().unwrap().buffer_done);
    assert_eq!((format, width, height), (wl_shm::Format::Xrgb8888, 1280, 720));
    assert_eq!(stride, width * 4, "rows with no padding: clients step them so");

    let shm: wl_shm::WlShm = c.bind(1);
    let size = (stride * height) as i32;
    let fd = rustix::fs::memfd_create("koema-test-capture", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    rustix::fs::ftruncate(&fd, size as u64).unwrap();
    let pool = shm.create_pool(fd.as_fd(), size, &c.qh, ());
    let buffer = pool.create_buffer(0, width as i32, height as i32, stride as i32, format, &c.qh, ());
    pool.destroy();
    frame.copy(&buffer);
    koema_comp.roundtrip(c);
    (told, fd, buffer)
}

/// (red, green, blue) at (x, y) of a picture copied into `fd`.
fn copied(fd: &OwnedFd, x: i32, y: i32) -> (u8, u8, u8) {
    let mut file = std::fs::File::from(fd.try_clone().unwrap());
    let mut pixel = [0; 4];
    file.seek(std::io::SeekFrom::Start(((y * OUTPUT_SIZE.0 + x) * 4) as u64))
        .unwrap();
    file.read_exact(&mut pixel).unwrap();
    (pixel[2], pixel[1], pixel[0])
}

fn drawn(image: &[u8], x: i32, y: i32) -> (u8, u8, u8) {
    let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    (image[i], image[i + 1], image[i + 2])
}

/// A window painted orange at (100, 100), 400 x 300.
fn orange_window(koema_comp: &mut Headless) -> App {
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    let orange = |_, _| [0, 128, 255, 255];
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(orange));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

#[test]
fn only_a_client_marked_for_it_is_offered_the_protocol_and_the_lock_screen_is_not() {
    let mut koema_comp = Headless::new();
    let app = koema_comp.connect();
    assert!(!app.global_names().contains(&"zwlr_screencopy_manager_v1"));
    let shell = koema_comp.connect_shell();
    assert!(!shell.global_names().contains(&"zwlr_screencopy_manager_v1"));
    // the lock screen Koema Comp starts takes no picture: its background is a colour
    let locker = koema_comp.connect_with(ClientState {
        is_locker: true,
        ..ClientState::default()
    });
    assert!(!locker.global_names().contains(&"zwlr_screencopy_manager_v1"));
    let marked = lock_screen(&mut koema_comp);
    assert!(marked.global_names().contains(&"zwlr_screencopy_manager_v1"));
}

#[test]
fn the_picture_is_what_the_monitor_shows_at_the_next_frame() {
    let mut koema_comp = Headless::new();
    let _app = orange_window(&mut koema_comp);
    // as the real session does: Koema Comp draws the pointer itself
    koema_comp.state.cursor.draw(Some("koema-no-such-theme"), 24);
    koema_comp.motion(300.0, 250.0);
    let mut c = lock_screen(&mut koema_comp);
    let (told, fd, _buffer) = ask(&mut koema_comp, &mut c);
    assert!(!told.lock().unwrap().ready, "taken with a frame, not before");

    let image = render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koema_comp.roundtrip(&mut c);
    let told = told.lock().unwrap();
    assert!(told.ready && !told.failed, "{told:?}");
    assert_eq!(told.flags, Some(0), "the first row on top");
    // the window's content, below its title bar, and the background beside it
    assert_eq!(copied(&fd, 150, 350), (255, 128, 0));
    for (x, y) in [(150, 350), (900, 600), (10, 10), (1279, 719)] {
        assert_eq!(copied(&fd, x, y), drawn(&image, x, y), "at ({x}, {y})");
    }
    // without the pointer, which the frame has
    let around = (290..340).flat_map(|x| (240..290).map(move |y| (x, y)));
    let (mut in_the_frame, mut in_the_picture) = (0, 0);
    for (x, y) in around {
        in_the_frame += (drawn(&image, x, y) != (255, 128, 0)) as u32;
        in_the_picture += (copied(&fd, x, y) != (255, 128, 0)) as u32;
    }
    assert!(in_the_frame > 0, "the pointer is drawn over the window");
    assert_eq!(in_the_picture, 0);
}

#[test]
fn locked_no_picture_is_taken_and_one_that_waited_fails_at_the_lock() {
    let mut koema_comp = Headless::new();
    let _app = orange_window(&mut koema_comp);
    let mut c = lock_screen(&mut koema_comp);

    // asked and not yet taken when the lock comes
    let (waiting, fd, _buffer) = ask(&mut koema_comp, &mut c);
    let _screen = koema_comp.lock_session();
    koema_comp.roundtrip(&mut c);
    assert!(waiting.lock().unwrap().failed && !waiting.lock().unwrap().ready);
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    assert_eq!(copied(&fd, 150, 350), (0, 0, 0), "nothing was written");

    // asked with the session locked: at once
    let (late, ..) = ask(&mut koema_comp, &mut c);
    assert!(late.lock().unwrap().failed);
}

#[test]
fn with_the_monitors_off_the_picture_is_taken_without_turning_them_on() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let _app = orange_window(&mut koema_comp);
    koema_comp.state.power_off_monitors().unwrap();
    let mut c = lock_screen(&mut koema_comp);
    let (told, fd, _buffer) = ask(&mut koema_comp, &mut c);

    // what the real session does for a monitor turned off, instead of drawing a frame
    let mut renderer = software_renderer();
    BackgroundEffects::default().picture_without_a_frame(&mut koema_comp.state, &output, &mut renderer);
    koema_comp.roundtrip(&mut c);
    assert!(told.lock().unwrap().ready);
    assert_eq!(copied(&fd, 150, 350), (255, 128, 0));
    assert!(koema_comp.state.monitors_off());
}

#[test]
fn a_monitor_that_goes_away_fails_the_pictures_asked_of_it() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let mut c = lock_screen(&mut koema_comp);
    let (told, ..) = ask(&mut koema_comp, &mut c);
    koema_comp.state.remove_output(&output);
    koema_comp.roundtrip(&mut c);
    assert!(told.lock().unwrap().failed);
}

/// A buffer other than the one the frame asked for is the client's error.
#[test]
fn a_buffer_that_is_not_the_one_asked_for_is_a_protocol_error() {
    let mut koema_comp = Headless::new();
    let mut c = lock_screen(&mut koema_comp);
    let manager: ZwlrScreencopyManagerV1 = c.bind(3);
    let output = c.bind_output(0);
    let frame = manager.capture_output(0, &output, &c.qh, Frame::default());
    koema_comp.roundtrip(&mut c);
    let shm: wl_shm::WlShm = c.bind(1);
    let small = c.shm_buffer(&shm, 100, 100);
    frame.copy(&small);
    c.conn.flush().unwrap();
    koema_comp.dispatch();
    let _ = c.queue.prepare_read().map(|guard| guard.read());
    let error = c.conn.protocol_error().expect("a protocol error");
    assert_eq!(error.object_interface.as_str(), "zwlr_screencopy_frame_v1");
    assert_eq!(error.code, zwlr_screencopy_frame_v1::Error::InvalidBuffer as u32);
}

/// The picture of a monitor turned on its side.
#[test]
fn the_picture_of_a_rotated_monitor() {
    let mut koema_comp = Headless::new();
    let rotated = Some(smithay::utils::Transform::_90);
    koema_comp.output.change_current_state(None, rotated, None, None);
    let mut c = lock_screen(&mut koema_comp);
    let (told, _fd, _buffer) = ask(&mut koema_comp, &mut c);
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koema_comp.roundtrip(&mut c);
    let told = told.lock().unwrap();
    assert!(told.ready && !told.failed, "{told:?}");
}

#[test]
fn only_the_installed_screen_sharing_portal_is_the_one_marked() {
    let me = std::process::id() as i32;
    let this = std::env::current_exe().unwrap();
    assert!(
        !koema_comp::shell::runs_screencast_portal(
            me,
            std::path::Path::new(koema_comp::shell::SCREENCAST_PORTAL)
        ),
        "not this test"
    );
    // this test's own executable, as the portal; a link to it counts as the file it is
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("screencast-portal-95");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&this, dir.join("portal")).unwrap();
    assert!(koema_comp::shell::runs_screencast_portal(me, &dir.join("portal")));
    std::os::unix::fs::symlink("/bin/sh", dir.join("another")).unwrap();
    assert!(!koema_comp::shell::runs_screencast_portal(
        me,
        &dir.join("another")
    ));
    assert!(!koema_comp::shell::runs_screencast_portal(
        me,
        &dir.join("missing")
    ));
}

#[test]
fn the_shell_is_told_while_pictures_are_given_and_a_few_seconds_after() {
    use koema_protocol::client::koema_shell_v1::KoemaShellV1;
    use std::time::{Duration, Instant};

    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let _: KoemaShellV1 = shell.bind(16);
    koema_comp.roundtrip(&mut shell);
    let mut portal = lock_screen(&mut koema_comp);
    let (told, _fd, _buffer) = ask(&mut koema_comp, &mut portal);
    let now = Instant::now();
    koema_comp.state.tell_sharing(now);
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.screen_sharing.is_empty(), "nothing taken yet");

    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koema_comp.roundtrip(&mut portal);
    assert!(told.lock().unwrap().ready);
    koema_comp.state.tell_sharing(Instant::now());
    koema_comp.state.tell_sharing(Instant::now());
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screen_sharing, [1], "told once");

    // the pictures stop: the sign goes a few seconds later, not at once
    koema_comp
        .state
        .tell_sharing(Instant::now() + Duration::from_secs(1));
    koema_comp
        .state
        .tell_sharing(Instant::now() + Duration::from_secs(10));
    koema_comp.roundtrip(&mut shell);
    // the roundtrip's own refresh, at the real clock, says "on" again: not what is tested here
    assert_eq!(shell.events.screen_sharing[..2], [1, 0]);
}
