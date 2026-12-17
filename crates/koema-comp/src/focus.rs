// Portions derived from Smithay's anvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! Who has the keyboard: a window, or a surface of the Koema Shell, a superfície ancorada
//! that asks for it (a Painel) or a menu of a superfície ancorada (a Painel's or the bar's).

use std::{borrow::Cow, cell::Cell};

use smithay::{
    backend::{
        input::{InputTime, KeyState},
        renderer::utils::with_renderer_surface_state,
    },
    desktop::{LayerSurface, PopupKind, find_popup_root_surface},
    input::{
        Seat,
        keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, SERIAL_COUNTER, Serial},
    wayland::{compositor::with_states, seat::WaylandFocus, shell::wlr_layer::Layer},
};

use crate::{State, window::WindowElement};

#[derive(Debug, Clone, PartialEq)]
pub enum KeyboardFocusTarget {
    Window(WindowElement),
    /// A layer surface or a menu opened from one.
    Surface(WlSurface),
}

impl From<PopupKind> for KeyboardFocusTarget {
    fn from(popup: PopupKind) -> Self {
        KeyboardFocusTarget::Surface(popup.wl_surface().clone())
    }
}

/// The pointer side of a popup grab, whose root is always a layer surface.
impl From<KeyboardFocusTarget> for WlSurface {
    fn from(target: KeyboardFocusTarget) -> Self {
        match target {
            KeyboardFocusTarget::Surface(surface) => surface,
            // shortcut: an X11 window not yet associated has no surface; popup grabs are only
            // taken for layer surfaces, so this is unreachable until window menus get them
            KeyboardFocusTarget::Window(window) => {
                window.wl_surface().expect("a window's surface").into_owned()
            }
        }
    }
}

impl From<KeyboardFocusTarget> for crate::pointer_focus::PointerFocusTarget {
    fn from(target: KeyboardFocusTarget) -> Self {
        WlSurface::from(target).into()
    }
}

impl IsAlive for KeyboardFocusTarget {
    fn alive(&self) -> bool {
        match self {
            KeyboardFocusTarget::Window(window) => window.alive(),
            KeyboardFocusTarget::Surface(surface) => surface.alive(),
        }
    }
}

impl WaylandFocus for KeyboardFocusTarget {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            KeyboardFocusTarget::Window(window) => window.wl_surface(),
            KeyboardFocusTarget::Surface(surface) => Some(Cow::Borrowed(surface)),
        }
    }
}

impl KeyboardTarget<State> for KeyboardFocusTarget {
    fn enter(&self, seat: &Seat<State>, data: &mut State, keys: Vec<KeysymHandle<'_>>, serial: Serial) {
        match self {
            KeyboardFocusTarget::Window(w) => KeyboardTarget::enter(w, seat, data, keys, serial),
            KeyboardFocusTarget::Surface(s) => KeyboardTarget::enter(s, seat, data, keys, serial),
        }
    }

    fn leave(&self, seat: &Seat<State>, data: &mut State, serial: Serial) {
        match self {
            KeyboardFocusTarget::Window(w) => KeyboardTarget::leave(w, seat, data, serial),
            KeyboardFocusTarget::Surface(s) => KeyboardTarget::leave(s, seat, data, serial),
        }
    }

    fn key(
        &self,
        seat: &Seat<State>,
        data: &mut State,
        key: KeysymHandle<'_>,
        state: KeyState,
        serial: Serial,
        time: InputTime,
    ) {
        match self {
            KeyboardFocusTarget::Window(w) => KeyboardTarget::key(w, seat, data, key, state, serial, time),
            KeyboardFocusTarget::Surface(s) => KeyboardTarget::key(s, seat, data, key, state, serial, time),
        }
    }

    fn modifiers(&self, seat: &Seat<State>, data: &mut State, modifiers: ModifiersState, serial: Serial) {
        match self {
            KeyboardFocusTarget::Window(w) => KeyboardTarget::modifiers(w, seat, data, modifiers, serial),
            KeyboardFocusTarget::Surface(s) => KeyboardTarget::modifiers(s, seat, data, modifiers, serial),
        }
    }
}

