//! Screen capture the way the stock `xdg-desktop-portal-wlr` prefers it
//! (`ext_image_copy_capture_v1` on `ext_output_image_capture_source_manager_v1`).
//! Offered to the same client as [`crate::screencopy`] (`ClientState::may_capture`), and to
//! no one else. A source is a whole monitor or one window; a cursor session is refused (the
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
//!
//! A window is shared at its own size: with its Moldura, with square corners (a video has no
//! transparency) and no shadow, and the pointer when the session asked for it and it is over
//! the window and nothing covers it, drawn from its own buffers, apart from any monitor, so
//! what covers it, what is outside the monitor and where it is (minimised, another Área de Trabalho) change nothing; a minimised
//! window gives its last picture. Its frames are taken wherever a redraw check runs, whichever
//! monitor it is of. The list the portal reads (`ext_foreign_toplevel_list_v1`) is the windows the
//! Barra de Tarefas has, less the chooser.
//!
//! Each session has a pace, 30 or 60 frames a second ([`State::set_share_rate`], told by the
//! chooser of the portal, which only the Painel may do): a frame asked for before its time waits,
//! and a timer queues the redraw check that takes it.

use std::time::{Duration, Instant};

use smithay::reexports::wayland_server::{Resource, protocol::wl_shm};
use smithay::{
    backend::renderer::{damage::OutputDamageTracker, gles::GlesRenderer},
    output::{Output, WeakOutput},
    reexports::calloop::timer::{TimeoutAction, Timer},
    reexports::wayland_server::{Client, DisplayHandle},
    utils::{Buffer, Logical, Physical, Point, Rectangle, Size, Transform},
    wayland::{
        foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState},
        image_capture_source::{
            ImageCaptureSource, ImageCaptureSourceHandler, OutputCaptureSourceHandler,
            OutputCaptureSourceState, ToplevelCaptureSourceHandler, ToplevelCaptureSourceState,
        },
        seat::WaylandFocus,
        image_copy_capture::{
            BufferConstraints, CaptureFailureReason, Frame, FrameRef, ImageCopyCaptureHandler,
            ImageCopyCaptureState, Session, SessionRef,
        },
    },
};

use crate::{
    State,
    recording::{FAST, SLOW},
    render::{OutputElement, read_output, upright_size, window_picture_size, window_scale},
    screencopy::write_rows,
    state::ClientState,
    window::WindowElement,
};

/// The app id of the window `koema-painel --escolher-tela` opens (the same text is in the
/// Painel): it is the window that asks the user what to share, so it is never on the list.
pub(crate) const CHOOSER_APP_ID: &str = "org.koema.EscolherTela";

/// What the portal is told it may use: the one format `zwlr_screencopy` offers.
const FORMAT: wl_shm::Format = wl_shm::Format::Xrgb8888;

/// What a session shows.
#[derive(Clone, PartialEq)]
enum Target {
    Output(Output),
    Window(WindowElement),
}

/// A frame asked for and not yet taken.
struct Pending {
    session: SessionRef,
    target: Target,
    frame: Frame,
}

/// The size and scale a picture has.
type Key = (Size<i32, Physical>, f64);

/// A session, and what its next frame is compared with.
struct Own {
    session: Session,
    /// Sees what the frames given showed; its key is the size and scale it was made for.
    tracker: Option<(OutputDamageTracker, Key)>,
    /// The frames a second it may be given, 30 or 60.
    fps: u32,
    /// When it was last given a frame.
    last: Option<Instant>,
}

/// How long a pace told by the chooser waits for the session it was told for.
const RATE_LIFE: Duration = Duration::from_secs(120);

/// A window at rest is given a frame at least this often: a program that started to read the
/// stream after the last frame was given would otherwise wait for one for ever (the portal asks
/// for the next only after a `ready`), and a window that never changes would never be seen.
const KEEPALIVE: Duration = Duration::from_secs(1);

