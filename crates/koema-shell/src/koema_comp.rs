//! Koema Comp's protocols, spoken on GTK's own Wayland connection with one registry and one queue
//! for the whole shell: the window list (`wlr-foreign-toplevel-management`), the Áreas de
//! Trabalho ([`workspaces`]) and the Protocolo Koema (`koema_shell_v1` and the Efeitos de
//! Fundo). It is the real source of the open apps, of the Ilha's Áreas de Trabalho, of the
//! Desfoque, of Koema Comp's configuration errors, and of the keyboard's layouts and each monitor's
//! serial ([`koema_shell::keyboard_and_monitors`]); their views, in `bar/apps.rs`,
//! `island_bars/workspaces.rs`, `blur.rs` and `errors.rs`, read what it received and send their
//! requests through it.

use std::{cell::RefCell, os::fd::AsRawFd, rc::Rc};

use gdk4_wayland::prelude::WaylandSurfaceExtManual;
use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_config::{FileError, koema_comp::MonitorId};
use koema_protocol::client::{
    koema_effects_manager_v1::{self, KoemaEffectsManagerV1},
    koema_surface_effects_v1::KoemaSurfaceEffectsV1,
    koema_toplevel_capture_v1::{self, KoemaToplevelCaptureV1},
};
use koema_shell::{
    apps::Window,
    keyboard_and_monitors::Told,
    workspaces::{areas_asking, on_monitor, on_visible_areas},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::WlBuffer, wl_output::WlOutput, wl_registry::WlRegistry, wl_seat::WlSeat, wl_shm,
        wl_shm_pool::WlShmPool, wl_surface::WlSurface,
    },
};
pub use wayland_protocols::ext::workspace::v1::client::ext_workspace_handle_v1::ExtWorkspaceHandleV1 as Area;
pub use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1 as Handle;
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1 as handle,
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
};

mod workspaces;

pub use workspaces::koema_shell_v1::{CaptureKind, CaptureTarget, RecordingEnd};

pub type ListedWindow = Window<Handle, WlOutput>;

type OnDispatch = Box<dyn Fn(bool)>;
type OnChange = Box<dyn Fn()>;

/// The shell's connection to Koema Comp's protocols.
pub struct KoemaComp {
    conn: Connection,
    queue: RefCell<EventQueue<Received>>,
    pub received: RefCell<Received>,
    /// GTK's seat, which activation names.
    pub seat: WlSeat,
    /// Koema Comp offers the window list, the Área list and `koema_shell_v1`, all three of which the
    /// open apps need.
    pub lists: bool,
    /// The Efeitos de Fundo, with the queue their objects are made on; none when Koema Comp offers
    /// no Desfoque to this connection (a shell started by hand).
    pub effects: Option<(KoemaEffectsManagerV1, QueueHandle<Received>)>,
    /// The Efeitos de Fundo offer the Vidro Líquido too (version 2); without it, a Tema's glass
    /// goes as its Desfoque.
    pub glass: bool,
    /// And the tone of what the Desfoque shows (version 3); without it, a Tema's luminosity and
    /// saturation are not asked for and the Desfoque is drawn as it always was.
    pub tone: bool,
    /// The Área list, bound with the window list.
    area_list: Option<workspaces::Manager>,
    /// `koema_shell_v1`, bound with the lists.
    shell: Option<workspaces::KoemaShellV1>,
    /// Shared memory, for the pictures of windows.
    shm: Option<wl_shm::WlShm>,
    /// The number of the last picture of a window asked for.
    captures: std::cell::Cell<u32>,
    /// Events [`catch_up`](Self::catch_up) took in, which the next dispatch reports as arrived.
    caught_up: std::cell::Cell<bool>,
    /// Called after each dispatch, told whether any event arrived.
    on_dispatch: RefCell<Vec<OnDispatch>>,
    /// Called after a dispatch that changed the keyboard's layouts, the one in force or a
    /// monitor's serial.
    on_keyboard_and_monitors: RefCell<Vec<OnChange>>,
}