impl State {
    /// The window with the keyboard focus; none while a Painel or one of its menus has it.
    pub fn focused_window(&self) -> Option<WindowElement> {
        match self.keyboard().current_focus() {
            Some(KeyboardFocusTarget::Window(window)) => Some(window),
            _ => None,
        }
    }

    /// The window shown as active: the one with the keyboard or, while a Painel has it, the
    /// one it gives it back to, which stays activated meanwhile.
    pub(crate) fn active_window(&self) -> Option<WindowElement> {
        match self.focused_layer() {
            Some(_) => self
                .focus_before_layer
                .clone()
                .filter(|window| self.space.elements().any(|w| w == window)),
            None => self.focused_window(),
        }
    }

    /// The layer surface with the keyboard focus, itself or through one of its menus.
    pub(crate) fn focused_layer(&self) -> Option<LayerSurface> {
        let Some(KeyboardFocusTarget::Surface(surface)) = self.keyboard().current_focus() else {
            return None;
        };
        let root = self
            .popups
            .find_popup(&surface)
            .and_then(|popup| find_popup_root_surface(&popup).ok())
            .unwrap_or(surface);
        self.layer_for(&root).map(|(_, layer)| layer)
    }

    /// `layer` was committed. When it starts showing on the Top or Overlay layer and asks for
    /// the keyboard, it gets it; when it stops showing, it gives the keyboard back.
    pub(crate) fn layer_committed(&mut self, layer: &LayerSurface) {
        let showing =
            with_renderer_surface_state(layer.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false);
        let was_showing = with_states(layer.wl_surface(), |states| {
            states
                .data_map
                .get_or_insert(|| Showing(Cell::new(false)))
                .0
                .replace(showing)
        });
        if showing && !was_showing {
            self.panel_shows(layer);
        }
        let interactive = layer.can_receive_keyboard_focus();
        // whether it asked for the keyboard at its last commit: a bar that starts asking is told
        // from one that asked already
        let was_asking = with_states(layer.wl_surface(), |states| {
            states
                .data_map
                .get_or_insert(|| Asking(Cell::new(false)))
                .0
                .replace(interactive)
        });
        let focused = self.focused_layer().as_ref() == Some(layer);
        if showing && was_showing && interactive && !focused && self.taskbar_may_take(layer) {
            // the taskbar gesture: a shown taskbar asks for the keyboard
            self.keep_window_to_give_back();
            let target = KeyboardFocusTarget::Surface(layer.wl_surface().clone());
            self.set_keyboard_focus(Some(target), SERIAL_COUNTER.next_serial());
            self.redraw_queued = true;
        } else if showing
            && interactive
            && !focused
            && self.island_may_take(layer, interactive && !was_asking)
        {
            // the Ilha gesture, or the next bar of the Ilha taking the keyboard from the one before
            self.keep_window_to_give_back();
            let target = KeyboardFocusTarget::Surface(layer.wl_surface().clone());
            self.set_keyboard_focus(Some(target), SERIAL_COUNTER.next_serial());
            self.redraw_queued = true;
        } else if showing && !interactive && self.focused_layer().as_ref() == Some(layer) {
            // it lets the keyboard go
            self.leave_layer(layer);
        }
        // shortcut: Exclusive is taken as OnDemand, so another surface may take the keyboard
        // from it; enforce it if a client needs to hold the keyboard (a lock screen)
        if showing
            && !was_showing
            && layer.can_receive_keyboard_focus()
            && matches!(layer.layer(), Layer::Top | Layer::Overlay)
        {
            // a Painel that takes the keyboard from a bar of the Ilha remembers the bar
            self.island_before_panel = self
                .focused_layer()
                .filter(|held| held.namespace() == "koema-island" && layer.namespace() != "koema-island")
                .map(|held| held.wl_surface().clone());
            self.keep_window_to_give_back();
            let target = KeyboardFocusTarget::Surface(layer.wl_surface().clone());
            self.set_keyboard_focus(Some(target), SERIAL_COUNTER.next_serial());
            self.redraw_queued = true;
        } else if !showing && was_showing {
            self.panel_hides(layer);
            self.layer_gone(layer);
        }
    }

