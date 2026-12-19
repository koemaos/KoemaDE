//! "Koema Comp sem tela": the compositor state runs in the test thread, with no display, GPU or
//! listening socket, and a real wayland-client talks to it over a socketpair.
//! Dispatch is driven by hand, so there are no timing races; never use blocking client helpers.

// each test file uses its own part of this support
#![allow(dead_code)]

pub mod ext_workspace;
pub mod foreign_toplevel;
pub mod input;
pub mod koema_shell;
pub mod lock;
pub mod reference;
pub mod shortcuts_inhibit;
pub mod x11;

use std::{
    os::{
        fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use koema_comp::{
    BTN_LEFT, ClientState, State,
    blur::{BlurParams, Tone},
    effects::Glass,
    render::BackgroundEffects,
    window::WindowElement,
};
use koema_protocol::client::{koema_effects_manager_v1, koema_surface_effects_v1};
use smithay::{
    backend::{
        allocator::Fourcc,
        egl::{EGLContext, EGLDevice, EGLDisplay},
        input::{ButtonState, InputTime, KeyState},
        renderer::{
            Bind, ExportMem, Offscreen, Renderer,
            damage::OutputDamageTracker,
            gles::{GlesRenderer, GlesTarget, GlesTexture},
        },
    },
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::wayland_server::{Client, Display, protocol::wl_surface::WlSurface as ServerSurface},
    utils::{Logical, Point, Rectangle, Transform},
    wayland::seat::WaylandFocus,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry,
        wl_seat, wl_shm, wl_shm_pool, wl_subcompositor, wl_subsurface, wl_surface,
    },
};
use wayland_protocols::{
    wp::{
        fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
        linux_dmabuf::zv1::client::{zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1},
        viewporter::client::{wp_viewport, wp_viewporter},
    },
    xdg::{
        activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1},
        decoration::zv1::client::{zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1},
        dialog::v1::client::{xdg_dialog_v1, xdg_wm_dialog_v1},
        shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base},
        toplevel_tag::v1::client::xdg_toplevel_tag_manager_v1,
    },
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

pub const OUTPUT_SIZE: (i32, i32) = (1280, 720);
pub const BAR_HEIGHT: u32 = 48;

pub struct Headless {
    pub display: Display<State>,
    pub state: State,
    pub output: Output,
}

fn add_output(state: &mut State, size: (i32, i32)) -> Output {
    let number = state.space.outputs().count();
    add_monitor(state, &number.to_string(), size)
}

/// A monitor whose name and serial number are `serial`: plugged again with the same one, it is
/// the same monitor.
fn add_monitor(state: &mut State, serial: &str, size: (i32, i32)) -> Output {
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: serial.into(),
    };
    let mode = Mode {
        size: size.into(),
        refresh: 60_000,
    };
    state.add_output(format!("headless-{serial}"), properties, mode, Transform::Normal)
}

impl Headless {
    /// One 1280x720 monitor at (0, 0), like the winit backend maps its window.
    pub fn new() -> Self {
        let display = Display::<State>::new().unwrap();
        let mut state = State::new(&display.handle());
        let output = add_output(&mut state, OUTPUT_SIZE);
        Self {
            display,
            state,
            output,
        }
    }

    /// Registers one more monitor of `size`, as a mode's glue does when it finds one.
    pub fn add_output(&mut self, size: (i32, i32)) -> Output {
        add_output(&mut self.state, size)
    }

    /// Plugs in the monitor with serial number `serial` (see [`add_monitor`]), placed among the
    /// others by its name, `headless-<serial>`.
    pub fn add_monitor(&mut self, serial: &str, size: (i32, i32)) -> Output {
        add_monitor(&mut self.state, serial, size)
    }

    pub fn usable_area(&self) -> Rectangle<i32, smithay::utils::Logical> {
        self.state.usable_area(&self.output)
    }

    pub fn server_surface(&self, c: &TestClient, surface: &wl_surface::WlSurface) -> ServerSurface {
        c.server_client
            .object_from_protocol_id(&self.state.display_handle, surface.id().protocol_id())
            .unwrap()
    }

    pub fn dispatch(&mut self) {
        self.state.dispatch_clients(&mut self.display).unwrap();
        self.state.after_dispatch();
    }

    pub fn connect(&mut self) -> TestClient {
        self.connect_with(ClientState::default())
    }

    /// A connection marked as the Koema Shell, as the one Koema Comp hands the shell it starts.
    pub fn connect_shell(&mut self) -> TestClient {
        self.connect_with(ClientState {
            is_koema_shell: true,
            ..Default::default()
        })
    }

    pub fn connect_with(&mut self, data: ClientState) -> TestClient {
        let (server_end, client_end) = UnixStream::pair().unwrap();
        let server_client = self
            .display
            .handle()
            .insert_client(server_end, Arc::new(data))
            .unwrap();
        let mut c = TestClient::new(client_end, server_client);
        self.roundtrip(&mut c);
        c
    }

    /// wl_display.sync, then alternate client flush, server dispatch and client read until it is done.
    pub fn roundtrip(&mut self, c: &mut TestClient) {
        let done = Arc::new(AtomicBool::new(false));
        c.conn.display().sync(&c.qh, done.clone());
        for _ in 0..100 {
            c.conn.flush().unwrap();
            self.dispatch();
            c.read();
            if done.load(Ordering::SeqCst) {
                return;
            }
        }
        panic!("roundtrip did not complete");
    }
}

