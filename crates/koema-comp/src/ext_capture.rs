//! Screen capture the way the stock `xdg-desktop-portal-wlr` prefers it
//! (`ext_image_copy_capture_v1` on `ext_output_image_capture_source_manager_v1`).
//! Offered to the same client as [`crate::screencopy`] (`ClientState::may_capture`), and to
//! no one else. Whole monitors only: no window source, and a cursor session is refused (the
//! portal asks for `paint_cursors` instead).
//!
//! The portal's `wlr_screencopy` path needs `linux-dmabuf` (it crashes with version 3 and no
//! render node) and never asks for a second frame; this one needs no dmabuf and asks again at
//! every `ready`. So: memory buffers only, no dmabuf event.
//!
//! The picture is as the user sees the monitor (upright, `Transform::Normal` told on every
//! frame), unlike `zwlr_screencopy`'s: the portal hands the transform to PipeWire as metadata
//! that players may ignore, and an upright picture is right either way.
//!
//! A frame asked for waits until its monitor is redrawn for its own reasons and the picture
//! the session would get has changed (its own damage tracker says so: the pointer counts only
//! if the session paints it): a screen at rest costs a redraw check, no drawing and no read,
//! and the portal, which asks again only after a `ready` and has no timeout on a frame, just
//! waits. The first frame of a session and the first after the size or scale changed are taken
//! at the check their request brings, changed or not. With the session locked a frame is neither taken nor failed (the portal ends the
//! share at `failed` for most reasons): it waits for the unlock.
//! The sign of [`State::tell_sharing`] is on while a frame waits or one was given lately.

use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::{
    backend::renderer::damage::OutputDamageTracker,
    output::{Output, WeakOutput},
    reexports::wayland_server::{Client, DisplayHandle},
    utils::{Physical, Rectangle, Size, Transform},
    wayland::{
        image_capture_source::{
            ImageCaptureSource, ImageCaptureSourceHandler, OutputCaptureSourceHandler,
            OutputCaptureSourceState,
        },
        image_copy_capture::{
            BufferConstraints, CaptureFailureReason, Frame, FrameRef, ImageCopyCaptureHandler,
            ImageCopyCaptureState, Session, SessionRef,
        },
    },
};

use crate::{
    State,
    render::{OutputElement, read_output, upright_size},
    screencopy::write_rows,
    state::ClientState,
};

/// What the portal is told it may use: the one format `zwlr_screencopy` offers.
const FORMAT: wl_shm::Format = wl_shm::Format::Xrgb8888;

/// A frame asked for and not yet taken.
struct Pending {
    session: SessionRef,
    output: Output,
    frame: Frame,
}

/// The size and scale a picture has.
type Key = (Size<i32, Physical>, f64);

/// A session, and what its next frame is compared with.
struct Own {
    session: Session,
    /// Sees what the frames given showed; its key is the size and scale it was made for.
    tracker: Option<(OutputDamageTracker, Key)>,
}

/// The `ext-*` capture globals and what their clients asked for.
pub(crate) struct ExtCapture {
    copy: ImageCopyCaptureState,
    // kept for its global
    _sources: OutputCaptureSourceState,
    /// Owned: dropping one tells its client the session is over.
    sessions: Vec<Own>,
    pending: Vec<Pending>,
}

/// The size and scale a picture of `output` has.
fn key_of(output: &Output) -> Key {
    (upright_size(output), output.current_scale().fractional_scale())
}

impl ExtCapture {
    /// Whether the next frame of `session` has nothing the last one given did not show; the
    /// first, and the first after the key changed, always has.
    fn changed(&mut self, session: &SessionRef, output: &Output, drawn: &[OutputElement]) -> bool {
        let Some(own) = self.sessions.iter_mut().find(|own| own.session == *session) else {
            return true;
        };
        let key = key_of(output);
        let fresh = own.tracker.as_ref().is_none_or(|(_, kept)| *kept != key);
        if fresh {
            own.tracker = Some((OutputDamageTracker::new(key.0, key.1, Transform::Normal), key));
        }
        let Some((tracker, _)) = &mut own.tracker else {
            return true;
        };
        // always called, so that what a frame is compared with is the last one looked at
        let damaged = tracker
            .damage_output(1, drawn)
            .is_ok_and(|(damage, _)| damage.is_some());
        fresh || damaged
    }
}

fn may_capture(client: &Client) -> bool {
    client
        .get_data::<ClientState>()
        .is_some_and(|data| data.may_capture)
}

impl ExtCapture {
    pub(crate) fn new(dh: &DisplayHandle) -> Self {
        Self {
            copy: ImageCopyCaptureState::new_with_filter::<State, _>(dh, may_capture),
            _sources: OutputCaptureSourceState::new_with_filter::<State, _>(dh, may_capture),
            sessions: Vec::new(),
            pending: Vec::new(),
        }
    }
}

fn output_of(source: &ImageCaptureSource) -> Option<Output> {
    source.user_data().get::<WeakOutput>()?.upgrade()
}

