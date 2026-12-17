//! When a monitor may show a window's own buffer, with no frame composed by Koema Comp: direct
//! scanout on the primary plane, behind the switch `KOEMA_COMP_DIRECT_SCANOUT=1`.
//!
//! [`verdict`] is the whole decision, as a function of plain [`Facts`] that tests can build with
//! no video card. [`Facts::of`] reads them from the list of render elements a frame is about to
//! draw, so that anything `render.rs` can put on a monitor either is the window or forbids the
//! direct way: the list is the same one the frame is drawn from, and the verdict is taken on it
//! in the frame it is drawn, so a veto is never a frame late.
//!
//! Only the primary plane is ever asked for: the glass must never see a hole where a window was.

use std::time::{Duration, Instant};

use std::collections::HashMap;

use smithay::{
    backend::{
        allocator::Format,
        renderer::element::{Element, Id},
    },
    output::Output,
    reexports::{
        wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags,
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{IsAlive, Rectangle, Scale, Transform},
    wayland::{
        compositor::with_states,
        dmabuf::{DmabufFeedback, DmabufFeedbackBuilder, SurfaceDmabufFeedbackState},
        seat::WaylandFocus,
    },
};

use crate::{
    State, effects,
    render::{OutputElement, upright_size},
};

/// How long after a picture was given to a client the monitor is still taken as captured:
/// the portal asks again after each `ready`, and a one-shot tool may ask a second time.
pub const CAPTURE_LINGER: Duration = Duration::from_secs(3);

/// Why a monitor is not shown directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Veto {
    /// The switch is off.
    Off,
    /// The session is locked.
    Locked,
    /// The monitor mirrors another, or is mirrored by one.
    Mirrored,
    /// Somebody captures it: a screenshot, a thumbnail, screen sharing or a recording.
    Captured,
    /// Alt + Tab is open.
    Switching,
    /// The monitor is rotated, so Koema Comp turns every picture.
    Rotated,
    /// No window in full screen is in front on it.
    NoWindow,
    /// The window asked for a Desfoque or a Vidro Líquido.
    Effect,
    /// Something on the monitor is in motion: a window opening, closing, gliding or shrinking
    /// into its icon, a Painel or an Área sliding.
    Animating,
    /// Something is drawn in front of the window, or the window is not one flat surface:
    /// the pointer, a dragged icon, a Painel, the Ilha, an Aviso, Alt + Tab, a menu, a popup,
    /// the night light, a window's effect or rounded corners, an opening or closing animation.
    InFront,
    /// The window's picture does not cover the monitor exactly.
    NotWhole,
    /// The window's buffer would have to be scaled to fit the monitor.
    Scaled,
    /// Some of the window's picture lets what is behind it show.
    NotOpaque,
    /// The window is drawn faded or dimmed.
    Faded,
}

/// What the first element in front is, as far as the decision goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Front {
    /// No element at all.
    Nothing,
    /// Not the main surface of the full-screen window.
    Other,
    /// The main surface of the full-screen window.
    Window {
        /// Its picture is exactly the monitor.
        whole: bool,
        /// Its buffer is not scaled to the monitor.
        unscaled: bool,
        /// Its opaque region covers the monitor.
        opaque: bool,
        /// Drawn at full strength.
        solid: bool,
    },
}

/// What the verdict for one monitor on one frame depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub on: bool,
    pub locked: bool,
    pub mirrored: bool,
    pub captured: bool,
    pub switching: bool,
    pub upright: bool,
    /// A window in full screen is the front one of the monitor.
    pub fullscreen: bool,
    pub effect: bool,
    pub animating: bool,
    pub front: Front,
}

impl Facts {
    /// A monitor showing nothing but one such window: what [`verdict`] allows.
    pub const ALLOWED: Facts = Facts {
        on: true,
        locked: false,
        mirrored: false,
        captured: false,
        switching: false,
        upright: true,
        fullscreen: true,
        effect: false,
        animating: false,
        front: Front::Window {
            whole: true,
            unscaled: true,
            opaque: true,
            solid: true,
        },
    };

