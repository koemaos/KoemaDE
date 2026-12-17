// Portions derived from Smithay's anvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! XWayland: started with Koema Comp, started again when it crashes (unless it keeps crashing:
//! then Koema Comp says once that it gave up), and its windows managed as Koema Comp's windows.
//! Without XWayland Koema Comp warns once and goes on with Wayland only.

use std::{os::fd::OwnedFd, process::Stdio, time::Instant};

use gettextrs::gettext;
use smithay::{
    desktop::Window,
    input::pointer::GrabStartData,
    reexports::calloop::{
        Interest, LoopHandle, Mode, PostAction, RegistrationToken,
        generic::Generic,
        timer::{TimeoutAction, Timer},
    },
    reexports::wayland_server::Client,
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER},
    wayland::{
        seat::WaylandFocus,
        selection::{
            SelectionTarget,
            data_device::{
                clear_data_device_selection, current_data_device_selection_userdata,
                request_data_device_client_selection, set_data_device_selection,
            },
            primary_selection::{
                clear_primary_selection, current_primary_selection_userdata,
                request_primary_client_selection, set_primary_selection,
            },
        },
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        X11Surface, X11Wm, XWayland, XWaylandClientData, XWaylandEvent, XwmHandler,
        xwm::{Reorder, ResizeEdge as X11ResizeEdge, WmWindowProperty, XwmId, settings::Value},
    },
};

use crate::{State, grabs::ResizeEdge, shell::RestartPolicy, window::WindowElement};

/// Koema Comp's XWayland process and what restarting it needs.
#[derive(Default)]
pub(crate) struct XWaylandProcess {
    loop_handle: Option<LoopHandle<'static, State>>,
    source: Option<RegistrationToken>,
    display: Option<u32>,
    /// When it crashed, within the restart policy's window.
    crashes: Vec<Instant>,
    /// Its connection to Koema Comp, where its scale is set.
    client: Option<Client>,
}

/// Above Smithay's `RenderZindex::Shell`, which common windows have, so the space stacks X11
/// menus in front of them; drawing and hit-testing put them in front of the Top layer too.
const OVERRIDE_REDIRECT_Z_INDEX: u8 = 35;

impl State {
    /// Starts XWayland. Its display is [`x_display`](Self::x_display) right away, so `DISPLAY`
    /// can be set before any child starts: an X11 app that connects early waits until it is
    /// ready.
    pub fn start_xwayland(&mut self, loop_handle: LoopHandle<'static, State>) {
        self.xwayland.loop_handle = Some(loop_handle.clone());
        let spawned = crate::spawn::with_signals_unblocked(|| {
            XWayland::spawn(
                &self.display_handle,
                None,
                std::iter::empty::<(String, String)>(),
                std::iter::empty::<String>(),
                // no abstract socket: any sandbox with the network would reach it
                false,
                Stdio::null(),
                Stdio::null(),
                |_| {},
            )
        });
        let (xwayland, client) = match spawned {
            Ok(spawned) => spawned,
            Err(err) => return self.xwayland_failed(&err.to_string()),
        };
        self.xwayland.display = Some(xwayland.display_number());
        self.xwayland.client = Some(client.clone());
        // before it binds the monitors, so that its first wl_output.scale is the right one
        self.update_xwayland_scale();
        let pidfd = client
            .get_data::<XWaylandClientData>()
            .and_then(|data| data.pidfd()?.try_clone_to_owned().ok());
        let source = loop_handle.insert_source(xwayland, move |event, _, state| match event {
            XWaylandEvent::Ready { x11_socket, .. } => {
                // the handle is not kept in here: the loop would own itself and never drop
                // XWayland, nor free its display
                let wm_loop = state.xwayland.loop_handle.clone().unwrap();
                match X11Wm::start_wm(wm_loop, &state.display_handle, x11_socket, client.clone()) {
                    Ok(wm) => {
                        state.xwm = Some(wm);
                        state.update_xwayland_scale();
                    }
                    Err(err) => state.xwayland_failed(&err.to_string()),
                }
            }
            XWaylandEvent::Error => state.xwayland_failed(&gettext("o XWayland terminou ao iniciar")),
        });
        let token = match source {
            Ok(token) => token,
            Err(err) => return self.xwayland_failed(&err.to_string()),
        };
        self.xwayland.source = Some(token);
        // Smithay says nothing when XWayland ends before it is ready, so its process is watched
        // shortcut: without a pidfd (Linux before 5.3) such an XWayland goes unnoticed
        if let Some(pidfd) = pidfd {
            let ended = Generic::new(pidfd, Interest::READ, Mode::Level);
            let _ = loop_handle.insert_source(ended, move |_, _, state| {
                // once ready, its end is a crash, seen by `disconnected`
                if state.xwm.is_none() && state.xwayland.source == Some(token) {
                    state.xwayland_failed(&gettext("o XWayland terminou ao iniciar"));
                }
                Ok(PostAction::Remove)
            });
        }
    }

