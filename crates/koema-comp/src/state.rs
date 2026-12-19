// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ffi::OsString,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        egl::EGLDevice,
        input::InputTime,
        renderer::{ImportDma, gles::GlesRenderer},
    },
    desktop::{
        PopupManager, Space, WindowSurfaceType, layer_map_for_output, utils::send_frames_surface_tree,
    },
    input::{
        Seat, SeatState,
        keyboard::{KeyboardHandle, Keycode},
        pointer::CursorImageStatus,
    },
    output::{Mode as OutputMode, Output, PhysicalProperties, Scale},
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, Mode, PostAction,
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            Display, DisplayHandle,
            backend::{ClientData, ClientId, DisconnectReason, GlobalId},
            protocol::wl_surface::WlSurface,
        },
    },
    utils::{Logical, Physical, Point, Rectangle, SERIAL_COUNTER, Serial, Size, Transform},
    wayland::{
        compositor::{CompositorClientState, CompositorState, SurfaceData},
        cursor_shape::CursorShapeManagerState,
        dmabuf::{DmabufFeedbackBuilder, DmabufState},
        fractional_scale::{FractionalScaleManagerState, with_fractional_scale},
        output::OutputManagerState,
        pointer_constraints::PointerConstraintsState,
        relative_pointer::RelativePointerManagerState,
        selection::{data_device::DataDeviceState, primary_selection::PrimarySelectionState},
        shell::{
            wlr_layer::{Layer, WlrLayerShellState},
            xdg::{XdgShellState, decoration::XdgDecorationState, dialog::XdgDialogState},
        },
        shm::ShmState,
        socket::ListeningSocketSource,
        viewporter::ViewporterState,
        xdg_activation::XdgActivationState,
        xdg_toplevel_tag::XdgToplevelTagManager,
        xwayland_shell::XWaylandShellState,
    },
    xwayland::X11Wm,
};

use koema_config::koema_comp::KoemaComp;

use crate::{
    animation::Clock,
    cursor::Cursor,
    focus::KeyboardFocusTarget,
    frame,
    handlers::{compositor, xdg_shell},
    tiling::front_in_sight,
    window::WindowElement,
    workspaces::{Workspace, Workspaces},
    xwayland::XWaylandProcess,
};

/// The refresh rate of Koema Comp's monitor, in mHz (Smithay's unit). As a window in another
/// session Koema Comp cannot know the host monitor's, so it says 60 Hz.
pub(crate) const REFRESH_MHZ: i32 = 60_000;

/// How long one refresh of `output` lasts.
pub(crate) fn refresh_interval(output: &Output) -> Duration {
    let refresh = output
        .current_mode()
        .map_or(REFRESH_MHZ, |mode| mode.refresh.max(1000)) as u64;
    // to the ns: at 200 Hz, cut to the µs, it was 1 µs short a retrace, ms off after an idle minute
    Duration::from_nanos(1_000_000_000_000 / refresh)
}

/// How long the `wl_output` global of a monitor that went away is kept for clients that were
/// binding it right then.
const RETIRED_GLOBAL_DELAY: Duration = Duration::from_secs(10);

type DmabufImport = Box<dyn FnMut(&Dmabuf) -> bool>;
pub type EarlyImport = Box<dyn FnMut(&WlSurface)>;

/// Where a window was, relative to its monitor's origin, and how big its content was before it
/// was maximised or put in tela cheia: what it goes back to when it is neither any more.
#[derive(Default)]
struct FloatingGeometry(RefCell<Option<Rectangle<i32, Logical>>>);

/// Where `window` was on its monitor and its content size before it was maximised, put in tela
/// cheia or taken by a layout, to go back to; kept no longer.
pub(crate) fn floating_geometry(window: &WindowElement) -> Option<Rectangle<i32, Logical>> {
    let saved = window.user_data().get::<FloatingGeometry>()?;
    saved.0.take()
}

/// Each monitor is checked and paced on its own.
#[derive(Default)]
struct Pacing {
    redraw_queued: bool,
    /// Its last redraw check drew an animation that is not over.
    animating: bool,
    /// A timer will queue a redraw check: the last one drew nothing while an animation ran.
    recheck_due: bool,
    /// When frame callbacks were last sent, and when the next ones are due after a redraw
    /// check that drew nothing (see [`State::send_frame_callbacks`]).
    frame_callbacks_sent: Option<Instant>,
    frame_callbacks_due: Option<Instant>,
}

/// The compositor state, independent of any backend: `main` drives it with winit, the
/// headless tests drive it by hand.
pub struct State {
    pub start_time: std::time::Instant,
    pub display_handle: DisplayHandle,

    pub space: Space<WindowElement>,
    /// Each monitor's Áreas de Trabalho.
    pub workspaces: HashMap<Output, Workspaces>,
    /// Áreas de Trabalho kept while there is no monitor, with the size of the monitor their
    /// windows are placed on.
    pub(crate) parked: Vec<(Workspace, Size<i32, Logical>)>,
    /// The minimised windows, in the order they were minimised, on any Área de Trabalho.
    pub(crate) minimized_order: Vec<WindowElement>,
    /// The `wl_output` globals of monitors that went away, hidden from clients since then;
    /// removed once no client can be binding them any more.
    retired_globals: Vec<(GlobalId, Instant)>,
    /// The `wl_output` global of each monitor in the layout, to retire it when it leaves.
    output_globals: HashMap<Output, GlobalId>,
    /// The monitors that are lit but not in the layout: each one `koema-comp.toml` says mirrors
    /// another, so it is in no space, has no `wl_output` global, Áreas de Trabalho
    /// or layer surfaces, and shows its source's picture (see `BackgroundEffects::draw_mirror`).
    /// A monitor just plugged in is here until [`sync_mirrors`](Self::sync_mirrors) decides.
    pub mirrors: Vec<Output>,

    // Smithay State
    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub xdg_activation_state: XdgActivationState,
    /// The serial of the last button or key press delivered to any client, or to none: an app's
    /// activation token made with an older press of its own is not granted, as the user has
    /// done something else since.
    pub last_press: Option<Serial>,
    /// The surface whose pointer constraint is active (see `pointer_constraints.rs`).
    pub(crate) constrained: Option<WlSurface>,
    /// Where the host's pointer was at its last move, in the window mode, which gives places
    /// and no motion.
    pub(crate) host_pointer: Option<Point<f64, Logical>>,
    pub layer_shell_state: WlrLayerShellState,
    pub shm_state: ShmState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<State>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    pub popups: PopupManager,
    pub dmabuf_state: DmabufState,
    /// Imports an app's dmabuf into the renderer Koema Comp draws with; set by the mode's glue
    /// along with the linux-dmabuf global (see [`create_dmabuf_global`](Self::create_dmabuf_global)).
    pub(crate) dmabuf_import: Option<DmabufImport>,
    /// The `linux-drm-syncobj-v1` global and what the commits that wait on it hold; empty
    /// until the real session offers it (see [`create_syncobj_global`](Self::create_syncobj_global)).
    pub(crate) explicit_sync: crate::explicit_sync::ExplicitSync,
    /// Takes a surface's new content into the renderer as it is committed, between frames: a
    /// whole window sent through `wl_shm` took 3 to 5 ms of the frame that first drew it
    ///. `None` leaves it to the frame.
    pub early_import: Option<EarlyImport>,

    pub xwayland_shell_state: XWaylandShellState,
    /// The X11 window manager, while XWayland runs.
    pub xwm: Option<X11Wm>,
    pub(crate) xwayland: XWaylandProcess,

    pub seat: Seat<Self>,
    /// The window that had the keyboard before a superfície ancorada took it, to give it back.
    pub(crate) focus_before_layer: Option<WindowElement>,
    /// The Koema Shell told to give the keyboard to its taskbar, and when: it may, for a second.
    pub(crate) taskbar_keyboard_asked: Option<(
        smithay::reexports::wayland_server::backend::ClientId,
        std::time::Duration,
    )>,
    /// The same for a bar of the Ilha: the Koema Shell told to give the keyboard to one, and when.
    pub(crate) island_keyboard_asked: Option<(
        smithay::reexports::wayland_server::backend::ClientId,
        std::time::Duration,
    )>,
    /// The bar of the Ilha that had the keyboard when a Painel took it from it, to give it back
    /// to when the Painel goes.
    pub(crate) island_before_panel:
        Option<smithay::reexports::wayland_server::protocol::wl_surface::WlSurface>,
    pub(crate) title_bar_pointer: frame::TitleBarPointer,
    pub cursor: Cursor,