    /// The facts of `output` for the frame about to draw `elements` (front to back, the night
    /// light and the pointer included). `captured` is taken before the frame serves what was
    /// asked: the serving empties the lists it comes from.
    pub fn of(state: &State, output: &Output, elements: &[OutputElement], captured: bool) -> Self {
        let window = state.fullscreen_on(output);
        let surface = window.as_ref().and_then(|w| w.wl_surface());
        let whole = Rectangle::from_size(upright_size(output));
        let scale = Scale::from(output.current_scale().fractional_scale());
        // an element wholly off this monitor shows nothing on it, as the pointer on the next one
        let front = match elements.iter().find(|e| e.geometry(scale).overlaps(whole)) {
            None => Front::Nothing,
            Some(OutputElement::Surface(element))
                if surface
                    .as_deref()
                    .is_some_and(|surface| *element.id() == Id::from_wayland_resource(surface)) =>
            {
                let geometry = element.geometry(scale);
                Front::Window {
                    whole: geometry == whole,
                    // upright monitor, upright buffer: the sizes alone say if it is stretched
                    unscaled: element.transform() == Transform::Normal
                        && (element.src().size.w, element.src().size.h)
                            == (f64::from(geometry.size.w), f64::from(geometry.size.h)),
                    opaque: element
                        .opaque_regions(scale)
                        .iter()
                        .any(|region| region.contains_rect(whole)),
                    solid: element.alpha() >= 1.0,
                }
            }
            Some(_) => Front::Other,
        };
        Facts {
            on: state.direct_scanout,
            locked: state.is_locked(),
            mirrored: state.mirrors_or_is_mirrored(output),
            captured,
            switching: state.is_switching(),
            upright: output.current_transform() == Transform::Normal,
            fullscreen: window.is_some(),
            effect: surface.as_deref().is_some_and(|surface| {
                effects::surface_blur(surface).is_some() || effects::surface_glass(surface).is_some()
            }),
            animating: state.animating_on(output),
            front,
        }
    }
}

/// Whether `facts` allow the monitor to show the window's own buffer; if not, the first thing
/// that forbids it. The common drawing is what a veto means, and it is the same frame's.
pub fn verdict(facts: &Facts) -> Result<(), Veto> {
    if !facts.on {
        return Err(Veto::Off);
    }
    if facts.locked {
        return Err(Veto::Locked);
    }
    if facts.mirrored {
        return Err(Veto::Mirrored);
    }
    if facts.captured {
        return Err(Veto::Captured);
    }
    if facts.switching {
        return Err(Veto::Switching);
    }
    if !facts.upright {
        return Err(Veto::Rotated);
    }
    if !facts.fullscreen {
        return Err(Veto::NoWindow);
    }
    if facts.effect {
        return Err(Veto::Effect);
    }
    if facts.animating {
        return Err(Veto::Animating);
    }
    match facts.front {
        Front::Nothing | Front::Other => Err(Veto::InFront),
        Front::Window { whole, .. } if !whole => Err(Veto::NotWhole),
        Front::Window { unscaled, .. } if !unscaled => Err(Veto::Scaled),
        Front::Window { opaque, .. } if !opaque => Err(Veto::NotOpaque),
        Front::Window { solid, .. } if !solid => Err(Veto::Faded),
        Front::Window { .. } => Ok(()),
    }
}

impl State {
    /// Whether Alt + Tab (or the chord the file sets) is open.
    pub fn is_switching(&self) -> bool {
        self.switcher.is_some()
    }

    /// Whether `output` is mirrored by a monitor, or is itself a mirror.
    pub(crate) fn mirrors_or_is_mirrored(&self, output: &Output) -> bool {
        self.mirror_source(output).is_some()
            || self
                .mirrors
                .iter()
                .any(|mirror| self.mirror_source(mirror).as_ref() == Some(output))
    }

