//! `zwp_pointer_constraints_v1` (lock and confine) and `zwp_relative_pointer_manager_v1`.
//!
//! A constraint is active only while its surface has the pointer focus and is the window with the
//! keyboard focus, with the session not locked and no screenshot area being chosen. It is
//! settled by [`State::sync_pointer_constraint`], called wherever the pointer or a focus changes,
//! so a window that lost the focus, closed, went to another Área de Trabalho or was covered by
//! the lock screen never keeps the pointer.

use smithay::{
    backend::input::InputTime,
    desktop::utils::bbox_from_surface_tree,
    input::pointer::{PointerHandle, RelativeMotionEvent},
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point},
    wayland::{
        pointer_constraints::{
            ConstraintRemove, PointerConstraint, PointerConstraintsHandler, with_pointer_constraint,
        },
        seat::WaylandFocus,
    },
};

use crate::state::State;

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<Self>) {
        self.sync_pointer_constraint();
    }

    fn remove_constraint(
        &mut self,
        surface: &WlSurface,
        _pointer: &PointerHandle<Self>,
        constraint: ConstraintRemove,
    ) {
        if self.constrained.as_ref() != Some(surface) {
            return;
        }
        self.constrained = None;
        // the pointer left the surface: smithay has deactivated the constraint already, from
        // inside the pointer's own lock, which nothing here may take
        if let ConstraintRemove::Destroyed(destroyed) = constraint {
            // the client destroyed it: a lock that was active leaves the pointer at the hint
            if let PointerConstraint::Locked(locked) = destroyed {
                if let Some(hint) = locked.cursor_position_hint() {
                    self.pointer_to_hint(surface, hint);
                }
            }
            self.sync_pointer_constraint();
        }
    }
}

impl State {
    /// The surface whose constraint is to be active now, if any.
    fn pointer_constraint_wanted(&self) -> Option<WlSurface> {
        let pointer = self.seat.get_pointer()?;
        let surface = pointer.current_focus()?.surface().filter(Resource::is_alive)?;
        let window = self.focused_window()?;
        if self.is_locked() || self.choosing_area() || window.wl_surface().as_deref() != Some(&surface) {
            return None;
        }
        let origin = self.surface_origin(&surface)?;
        let here = (pointer.current_location() - origin).to_i32_round();
        // a constraint with a region holds only once the pointer is in it
        with_pointer_constraint(&surface, &pointer, |c| {
            c.filter(|c| c.region().is_none_or(|region| region.contains(here)))
                .map(|_| surface.clone())
        })
    }

    /// Where `surface`, which has the pointer, begins in the space.
    fn surface_origin(&self, surface: &WlSurface) -> Option<Point<f64, Logical>> {
        let (under, origin) = self.surface_under(self.pointer_location())?;
        (&under == surface).then_some(origin)
    }

    /// Activates the constraint of the surface that should have it and deactivates the one that
    /// should not. A persistent constraint comes back when it should again.
    pub(crate) fn sync_pointer_constraint(&mut self) {
        let wanted = self.pointer_constraint_wanted();
        let pointer = self.seat.get_pointer().unwrap();
        // the same surface may have lost the pointer and got it back in between, which
        // deactivated its constraint on its own: activating twice sends nothing
        if wanted == self.constrained {
            if let Some(surface) = &wanted {
                with_pointer_constraint(surface, &pointer, |c| c.map(|c| c.activate()));
            }
            return;
        }
        if let Some(old) = self.constrained.take().filter(Resource::is_alive) {
            let origin = self.surface_origin(&old);
            let hint = with_pointer_constraint(&old, &pointer, |c| {
                let c = c?;
                let hint = match &*c {
                    PointerConstraint::Locked(locked) => locked.cursor_position_hint(),
                    PointerConstraint::Confined(_) => None,
                };
                c.deactivate();
                hint
            });
            if let (Some(hint), Some(_)) = (hint, origin) {
                self.pointer_to_hint(&old, hint);
            }
        }
        if let Some(new) = wanted.filter(Resource::is_alive) {
            with_pointer_constraint(&new, &pointer, |c| c.map(|c| c.activate()));
            self.constrained = Some(new);
        }
    }

    /// After an unlock, the pointer goes to `hint`, a point of `surface`, if it is inside it.
    fn pointer_to_hint(&mut self, surface: &WlSurface, hint: Point<f64, Logical>) {
        let Some(origin) = self.surface_origin(surface) else {
            return;
        };
        if bbox_from_surface_tree(surface, (0, 0)).to_f64().contains(hint) {
            self.pointer_motion(origin + hint, InputTime::now());
        }
    }

    /// A motion by hand of `delta` (`delta_unaccel`, as libinput gives it before acceleration),
    /// which would take the pointer to `wanted`: tells the app with the pointer, locked or not,
    /// and returns where the pointer is to go, `None` if it stays.
    pub(crate) fn constrain_motion(
        &mut self,
        wanted: Point<f64, Logical>,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        time: InputTime,
    ) -> Option<Point<f64, Logical>> {
        // a grab that began since (a window's move) has taken the pointer from the app
        self.sync_pointer_constraint();
        let pointer = self.seat.get_pointer().unwrap();
        let here = pointer.current_location();
        // no app has the pointer under a lock screen, a screenshot's choice or a window's drag
        let focus = (self.pointer_focus_under(here))
            .filter(|(under, _)| pointer.current_focus().as_ref() == Some(under));
        let event = RelativeMotionEvent {
            delta,
            delta_unaccel,
            time,
        };
        pointer.relative_motion(self, focus, &event);
        let Some(surface) = self.constrained.clone() else {
            return Some(wanted);
        };
        let held = with_pointer_constraint(&surface, &pointer, |c| {
            c.map(|c| (matches!(&*c, PointerConstraint::Locked(_)), c.region().cloned()))
        });
        let (Some((locked, region)), Some(origin)) = (held, self.surface_origin(&surface)) else {
            return Some(wanted);
        };
        let to = if locked {
            None
        } else {
            let bbox = bbox_from_surface_tree(&surface, (0, 0));
            let inside = |p: Point<f64, Logical>| {
                let p = (p - origin).to_i32_round();
                bbox.contains(p) && region.as_ref().is_none_or(|region| region.contains(p))
            };
            // the way along an edge goes on
            [wanted, (wanted.x, here.y).into(), (here.x, wanted.y).into()]
                .into_iter()
                .find(|&p| inside(p))
        };
        if to.is_none() {
            pointer.frame(self);
        }
        to
    }

    /// The pointer moved by `delta` (`delta_unaccel` before acceleration), as a mouse reports it.
    pub fn pointer_motion_by(
        &mut self,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        time: InputTime,
    ) {
        let wanted = self.pointer_location() + delta;
        if let Some(to) = self.constrain_motion(wanted, delta, delta_unaccel, time) {
            self.pointer_moved_by_user(to, time);
        }
    }

    /// The host moved its pointer to `pos` in the window mode, which gives places, not
    /// motions: the relative motion is the difference from the last place. A lock holds the
    /// cursor here; the host's own pointer is not held, so it stops giving motion at the edge
    /// of the window.
    pub fn pointer_motion_to(&mut self, pos: Point<f64, Logical>, time: InputTime) {
        let delta = self
            .host_pointer
            .replace(pos)
            .map_or_else(Point::default, |last| pos - last);
        if let Some(to) = self.constrain_motion(pos, delta, delta, time) {
            self.pointer_moved_by_user(to, time);
        }
    }
}