#[derive(Default)]
pub struct Events {
    pub globals: Vec<(u32, String, u32)>,
    pub xdg_configures: Vec<u32>,
    /// sizes of the xdg_toplevel.configure events; (0, 0) lets the client choose
    pub toplevel_sizes: Vec<(i32, i32)>,
    /// the states of the latest xdg_toplevel.configure (xdg_toplevel::State values)
    pub toplevel_states: Vec<u32>,
    /// (width, height) of the latest xdg_toplevel.configure_bounds
    pub toplevel_bounds: Option<(i32, i32)>,
    /// Koema Comp asked the window to close (xdg_toplevel.close)
    pub close_requested: bool,
    /// the latest xdg_toplevel.wm_capabilities (xdg_toplevel::WmCapabilities values)
    pub wm_capabilities: Vec<u32>,
    pub keyboard_focus: Option<wl_surface::WlSurface>,
    /// every surface of this client that got the keyboard, in order
    pub keyboard_entered: Vec<wl_surface::WlSurface>,
    /// evdev codes of the keys pressed while this client had keyboard focus
    pub keys: Vec<u32>,
    /// every key press (`true`) and release (`false`) as it came, evdev code first
    pub key_log: Vec<(u32, bool)>,
    /// the serial of the latest key press
    pub key_press_serial: u32,
    /// evdev codes of the keys released while this client had keyboard focus
    pub key_releases: Vec<u32>,
    /// (rate, delay) of the latest wl_keyboard.repeat_info
    pub repeat_info: Option<(i32, i32)>,
    /// the text of the latest wl_keyboard.keymap
    pub keymap: Option<String>,
    /// wl_keyboard.keymap events received
    pub keymaps: usize,
    /// (mods_locked, group) of the latest wl_keyboard.modifiers
    pub modifiers: (u32, u32),
    pub pointer_focus: Option<wl_surface::WlSurface>,
    /// the serial of the latest wl_pointer.enter, which a pointer image request must carry
    pub pointer_enter_serial: u32,
    /// how many wl_pointer.motion events came
    pub pointer_motions: u32,
    /// (serial, evdev button) of each button press received
    pub button_presses: Vec<(u32, u32)>,
    pub vertical_scroll: Vec<f64>,
    pub layer_configures: Vec<(u32, u32, u32)>,
    /// zwlr_layer_surface_v1.closed events received
    pub layers_closed: usize,
    /// (x, y, width, height) of the latest xdg_popup.configure, relative to its parent
    pub popup_geometry: Option<(i32, i32, i32, i32)>,
    /// xdg_popup.popup_done events received: Koema Comp closed a menu
    pub popups_done: usize,
    pub supported_effects: Vec<WEnum<koema_effects_manager_v1::Effect>>,
    /// modes of the zxdg_toplevel_decoration_v1.configure events
    pub decoration_modes: Vec<WEnum<zxdg_toplevel_decoration_v1::Mode>>,
    /// (fourcc, modifier) pairs zwp_linux_dmabuf_v1 offered
    pub dmabuf_formats: Vec<(u32, u64)>,
    /// zwp_linux_buffer_params_v1.failed events received
    pub dmabuf_failures: usize,
    /// every buffer Koema Comp released (wl_buffer.release), in order
    pub released_buffers: Vec<wl_buffer::WlBuffer>,
    /// wl_output.scale events, the whole scale of a monitor
    pub output_scales: Vec<i32>,
    /// wp_fractional_scale_v1.preferred_scale events, in 120ths
    pub preferred_scales: Vec<u32>,
    /// the token of the latest xdg_activation_token_v1.done
    pub activation_token: Option<String>,
    /// the windows zwlr_foreign_toplevel_manager_v1 announced, in that order
    pub toplevels: Vec<foreign_toplevel::ForeignToplevel>,
    /// the groups and Áreas de Trabalho ext_workspace_manager_v1 announced, in that order
    pub ext_groups: Vec<ext_workspace::ExtGroup>,
    pub ext_workspaces: Vec<ext_workspace::ExtWorkspace>,
    /// ext_workspace_manager_v1.done events received: one per batch of changes
    pub ext_dones: usize,
    pub ext_finished: bool,
    /// koema_shell_v1.toplevel_workspace events: (window, its Área de Trabalho), in that order
    pub toplevel_workspaces: Vec<(
        wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        wayland_protocols::ext::workspace::v1::client::ext_workspace_handle_v1::ExtWorkspaceHandleV1,
    )>,
    /// koema_shell_v1.start_menu events: the monitor of each, in that order
    pub start_menus: Vec<wl_output::WlOutput>,
    pub taskbar_keyboards: Vec<wl_output::WlOutput>,
    /// koema_shell_v1.island_keyboard events: the monitor of each, in that order
    pub island_keyboards: Vec<wl_output::WlOutput>,
    /// koema_shell_v1.media_key events, in that order
    pub media_keys: Vec<koema_protocol::client::koema_shell_v1::MediaKey>,
    /// koema_shell_v1.screenshot events: the file of each ("" when it could not be saved)
    pub screenshots: Vec<String>,
    /// The window switcher's entries told since the last `switcher_show`, and each show
    /// (entries, monitor, selected) or hide told.
    pub switcher_entries: Vec<wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1>,
    pub switcher: Vec<koema_shell::Switcher>,
    /// koema_shell_v1.active_output events: the monitor of each, in that order
    pub active_outputs: Vec<wl_output::WlOutput>,
    /// koema_shell_v1.lock_available events, in that order
    pub lock_available: Vec<u32>,
    /// koema_shell_v1.screen_sharing events, in that order
    pub screen_sharing: Vec<u32>,
    /// koema_shell_v1.session_locked events, in that order
    pub session_locked: Vec<u32>,
    /// koema_shell_v1.toplevel_attention events (window, 1 or 0), in that order
    pub toplevel_attentions: Vec<(wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1, u32)>,
    /// koema_shell_v1.caps_lock events, in that order
    pub caps_lock: Vec<u32>,
    /// koema_shell_v1.capture_bar_show events: the monitor of each; and how many
    /// capture_bar_hide came
    pub capture_bar_shows: Vec<wl_output::WlOutput>,
    pub capture_bar_hides: u32,
    /// koema_shell_v1.recording_started events: the monitor and the seconds so far
    pub recordings_started: Vec<(wl_output::WlOutput, u32)>,
    /// koema_shell_v1.recording_stopped events: the file ("" for none) and the reason
    pub recordings_stopped: Vec<(String, u32)>,
    /// koema_shell_v1.desktop_shown events, in that order
    pub desktops_shown: Vec<(wl_output::WlOutput, u32)>,
    /// koema_shell_v1.config_error events since the last config_errors_done: (file, line,
    /// reason)
    pub config_errors: Vec<(String, u32, String)>,
    /// The lists of errors each koema_shell_v1.config_errors_done closed, in order
    pub config_error_lists: Vec<Vec<(String, u32, String)>>,
    /// koema_shell_v1.keyboard_layout events since the last keyboard_layouts_done: (layout,
    /// variant, name)
    pub keyboard_layouts: Vec<(String, String, String)>,
    /// The lists of layouts each koema_shell_v1.keyboard_layouts_done closed, in order
    pub keyboard_layout_lists: Vec<Vec<(String, String, String)>>,
    /// koema_shell_v1.active_keyboard_layout events, in order
    pub active_keyboard_layouts: Vec<u32>,
    /// koema_shell_v1.output_serial events, in order
    pub output_serials: Vec<(wl_output::WlOutput, String)>,
    /// koema_shell_v1.tiling_layout events since the last tiling_layouts_done
    pub tiling_layouts: Vec<String>,
    /// The lists of layouts each koema_shell_v1.tiling_layouts_done closed, in order
    pub tiling_layout_lists: Vec<Vec<String>>,
    /// koema_shell_v1's workspace_tiling, toplevel_tiling and tiling_done events, in order
    pub tiling: Vec<koema_shell::Tiling>,
}

