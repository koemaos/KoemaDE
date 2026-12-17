// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

pub(crate) mod compositor;
mod layer_shell;
pub(crate) mod xdg_shell;

use crate::{State, focus::KeyboardFocusTarget, pointer_focus::PointerFocusTarget};

//
// Wl Seat
//

use smithay::input::dnd::{DnDGrab, DndGrabHandler, DndTarget, GrabType, Source};
use smithay::input::pointer::{CursorImageStatus, Focus};
use smithay::input::tablet::TabletSeatHandler;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Serial};
use smithay::wayland::compositor::with_states;
use smithay::wayland::fractional_scale::{FractionalScaleHandler, with_fractional_scale};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::selection::data_device::{
    DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, set_data_device_focus,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState, set_primary_focus,
};
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use std::os::fd::OwnedFd;

impl SeatHandler for State {
    type KeyboardFocus = KeyboardFocusTarget;
    type PointerFocus = PointerFocusTarget;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.seat_state
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.cursor.set_status(image);
        self.redraw_queued = true;
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&KeyboardFocusTarget>) {
        let dh = &self.display_handle;
        let client = focused
            .and_then(|w| w.wl_surface())
            .and_then(|s| dh.get_client(s.id()).ok());
        set_data_device_focus(dh, seat, client.clone());
        set_primary_focus(dh, seat, client);
        let surface = focused.and_then(|w| w.wl_surface());
        self.shortcuts_focus_changed(surface.as_deref());
    }
}

// required by the cursor-shape protocol, which also serves tablet tools; Koema Comp has no tablet
impl TabletSeatHandler for State {
    type ToolFocus = WlSurface;
}

//
// Wl Data Device
//

/// A Wayland app's clipboard and primary selection reach XWayland, and an X11 app's come back
/// as Koema Comp's own selection, which XWayland serves (see `XwmHandler::new_selection`).
impl SelectionHandler for State {
    /// None: an X11 app's, which XWayland serves; else what Koema Comp serves itself (a screenshot,
    /// or a copy whose app went away).
    type SelectionUserData = Option<crate::clipboard::Kept>;

    // an error is a lost X11 connection, which `XwmHandler::disconnected` handles
    fn new_selection(&mut self, ty: SelectionTarget, source: Option<SelectionSource>, _seat: Seat<Self>) {
        let mimes = source.map(|s| s.mime_types());
        if ty == SelectionTarget::Clipboard {
            self.clipboard_copied(mimes.clone());
        }
        if let Some(xwm) = self.xwm.as_mut() {
            let _ = xwm.new_selection(ty, mimes);
        }
    }

    fn send_selection(
        &mut self,
        ty: SelectionTarget,
        mime_type: String,
        fd: OwnedFd,
        _seat: Seat<Self>,
        data: &Option<crate::clipboard::Kept>,
    ) {
        if let Some(kept) = data {
            crate::clipboard::serve(kept, &mime_type, fd);
        } else if let Some(xwm) = self.xwm.as_mut() {
            let _ = xwm.send_selection(ty, mime_type, fd);
        }
    }
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        &mut self.primary_selection_state
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.data_device_state
    }
}

/// The drag's image goes away however the drag ends, and so does the pointer image its source
/// asked for: where the pointer then is has no app to ask for its own (a window's title bar,
/// say), and the drag's "copy" arrow would stay.
impl DndGrabHandler for State {
    fn dropped(
        &mut self,
        _target: Option<DndTarget<'_, Self>>,
        _validated: bool,
        _seat: Seat<Self>,
        _location: Point<f64, Logical>,
    ) {
        self.drag_ended();
    }

    fn cancelled(&mut self, _seat: Seat<Self>, _location: Point<f64, Logical>) {
        self.drag_ended();
    }
}

impl State {
    fn drag_ended(&mut self) {
        self.wayland_drag = false;
        self.cursor.set_drag_icon(None);
        self.cursor.set_status(CursorImageStatus::default_named());
        self.redraw_queued = true;
    }
}

impl WaylandDndGrabHandler for State {
    fn dnd_requested<S: Source>(
        &mut self,
        source: S,
        icon: Option<WlSurface>,
        seat: Seat<Self>,
        serial: Serial,
        type_: GrabType,
    ) {
        match type_ {
            GrabType::Pointer => {
                let ptr = seat.get_pointer().unwrap();
                let start_data = ptr.grab_start_data().unwrap();

                // create a dnd grab to start the operation
                let grab = DnDGrab::new_pointer(&self.display_handle, start_data, source, seat);
                ptr.set_grab(self, grab, serial, Focus::Keep);
                self.wayland_drag = true;
                // after the grab it replaces was cancelled, taking that one's image
                self.cursor.set_drag_icon(icon);
            }
            GrabType::Touch => {
                // Koema Comp has no touch input yet
                source.cancel();
            }
        }
    }
}

//
// Wl Output & Xdg Output
//

impl OutputHandler for State {}

//
// Fractional scale
//

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        // later changes go out after each redraw check (see `State::send_frame_callbacks`)
        let Some(output) = self.output_for_scale(&surface) else {
            return;
        };
        with_states(&surface, |states| {
            with_fractional_scale(states, |fractional| {
                fractional.set_preferred_scale(output.current_scale().fractional_scale())
            })
        });
    }
}

smithay::delegate_dispatch2!(State);
