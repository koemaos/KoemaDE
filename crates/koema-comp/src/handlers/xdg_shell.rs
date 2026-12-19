// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

use std::time::Duration;

use smithay::{
    desktop::{
        PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy, Space, Window,
        find_popup_root_surface, get_popup_toplevel_coords, layer_map_for_output,
    },
    input::{
        Seat,
        pointer::{Focus, GrabStartData as PointerGrabStartData},
    },
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            Resource,
            protocol::{wl_output::WlOutput, wl_seat, wl_surface::WlSurface},
        },
    },
    utils::{Point, Rectangle, SERIAL_COUNTER, Serial},
    wayland::{
        seat::WaylandFocus,
        shell::xdg::{
            PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState, dialog::XdgDialogHandler,
        },
        xdg_toplevel_tag::XdgToplevelTagHandler,
        xdg_activation::{
            XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
        },
    },
};

use crate::{
    ClientState, State,
    focus::KeyboardFocusTarget,
    grabs::{MoveSurfaceGrab, ResizeEdge, ResizeSurfaceGrab},
    window::WindowElement,
};

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        smithay::wayland::compositor::add_pre_commit_hook::<Self, _>(
            surface.wl_surface(),
            |state, _, surface| state.hold_layout_commit(surface),
        );
        let window = WindowElement(Window::new_wayland_window(surface));
        let location = self.new_window_location();
        self.space.map_element(window.clone(), location, false);
        self.window_opens(&window);
        self.tile_new_window(&window);
        self.focus_window(Some(window.clone()), SERIAL_COUNTER.next_serial());
        self.nudge_screen_reader_for_window(&window);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let window = self.window_for(surface.wl_surface());
        if let Some(window) = window.or_else(|| self.minimized_window(|w| w.toplevel() == Some(&surface))) {
            self.unmap_window(&window);
        } else if let Some(window) = self.window_in_sight(|w| w.toplevel() == Some(&surface)) {
            // one of an Área sliding away stays listed there until it shows, as when hidden
            self.window_closes(&window);
        }
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.rule_on_top_by_tag(&window);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.minimize_window(&window);
        }
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        self.unconstrain_popup(&surface);
        let _ = self.popups.track_popup(PopupKind::Xdg(surface));
    }

    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|state| {
            let geometry = positioner.get_geometry();
            state.geometry = geometry;
            state.positioner = positioner;
        });
        self.unconstrain_popup(&surface);
        surface.send_repositioned(token);
    }

    fn move_request(&mut self, surface: ToplevelSurface, seat: wl_seat::WlSeat, serial: Serial) {
        let seat = Seat::from_resource(&seat).unwrap();
        if let Some(start_data) = check_grab(&seat, surface.wl_surface(), serial)
            && let Some(window) = self.window_for(surface.wl_surface())
        {
            self.start_move(window, start_data, serial);
        }
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        seat: wl_seat::WlSeat,
        serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        let seat = Seat::from_resource(&seat).unwrap();
        if let Some(start_data) = check_grab(&seat, surface.wl_surface(), serial)
            && let Some(window) = self.window_for(surface.wl_surface())
        {
            self.start_resize(window, edges.into(), start_data, serial);
        }
    }

    /// A menu of a superfície ancorada closes on a click on another app or the background, and
    /// gets the keyboard, the bar's too though the bar does not ask for it: a menu that grabs
    /// wants the arrows, Enter and Esc (GTK grabs for every menu that closes on a click outside).
    // shortcut: grabs of windows' menus are ignored, so such a menu does not close on a click
    // outside it nor get the keyboard; implement them when apps' menus must behave
    fn grab(&mut self, surface: PopupSurface, seat: wl_seat::WlSeat, serial: Serial) {
        // locked, no menu takes the keyboard or the pointer from the lock screen
        if self.is_locked() {
            return;
        }
        let kind = PopupKind::Xdg(surface);
        let Some((_, layer)) = find_popup_root_surface(&kind)
            .ok()
            .and_then(|root| self.layer_for(&root))
        else {
            return;
        };
        let seat = Seat::<State>::from_resource(&seat).unwrap();
        let root = KeyboardFocusTarget::Surface(layer.wl_surface().clone());
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) else {
            return;
        };
        // another grab under way, not the press that opened it nor its parent menu's, refuses it
        let keyboard = self.keyboard();
        let pointer = seat.get_pointer().unwrap();
        let previous = grab.previous_serial().unwrap_or(serial);
        let free = |grabbed: bool, has: &dyn Fn(Serial) -> bool| !grabbed || has(serial) || has(previous);
        if !free(keyboard.is_grabbed(), &|s| keyboard.has_grab(s))
            || !free(pointer.is_grabbed(), &|s| pointer.has_grab(s))
        {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        self.keep_window_to_give_back();
        keyboard.set_focus(self, grab.current_grab(), serial);
        // the bar's menu takes none: its grab, ended, would give the keyboard to the bar, and a
        // menu closing is when it goes back to the window (`popup_destroyed`)
        // shortcut: so the keyboard stays in the bar's first menu, not a nested one, and any
        // focus change (a new window, an Área switch, an activation) takes it from the menu,
        // which stays open; grab it too if the shell ever nests menus or that shows
        if layer.can_receive_keyboard_focus() {
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
    }

    /// A menu with the keyboard hands it to the surface it opened from, so that a Painel
    /// closing right after its menu still gives the keyboard back to the window; the bar's,
    /// which takes no keyboard, gives it back to the window itself.
    fn popup_destroyed(&mut self, surface: PopupSurface) {
        // the menu's grab ends now, not at the next loop's cleanup, so the focus may move
        self.popups.cleanup();
        let keyboard = self.keyboard();
        if keyboard.current_focus() != Some(KeyboardFocusTarget::Surface(surface.wl_surface().clone())) {
            return;
        }
        let parent = surface.get_parent_surface().filter(|parent| {
            self.popups.find_popup(parent).is_some()
                || self
                    .layer_for(parent)
                    .is_some_and(|(_, layer)| layer.can_receive_keyboard_focus())
        });
        match parent {
            Some(parent) => {
                let parent = KeyboardFocusTarget::Surface(parent);
                self.set_keyboard_focus(Some(parent), SERIAL_COUNTER.next_serial());
            }
            None => self.give_keyboard_back(),
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        match self.window_for(surface.wl_surface()) {
            Some(window) => self.app_asks_maximized(&window),
            // on a hidden Área de Trabalho: fitted when that one shows again
            None => surface.with_pending_state(|state| {
                state.states.set(xdg_toplevel::State::Maximized);
            }),
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.set_maximized(&window, false);
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            let output = output.as_ref().and_then(Output::from_resource);
            self.set_fullscreen(&window, true, output);
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.set_fullscreen(&window, false, None);
        }
    }
}

/// The mark of a token Koema Comp grants (see `XdgActivationHandler for State`), and to whom.
#[derive(Clone, PartialEq)]
enum Granted {
    /// The Koema Shell, launching an app from the bar or the Menu Iniciar, on that monitor.
    Shell(Option<Output>),
    /// An app, with its last press.
    Press,
}

/// How long a token is good for after it was asked for, as in anvil.
pub(crate) const TOKEN_LIFETIME: Duration = Duration::from_secs(10);

/// An app asks for a window to be brought to the user: one run again for the window it has
/// open, one launched for its first, one whose link was clicked in another. Koema Comp grants a
/// token the Koema Shell asked for, for an app it launches, or one the asking app asked for
/// with the serial of the last click or key press it got, while that is the last press of all
/// (Firefox, at a click on its notification, first asks with the last key it got, however old). The Koema Shell's brings the window
/// to the Área de Trabalho the user is on; the app's takes the user to the window's.
/// With any other token only a minimised window comes back, in its own Área de Trabalho: no
/// app pulls the user to another, and the window asks for the user's attention instead (the
/// Koema Shell shows it until the window gets the focus).
impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    fn token_created(&mut self, _: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        // tokens no app used do not pile up
        self.xdg_activation_state
            .retain_tokens(|_, data| data.timestamp.elapsed() < TOKEN_LIFETIME);
        if let Some(granted) = self.grants(&data) {
            data.user_data.insert_if_missing(|| granted);
        }
        // kept when not granted too: a minimised window's own request brings it back
        true
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.xdg_activation_state.remove_token(&token);
        let granted = data.user_data.get::<Granted>().cloned();
        let granted = granted.filter(|_| data.timestamp.elapsed() < TOKEN_LIFETIME);
        let window = self
            .listed_windows()
            .into_iter()
            .map(|(window, _)| window)
            .find(|w| w.wl_surface().as_deref() == Some(&surface));
        // the token a window was launched with does not undo the rule that sent it elsewhere
        let window = window.filter(|w| !w.sent_by_rule_since(data.timestamp));
        match (window, granted) {
            // a single-instance app launched again comes to the user, who stays where they are
            (Some(window), Some(Granted::Shell(output))) => {
                self.window_launched(&window, token.as_str());
                self.bring_to_user(&window, output);
            }
            (Some(window), granted) => {
                self.activate_on_request(&window, granted.is_some());
                // no focus given: the user is told to look at it instead
                if granted.is_none() {
                    self.window_asks_attention(&window);
                }
            }
            (None, _) => {}
        }
    }
}