impl KoemaComp {
    /// Binds what Koema Comp offers to GTK's connection and follows it from GLib's main loop.
    /// `None` without a Wayland display.
    pub fn start(display: &gdk::Display) -> Option<Rc<Self>> {
        let seat = display
            .default_seat()?
            .downcast_ref::<gdk4_wayland::WaylandSeat>()?
            .wl_seat()?;
        let display = display.downcast_ref::<gdk4_wayland::WaylandDisplay>()?;
        let conn =
            Connection::from_backend(wayland_client::Proxy::backend(&display.wl_display()?).upgrade()?);
        let (globals, mut queue) = registry_queue_init::<Received>(&conn).ok()?;
        let qh = queue.handle();
        let area_list = (globals.bind::<Manager, _, _>(&qh, 3..=3, ()).is_ok())
            .then(|| globals.bind::<workspaces::Manager, _, _>(&qh, 1..=1, ()).ok())
            .flatten();
        let shell = area_list
            .is_some()
            .then(|| {
                globals
                    .bind::<workspaces::KoemaShellV1, _, _>(&qh, 1..=21, ())
                    .ok()
            })
            .flatten();
        let lists = shell.is_some();
        let shm = globals.bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ()).ok();
        let effects: Option<KoemaEffectsManagerV1> = globals.bind(&qh, 1..=3, ()).ok();
        let mut received = Received::default();
        queue.roundtrip(&mut received).ok()?;
        // the windows open before this shell started
        received.open_at_start = received
            .windows
            .iter()
            .map(|l| l.pending.handle.clone())
            .collect();
        let glass = received.glass_offered && effects.as_ref().is_some_and(|e| e.version() >= 2);
        let tone = received.tone_offered && effects.as_ref().is_some_and(|e| e.version() >= 3);
        let effects = effects
            .filter(|_| received.blur_offered)
            .map(|manager| (manager, qh));

        let koema_comp = Rc::new(Self {
            conn,
            queue: RefCell::new(queue),
            received: RefCell::new(received),
            seat,
            lists,
            effects,
            glass,
            tone,
            area_list,
            shell,
            shm,
            captures: std::cell::Cell::new(0),
            caught_up: std::cell::Cell::new(false),
            on_dispatch: RefCell::default(),
            on_keyboard_and_monitors: RefCell::default(),
        });
        // GDK reads the socket in its own source, at the same priority, in the same turn of the
        // loop: the events for this queue are then already waiting in it
        let fd = koema_comp.conn.backend().poll_fd().as_raw_fd();
        let watched = koema_comp.clone();
        glib_unix::unix_fd_add_local(fd, glib::IOCondition::IN, move |_, _| {
            watched.dispatch();
            glib::ControlFlow::Continue
        });
        Some(koema_comp)
    }

    /// Makes each dispatch also call `then`, told whether any event arrived.
    pub fn on_dispatch(&self, then: impl Fn(bool) + 'static) {
        self.on_dispatch.borrow_mut().push(Box::new(then));
    }

    fn dispatch(&self) {
        let dispatched = {
            let mut queue = self.queue.borrow_mut();
            if let Some(guard) = queue.prepare_read() {
                // GDK may have left something unread; the read never blocks
                let _ = guard.read();
            }
            queue.dispatch_pending(&mut self.received.borrow_mut())
        };
        // the socket also wakes this for GTK's own events: pointer motion, frames
        let any = dispatched.is_ok_and(|events| events > 0) | self.caught_up.take();
        for then in &*self.on_dispatch.borrow() {
            then(any);
        }
        if self.received.borrow_mut().keyboard_and_monitors.take_changed() {
            for then in &*self.on_keyboard_and_monitors.borrow() {
                then();
            }
        }
    }

    /// Takes in what Koema Comp already sent, without waiting, so that what is read next from
    /// [`received`](Self::received) is current even when the Wayland socket has not had its turn
    /// in the main loop yet. The callbacks do not run here (this may be called from one): an idle
    /// dispatch runs them, told that events came.
    pub fn catch_up(self: &Rc<Self>) {
        let Ok(mut queue) = self.queue.try_borrow_mut() else {
            return;
        };
        if let Some(guard) = queue.prepare_read() {
            let _ = guard.read();
        }
        let events = queue.dispatch_pending(&mut self.received.borrow_mut());
        if events.is_ok_and(|events| events > 0) {
            self.caught_up.set(true);
            let koema_comp = self.clone();
            glib::idle_add_local_once(move || koema_comp.dispatch());
        }
    }

    /// Sends the requests made to the window list.
    pub fn flush(&self) {
        if let Err(error) = self.conn.flush() {
            eprintln!(
                "{} {error}",
                gettext("Koema Shell: pedido à lista de janelas falhou:")
            );
        }
    }
}

