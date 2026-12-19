//! The screen-sharing portal's other way to take pictures,
//! `ext_image_copy_capture_v1` on `ext_output_image_capture_source_manager_v1`, which the stock
//! `xdg-desktop-portal-wlr` prefers: memory buffers only, a frame at the next redraw, and a new
//! one when the screen changed (none, and no redraw, with the screen at rest).

mod common;
#[path = "ext_capture/windows.rs"]
mod windows;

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
use wayland_protocols::ext::{
    image_capture_source::v1::client::{
        ext_image_capture_source_v1::ExtImageCaptureSourceV1,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1, FailureReason},
        ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
        ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
    },
};

/// What a session was told.
#[derive(Default, Debug)]
struct SessionTold {
    /// Every `buffer_size`, in order.
    sizes: Vec<(u32, u32)>,
    formats: Vec<wl_shm::Format>,
    dmabuf: usize,
    dones: usize,
    stopped: bool,
}

/// What a frame was told.
#[derive(Default, Debug)]
struct FrameTold {
    transform: Option<u32>,
    damage: Vec<(i32, i32, i32, i32)>,
    time: bool,
    ready: bool,
    failed: Option<FailureReason>,
}

type Session = Arc<Mutex<SessionTold>>;
type Frame = Arc<Mutex<FrameTold>>;

