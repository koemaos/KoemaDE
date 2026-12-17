//! "Koema Comp sem tela": explicit synchronisation (`linux-drm-syncobj-v1`). The timeline points an
//! app sets exist only with a card, so the wait is tested with points of the test's own, made of
//! an `eventfd`; the hook is the one the real session puts on every surface. What only the card
//! shows (the global on the card, the games) is not here.

mod common;

use std::{
    fs::File,
    io,
    os::fd::OwnedFd,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use koema_comp::{
    State,
    animation::Clock,
    explicit_sync::{SyncPoint, watch_surface},
    render::BackgroundEffects,
};
use rustix::event::{EventfdFlags, eventfd};
use smithay::{
    backend::{drm::DrmDeviceFd, renderer::utils::with_renderer_surface_state},
    input::keyboard::Keycode,
    reexports::calloop::EventLoop,
    utils::DeviceFd,
};
use wayland_client::protocol::wl_buffer::WlBuffer;

use common::*;

/// A point of a timeline of the test's own: signalled when its flag is set, and its `eventfd`
/// readable when it `arrives`.
#[derive(Clone)]
struct Point {
    signaled: Arc<AtomicBool>,
    /// `None`: a point that cannot be waited for.
    eventfd: Option<Arc<OwnedFd>>,
}

impl Point {
    fn pending() -> Self {
        let fd = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).unwrap();
        Self {
            signaled: Arc::default(),
            eventfd: Some(Arc::new(fd)),
        }
    }

    fn signaled() -> Self {
        Self {
            signaled: Arc::new(AtomicBool::new(true)),
            ..Self::pending()
        }
    }

    fn without_eventfd() -> Self {
        Self {
            signaled: Arc::default(),
            eventfd: None,
        }
    }

    /// What the app's GPU does when it is done drawing.
    fn arrives(&self) {
        self.signaled.store(true, Ordering::SeqCst);
        if let Some(fd) = &self.eventfd {
            rustix::io::write(fd, &1u64.to_ne_bytes()).unwrap();
        }
    }

    fn is_signalled(&self) -> bool {
        self.signaled.load(Ordering::SeqCst)
    }

    /// The holders of the `eventfd`: the test's, and the loop's while it waits.
    fn holders(&self) -> usize {
        Arc::strong_count(self.eventfd.as_ref().unwrap())
    }
}

impl SyncPoint for Point {
    fn is_signaled(&self) -> bool {
        self.is_signalled()
    }

    fn eventfd(&self) -> io::Result<Arc<OwnedFd>> {
        self.eventfd
            .clone()
            .ok_or_else(|| io::Error::other("a point nobody can wait for"))
    }

    fn signal(&self) -> io::Result<()> {
        self.signaled.store(true, Ordering::SeqCst);
        Ok(())
    }
}

type Points = Option<(Point, Option<Point>)>;

/// An app whose surface Koema Comp watches, as it does every surface of the real session; each
/// commit of it is given the points `next` holds.
struct Watched {
    app: App,
    next: Arc<Mutex<Points>>,
}

struct Bench {
    koema_comp: Headless,
    event_loop: EventLoop<'static, State>,
}

impl Bench {
    fn new() -> Self {
        let mut koema_comp = Headless::new();
        let event_loop = EventLoop::try_new().unwrap();
        koema_comp.state.loop_handle = Some(event_loop.handle());
        Self {
            koema_comp,
            event_loop,
        }
    }

    fn app(&mut self, width: i32, height: i32) -> Watched {
        let app = self.koema_comp.open_app(width, height);
        let next = Arc::new(Mutex::new(None));
        let slot = next.clone();
        watch_surface(
            &self.koema_comp.server_surface(&app.client, &app.surface),
            move |_| slot.lock().unwrap().take(),
        );
        Watched { app, next }
    }

    /// One turn of the event loop, as the real session's, without waiting.
    fn run_loop(&mut self) {
        self.event_loop
            .dispatch(Duration::ZERO, &mut self.koema_comp.state)
            .unwrap();
    }