/// What a frame of `output` must be: the user's view of it, in memory.
fn constraints_of(output: &Output) -> BufferConstraints {
    let size = upright_size(output);
    BufferConstraints {
        size: Size::from((size.w, size.h)),
        shm: vec![FORMAT],
        dma: None,
    }
}

impl ImageCaptureSourceHandler for State {}

impl OutputCaptureSourceHandler for State {
    fn output_capture_source_state(&mut self) -> &mut OutputCaptureSourceState {
        &mut self.ext_capture._sources
    }

    fn output_source_created(&mut self, source: ImageCaptureSource, output: &Output) {
        source.user_data().insert_if_missing(|| output.downgrade());
    }
}

impl ImageCopyCaptureHandler for State {
    fn image_copy_capture_state(&mut self) -> &mut ImageCopyCaptureState {
        &mut self.ext_capture.copy
    }

    fn capture_constraints(&mut self, source: &ImageCaptureSource) -> Option<BufferConstraints> {
        let output = output_of(source)?;
        let shown = self.space.outputs().any(|o| *o == output);
        (shown && output.current_mode().is_some()).then(|| constraints_of(&output))
    }

    fn new_session(&mut self, session: Session) {
        self.ext_capture.sessions.push(Own {
            session,
            tracker: None,
        });
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        let Some(output) = output_of(&session.source()) else {
            return frame.fail(CaptureFailureReason::Stopped);
        };
        // no redraw is queued here: the dispatch of the request queued a check, and the session's
        // tracker says whether the frame has anything new (the first always has)
        self.ext_capture.pending.push(Pending {
            session: session.clone(),
            output,
            frame,
        });
    }

    fn frame_aborted(&mut self, frame: FrameRef) {
        self.ext_capture.pending.retain(|pending| pending.frame != frame);
    }

    fn session_destroyed(&mut self, session: SessionRef) {
        self.ext_capture.sessions.retain(|own| own.session != session);
        self.ext_capture
            .pending
            .retain(|pending| pending.session != session);
        self.ext_capture.copy.cleanup();
    }
}

impl State {
    /// The monitor went away: its sessions are stopped, which ends the share of it.
    pub(crate) fn stop_ext_sessions(&mut self, output: &Output) {
        let ext = &mut self.ext_capture;
        // sessions first: they fail their frame as `stopped`
        ext.sessions
            .retain(|own| output_of(&own.session.source()).is_some_and(|o| o != *output));
        ext.pending.retain(|pending| pending.output != *output);
        ext.copy.cleanup();
    }

    /// Whether a frame waits to be taken (not while locked: it waits for the unlock).
    pub(crate) fn ext_frame_waits(&self) -> bool {
        !self.is_locked() && !self.ext_capture.pending.is_empty()
    }

    /// Whether a screen sharing session is open on `output`, a frame waiting or not.
    pub(crate) fn ext_session_open_on(&self, output: &Output) -> bool {
        self.ext_capture
            .sessions
            .iter()
            .any(|own| output_of(&own.session.source()).is_some_and(|o| o == *output))
    }

    /// Whether a frame of `output` waits to be taken (not while locked: it waits for the unlock).
    pub(crate) fn ext_capture_asked(&self, output: &Output) -> bool {
        !self.is_locked()
            && self
                .ext_capture
                .pending
                .iter()
                .any(|pending| pending.output == *output)
    }
}

/// Takes the frames asked of `output`, of what `elements` draw on it, as
/// [`crate::screencopy::serve`] does.
pub(crate) fn serve(
    state: &mut State,
    renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
    elements: &[OutputElement],
    pointer_elements: usize,
    output: &Output,
) {
    // never of a locked session
    if state.is_locked() {
        return;
    }
    let (asked, others) = std::mem::take(&mut state.ext_capture.pending)
        .into_iter()
        .partition(|pending: &Pending| pending.output == *output);
    state.ext_capture.pending = others;
    for pending in asked {
        // the monitor changed since the portal was told: tell it again, and this frame fails
        let now = constraints_of(output);
        let size = now.size;
        if pending
            .session
            .current_constraints()
            .is_none_or(|old| old.size != size)
        {
            pending.session.update_constraints(now);
            pending.frame.fail(CaptureFailureReason::BufferConstraints);
            continue;
        }
        let drawn = &elements[if pending.session.draw_cursor() {
            0
        } else {
            pointer_elements
        }..];
        if !state.ext_capture.changed(&pending.session, output, drawn) {
            state.ext_capture.pending.push(pending);
            continue;
        }
        let Pending { frame, .. } = pending;
        let taken = read_output(renderer, drawn, output, Transform::Normal)
            .and_then(|(size, rgba)| write_rows(&frame.buffer(), (size.w, size.h), &rgba));
        match taken {
            Ok(()) => {
                state.last_capture = Some(std::time::Instant::now());
                frame.success(
                    Transform::Normal,
                    vec![Rectangle::from_size(size)],
                    crate::animation::monotonic_now(),
                );
            }
            Err(err) => {
                eprintln!("Koema Comp: ext_image_copy_capture: {err}");
                frame.fail(CaptureFailureReason::Unknown);
            }
        }
    }
}