impl KoemaComp {
    /// Makes each dispatch that changed the keyboard's layouts, the one in force or a
    /// monitor's serial call `then`, which reads them in [`Received::keyboard_and_monitors`].
    /// What was told before it is registered it reads at once, as `errors::follow` does.
    pub fn on_keyboard_and_monitors(&self, then: impl Fn() + 'static) {
        self.on_keyboard_and_monitors.borrow_mut().push(Box::new(then));
    }

    /// Asks Koema Comp to put the layout at `index` of its last list in force; nothing with a
    /// Koema Comp that does not tell the layouts.
    pub fn set_keyboard_layout(&self, index: usize) {
        let since = workspaces::koema_shell_v1::REQ_SET_KEYBOARD_LAYOUT_SINCE;
        if let Some(shell) = self.shell.as_ref().filter(|shell| shell.version() >= since) {
            shell.set_keyboard_layout(index as u32);
            self.flush();
        }
    }

    /// Whether Koema Comp takes the request to quit (version 8).
    pub fn can_quit(&self) -> bool {
        let since = workspaces::koema_shell_v1::REQ_QUIT_SINCE;
        self.shell.as_ref().is_some_and(|shell| shell.version() >= since)
    }

    /// Whether Koema Comp, as it last told, answers a request to lock (version 9).
    pub fn can_lock(&self) -> bool {
        self.received.borrow().lock_available
    }

    /// Asks Koema Comp to lock the session; nothing while it says it would not.
    pub fn lock(&self) {
        if let Some(shell) = self.shell.as_ref().filter(|_| self.can_lock()) {
            shell.lock();
        }
    }

    /// Whether Koema Comp takes the request to show the desktop (version 10).
    pub fn can_show_desktop(&self) -> bool {
        let since = workspaces::koema_shell_v1::REQ_SHOW_DESKTOP_SINCE;
        self.shell.as_ref().is_some_and(|shell| shell.version() >= since)
    }

    /// Whether asking for `monitor`'s desktop now brings back the windows the last one
    /// minimised, as Koema Comp last told.
    pub fn desktop_is_shown(&self, monitor: &gdk::Monitor) -> bool {
        let output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()
            .and_then(|monitor| monitor.wl_output());
        let told = &self.received.borrow().desktops_shown;
        told.iter()
            .any(|(told, shown)| *shown && Some(told) == output.as_ref())
    }

    /// Asks Koema Comp to show `monitor`'s desktop: to minimise the windows in sight there or, with
    /// nothing changed since it did, to bring them back. Nothing with one that does not take it.
    pub fn show_desktop(&self, monitor: &gdk::Monitor) {
        let output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()
            .and_then(|monitor| monitor.wl_output());
        if let (Some(shell), Some(output)) = (self.shell.as_ref().filter(|_| self.can_show_desktop()), output)
        {
            shell.show_desktop(&output);
            self.flush();
        }
    }

    /// Whether Koema Comp takes pictures of windows (version 11).
    pub fn takes_pictures(&self) -> bool {
        let since = workspaces::koema_shell_v1::REQ_CAPTURE_TOPLEVEL_SINCE;
        let shell = self.shell.as_ref().filter(|shell| shell.version() >= since);
        shell.is_some() && self.shm.is_some()
    }

