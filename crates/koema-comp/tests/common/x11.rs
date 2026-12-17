//! X11 test apps, connected to the XWayland a headless Koema Comp starts. XWayland is a real
//! process, so here Koema Comp runs in a calloop loop and waits are bounded by a deadline instead
//! of a fixed number of dispatches. An X11 app always connects to Koema Comp's own display, never
//! to the `DISPLAY` of the environment.

use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use koema_comp::{State, window::WindowElement};
use smithay::{
    backend::renderer::utils::with_renderer_surface_state, reexports::calloop::EventLoop,
    wayland::seat::WaylandFocus,
};
use x11rb::{
    COPY_DEPTH_FROM_PARENT,
    connection::Connection,
    protocol::{
        Event,
        xproto::{AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, Window, WindowClass},
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::Headless;

/// The size X11 test apps open at.
pub const X11_APP_SIZE: (i32, i32) = (300, 200);

/// A headless Koema Comp whose XWayland is running.
pub struct XHeadless {
    pub headless: Headless,
    pub event_loop: EventLoop<'static, State>,
}

impl Deref for XHeadless {
    type Target = Headless;

    fn deref(&self) -> &Headless {
        &self.headless
    }
}

impl DerefMut for XHeadless {
    fn deref_mut(&mut self) -> &mut Headless {
        &mut self.headless
    }
}

/// Fails the test, saying what to install, when XWayland is not where the tests run.
pub fn assert_xwayland_installed() {
    let found = std::process::Command::new("Xwayland")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    assert!(
        found.is_ok(),
        "XWayland is missing: install the `xorg-xwayland` package to run the X11 tests"
    );
}

impl XHeadless {
    pub fn new() -> Self {
        assert_xwayland_installed();
        let mut koema_comp = Self {
            headless: Headless::new(),
            event_loop: EventLoop::try_new().unwrap(),
        };
        let handle = koema_comp.event_loop.handle();
        koema_comp.state.start_xwayland(handle);
        koema_comp.pump_until("XWayland to be ready", |k| k.state.xwm.is_some());
        koema_comp
    }

    /// One turn of Koema Comp's loop: XWayland's events, the clients' requests, and frame
    /// callbacks as after a drawn frame, which XWayland waits for before it draws again.
    pub fn pump(&mut self) {
        self.event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut self.headless.state)
            .unwrap();
        self.headless.dispatch();
        let output = self.headless.output.clone();
        self.headless
            .state
            .send_frame_callbacks(&output, true, Instant::now());
    }

    pub fn pump_until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            self.pump();
        }
    }

    /// Runs `f` on its own thread while Koema Comp keeps running: an X11 request that waits for
    /// a reply may need Koema Comp to answer XWayland first.
    pub fn run<T: Send + 'static>(&mut self, f: impl FnOnce() -> T + Send + 'static) -> T {
        let thread = thread::spawn(f);
        self.pump_until("the X11 app", |_| thread.is_finished());
        thread.join().unwrap()
    }

    /// Koema Comp's X11 display, as `DISPLAY` names it.
    pub fn display(&self) -> String {
        format!(":{}", self.state.x_display().expect("XWayland is running"))
    }

    /// Connects an X11 app and maps one window titled `title`, waiting until Koema Comp shows it.
    /// With `accepts_close` the app lists `WM_DELETE_WINDOW`, so it is asked to close instead
    /// of being destroyed.
    pub fn open_x11_app(&mut self, title: &'static str, accepts_close: bool) -> X11App {
        self.open_x11_app_with(title, accepts_close, |_, _| {})
    }

    /// [`open_x11_app`](Self::open_x11_app) for an app that asks for no frame from the window
    /// manager (Motif hints), as one that draws its own.
    pub fn open_x11_app_without_frame(&mut self, title: &'static str) -> X11App {
        self.open_x11_app_with(title, false, |conn, window| {
            // flags: decorations given; decorations: none
            let hints = intern(conn, "_MOTIF_WM_HINTS");
            conn.change_property32(PropMode::REPLACE, window, hints, hints, &[2, 0, 0, 0, 0])
                .unwrap();
        })
    }

    /// Like [`open_x11_app`](Self::open_x11_app), calling `setup` on the window right before
    /// it is mapped.
    pub fn open_x11_app_with(
        &mut self,
        title: &'static str,
        accepts_close: bool,
        setup: impl FnOnce(&RustConnection, Window) + Send + 'static,
    ) -> X11App {
        let app = self.open_x11_app_where_koema_comp_puts_it(title, accepts_close, setup);
        // the tests were written for a window at the corner of the monitor: where Koema Comp puts
        // a new window is tested on its own (`window_opening.rs`)
        if let Some(window) = self.x11_window(&app).filter(|w| !w.is_override_redirect()) {
            self.state.relocate_window(&window, (0, 0).into());
        }
        app
    }

    /// Like [`open_x11_app_with`](Self::open_x11_app_with), the window where Koema Comp put it.
    pub fn open_x11_app_where_koema_comp_puts_it(
        &mut self,
        title: &'static str,
        accepts_close: bool,
        setup: impl FnOnce(&RustConnection, Window) + Send + 'static,
    ) -> X11App {
        let app = self.map_x11_app_with(title, accepts_close, setup);
        // the surface comes before XWayland's first buffer on it, and without that buffer the
        // window is neither drawn nor hit by the pointer
        self.pump_until("the X11 window to be shown", |k| {
            k.x11_window(&app)
                .and_then(|w| w.wl_surface().map(|s| s.into_owned()))
                .and_then(|s| with_renderer_surface_state(&s, |state| state.buffer().is_some()))
                .unwrap_or(false)
        });
        app
    }

    /// Like [`open_x11_app_with`](Self::open_x11_app_with), without waiting for Koema Comp to
    /// show the window: it may not.
    pub fn map_x11_app_with(
        &mut self,
        title: &'static str,
        accepts_close: bool,
        setup: impl FnOnce(&RustConnection, Window) + Send + 'static,
    ) -> X11App {
        let display = self.display();
        let (conn, window) = self.run(move || {
            let (conn, screen) = x11rb::connect(Some(&display)).unwrap();
            let root = conn.setup().roots[screen].root;
            let window = conn.generate_id().unwrap();
            let events = EventMask::KEY_PRESS
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::STRUCTURE_NOTIFY
                | EventMask::FOCUS_CHANGE;
            let (width, height) = X11_APP_SIZE;
            conn.create_window(
                COPY_DEPTH_FROM_PARENT,
                window,
                root,
                0,
                0,
                width as u16,
                height as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                // with content XWayland commits a buffer, and the window gets its surface
                &CreateWindowAux::new()
                    .background_pixel(0xff0000)
                    .event_mask(events),
            )
            .unwrap();
            conn.change_property8(
                PropMode::REPLACE,
                window,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                title.as_bytes(),
            )
            .unwrap();
            // instance, then class
            conn.change_property8(
                PropMode::REPLACE,
                window,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                b"koema-x11-test\0KoemaX11Test\0",
            )
            .unwrap();
            if accepts_close {
                let protocols = intern(&conn, "WM_PROTOCOLS");
                let delete = intern(&conn, "WM_DELETE_WINDOW");
                conn.change_property32(PropMode::REPLACE, window, protocols, AtomEnum::ATOM, &[delete])
                    .unwrap();
            }
            setup(&conn, window);
            conn.map_window(window).unwrap();
            conn.flush().unwrap();
            (Arc::new(conn), window)
        });
        X11App {
            conn,
            window,
            events: Vec::new(),
        }
    }

    /// Koema Comp's window for `app`, while it is in the space.
    pub fn x11_window(&self, app: &X11App) -> Option<WindowElement> {
        self.state
            .space
            .elements()
            .find(|w| w.x11_surface().is_some_and(|s| s.window_id() == app.window))
            .cloned()
    }

    /// Pumps until `app` has received an event that `wanted` matches.
    pub fn wait_for_event(&mut self, app: &mut X11App, what: &str, wanted: impl Fn(&Event) -> bool) {
        self.pump_until(what, |_| app.poll().iter().any(&wanted));
    }
}