    /// Something may have changed on screen since the last redraw check: a client request,
    /// an input event or a monitor resize. Set generously; the damage tracker then decides
    /// whether there is anything to draw. The next check of any monitor hands it on to every
    /// monitor (see [`redraw_queued_on`](Self::redraw_queued_on)).
    pub redraw_queued: bool,
    pacing: HashMap<Output, Pacing>,
    /// What time it is for the animations: [`Clock::Off`] until a mode's glue, or a test, sets
    /// one.
    pub clock: Clock,
    /// The event loop, for Koema Comp's own timers: set by `main`, absent in the tests.
    pub loop_handle: Option<LoopHandle<'static, State>>,
    /// Seconds since local midnight, for the night light's schedule; a test replaces it.
    pub local_clock: fn() -> f64,
    /// The timer that wakes the loop at the switch times of the night light's schedule.
    pub(crate) night_light_timer: Option<smithay::reexports::calloop::RegistrationToken>,
    pub(crate) clipboard: crate::clipboard::Clipboard,
    /// The layout change waiting for its windows to draw their new size, if one is.
    pub(crate) layout_wait: Option<crate::tiling::LayoutWait>,
    /// The window that had the keyboard focus when a window opened in an Área de Trabalho in
    /// Tiling, and that one: the first keeps the look of the focus until the arrangement with
    /// the new one shows.
    pub(crate) kept_focus_look: Option<(WindowElement, WindowElement)>,
    /// The Áreas de Trabalho, by number, a rule sent a window to that were not there, which
    /// the log told once.
    pub missing_workspaces_told: Vec<u32>,
    /// The windows opening.
    pub(crate) openings: Vec<crate::animation::Opening>,
    /// The windows gliding to where a change of their layout put them.
    pub(crate) movings: Vec<crate::animation::Moving>,
    /// The layout changes as the pointer drags a divide or drops a window: nothing glides.
    pub(crate) by_pointer: bool,
    /// The windows that closed and are still drawn as their pictures.
    pub(crate) closings: Vec<crate::animation::Closing>,
    /// The windows minimising or coming back.
    pub(crate) minimizings: Vec<crate::animation::Minimizing>,
    /// The monitors whose Áreas de Trabalho are sliding.
    pub(crate) slides: HashMap<Output, crate::animation::Slide>,
    /// The Painéis growing from their buttons or closing back into them.
    pub(crate) panels: Vec<crate::animation::Panel>,

    /// The scale the user chose for a monitor, by its name (`--scale`); a monitor not here
    /// gets [`scale::automatic`]. Read when the monitor is registered.
    pub chosen_scales: HashMap<String, f64>,
    /// The monitors the file's `rotation` turned, by name: one the file stops naming goes back.
    pub(crate) file_rotated: HashSet<String>,
    /// Koema Comp is a window in another session, its monitors slices of it: of the file's
    /// arrangement only the scale applies.
    pub window_mode: bool,
    /// The login mode (`--login`): the one app of `-c` is the login screen, whole on every
    /// monitor, with no shortcut but the switch to another TTY.
    pub login_mode: bool,
    /// The leitor de tela (Orca), in the real session and on the login screen only.
    pub screen_reader: Option<crate::screen_reader::ScreenReader>,
    /// When the keyboard focus is sent again, so that the leitor de tela notices a surface
    /// that was already active when it came up (see [`State::nudge_screen_reader`]).
    pub(crate) screen_reader_nudge: Option<crate::screen_reader_state::Nudge>,
    /// A key reached the lock screen or the login screen since it got the keyboard: the nudge
    /// is then no more (see [`State::nudge_screen_reader`]).
    pub(crate) screen_reader_keys: bool,
    /// `appearance.toml` was read at least once.
    pub(crate) appearance_known: bool,
    /// The login screen's folder: where a session tells the next login screen the user's
    /// `[accessibility]`, and where the login screen keeps its own (none in tests).
    pub login_state_dir: Option<std::path::PathBuf>,
    /// The monitors plugged in, on or off, as the real session's glue last found them (see
    /// [`State::set_connected`]); empty in the other modes, where the registered monitors are all.
    pub connected: Vec<crate::arrangement::Connected>,
    /// The input devices of the real session by kind, for the canal de consultas; `None` in
    /// the window mode, where they are the host session's.
    pub input_devices: Option<crate::query::InputDevices>,
    /// The real session's input devices plugged in, which get the options of `[mouse]` and
    /// `[touchpad]` (see [`State::device_added`]).
    pub(crate) devices: Vec<Box<dyn crate::devices::Device>>,
    /// The keymap is the `us` Koema Comp fell back to at the start, not the XKB variables' one.
    pub(crate) keymap_fell_back: bool,
    /// The arrangement may want other modes or other monitors on: the real session's glue looks
    /// at [`State::wanted_mode`] again, and clears it.
    pub arrangement_changed: bool,
    /// The error in [`State::config_errors`] of an arrangement the monitors plugged in now
    /// cannot show (see [`State::check_arrangement`]).
    pub(crate) arrangement_error: Option<koema_config::FileError>,
    /// Where the configuration was last read from.
    pub(crate) config_dir: std::path::PathBuf,

    /// `--lists-for-all-apps`: the window list and the Áreas de Trabalho list are offered to
    /// every client, not only to the Koema Shell. Read when a client looks at the globals, so
    /// set it before any client connects.
    pub lists_for_all_apps: Arc<AtomicBool>,

    /// The quit shortcut was pressed: the event loop ends after this dispatch.
    pub quit_requested: bool,
    /// Switches to the TTY with this number; only the real session has one, and Ctrl+Alt+F1
    /// to F12 reach the apps without it.
    pub switch_vt: Option<Box<dyn FnMut(i32)>>,
    /// Keys whose press was a shortcut, so their release is kept from the app too.
    pub(crate) suppressed_keys: Vec<Keycode>,
    /// The windows that had the keyboard, the last first: the order of the window switcher.
    pub(crate) focus_history: Vec<WindowElement>,
    /// The window switcher, while it is open, and whether the modifier of its chord was let go.
    pub(crate) switcher: Option<crate::switcher::Switcher>,
    pub(crate) switcher_ends: bool,
    /// The Super key held alone in the real session, whose release opens the Menu Iniciar
    /// unless another key or a button was pressed meanwhile.
    pub(crate) super_tap: Option<Keycode>,
    /// A drag whose source is a Wayland app is under way: Esc cancels it (see
    /// [`State::filter_shortcut`]).
    pub(crate) wayland_drag: bool,
    /// The pointer buttons held, as the host told, for it to be told they are let go if it cannot.
    pub(crate) buttons_down: Vec<u32>,
    /// The window lists clients bound, and what they were told.
    pub(crate) foreign_toplevels: crate::foreign_toplevel::ForeignToplevels,
    /// The Áreas de Trabalho lists clients bound, and what they were told.
    pub ext_workspaces: crate::ext_workspace::ExtWorkspaces,
    /// The `koema_shell_v1` objects the Koema Shell bound, and what they were told.
    pub(crate) koema_shells: crate::koema_shell::KoemaShells,
    /// The Painel de Configurações' requests for the keys of the shortcuts.
    pub(crate) shortcuts_inhibit: crate::painel::ShortcutsInhibit,
    /// The pictures of the screen asked for and not yet taken (see [`crate::screencopy`]).
    pub(crate) captures: Vec<crate::screencopy::Capture>,
    /// When a picture was last given to a client that asked for it (see [`Self::tell_sharing`]).
    pub last_capture: Option<Instant>,
    /// `KOEMA_COMP_DIRECT_SCANOUT=1`: a monitor showing one opaque full-screen window may show
    /// its buffer as it is (see [`crate::direct`]). Off, no frame does any work for it.
    pub direct_scanout: bool,
    /// What the window that is a candidate for direct scanout is told of the formats (see
    /// [`crate::direct`]).
    pub(crate) scanout: crate::direct::Feedback,
    /// The timer that ends the sign of a shared screen, while one is set.
    pub(crate) sharing_timer: Option<smithay::reexports::calloop::RegistrationToken>,
    /// The `ext_image_copy_capture` sessions and frames (see [`crate::ext_capture`]).
    pub(crate) ext_capture: crate::ext_capture::ExtCapture,
    /// The screenshots (see [`crate::screenshot`]).
    pub screenshots: crate::screenshot::Screenshots,
    /// The recording of the screen (see [`crate::recording`]).
    pub recording: crate::recording::Recording,
    /// The pictures of windows asked for and not yet taken (see [`crate::thumbnail`]).
    pub(crate) thumbnails: Vec<crate::thumbnail::Asked>,
    /// How many pictures of windows were taken: for the tests of when the Koema Shell asks.
    pub thumbnails_taken: u64,
    /// And how many were asked for.
    pub thumbnails_asked: u64,
    /// The session lock (see [`crate::lock`]).
    pub(crate) lock: crate::lock::Lock,
    /// What Koema Comp has of logind (see [`crate::logind`]).
    pub(crate) logind: crate::logind::Logind,
    /// The idleness protocols; absent until Koema Comp has its event loop.
    pub(crate) idle: Option<crate::idle::Idle>,

    /// `koema-comp.toml` as it is in force (see [`State::load_config`]).
    pub(crate) config: KoemaComp,
    /// What is wrong with Koema Comp's configuration files now, as they were last read.
    pub config_errors: Vec<koema_config::FileError>,
    /// `appearance.toml` as it is in force.
    pub(crate) appearance: koema_config::appearance::Appearance,
    /// Claro ou escuro of the Tema `shell.toml` chooses, which the Moldura follows (see
    /// [`State::load_config`]).
    pub(crate) color_scheme: koema_config::appearance::ColorScheme,
    /// The quality level the effects are drawn at: `[effects] quality`, or for `auto` the
    /// renderer's (see [`State::decide_quality`], its only writer outside the tests, which set
    /// it to draw at a level).
    pub quality: koema_config::koema_comp::Level,
    /// The renderer's name, as `GL_RENDERER` gives it; `None` until a mode's glue makes its
    /// renderer, as in the tests.
    pub renderer: Option<String>,
    /// Where the next frame drawn is also saved as a picture (the `picture` query): how
    /// a person sees the real session's screen.
    pub picture_asked: Option<std::path::PathBuf>,
    /// `--screen-pictures-for-all-apps`: the `picture` query answers, to any program that opens
    /// the socket. Off, it is refused: no Wayland capture protocol reaches such a program, and
    /// no query or command may read what the screen shows.
    pub screen_pictures_for_all_apps: bool,
    /// The monitors are turned off (see [`State::power_off_monitors`]).
    pub(crate) monitors_off: bool,
    /// The socket's event stream: who subscribed and what they were last told.
    pub events: crate::query::Events,
}