    /// Room in shared memory for a window's picture of up to `width` by `height` pixels; `None`
    /// with a Koema Comp that takes no such pictures (before version 11).
    pub fn picture_room(&self, width: i32, height: i32) -> Option<PictureRoom> {
        let shm = self.shm.as_ref().filter(|_| self.takes_pictures())?;
        // answers to rooms let go since: no room made now has asked yet
        self.received.borrow_mut().captured.clear();
        let (stride, qh) = (width * 4, self.queue.borrow().handle());
        let fd = rustix::fs::memfd_create("koema-shell-preview", rustix::fs::MemfdFlags::CLOEXEC).ok()?;
        rustix::fs::ftruncate(&fd, (stride * height) as u64).ok()?;
        let pool = shm.create_pool(std::os::fd::AsFd::as_fd(&fd), stride * height, &qh, ());
        let buffer = pool.create_buffer(0, width, height, stride, wl_shm::Format::Argb8888, &qh, ());
        pool.destroy();
        Some(PictureRoom {
            file: fd.into(),
            buffer,
            size: (width, height),
            asked: None,
        })
    }

    /// Asks Koema Comp for the picture of `window` in `room`, unless one asked for it is still to
    /// come; [`pictured`](Self::pictured) gives it once it came.
    pub fn picture(&self, room: &mut PictureRoom, window: &Handle) {
        if let (Some(shell), None) = (&self.shell, room.asked) {
            let number = self.captures.get().wrapping_add(1);
            self.captures.set(number);
            shell.capture_toplevel(window, &room.buffer, &self.queue.borrow().handle(), number);
            room.asked = Some(number);
            self.flush();
        }
    }

    /// The picture asked for `room`, if Koema Comp answered since: the texture, or `None` for
    /// one it could not take.
    pub fn pictured(&self, room: &mut PictureRoom) -> Option<Option<gdk::Texture>> {
        let asked = room.asked?;
        let answer = {
            let captured = &mut self.received.borrow_mut().captured;
            let at = captured.iter().position(|(number, _)| *number == asked)?;
            captured.swap_remove(at).1
        };
        room.asked = None;
        Some(answer.and_then(|(width, height)| {
            use std::os::unix::fs::FileExt;
            let stride = room.size.0 as usize * 4;
            let mut rows = vec![0; stride * height as usize];
            room.file.read_exact_at(&mut rows, 0).ok()?;
            let texture = gdk::MemoryTexture::new(
                width as i32,
                height as i32,
                gdk::MemoryFormat::B8g8r8a8Premultiplied,
                &glib::Bytes::from_owned(rows),
                stride,
            );
            Some(texture.upcast())
        }))
    }

    /// Asks Koema Comp to quit, which ends the session; nothing with one that does not take it.
    pub fn quit(&self) {
        if let Some(shell) = self.shell.as_ref().filter(|_| self.can_quit()) {
            shell.quit();
            self.flush();
        }
    }

    /// Tells Koema Comp, before the Painel whose surface is `panel` shows, that it opens from
    /// `widget`, on its bar; nothing with a Koema Comp that does not take it.
    pub fn set_panel_origin(&self, panel: &WlSurface, widget: &gtk::Widget) {
        let since = workspaces::koema_shell_v1::REQ_SET_PANEL_ORIGIN_SINCE;
        let shell = self.shell.as_ref().filter(|shell| shell.version() >= since);
        if let (Some(shell), Some((surface, [x, y, w, h]))) = (shell, place(widget)) {
            shell.set_panel_origin(panel, &surface, x, y, w, h);
            self.flush();
        }
    }

    /// Tells Koema Comp that the app launched with the activation token `token` was launched from
    /// `widget`, for its window to open from there; nothing with a Koema Comp that does not take it.
    pub fn set_launch_origin(&self, token: &str, widget: &gtk::Widget) {
        let since = workspaces::koema_shell_v1::REQ_SET_LAUNCH_ORIGIN_SINCE;
        let shell = self.shell.as_ref().filter(|shell| shell.version() >= since);
        if let (Some(shell), Some((surface, [x, y, w, h]))) = (shell, place(widget)) {
            shell.set_launch_origin(token.to_owned(), &surface, x, y, w, h);
            self.flush();
        }
    }