    /// The size of what `watched` shows, from the commit last applied.
    fn shown(&self, watched: &Watched) -> (i32, i32) {
        let surface = self
            .koema_comp
            .server_surface(&watched.app.client, &watched.app.surface);
        let size = with_renderer_surface_state(&surface, |state| state.surface_size())
            .flatten()
            .expect("a buffer");
        (size.w, size.h)
    }
}

impl Watched {
    /// Commits a width x height buffer with `points`.
    fn commit(&mut self, bench: &mut Bench, width: i32, height: i32, points: Points) -> WlBuffer {
        *self.next.lock().unwrap() = points;
        let buffer = self.app.client.shm_buffer(&self.app.shm, width, height);
        self.app.surface.attach(Some(&buffer), 0, 0);
        self.app.surface.commit();
        bench.koema_comp.roundtrip(&mut self.app.client);
        buffer
    }

    /// As an app closes a window.
    fn close(&mut self, bench: &mut Bench) {
        self.app.toplevel.destroy();
        self.app.xdg_surface.destroy();
        self.app.surface.destroy();
        bench.koema_comp.roundtrip(&mut self.app.client);
    }
}

fn offers_explicit_sync(c: &TestClient) -> bool {
    c.events
        .globals
        .iter()
        .any(|(_, interface, _)| interface == "wp_linux_drm_syncobj_manager_v1")
}

#[test]
fn a_commit_waits_for_its_acquire_point_and_is_applied_when_it_arrives() {
    let mut bench = Bench::new();
    let mut app = bench.app(100, 100);
    assert_eq!(bench.shown(&app), (100, 100));

    let (acquire, release) = (Point::pending(), Point::pending());
    app.commit(
        &mut bench,
        200,
        150,
        Some((acquire.clone(), Some(release.clone()))),
    );
    bench.run_loop();
    assert_eq!(bench.shown(&app), (100, 100), "its point has not arrived");

    // what asks for a redraw when a client talks (`dispatch_clients`) is not here
    bench.koema_comp.state.redraw_queued = false;
    acquire.arrives();
    bench.run_loop();
    assert_eq!(bench.shown(&app), (200, 150));
    assert!(bench.koema_comp.state.redraw_queued, "what was held is drawn");
    // the buffer is not released yet: it is the one shown, and Smithay signals the point when it goes
    assert!(!release.is_signalled());
}

#[test]
fn other_apps_go_on_while_a_commit_is_held_and_the_ones_behind_it_wait_for_it() {
    let mut bench = Bench::new();
    let (mut held, mut other) = (bench.app(100, 100), bench.app(120, 120));

    let acquire = Point::pending();
    held.commit(
        &mut bench,
        200,
        150,
        Some((acquire.clone(), Some(Point::pending()))),
    );
    other.commit(
        &mut bench,
        300,
        200,
        Some((Point::signaled(), Some(Point::pending()))),
    );
    assert_eq!(bench.shown(&other), (300, 200), "another app's commit is applied");
    assert_eq!(bench.shown(&held), (100, 100));

    // a commit of the same surface after it keeps the order the app drew them in
    held.commit(&mut bench, 250, 160, None);
    assert_eq!(bench.shown(&held), (100, 100));

    acquire.arrives();
    bench.run_loop();
    assert_eq!(bench.shown(&held), (250, 160), "both, in order");
}

#[test]
fn a_point_that_arrived_holds_nothing() {
    let mut bench = Bench::new();
    let mut app = bench.app(100, 100);
    app.commit(
        &mut bench,
        200,
        150,
        Some((Point::signaled(), Some(Point::pending()))),
    );
    assert_eq!(bench.shown(&app), (200, 150));
}

#[test]
fn a_point_that_cannot_be_waited_for_never_holds_a_commit() {
    let mut bench = Bench::new();
    let mut app = bench.app(100, 100);
    app.commit(
        &mut bench,
        200,
        150,
        Some((Point::without_eventfd(), Some(Point::pending()))),
    );
    assert_eq!(
        bench.shown(&app),
        (200, 150),
        "a frame too early is better than a frozen app"
    );

    // nor without an event loop to wait in
    bench.koema_comp.state.loop_handle = None;
    app.commit(
        &mut bench,
        220,
        170,
        Some((Point::pending(), Some(Point::pending()))),
    );
    assert_eq!(bench.shown(&app), (220, 170));
}

