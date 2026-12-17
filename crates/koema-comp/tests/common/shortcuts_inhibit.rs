//! A client of `zwp_keyboard_shortcuts_inhibit_manager_v1`, as GTK is while the Painel de
//! Configurações records a shortcut.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use koema_comp::ClientState;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
    zwp_keyboard_shortcuts_inhibitor_v1::{self, ZwpKeyboardShortcutsInhibitorV1},
};

use super::{App, Events, Headless};

/// A request to have the keys without Koema Comp's shortcuts, and whether Koema Comp granted it.
pub struct Inhibitor {
    pub object: ZwpKeyboardShortcutsInhibitorV1,
    active: Arc<AtomicBool>,
}

impl Inhibitor {
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
}

impl Headless {
    /// A window of a connection Koema Comp took for the Painel de Configurações' executable.
    pub fn open_painel(&mut self, width: i32, height: i32) -> App {
        let client = self.connect_with(ClientState {
            may_inhibit_shortcuts: true,
            ..ClientState::default()
        });
        self.open_app_on(client, width, height, |_, _, _| {})
    }

    /// Asks Koema Comp to deliver every key to `app`'s window without its shortcuts.
    pub fn inhibit_shortcuts(&mut self, app: &mut App) -> Inhibitor {
        let manager: ZwpKeyboardShortcutsInhibitManagerV1 = app.client.bind(1);
        let active = Arc::new(AtomicBool::new(false));
        let object = manager.inhibit_shortcuts(&app.surface, &app.seat, &app.client.qh, active.clone());
        self.roundtrip(&mut app.client);
        Inhibitor { object, active }
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, Arc<AtomicBool>> for Events {
    fn event(
        _: &mut Self,
        _: &ZwpKeyboardShortcutsInhibitorV1,
        event: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        active: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let now = matches!(event, zwp_keyboard_shortcuts_inhibitor_v1::Event::Active);
        active.store(now, Ordering::SeqCst);
    }
}

delegate_noop!(Events: ZwpKeyboardShortcutsInhibitManagerV1);