impl State {
    /// A token asked for by the Koema Shell, or by an app with the serial of the last button or
    /// key press Koema Comp delivered to it.
    fn grants(&self, data: &XdgActivationTokenData) -> Option<Granted> {
        let client = data.client_id.clone()?;
        let data_of_client = self
            .display_handle
            .backend_handle()
            .get_client_data(client)
            .ok()?;
        let data_of_client = data_of_client.downcast_ref::<ClientState>()?;
        if data_of_client.is_koema_shell {
            return Some(Granted::Shell(self.launch_output(data)));
        }
        let last_press = *data_of_client.last_press.lock().unwrap();
        data.serial
            .as_ref()
            // the app's last press, and nothing pressed anywhere since
            .is_some_and(|(serial, _)| Some(*serial) == last_press && last_press == self.last_press)
            .then_some(Granted::Press)
    }

    /// The monitor a launch from the Koema Shell comes from, as it asks for the token: that of
    /// the shell's surface it names, or of the Painel with the keyboard (the Menu Iniciar), or
    /// the one under the pointer (on the bar clicked).
    fn launch_output(&self, data: &XdgActivationTokenData) -> Option<Output> {
        let surface = data.surface.clone();
        let surface = surface.or_else(|| Some(self.focused_layer()?.wl_surface().clone()));
        match surface.and_then(|surface| self.layer_for(&surface)) {
            Some((output, _)) => Some(output),
            None => self.space.output_under(self.pointer_location()).next().cloned(),
        }
    }
}