#[test]
fn a_window_closed_with_a_commit_held_signals_its_release_point_and_leaves_the_loop() {
    let mut bench = Bench::new();
    let mut app = bench.app(100, 100);
    let (acquire, release) = (Point::pending(), Point::pending());
    app.commit(
        &mut bench,
        200,
        150,
        Some((acquire.clone(), Some(release.clone()))),
    );
    assert_eq!(acquire.holders(), 2, "the loop waits for the point");
    assert!(!release.is_signalled());

    app.close(&mut bench);
    bench.run_loop();
    assert!(
        release.is_signalled(),
        "Smithay drops the held commit with its point unsignalled"
    );
    assert_eq!(acquire.holders(), 1, "nothing waits for the point any more");

    // the point arriving later finds nobody
    acquire.arrives();
    bench.run_loop();
}

#[test]
fn an_app_that_goes_away_with_a_commit_held_leaves_nothing_behind() {
    let mut bench = Bench::new();
    let mut app = bench.app(100, 100);
    let (acquire, release) = (Point::pending(), Point::pending());
    app.commit(
        &mut bench,
        200,
        150,
        Some((acquire.clone(), Some(release.clone()))),
    );
    assert_eq!(acquire.holders(), 2);

    drop(app);
    bench.koema_comp.dispatch();
    bench.run_loop();
    assert!(release.is_signalled());
    assert_eq!(acquire.holders(), 1);
}

#[test]
fn a_commit_applied_in_time_keeps_its_release_point_for_smithay_to_signal() {
    let mut bench = Bench::new();
    let mut app = bench.app(100, 100);
    let (acquire, release) = (Point::pending(), Point::pending());
    app.commit(
        &mut bench,
        200,
        150,
        Some((acquire.clone(), Some(release.clone()))),
    );
    acquire.arrives();
    bench.run_loop();

    // the window closes after its commit was applied: nothing of Koema Comp's is left to signal
    app.close(&mut bench);
    bench.run_loop();
    assert!(!release.is_signalled());
}

#[test]
fn explicit_sync_is_offered_only_where_it_is_asked_for_and_the_card_can_wait() {
    // the window mode and a session whose card was not asked: nothing is announced
    let mut koema_comp = Headless::new();
    let c = koema_comp.connect();
    assert!(!koema_comp.state.explicit_sync_offered());
    assert!(!offers_explicit_sync(&c));

    // a card that cannot wait on a point with an eventfd (here, a file that is no card)
    let device = DrmDeviceFd::new(DeviceFd::from(OwnedFd::from(File::open("/dev/null").unwrap())));
    assert!(!koema_comp.state.create_syncobj_global(device.clone()));
    let c = koema_comp.connect();
    assert!(!koema_comp.state.explicit_sync_offered());
    assert!(!offers_explicit_sync(&c));

    // the card can: every app is offered it, XWayland among them, since Koema Comp filters no client
    koema_comp.state.offer_syncobj(device);
    let c = koema_comp.connect();
    assert!(koema_comp.state.explicit_sync_offered());
    assert!(offers_explicit_sync(&c));
    assert!(
        c.events
            .globals
            .iter()
            .any(|(_, interface, version)| interface == "wp_linux_drm_syncobj_manager_v1" && *version == 1)
    );
}

#[test]
fn the_surfaces_of_a_session_that_offers_it_work_as_before_for_apps_that_do_not_use_it() {
    let mut koema_comp = Headless::new();
    let device = DrmDeviceFd::new(DeviceFd::from(OwnedFd::from(File::open("/dev/null").unwrap())));
    koema_comp.state.offer_syncobj(device);
    let mut app = koema_comp.open_app(100, 100);
    let buffer = app.client.shm_buffer(&app.shm, 180, 140);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(koema_comp.geometry(&app).size, (180, 140).into());
}