/// `location` moved the least that puts the top left corner of a window of `size` inside
/// `area`, and at least [`REACHABLE`] of the window: its title bar can be reached. A window
/// partly past the right or bottom edge stays where it is.
pub(crate) fn inside(
    location: Point<i32, Logical>,
    size: Size<i32, Logical>,
    area: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let x = location
        .x
        .min(area.loc.x + area.size.w - size.w.min(REACHABLE))
        .max(area.loc.x);
    let y = location
        .y
        .min(area.loc.y + area.size.h - size.h.min(REACHABLE))
        .max(area.loc.y);
    Point::from((x, y))
}

/// Like [`inside`], but a window that fits in `area` is wholly inside it afterwards, for one
/// sent to another monitor: its title bar and buttons are all in reach.
pub(crate) fn whole_inside(
    location: Point<i32, Logical>,
    size: Size<i32, Logical>,
    area: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let fit = |at: i32, start: i32, room: i32, extent: i32| {
        if extent <= room {
            at.min(start + room - extent).max(start)
        } else {
            at
        }
    };
    let whole = Point::from((
        fit(location.x, area.loc.x, area.size.w, size.w),
        fit(location.y, area.loc.y, area.size.h, size.h),
    ));
    inside(whole, size, area)
}

/// How much of a window, across and down, a monitor's edge leaves in sight at least.
const REACHABLE: i32 = 64;

impl State {
    /// Registers the globals, the seat and the space. Creates no window, socket or renderer.
    pub fn new(dh: &DisplayHandle) -> Self {
        let start_time = std::time::Instant::now();
        let dh = dh.clone();

        // Here we initialize implementations of some wayland protocols
        // Some of them require us to implement traits on the State state,
        // you can find those implementations in the `crate::handlers` module

        // Initialize protocols needed for displaying windows
        let compositor_state = CompositorState::new::<Self>(&dh);
        // apps are told only what Koema Comp does: no window menu, so they show no button for it
        let xdg_shell_state = XdgShellState::new_with_capabilities::<Self>(
            &dh,
            [
                xdg_toplevel::WmCapabilities::Maximize,
                xdg_toplevel::WmCapabilities::Fullscreen,
                xdg_toplevel::WmCapabilities::Minimize,
            ],
        );
        // an app asks for its window to be brought to the user
        let xdg_activation_state = XdgActivationState::new::<Self>(&dh);
        // Koema Comp prefers to draw the windows' frames
        XdgDecorationState::new::<Self>(&dh);
        // a child says it is modal: the keyboard stays with it (see `modal_front`)
        XdgDialogState::new::<Self>(&dh);
        // a window's tag: Onda's small window starts kept on top (see `rule_on_top_by_tag`)
        XdgToplevelTagManager::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let popups = PopupManager::default();

        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);

        // Data device is responsible for clipboard and drag-and-drop
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        // the selection that middle click pastes
        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        // only XWayland's own client sees it
        let xwayland_shell_state = XWaylandShellState::new::<Self>(&dh);

        // Protocolo Koema: Efeitos de Fundo
        crate::effects::create_global(&dh);
        // the window list a Barra de Tarefas shows and controls, and the Áreas de Trabalho it
        // shows and controls: only the Koema Shell's by default
        let lists_for_all_apps = Arc::new(AtomicBool::new(false));
        crate::foreign_toplevel::create_global(&dh, lists_for_all_apps.clone());
        crate::ext_workspace::create_global(&dh, lists_for_all_apps.clone());
        // Protocolo Koema: what the Koema Shell needs beyond those two, such as each window's Área
        crate::koema_shell::create_global(&dh);
        // the Painel de Configurações' shortcut recorder: the keys of the shortcuts go to it
        let shortcuts_inhibit = crate::painel::ShortcutsInhibit::new(&dh);
        let lock = crate::lock::Lock::new(&dh);
        crate::screencopy::create_global(&dh);
        let ext_capture = crate::ext_capture::ExtCapture::new(&dh);
        // apps name their pointer shape; Koema Comp draws it from the cursor theme
        CursorShapeManagerState::new::<Self>(&dh);
        // apps that know fractional scales draw at the monitor's and size the buffer down to
        // the window with a viewport
        FractionalScaleManagerState::new::<Self>(&dh);
        ViewporterState::new::<Self>(&dh);
        // games lock or confine the pointer and read the mouse's motion without a screen's limit
        PointerConstraintsState::new::<Self>(&dh);
        RelativePointerManagerState::new::<Self>(&dh);

        // A seat is a group of keyboards, pointer and touch devices.
        // A seat typically has a pointer and maintains a keyboard focus and a pointer focus.
        let mut seat_state = SeatState::new();
        let mut seat: Seat<Self> = seat_state.new_wl_seat(&dh, "winit");

        // As a window in another session, Koema Comp always gets a keyboard and a pointer from it.
        // A layout asked for by XKB_DEFAULT_LAYOUT that xkb does not have must not stop the session.
        // Key repeat starts at the configuration's defaults, until `load_config` reads the file.
        let config = KoemaComp::default();
        let (delay, rate) = (
            config.keyboard.repeat_delay as i32,
            config.keyboard.repeat_rate as i32,
        );
        let keymap_fell_back = seat.add_keyboard(Default::default(), delay, rate).is_err();
        if keymap_fell_back {
            eprintln!(
                "{}",
                gettextrs::gettext("Koema Comp: o teclado pedido não existe; usando o teclado us")
            );
            let us = smithay::input::keyboard::XkbConfig {
                rules: "evdev",
                model: "pc105",
                layout: "us",
                ..Default::default()
            };
            seat.add_keyboard(us, delay, rate).unwrap();
        }
        seat.add_pointer();

        // A space represents a two-dimensional plane. Windows and Outputs can be mapped onto it.
        //
        // Windows get a position and stacking order through mapping.
        // Outputs become views of a part of the Space and can be rendered via Space::render_output.
        let space = Space::default();