pub struct TestClient {
    pub conn: Connection,
    pub queue: EventQueue<Events>,
    pub qh: QueueHandle<Events>,
    pub registry: wl_registry::WlRegistry,
    pub server_client: Client,
    pub events: Events,
}

impl TestClient {
    pub fn new(stream: UnixStream, server_client: Client) -> Self {
        let conn = Connection::from_socket(stream).unwrap();
        let queue = conn.new_event_queue();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        Self {
            conn,
            queue,
            qh,
            registry,
            server_client,
            events: Events::default(),
        }
    }

    pub fn read(&mut self) {
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                // the socket is read with MSG_DONTWAIT: WouldBlock just means nothing arrived yet
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => panic!("client read error: {e}"),
            }
        }
        self.queue.dispatch_pending(&mut self.events).unwrap();
    }

    pub fn global_names(&self) -> Vec<&str> {
        self.events.globals.iter().map(|g| g.1.as_str()).collect()
    }

    pub fn bind<I: Proxy + 'static>(&self, max_version: u32) -> I
    where
        Events: Dispatch<I, ()>,
    {
        let interface = I::interface().name;
        let (name, _, version) = self
            .events
            .globals
            .iter()
            .find(|g| g.1 == interface)
            .unwrap_or_else(|| panic!("no {interface} global"));
        self.registry
            .bind::<I, _, _>(*name, (*version).min(max_version), &self.qh, ())
    }

    /// [`bind`](Self::bind) for an object with user data.
    pub fn bind_with<I: Proxy + 'static, U: Send + Sync + 'static>(&self, max_version: u32, data: U) -> I
    where
        Events: Dispatch<I, U>,
    {
        let interface = I::interface().name;
        let (name, _, version) = self
            .events
            .globals
            .iter()
            .find(|g| g.1 == interface)
            .unwrap_or_else(|| panic!("no {interface} global"));
        self.registry
            .bind::<I, _, _>(*name, (*version).min(max_version), &self.qh, data)
    }

    /// The `index`th monitor Koema Comp told the client of, in the order they were registered.
    pub fn bind_output(&self, index: usize) -> wl_output::WlOutput {
        let (name, _, version) = self
            .events
            .globals
            .iter()
            .filter(|g| g.1 == "wl_output")
            .nth(index)
            .unwrap_or_else(|| panic!("no wl_output number {index}"));
        self.registry.bind(*name, (*version).min(4), &self.qh, ())
    }

    /// A buffer of transparent pixels.
    pub fn shm_buffer(&self, shm: &wl_shm::WlShm, width: i32, height: i32) -> wl_buffer::WlBuffer {
        self.painted_buffer(shm, width, height, None::<fn(i32, i32) -> [u8; 4]>)
    }

    /// A buffer whose pixel (x, y) is `pixel(x, y)`, premultiplied ARGB in memory order
    /// [B, G, R, A]; transparent without `pixel`.
    pub fn painted_buffer(
        &self,
        shm: &wl_shm::WlShm,
        width: i32,
        height: i32,
        pixel: Option<impl Fn(i32, i32) -> [u8; 4]>,
    ) -> wl_buffer::WlBuffer {
        self.painted_buffer_in(shm, wl_shm::Format::Argb8888, width, height, pixel)
    }

    /// [`Self::painted_buffer`] in another 4-byte `format`.
    pub fn painted_buffer_in(
        &self,
        shm: &wl_shm::WlShm,
        format: wl_shm::Format,
        width: i32,
        height: i32,
        pixel: Option<impl Fn(i32, i32) -> [u8; 4]>,
    ) -> wl_buffer::WlBuffer {
        let size = width * height * 4;
        let fd = rustix::fs::memfd_create("koema-test-buffer", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        rustix::fs::ftruncate(&fd, size as u64).unwrap();
        if let Some(pixel) = pixel {
            let bytes = argb_bytes(width, height, pixel);
            std::io::Write::write_all(&mut std::fs::File::from(fd.try_clone().unwrap()), &bytes).unwrap();
        }
        let pool = shm.create_pool(fd.as_fd(), size, &self.qh, ());
        let buffer = pool.create_buffer(0, width, height, width * 4, format, &self.qh, ());
        pool.destroy();
        buffer
    }

    /// A linear ARGB8888 dmabuf whose pixel (x, y) is `pixel(x, y)`, as `painted_buffer`
    /// paints it, created at once with create_immed.
    pub fn dmabuf_buffer(
        &self,
        dmabuf: &zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
        width: i32,
        height: i32,
        pixel: impl Fn(i32, i32) -> [u8; 4],
    ) -> wl_buffer::WlBuffer {
        let fd = udmabuf(&argb_bytes(width, height, pixel));
        let params = dmabuf.create_params(&self.qh, ());
        params.add(fd.as_fd(), 0, 0, width as u32 * 4, 0, 0); // modifier 0: linear
        let buffer = params.create_immed(
            width,
            height,
            Fourcc::Argb8888 as u32,
            zwp_linux_buffer_params_v1::Flags::empty(),
            &self.qh,
            (),
        );
        params.destroy();
        buffer
    }
}