    /// The X11 display number of Koema Comp's XWayland, while it runs.
    pub fn x_display(&self) -> Option<u32> {
        self.xwayland.display
    }

    /// The scale all X11 apps draw at: the largest of the monitors', rounded up (1.5 gives 2,
    /// and Koema Comp shrinks what they draw). XWayland works in the monitors' own pixels and
    /// Smithay turns them into logical ones with this; the apps are told by XSETTINGS to draw
    /// bigger. Called whenever the monitors or their scales change.
    pub(crate) fn update_xwayland_scale(&mut self) {
        let Some(client) = &self.xwayland.client else {
            return;
        };
        let scale = (self.space.outputs())
            .map(|output| output.current_scale().integer_scale())
            .max()
            .unwrap_or(1)
            .max(1);
        let data = client.get_data::<XWaylandClientData>().unwrap();
        let before = data.compositor_state.client_scale();
        data.compositor_state.set_client_scale(f64::from(scale));
        if before != f64::from(scale) {
            // XWayland hears it in its wl_output.scale
            for output in self.space.outputs() {
                output.change_current_state(None, None, None, None);
            }
        }
        if let Some(xwm) = &mut self.xwm {
            let settings = [
                ("Xft/DPI".to_string(), Value::Integer(96 * 1024 * scale)),
                ("Gtk/CursorThemeSize".to_string(), Value::Integer(24 * scale)),
                // GTK 3 makes its widgets bigger only with these two; Xft/DPI alone grows the text
                ("Gdk/WindowScalingFactor".to_string(), Value::Integer(scale)),
                ("Gdk/UnscaledDPI".to_string(), Value::Integer(96 * 1024)),
            ];
            let _ = xwm.set_xsettings(settings.into_iter());
        }
        if before != f64::from(scale) {
            // the app keeps its logical size: it is asked again for it, in the new pixels
            let windows: Vec<_> = self
                .space
                .elements()
                .filter_map(|w| w.x11_surface().cloned())
                .collect();
            for surface in windows.iter().filter(|s| !s.is_override_redirect()) {
                let _ = surface.configure(surface.last_configure());
            }
        }
    }

    /// XWayland could not start: Koema Comp goes on with Wayland only.
    fn xwayland_failed(&mut self, reason: &str) {
        eprintln!(
            "{}",
            gettext("Koema Comp: o XWayland não pôde ser iniciado ({reason}); seguindo sem aplicativos X11")
                .replace("{reason}", reason)
        );
        self.stop_xwayland();
    }

    fn stop_xwayland(&mut self) {
        self.xwm = None;
        self.xwayland.client = None;
        self.xwayland.display = None;
        if let (Some(handle), Some(source)) = (&self.xwayland.loop_handle, self.xwayland.source.take()) {
            // drops the XWayland, which disconnects its client
            handle.remove(source);
        }
    }