    /// `monitor` as `koema-comp.toml` names it; `None` until Koema Comp told its serial. With a Koema Comp
    /// that does not tell serials, by its connector, as a monitor that gives none.
    pub fn monitor_id(&self, monitor: &gdk::Monitor) -> Option<MonitorId> {
        let output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()?
            .wl_output()?;
        let text = |field: Option<glib::GString>| field.unwrap_or_default();
        let (connector, make, model) = (
            text(monitor.connector()),
            text(monitor.manufacturer()),
            text(monitor.model()),
        );
        let since = workspaces::koema_shell_v1::EVT_OUTPUT_SERIAL_SINCE;
        if !self.shell.as_ref().is_some_and(|shell| shell.version() >= since) {
            return Some(MonitorId::new(&connector, &make, &model, ""));
        }
        (self.received.borrow().keyboard_and_monitors).monitor_id(&output, &connector, &make, &model)
    }
}

impl KoemaComp {
    /// `koema_shell_v1`, from a Koema Comp that has the capture bar and the recording (version 21).
    fn capture_shell(&self) -> Option<&workspaces::KoemaShellV1> {
        let since = workspaces::koema_shell_v1::REQ_STOP_RECORDING_SINCE;
        self.shell.as_ref().filter(|shell| shell.version() >= since)
    }

    /// What the capture bar's switches say now.
    pub fn set_capture_options(&self, kind: CaptureKind, computer_sound: bool, microphone: bool) {
        if let Some(shell) = self.capture_shell() {
            shell.capture_options(kind, computer_sound.into(), microphone.into());
            self.flush();
        }
    }

    /// The frames per second the capture bar's choice says, 30 or 60.
    pub fn set_capture_rate(&self, frames: u32) {
        if let Some(shell) = self.capture_shell() {
            shell.capture_rate(frames);
            self.flush();
        }
    }

    /// The capture bar's target the user pressed.
    pub fn set_capture_target(&self, target: CaptureTarget) {
        if let Some(shell) = self.capture_shell() {
            shell.capture_target(target);
            self.flush();
        }
    }

    /// The user gave the capture bar up.
    pub fn cancel_capture(&self) {
        if let Some(shell) = self.capture_shell() {
            shell.capture_cancel();
            self.flush();
        }
    }

    /// Asks for the recording under way to stop, once: a second ask before the end is not sent.
    pub fn stop_recording(&self) {
        let mut received = self.received.borrow_mut();
        let Some(recording) = received
            .recording
            .as_mut()
            .filter(|recording| !recording.stopping)
        else {
            return;
        };
        recording.stopping = true;
        drop(received);
        if let Some(shell) = self.capture_shell() {
            shell.stop_recording();
            self.flush();
        }
    }

    /// `koema_shell_v1`, from a Koema Comp that tells the Tiling and takes its requests.
    fn tiling_shell(&self) -> Option<&workspaces::KoemaShellV1> {
        let since = workspaces::koema_shell_v1::REQ_SET_WORKSPACE_TILING_SINCE;
        self.shell.as_ref().filter(|shell| shell.version() >= since)
    }

    /// Asks Koema Comp to put `area`, shown on a monitor, in Tiling or back to Flutuante; nothing
    /// with a Koema Comp that does not tell the Tiling, as with the three below.
    pub fn set_area_tiling(&self, area: &Area, on: bool) {
        if let Some(shell) = self.tiling_shell() {
            shell.set_workspace_tiling(area, on.into());
            self.flush();
        }
    }

    /// Asks Koema Comp to give `area` the layout named `layout`, one of [`Told::layouts`].
    ///
    /// [`Told::layouts`]: koema_shell::tiling::Told::layouts
    pub fn set_area_layout(&self, area: &Area, layout: &str) {
        if let Some(shell) = self.tiling_shell() {
            shell.set_workspace_layout(area, layout.to_owned());
            self.flush();
        }
    }

    /// Asks Koema Comp to show one window of `area`'s layout alone, or the layout again.
    pub fn set_area_monocle(&self, area: &Area, on: bool) {
        if let Some(shell) = self.tiling_shell() {
            shell.set_workspace_monocle(area, on.into());
            self.flush();
        }
    }

    /// Asks Koema Comp to take `window` out of its layout, or to put it back.
    pub fn set_window_floating(&self, window: &Handle, on: bool) {
        if let Some(shell) = self.tiling_shell() {
            shell.set_toplevel_floating(window, on.into());
            self.flush();
        }
    }
}