fn check_grab(
    seat: &Seat<State>,
    surface: &WlSurface,
    serial: Serial,
) -> Option<PointerGrabStartData<State>> {
    let pointer = seat.get_pointer()?;

    // Check that this surface has a click grab.
    if !pointer.has_grab(serial) {
        return None;
    }

    let start_data = pointer.grab_start_data()?;

    let (focus, _) = start_data.focus.as_ref()?;
    // If the focus was for a different surface, ignore the request.
    if !focus
        .surface()
        .is_some_and(|focus| focus.id().same_client_as(&surface.id()))
    {
        return None;
    }

    Some(start_data)
}

/// Should be called on `WlSurface::commit`
pub fn handle_commit(popups: &mut PopupManager, space: &Space<WindowElement>, surface: &WlSurface) {
    // Handle toplevel commits.
    if let Some(toplevel) = window_for(space, surface).and_then(|w| w.toplevel().cloned())
        && !toplevel.is_initial_configure_sent()
    {
        toplevel.send_configure();
    }

    // Handle popup commits.
    popups.commit(surface);
    if let Some(popup) = popups.find_popup(surface) {
        match popup {
            PopupKind::Xdg(ref xdg) => {
                if !xdg.is_initial_configure_sent() {
                    // NOTE: This should never fail as the initial configure is always
                    // allowed.
                    xdg.send_configure().expect("initial configure failed");
                }
            }
            PopupKind::InputMethod(ref _input_method) => {}
        }
    }
}