pub fn argb_bytes(width: i32, height: i32, pixel: impl Fn(i32, i32) -> [u8; 4]) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect()
}

/// A dmabuf holding `bytes`, made by the kernel's udmabuf device from a sealed memfd: a real
/// dmabuf without a GPU, which Mesa's software EGL device imports.
pub fn udmabuf(bytes: &[u8]) -> OwnedFd {
    use rustix::fs::{MemfdFlags, Mode, OFlags, SealFlags};
    let size = bytes.len().next_multiple_of(rustix::param::page_size());
    let memfd = rustix::fs::memfd_create(
        "koema-test-dmabuf",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )
    .unwrap();
    rustix::fs::ftruncate(&memfd, size as u64).unwrap();
    std::io::Write::write_all(&mut std::fs::File::from(memfd.try_clone().unwrap()), bytes).unwrap();
    rustix::fs::fcntl_add_seals(&memfd, SealFlags::SHRINK).unwrap();
    let device = rustix::fs::open("/dev/udmabuf", OFlags::RDWR | OFlags::CLOEXEC, Mode::empty())
        .unwrap_or_else(|e| {
            panic!(
                "cannot open /dev/udmabuf ({e}): the kernel needs CONFIG_UDMABUF and this user \
                 read-write access to the device; a container needs --device /dev/udmabuf"
            )
        });
    let create = UdmabufCreate {
        memfd: memfd.as_raw_fd() as u32,
        flags: 1, // UDMABUF_FLAGS_CLOEXEC
        offset: 0,
        size: size as u64,
    };
    unsafe { rustix::ioctl::ioctl(&device, create) }.expect("UDMABUF_CREATE")
}

/// `struct udmabuf_create` of linux/udmabuf.h; the ioctl returns the new dmabuf's fd.
#[repr(C)]
struct UdmabufCreate {
    memfd: u32,
    flags: u32,
    offset: u64,
    size: u64,
}

unsafe impl rustix::ioctl::Ioctl for UdmabufCreate {
    type Output = OwnedFd;
    const IS_MUTATING: bool = false;

    fn opcode(&self) -> rustix::ioctl::Opcode {
        rustix::ioctl::opcode::write::<UdmabufCreate>(b'u', 0x42)
    }

    fn as_ptr(&mut self) -> *mut std::ffi::c_void {
        (self as *mut Self).cast()
    }