        Self {
            start_time,
            display_handle: dh,

            space,
            workspaces: HashMap::new(),
            parked: Vec::new(),
            minimized_order: Vec::new(),
            retired_globals: Vec::new(),
            output_globals: HashMap::new(),
            mirrors: Vec::new(),

            compositor_state,
            xdg_shell_state,
            xdg_activation_state,
            last_press: None,
            constrained: None,
            host_pointer: None,
            layer_shell_state,
            shm_state,
            output_manager_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            popups,
            dmabuf_state: DmabufState::new(),
            dmabuf_import: None,
            explicit_sync: Default::default(),
            early_import: None,
            xwayland_shell_state,
            xwm: None,
            xwayland: XWaylandProcess::default(),
            seat,
            focus_before_layer: None,
            taskbar_keyboard_asked: None,
            island_keyboard_asked: None,
            island_before_panel: None,
            title_bar_pointer: Default::default(),
            cursor: Cursor::default(),
            redraw_queued: true,
            pacing: HashMap::new(),
            clock: Clock::Off,
            loop_handle: None,
            local_clock: crate::night_light::local_seconds,
            night_light_timer: None,
            clipboard: Default::default(),
            layout_wait: None,
            kept_focus_look: None,
            missing_workspaces_told: Vec::new(),
            openings: Vec::new(),
            movings: Vec::new(),
            by_pointer: false,
            closings: Vec::new(),
            minimizings: Vec::new(),
            slides: HashMap::new(),
            panels: Vec::new(),
            chosen_scales: HashMap::new(),
            file_rotated: HashSet::new(),
            window_mode: false,
            login_mode: false,
            screen_reader: None,
            screen_reader_nudge: None,
            screen_reader_keys: false,
            appearance_known: false,
            login_state_dir: None,
            connected: Vec::new(),
            input_devices: None,
            devices: Vec::new(),
            keymap_fell_back,
            arrangement_changed: false,
            arrangement_error: None,
            config_dir: Default::default(),
            lists_for_all_apps,
            quit_requested: false,
            switch_vt: None,
            suppressed_keys: Vec::new(),
            focus_history: Vec::new(),
            switcher: None,
            switcher_ends: false,
            super_tap: None,
            wayland_drag: false,
            buttons_down: Vec::new(),
            foreign_toplevels: Default::default(),
            ext_workspaces: Default::default(),
            koema_shells: Default::default(),
            shortcuts_inhibit,
            lock,
            logind: crate::logind::Logind::default(),
            captures: Vec::new(),
            last_capture: None,
            direct_scanout: false,
            scanout: Default::default(),
            sharing_timer: None,
            ext_capture,
            screenshots: Default::default(),
            recording: Default::default(),
            thumbnails: Vec::new(),
            thumbnails_taken: 0,
            thumbnails_asked: 0,
            idle: None,
            config,
            config_errors: Vec::new(),
            appearance: Default::default(),
            color_scheme: Default::default(),
            quality: koema_config::koema_comp::Level::High,
            renderer: None,
            picture_asked: None,
            screen_pictures_for_all_apps: false,
            monitors_off: false,
            events: Default::default(),
        }
    }

    /// Handles the requests clients sent. Whatever they changed is drawn at the next redraw.
    pub fn dispatch_clients(&mut self, display: &mut Display<Self>) -> std::io::Result<usize> {
        self.redraw_queued = true;
        let now = Instant::now();
        let dh = &self.display_handle;
        self.retired_globals.retain(|(global, since)| {
            let due = now.duration_since(*since) > RETIRED_GLOBAL_DELAY;
            if due {
                dh.remove_global::<Self>(global.clone());
            }
            !due
        });
        display.dispatch_clients(self)
    }

    /// What every mode runs after each event-loop dispatch, before it draws: windows and popups
    /// that went away are forgotten, window and Áreas de Trabalho lists and the Koema Shell are
    /// told what changed and the replies queued for clients are sent.
    pub fn after_dispatch(&mut self) {
        self.end_layout_wait_when_due();
        self.space.refresh();
        self.refresh_clipboard();
        self.popups.cleanup();
        self.forget_animations();
        self.refresh_foreign_toplevels();
        self.refresh_ext_toplevels();
        self.refresh_ext_workspaces();
        // after both lists, so the handles it names were announced first
        self.refresh_koema_shells();
        self.tell_lock_available();
        self.tell_session_locked();
        self.tell_caps_lock();
        self.tell_desktops_shown();
        self.tell_sharing(Instant::now());
        self.tell_events();
        self.refresh_lock();
        self.recording_tick();
        self.refresh_idle();
        self.sync_pointer_constraint();
        let _ = self.display_handle.flush_clients();
    }

    /// Sends the frame callbacks the surfaces on `output` are waiting for, after a redraw
    /// check at `now`. After a drawn frame they go out right away: the host paces drawn
    /// frames. After a check that drew nothing they go out at most once per refresh, so a
    /// client whose frames change nothing on screen (covered, or committing no new content)
    /// keeps animating at the monitor's pace instead of spinning with Koema Comp. Returns when to
    /// call this again (with `drawn` false) if the callbacks were held back. A window gets
    /// them only from the monitor it belongs to (see [`output_of`](Self::output_of)).
    ///
    /// The surfaces on `output` are also told its scale, if it is new to them: a window that
    /// moved to it, or a scale that changed, is drawn there first.
    pub fn send_frame_callbacks(&mut self, output: &Output, drawn: bool, now: Instant) -> Option<Instant> {
        // a held-back timer of a monitor that went away stops, instead of pacing it again
        if !self.space.outputs().any(|o| o == output) {
            return None;
        }
        // nor is an app asked for frames nobody sees: a player or a game may stop drawing
        if self.monitors_off {
            return None;
        }
        self.send_preferred_scale(output);
        let refresh = refresh_interval(output);
        let pacing = self.pacing.entry(output.clone()).or_default();
        let due = pacing.frame_callbacks_sent.map(|sent| sent + refresh);
        if let Some(due) = due.filter(|&due| !drawn && now < due) {
            // a timer for the earlier hold-back is already waiting
            return pacing.frame_callbacks_due.replace(due).is_none().then_some(due);
        }
        pacing.frame_callbacks_due = None;
        pacing.frame_callbacks_sent = Some(now);
        let time = now.duration_since(self.start_time);
        let on_output = |_: &WlSurface, _: &SurfaceData| Some(output.clone());
        if self.is_locked() {
            // the lock screen alone draws: what is hidden is asked for no frame
            if let Some(surface) = self.lock_surface_on(output) {
                send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), on_output);
            }
        } else {
            for window in self.space.elements() {
                if self.output_of(window).as_ref() == Some(output) {
                    window.send_frame(output, time, Some(Duration::ZERO), on_output);
                }
            }
            for layer in layer_map_for_output(output).layers() {
                layer.send_frame(output, time, Some(Duration::ZERO), on_output);
            }
        }
        // an animated pointer surface waits for them too, even while the host draws the
        // pointer; from the monitor it is on
        let pointer = self.pointer_location();
        let on_this_output = self.space.output_under(pointer).next() == Some(output);
        if let CursorImageStatus::Surface(surface) = self.cursor.current()
            && on_this_output
        {
            send_frames_surface_tree(&surface, output, time, Some(Duration::ZERO), on_output);
        }
        if let Some(surface) = self.cursor.drag_icon().filter(|_| on_this_output) {
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), on_output);
        }
        None
    }

    /// Tells the windows that belong to `output`, their popups and subsurfaces, and its layer
    /// surfaces, its scale. Smithay sends it only to surfaces that had another.
    fn send_preferred_scale(&self, output: &Output) {
        let scale = output.current_scale().fractional_scale();
        let send = |_: &WlSurface, states: &SurfaceData| {
            with_fractional_scale(states, |fractional| fractional.set_preferred_scale(scale));
        };
        for window in self.space.elements() {
            if self.output_of(window).as_ref() == Some(output) {
                window.with_surfaces(send);
            }
        }
        for layer in layer_map_for_output(output).layers() {
            layer.with_surfaces(send);
        }
        // neither a window nor a layer surface
        if let Some(surface) = self.lock_surface_on(output) {
            smithay::wayland::compositor::with_states(surface, |states| send(surface, states));
        }
    }

    /// The monitor whose scale `surface` is drawn at, for an app asking for it: that of its
    /// window or layer surface, else the one under the pointer, where a new window opens.
    pub(crate) fn output_for_scale(&self, surface: &WlSurface) -> Option<Output> {
        let root = compositor::root_surface(surface);
        let window = xdg_shell::window_for(&self.space, &root);
        let pointer = self.pointer_location();
        window
            .and_then(|window| self.output_of(&window))
            .or_else(|| {
                self.space
                    .outputs()
                    .find(|o| {
                        layer_map_for_output(o)
                            .layer_for_surface(&root, WindowSurfaceType::TOPLEVEL)
                            .is_some()
                    })
                    .cloned()
            })
            .or_else(|| self.space.output_under(pointer).next().cloned())
            .or_else(|| self.space.outputs().next().cloned())
    }

    /// What a mode's glue calls after each redraw check of `output`, done at `now`: while an
    /// animation runs there, queues the next check (see
    /// [`recheck_while_animating`](Self::recheck_while_animating)); and sends its frame callbacks
    /// now, or from a timer on `loop_handle` if they are held back (see
    /// [`send_frame_callbacks`](Self::send_frame_callbacks)).
    pub fn after_redraw_check(
        &mut self,
        loop_handle: &LoopHandle<'_, State>,
        output: &Output,
        drawn: bool,
        now: Instant,
    ) {
        if let Some(due) = self.recheck_while_animating(output, drawn, now) {
            let output = output.clone();
            loop_handle
                .insert_source(Timer::from_deadline(due), move |_, _, state| {
                    let pacing = state.pacing.entry(output.clone()).or_default();
                    pacing.recheck_due = false;
                    pacing.redraw_queued = true;
                    TimeoutAction::Drop
                })
                .unwrap();
        }
        let Some(due) = self.send_frame_callbacks(output, drawn, now) else {
            return;
        };
        let output = output.clone();
        loop_handle
            .insert_source(Timer::from_deadline(due), move |_, _, state| {
                match state.send_frame_callbacks(&output, false, Instant::now()) {
                    Some(due) => TimeoutAction::ToInstant(due),
                    None => TimeoutAction::Drop,
                }
            })
            .unwrap();
    }

    /// After a redraw check of `output` at `now` that drew an animation not yet over: a drawn
    /// frame queues the next check at once, which the monitor's retrace or the host's frame
    /// paces. A check that drew nothing has nothing to pace it, so the real session would wait
    /// for an unrelated event and the window mode would check again at once: returns when, one
    /// refresh later, a timer should queue it instead.
    pub fn recheck_while_animating(&mut self, output: &Output, drawn: bool, now: Instant) -> Option<Instant> {
        let refresh = refresh_interval(output);
        let pacing = self.pacing.entry(output.clone()).or_default();
        if !pacing.animating {
            return None;
        }
        if drawn {
            pacing.redraw_queued = true;
            return None;
        }
        (!std::mem::replace(&mut pacing.recheck_due, true)).then_some(now + refresh)
    }

    /// Whether the redraw check of `output` going on drew an animation that is not over.
    pub(crate) fn set_animating(&mut self, output: &Output, animating: bool) {
        self.pacing.entry(output.clone()).or_default().animating = animating;
    }

    /// Whether the last redraw check of `output` drew an animation that is not over.
    pub fn animating_on(&self, output: &Output) -> bool {
        self.pacing.get(output).is_some_and(|p| p.animating)
    }

    /// Whether `output` needs a redraw check: something may have changed on it since its last.
    pub fn redraw_queued_on(&self, output: &Output) -> bool {
        // turned off, nothing is drawn: a frame would turn the monitor on again
        !self.monitors_off && (self.redraw_queued || self.pacing.get(output).is_some_and(|p| p.redraw_queued))
    }

    /// A redraw check of `output` starts: whatever was queued is now queued for each monitor,
    /// and `output`'s own is done.
    pub(crate) fn start_redraw_check(&mut self, output: &Output) {
        if std::mem::take(&mut self.redraw_queued) {
            for other in self.space.outputs().chain(&self.mirrors) {
                self.pacing.entry(other.clone()).or_default().redraw_queued = true;
            }
        }
        self.pacing.entry(output.clone()).or_default().redraw_queued = false;
        // a mirror is drawn whenever its source is
        let mirrors: Vec<Output> = (self.mirrors.iter())
            .filter(|mirror| self.mirror_source(mirror).as_ref() == Some(output))
            .cloned()
            .collect();
        for mirror in mirrors {
            self.pacing.entry(mirror).or_default().redraw_queued = true;
        }
    }

    /// The part of `output` not reserved by the exclusive zones of layer surfaces, in space
    /// coordinates: where maximised windows go.
    pub fn usable_area(&self, output: &Output) -> Rectangle<i32, Logical> {
        let geometry = self.space.output_geometry(output).unwrap();
        let zone = layer_map_for_output(output).non_exclusive_zone();
        Rectangle::new(geometry.loc + zone.loc, zone.size)
    }

    /// Offers apps linux-dmabuf with the formats `renderer` can import, as a mode's glue does
    /// once its renderer exists. `import` imports an app's buffer into the renderer frames are
    /// drawn with, false when it cannot; the app is then told the buffer failed.
    pub fn create_dmabuf_global(
        &mut self,
        renderer: &GlesRenderer,
        import: impl FnMut(&Dmabuf) -> bool + 'static,
    ) {
        let node = EGLDevice::device_for_display(renderer.egl_context().display())
            .ok()
            .and_then(|device| device.try_get_render_node().ok().flatten())
            .map(|node| node.dev_id());
        self.create_dmabuf_global_for(node, renderer.dmabuf_formats(), import);
    }

    /// [`create_dmabuf_global`](Self::create_dmabuf_global) for a renderer that is told apart:
    /// `node` is the render node's device number, if the card has one, `formats` what the
    /// renderer imports.
    pub fn create_dmabuf_global_for(
        &mut self,
        node: Option<libc::dev_t>,
        formats: smithay::backend::allocator::format::FormatSet,
        import: impl FnMut(&Dmabuf) -> bool + 'static,
    ) {
        let feedback = node.and_then(|node| {
            Some((
                node,
                DmabufFeedbackBuilder::new(node, formats.clone()).build().ok()?,
            ))
        });
        // Mesa's EGL apps use dmabufs only from version 4 on, which needs the render node's
        // feedback; without a node (Mesa's software device has none) version 3 is all there is
        match feedback {
            Some((node, feedback)) => {
                self.dmabuf_state
                    .create_global_with_default_feedback::<Self>(&self.display_handle, &feedback);
                self.scanout
                    .offered(node, formats.iter().copied().collect(), feedback);
            }
            None => {
                self.dmabuf_state
                    .create_global::<Self>(&self.display_handle, formats);
            }
        }
        self.dmabuf_import = Some(Box::new(import));
    }

    /// Registers a monitor a mode's glue found: clients are told of it, and it is placed and
    /// scaled as the file arranges the monitors plugged in now, or else among the others in the
    /// order of their names, at the scale chosen for its name or else the one its size and
    /// resolution call for. The others may change scale with the set.
    pub fn add_output(
        &mut self,
        name: String,
        properties: PhysicalProperties,
        mode: OutputMode,
        transform: Transform,
    ) -> Output {
        let output = Output::new(name, properties);
        output.change_current_state(Some(mode), Some(transform), None, None);
        output.set_preferred(mode);
        let focused = self.active_window();
        // out of the layout until the file says it is not a mirror
        self.mirrors.push(output.clone());
        self.sync_mirrors();
        // for a mirror, which sync_mirrors left alone
        self.refresh_scales();
        self.check_arrangement();
        // the layouts' rectangles are in the space, where the monitors moved
        self.arrange_tiled();
        self.settle_focus_and_pointer(focused);
        output
    }

    /// Puts each monitor in or out of the layout as the file's arrangement says: one that must
    /// mirror another leaves it as an unplugged one does (its Áreas de Trabalho and windows go to
    /// a monitor that stays, its layer surfaces are closed and clients are told it is gone) but
    /// stays lit; one that must not any more, or whose source is gone, comes in as a newly
    /// plugged one does. Whether anything changed.
    pub(crate) fn sync_mirrors(&mut self) -> bool {
        let mut changed = false;
        // each pass is one step of a chain (a swap of roles takes two); the file never makes a
        // monitor the source of another and a mirror at once, so it ends
        loop {
            let mut moved = false;
            // a mirror is one only while its source is in the layout: with it unplugged, or
            // plugged in but not lit, the monitor is a monitor of its own
            let coming: Vec<Output> = (self.mirrors.iter())
                .filter(|output| self.mirror_source(output).is_none())
                .cloned()
                .collect();
            for output in coming {
                self.mirrors.retain(|mirror| *mirror != output);
                let owners = self.window_owners();
                self.space.map_output(&output, (0, 0));
                // fractional even when whole: apps that only know whole scales get the next one up
                let scale = Scale::Fractional(self.scale_for(&output));
                output.change_current_state(None, None, Some(scale), None);
                self.arrange_outputs(owners);
                self.refresh_scales();
                self.check_arrangement();
                let global = output.create_global::<Self>(&self.display_handle);
                self.output_globals.insert(output.clone(), global);
                self.bring_workspaces_home(&output, InputTime::now());
                moved = true;
            }
            let leaving: Vec<Output> = (self.space.outputs())
                .filter(|output| self.mirror_source(output).is_some())
                .cloned()
                .collect();
            for output in leaving {
                self.retire(&output);
                self.mirrors.push(output);
                moved = true;
            }
            changed |= moved;
            if !moved {
                return changed;
            }
        }
    }

    /// Takes `output` out of the layout: its anchored surfaces are closed, its Áreas de Trabalho
    /// go to a monitor that stays, clients are told it is gone and the monitors to its right
    /// move left to close the gap.
    fn retire(&mut self, output: &Output) {
        self.fail_captures(Some(output));
        self.recording_output_gone(output);
        self.stop_ext_sessions(output);
        // a dragged window would be put back on screen by the drag
        self.end_grab();
        let mut layers = layer_map_for_output(output);
        for layer in layers.layers().cloned().collect::<Vec<_>>() {
            layer.layer_surface().send_close();
            layers.unmap_layer(&layer);
        }
        drop(layers);
        self.move_workspaces_away(output);
        let owners = self.window_owners();
        self.space.unmap_output(output);
        self.pacing.remove(output);
        if let Some(global) = self.output_globals.remove(output) {
            // a client binding it right now must not be disconnected for it
            self.display_handle.disable_global::<Self>(global.clone());
            self.retired_globals.push((global, Instant::now()));
        }
        self.arrange_outputs(owners);
    }

    /// Forgets a monitor that went away: clients are told, its anchored surfaces are closed,
    /// its Áreas de Trabalho go to a monitor that stays, and the monitors to its right move
    /// left to close the gap.
    pub fn remove_output(&mut self, output: &Output) {
        let focused = self.active_window();
        if self.space.outputs().any(|o| o == output) {
            self.retire(output);
        } else if self.mirrors.contains(output) {
            self.mirrors.retain(|mirror| mirror != output);
            self.pacing.remove(output);
        } else {
            return;
        }
        // a mirror whose source this was is a monitor of its own now
        self.sync_mirrors();
        self.refresh_scales();
        self.check_arrangement();
        self.arrange_tiled();
        self.settle_focus_and_pointer(focused);
    }

    /// Where the pointer is, in the space's coordinates.
    pub(crate) fn pointer_location(&self) -> Point<f64, Logical> {
        self.seat.get_pointer().unwrap().current_location()
    }

    /// The seat's keyboard, which every mode has.
    pub(crate) fn keyboard(&self) -> KeyboardHandle<State> {
        self.seat.get_keyboard().unwrap()
    }

    /// Ends a window drag or resize under way.
    pub(crate) fn end_grab(&mut self) {
        let pointer = self.seat.get_pointer().unwrap();
        if pointer.is_grabbed() {
            // shortcut: a resize grab ended this way leaves the app told it is resizing,
            // until its next resize; clear the state in the grab's `unset` if it shows
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), InputTime::now());
        }
    }

    /// After the monitors changed: the pointer is put back on one, and the keyboard focus
    /// stays on a Painel still shown, or else on `focused`, the [`active_window`] from before,
    /// if it is still on screen, or else goes to the front window of the pointer's monitor.
    ///
    /// [`active_window`]: Self::active_window
    pub(crate) fn settle_focus_and_pointer(&mut self, focused: Option<WindowElement>) {
        let pointer = self.seat.get_pointer().unwrap();
        self.pointer_motion(pointer.current_location(), InputTime::now());
        // only a Painel on a monitor still plugged in is found
        if self.focused_layer().is_some() {
            return;
        }
        self.focus_before_layer = None;
        let here = self
            .space
            .output_under(pointer.current_location())
            .next()
            .cloned();
        let focus = focused.and_then(|window| {
            if self.space.elements().any(|w| *w == window) {
                Some(window)
            } else {
                let mut front = self.space.elements().rev();
                front
                    .find(|w| here.is_some() && !w.is_override_redirect() && self.output_of(w) == here)
                    .cloned()
            }
        });
        self.focus_window(focus, SERIAL_COUNTER.next_serial());
    }

    /// Each window with the monitor it belongs to and where that monitor is, taken before the
    /// monitors change.
    pub(crate) fn window_owners(&self) -> Vec<(WindowElement, Output, Point<i32, Logical>)> {
        self.space
            .elements()
            .filter_map(|window| {
                let output = self.output_of(window)?;
                let origin = self.space.output_geometry(&output)?.loc;
                Some((window.clone(), output, origin))
            })
            .collect()
    }

    /// The monitors left to right, then top to bottom, as they are laid out.
    pub(crate) fn outputs_left_to_right(&self) -> Vec<Output> {
        let mut outputs: Vec<Output> = self.space.outputs().cloned().collect();
        outputs.sort_by_key(|output| {
            let location = self.space.output_geometry(output).unwrap().loc;
            (location.x, location.y, output.name())
        });
        outputs
    }

    /// Lays the monitors out where the file's arrangement for the set plugged in now puts them,
    /// or else side by side in the order of their names, so that one plugged in again comes
    /// back to its place. The windows of a monitor that moves move along with it (`owners`,
    /// from [`window_owners`](Self::window_owners)).
    // shortcut: plain string order ("DP-10" before "DP-2", "eDP-1" after "HDMI-A-1") for a set the
    // file does not know; the Painel de Configurações writes an arrangement for it
    pub(crate) fn arrange_outputs(&mut self, owners: Vec<(WindowElement, Output, Point<i32, Logical>)>) {
        let mut outputs: Vec<Output> = self.space.outputs().cloned().collect();
        outputs.sort_by_key(|output| output.name());
        let mut x = 0;
        for output in outputs {
            let location = self.configured_location(&output).unwrap_or_else(|| (x, 0).into());
            if output.current_location() != location {
                output.change_current_state(None, None, None, Some(location));
            }
            self.space.map_output(&output, location);
            x += self.space.output_geometry(&output).unwrap().size.w;
        }
        for (window, output, origin) in owners {
            if let (Some(geometry), Some(location)) = (
                self.space.output_geometry(&output),
                self.space.element_location(&window),
            ) && geometry.loc != origin
            {
                self.relocate_window(&window, location + geometry.loc - origin);
            }
        }
        self.update_xwayland_scale();
        self.redraw_queued = true;
    }

    /// The monitor changed size (the Koema Comp window was resized): the monitors to its right
    /// move along with their windows, the layer surfaces are laid out on the new edges and maximised windows
    /// follow.
    pub fn resize_output(&mut self, output: &Output, size: Size<i32, Physical>) {
        let mode = OutputMode {
            size,
            refresh: REFRESH_MHZ,
        };
        self.change_output_mode(output, mode);
    }

    /// The monitor is in another mode: as [`resize_output`](Self::resize_output), and its
    /// automatic scale follows the new resolution.
    pub fn change_output_mode(&mut self, output: &Output, mode: OutputMode) {
        self.change_output(output, |output| {
            output.change_current_state(Some(mode), None, None, None)
        });
        self.refresh_scales();
    }

    /// Floating windows of `output` back inside it, after its size, scale or rotation changed.
    fn keep_windows_in_view(&mut self, output: &Output) {
        let on_it: Vec<_> = (self.space.elements())
            .filter(|w| self.output_of(w).as_ref() == Some(output))
            .cloned()
            .collect();
        for window in on_it {
            self.keep_in_view(&window);
        }
    }

    /// Where a new window opens: on the monitor under the pointer.
    pub(crate) fn new_window_location(&self) -> Point<i32, Logical> {
        let pointer = self.pointer_location();
        let output = self.space.output_under(pointer).next();
        output
            .or(self.space.outputs().next())
            .map_or((0, 0).into(), |output| self.usable_area(output).loc)
    }

    /// Moves `window` to `location` in the space. An X11 app is told, since it places its
    /// menus from where its window is.
    pub fn relocate_window(&mut self, window: &WindowElement, location: Point<i32, Logical>) {
        self.space.relocate_element(window, location);
        if let Some(surface) = window.x11_surface() {
            window.configure_x11(location, surface.last_configure().size);
        }
    }

    /// The monitor `window` belongs to: the one whose layout has it, or else the one holding
    /// its centre or, when the centre is on none, the first one. `None` with no monitor.
    pub fn output_of(&self, window: &WindowElement) -> Option<Output> {
        let geometry = self.space.element_geometry(window)?;
        // one bigger than its rectangle or dragged may have its centre on another monitor
        if window.is_tiled() {
            let listed = self
                .workspaces
                .iter()
                .find(|(_, workspaces)| workspaces.list[workspaces.visible].lists(window));
            if let Some((output, _)) = listed {
                return Some(output.clone());
            }
        }
        let centre = geometry.loc.to_f64() + geometry.size.to_f64().downscale(2.0);
        let under = self.space.output_under(centre).next();
        under.or(self.space.outputs().next()).cloned()
    }

    /// Moves `window`, with its parents and children, to the monitor `step` places right of
    /// theirs (left when negative), each centre at the same place relative to the monitor, and
    /// still maximised if it was. Past the first or last monitor they stay.
    pub(crate) fn send_to_output(&mut self, window: &WindowElement, step: isize) {
        if let Some((from, _)) = self.kept_in(window) {
            // one off screen goes to the Área de Trabalho that monitor shows, as it is
            let outputs = self.outputs_left_to_right();
            let index = outputs.iter().position(|o| *o == from.0);
            let to = index.and_then(|i| outputs.get(i.checked_add_signed(step)?));
            if let Some(to) = to.and_then(|to| self.area_shown_on(to)) {
                self.move_kept(window, &from, &to);
            }
            return;
        }
        // the family belongs to the monitor of the window at its top, as for Áreas de Trabalho
        let root = self.root_of(window);
        let outputs = self.outputs_left_to_right();
        let Some(from) = self.output_of(&root) else {
            return;
        };
        let index = outputs.iter().position(|o| *o == from).unwrap();
        let Some(to) = index.checked_add_signed(step).and_then(|i| outputs.get(i)) else {
            return;
        };
        let (Some(from_area), Some(to_area)) =
            (self.space.output_geometry(&from), self.space.output_geometry(to))
        else {
            return;
        };
        // a member the user put on another monitor stays there
        let family: Vec<WindowElement> = self
            .space
            .elements()
            .filter(|w| self.root_of(w) == root && self.output_of(w).as_ref() == Some(&from))
            .cloned()
            .collect();
        for member in &family {
            self.carry(member, from_area, to_area);
        }
        // into the layout there after its window in front, or out of this one, where it is now
        let (to, after) = (to.clone(), self.front_tile(to));
        let index = self.workspaces[&to].visible;
        for member in &family {
            self.put_in_workspace(member, &to, index, after.clone());
        }
        // the centre kept relative to a monitor of another size can leave a window across the border
        for member in &family {
            self.keep_whole_in_view(member, &to);
        }
        self.fit_maximized_windows();
        self.redraw_queued = true;
    }

    /// Moves `window` so that its centre is at the same place relative to the area `to` as it
    /// is to `from`.
    fn carry(&mut self, window: &WindowElement, from: Rectangle<i32, Logical>, to: Rectangle<i32, Logical>) {
        let Some(geometry) = self.space.element_geometry(window) else {
            return;
        };
        let relative = geometry.loc + geometry.size.downscale(2) - from.loc;
        let centre = to.loc
            + Point::from((
                relative.x * to.size.w / from.size.w,
                relative.y * to.size.h / from.size.h,
            ));
        self.move_centre_to(window, centre);
    }

    /// Moves a floating `window` the least that puts it inside the usable area of its monitor,
    /// for when the monitor got smaller or turned under it.
    fn keep_in_view(&mut self, window: &WindowElement) {
        if window.is_maximized() || window.is_fullscreen() || window.is_tiled() {
            return;
        }
        let (Some(output), Some(geometry)) = (self.output_of(window), self.space.element_geometry(window))
        else {
            return;
        };
        let at = inside(geometry.loc, geometry.size, self.usable_area(&output));
        if at != geometry.loc {
            let location = self.space.element_location(window).unwrap();
            self.relocate_window(window, location + at - geometry.loc);
        }
    }

    /// Moves a floating `window` the least that puts it wholly inside the usable area of
    /// `output` when it fits there, and its top left corner when it does not.
    fn keep_whole_in_view(&mut self, window: &WindowElement, output: &Output) {
        if window.is_maximized() || window.is_fullscreen() || window.is_tiled() {
            return;
        }
        let Some(geometry) = self.space.element_geometry(window) else {
            return;
        };
        let at = whole_inside(geometry.loc, geometry.size, self.usable_area(output));
        if at != geometry.loc {
            let location = self.space.element_location(window).unwrap();
            self.relocate_window(window, location + at - geometry.loc);
        }
    }

    /// Moves `window` so that its centre is at `centre`.
    pub(crate) fn move_centre_to(&mut self, window: &WindowElement, centre: Point<i32, Logical>) {
        if let (Some(geometry), Some(location)) = (
            self.space.element_geometry(window),
            self.space.element_location(window),
        ) {
            self.relocate_window(
                window,
                location + centre - (geometry.loc + geometry.size.downscale(2)),
            );
        }
    }

    /// The scale or the rotation of the monitor changed, by the user or because it was connected
    /// again: its logical size changes, so the monitors to its right move along with their windows, and its
    /// layer surfaces and maximised windows are laid out again. Its other windows keep their
    /// logical place and size, which look bigger or smaller now; one whose centre would fall
    /// off the monitor goes to the same relative place in it. Apps hear of the new scale
    /// after the next redraw check (see [`send_frame_callbacks`](Self::send_frame_callbacks)).
    pub fn set_output_scale(&mut self, output: &Output, scale: f64) {
        self.set_output_scale_and_transform(output, scale, output.current_transform());
    }

    /// [`set_output_scale`](Self::set_output_scale) and the rotation together.
    pub(crate) fn set_output_scale_and_transform(
        &mut self,
        output: &Output,
        scale: f64,
        transform: Transform,
    ) {
        self.change_output(output, |output| {
            output.change_current_state(None, Some(transform), Some(Scale::Fractional(scale)), None);
        });
    }

    /// Makes `change` to the mode, scale or rotation of `output` and lays everything out
    /// again. A window of it whose centre would fall off it goes to the same relative place
    /// in it, so that it is not taken for a window of another monitor.
    fn change_output(&mut self, output: &Output, change: impl FnOnce(&Output)) {
        let Some(before) = self.space.output_geometry(output) else {
            return;
        };
        let owners = self.window_owners();
        let on_it: Vec<WindowElement> = owners
            .iter()
            .filter(|(_, owner, _)| owner == output)
            .map(|(window, ..)| window.clone())
            .collect();
        change(output);
        self.arrange_outputs(owners);
        let after = self.space.output_geometry(output).unwrap();
        for window in on_it {
            if self.output_of(&window).as_ref() != Some(output) {
                self.carry(&window, before, after);
            }
        }
        layer_map_for_output(output).arrange();
        self.fit_maximized_windows();
        self.keep_windows_in_view(output);
    }

    /// Puts every maximised window over the usable area of its monitor again, and every
    /// fullscreen one over the whole monitor, for when they change: a bar appears or goes
    /// away, or the monitor is resized.
    pub fn fit_maximized_windows(&mut self) {
        self.reopen_under_strips();
        // first, so one maximised or in tela cheia from a Pilha has lost its tab bar
        self.arrange_tiled();
        let fitted: Vec<WindowElement> = self
            .space
            .elements()
            .filter(|w| w.is_maximized() || w.is_fullscreen())
            .cloned()
            .collect();
        for window in fitted {
            // shortcut: the centre uses the size the app last drew, so a window sent to a
            // monitor less than half as wide may count as on the next one until it draws the
            // new size; use the configured size if that shows up
            let Some(output) = self.output_of(&window) else {
                continue;
            };
            let area = if window.is_fullscreen() {
                self.space.output_geometry(&output).unwrap()
            } else {
                self.usable_area(&output)
            };
            window.request_area(area, &output);
            self.space.relocate_element(&window, area.loc);
        }
    }

    /// Puts `window` in tela cheia on `output`, if Koema Comp still has it, else on the window's
    /// own monitor; or takes it out, back to how it was before.
    pub(crate) fn set_fullscreen(
        &mut self,
        window: &WindowElement,
        fullscreen: bool,
        output: Option<Output>,
    ) {
        if !fullscreen {
            if window.is_fullscreen() {
                window.set_fullscreen_state(false);
                self.restore(window, self.output_of(window));
            }
            return;
        }
        let output = output
            .filter(|output| self.space.outputs().any(|o| o == output))
            .or_else(|| self.output_of(window));
        self.remember_floating_geometry(window);
        window.set_fullscreen_state(true);
        if let Some(target) = output.and_then(|output| self.space.output_geometry(&output)) {
            // its centre on that monitor, which makes it the window's monitor
            self.move_centre_to(window, target.loc + target.size.downscale(2));
        }
        self.fit_maximized_windows();
        // a focused window in tela cheia is in front of the ones kept on top
        if self.focused_window().as_ref() == Some(window) {
            self.space.raise_element(window, false);
        }
        // with no monitor nothing was fitted, but the app still gets its answer
        if let Some(toplevel) = window.toplevel()
            && toplevel.is_initial_configure_sent()
        {
            toplevel.send_pending_configure();
        }
    }

    /// Keeps where `window` is on its monitor and its content size, to go back to after it is
    /// maximised or in tela cheia; if it already is, what was kept before that stays.
    pub(crate) fn remember_floating_geometry(&self, window: &WindowElement) {
        // in a layout, what was kept when it entered stays
        if window.is_maximized() || window.is_fullscreen() || window.is_tiled() {
            return;
        }
        let location = match self.space.element_location(window) {
            Some(location) => {
                let origin = self
                    .output_of(window)
                    .and_then(|output| self.space.output_geometry(&output))
                    .map_or_else(Point::default, |geometry| geometry.loc);
                location - origin
            }
            // a minimised one, or one hidden with its Área de Trabalho, is kept at its place on
            // its monitor
            None => {
                let mut kept = self
                    .all_workspaces()
                    .flat_map(|w| w.minimized.iter().chain(&w.hidden));
                let Some((_, location)) = kept.find(|(w, _)| w == window) else {
                    return;
                };
                *location
            }
        };
        // an X11 app is held to the size last asked of it, which it may not have drawn yet
        let size = window.x11_surface().map_or_else(
            || window.0.geometry().size,
            |surface| surface.last_configure().size,
        );
        let saved = window.user_data().get_or_insert(FloatingGeometry::default);
        *saved.0.borrow_mut() = Some(Rectangle::new(location, size));
    }

    /// `window` left the maximised or fullscreen state, or a layout: still maximised it fills
    /// the usable area, otherwise it goes back to its place on `output`, its monitor, and its
    /// size from before.
    pub(crate) fn restore(&mut self, window: &WindowElement, output: Option<Output>) {
        // one in a layout goes back to its rectangle
        if window.is_maximized() || window.is_fullscreen() || window.is_tiled() {
            self.fit_maximized_windows();
            return;
        }
        let saved = floating_geometry(window);
        let origin = output.and_then(|output| self.space.output_geometry(&output));
        if let (Some(saved), Some(origin)) = (saved, origin) {
            self.relocate_window(window, origin.loc + saved.loc);
        }
        // no size kept, or none yet before the first commit: a Wayland app picks its own
        let size = saved.map(|saved| saved.size).filter(|size| !size.is_empty());
        if let Some(location) = self.space.element_location(window) {
            window.request_size(location, size);
        }
    }

    /// Maximises `window` over the usable area, or restores it.
    pub(crate) fn set_maximized(&mut self, window: &WindowElement, maximized: bool) {
        if let Some((area, _)) = self.kept_in(window) {
            return self.set_kept_maximized(window, &area, maximized);
        }
        if maximized {
            self.remember_floating_geometry(window);
            window.set_maximized_state(true);
            self.fit_maximized_windows();
        } else if window.is_maximized() {
            window.set_maximized_state(false);
            self.restore(window, self.output_of(window));
        }
    }

    /// The point nearest to `pos` on some monitor: the pointer crosses between monitors but
    /// never leaves the area they cover. Unchanged with no monitor.
    pub(crate) fn clamp_to_outputs(&self, pos: Point<f64, Logical>) -> Point<f64, Logical> {
        let distance = |p: &Point<f64, Logical>| (p.x - pos.x).powi(2) + (p.y - pos.y).powi(2);
        self.space
            .outputs()
            .filter_map(|output| self.space.output_geometry(output))
            .filter(|geometry| !geometry.is_empty())
            .map(|geometry| {
                let geometry = geometry.to_f64();
                let end = geometry.loc + geometry.size;
                // the right and bottom edges belong to no monitor
                let x = pos.x.clamp(geometry.loc.x, end.x.next_down());
                let y = pos.y.clamp(geometry.loc.y, end.y.next_down());
                Point::from((x, y))
            })
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .unwrap_or(pos)
    }

    /// The surface under `pos` and its origin. Top and Overlay layer surfaces, such as the
    /// Barra de Tarefas, are in front of windows, but X11 menus are in front of the Top ones;
    /// Bottom and Background ones are behind them.
    pub fn surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        if self.is_locked() {
            return self.lock_surface_under(pos);
        }
        self.front_layer_surface_under(pos)
            .or_else(|| match self.space.element_under(pos) {
                // over its title bar, a window has no surface
                Some((window, location)) => window
                    .surface_under(pos - location.to_f64(), WindowSurfaceType::ALL)
                    .map(|(s, p)| (s, (p + location).to_f64())),
                None => self.layer_surface_under(pos, &[Layer::Bottom, Layer::Background]),
            })
    }

    /// The Top or Overlay layer surface under `pos`, which covers any window there; only an
    /// Overlay one over a fullscreen window in front (see [`fullscreen_on`](Self::fullscreen_on))
    /// or over an X11 menu, which an app drops wherever it needs, and the Top one with the
    /// keyboard, such as a Painel.
    pub(crate) fn front_layer_surface_under(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let fullscreen = self
            .space
            .output_under(pos)
            .next()
            .is_some_and(|output| self.fullscreen_on(output).is_some());
        let menu = self
            .space
            .element_under(pos)
            .is_some_and(|(window, _)| window.is_override_redirect());
        if !(fullscreen || menu) {
            return self.layer_surface_under(pos, &[Layer::Overlay, Layer::Top]);
        }
        self.layer_surface_under(pos, &[Layer::Overlay]).or_else(|| {
            let layer = self.focused_layer()?;
            let output = self.space.output_under(pos).next()?;
            let location = layer_map_for_output(output).layer_geometry(&layer)?.loc
                + self.space.output_geometry(output)?.loc;
            layer
                .surface_under(pos - location.to_f64(), WindowSurfaceType::ALL)
                .map(|(s, p)| (s, (p + location).to_f64()))
        })
    }

    /// The fullscreen window of `output` when it is the front window there: it goes in front
    /// of the Top layer surfaces, such as the Barra de Tarefas. Once another window is raised
    /// over it, it is a window like the others; an X11 menu over it, or the shadow of a window
    /// on the neighbouring monitor, does not count.
    pub fn fullscreen_on(&self, output: &Output) -> Option<WindowElement> {
        let geometry = self.space.output_geometry(output)?;
        let front = self.space.elements().rev().find(|w| {
            !w.is_override_redirect()
                && self
                    .space
                    .element_geometry(w)
                    .is_some_and(|window| window.overlaps(geometry))
        })?;
        (front.is_fullscreen() && self.output_of(front).as_ref() == Some(output)).then(|| front.clone())
    }

    fn layer_surface_under(
        &self,
        pos: Point<f64, Logical>,
        layers: &[Layer],
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.output_under(pos).next()?;
        let output_loc = self.space.output_geometry(output)?.loc;
        let map = layer_map_for_output(output);
        layers.iter().find_map(|&layer| {
            let surface = map.layer_under(layer, pos - output_loc.to_f64())?;
            let location = map.layer_geometry(surface)?.loc + output_loc;
            surface
                .surface_under(pos - location.to_f64(), WindowSurfaceType::ALL)
                .map(|(s, p)| (s, (p + location).to_f64()))
        })
    }

    /// Gives `window` the keyboard focus and raises it above the others; `None` unfocuses all.
    pub(crate) fn focus_window(&mut self, window: Option<WindowElement>, serial: Serial) {
        self.give_focus(window, serial, true);
    }

    /// [`focus_window`](Self::focus_window), raising `window` or leaving every window where it
    /// is in front of or behind the others.
    pub(crate) fn give_focus(&mut self, window: Option<WindowElement>, serial: Serial, raise: bool) {
        // the focus going on elsewhere than to the window opening
        if self
            .kept_focus_look
            .as_ref()
            .is_some_and(|(_, new)| Some(new) != window.as_ref())
        {
            self.release_focus_look();
        }
        // who gets the keyboard and looks active: the modal child on screen of the window, if any;
        // the family is raised from `window` all the same
        let target = window.as_ref().map(|w| self.modal_front(w));
        match &window {
            Some(window) => {
                self.note_focus(window);
                // its dialogs (X11 or Wayland), and theirs, stay in front of it
                let mut raised = Vec::new();
                let mut to_raise = Vec::from_iter(raise.then(|| window.clone()));
                while let Some(next) = to_raise.pop() {
                    if raised.contains(&next) {
                        continue; // an app may make two windows each other's parent
                    }
                    self.space.raise_element(&next, Some(&next) == target.as_ref());
                    // the X server's own stacking follows
                    if let (Some(xwm), Some(surface)) = (self.xwm.as_mut(), next.x11_surface()) {
                        let _ = xwm.raise_window(surface);
                    }
                    // the one most in front is put last, so that it is raised last: the children keep
                    // their order among themselves
                    to_raise.extend(self.space.elements().rev().filter(|w| w.is_child_of(&next)).cloned());
                    raised.push(next);
                }
                if raise {
                    self.keep_floating_in_front(window);
                    self.raise_kept_on_top(Some(window));
                } else {
                    // what raising it does besides: it alone looks active, its border and its
                    // title bar
                    for other in self.space.elements() {
                        other.set_activated(Some(other) == target.as_ref());
                    }
                }
                self.stack_follows_focus(window);
                self.monocle_follows_focus(window);
            }
            None => self.space.elements().for_each(|w| {
                w.set_activated(false);
            }),
        }
        // the frames and borders show the new focus at once, before any app draws
        self.redraw_queued = true;
        // before its first commit a window must not get a configure
        for toplevel in self.space.elements().filter_map(|w| w.toplevel()) {
            if toplevel.is_initial_configure_sent() {
                toplevel.send_pending_configure();
            }
        }
        self.set_keyboard_focus(target.map(KeyboardFocusTarget::Window), serial);
    }

    /// The window that gets the keyboard when `window` is to: its modal child that is on screen
    /// (mapped: not minimised, on the Área de Trabalho shown) and the one most in front, and in
    /// turn its own modal child; `window` itself when it has none.
    fn modal_front(&self, window: &WindowElement) -> WindowElement {
        let mut front = window.clone();
        let mut seen = vec![front.clone()]; // an app may make two windows each other's parent
        // the elements go from back to front
        while let Some(modal) = self
            .space
            .elements()
            .rev()
            .find(|w| w.is_modal_child() && w.is_child_of(&front) && !seen.contains(w))
        {
            seen.push(modal.clone());
            front = modal.clone();
        }
        front
    }

    /// `window` closed: it leaves the space, or its Área de Trabalho if minimised, and if it had
    /// the keyboard focus, the window taking its place in its layout gets it, or else the
    /// window right behind it. Its picture closes where it was.
    pub(crate) fn unmap_window(&mut self, window: &WindowElement) {
        // before it leaves the space and the layout
        let successor = self.tile_taking_place_of(window);
        self.window_closes(window);
        self.space.unmap_elem(window);
        self.forget_minimized(window);
        self.leave_layout(window);
        // the others of its layout take its room
        self.arrange_tiled();
        if self.focused_window().as_ref() == Some(window) {
            let behind = || {
                let windows = self.space.elements().filter(|w| !w.is_override_redirect());
                front_in_sight(windows, |w| self.hidden_in_stack(w))
            };
            let next = successor.or_else(behind);
            self.focus_window(next, SERIAL_COUNTER.next_serial());
        }
    }
}