impl KoemaComp {
    /// Asks Koema Comp to bring `window` to the user with the focus: shown in its Pilha, back from
    /// minimised.
    pub fn activate_window(&self, window: &Handle) {
        window.activate(&self.seat);
        self.flush();
    }

    /// The Áreas de Trabalho of `monitor` in their places, each with whether it is shown, as of
    /// the Área list's last `done`; none before Koema Comp told them.
    pub fn areas_on(&self, monitor: &gdk::Monitor) -> Vec<(Area, bool)> {
        let output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()
            .and_then(|monitor| monitor.wl_output());
        let areas = &self.received.borrow().workspaces.areas;
        output.map_or_else(Vec::new, |output| on_monitor(areas, &output))
    }

    /// Which of `areas`, as [`areas_on`](Self::areas_on) lists them, are hidden and have a window
    /// that asks for the user's attention, each in its place.
    pub fn areas_asking(&self, areas: &[(Area, bool)]) -> Vec<bool> {
        let received = self.received.borrow();
        let asking: Vec<_> = (received.windows.iter())
            .filter(|listing| listing.attention)
            .map(|listing| listing.pending.handle.clone())
            .collect();
        areas_asking(areas, &received.workspaces.of_windows, &asking)
    }

    /// Asks Koema Comp to show `area` on its monitor.
    pub fn activate(&self, area: &Area) {
        if let Some(area_list) = &self.area_list {
            area.activate();
            // Koema Comp carries out the list's requests on its commit
            area_list.commit();
            self.flush();
        }
    }
}

/// The surface `widget` is drawn on and its rectangle on it, as `bar/apps.rs` tells a window's
/// button; none before it is laid out.
fn place(widget: &gtk::Widget) -> Option<(WlSurface, [i32; 4])> {
    let surface = widget.native()?.surface()?;
    let surface = surface
        .downcast_ref::<gdk4_wayland::WaylandSurface>()?
        .wl_surface()?;
    let bounds = widget.compute_bounds(&widget.root()?)?;
    let rect = [bounds.x(), bounds.y(), bounds.width(), bounds.height()].map(|v| v.round() as i32);
    (rect[2] > 0 && rect[3] > 0).then_some((surface, rect))
}

/// Shared memory Koema Comp draws a window's picture in, and the number of the one asked for and
/// not yet answered.
pub struct PictureRoom {
    file: std::fs::File,
    buffer: WlBuffer,
    size: (i32, i32),
    asked: Option<u32>,
}