    unsafe fn output_from_ptr(
        out: rustix::ioctl::IoctlOutput,
        _: *mut std::ffi::c_void,
    ) -> rustix::io::Result<OwnedFd> {
        Ok(unsafe { OwnedFd::from_raw_fd(out) })
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for Events {
    fn event(
        events: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => events.globals.push((name, interface, version)),
            wl_registry::Event::GlobalRemove { name } => events.globals.retain(|g| g.0 != name),
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, Arc<AtomicBool>> for Events {
    fn event(
        _: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        done: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            done.store(true, Ordering::SeqCst);
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Events {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Events {
    fn event(
        events: &mut Self,
        _: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            events.xdg_configures.push(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Events {
    fn event(
        events: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                events.toplevel_sizes.push((width, height));
                events.toplevel_states = states
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|s| u32::from_ne_bytes(*s))
                    .collect();
            }
            xdg_toplevel::Event::Close => events.close_requested = true,
            xdg_toplevel::Event::ConfigureBounds { width, height } => {
                events.toplevel_bounds = Some((width, height));
            }
            xdg_toplevel::Event::WmCapabilities { capabilities } => {
                events.wm_capabilities = capabilities
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| u32::from_ne_bytes(*c))
                    .collect();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Events {
    fn event(
        events: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => {
                events.keyboard_entered.push(surface.clone());
                events.keyboard_focus = Some(surface);
            }
            wl_keyboard::Event::Leave { .. } => events.keyboard_focus = None,
            wl_keyboard::Event::Key {
                key,
                serial,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                events.keys.push(key);
                events.key_log.push((key, true));
                events.key_press_serial = serial;
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Released),
                ..
            } => {
                events.key_releases.push(key);
                events.key_log.push((key, false));
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => events.repeat_info = Some((rate, delay)),
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                let mut text = vec![0; size as usize];
                // at an offset, since the same file may be sent again
                std::os::unix::fs::FileExt::read_exact_at(&std::fs::File::from(fd), &mut text, 0).unwrap();
                events.keymap = Some(String::from_utf8_lossy(&text).into_owned());
                events.keymaps += 1;
            }
            wl_keyboard::Event::Modifiers {
                mods_locked, group, ..
            } => events.modifiers = (mods_locked, group),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Events {
    fn event(
        events: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { surface, serial, .. } => {
                events.pointer_focus = Some(surface);
                events.pointer_enter_serial = serial;
            }
            wl_pointer::Event::Leave { .. } => events.pointer_focus = None,
            wl_pointer::Event::Motion { .. } => events.pointer_motions += 1,
            wl_pointer::Event::Button {
                serial,
                button,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => events.button_presses.push((serial, button)),
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => events.vertical_scroll.push(value),
            _ => {}
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                events.layer_configures.push((serial, width, height));
            }
            zwlr_layer_surface_v1::Event::Closed => events.layers_closed += 1,
            _ => {}
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, ()> for Events {
    fn event(
        events: &mut Self,
        _: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_popup::Event::Configure { x, y, width, height } => {
                events.popup_geometry = Some((x, y, width, height))
            }
            xdg_popup::Event::PopupDone => events.popups_done += 1,
            _ => {}
        }
    }
}

delegate_noop!(Events: xdg_positioner::XdgPositioner);

impl Dispatch<koema_effects_manager_v1::KoemaEffectsManagerV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &koema_effects_manager_v1::KoemaEffectsManagerV1,
        event: koema_effects_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let koema_effects_manager_v1::Event::SupportedEffect { effect } = event {
            events.supported_effects.push(effect);
        }
    }
}

impl Dispatch<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
        event: zwp_linux_dmabuf_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_v1::Event::Modifier {
            format,
            modifier_hi,
            modifier_lo,
        } = event
        {
            let modifier = (u64::from(modifier_hi) << 32) | u64::from(modifier_lo);
            events.dmabuf_formats.push((format, modifier));
        }
    }
}

impl Dispatch<zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1,
        event: zwp_linux_buffer_params_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_buffer_params_v1::Event::Failed = event {
            events.dmabuf_failures += 1;
        }
    }

    wayland_client::event_created_child!(Events, zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (wl_buffer::WlBuffer, ()),
    ]);
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
            events.decoration_modes.push(mode);
        }
    }
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            events.activation_token = Some(token);
        }
    }
}

delegate_noop!(Events: xdg_activation_v1::XdgActivationV1);
delegate_noop!(Events: xdg_wm_dialog_v1::XdgWmDialogV1);
delegate_noop!(Events: xdg_dialog_v1::XdgDialogV1);
delegate_noop!(Events: xdg_toplevel_tag_manager_v1::XdgToplevelTagManagerV1);
delegate_noop!(Events: koema_surface_effects_v1::KoemaSurfaceEffectsV1);
delegate_noop!(Events: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);
delegate_noop!(Events: ignore wl_compositor::WlCompositor);
delegate_noop!(Events: ignore wl_surface::WlSurface);
delegate_noop!(Events: wl_region::WlRegion);
delegate_noop!(Events: wl_subcompositor::WlSubcompositor);
delegate_noop!(Events: wl_subsurface::WlSubsurface);
delegate_noop!(Events: ignore wl_shm::WlShm);
delegate_noop!(Events: ignore wl_shm_pool::WlShmPool);

impl Dispatch<wl_buffer::WlBuffer, ()> for Events {
    fn event(
        state: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            state.released_buffers.push(buffer.clone());
        }
    }
}
delegate_noop!(Events: ignore wl_seat::WlSeat);
delegate_noop!(Events: zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(Events: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
delegate_noop!(Events: wp_viewporter::WpViewporter);
delegate_noop!(Events: wp_viewport::WpViewport);

impl Dispatch<wl_output::WlOutput, ()> for Events {
    fn event(
        events: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Scale { factor } = event {
            events.output_scales.push(factor);
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            events.preferred_scales.push(scale);
        }
    }
}

/// What koema-shell does: a Top-layer surface anchored to the bottom, left and right edges,
/// asking for full width (0) and a fixed height reserved as exclusive zone. The first commit
/// has no buffer; the buffer follows the compositor's configure.
pub struct Bar {
    pub surface: wl_surface::WlSurface,
    pub layer: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
}

pub fn open_bar(koema_comp: &mut Headless, c: &mut TestClient) -> Bar {
    open_bar_on(koema_comp, c, None)
}

/// The bar on `output`, or on the monitor Koema Comp picks.
pub fn open_bar_on(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    output: Option<&wl_output::WlOutput>,
) -> Bar {
    open_bar_named(koema_comp, c, output, "koema-taskbar")
}

/// What koema-shell does for a bar of the Ilha: a Top-layer surface anchored to the top edge
/// alone (Koema Comp centres it), 300 by 40, floating 8 px below the edge, on `output`, or on the
/// monitor Koema Comp picks.
pub fn open_island_bar_on(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    output: Option<&wl_output::WlOutput>,
) -> Bar {
    use zwlr_layer_surface_v1::Anchor;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wl_shm::WlShm = c.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        output,
        zwlr_layer_shell_v1::Layer::Top,
        "koema-island".into(),
        &c.qh,
        (),
    );
    layer.set_anchor(Anchor::Top);
    layer.set_margin(8, 0, 0, 0);
    layer.set_size(300, 40);
    layer.set_exclusive_zone(-1);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, width, height) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    surface.attach(
        Some(&c.shm_buffer(&shm, width.max(300) as i32, height.max(40) as i32)),
        0,
        0,
    );
    surface.commit();
    koema_comp.roundtrip(c);
    Bar { surface, layer }
}