/// The `ext-*` capture globals and what their clients asked for.
pub(crate) struct ExtCapture {
    copy: ImageCopyCaptureState,
    // kept for its global
    _sources: OutputCaptureSourceState,
    /// The list of windows the portal may read (`ext_foreign_toplevel_list_v1`).
    list: ForeignToplevelListState,
    // kept for its global
    window_sources: ToplevelCaptureSourceState,
    /// The windows the list has, each with its handle.
    listed: Vec<(WindowElement, ForeignToplevelHandle)>,
    /// Owned: dropping one tells its client the session is over.
    sessions: Vec<Own>,
    pending: Vec<Pending>,
    /// The pace the chooser told for the next session, and when.
    next_rate: Option<(u32, Instant)>,
    /// The earliest time a frame waiting for its pace is due, found by the last serving.
    due: Option<Instant>,
    /// When the timer that queues the next redraw check goes off, if one is set.
    armed: Option<Instant>,
}

/// The size and scale a picture of `output` has.
fn key_of(output: &Output) -> Key {
    (upright_size(output), output.current_scale().fractional_scale())
}

impl ExtCapture {
    /// Whether the next frame of `session` has nothing the last one given did not show; the
    /// first, and the first after the key changed, always has.
    fn changed(&mut self, session: &SessionRef, key: Key, drawn: &[OutputElement]) -> bool {
        let Some(own) = self.sessions.iter_mut().find(|own| own.session == *session) else {
            return true;
        };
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

    /// When `session` may be given its next frame, if that is not now.
    fn wait_for(&mut self, session: &SessionRef, now: Instant) -> Option<Instant> {
        let own = self.sessions.iter().find(|own| own.session == *session)?;
        let due = own.last? + Duration::from_secs(1) / own.fps;
        (due > now).then(|| {
            self.due = Some(self.due.map_or(due, |kept| kept.min(due)));
            due
        })
    }

    /// Whether `session` was last given a frame a [`KEEPALIVE`] ago or more; if not, a timer is
    /// set for the time it will be.
    fn stale(&mut self, session: &SessionRef, now: Instant) -> bool {
        let Some(last) = self
            .sessions
            .iter()
            .find(|own| own.session == *session)
            .and_then(|own| own.last)
        else {
            return false;
        };
        let due = last + KEEPALIVE;
        if due > now {
            self.due = Some(self.due.map_or(due, |kept| kept.min(due)));
        }
        due <= now
    }

    /// `session` was given a frame at `now`.
    fn given(&mut self, session: &SessionRef, now: Instant) {
        if let Some(own) = self.sessions.iter_mut().find(|own| own.session == *session) {
            own.last = Some(now);
        }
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
            list: ForeignToplevelListState::new_with_filter::<State>(dh, may_capture),
            window_sources: ToplevelCaptureSourceState::new_with_filter::<State, _>(dh, may_capture),
            listed: Vec::new(),
            sessions: Vec::new(),
            pending: Vec::new(),
            next_rate: None,
            due: None,
            armed: None,
        }
    }
}

/// What `source` shows; none if its monitor is gone or it was made of a window not on the list.
fn target_of(source: &ImageCaptureSource) -> Option<Target> {
    let data = source.user_data();
    match data.get::<WeakOutput>() {
        Some(output) => output.upgrade().map(Target::Output),
        None => data.get::<WindowElement>().cloned().map(Target::Window),
    }
}

fn output_of(source: &ImageCaptureSource) -> Option<Output> {
    match target_of(source)? {
        Target::Output(output) => Some(output),
        Target::Window(_) => None,
    }
}

/// What a frame of `output` must be: the user's view of it, in memory.
fn constraints_of(output: &Output) -> BufferConstraints {
    size_constraints(upright_size(output))
}

impl ImageCaptureSourceHandler for State {}

impl ForeignToplevelListHandler for State {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.ext_capture.list
    }
}

impl ToplevelCaptureSourceHandler for State {
    fn toplevel_capture_source_state(&mut self) -> &mut ToplevelCaptureSourceState {
        &mut self.ext_capture.window_sources
    }