impl Dispatch<ExtImageCopyCaptureSessionV1, Session> for Events {
    fn event(
        _: &mut Self,
        _: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        told: &Session,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_session_v1::Event;
        let mut told = told.lock().unwrap();
        match event {
            Event::BufferSize { width, height } => told.sizes.push((width, height)),
            Event::ShmFormat {
                format: WEnum::Value(format),
            } => told.formats.push(format),
            Event::DmabufDevice { .. } | Event::DmabufFormat { .. } => told.dmabuf += 1,
            Event::Done => told.dones += 1,
            Event::Stopped => told.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, Frame> for Events {
    fn event(
        _: &mut Self,
        _: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        told: &Frame,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_frame_v1::Event;
        let mut told = told.lock().unwrap();
        match event {
            Event::Transform {
                transform: WEnum::Value(transform),
            } => told.transform = Some(transform as u32),
            Event::Damage { x, y, width, height } => told.damage.push((x, y, width, height)),
            Event::PresentationTime { .. } => told.time = true,
            Event::Ready => told.ready = true,
            Event::Failed {
                reason: WEnum::Value(reason),
            } => told.failed = Some(reason),
            _ => {}
        }
    }
}

delegate_noop!(Events: ExtImageCopyCaptureManagerV1);
delegate_noop!(Events: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Events: ExtImageCaptureSourceV1);

/// A client Koema Comp marked as one that may take pictures (the portal).
fn portal(koema_comp: &mut Headless) -> TestClient {
    koema_comp.connect_with(ClientState {
        may_capture: true,
        ..ClientState::default()
    })
}

/// A session on the first monitor, and what it is told.
fn session(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    options: Options,
) -> (Session, ExtImageCopyCaptureSessionV1) {
    let sources: ExtOutputImageCaptureSourceManagerV1 = c.bind(1);
    let manager: ExtImageCopyCaptureManagerV1 = c.bind(1);
    let output = c.bind_output(0);
    let source = sources.create_source(&output, &c.qh, ());
    let told = Session::default();
    let session = manager.create_session(&source, options, &c.qh, told.clone());
    koema_comp.roundtrip(c);
    (told, session)
}

/// A buffer of `width` x `height` the pictures are copied into, kept open to be read.
fn buffer_for(c: &TestClient, width: u32, height: u32) -> (OwnedFd, wl_buffer::WlBuffer) {
    let shm: wl_shm::WlShm = c.bind(1);
    let size = (width * height * 4) as i32;
    let fd = rustix::fs::memfd_create("koema-test-ext-capture", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    rustix::fs::ftruncate(&fd, size as u64).unwrap();
    let pool = shm.create_pool(fd.as_fd(), size, &c.qh, ());
    let buffer = pool.create_buffer(
        0,
        width as i32,
        height as i32,
        width as i32 * 4,
        wl_shm::Format::Xrgb8888,
        &c.qh,
        (),
    );
    pool.destroy();
    (fd, buffer)
}

/// Asks for a frame into `buffer`.
fn ask(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    session: &ExtImageCopyCaptureSessionV1,
    buffer: &wl_buffer::WlBuffer,
    size: (i32, i32),
) -> (Frame, ExtImageCopyCaptureFrameV1) {
    let told = Frame::default();
    let frame = session.create_frame(&c.qh, told.clone());
    frame.attach_buffer(buffer);
    frame.damage_buffer(0, 0, size.0, size.1);
    frame.capture();
    koema_comp.roundtrip(c);
    (told, frame)
}

/// A redraw check, a pace (30 a second) after the last, so that a frame asked for is due.
fn draw(koema_comp: &mut Headless) -> Vec<u8> {
    std::thread::sleep(std::time::Duration::from_millis(40));
    render(
        koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    )
}

/// (red, green, blue) at (x, y) of a picture `width` wide copied into `fd`.
fn copied(fd: &OwnedFd, width: i32, x: i32, y: i32) -> (u8, u8, u8) {
    let mut file = std::fs::File::from(fd.try_clone().unwrap());
    let mut pixel = [0; 4];
    file.seek(std::io::SeekFrom::Start(((y * width + x) * 4) as u64))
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

const W: u32 = OUTPUT_SIZE.0 as u32;
const H: u32 = OUTPUT_SIZE.1 as u32;

#[test]
fn only_a_client_marked_for_it_is_offered_the_protocols() {
    let mut koema_comp = Headless::new();
    let ext = [
        "ext_image_copy_capture_manager_v1",
        "ext_output_image_capture_source_manager_v1",
        "ext_foreign_toplevel_list_v1",
        "ext_foreign_toplevel_image_capture_source_manager_v1",
    ];
    let normal = koema_comp.connect();
    let shell = koema_comp.connect_shell();
    let locker = koema_comp.connect_with(ClientState {
        is_locker: true,
        ..ClientState::default()
    });
    for c in [&normal, &shell, &locker] {
        assert!(ext.iter().all(|name| !c.global_names().contains(name)));
    }
    let marked = portal(&mut koema_comp);
    assert!(ext.iter().all(|name| marked.global_names().contains(name)));
}

#[test]
fn the_constraints_are_the_monitor_in_memory_and_no_dmabuf() {
    let mut koema_comp = Headless::new();
    let mut c = portal(&mut koema_comp);
    let (told, _session) = session(&mut koema_comp, &mut c, Options::empty());
    let told = told.lock().unwrap();
    assert_eq!(told.sizes, [(W, H)]);
    assert_eq!(told.formats, [wl_shm::Format::Xrgb8888]);
    assert_eq!(told.dmabuf, 0, "no dmabuf device or format");
    assert_eq!(told.dones, 1);
}

#[test]
fn the_frame_is_what_the_monitor_shows_with_the_pointer_if_asked_for() {
    let mut koema_comp = Headless::new();
    let _app = orange_window(&mut koema_comp);
    // as the real session does: Koema Comp draws the pointer itself
    koema_comp.state.cursor.draw(Some("koema-no-such-theme"), 24);
    koema_comp.motion(300.0, 250.0);
    let mut c = portal(&mut koema_comp);
    let (_, with) = session(&mut koema_comp, &mut c, Options::PaintCursors);
    let (_, without) = session(&mut koema_comp, &mut c, Options::empty());
    let (fd_with, buffer_with) = buffer_for(&c, W, H);
    let (fd_without, buffer_without) = buffer_for(&c, W, H);
    let size = (W as i32, H as i32);
    let (told_with, _f1) = ask(&mut koema_comp, &mut c, &with, &buffer_with, size);
    let (told_without, _f2) = ask(&mut koema_comp, &mut c, &without, &buffer_without, size);
    assert!(!told_with.lock().unwrap().ready, "taken with a frame, not before");

    let image = draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    for told in [&told_with, &told_without] {
        let told = told.lock().unwrap();
        assert!(told.ready && told.failed.is_none(), "{told:?}");
        assert_eq!(told.transform, Some(0), "upright: nothing to turn");
        assert_eq!(told.damage, [(0, 0, size.0, size.1)]);
        assert!(told.time);
    }
    assert_eq!(copied(&fd_with, size.0, 150, 350), (255, 128, 0));
    for (x, y) in [(150, 350), (900, 600), (10, 10), (1279, 719)] {
        assert_eq!(
            copied(&fd_with, size.0, x, y),
            drawn(&image, x, y),
            "at ({x}, {y})"
        );
    }
    let around = (290..340).flat_map(|x| (240..290).map(move |y| (x, y)));
    let (mut in_the_frame, mut with_pointer, mut without_pointer) = (0, 0, 0);
    for (x, y) in around {
        in_the_frame += (drawn(&image, x, y) != (255, 128, 0)) as u32;
        with_pointer += (copied(&fd_with, size.0, x, y) != (255, 128, 0)) as u32;
        without_pointer += (copied(&fd_without, size.0, x, y) != (255, 128, 0)) as u32;
    }
    assert!(in_the_frame > 0, "the pointer is drawn over the window");
    assert_eq!(with_pointer, in_the_frame);
    assert_eq!(without_pointer, 0);
}

#[test]
fn the_night_light_does_not_tint_the_frame() {
    let mut koema_comp = Headless::new();
    let _app = orange_window(&mut koema_comp);
    koema_comp.configure("night-light-ext-capture", "[night_light]\nmode = \"on\"\n");
    let mut c = portal(&mut koema_comp);
    let (_, session) = session(&mut koema_comp, &mut c, Options::empty());
    let (fd, buffer) = buffer_for(&c, W, H);
    let (told, _frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    let image = draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert!(told.lock().unwrap().ready);
    assert_ne!(drawn(&image, 150, 350), (255, 128, 0), "the screen is tinted");
    assert_eq!(copied(&fd, W as i32, 150, 350), (255, 128, 0));
}

/// The monitor's own frame as the loop keeps it: one damage tracker across redraw checks, so a
/// check at rest draws nothing.
struct Screen {
    renderer: smithay::backend::renderer::gles::GlesRenderer,
    effects: BackgroundEffects,
    tracker: smithay::backend::renderer::damage::OutputDamageTracker,
    texture: smithay::backend::renderer::gles::GlesTexture,
    drawn_once: bool,
}

impl Screen {
    fn new(koema_comp: &Headless) -> Self {
        use smithay::backend::{allocator::Fourcc, renderer::Offscreen};
        let mut renderer = software_renderer();
        let texture = renderer
            .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
            .unwrap();
        Self {
            renderer,
            effects: BackgroundEffects::default(),
            tracker: smithay::backend::renderer::damage::OutputDamageTracker::from_output(&koema_comp.output),
            texture,
            drawn_once: false,
        }
    }

    /// One redraw check, as the loop makes it after a dispatch (which queues one); whether it
    /// drew anything.
    fn check(&mut self, koema_comp: &mut Headless) -> bool {
        use smithay::backend::renderer::Bind;
        // a pace (30 a second) after the last, so that a frame asked for is due
        std::thread::sleep(std::time::Duration::from_millis(40));
        let mut framebuffer = self.renderer.bind(&mut self.texture).unwrap();
        let damage = self
            .effects
            .draw(
                &mut koema_comp.state,
                &koema_comp.output.clone(),
                &mut self.renderer,
                &mut framebuffer,
                &mut self.tracker,
                usize::from(self.drawn_once),
            )
            .unwrap();
        self.drawn_once |= damage.is_some();
        damage.is_some()
    }
}

/// A frame asked for, a redraw check as the loop makes it, and whether the monitor drew
/// anything and whether the frame was given.
fn ask_and_check(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    session: &ExtImageCopyCaptureSessionV1,
    buffer: &wl_buffer::WlBuffer,
    screen: &mut Screen,
) -> (bool, bool) {
    let (told, frame) = ask(koema_comp, c, session, buffer, (W as i32, H as i32));
    let drew = screen.check(koema_comp);
    koema_comp.roundtrip(c);
    let ready = told.lock().unwrap().ready;
    // the portal destroys the frame, then asks for the next
    frame.destroy();
    koema_comp.roundtrip(c);
    (drew, ready)
}

#[test]
fn a_screen_at_rest_gives_one_frame_and_nothing_is_drawn_for_the_next_asks() {
    let mut koema_comp = Headless::new();
    let _app = orange_window(&mut koema_comp);
    let mut c = portal(&mut koema_comp);
    let (_, session) = session(&mut koema_comp, &mut c, Options::empty());
    let (fd, buffer) = buffer_for(&c, W, H);
    let mut screen = Screen::new(&koema_comp);
    // a session's first frame is taken at once
    assert_eq!(
        ask_and_check(&mut koema_comp, &mut c, &session, &buffer, &mut screen),
        (true, true)
    );
    assert_eq!(copied(&fd, W as i32, 150, 350), (255, 128, 0));
    // nothing moves: each ask brings a check that draws nothing, and no frame
    for round in 0..3 {
        assert_eq!(
            ask_and_check(&mut koema_comp, &mut c, &session, &buffer, &mut screen),
            (false, false),
            "round {round}"
        );
    }
}

#[test]
fn a_change_on_the_screen_gives_exactly_one_frame() {
    let mut koema_comp = Headless::new();
    let mut app = orange_window(&mut koema_comp);
    let mut c = portal(&mut koema_comp);
    let (_, session) = session(&mut koema_comp, &mut c, Options::empty());
    let (fd, buffer) = buffer_for(&c, W, H);
    let mut screen = Screen::new(&koema_comp);
    assert_eq!(
        ask_and_check(&mut koema_comp, &mut c, &session, &buffer, &mut screen),
        (true, true)
    );

    // asked while at rest: it waits
    let (waiting, frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    assert!(!screen.check(&mut koema_comp) && !waiting.lock().unwrap().ready);
    // the window commits a new picture
    let green = |_, _| [0, 255, 0, 255];
    let new = app.client.painted_buffer(&app.shm, 400, 300, Some(green));
    app.surface.attach(Some(&new), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    assert!(screen.check(&mut koema_comp));
    koema_comp.roundtrip(&mut c);
    assert!(waiting.lock().unwrap().ready);
    assert_eq!(copied(&fd, W as i32, 150, 350), (0, 255, 0));
    // that was the one: the next ask waits again
    frame.destroy();
    koema_comp.roundtrip(&mut c);
    assert_eq!(
        ask_and_check(&mut koema_comp, &mut c, &session, &buffer, &mut screen),
        (false, false)
    );
}

#[test]
fn the_pointer_moving_gives_a_frame_only_to_a_session_that_paints_it() {
    let mut koema_comp = Headless::new();
    koema_comp.state.cursor.draw(Some("koema-no-such-theme"), 24);
    koema_comp.motion(800.0, 500.0);
    let mut c = portal(&mut koema_comp);
    let (_, with) = session(&mut koema_comp, &mut c, Options::PaintCursors);
    let (_, without) = session(&mut koema_comp, &mut c, Options::empty());
    let (_fd, buffer) = buffer_for(&c, W, H);
    let mut screen = Screen::new(&koema_comp);
    for s in [&with, &without] {
        assert!(ask_and_check(&mut koema_comp, &mut c, s, &buffer, &mut screen).1);
    }
    let size = (W as i32, H as i32);
    let (told_with, _f1) = ask(&mut koema_comp, &mut c, &with, &buffer, size);
    let (told_without, _f2) = ask(&mut koema_comp, &mut c, &without, &buffer, size);
    koema_comp.motion(900.0, 600.0);
    assert!(screen.check(&mut koema_comp), "the pointer moved on the monitor");
    koema_comp.roundtrip(&mut c);
    assert!(told_with.lock().unwrap().ready, "the pointer is in its picture");
    assert!(!told_without.lock().unwrap().ready, "and not in the other's");
}

#[test]
fn the_first_frame_after_a_change_of_size_is_given_though_nothing_else_changed() {
    let mut koema_comp = Headless::new();
    let mut c = portal(&mut koema_comp);
    let (_, session) = session(&mut koema_comp, &mut c, Options::empty());
    let (_fd, buffer) = buffer_for(&c, W, H);
    let mut screen = Screen::new(&koema_comp);
    assert_eq!(
        ask_and_check(&mut koema_comp, &mut c, &session, &buffer, &mut screen),
        (true, true)
    );
    let mode = smithay::output::Mode {
        size: (1024, 576).into(),
        refresh: 60_000,
    };
    koema_comp
        .output
        .change_current_state(Some(mode), None, None, None);
    // the first ask fails with the new size told; the portal asks again, at rest
    let (failed, frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert_eq!(
        failed.lock().unwrap().failed,
        Some(FailureReason::BufferConstraints)
    );
    frame.destroy();
    let (_fd, small) = buffer_for(&c, 1024, 576);
    let (told, _frame) = ask(&mut koema_comp, &mut c, &session, &small, (1024, 576));
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
}

#[test]
fn a_monitor_turned_on_its_side_gives_the_picture_the_user_sees() {
    let mut koema_comp = Headless::new();
    let _app = orange_window(&mut koema_comp);
    let rotated = Some(smithay::utils::Transform::_90);
    koema_comp.output.change_current_state(None, rotated, None, None);
    let mut c = portal(&mut koema_comp);
    let (told, session) = session(&mut koema_comp, &mut c, Options::empty());
    assert_eq!(told.lock().unwrap().sizes, [(H, W)], "720 x 1280, not the mode's");
    let (fd, buffer) = buffer_for(&c, H, W);
    let (frame, _frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (H as i32, W as i32));
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    let frame = frame.lock().unwrap();
    assert!(frame.ready, "{frame:?}");
    assert_eq!(frame.transform, Some(0), "nothing for the portal to turn");
    // the window is where the user sees it
    assert_eq!(copied(&fd, H as i32, 150, 350), (255, 128, 0));
    assert_ne!(copied(&fd, H as i32, 600, 1000), (255, 128, 0));
}

#[test]
fn a_monitor_that_changes_its_size_is_told_again_and_the_frame_waiting_fails() {
    let mut koema_comp = Headless::new();
    let mut c = portal(&mut koema_comp);
    let (told, session) = session(&mut koema_comp, &mut c, Options::empty());
    let (_fd, buffer) = buffer_for(&c, W, H);
    let (frame, _frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    let mode = smithay::output::Mode {
        size: (1024, 576).into(),
        refresh: 60_000,
    };
    koema_comp
        .output
        .change_current_state(Some(mode), None, None, None);
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert_eq!(told.lock().unwrap().sizes, [(W, H), (1024, 576)]);
    assert_eq!(told.lock().unwrap().dones, 2);
    assert_eq!(
        frame.lock().unwrap().failed,
        Some(FailureReason::BufferConstraints)
    );
}

#[test]
fn locked_nothing_of_the_session_is_given_and_the_frame_waits_for_the_unlock() {
    let mut koema_comp = Headless::new();
    let _app = orange_window(&mut koema_comp);
    let mut c = portal(&mut koema_comp);
    let (_, session) = session(&mut koema_comp, &mut c, Options::empty());
    let (fd, buffer) = buffer_for(&c, W, H);
    let size = (W as i32, H as i32);

    // asked, then the lock comes
    let (waiting, frame) = ask(&mut koema_comp, &mut c, &session, &buffer, size);
    let mut screen = koema_comp.lock_session();
    koema_comp.roundtrip(&mut c);
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    {
        let told = waiting.lock().unwrap();
        assert!(!told.ready && told.failed.is_none(), "it waits: {told:?}");
    }
    assert_eq!(copied(&fd, size.0, 150, 350), (0, 0, 0), "nothing was written");

    // a new frame while locked waits as well
    frame.destroy();
    let (late, _late) = ask(&mut koema_comp, &mut c, &session, &buffer, size);
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert!(!late.lock().unwrap().ready && late.lock().unwrap().failed.is_none());
    assert_eq!(copied(&fd, size.0, 150, 350), (0, 0, 0));

    // the unlock: the next redraw gives the picture of the session, not of the lock screen
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert!(late.lock().unwrap().ready);
    assert_eq!(copied(&fd, size.0, 150, 350), (255, 128, 0));
}

#[test]
fn a_monitor_that_goes_away_stops_the_session() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let mut c = portal(&mut koema_comp);
    let (told, session) = session(&mut koema_comp, &mut c, Options::empty());
    let (_fd, buffer) = buffer_for(&c, W, H);
    let (frame, _frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    koema_comp.state.remove_output(&output);
    koema_comp.roundtrip(&mut c);
    assert!(told.lock().unwrap().stopped);
    assert_eq!(frame.lock().unwrap().failed, Some(FailureReason::Stopped));
}

/// A shell bound to the sign, a portal with a session and a buffer.
fn sharing_setup(
    koema_comp: &mut Headless,
) -> (
    TestClient,
    TestClient,
    ExtImageCopyCaptureSessionV1,
    wl_buffer::WlBuffer,
    OwnedFd,
) {
    use koema_protocol::client::koema_shell_v1::KoemaShellV1;
    let mut shell = koema_comp.connect_shell();
    let _: KoemaShellV1 = shell.bind(16);
    koema_comp.roundtrip(&mut shell);
    let mut c = portal(koema_comp);
    let (_, session) = session(koema_comp, &mut c, Options::empty());
    let (fd, buffer) = buffer_for(&c, W, H);
    (shell, c, session, buffer, fd)
}

#[test]
fn the_sign_stays_on_with_the_screen_at_rest_and_goes_a_few_seconds_after_the_session() {
    use std::time::{Duration, Instant};

    let mut koema_comp = Headless::new();
    let (mut shell, mut c, session, buffer, _fd) = sharing_setup(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    // a frame waits: on
    let (_waiting, frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    koema_comp.state.tell_sharing(Instant::now());
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screen_sharing, [1]);
    screen.check(&mut koema_comp);
    frame.destroy();
    koema_comp.roundtrip(&mut c);

    // the screen at rest, the portal waiting for the next frame: 10 s later still on
    let (_waiting, _frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    koema_comp
        .state
        .tell_sharing(Instant::now() + Duration::from_secs(10));
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screen_sharing, [1], "told once");

    // the session ends: a few seconds later, not at once
    session.destroy();
    koema_comp.roundtrip(&mut c);
    koema_comp
        .state
        .tell_sharing(Instant::now() + Duration::from_secs(1));
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screen_sharing, [1]);
    koema_comp
        .state
        .tell_sharing(Instant::now() + Duration::from_secs(10));
    koema_comp.roundtrip(&mut shell);
    // (the roundtrip tells again with the real clock, which may turn it on once more)
    assert_eq!(shell.events.screen_sharing[..2], [1, 0]);
}

#[test]
fn a_timer_ends_the_sign_with_nothing_else_happening() {
    use smithay::reexports::calloop::EventLoop;
    use std::time::{Duration, Instant};

    let mut koema_comp = Headless::new();
    let (mut shell, mut c, session, buffer, _fd) = sharing_setup(&mut koema_comp);
    let mut event_loop: EventLoop<'static, koema_comp::State> = EventLoop::try_new().unwrap();
    koema_comp.state.loop_handle = Some(event_loop.handle());
    let (_told, _frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    draw(&mut koema_comp);
    session.destroy();
    koema_comp.roundtrip(&mut c);
    // the last picture was given 2.9 s ago
    koema_comp.state.last_capture = Some(Instant::now() - Duration::from_millis(2900));
    koema_comp.state.tell_sharing(Instant::now());
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screen_sharing, [1]);
    event_loop
        .dispatch(Duration::from_millis(500), &mut koema_comp.state)
        .unwrap();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screen_sharing, [1, 0]);
}

#[test]
fn locked_the_sign_is_off_and_on_again_with_the_frame_given_after_the_unlock() {
    use std::time::Instant;

    let mut koema_comp = Headless::new();
    let _app = orange_window(&mut koema_comp);
    let (mut shell, mut c, session, buffer, _fd) = sharing_setup(&mut koema_comp);
    let (told, _frame) = ask(&mut koema_comp, &mut c, &session, &buffer, (W as i32, H as i32));
    koema_comp.state.tell_sharing(Instant::now());
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screen_sharing, [1]);

    let mut screen = koema_comp.lock_session();
    koema_comp.roundtrip(&mut c);
    draw(&mut koema_comp);
    koema_comp.state.tell_sharing(Instant::now());
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        shell.events.screen_sharing,
        [1, 0],
        "nothing is given while locked"
    );

    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert!(told.lock().unwrap().ready);
    koema_comp.state.tell_sharing(Instant::now());
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.screen_sharing, [1, 0, 1]);
}