fn open_bar_named(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    output: Option<&wl_output::WlOutput>,
    namespace: &str,
) -> Bar {
    use zwlr_layer_surface_v1::Anchor;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wl_shm::WlShm = c.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        output,
        zwlr_layer_shell_v1::Layer::Top,
        namespace.into(),
        &c.qh,
        (),
    );
    layer.set_anchor(Anchor::Bottom | Anchor::Left | Anchor::Right);
    layer.set_size(0, BAR_HEIGHT);
    layer.set_exclusive_zone(BAR_HEIGHT as i32);
    surface.commit();
    koema_comp.roundtrip(c);

    let (serial, width, height) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    surface.attach(Some(&c.shm_buffer(&shm, width as i32, height as i32)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    Bar { surface, layer }
}

pub const PANEL_SIZE: (u32, u32) = (300, 400);

/// What koema-shell does for a Painel: a layer surface on `layer` in the bottom left corner,
/// right above the bar's strip, with the keyboard `interactivity`. Painted green.
pub fn open_panel(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    layer: zwlr_layer_shell_v1::Layer,
    interactivity: zwlr_layer_surface_v1::KeyboardInteractivity,
) -> Bar {
    use zwlr_layer_surface_v1::Anchor;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wl_shm::WlShm = c.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let layer = layer_shell.get_layer_surface(&surface, None, layer, "koema-painel".into(), &c.qh, ());
    layer.set_anchor(Anchor::Bottom | Anchor::Left);
    layer.set_size(PANEL_SIZE.0, PANEL_SIZE.1);
    layer.set_keyboard_interactivity(interactivity);
    surface.commit();
    koema_comp.roundtrip(c);

    let (serial, _, _) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    let green = |_, _| [0, 255, 0, 255];
    let (width, height) = (PANEL_SIZE.0 as i32, PANEL_SIZE.1 as i32);
    surface.attach(Some(&c.painted_buffer(&shm, width, height, Some(green))), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    Bar { surface, layer }
}

pub struct Menu {
    pub surface: wl_surface::WlSurface,
    pub xdg_surface: xdg_surface::XdgSurface,
    pub popup: xdg_popup::XdgPopup,
}

impl Menu {
    /// As GTK closes a menu: the popup, then its surfaces.
    pub fn destroy(&self) {
        self.popup.destroy();
        self.xdg_surface.destroy();
        self.surface.destroy();
    }
}

/// What GTK does, through gtk4-layer-shell, for a menu of a superfície ancorada: an xdg_popup
/// without parent given to the layer surface, grabbing with the serial of the press that
/// opened it. `size` big, above the `anchor` rectangle of the parent, slid sideways to stay on
/// screen. Painted red.
pub fn open_menu(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    parent: &Bar,
    seat: &wl_seat::WlSeat,
    serial: u32,
    anchor: (i32, i32, i32, i32),
    size: (i32, i32),
) -> Menu {
    use xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let shm: wl_shm::WlShm = c.bind(1);
    let positioner = wm_base.create_positioner(&c.qh, ());
    positioner.set_size(size.0, size.1);
    positioner.set_anchor_rect(anchor.0, anchor.1, anchor.2, anchor.3);
    positioner.set_anchor(Anchor::Top);
    positioner.set_gravity(Gravity::Top);
    positioner.set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let popup = xdg_surface.get_popup(None, &positioner, &c.qh, ());
    parent.layer.get_popup(&popup);
    popup.grab(seat, serial);
    surface.commit();
    koema_comp.roundtrip(c);

    xdg_surface.ack_configure(*c.events.xdg_configures.last().expect("popup configure"));
    let red = |_, _| [0, 0, 255, 255];
    surface.attach(Some(&c.painted_buffer(&shm, size.0, size.1, Some(red))), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    Menu {
        surface,
        xdg_surface,
        popup,
    }
}

/// A toplevel that asks to be maximised before its first commit, then commits a buffer of
/// the configured size.
pub fn open_maximized_window(koema_comp: &mut Headless, c: &mut TestClient) -> wl_surface::WlSurface {
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let shm: wl_shm::WlShm = c.bind(1);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_maximized();
    surface.commit();
    koema_comp.roundtrip(c);

    xdg_surface.ack_configure(*c.events.xdg_configures.last().unwrap());
    let (width, height) = *c.events.toplevel_sizes.last().unwrap();
    surface.attach(Some(&c.shm_buffer(&shm, width, height)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    surface
}

pub fn window_geometry(
    koema_comp: &Headless,
    server_surface: &ServerSurface,
) -> Option<Rectangle<i32, smithay::utils::Logical>> {
    let window = koema_comp
        .state
        .space
        .elements()
        .find(|w| w.wl_surface().as_deref() == Some(server_surface))?;
    koema_comp.state.space.element_geometry(window)
}

/// A test client with one mapped window, holding the seat's keyboard and pointer.
pub struct App {
    pub client: TestClient,
    pub surface: wl_surface::WlSurface,
    pub xdg_surface: xdg_surface::XdgSurface,
    pub toplevel: xdg_toplevel::XdgToplevel,
    pub shm: wl_shm::WlShm,
    pub seat: wl_seat::WlSeat,
    pub pointer: wl_pointer::WlPointer,
    /// From [`Headless::open_decorated_app`]; to be destroyed before the toplevel.
    pub decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
}

impl Headless {
    /// Connects a new client and maps one width x height window from it.
    pub fn open_app(&mut self, width: i32, height: i32) -> App {
        self.open_app_with(width, height, |_, _| {})
    }

    /// Like [`open_app`](Self::open_app), for an app that asks for a decoration mode before
    /// its first commit: `None` takes Koema Comp's choice, `Some` insists on one.
    pub fn open_decorated_app(
        &mut self,
        width: i32,
        height: i32,
        mode: Option<zxdg_toplevel_decoration_v1::Mode>,
    ) -> App {
        let mut decoration = None;
        let app = self.open_app_with(width, height, |client, toplevel| {
            let manager: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1 = client.bind(1);
            let object = manager.get_toplevel_decoration(toplevel, &client.qh, ());
            if let Some(mode) = mode {
                object.set_mode(mode);
            }
            decoration = Some(object);
        });
        App { decoration, ..app }
    }

    /// Opens a window as [`open_app`](Self::open_app) does, calling `setup` on the toplevel
    /// right before its first commit.
    pub fn open_app_with(
        &mut self,
        width: i32,
        height: i32,
        setup: impl FnOnce(&TestClient, &xdg_toplevel::XdgToplevel),
    ) -> App {
        let client = self.connect();
        self.open_app_on(client, width, height, |c, _, toplevel| setup(c, toplevel))
    }

    /// Opens a window as [`open_app_with`](Self::open_app_with) does, from `client`: one
    /// connected with [`connect_with`](Self::connect_with)'s data; `setup` gets its surface too.
    pub fn open_app_on(
        &mut self,
        mut client: TestClient,
        width: i32,
        height: i32,
        setup: impl FnOnce(&TestClient, &wl_surface::WlSurface, &xdg_toplevel::XdgToplevel),
    ) -> App {
        let compositor: wl_compositor::WlCompositor = client.bind(6);
        let wm_base: xdg_wm_base::XdgWmBase = client.bind(6);
        let shm: wl_shm::WlShm = client.bind(1);
        let seat: wl_seat::WlSeat = client.bind(9);
        seat.get_keyboard(&client.qh, ());
        let pointer = seat.get_pointer(&client.qh, ());

        let surface = compositor.create_surface(&client.qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &client.qh, ());
        let toplevel = xdg_surface.get_toplevel(&client.qh, ());
        setup(&client, &surface, &toplevel);
        surface.commit();
        self.roundtrip(&mut client);
        let mut app = App {
            client,
            surface,
            xdg_surface,
            toplevel,
            shm,
            seat,
            pointer,
            decoration: None,
        };
        self.redraw(&mut app, width, height);
        app
    }

    /// Acks the latest configure and commits a new width x height buffer, as an app does.
    pub fn redraw(&mut self, app: &mut App, width: i32, height: i32) {
        let serial = *app.client.events.xdg_configures.last().expect("a configure");
        app.xdg_surface.ack_configure(serial);
        let buffer = app.client.shm_buffer(&app.shm, width, height);
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.commit();
        self.roundtrip(&mut app.client);
    }

    /// Redraws at the size of the latest xdg_toplevel.configure.
    pub fn redraw_at_configured_size(&mut self, app: &mut App) {
        let (width, height) = *app.client.events.toplevel_sizes.last().expect("a configure");
        self.redraw(app, width, height);
    }

    pub fn window(&self, app: &App) -> WindowElement {
        let server_surface: ServerSurface = app
            .client
            .server_client
            .object_from_protocol_id(&self.state.display_handle, app.surface.id().protocol_id())
            .unwrap();
        self.state
            .space
            .elements()
            .find(|w| w.wl_surface().as_deref() == Some(&server_surface))
            .cloned()
            .expect("window is in the space")
    }

    pub fn geometry(&self, app: &App) -> Rectangle<i32, Logical> {
        self.state.space.element_geometry(&self.window(app)).unwrap()
    }

    /// Windows from bottom to top.
    pub fn stacking(&self) -> Vec<WindowElement> {
        self.state.space.elements().cloned().collect()
    }

    pub fn place(&mut self, app: &App, x: i32, y: i32) {
        let window = self.window(app);
        self.state.space.map_element(window, (x, y), false);
    }

    pub fn sync(&mut self, apps: &mut [&mut App]) {
        for app in apps {
            self.roundtrip(&mut app.client);
        }
    }

    pub fn motion(&mut self, x: f64, y: f64) {
        self.state.pointer_motion(Point::from((x, y)), time());
    }

    pub fn press(&mut self, button: u32) {
        self.state.pointer_button(button, ButtonState::Pressed, time());
    }

    pub fn release(&mut self, button: u32) {
        self.state.pointer_button(button, ButtonState::Released, time());
    }

    /// A left click at `millis` ms: [`click`](Self::click) clicks at 0 ms, so two of those
    /// are as close as a double click.
    pub fn click_at_time(&mut self, x: f64, y: f64, millis: u32) {
        self.motion(x, y);
        let time = InputTime::from_millis(millis);
        self.state.pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        self.state.pointer_button(BTN_LEFT, ButtonState::Released, time);
    }

    pub fn click(&mut self, x: f64, y: f64) {
        self.motion(x, y);
        self.press(BTN_LEFT);
        self.release(BTN_LEFT);
    }

    /// Holds the window modifier and drags with `button` from one point to another.
    pub fn modifier_drag(&mut self, button: u32, from: (f64, f64), to: (f64, f64)) {
        self.state.key(KEY_LEFTALT, KeyState::Pressed, time());
        self.motion(from.0, from.1);
        self.press(button);
        self.motion(to.0, to.1);
        self.release(button);
        self.state.key(KEY_LEFTALT, KeyState::Released, time());
    }

    /// Presses `keys` in order and releases them in reverse, as a hand does a shortcut.
    pub fn chord(&mut self, keys: &[Keycode]) {
        for &key in keys {
            self.state.key(key, KeyState::Pressed, time());
        }
        for &key in keys.iter().rev() {
            self.state.key(key, KeyState::Released, time());
        }
    }

    /// Saves `text` as the koema-comp.toml of a configuration folder of its own, named after
    /// `name`, and reads it as Koema Comp reads a saved file.
    pub fn configure(&mut self, name: &str, text: &str) {
        let dir = config_dir(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
        self.state.load_config(&dir);
    }

    /// No gap, margin nor border in Tiling, so each window of a layout fills its tile.
    pub fn without_tiling_room(&mut self) {
        let name = format!(
            "no-tiling-room-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        self.configure(&name, "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n");
    }

    pub fn type_key(&mut self, evdev_code: u32) {
        let keycode = Keycode::new(evdev_code + 8); // xkb keycodes are evdev codes + 8
        self.state.key(keycode, KeyState::Pressed, time());
        self.state.key(keycode, KeyState::Released, time());
    }
}

/// The folder [`Headless::configure`] writes `name`'s file in: one for each test, since tests
/// run side by side and one reading the file another is writing would get no settings at all.
pub fn config_dir(name: &str) -> std::path::PathBuf {
    let test = format!("{}-{:?}", std::process::id(), std::thread::current().id());
    std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("configure-{name}-{test}"))
}

/// How many Áreas de Trabalho `output` has, and which one it shows.
pub fn workspaces(koema_comp: &Headless, output: &Output) -> (usize, usize) {
    let workspaces = &koema_comp.state.workspaces[output];
    (workspaces.list.len(), workspaces.visible)
}

pub fn time() -> InputTime {
    InputTime::from_millis(0)
}

// xkb keycodes are evdev codes + 8
pub const KEY_LEFTALT: Keycode = Keycode::new(56 + 8);
pub const KEY_LEFTMETA: Keycode = Keycode::new(125 + 8);
pub const KEY_LEFTSHIFT: Keycode = Keycode::new(42 + 8);
pub const KEY_ENTER: Keycode = Keycode::new(28 + 8);
pub const KEY_E: Keycode = Keycode::new(18 + 8);
pub const KEY_F4: Keycode = Keycode::new(62 + 8);
pub const KEY_UP: Keycode = Keycode::new(103 + 8);
pub const KEY_DOWN: Keycode = Keycode::new(108 + 8);
pub const KEY_LEFT: Keycode = Keycode::new(105 + 8);
pub const KEY_RIGHT: Keycode = Keycode::new(106 + 8);
pub const KEY_A: u32 = 30;
pub const KEY_B: u32 = 48;

/// The shell's bar with its Efeitos de Fundo object.
pub fn open_bar_with_effects(
    koema_comp: &mut Headless,
    shell: &mut TestClient,
) -> (Bar, koema_surface_effects_v1::KoemaSurfaceEffectsV1) {
    let bar = open_bar(koema_comp, shell);
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(2);
    let effects = manager.get_surface_effects(&bar.surface, &shell.qh, ());
    koema_comp.roundtrip(shell);
    (bar, effects)
}

/// The shell's bar with its Efeitos de Fundo object, the manager bound at `version`.
pub fn open_bar_with_effects_at(
    koema_comp: &mut Headless,
    shell: &mut TestClient,
    version: u32,
) -> (Bar, koema_surface_effects_v1::KoemaSurfaceEffectsV1) {
    let bar = open_bar(koema_comp, shell);
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(version);
    let effects = manager.get_surface_effects(&bar.surface, &shell.qh, ());
    koema_comp.roundtrip(shell);
    (bar, effects)
}

/// The tone Koema Comp draws the Desfoque behind `surface` with.
pub fn tone_of(koema_comp: &Headless, c: &TestClient, surface: &wl_surface::WlSurface) -> Tone {
    koema_comp::effects::surface_tone(&koema_comp.server_surface(c, surface))
}

/// The Desfoque Koema Comp draws behind `surface`, in surface-local coordinates.
pub fn blur_of(koema_comp: &Headless, c: &TestClient, surface: &wl_surface::WlSurface) -> Option<BlurParams> {
    koema_comp::effects::surface_blur(&koema_comp.server_surface(c, surface))
}

/// What the Vidro Líquido of `surface` adds to its Desfoque.
pub fn glass_of(koema_comp: &Headless, c: &TestClient, surface: &wl_surface::WlSurface) -> Option<Glass> {
    koema_comp::effects::surface_glass(&koema_comp.server_surface(c, surface))
}

pub fn blur(x: i32, y: i32, w: i32, h: i32, corner_radius: i32, strength: u32) -> Option<BlurParams> {
    Some(BlurParams {
        region: Rectangle::new((x, y).into(), (w, h).into()),
        corner_radius,
        strength,
    })
}

// "Imagem renderizada" on the compositor's own element list: needs Mesa's software EGL
// device, like tests/blur.rs.

pub fn software_renderer() -> GlesRenderer {
    // Every renderer of the process shares the one EGLDisplay of the software device, and the
    // display calls eglTerminate when its last handle drops: a test ending then undid the display
    // a test starting had just got (InitFailed(NotInitialized)). So the process keeps one handle
    // for good, and one test at a time opens its context.
    static DISPLAY: std::sync::Mutex<Option<EGLDisplay>> = std::sync::Mutex::new(None);
    let mut kept = DISPLAY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let display = kept.get_or_insert_with(|| {
        let device = EGLDevice::enumerate()
            .expect("EGL device enumeration failed")
            .find(|device| device.is_software())
            .expect("no Mesa software EGL device (EGL_MESA_device_software); install mesa");
        unsafe { EGLDisplay::new(device) }.expect("EGLDisplay on the software device")
    });
    let context = EGLContext::new(display).expect("EGLContext");
    unsafe { GlesRenderer::new(context) }.expect("GlesRenderer")
}

/// Draws the output from scratch as Koema Comp does and returns its RGBA pixels, row 0 on top.
pub fn render(
    koema_comp: &mut Headless,
    effects: &mut BackgroundEffects,
    renderer: &mut GlesRenderer,
) -> Vec<u8> {
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(&koema_comp.output);
    effects
        .draw(
            &mut koema_comp.state,
            &koema_comp.output,
            renderer,
            &mut framebuffer,
            &mut damage_tracker,
            0,
        )
        .unwrap();
    pixels(renderer, &framebuffer)
}

/// Draws `output`, whatever its size, from scratch as Koema Comp does: its size and its RGBA
/// pixels, row 0 on top.
pub fn render_output(
    koema_comp: &mut Headless,
    output: &Output,
    effects: &mut BackgroundEffects,
    renderer: &mut GlesRenderer,
) -> ((i32, i32), Vec<u8>) {
    let size = output.current_mode().unwrap().size;
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(output);
    effects
        .draw(
            &mut koema_comp.state,
            output,
            renderer,
            &mut framebuffer,
            &mut damage_tracker,
            0,
        )
        .unwrap();
    let whole = Rectangle::from_size((size.w, size.h).into());
    let mapping = renderer
        .copy_framebuffer(&framebuffer, whole, Fourcc::Abgr8888)
        .unwrap();
    ((size.w, size.h), renderer.map_texture(&mapping).unwrap().to_vec())
}

pub fn pixels(renderer: &mut GlesRenderer, framebuffer: &GlesTarget<'_>) -> Vec<u8> {
    let mapping = renderer
        .copy_framebuffer(
            framebuffer,
            Rectangle::from_size(OUTPUT_SIZE.into()),
            Fourcc::Abgr8888,
        )
        .unwrap();
    let pixels = renderer.map_texture(&mapping).unwrap().to_vec();
    drop(mapping);
    // the buffer of a reading is deleted when the renderer next finishes a frame: a screen that has
    // not changed draws none, and a test reading it over and over (a film) would keep one buffer
    // of the whole monitor for each reading
    renderer.cleanup_texture_cache().unwrap();
    pixels
}

pub fn red_at(image: &[u8], x: i32, y: i32) -> u8 {
    image[((y * OUTPUT_SIZE.0 + x) * 4) as usize]
}