impl Drop for PictureRoom {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

/// What Koema Comp told, as of the events dispatched.
#[derive(Default)]
pub struct Received {
    /// The windows in the order the list announced them, which is the order they opened.
    windows: Vec<Listing>,
    /// Those the list held when this shell first read it: open before it started.
    open_at_start: Vec<Handle>,
    workspaces: workspaces::Workspaces,
    /// The monitors of the Menu Iniciar's keyboard gestures not yet acted on.
    pub start_menus: Vec<WlOutput>,
    /// The monitors whose taskbar Koema Comp asked to take the keyboard, not yet taken care of.
    pub taskbar_keyboards: Vec<WlOutput>,
    /// The monitors Koema Comp's Ilha gesture was made on, for the Ilha's bars to ask for the keyboard.
    pub island_keyboards: Vec<WlOutput>,
    /// The volume, microphone, brightness and media keys Koema Comp told of, not yet done.
    pub media_keys: Vec<workspaces::koema_shell_v1::MediaKey>,
    /// The files of the screenshots Koema Comp told of, not yet told to the user; "" for one that
    /// could not be saved.
    pub screenshots: Vec<String>,
    /// The monitor Koema Comp says shows the capture bar, until it says the choice is over.
    pub capture_bar: Option<WlOutput>,
    /// How many times Koema Comp has shown the capture bar: a bar shown again starts over.
    pub capture_bar_shows: u32,
    /// The recording of the screen Koema Comp says is under way.
    pub recording: Option<Recording>,
    /// The recordings Koema Comp told ended, not yet told to the user: the file ("" for none) and
    /// why it ended.
    pub recordings_stopped: Vec<(String, RecordingEnd)>,
    /// The windows of the window switcher Koema Comp is telling, until it is whole.
    switcher_entries: Vec<Handle>,
    /// The window switcher Koema Comp says is open, as it last told; none when it is not.
    pub switcher: Option<SwitcherTold>,
    /// The monitor the user is on, as Koema Comp last told; none from a Koema Comp that does not tell.
    pub active_output: Option<WlOutput>,
    /// Whether Koema Comp says the screen is being captured (the portal sharing it); not from one
    /// that does not tell.
    pub sharing: bool,
    /// Whether Koema Comp says the session is locked: nothing of it is then said aloud. Not set by
    /// one that does not tell.
    pub session_locked: bool,
    /// Whether Koema Comp says Caps Lock is on; none until it tells, and from one that does not.
    pub caps_lock: Option<bool>,
    /// Whether Koema Comp says a lock asked for will be answered; not from one that does not tell.
    pub lock_available: bool,
    /// The pictures of windows answered and not yet read, by their number: the picture's size,
    /// or none for one not taken.
    captured: Vec<(u32, Option<(u32, u32)>)>,
    /// Each monitor whose "mostrar a área de trabalho" Koema Comp told, with whether asking for it
    /// brings windows back.
    desktops_shown: Vec<(WlOutput, bool)>,
    /// The Efeitos de Fundo offer the Desfoque.
    blur_offered: bool,
    /// And the Vidro Líquido.
    glass_offered: bool,
    /// And the tone.
    tone_offered: bool,
    /// What Koema Comp's configuration files have wrong, as of its last whole list.
    pub config_errors: Vec<FileError>,
    /// The list Koema Comp is telling, until it is whole.
    errors_told: Vec<FileError>,
    /// The keyboard's layouts, the one in force and each monitor's serial.
    pub keyboard_and_monitors: Told<WlOutput>,
    /// The Tiling: the layouts there are, and each Área de Trabalho's and each window's.
    pub tiling: koema_shell::tiling::Told<Area, Handle>,
}

/// A recording of the screen under way, as the Shell counts it.
#[derive(Clone, Copy, Debug)]
pub struct Recording {
    /// When it began, by the Shell's clock: now less the seconds Koema Comp said it had lasted.
    pub began: std::time::Instant,
    /// The user asked for it to stop and the file is being finished.
    pub stopping: bool,
}

impl Recording {
    /// The whole seconds it has lasted.
    pub fn seconds(&self) -> u64 {
        self.began.elapsed().as_secs()
    }
}

/// The window switcher Koema Comp told: its windows, in its order, the monitor to draw it on and
/// which window is selected.
#[derive(Clone, Debug)]
pub struct SwitcherTold {
    pub entries: Vec<Handle>,
    pub output: WlOutput,
    pub selected: usize,
}

struct Listing {
    /// The events received since the window's last `done`.
    pending: ListedWindow,
    /// As of the last `done`; none before the first.
    done: Option<ListedWindow>,
    /// Whether it is in tela cheia: as told since the last `done`, and as of it.
    fullscreen_pending: bool,
    fullscreen: bool,
    /// Whether Koema Comp says its app asks for the user's attention (version 18); not from one
    /// that does not tell.
    attention: bool,
}

impl Received {
    /// The Área de Trabalho Koema Comp said `window` is on.
    pub fn area_of(&self, window: &Handle) -> Option<&Area> {
        let of_windows = &self.workspaces.of_windows;
        of_windows.iter().find(|(w, _)| w == window).map(|(_, area)| area)
    }

    /// Whether the active window is in tela cheia: it is then in front of the bar and of the
    /// Avisos, on the monitor the user is on.
    pub fn fullscreen_in_front(&self) -> bool {
        let active = |listing: &Listing| listing.done.as_ref().is_some_and(|window| window.active);
        self.windows
            .iter()
            .any(|listing| listing.fullscreen && active(listing))
    }

    /// Whether the window `handle` names was open before this shell started.
    pub fn was_open_at_start(&self, handle: &Handle) -> bool {
        self.open_at_start.contains(handle)
    }

