//! Explicit synchronisation (`linux-drm-syncobj-v1`), offered by the real session only.
//!
//! An app that draws with a GPU of its own tells Koema Comp, with each buffer, the timeline point
//! that is signalled when the drawing is done (the acquire point) and one for Koema Comp to signal
//! when it is done with the buffer (the release point). Smithay checks the protocol and signals
//! the release point when the last reference to the buffer goes away (a new buffer takes its
//! place, the surface is destroyed); the wait on the acquire point is Koema Comp's:
//!
//! - a pre-commit hook on every surface finds the commit's acquire point and, if it has not been
//!   signalled yet, holds the commit back with a blocker and puts an `eventfd` of the point in the
//!   event loop: the loop never waits, the surface keeps showing its last buffer and the commits
//!   of other surfaces go on;
//! - when the point is signalled the blocker is released, the commit is applied and a redraw is
//!   asked for;
//! - a surface destroyed with a commit still held signals that commit's release point and takes
//!   the `eventfd` out of the loop (Smithay drops such a commit with its release point unsignalled).
//!
//! Anything that goes wrong waiting lets the commit through: a frame drawn too early is a
//! flicker, a commit held for good is a frozen app.
//!
//! The timeline points Smithay hands over exist only with a card, so the logic works on the
//! small [`SyncPoint`] and the tests give it points of their own (`tests/explicit_sync.rs`).

use std::{
    io,
    os::fd::OwnedFd,
    sync::{Arc, Mutex},
};

use gettextrs::gettext;
use smithay::{
    backend::{drm::DrmDeviceFd, renderer::sync::Fence},
    reexports::{
        calloop::{Interest, Mode, PostAction, RegistrationToken, generic::Generic},
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    wayland::{
        compositor::{
            Barrier, CompositorHandler, add_blocker, add_destruction_hook, add_pre_commit_hook, with_states,
        },
        drm_syncobj::{
            DrmSyncPoint, DrmSyncobjCachedState, DrmSyncobjHandler, DrmSyncobjState, supports_syncobj_eventfd,
        },
    },
};

use crate::{State, failed};

/// A point on a synchronisation timeline, as much of it as Koema Comp uses.
pub trait SyncPoint: Clone + Send + Sync + 'static {
    /// Whether the point was signalled already.
    fn is_signaled(&self) -> bool;
    /// An `eventfd` that becomes readable when the point is signalled (also if it is not on
    /// its timeline yet).
    fn eventfd(&self) -> io::Result<Arc<OwnedFd>>;
    /// Signals the point.
    fn signal(&self) -> io::Result<()>;
}

impl SyncPoint for DrmSyncPoint {
    fn is_signaled(&self) -> bool {
        Fence::is_signaled(self)
    }

    fn eventfd(&self) -> io::Result<Arc<OwnedFd>> {
        DrmSyncPoint::eventfd(self)
    }

    fn signal(&self) -> io::Result<()> {
        DrmSyncPoint::signal(self)
    }
}

/// What Koema Comp keeps of the explicit synchronisation, in [`State`].
#[derive(Default)]
pub(crate) struct ExplicitSync {
    /// The global. `None` in the window mode and on a card that cannot wait on a point.
    global: Option<DrmSyncobjState>,
    /// A failure was told: once a session, not once a frame.
    told: bool,
}

/// A commit held back, on the surface that made it.
struct Held<P> {
    /// Released when the commit's acquire point is signalled.
    barrier: Barrier,
    /// The point's `eventfd` in the event loop.
    source: RegistrationToken,
    /// The commit's release point, to be signalled if the surface goes away before the commit
    /// is applied.
    release: Option<P>,
}

/// The commits of a surface held back, in the surface's data.
struct HeldCommits<P>(Mutex<Vec<Held<P>>>);

impl<P> Default for HeldCommits<P> {
    fn default() -> Self {
        Self(Mutex::new(Vec::new()))
    }
}

impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.explicit_sync.global.as_mut()
    }
}

impl State {
    /// Offers apps `linux-drm-syncobj-v1`, as the real session does once it has the card,
    /// when `device` can wait on a timeline point with an `eventfd`: false when it cannot, and
    /// nothing is offered.
    pub fn create_syncobj_global(&mut self, device: DrmDeviceFd) -> bool {
        if !supports_syncobj_eventfd(&device) {
            return false;
        }
        self.offer_syncobj(device);
        true
    }

    /// What [`create_syncobj_global`](Self::create_syncobj_global) does for a device that can,
    /// which the tests call with one that cannot do anything.
    pub fn offer_syncobj(&mut self, device: DrmDeviceFd) {
        self.explicit_sync.global = Some(DrmSyncobjState::new::<Self>(&self.display_handle, device));
    }