    /// The window of `surface` and the press held on it: an app may move or resize its window
    /// only while a button pressed on that window is down.
    fn x11_grab_start(&self, surface: &X11Surface) -> Option<(WindowElement, GrabStartData<State>)> {
        let start_data = self.seat.get_pointer()?.grab_start_data()?;
        let window = self.x11_window(surface)?;
        let on_it = start_data
            .focus
            .as_ref()
            .is_some_and(|(focus, _)| window.wl_surface().as_deref() == focus.surface().as_ref());
        on_it.then_some((window, start_data))
    }

    /// Koema Comp's window for the X11 window `surface`.
    fn x11_window(&self, surface: &X11Surface) -> Option<WindowElement> {
        self.space
            .elements()
            .find(|w| w.x11_surface() == Some(surface))
            .cloned()
    }

    /// [`Self::x11_window`], or the window if it is minimised or on an Área de Trabalho that is
    /// not shown: a window may ask for attention from where the user does not see it.
    fn listed_x11_window(&self, surface: &X11Surface) -> Option<WindowElement> {
        let windows = self.listed_windows();
        windows
            .into_iter()
            .map(|(window, _)| window)
            .find(|w| w.x11_surface() == Some(surface))
    }
}

impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }
}

impl XwmHandler for State {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.xwm.as_mut().unwrap()
    }

    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn map_window_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if surface.set_mapped(true).is_err() {
            return;
        }
        let window = WindowElement(Window::new_x11_window(surface.clone()));
        // where Wayland windows open too; the app's own position is not used
        let location = self.new_window_location();
        self.space.map_element(window.clone(), location, false);
        window.configure_x11(location, surface.last_configure().size);
        self.window_opens(&window);
        self.tile_new_window(&window);
        // unless a rule sent it to an Área de Trabalho not shown
        if self.space.elements().any(|w| *w == window) {
            self.focus_window(Some(window), SERIAL_COUNTER.next_serial());
        }
    }

    /// A menu, list or tooltip: where the app asks, in front of the common windows and of the
    /// Barra de Tarefas, and with no focus of its own; the app's own X11 grab gives it the input
    /// it needs.
    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        let window = Window::new_x11_window(surface.clone());
        window.override_z_index(OVERRIDE_REDIRECT_Z_INDEX);
        let window = WindowElement(window);
        let location = override_redirect_location(&window, surface.last_configure().loc);
        self.space.map_element(window, location, false);
    }

    fn unmapped_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        let window = self.x11_window(&surface);
        // mapped again, it is a new window
        let window = window.or_else(|| self.minimized_window(|w| w.x11_surface() == Some(&surface)));
        // or one on a hidden Área de Trabalho, where a rule may send it unseen: it leaves it
        let window = window.or_else(|| self.take_hidden(|w| w.x11_surface() == Some(&surface)));
        if let Some(window) = window {
            self.unmap_window(&window);
        }
        if !surface.is_override_redirect() {
            // no longer minimised: mapped again, it shows
            let _ = surface.set_hidden(false);
            let _ = surface.set_mapped(false);
        }
    }

    fn destroyed_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        _x: Option<i32>,
        _y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        // the app picks its size, but for a maximised, fullscreen or tiled window; Koema Comp picks
        // where it goes
        let mut rect = surface.last_configure();
        let tiled = self.x11_window(&surface).is_some_and(|w| w.is_tiled());
        let free = !surface.is_maximized() && !surface.is_fullscreen() && !tiled;
        if let Some(w) = w.filter(|_| free) {
            rect.size.w = w as i32;
        }
        if let Some(h) = h.filter(|_| free) {
            rect.size.h = h as i32;
        }
        let _ = surface.configure(rect);
    }

    /// An override-redirect window moved itself; Koema Comp places the others.
    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        geometry: Rectangle<i32, Logical>,
        _above: Option<u32>,
    ) {
        if let Some(window) = self
            .x11_window(&surface)
            .filter(|_| surface.is_override_redirect())
        {
            let location = override_redirect_location(&window, geometry.loc);
            self.space.relocate_element(&window, location);
        }
    }

    /// A new title is drawn on the title bar; a frame asked for or refused once open moves the
    /// content, so the app is told its place again.
    fn property_notify(&mut self, _xwm: XwmId, surface: X11Surface, property: WmWindowProperty) {
        // the urgency hint of the window's hints, set and cleared by the app
        if matches!(property, WmWindowProperty::Hints)
            && let Some(window) = self.listed_x11_window(&surface)
        {
            match surface.hints().is_some_and(|hints| hints.urgent) {
                true => self.window_asks_attention(&window),
                false => window.set_asks_attention(false),
            }
        }
        let Some(window) = self.x11_window(&surface) else {
            return;
        };
        // a shadow declared after the window was mapped moves the content inside the buffer
        if surface.is_override_redirect() && matches!(property, WmWindowProperty::FrameExtents) {
            let location = override_redirect_location(&window, surface.last_configure().loc);
            self.space.relocate_element(&window, location);
        }
        if matches!(
            property,
            WmWindowProperty::MotifHints | WmWindowProperty::WindowType | WmWindowProperty::FrameExtents
        ) && !surface.is_override_redirect()
            && let Some(location) = self.space.element_location(&window)
        {
            self.relocate_window(&window, location);
            // a maximised one's content grows or shrinks by the title bar
            self.fit_maximized_windows();
        }
        self.redraw_queued = true;
    }

    fn maximize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.app_asks_maximized(&window);
        }
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.set_maximized(&window, false);
        }
    }

    fn minimize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.minimize_window(&window);
        }
    }

    /// A window on screen gets the focus and a minimised one comes back with it, in its own Área
    /// de Trabalho; one on a hidden Área de Trabalho stays there.
    // shortcut: an X11 request carries no token, so any X11 app may take the focus on the Área
    // shown; check its timestamp against the user's last input if one is seen stealing it
    fn active_window_request(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        _timestamp: u32,
        _currently_active_window: Option<X11Surface>,
    ) {
        if let Some(window) = self.x11_window(&surface) {
            self.activate_on_request(&window, true);
        } else if let Some(window) = self.minimized_window(|w| w.x11_surface() == Some(&surface)) {
            // with the focus, as the X11 app could take it right after anyway (see above)
            self.unminimize_window(&window);
        }
    }

    /// The window wants the user to look at it: the Koema Shell is told until it gets the focus.
    fn demands_attention_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.listed_x11_window(&surface) {
            self.window_asks_attention(&window);
        }
    }

    fn undemands_attention_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.listed_x11_window(&surface) {
            window.set_asks_attention(false);
        }
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.set_fullscreen(&window, true, None);
        }
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.set_fullscreen(&window, false, None);
        }
    }

    /// An app that draws its own frame resizes its window from a press on it.
    fn resize_request(&mut self, _xwm: XwmId, surface: X11Surface, _button: u32, edge: X11ResizeEdge) {
        let edges = match edge {
            X11ResizeEdge::Top => ResizeEdge::TOP,
            X11ResizeEdge::Bottom => ResizeEdge::BOTTOM,
            X11ResizeEdge::Left => ResizeEdge::LEFT,
            X11ResizeEdge::Right => ResizeEdge::RIGHT,
            X11ResizeEdge::TopLeft => ResizeEdge::TOP_LEFT,
            X11ResizeEdge::TopRight => ResizeEdge::TOP_RIGHT,
            X11ResizeEdge::BottomLeft => ResizeEdge::BOTTOM_LEFT,
            X11ResizeEdge::BottomRight => ResizeEdge::BOTTOM_RIGHT,
        };
        if let Some((window, start_data)) = self.x11_grab_start(&surface) {
            self.start_resize(window, edges, start_data, SERIAL_COUNTER.next_serial());
        }
    }

    /// An app that draws its own title bar moves its window from a press on it.
    fn move_request(&mut self, _xwm: XwmId, surface: X11Surface, _button: u32) {
        if let Some((window, start_data)) = self.x11_grab_start(&surface) {
            self.start_move(window, start_data, SERIAL_COUNTER.next_serial());
        }
    }

    /// X11 apps may read the Wayland selection only while an X11 window has the keyboard focus,
    /// as a Wayland app only gets it while focused.
    fn allow_selection_access(&mut self, xwm: XwmId, _selection: SelectionTarget) -> bool {
        let focus = self.focused_window();
        focus.is_some_and(|w| w.x11_surface().and_then(|s| s.xwm_id()) == Some(xwm))
    }

    /// An X11 app pastes the Wayland selection.
    fn send_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: OwnedFd) {
        // an error means the Wayland selection went away meanwhile: the X11 app gets nothing
        match selection {
            SelectionTarget::Clipboard => {
                // Koema Comp's own selection: it writes it itself
                match current_data_device_selection_userdata(&self.seat).and_then(|data| data.clone()) {
                    Some(kept) => crate::clipboard::serve(&kept, &mime_type, fd),
                    None => {
                        let _ = request_data_device_client_selection(&self.seat, mime_type, fd);
                    }
                }
            }
            SelectionTarget::Primary => {
                let _ = request_primary_client_selection(&self.seat, mime_type, fd);
            }
        }
    }

    /// An X11 app copied: Koema Comp offers it to the Wayland apps as its own selection.
    fn new_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        let (dh, seat) = (&self.display_handle, &self.seat);
        match selection {
            SelectionTarget::Clipboard => {
                set_data_device_selection(dh, seat, mime_types.clone(), None);
                self.clipboard_copied(Some(mime_types));
            }
            SelectionTarget::Primary => set_primary_selection(dh, seat, mime_types, None),
        }
    }

    /// The X11 app whose selection Koema Comp offers went away; a Wayland app's selection stays.
    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        let (dh, seat) = (&self.display_handle, &self.seat);
        match selection {
            SelectionTarget::Clipboard
                if current_data_device_selection_userdata(seat).is_some_and(|data| data.is_none()) =>
            {
                clear_data_device_selection(dh, seat)
            }
            SelectionTarget::Primary if current_primary_selection_userdata(seat).is_some() => {
                clear_primary_selection(dh, seat)
            }
            _ => {}
        }
    }

    /// XWayland ended with the session open: its windows are gone, and it starts again after
    /// a while, unless it keeps crashing.
    fn disconnected(&mut self, _xwm: XwmId) {
        self.stop_xwayland();
        let dead: Vec<_> = self.space.elements().filter(|w| !w.alive()).cloned().collect();
        for window in dead {
            self.unmap_window(&window);
        }

        let RestartPolicy {
            delay,
            max_failures,
            window,
        } = RestartPolicy::default();
        let now = Instant::now();
        let crashes = &mut self.xwayland.crashes;
        crashes.retain(|&t| now.duration_since(t) < window);
        crashes.push(now);
        if crashes.len() >= max_failures {
            eprintln!(
                "{}",
                gettext(
                    "Koema Comp: o XWayland caiu {count} vezes em menos de {seconds} s e não será \
                     reiniciado de novo; seguindo sem aplicativos X11"
                )
                .replace("{count}", &max_failures.to_string())
                .replace("{seconds}", &window.as_secs().to_string())
            );
            return;
        }
        eprintln!("{}", gettext("Koema Comp: o XWayland caiu; reiniciando"));
        if let Some(handle) = self.xwayland.loop_handle.clone() {
            let restart = handle.insert_source(Timer::from_duration(delay), |_, _, state| {
                if let Some(handle) = state.xwayland.loop_handle.clone() {
                    state.start_xwayland(handle);
                }
                TimeoutAction::Drop
            });
            if restart.is_err() {
                self.xwayland_failed(&gettext("não foi possível agendar o reinício"));
            }
        }
    }
}

/// Where the space puts an override-redirect `window` that X puts at `x_place`. X places the
/// whole buffer, but the space places the content inside the shadow the app declares
/// (`_GTK_FRAME_EXTENTS`, as GTK 3 menus do), so the shadow's width is added.
fn override_redirect_location(window: &WindowElement, x_place: Point<i32, Logical>) -> Point<i32, Logical> {
    x_place + window.geometry().loc
}