    /// The window `handle` names, on whatever Área de Trabalho, as of its last `done`.
    pub fn window(&self, handle: &Handle) -> Option<ListedWindow> {
        let listed = self.windows.iter().find(|l| l.pending.handle == *handle);
        listed.and_then(|l| {
            l.done.clone().map(|window| Window {
                attention: l.attention,
                ..window
            })
        })
    }

    /// Those on a visible Área de Trabalho: what every bar and click works on.
    pub fn windows(&self) -> Vec<ListedWindow> {
        let windows = self
            .windows
            .iter()
            .filter_map(|l| {
                l.done.clone().map(|window| Window {
                    attention: l.attention,
                    ..window
                })
            })
            .collect();
        let workspaces = &self.workspaces;
        on_visible_areas(windows, &workspaces.of_windows, &workspaces.visible)
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Received {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<KoemaEffectsManagerV1, ()> for Received {
    fn event(
        received: &mut Self,
        _: &KoemaEffectsManagerV1,
        event: koema_effects_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let koema_effects_manager_v1::Event::SupportedEffect {
            effect: WEnum::Value(effect),
        } = event
        {
            match effect {
                koema_effects_manager_v1::Effect::Blur => received.blur_offered = true,
                koema_effects_manager_v1::Effect::LiquidGlass => received.glass_offered = true,
                koema_effects_manager_v1::Effect::BackdropTone => received.tone_offered = true,
                _ => {}
            }
        }
    }
}

delegate_noop!(Received: ignore KoemaSurfaceEffectsV1);
delegate_noop!(Received: ignore wl_shm::WlShm);
delegate_noop!(Received: WlShmPool);
delegate_noop!(Received: ignore WlBuffer);

impl Dispatch<KoemaToplevelCaptureV1, u32> for Received {
    fn event(
        received: &mut Self,
        capture: &KoemaToplevelCaptureV1,
        event: koema_toplevel_capture_v1::Event,
        number: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use koema_toplevel_capture_v1::Event;
        let answer = match event {
            Event::Ready { width, height } => Some((width, height)),
            Event::Failed => None,
            _ => return,
        };
        received.captured.push((*number, answer));
        capture.destroy();
    }
}

impl Dispatch<Manager, ()> for Received {
    fn event(
        received: &mut Self,
        _: &Manager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Toplevel { toplevel } = event {
            received.windows.push(Listing {
                pending: Window {
                    handle: toplevel,
                    app_id: String::new(),
                    title: String::new(),
                    monitors: Vec::new(),
                    active: false,
                    minimized: false,
                    attention: false,
                },
                done: None,
                fullscreen_pending: false,
                fullscreen: false,
                attention: false,
            });
        }
    }

    wayland_client::event_created_child!(Received, Manager, [
        manager::EVT_TOPLEVEL_OPCODE => (Handle, ()),
    ]);
}

impl Dispatch<Handle, ()> for Received {
    fn event(
        received: &mut Self,
        proxy: &Handle,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(at) = received.windows.iter().position(|l| &l.pending.handle == proxy) else {
            return;
        };
        let listing = &mut received.windows[at];
        let window = &mut listing.pending;
        match event {
            handle::Event::Title { title } => window.title = title,
            handle::Event::AppId { app_id } => window.app_id = app_id,
            handle::Event::State { state } => {
                let has = |wanted: handle::State| {
                    let mut states = state.as_chunks().0.iter().map(|b| u32::from_ne_bytes(*b));
                    states.any(|s| s == wanted as u32)
                };
                window.active = has(handle::State::Activated);
                window.minimized = has(handle::State::Minimized);
                listing.fullscreen_pending = has(handle::State::Fullscreen);
            }
            handle::Event::OutputEnter { output } => window.monitors.push(output),
            handle::Event::OutputLeave { output } => window.monitors.retain(|o| o != &output),
            handle::Event::Done => {
                listing.done = Some(window.clone());
                listing.fullscreen = listing.fullscreen_pending;
            }
            handle::Event::Closed => {
                received
                    .workspaces
                    .of_windows
                    .retain(|(window, _)| window != proxy);
                received.tiling.forget_window(proxy);
                proxy.destroy();
                received.windows.remove(at);
            }
            _ => {}
        }
    }
}