    /// Whether `output` is being captured: a picture of it, or of a window, waits for a frame;
    /// a screen sharing session is open on it; or a picture was given lately, to whoever asked.
    /// Taken before a frame serves what is asked, which empties the lists it reads.
    pub fn capturing(&self, output: &Output) -> bool {
        !self.thumbnails.is_empty()
            || self.picture_asked.is_some()
            || self.capture_asked(output)
            || self.ext_capture_asked(output)
            || self.ext_session_open_on(output)
            || self.screenshot_asked_of(output)
            || self
                .last_capture
                .is_some_and(|last| Instant::now().saturating_duration_since(last) < CAPTURE_LINGER)
    }
}

/// What the linux-dmabuf feedback of the window that is a candidate says: besides the formats
/// the renderer takes, a scanout tranche with those the monitor's primary plane takes too, so
/// that the app allocates buffers the plane can show as they are. Only with the switch on.
#[derive(Default)]
pub(crate) struct Feedback {
    /// The render node, the formats the renderer imports, and the feedback every app gets.
    main: Option<(libc::dev_t, Vec<Format>, DmabufFeedback)>,
    /// By the name of each monitor: the card that scans it out and what its primary plane takes.
    planes: HashMap<String, (libc::dev_t, Vec<Format>)>,
    /// By the name of each monitor: the window told the scanout feedback.
    candidates: HashMap<String, WlSurface>,
}

impl Feedback {
    /// The linux-dmabuf global exists, with `default` for every app.
    pub(crate) fn offered(&mut self, node: libc::dev_t, formats: Vec<Format>, default: DmabufFeedback) {
        self.main = Some((node, formats, default));
    }

    fn scanout_for(&self, output: &str) -> Option<DmabufFeedback> {
        let (node, formats, _) = self.main.as_ref()?;
        let (card, plane) = self.planes.get(output)?;
        // what the plane takes and the renderer draws too: the app's buffers must be both
        let shared: Vec<Format> = plane.iter().filter(|f| formats.contains(f)).copied().collect();
        DmabufFeedbackBuilder::new(*node, formats.iter().copied())
            .add_preference_tranche(*card, TrancheFlags::Scanout, shared, 3..=6)
            .build()
            .ok()
    }

    /// The feedback an app that asks for the first time, for `surface`, gets.
    pub(crate) fn feedback_for(&self, surface: &WlSurface) -> Option<DmabufFeedback> {
        let (output, _) = self
            .candidates
            .iter()
            .find(|(_, candidate)| *candidate == surface)?;
        self.scanout_for(output)
    }
}

fn tell(surface: &WlSurface, feedback: &DmabufFeedback) {
    if surface.alive() {
        // apps that never asked for a feedback of their surface have none to change
        with_states(surface, |states| {
            if let Some(told) = SurfaceDmabufFeedbackState::from_states(states) {
                told.set_feedback(feedback);
            }
        });
    }
}

impl State {
    /// What the primary plane of the monitor `output` takes, and the card that scans it out.
    pub fn set_scanout_formats(
        &mut self,
        output: &str,
        card: libc::dev_t,
        formats: impl IntoIterator<Item = Format>,
    ) {
        self.scanout
            .planes
            .insert(output.to_owned(), (card, formats.into_iter().collect()));
    }

    pub(crate) fn forget_scanout_formats(&mut self, output: &str) {
        self.scanout.planes.remove(output);
        self.scanout.candidates.remove(output);
    }

    /// The window in full screen on `output` is told the scanout feedback; the one that was, and
    /// no longer is, the default again. Called by each frame with the switch on: it does
    /// nothing, and `set_feedback` sends nothing, while the candidate stays the same.
    pub(crate) fn sync_scanout_feedback(&mut self, output: &Output) {
        let name = output.name();
        let now = self
            .fullscreen_on(output)
            .and_then(|window| window.wl_surface().map(|surface| surface.into_owned()));
        if self.scanout.candidates.get(&name) == now.as_ref() {
            return;
        }
        let default = self.scanout.main.as_ref().map(|(_, _, default)| default.clone());
        if let (Some(old), Some(default)) = (self.scanout.candidates.remove(&name), &default) {
            tell(&old, default);
        }
        let Some(now) = now else {
            return;
        };
        if let Some(feedback) = self.scanout.scanout_for(&name) {
            tell(&now, &feedback);
        }
        self.scanout.candidates.insert(name, now);
    }
}