/// The window manager told the app its window's place and size on the screen, `(x, y, width,
/// height)`. Only its synthetic ConfigureNotify has the place on the screen; XWayland's own is
/// relative to the frame window the app's window is in.
pub fn told(e: &Event, rect: (i16, i16, u16, u16)) -> bool {
    const SENT_EVENT: u8 = 0x80;
    matches!(e, Event::ConfigureNotify(c)
        if c.response_type & SENT_EVENT != 0 && (c.x, c.y, c.width, c.height) == rect)
}

pub fn intern(conn: &RustConnection, name: &str) -> u32 {
    conn.intern_atom(false, name.as_bytes())
        .unwrap()
        .reply()
        .unwrap()
        .atom
}

/// An X11 app with one window. Dropped, it disconnects and XWayland gives its window ids to
/// the next app that connects, while Smithay may still be sending requests for the old window
/// (taking it out of its frame): they would hit the new app's window, unmapped and moved.
#[must_use = "dropping it closes the app; keep it while another app opens"]
pub struct X11App {
    pub conn: Arc<RustConnection>,
    pub window: Window,
    /// The events received so far, oldest first.
    pub events: Vec<Event>,
}

impl X11App {
    /// Reads the events XWayland has sent, without waiting.
    pub fn poll(&mut self) -> &[Event] {
        while let Some(event) = self.conn.poll_for_event().unwrap() {
            self.events.push(event);
        }
        &self.events
    }
}
