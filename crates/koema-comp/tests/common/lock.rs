//! A lock screen: a client of `ext-session-lock-v1` with one lock surface on the first monitor.

use std::sync::{Arc, Mutex};

use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    protocol::{wl_compositor, wl_seat, wl_shm, wl_surface},
};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1},
    ext_session_lock_v1::{self, ExtSessionLockV1},
};

use super::{Events, Headless, TestClient};
use koema_comp::ClientState;

/// What a client was told, in order.
pub type Told = Arc<Mutex<Vec<&'static str>>>;

pub fn told(told: &Told) -> Vec<&'static str> {
    told.lock().unwrap().clone()
}

/// The size of the latest lock surface configure, and its serial.
type Configured = Arc<Mutex<Option<(u32, u32, u32)>>>;

pub struct LockScreen {
    pub client: TestClient,
    pub lock: ExtSessionLockV1,
    /// `locked` and `finished`, as they came.
    pub told: Told,
    /// Its lock surface on the first monitor, once [`Headless::show_lock_surface`] made it.
    pub surface: Option<wl_surface::WlSurface>,
    /// The size Koema Comp asked of that surface.
    pub size: (u32, u32),
}

impl Headless {
    /// A new client, marked as the lock screen Koema Comp started, asks for the lock, with a
    /// keyboard to hear the password, and shows nothing yet.
    pub fn ask_for_lock(&mut self) -> LockScreen {
        let mut client = self.connect_with(ClientState {
            is_locker: true,
            ..Default::default()
        });
        let seat: wl_seat::WlSeat = client.bind(9);
        seat.get_keyboard(&client.qh, ());
        seat.get_pointer(&client.qh, ());
        let manager: ExtSessionLockManagerV1 = client.bind(1);
        let told = Told::default();
        let lock = manager.lock(&client.qh, told.clone());
        self.roundtrip(&mut client);
        LockScreen {
            client,
            lock,
            told,
            surface: None,
            size: (0, 0),
        }
    }

    /// The lock screen draws its surface on the first monitor, at the size it is asked.
    pub fn show_lock_surface(&mut self, screen: &mut LockScreen) {
        let c = &mut screen.client;
        let compositor: wl_compositor::WlCompositor = c.bind(6);
        let shm: wl_shm::WlShm = c.bind(1);
        let output = c.bind_output(0);
        let surface = compositor.create_surface(&c.qh, ());
        let configured = Configured::default();
        let lock_surface = screen
            .lock
            .get_lock_surface(&surface, &output, &c.qh, configured.clone());
        self.roundtrip(c);
        let Some((serial, width, height)) = *configured.lock().unwrap() else {
            // of a lock screen Koema Comp refused
            return;
        };
        lock_surface.ack_configure(serial);
        let blue = |_, _| [255, 0, 0, 255];
        let buffer = c.painted_buffer(&shm, width as i32, height as i32, Some(blue));
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        self.roundtrip(c);
        screen.surface = Some(surface);
        screen.size = (width, height);
    }

    /// A lock screen with the session locked and its surface shown, told `locked` or not yet.
    pub fn lock_session(&mut self) -> LockScreen {
        let mut screen = self.ask_for_lock();
        self.show_lock_surface(&mut screen);
        screen
    }
}

impl Dispatch<ExtSessionLockV1, Told> for Events {
    fn event(
        _: &mut Self,
        _: &ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        told: &Told,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        told.lock().unwrap().push(match event {
            ext_session_lock_v1::Event::Locked => "locked",
            ext_session_lock_v1::Event::Finished => "finished",
            _ => "other",
        });
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, Configured> for Events {
    fn event(
        _: &mut Self,
        _: &ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        configured: &Configured,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            *configured.lock().unwrap() = Some((serial, width, height));
        }
    }
}

delegate_noop!(Events: ExtSessionLockManagerV1);