// What the replaced buffer's release point depends on is the buffer being let go (Smithay signals
// the point and sends `wl_buffer.release` in the same `Drop`): these check that Koema Comp lets go of
// the buffer of a surface that is hidden, closed or not drawn, after a frame drew it.

const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
/// The middle of the minimise button of a 400x300 framed window at (100, 100).
const MINIMIZE: (f64, f64) = (100.0 + 400.0 - 2.0 * 46.0 - 23.0, 116.0);

/// Draws a frame with a window's first buffer, runs `hide`, draws another frame if `drawing`,
/// then gives the window a second buffer (unless `hide` closed it) and says whether the first
/// was released.
fn first_buffer_is_released(hide: impl FnOnce(&mut Headless, &mut App) -> bool, drawing: bool) -> bool {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&app, 100, 100);
    let first = app.client.shm_buffer(&app.shm, 400, 300);
    app.surface.attach(Some(&first), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    // a clock once the window is open, so that one that closes or minimises is kept for its
    // animation, as in the session
    koema_comp.state.clock = Clock::Fixed(Duration::from_millis(1000));
    let (mut effects, mut renderer) = (BackgroundEffects::default(), software_renderer());
    let event_loop: EventLoop<'static, State> = EventLoop::try_new().unwrap();
    // a frame as the session draws it: the check that follows it is what starts the animations
    let mut frame = |koema_comp: &mut Headless| {
        render(koema_comp, &mut effects, &mut renderer);
        let output = koema_comp.output.clone();
        koema_comp
            .state
            .after_redraw_check(&event_loop.handle(), &output, true, Instant::now());
    };
    frame(&mut koema_comp);

    let closed = hide(&mut koema_comp, &mut app);
    if drawing {
        frame(&mut koema_comp);
    }
    if !closed {
        let second = app.client.shm_buffer(&app.shm, 400, 300);
        app.surface.attach(Some(&second), 0, 0);
        app.surface.commit();
    }
    koema_comp.roundtrip(&mut app.client);
    app.client.events.released_buffers.contains(&first)
}

#[test]
fn a_replaced_buffer_is_released() {
    assert!(first_buffer_is_released(|_, _| false, true));
}

#[test]
fn the_buffer_of_a_minimised_window_is_released_when_the_app_replaces_it() {
    assert!(first_buffer_is_released(
        |koema_comp, app| {
            let window = koema_comp.window(app);
            koema_comp.click(MINIMIZE.0, MINIMIZE.1);
            koema_comp.roundtrip(&mut app.client);
            assert!(koema_comp.state.is_minimized(&window));
            assert_eq!(koema_comp.state.minimizing_windows(), 1, "on its way to its icon");
            false
        },
        true
    ));
}

#[test]
fn the_buffer_of_a_window_on_another_area_de_trabalho_is_released_when_the_app_replaces_it() {
    assert!(first_buffer_is_released(
        |koema_comp, _| {
            koema_comp.chord(&NEW_WORKSPACE);
            false
        },
        true
    ));
}

#[test]
fn the_buffer_is_released_with_the_monitors_off_or_the_session_not_drawing() {
    assert!(first_buffer_is_released(
        |koema_comp, _| {
            koema_comp.state.power_off_monitors().unwrap();
            assert!(koema_comp.state.monitors_off());
            false
        },
        false
    ));
}

#[test]
fn the_buffer_of_a_closed_window_is_released_without_another_frame_being_drawn() {
    // the frame before it closed keeps the window for its closing animation; no frame follows
    assert!(first_buffer_is_released(
        |koema_comp, app| {
            if let Some(decoration) = app.decoration.take() {
                decoration.destroy();
            }
            app.toplevel.destroy();
            app.xdg_surface.destroy();
            app.surface.destroy();
            koema_comp.roundtrip(&mut app.client);
            assert_eq!(
                koema_comp.state.closing_windows(),
                1,
                "its closing animation keeps it"
            );
            true
        },
        false
    ));
}
