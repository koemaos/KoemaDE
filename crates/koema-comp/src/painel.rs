//! The Painel de Configurações' shortcut recorder: while it records, Koema Comp hands the Painel's
//! window the keys of its own shortcuts (all but quitting the session and the TTY switch).
//! The request is the standard keyboard-shortcuts-inhibit protocol, which GTK speaks; Koema Comp
//! grants it only to the Painel (ADR 0001), only on the window with the keyboard focus, and
//! takes it back for good when that window loses the focus.

use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::{
        keyboard_shortcuts_inhibit::{
            KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
        },
        seat::WaylandFocus,
    },
};

use crate::state::{ClientState, State};

pub(crate) struct ShortcutsInhibit {
    state: KeyboardShortcutsInhibitState,
    /// The requests granted and not taken back.
    active: Vec<KeyboardShortcutsInhibitor>,
}

impl ShortcutsInhibit {
    pub(crate) fn new(dh: &smithay::reexports::wayland_server::DisplayHandle) -> Self {
        Self {
            state: KeyboardShortcutsInhibitState::new::<State>(dh),
            active: Vec::new(),
        }
    }
}

impl State {
    fn keyboard_focus_surface(&self) -> Option<WlSurface> {
        let focus = self.seat.get_keyboard()?.current_focus()?;
        focus.wl_surface().map(|surface| surface.into_owned())
    }

    /// Whether the window with the keyboard focus has the keys of the shortcuts now.
    pub(crate) fn shortcuts_inhibited(&self) -> bool {
        let focus = self.keyboard_focus_surface();
        let inhibit = &self.shortcuts_inhibit;
        focus.is_some_and(|focus| inhibit.active.iter().any(|i| *i.wl_surface() == focus))
    }

    /// The keyboard went to `focused`: a request of any other window falls.
    pub(crate) fn shortcuts_focus_changed(&mut self, focused: Option<&WlSurface>) {
        self.shortcuts_inhibit.active.retain(|inhibitor| {
            let keep = Some(inhibitor.wl_surface()) == focused;
            if !keep {
                inhibitor.inactivate();
            }
            keep
        });
    }
}

impl KeyboardShortcutsInhibitHandler for State {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.shortcuts_inhibit.state
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        let surface = inhibitor.wl_surface();
        let painel = surface
            .client()
            .and_then(|client| {
                client
                    .get_data::<ClientState>()
                    .map(|data| data.may_inhibit_shortcuts)
            })
            .unwrap_or(false);
        if painel && self.keyboard_focus_surface().as_ref() == Some(surface) {
            inhibitor.activate();
            self.shortcuts_inhibit.active.push(inhibitor);
        }
    }

    fn inhibitor_destroyed(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        self.shortcuts_inhibit.active.retain(|i| *i != inhibitor);
    }
}