    /// Whether `layer` is a taskbar of the Koema Shell told, within the last second, to give its
    /// taskbar the keyboard; once.
    fn taskbar_may_take(&mut self, layer: &LayerSurface) -> bool {
        let Some((client, at)) = self.taskbar_keyboard_asked.clone() else {
            return false;
        };
        let mine = smithay::reexports::wayland_server::Resource::client(layer.wl_surface())
            .is_some_and(|c| c.id() == client);
        let recent = crate::animation::monotonic_now().saturating_sub(at) < std::time::Duration::from_secs(1);
        if mine && recent && layer.namespace() == "koema-taskbar" {
            self.taskbar_keyboard_asked = None;
            return true;
        }
        false
    }

    /// Whether the bar of the Ilha `layer`, which asks for the keyboard and has not got it, may
    /// have it: within the last second of the Koema Shell's being told the Ilha gesture, once; or
    /// when it `started` asking while another bar of the same client's Ilha has the keyboard.
    fn island_may_take(&mut self, layer: &LayerSurface, started: bool) -> bool {
        if layer.namespace() != "koema-island" {
            return false;
        }
        let client_of = |layer: &LayerSurface| {
            smithay::reexports::wayland_server::Resource::client(layer.wl_surface()).map(|c| c.id())
        };
        let mine = client_of(layer);
        if let Some((client, at)) = self.island_keyboard_asked.clone() {
            let recent =
                crate::animation::monotonic_now().saturating_sub(at) < std::time::Duration::from_secs(1);
            if recent && Some(client) == mine {
                self.island_keyboard_asked = None;
                return true;
            }
        }
        started
            && self
                .focused_layer()
                .is_some_and(|held| held.namespace() == "koema-island" && client_of(&held) == mine)
    }

    /// `layer`, which has the keyboard, lets it go or goes. A Painel opened from a bar of the
    /// Ilha gives it back to the bar, if that is still shown and still asks for it; anything
    /// else gives it to the window that had it.
    pub(crate) fn leave_layer(&mut self, layer: &LayerSurface) {
        let bar = self
            .island_before_panel
            .take()
            .filter(|_| layer.namespace() != "koema-island")
            .filter(IsAlive::alive)
            .and_then(|surface| self.layer_for(&surface).map(|(_, bar)| bar))
            .filter(|bar| bar.can_receive_keyboard_focus() && Self::layer_showing(bar));
        match bar {
            Some(bar) => {
                let target = KeyboardFocusTarget::Surface(bar.wl_surface().clone());
                self.set_keyboard_focus(Some(target), SERIAL_COUNTER.next_serial());
                self.redraw_queued = true;
            }
            None => self.give_keyboard_back(),
        }
    }

    /// Whether `layer` had a buffer at its last commit.
    pub(crate) fn layer_showing(layer: &LayerSurface) -> bool {
        with_states(layer.wl_surface(), |states| {
            states.data_map.get::<Showing>().is_some_and(|s| s.0.get())
        })
    }

    /// `layer` hides or goes away: if it or its menu has the keyboard, it is given back.
    pub(crate) fn layer_gone(&mut self, layer: &LayerSurface) {
        if self.focused_layer().as_ref() == Some(layer) {
            self.leave_layer(layer);
        }
    }

    /// The keyboard goes to a surface of the Koema Shell: the window that has it is the one to
    /// give it back to. From one of its surfaces to another, that window stays.
    pub(crate) fn keep_window_to_give_back(&mut self) {
        if !matches!(
            self.keyboard().current_focus(),
            Some(KeyboardFocusTarget::Surface(_))
        ) {
            self.focus_before_layer = self.focused_window();
        }
    }

    /// The window that had the keyboard before a surface of the Koema Shell took it gets it
    /// back; if that one left the screen meanwhile, the front window does, as when it closes.
    pub(crate) fn give_keyboard_back(&mut self) {
        self.island_before_panel = None;
        let window = self.focus_before_layer.take().and_then(|window| {
            if self.space.elements().any(|w| *w == window) {
                return Some(window);
            }
            let windows = self.space.elements().filter(|w| !w.is_override_redirect());
            crate::tiling::front_in_sight(windows, |w| self.hidden_in_stack(w))
        });
        self.focus_window(window, SERIAL_COUNTER.next_serial());
        self.redraw_queued = true;
    }
}

/// Whether a layer surface had a buffer at its last commit.
struct Showing(Cell<bool>);

/// Whether a layer surface asked for the keyboard at its last commit.
struct Asking(Cell<bool>);