/// The window whose main surface is `surface`, a Wayland or an X11 one.
pub(crate) fn window_for(space: &Space<WindowElement>, surface: &WlSurface) -> Option<WindowElement> {
    space
        .elements()
        .find(|w| w.wl_surface().as_deref() == Some(surface))
        .cloned()
}

impl State {
    fn window_for(&self, surface: &WlSurface) -> Option<WindowElement> {
        window_for(&self.space, surface)
    }

    /// Moves `window` with the pointer until the grab's button is released.
    pub(crate) fn start_move(
        &mut self,
        window: WindowElement,
        start_data: PointerGrabStartData<State>,
        serial: Serial,
    ) {
        let initial_window_location = self.space.element_location(&window).unwrap();
        self.tile_dragged(&window);
        let grab = MoveSurfaceGrab {
            start_data,
            window,
            initial_window_location,
            divide: None,
            released_at: None,
        };
        self.seat
            .get_pointer()
            .unwrap()
            .set_grab(self, grab, serial, Focus::Clear);
    }

    /// Resizes `window` from `edges` with the pointer until the grab's button is released; not
    /// one of a layout, whose size is its rectangle's (the divide beside it resizes it).
    pub(crate) fn start_resize(
        &mut self,
        window: WindowElement,
        edges: ResizeEdge,
        start_data: PointerGrabStartData<State>,
        serial: Serial,
    ) {
        if window.is_tiled() {
            return;
        }
        let initial_window_location = self.space.element_location(&window).unwrap();
        // content sizes: what is asked of the app
        let initial_window_size = window.0.geometry().size;
        if let Some(toplevel) = window.toplevel() {
            toplevel.with_pending_state(|state| {
                state.states.set(xdg_toplevel::State::Resizing);
            });
            toplevel.send_pending_configure();
        }

        let grab = ResizeSurfaceGrab::start(
            start_data,
            window,
            edges,
            Rectangle::new(initial_window_location, initial_window_size),
        );
        self.seat
            .get_pointer()
            .unwrap()
            .set_grab(self, grab, serial, Focus::Clear);
    }

    pub(crate) fn unconstrain_popup(&self, popup: &PopupSurface) {
        let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else {
            return;
        };
        // kept on the monitor of the window or superfície ancorada it belongs to; the positioner
        // is relative to the content, below a window's title bar
        let place = match self.window_for(&root) {
            Some(window) => self
                .output_of(&window)
                .and_then(|output| self.space.output_geometry(&output))
                .map(|output_geo| {
                    let location = self.space.element_location(&window).unwrap();
                    (output_geo, location + Point::from((0, window.title_bar_height())))
                }),
            None => self.layer_for(&root).and_then(|(output, layer)| {
                let output_geo = self.space.output_geometry(&output)?;
                let layer_loc = layer_map_for_output(&output).layer_geometry(&layer)?.loc;
                Some((output_geo, output_geo.loc + layer_loc))
            }),
        };
        let Some((output_geo, content_loc)) = place else {
            return;
        };

        // The target geometry for the positioner should be relative to its parent's geometry, so
        // we will compute that here.
        let mut target = output_geo;
        target.loc -= get_popup_toplevel_coords(&PopupKind::Xdg(popup.clone()));
        target.loc -= content_loc;

        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }
}

// the hint of each toplevel is kept by Smithay and read when a window is to get the keyboard
impl XdgDialogHandler for State {}

impl XdgToplevelTagHandler for State {
    fn set_tag(&mut self, toplevel: xdg_toplevel::XdgToplevel, _tag: String) {
        let surface = (self.xdg_shell_state.toplevel_surfaces().iter())
            .find(|t| t.xdg_toplevel() == &toplevel)
            .map(|t| t.wl_surface().clone());
        if let Some(window) = surface.and_then(|s| self.window_for(&s)) {
            self.rule_on_top_by_tag(&window);
        }
    }
}