    /// Whether apps are offered explicit synchronisation.
    pub fn explicit_sync_offered(&self) -> bool {
        self.explicit_sync.global.is_some()
    }

    /// Holds the commit being made on `surface` until `acquire` is signalled, if it is not yet;
    /// `release` is the commit's release point. Without an event loop, or if the point cannot be
    /// waited for, the commit is not held.
    fn wait_for_acquire<P: SyncPoint>(&mut self, surface: &WlSurface, acquire: &P, release: Option<&P>) {
        if acquire.is_signaled() {
            return;
        }
        let Some(handle) = self.loop_handle.clone() else {
            return;
        };
        let fd = match acquire.eventfd() {
            Ok(fd) => fd,
            Err(err) => return self.explicit_sync_failed(err),
        };
        let barrier = Barrier::new(false);
        let (fired, weak) = (barrier.clone(), surface.downgrade());
        let source = handle.insert_source(
            Generic::new(fd, Interest::READ, Mode::Level),
            move |_, _, state| {
                fired.signal();
                if let Ok(surface) = weak.upgrade() {
                    with_states(&surface, |states| {
                        if let Some(held) = states.data_map.get::<HeldCommits<P>>() {
                            held.0.lock().unwrap().retain(|held| held.barrier != fired);
                        }
                    });
                    if let Some(client) = surface.client() {
                        let display = state.display_handle.clone();
                        state
                            .client_compositor_state(&client)
                            .blocker_cleared(state, &display);
                    }
                }
                // what was held shows now, though no client may be talking (`dispatch_clients` is
                // what asks for it when a client is)
                state.redraw_queued = true;
                Ok(PostAction::Remove)
            },
        );
        let source = match source {
            Ok(source) => source,
            Err(err) => return self.explicit_sync_failed(err.error),
        };
        with_states(surface, |states| {
            states
                .data_map
                .insert_if_missing_threadsafe(HeldCommits::<P>::default);
            let held = states.data_map.get::<HeldCommits<P>>().unwrap();
            held.0.lock().unwrap().push(Held {
                barrier: barrier.clone(),
                source,
                release: release.cloned(),
            });
        });
        add_blocker(surface, barrier);
    }

    /// `surface` is going away: the commits still held on it will never be applied, so their
    /// release points are signalled and their `eventfd`s leave the loop.
    fn release_held<P: SyncPoint>(&mut self, surface: &WlSurface) {
        let held = with_states(surface, |states| {
            states
                .data_map
                .get::<HeldCommits<P>>()
                .map(|held| std::mem::take(&mut *held.0.lock().unwrap()))
        });
        for held in held.into_iter().flatten() {
            if let Some(handle) = &self.loop_handle {
                handle.remove(held.source);
            }
            if let Some(Err(err)) = held.release.map(|point| point.signal()) {
                self.explicit_sync_failed(err);
            }
        }
    }

    /// Tells, once a session, that a point could not be waited for or signalled.
    fn explicit_sync_failed(&mut self, err: impl std::fmt::Display) {
        if !std::mem::replace(&mut self.explicit_sync.told, true) {
            eprintln!(
                "{}",
                failed(
                    gettext(
                        "Koema Comp: a sincronia explícita com um aplicativo falhou ({error}); o Koema Comp segue sem ela nesse caso, e só diz isto uma vez"
                    ),
                    err
                )
            );
        }
    }
}

/// Makes `surface` hold back its commits that carry an acquire point not signalled yet and
/// signal the release points of those it is destroyed with. `points` gives the acquire point
/// and the release point of the commit being made on the surface, if it has them.
pub fn watch_surface<P: SyncPoint>(
    surface: &WlSurface,
    points: impl Fn(&WlSurface) -> Option<(P, Option<P>)> + Send + Sync + 'static,
) {
    add_pre_commit_hook::<State, _>(surface, move |state, _, surface| {
        // not inside `with_states`: the blocker is added to the commit being made
        if let Some((acquire, release)) = points(surface) {
            state.wait_for_acquire(surface, &acquire, release.as_ref());
        }
    });
    add_destruction_hook::<State, _>(surface, |state, surface| state.release_held::<P>(surface));
}

/// The points a client set for the commit being made on `surface`.
fn pending_points(surface: &WlSurface) -> Option<(DrmSyncPoint, Option<DrmSyncPoint>)> {
    with_states(surface, |states| {
        let mut cached = states.cached_state.get::<DrmSyncobjCachedState>();
        let pending = cached.pending();
        pending
            .acquire_point
            .clone()
            .map(|acquire| (acquire, pending.release_point.clone()))
    })
}

/// A new surface of a client: watched, when apps are offered explicit synchronisation.
pub(crate) fn surface_created(state: &State, surface: &WlSurface) {
    if state.explicit_sync_offered() {
        watch_surface(surface, pending_points);
    }
}
