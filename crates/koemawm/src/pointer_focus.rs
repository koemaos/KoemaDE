// Portions derived from Smithay's anvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! What the pointer can be over: a Wayland surface, or an X11 window. They are told apart
//! because a drag and drop onto an X11 window is not a Wayland data offer but XDND, which
//! Smithay does through the X11 window ([`X11Surface`]), not through the surface XWayland
//! draws it on. Everything else (clicks, scrolls, constraints) goes to that surface as before.

use std::{any::Any, borrow::Cow, os::fd::OwnedFd, sync::Arc};

use smithay::{
    backend::input::InputTime,
    input::{
        Seat,
        dnd::{DndAction, DndFocus, OfferData, Source, SourceMetadata},
        pointer::{
            AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
            GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
            GestureSwipeUpdateEvent, MotionEvent, PointerTarget, RelativeMotionEvent,
        },
    },
    reexports::wayland_server::{DisplayHandle, protocol::wl_surface::WlSurface},
    utils::{IsAlive, Logical, Point, Serial},
    wayland::{seat::WaylandFocus, selection::data_device::WlOfferData},
    xwayland::{X11Surface, xwm::XwmOfferData},
};

use crate::State;

/// The target of the pointer: the surface it is over, or the X11 window that surface is of.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum PointerFocusTarget {
    Wayland(WlSurface),
    X11(X11Surface),
}

impl From<WlSurface> for PointerFocusTarget {
    fn from(surface: WlSurface) -> Self {
        Self::Wayland(surface)
    }
}

impl PointerFocusTarget {
    /// The surface an app is told about the pointer on.
    pub fn surface(&self) -> Option<WlSurface> {
        self.wl_surface().map(Cow::into_owned)
    }

    fn inner(&self) -> &dyn PointerTarget<State> {
        match self {
            Self::Wayland(surface) => surface,
            Self::X11(surface) => surface,
        }
    }
}

impl IsAlive for PointerFocusTarget {
    fn alive(&self) -> bool {
        match self {
            Self::Wayland(surface) => surface.alive(),
            Self::X11(surface) => surface.alive(),
        }
    }
}

impl WaylandFocus for PointerFocusTarget {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            Self::Wayland(surface) => Some(Cow::Borrowed(surface)),
            Self::X11(surface) => surface.wl_surface().map(Cow::Owned),
        }
    }
}

impl PointerTarget<State> for PointerFocusTarget {
    fn enter(&self, seat: &Seat<State>, data: &mut State, event: &MotionEvent) {
        self.inner().enter(seat, data, event)
    }
    fn motion(&self, seat: &Seat<State>, data: &mut State, event: &MotionEvent) {
        self.inner().motion(seat, data, event)
    }
    fn relative_motion(&self, seat: &Seat<State>, data: &mut State, event: &RelativeMotionEvent) {
        self.inner().relative_motion(seat, data, event)
    }
    fn button(&self, seat: &Seat<State>, data: &mut State, event: &ButtonEvent) {
        self.inner().button(seat, data, event)
    }
    fn axis(&self, seat: &Seat<State>, data: &mut State, frame: AxisFrame) {
        self.inner().axis(seat, data, frame)
    }
    fn frame(&self, seat: &Seat<State>, data: &mut State) {
        self.inner().frame(seat, data)
    }
    fn leave(&self, seat: &Seat<State>, data: &mut State, serial: Serial, time: InputTime) {
        self.inner().leave(seat, data, serial, time)
    }
    fn gesture_swipe_begin(&self, seat: &Seat<State>, data: &mut State, event: &GestureSwipeBeginEvent) {
        self.inner().gesture_swipe_begin(seat, data, event)
    }
    fn gesture_swipe_update(&self, seat: &Seat<State>, data: &mut State, event: &GestureSwipeUpdateEvent) {
        self.inner().gesture_swipe_update(seat, data, event)
    }
    fn gesture_swipe_end(&self, seat: &Seat<State>, data: &mut State, event: &GestureSwipeEndEvent) {
        self.inner().gesture_swipe_end(seat, data, event)
    }
    fn gesture_pinch_begin(&self, seat: &Seat<State>, data: &mut State, event: &GesturePinchBeginEvent) {
        self.inner().gesture_pinch_begin(seat, data, event)
    }
    fn gesture_pinch_update(&self, seat: &Seat<State>, data: &mut State, event: &GesturePinchUpdateEvent) {
        self.inner().gesture_pinch_update(seat, data, event)
    }
    fn gesture_pinch_end(&self, seat: &Seat<State>, data: &mut State, event: &GesturePinchEndEvent) {
        self.inner().gesture_pinch_end(seat, data, event)
    }
    fn gesture_hold_begin(&self, seat: &Seat<State>, data: &mut State, event: &GestureHoldBeginEvent) {
        self.inner().gesture_hold_begin(seat, data, event)
    }
    fn gesture_hold_end(&self, seat: &Seat<State>, data: &mut State, event: &GestureHoldEndEvent) {
        self.inner().gesture_hold_end(seat, data, event)
    }
}