    fn toplevel_source_created(&mut self, source: ImageCaptureSource, toplevel: ForeignToplevelHandle) {
        let listed = self.ext_capture.listed.iter();
        if let Some((window, _)) = listed.clone().find(|(_, handle)| handle.matches(&toplevel)) {
            source.user_data().insert_if_missing(|| window.clone());
        }
    }
}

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
        match target_of(source)? {
            Target::Output(output) => {
                let shown = self.space.outputs().any(|o| *o == output);
                (shown && output.current_mode().is_some()).then(|| constraints_of(&output))
            }
            Target::Window(window) => {
                let listed = self.ext_capture.listed.iter().any(|(w, _)| *w == window);
                let size = window_picture_size(self, &window)?;
                listed.then(|| size_constraints(size))
            }
        }
    }

    fn new_session(&mut self, session: Session) {
        let told = self.ext_capture.next_rate.take();
        let fps = told
            .filter(|(_, at)| at.elapsed() < RATE_LIFE)
            .map_or(SLOW, |(fps, _)| fps);
        self.ext_capture.sessions.push(Own {
            session,
            tracker: None,
            fps,
            last: None,
        });
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        let Some(target) = target_of(&session.source()) else {
            return frame.fail(CaptureFailureReason::Stopped);
        };
        // no redraw is queued here: the dispatch of the request queued a check, and the session's
        // tracker says whether the frame has anything new (the first always has)
        self.ext_capture.pending.push(Pending {
            session: session.clone(),
            target,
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

/// What a frame of `size` pixels must be: in memory.
fn size_constraints(size: Size<i32, Physical>) -> BufferConstraints {
    BufferConstraints {
        size: Size::from((size.w, size.h)),
        shm: vec![FORMAT],
        dma: None,
    }
}

/// Whether `window` is the one the portal's chooser opened: a window of the Painel with its
/// app id (a program posing as it is no Painel, and is listed).
fn is_chooser(window: &WindowElement) -> bool {
    window.class() == CHOOSER_APP_ID
        && window
            .wl_surface()
            .and_then(|surface| surface.client())
            .and_then(|client| client.get_data::<ClientState>().map(|data| data.may_inhibit_shortcuts))
            .unwrap_or(false)
}

impl State {
    /// Keeps the portal's list of windows as the windows are: new ones are announced, titles and
    /// app ids that changed are told, closed ones are told closed. The windows the user has, as
    /// the Barra de Tarefas has them (minimised and on hidden Áreas de Trabalho too), less the
    /// chooser; the layers (Barra, Ilha, Painéis, Avisos) are no windows and are not in it.
    pub(crate) fn refresh_ext_toplevels(&mut self) {
        let windows: Vec<WindowElement> = self
            .listed_windows()
            .into_iter()
            .map(|(window, _)| window)
            .filter(|window| !is_chooser(window))
            .collect();
        let ext = &mut self.ext_capture;
        let gone: Vec<WindowElement> = ext
            .listed
            .iter()
            .filter(|(window, _)| !windows.contains(window))
            .map(|(window, _)| window.clone())
            .collect();
        ext.listed.retain(|(window, handle)| {
            let stays = !gone.contains(window);
            if !stays {
                ext.list.remove_toplevel(handle);
            }
            stays
        });
        for window in windows {
            let (title, app_id) = (window.title(), window.class());
            match ext.listed.iter().find(|(listed, _)| *listed == window) {
                Some((_, handle)) => {
                    let mut changed = false;
                    if handle.title() != title {
                        handle.send_title(&title);
                        changed = true;
                    }
                    if handle.app_id() != app_id {
                        handle.send_app_id(&app_id);
                        changed = true;
                    }
                    if changed {
                        handle.send_done();
                    }
                }
                None => {
                    // told with everything, and `done`, to the lists bound
                    let handle = ext.list.new_toplevel::<State>(title, app_id);
                    ext.listed.push((window, handle));
                }
            }
        }
        // the share of a window that closed is over
        let closed = |target: Option<Target>| matches!(target, Some(Target::Window(w)) if gone.contains(&w));
        ext.sessions.retain(|own| !closed(target_of(&own.session.source())));
        ext.pending.retain(|pending| !closed(Some(pending.target.clone())));
        ext.copy.cleanup();
        ext.list.cleanup_closed_handles();
    }
}

impl State {
    /// The pace of the next session the portal opens: `fps` frames a second, 60 or else 30. The
    /// portal opens it as soon as its chooser is answered, and the chooser says what the user
    /// chose; nothing but the Painel may say it (see [`crate::query`]).
    pub(crate) fn set_share_rate(&mut self, fps: u32) {
        let fps = if fps == FAST { FAST } else { SLOW };
        self.ext_capture.next_rate = Some((fps, Instant::now()));
    }

    /// The monitor went away: its sessions are stopped, which ends the share of it.
    pub(crate) fn stop_ext_sessions(&mut self, output: &Output) {
        let ext = &mut self.ext_capture;
        let this = Some(Target::Output(output.clone()));
        // sessions first: they fail their frame as `stopped`
        ext.sessions.retain(|own| target_of(&own.session.source()) != this);
        ext.pending.retain(|pending| Some(&pending.target) != this.as_ref());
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
                .any(|pending| pending.target == Target::Output(output.clone()))
    }

    /// Sets the timer that queues the redraw check at which the frames that waited for their
    /// pace are due, unless one that goes off in time is set already.
    fn wake_for_pace(&mut self) {
        let ext = &mut self.ext_capture;
        let Some(due) = ext.due.take() else {
            return;
        };
        if ext.armed.is_some_and(|armed| armed > Instant::now() && armed <= due) {
            return;
        }
        let Some(handle) = &self.loop_handle else {
            return;
        };
        ext.armed = Some(due);
        let timer = handle.insert_source(Timer::from_deadline(due), |_, _, state| {
            state.ext_capture.armed = None;
            state.redraw_queued = true;
            TimeoutAction::Drop
        });
        if timer.is_err() {
            ext.armed = None;
        }
    }
}

/// Takes the frames asked of `output`, of what `elements` draw on it, as
/// [`crate::screencopy::serve`] does.
pub(crate) fn serve(
    state: &mut State,
    renderer: &mut GlesRenderer,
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
        .partition(|pending: &Pending| pending.target == Target::Output(output.clone()));
    state.ext_capture.pending = others;
    let now = Instant::now();
    for pending in asked {
        // the pace: not before its time
        if state.ext_capture.wait_for(&pending.session, now).is_some() {
            state.ext_capture.pending.push(pending);
            continue;
        }
        // the monitor changed since the portal was told: tell it again, and this frame fails
        let told = constraints_of(output);
        let size = told.size;
        if pending
            .session
            .current_constraints()
            .is_none_or(|old| old.size != size)
        {
            pending.session.update_constraints(told);
            pending.frame.fail(CaptureFailureReason::BufferConstraints);
            continue;
        }
        let drawn = &elements[if pending.session.draw_cursor() {
            0
        } else {
            pointer_elements
        }..];
        if !state.ext_capture.changed(&pending.session, key_of(output), drawn) {
            state.ext_capture.pending.push(pending);
            continue;
        }
        let Pending { frame, session, .. } = pending;
        let taken = read_output(renderer, drawn, output, Transform::Normal)
            .and_then(|(size, rgba)| write_rows(&frame.buffer(), (size.w, size.h), &rgba));
        give(state, &session, frame, upright_size(output), taken);
    }
    state.wake_for_pace();
}

/// Takes the frames asked of windows, at any redraw check: a window is drawn apart from the
/// monitors, from its last buffer, so it needs none of them.
pub(crate) fn serve_windows(state: &mut State, renderer: &mut GlesRenderer) {
    let of_window = |pending: &Pending| matches!(pending.target, Target::Window(_));
    if state.is_locked() || !state.ext_capture.pending.iter().any(of_window) {
        return;
    }
    let (asked, others) = std::mem::take(&mut state.ext_capture.pending)
        .into_iter()
        .partition(of_window);
    state.ext_capture.pending = others;
    let now = Instant::now();
    for pending in asked {
        let Target::Window(window) = pending.target.clone() else {
            continue;
        };
        if !state.ext_capture.listed.iter().any(|(w, _)| *w == window) {
            pending.frame.fail(CaptureFailureReason::Stopped);
            continue;
        }
        if state.ext_capture.wait_for(&pending.session, now).is_some() {
            state.ext_capture.pending.push(pending);
            continue;
        }
        // nothing to draw yet: it waits
        let Some(picture_size) = window_picture_size(state, &window) else {
            state.ext_capture.pending.push(pending);
            continue;
        };
        // its size changed since the portal was told: tell it again, and this frame fails
        let size = Size::from((picture_size.w, picture_size.h));
        if pending
            .session
            .current_constraints()
            .is_none_or(|old| old.size != size)
        {
            pending.session.update_constraints(size_constraints(picture_size));
            pending.frame.fail(CaptureFailureReason::BufferConstraints);
            continue;
        }
        // what the window draws, with square corners, and the pointer in front if the session
        // asked for it and it is truly over the window: the frame is compared with the last one
        // given and then drawn, so the pointer moving over the window is a change and nowhere
        // else is
        let scale = window_scale(state, &window);
        let on_window = pending
            .session
            .draw_cursor()
            .then(|| pointer_on(state, &window))
            .flatten();
        let mut elements = on_window.map_or_else(Vec::new, |at| state.cursor.render_elements(renderer, at, scale));
        let (picture, _) = state.window_elements_as(renderer, &window, Point::default(), scale, true);
        // nothing to draw yet: it waits
        if picture.is_empty() {
            state.ext_capture.pending.push(pending);
            continue;
        }
        elements.extend(picture);
        let changed = state.ext_capture.changed(&pending.session, (picture_size, scale), &elements);
        if !changed && !state.ext_capture.stale(&pending.session, now) {
            state.ext_capture.pending.push(pending);
            continue;
        }
        let Pending { frame, session, .. } = pending;
        let taken = crate::render::read_window(renderer, &elements, picture_size, scale)
            .and_then(|(size, rgba)| write_rows(&frame.buffer(), (size.w, size.h), &rgba));
        give(state, &session, frame, picture_size, taken);
    }
    state.wake_for_pace();
}

/// Where the pointer is on `window`, from the top left corner of its picture: only when it is
/// truly over it, so that the frames tell nothing of where it is elsewhere. Not outside it, not
/// over a surface or another window that covers that spot, not locked.
fn pointer_on(state: &State, window: &WindowElement) -> Option<Point<f64, Logical>> {
    if state.is_locked() {
        return None;
    }
    let at = state.pointer_location();
    // the Top and Overlay layers (the Barra de Tarefas) are in front of any window
    if state.front_layer_surface_under(at).is_some() {
        return None;
    }
    let (top, _) = state.space.element_under(at)?;
    let geometry = state.space.element_geometry(top)?;
    let inside = at - geometry.loc.to_f64();
    // the picture is the window's own rectangle: a pointer outside it shows nothing of itself
    (top == window && Rectangle::from_size(geometry.size).to_f64().contains(inside)).then_some(inside)
}

/// Ends a frame: given, or failed if it could not be taken.
fn give(
    state: &mut State,
    session: &SessionRef,
    frame: Frame,
    size: Size<i32, Physical>,
    taken: Result<(), Box<dyn std::error::Error>>,
) {
    match taken {
        Ok(()) => {
            let now = Instant::now();
            state.last_capture = Some(now);
            state.ext_capture.given(session, now);
            frame.success(
                Transform::Normal,
                vec![Rectangle::from_size(Size::<i32, Buffer>::from((size.w, size.h)))],
                crate::animation::monotonic_now(),
            );
        }
        Err(err) => {
            eprintln!("Koema Comp: ext_image_copy_capture: {err}");
            frame.fail(CaptureFailureReason::Unknown);
        }
    }
}