/// Opens Koema Comp's own Wayland socket and hooks it and the display into the event loop.
/// Returns the socket name, to be given to clients as `WAYLAND_DISPLAY`.
pub fn init_wayland_listener(display: Display<State>, event_loop: &mut EventLoop<State>) -> OsString {
    // Creates a new listening socket, automatically choosing the next available `wayland` socket name.
    let listening_socket = ListeningSocketSource::new_auto().unwrap();

    // Get the name of the listening socket.
    // Clients will connect to this socket.
    let socket_name = listening_socket.socket_name().to_os_string();

    let loop_handle = event_loop.handle();
    let koema_comp = std::env::current_exe().unwrap_or_default();

    loop_handle
        .insert_source(listening_socket, move |client_stream, _, state| {
            // known at the connection, before the client can run anything else on it
            let painel = rustix::net::sockopt::socket_peercred(&client_stream)
                .is_ok_and(|peer| crate::shell::runs_painel(peer.pid.as_raw_nonzero().get(), &koema_comp));
            let portal = rustix::net::sockopt::socket_peercred(&client_stream).is_ok_and(|peer| {
                crate::shell::runs_screencast_portal(
                    peer.pid.as_raw_nonzero().get(),
                    std::path::Path::new(crate::shell::SCREENCAST_PORTAL),
                )
            });
            let data = ClientState {
                may_inhibit_shortcuts: painel,
                may_capture: portal,
                ..ClientState::default()
            };
            state
                .display_handle
                .insert_client(client_stream, Arc::new(data))
                .unwrap();
        })
        .expect("Failed to init the wayland event source.");

    // You also need to add the display itself to the event loop, so that client events will be processed by wayland-server.
    loop_handle
        .insert_source(
            Generic::new(display, Interest::READ, Mode::Level),
            |_, display, state| {
                // Safety: we don't drop the display
                unsafe {
                    state.dispatch_clients(display.get_mut()).unwrap();
                }
                Ok(PostAction::Continue)
            },
        )
        .unwrap();

    socket_name
}

/// Data associated with a wayland client that connects to Koema Comp.
/// One instance of this type per client.
#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    /// The connection Koema Comp handed to the Koema Shell it started; no client can set it.
    pub is_koema_shell: bool,
    /// The client runs the Painel de Configurações beside Koema Comp (see
    /// [`crate::shell::runs_painel`]): it may have the keys of the shortcuts while it records one.
    pub may_inhibit_shortcuts: bool,
    /// The connection Koema Comp handed the lock screen it started (see [`crate::locker`]); no
    /// client can set it. Only that client is offered the session lock.
    pub is_locker: bool,
    /// The client may take a picture of the screen (`zwlr_screencopy`): the screen-sharing portal
    /// (see [`crate::shell::runs_screencast_portal`]), which asks the user first. The
    /// screenshots do not need it: Koema Comp takes them itself.
    pub may_capture: bool,
    /// The serial of the last button or key press Koema Comp delivered to this client: the only
    /// one with which its activation token is granted.
    pub last_press: std::sync::Mutex<Option<Serial>>,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}