/// A drag's source as the offer to an X11 window sees it, which never tells it of the drop.
/// Smithay's XDND code tells the source of the drop when it sends XdndDrop, and the drag's grab
/// does so again for every accepted drop, so a Wayland source would hear
/// `wl_data_source.dnd_drop_performed` twice, and GTK 3 frees its drag at each.
pub struct SourceOfOneDrop<S>(Arc<S>);

impl<S: Source> IsAlive for SourceOfOneDrop<S> {
    fn alive(&self) -> bool {
        self.0.alive()
    }
}

impl<S: Source> Source for SourceOfOneDrop<S> {
    fn is_client_local(&self, target: &dyn Any) -> bool {
        self.0.is_client_local(target)
    }
    fn metadata(&self) -> Option<SourceMetadata> {
        self.0.metadata()
    }
    fn accepted(&self, mime_type: Option<String>) {
        self.0.accepted(mime_type)
    }
    fn choose_action(&self, action: DndAction) {
        self.0.choose_action(action)
    }
    fn send(&self, mime_type: &str, fd: OwnedFd) {
        self.0.send(mime_type, fd)
    }
    fn drop_performed(&self) {}
    fn cancel(&self) {
        self.0.cancel()
    }
    fn finished(&self) {
        self.0.finished()
    }
}

/// What a drag keeps of an offer made to a Wayland surface or to an X11 window.
pub enum PointerOfferData<S: Source> {
    Wayland(WlOfferData<S>),
    X11(XwmOfferData<SourceOfOneDrop<S>>),
}

impl<S: Source> OfferData for PointerOfferData<S> {
    fn disable(&self) {
        match self {
            Self::Wayland(offer) => offer.disable(),
            Self::X11(offer) => offer.disable(),
        }
    }

    fn drop(&self) {
        match self {
            Self::Wayland(offer) => offer.drop(),
            Self::X11(offer) => offer.drop(),
        }
    }

    fn validated(&self) -> bool {
        match self {
            Self::Wayland(offer) => offer.validated(),
            Self::X11(offer) => offer.validated(),
        }
    }
}

impl DndFocus<State> for PointerFocusTarget {
    type OfferData<S>
        = PointerOfferData<S>
    where
        S: Source;

    /// Nothing is offered while the session is locked: the drag's data does not leave for an app
    /// on the lock screen's behalf, nor the lock screen's.
    fn enter<S: Source>(
        &self,
        data: &mut State,
        dh: &DisplayHandle,
        source: Arc<S>,
        seat: &Seat<State>,
        location: Point<f64, Logical>,
        serial: &Serial,
    ) -> Option<PointerOfferData<S>> {
        if data.is_locked() {
            return None;
        }
        match self {
            Self::Wayland(surface) => DndFocus::enter(surface, data, dh, source, seat, location, serial)
                .map(PointerOfferData::Wayland),
            Self::X11(surface) => {
                let source = Arc::new(SourceOfOneDrop(source));
                DndFocus::enter(surface, data, dh, source, seat, location, serial).map(PointerOfferData::X11)
            }
        }
    }

    fn motion<S: Source>(
        &self,
        data: &mut State,
        offer: Option<&mut PointerOfferData<S>>,
        seat: &Seat<State>,
        location: Point<f64, Logical>,
        time: InputTime,
    ) {
        match (self, offer) {
            (Self::Wayland(surface), None) => {
                DndFocus::motion::<S>(surface, data, None, seat, location, time)
            }
            (Self::Wayland(surface), Some(PointerOfferData::Wayland(offer))) => {
                DndFocus::motion(surface, data, Some(offer), seat, location, time)
            }
            (Self::X11(surface), None) => {
                DndFocus::motion::<SourceOfOneDrop<S>>(surface, data, None, seat, location, time)
            }
            (Self::X11(surface), Some(PointerOfferData::X11(offer))) => {
                DndFocus::motion(surface, data, Some(offer), seat, location, time)
            }
            _ => {}
        }
    }

    fn leave<S: Source>(
        &self,
        data: &mut State,
        offer: Option<&mut PointerOfferData<S>>,
        seat: &Seat<State>,
    ) {
        match (self, offer) {
            (Self::Wayland(surface), None) => DndFocus::leave::<S>(surface, data, None, seat),
            (Self::Wayland(surface), Some(PointerOfferData::Wayland(offer))) => {
                DndFocus::leave(surface, data, Some(offer), seat)
            }
            (Self::X11(surface), None) => DndFocus::leave::<SourceOfOneDrop<S>>(surface, data, None, seat),
            (Self::X11(surface), Some(PointerOfferData::X11(offer))) => {
                DndFocus::leave(surface, data, Some(offer), seat)
            }
            _ => {}
        }
    }

    fn drop<S: Source>(&self, data: &mut State, offer: Option<&mut PointerOfferData<S>>, seat: &Seat<State>) {
        match (self, offer) {
            (Self::Wayland(surface), None) => DndFocus::drop::<S>(surface, data, None, seat),
            (Self::Wayland(surface), Some(PointerOfferData::Wayland(offer))) => {
                DndFocus::drop(surface, data, Some(offer), seat)
            }
            (Self::X11(surface), None) => DndFocus::drop::<SourceOfOneDrop<S>>(surface, data, None, seat),
            // a drop the app did not accept is a leave, as XDND says: Smithay sends the drop
            // all the same, and the app would read the data of a drag already cancelled
            (Self::X11(_), Some(PointerOfferData::X11(offer))) if !offer.validated() => {}
            (Self::X11(surface), Some(PointerOfferData::X11(offer))) => {
                DndFocus::drop(surface, data, Some(offer), seat)
            }
            _ => {}
        }
    }
}

impl State {
    /// What the pointer is over at `pos`: [`surface_under`](Self::surface_under) with an X11
    /// window's surface as that window.
    pub fn pointer_focus_under(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(PointerFocusTarget, Point<f64, Logical>)> {
        let (surface, location) = self.surface_under(pos)?;
        Some((self.pointer_focus_of(surface), location))
    }

    /// `surface` as the pointer's target: its X11 window if it is an X11 window's.
    pub fn pointer_focus_of(&self, surface: WlSurface) -> PointerFocusTarget {
        let x11 = self.space.elements().find_map(|window| {
            let x11 = window.x11_surface()?;
            (x11.wl_surface().as_ref() == Some(&surface)).then(|| x11.clone())
        });
        x11.map_or(PointerFocusTarget::Wayland(surface), PointerFocusTarget::X11)
    }
}
