//! Window animations: the clock they are drawn by, the curve they follow and where a window's
//! picture is at each instant. An animation's value depends only on the time of the frame it is
//! drawn in, never on the frames before it: a frame at an instant is the same whatever came
//! before it, and a missed frame does not make an animation longer.
//!
//! The opening in place is an offset and a scale over the window's live rectangle, read again
//! at every frame: a window moved or resized while it opens ends where it is. Closing,
//! minimising and restoring are a [`Progress`] along a fixed path, turned around from where it
//! is when undone; with `[animations] minimize = "genie"`, minimising's path is the [`Genie`].
//! Switching Áreas de Trabalho is a [`Slide`], an offset over the live windows of the Áreas in
//! sight, those of the one hidden drawn from where it keeps them. A Painel the Koema Shell told
//! the button of grows from that button and closes back into it, a [`Progress`] too.

use std::time::Duration;

use gettextrs::gettext;
use koema_config::{
    appearance::Motion as ConfiguredMotion,
    koema_comp::{Level, Minimize},
    movement,
};
use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    desktop::LayerSurface,
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Logical, Monotonic, Point, Rectangle, Size},
    wayland::{seat::WaylandFocus, shell::wlr_layer::Anchor},
};

use crate::{State, window::WindowElement, workspaces::WorkspaceId};

pub use koema_config::movement::Curve;

/// What time it is for the animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Clock {
    /// Nothing animates: every change is drawn at its target at once. A new [`State`] has it,
    /// so a harness that never sets a clock never animates.
    #[default]
    Off,
    /// The monotonic clock, read when asked: the modes' glue sets it.
    Monotonic,
    /// This time on the monotonic clock: set by the tests, and by the glue while it draws a
    /// frame, to the time that frame will be shown.
    Fixed(Duration),
}

impl Clock {
    /// `None` when nothing animates.
    pub fn now(self) -> Option<Duration> {
        match self {
            Clock::Off => None,
            Clock::Monotonic => Some(monotonic_now()),
            Clock::Fixed(time) => Some(time),
        }
    }
}

/// The monotonic clock, which the retraces of the real session are timed by.
pub fn monotonic_now() -> Duration {
    smithay::utils::Clock::<Monotonic>::new().now().into()
}

/// When a frame drawn at `now` will be shown on a monitor that refreshes every `refresh` and
/// last retraced at `last`: the first retrace after `now`, however long the monitor was idle.
/// Before any retrace, `now`.
pub fn next_presentation(now: Duration, last: Option<Duration>, refresh: Duration) -> Duration {
    match last {
        Some(last) if !refresh.is_zero() => {
            let refresh = refresh.as_nanos();
            let retraces = now.saturating_sub(last).as_nanos() / refresh + 1;
            last + Duration::from_nanos((retraces * refresh) as u64)
        }
        _ => now,
    }
}

/// How far behind the retraces a motion may fall before it catches up with them at once: past
/// the few ms the card's time for a retrace can be off and a first frame shown two or three
/// retraces late at 200 Hz, which two refreshes were not.
// shortcut: when it trips, the motion jumps that far, and slow drawing that keeps it behind trips
// it again; measure a gentler catch-up if a monitor ever draws that slowly for long
pub const MOST_BEHIND: Duration = Duration::from_millis(50);

/// The instant a frame drawn at `now` is drawn for, `animated` the instant of the last frame
/// drawn if it had an animation not over: one refresh after it. Each step of a motion is then
/// one refresh long, whatever the card's retrace times, which may be a few ms off the retrace,
/// and a frame shown a retrace late delays the motion instead of making it skip.
/// From the retraces (see [`next_presentation`]) when nothing animated, or when the motion fell
/// more than [`MOST_BEHIND`] behind them.
pub fn frame_instant(
    now: Duration,
    last: Option<Duration>,
    refresh: Duration,
    animated: Option<Duration>,
) -> Duration {
    let retrace = next_presentation(now, last, refresh);
    match animated {
        Some(animated) if retrace <= animated + refresh + MOST_BEHIND => animated + refresh,
        _ => retrace,
    }
}

/// Where a window's picture is drawn, its title bar and content filling `rect` (the rest of the
/// picture, its shadow and popups, scaled with them), and how opaque it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picture {
    pub rect: Rectangle<f64, Logical>,
    pub alpha: f64,
}

impl Picture {
    /// `progress` of the way from `from` to `to`, clamped to 0 to 1: exactly `from` at 0,
    /// exactly `to` at 1, and never outside the two.
    pub fn between(from: Picture, to: Picture, progress: f64) -> Picture {
        let p = progress.clamp(0.0, 1.0);
        let mix = |a: f64, b: f64| (a * (1.0 - p) + b * p).clamp(a.min(b), a.max(b));
        Picture {
            rect: Rectangle::new(
                (
                    mix(from.rect.loc.x, to.rect.loc.x),
                    mix(from.rect.loc.y, to.rect.loc.y),
                )
                    .into(),
                (
                    mix(from.rect.size.w, to.rect.size.w),
                    mix(from.rect.size.h, to.rect.size.h),
                )
                    .into(),
            ),
            alpha: mix(from.alpha, to.alpha),
        }
    }
}

/// How long a window takes to open in place, at `duration_factor = 1`.
pub const OPENING: Duration = movement::SLOW;

/// Of its size, how big a window opening in place starts.
pub const OPENING_SCALE: f64 = 0.9;

/// A window opening in place, `elapsed` of the way through its time (0 to 1): from transparent
/// and a little smaller around the same centre, to `rect`, its live rectangle, along
/// [`Curve::MOVEMENT`].
pub fn opening(rect: Rectangle<f64, Logical>, elapsed: f64) -> Picture {
    grown(rect, Curve::MOVEMENT.at(elapsed))
}

/// A window in place `progress` of the way (0 to 1) from transparent and a little smaller around
/// the same centre to `rect`.
fn grown(rect: Rectangle<f64, Logical>, progress: f64) -> Picture {
    let size = rect.size.upscale(OPENING_SCALE);
    let start = Rectangle::new(rect.loc + (rect.size - size).downscale(2.0).to_point(), size);
    Picture::between(
        Picture {
            rect: start,
            alpha: 0.0,
        },
        Picture { rect, alpha: 1.0 },
        progress,
    )
}

/// The fraction of an animation of `duration`, started at `start`, that has passed at `now`, 0
/// to 1. One of no duration is over at once: the animations turned off.
pub fn elapsed(start: Duration, duration: Duration, now: Duration) -> f64 {
    if duration.is_zero() || now >= start + duration {
        return 1.0;
    }
    now.saturating_sub(start).as_secs_f64() / duration.as_secs_f64()
}

/// How long a window takes to close, at `duration_factor = 1`, from at rest to gone.
pub const CLOSING: Duration = movement::NORMAL;

/// A progress along a fixed path, from 0 at one end to 1 at the other, moving at a steady pace
/// from `from` toward `to`: the whole path in an animation's duration. What is drawn is a curve
/// of it, so one turned around halfway goes back from where it is, in half the time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub from: f64,
    pub to: f64,
    pub start: Duration,
}

impl Progress {
    /// Where it is at `now`, the whole path taking `duration`: exactly `to` once it got there,
    /// and at once for no duration.
    pub fn at(self, duration: Duration, now: Duration) -> f64 {
        let moved = elapsed(self.start, duration, now);
        if self.to >= self.from {
            (self.from + moved).min(self.to)
        } else {
            (self.from - moved).max(self.to)
        }
    }

    /// The same path turned toward `to` at `now`, from where it is then.
    pub fn toward(self, to: f64, duration: Duration, now: Duration) -> Progress {
        Progress {
            from: self.at(duration, now),
            to,
            start: now,
        }
    }

    /// The fraction of its own run, from `from` to `to`, done at `now`: 1 for none.
    pub fn done(self, duration: Duration, now: Duration) -> f64 {
        let run = (self.to - self.from).abs();
        if run == 0.0 {
            return 1.0;
        }
        ((self.at(duration, now) - self.from).abs() / run).min(1.0)
    }
}

/// How a window is drawn at an instant: its picture, and its Gênio if it funnels.
pub(crate) type Shown = (Picture, Option<Genie<Logical>>);

/// What a window was drawn as when an animation of it started over one that had not ended and
/// went another way: the new one starts from it and leaves it over its own run, so nothing
/// jumps.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Handover {
    pub picture: Picture,
    /// Its Gênio then, if it was funnelling: it straightens out.
    pub genie: Option<Genie<Logical>>,
    /// The size of its title bar and content then, which `picture` scales.
    pub size: Size<f64, Logical>,
}

/// `own`, the picture of an animation `done` of its run, from what `handover` says it started
/// from.
fn handed(handover: Option<Handover>, own: Picture, done: f64) -> Picture {
    handover.map_or(own, |h| Picture::between(h.picture, own, done))
}

/// The window's whole picture, `whole` relative to its title bar's top left corner, where
/// `picture` puts its title bar and content, which are `size` at rest.
fn whole_of(
    picture: Picture,
    whole: Rectangle<f64, Logical>,
    size: Size<f64, Logical>,
) -> Rectangle<f64, Logical> {
    let stretch = (picture.rect.size.w / size.w, picture.rect.size.h / size.h);
    Rectangle::new(
        picture.rect.loc + whole.loc.upscale(stretch),
        whole.size.upscale(stretch),
    )
}

/// The same drawing, within rounding: a Gênio not yet bent draws the window as it is.
fn same(a: &Shown, b: &Shown) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
    let rect = |r: Rectangle<f64, Logical>, s: Rectangle<f64, Logical>| {
        near(r.loc.x, s.loc.x)
            && near(r.loc.y, s.loc.y)
            && near(r.size.w, s.size.w)
            && near(r.size.h, s.size.h)
    };
    let bent = |g: Option<Genie<Logical>>| g.filter(|g| g.way > 0.0);
    rect(a.0.rect, b.0.rect)
        && near(a.0.alpha, b.0.alpha)
        && match (bent(a.1), bent(b.1)) {
            (None, None) => true,
            (Some(g), Some(h)) => rect(g.window, h.window) && rect(g.icon, h.icon) && near(g.way, h.way),
            _ => false,
        }
}

/// A window closing `shown` of the way from gone (0) to at rest (1) at `rect`, where it was: the
/// same shapes as its opening, along [`Curve::EXIT`], so it shrinks a little toward its centre
/// and fades out, already moving in the first frame and leaving fast.
pub fn closing(rect: Rectangle<f64, Logical>, shown: f64) -> Picture {
    grown(rect, Curve::EXIT.at_leaving(shown))
}

/// How long a window takes to minimise, from at rest to at its icon, or to come back, at
/// `duration_factor = 1`.
pub const MINIMIZING: Duration = movement::SLOW;

/// Of the way to its icon, where a minimising window starts fading out.
const FADE_FROM: f64 = 0.7;

/// A window minimising or restoring, `shown` of the way from at its icon (0) to at rest at
/// `rect` (1): it shrinks into `target`, the icon's rectangle, its shape kept, along
/// [`Curve::EASE_IN_OUT`], and fades out over the last part of the way. With no target it does
/// so in place, as a closing window does (what comes back is drawn by [`opening`]). With the
/// Gênio the picture is drawn as a [`Genie`] instead, faded the same.
pub fn minimizing(
    rect: Rectangle<f64, Logical>,
    target: Option<Rectangle<f64, Logical>>,
    shown: f64,
) -> Picture {
    let Some(icon) = target else {
        return closing(rect, shown);
    };
    let fit = (icon.size.w / rect.size.w).min(icon.size.h / rect.size.h);
    let size = rect.size.upscale(fit);
    let end = Rectangle::new(icon.loc + (icon.size - size).downscale(2.0).to_point(), size);
    let way = Curve::EASE_IN_OUT.at(1.0 - shown);
    let at_rest = Picture { rect, alpha: 1.0 };
    Picture {
        alpha: ((1.0 - way) / (1.0 - FADE_FROM)).clamp(0.0, 1.0),
        ..Picture::between(at_rest, Picture { rect: end, ..at_rest }, way)
    }
}

/// How long a Painel takes to grow from its button, or to close back into it, at
/// `duration_factor = 1`.
pub const PANEL: Duration = movement::SLOW;

/// How long a Painel takes to grow from a Widget of the Ilha, at `duration_factor = 1`.
pub const ISLAND_PANEL: Duration = movement::ENTRY;

/// How long a Painel of the Ilha takes to close back into its Widget: shorter than opening.
pub const ISLAND_PANEL_CLOSING: Duration = movement::NORMAL;

/// A Painel of the Ilha `shown` of the way from its Widget (0) to at rest at `rect` (1): the width
/// grows first and the height after it, from the Widget's size to `rect`'s, the Painel's top
/// edge and centre going from the Widget's to its own with them, transparent at the start and
/// opaque soon after. `opening` it passes its size by a few percent and settles
/// ([`Curve::BOUNCE`]); closing it is the same way back, along [`Curve::EXIT`] (each of the width
/// and the height leaves in its own part of the time, as each grew in its own), without the
/// bounce.
pub fn island_panel(
    rect: Rectangle<f64, Logical>,
    widget: Rectangle<f64, Logical>,
    shown: f64,
    opening: bool,
) -> Picture {
    island_panel_with(rect, widget, shown, opening, true)
}

/// [`island_panel`] with the choice of the bounce: without it the Painel opens along
/// [`Curve::MOVEMENT`], which never passes its size ("reduzidas" animations).
pub fn island_panel_with(
    rect: Rectangle<f64, Logical>,
    widget: Rectangle<f64, Logical>,
    shown: f64,
    opening: bool,
    bounce: bool,
) -> Picture {
    let movement::Growth { width, height } = movement::island_growth(shown, opening, bounce);
    let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let size = Size::from((
        mix(widget.size.w, rect.size.w, width),
        mix(widget.size.h, rect.size.h, height),
    ));
    let centre = mix(
        widget.loc.x + widget.size.w / 2.0,
        rect.loc.x + rect.size.w / 2.0,
        width,
    );
    let top = mix(widget.loc.y, rect.loc.y, height);
    Picture {
        rect: Rectangle::new((centre - size.w / 2.0, top).into(), size),
        alpha: (width.min(1.0) / 0.3).clamp(0.0, 1.0),
    }
}

/// Where the content of a Painel of the Ilha is drawn while its shape (what [`island_panel`]
/// gives) is `shape` and the Painel rests at `place`. The shape reveals the content: it is cut
/// by the shape and is drawn at its own size, not squeezed into the shape, so it hangs from the
/// shape's top edge and centre, and at rest it is `place` itself. Past its place, in the bounce,
/// the content grows with the shape, a few percent, so that none of the shape is left bare;
/// that is the only part of it that is ever stretched.
pub fn revealed(shape: Rectangle<f64, Logical>, place: Rectangle<f64, Logical>) -> Rectangle<f64, Logical> {
    let size = Size::from((shape.size.w.max(place.size.w), shape.size.h.max(place.size.h)));
    let centre = shape.loc.x + shape.size.w / 2.0;
    Rectangle::new((centre - size.w / 2.0, shape.loc.y).into(), size)
}

/// A Painel opening, `shown` of the way from its button (0) to at rest at `rect` (1): from as big
/// as fits in `button`, its shape kept, centred on it and transparent, to `rect` and opaque,
/// along [`Curve::MOVEMENT`].
pub fn panel(rect: Rectangle<f64, Logical>, button: Rectangle<f64, Logical>, shown: f64) -> Picture {
    from_the_button(rect, button, Curve::MOVEMENT.at(shown))
}

/// A Painel closing back into its button, `shown` of the way left (1 at rest to 0 in the button):
/// the same shapes as [`panel`], along [`Curve::EXIT`], which moves in the first frame and leaves
/// fast.
pub fn panel_closing(rect: Rectangle<f64, Logical>, button: Rectangle<f64, Logical>, shown: f64) -> Picture {
    from_the_button(rect, button, Curve::EXIT.at_leaving(shown))
}

/// A Painel `progress` of the way (0 to 1) from as big as fits in `button`, its shape kept,
/// centred on it and transparent, to `rect` and opaque.
fn from_the_button(rect: Rectangle<f64, Logical>, button: Rectangle<f64, Logical>, progress: f64) -> Picture {
    let fit = (button.size.w / rect.size.w).min(button.size.h / rect.size.h);
    let size = rect.size.upscale(fit);
    let start = Rectangle::new(button.loc + (button.size - size).downscale(2.0).to_point(), size);
    Picture::between(
        Picture {
            rect: start,
            alpha: 0.0,
        },
        Picture { rect, alpha: 1.0 },
        progress,
    )
}

/// Of the Gênio's way, where its bend ends and its slide starts.
const BEND: f64 = 0.4;

/// The Gênio: a window's whole picture, `window` at rest, funnelling into `icon` below it. The
/// sides bend toward the icon while the bottom goes down into it, then the top slides down the
/// funnel into it. Each row of the screen between [`top`](Self::top) and
/// [`bottom`](Self::bottom) shows one row of the picture, straight, from
/// [`left`](Self::left) to [`right`](Self::right), so each pixel finds the point of the
/// picture drawn there: the shader is these same formulas (`blur::GENIE`).
#[derive(Debug)]
pub struct Genie<K> {
    pub window: Rectangle<f64, K>,
    pub icon: Rectangle<f64, K>,
    /// The fraction of the way, 0 at rest to 1 in the icon, at a steady pace: each part of the
    /// way eases itself.
    pub way: f64,
}

// by hand: a derive would ask the same of `Logical` and `Physical`, which have neither
impl<K> Clone for Genie<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for Genie<K> {}

/// 0 at `from`, 1 at `to`, easing in and out between: GLSL's `smoothstep`.
fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let s = ((x - from) / (to - from)).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a * (1.0 - t) + b * t
}

impl<K> Genie<K> {
    /// `None` unless the icon's top is below the window's: the funnel only goes down.
    // shortcut: the Barra de Tarefas is only at the bottom; turn the axes for a bar on
    // another edge
    pub fn new(window: Rectangle<f64, K>, icon: Rectangle<f64, K>, way: f64) -> Option<Self> {
        (icon.loc.y > window.loc.y).then_some(Self { window, icon, way })
    }

    /// How far the sides are bent and the bottom gone down, 0 to 1: over the first part of the
    /// way.
    pub fn bend(&self) -> f64 {
        smoothstep(0.0, BEND, self.way)
    }

    /// How far the top has slid down the funnel, 0 to 1: over the rest of the way.
    pub fn slide(&self) -> f64 {
        smoothstep(BEND, 1.0, self.way)
    }

    pub fn top(&self) -> f64 {
        mix(self.window.loc.y, self.icon.loc.y, self.slide())
    }

    pub fn bottom(&self) -> f64 {
        let bottom = |r: &Rectangle<f64, K>| r.loc.y + r.size.h;
        mix(bottom(&self.window), bottom(&self.icon), self.bend())
    }

    /// How far the row at `y` of the screen is bent: 0, the window's width, at the window's
    /// top, to 1, the icon's, from the icon's top down.
    fn funnel(&self, y: f64) -> f64 {
        smoothstep(self.window.loc.y, self.icon.loc.y, y) * self.bend()
    }

    pub fn left(&self, y: f64) -> f64 {
        mix(self.window.loc.x, self.icon.loc.x, self.funnel(y))
    }

    pub fn right(&self, y: f64) -> f64 {
        let right = |r: &Rectangle<f64, K>| r.loc.x + r.size.w;
        mix(right(&self.window), right(&self.icon), self.funnel(y))
    }

    /// The box every pixel the shape touches is in, its soft edge included: half a pixel across
    /// the edge, which across a leaning side is wider.
    pub fn bounds(&self) -> Rectangle<f64, K> {
        let (top, bottom) = (self.top(), self.bottom());
        let left = self.left(top).min(self.left(bottom));
        let right = self.right(top).max(self.right(bottom));
        let shift = (self.icon.loc.x - self.window.loc.x)
            .abs()
            .max((self.icon.loc.x + self.icon.size.w - self.window.loc.x - self.window.size.w).abs());
        // the steepest a side leans: smoothstep rises at most 1.5 times its average
        let lean = shift * 1.5 * self.bend() / (self.icon.loc.y - self.window.loc.y);
        let soft = 0.5 * (1.0 + lean * lean).sqrt() + 0.5;
        Rectangle::new(
            (left - soft, top - 1.0).into(),
            (right - left + 2.0 * soft, bottom - top + 2.0).into(),
        )
    }
}

/// A window minimising, drawn as its picture where it was on its way to its icon, or coming
/// back, drawn live: in either case already minimised, or back, for the focus, the clicks and
/// the window lists.
#[derive(Debug, Clone)]
pub(crate) struct Minimizing {
    pub window: WindowElement,
    /// Where its title bar's top left corner is in the space.
    pub location: Point<i32, Logical>,
    /// The window right in front of it when it minimised, which its picture stays behind.
    pub above: Option<WindowElement>,
    /// Its icon's rectangle in the space, fixed when it starts: the path does not move.
    pub target: Option<Rectangle<f64, Logical>>,
    /// From 1, at rest, to 0, at the icon: toward 0 while it minimises, toward 1 while it
    /// comes back.
    pub progress: Progress,
    pub handover: Option<Handover>,
}

impl Minimizing {
    fn going(&self) -> bool {
        self.progress.to == 0.0
    }
}

/// How long a monitor's Áreas de Trabalho take to slide from one to the next, at
/// `duration_factor = 1`.
pub const SLIDING: Duration = movement::SLOW;

/// Where something is drawn while the Áreas de Trabalho slide, how far right of the monitor's
/// left edge: at `place`, one monitor wide per Área from the shown one's, once the slide ends,
/// and `gap` px right of it when it started, the gap closing along [`Curve::MOVEMENT`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lane {
    pub place: f64,
    pub gap: f64,
}

impl Lane {
    /// Where it is drawn with the fraction `left` of the gap left.
    fn at(self, left: f64) -> f64 {
        self.place + self.gap * left
    }

    /// [`at`](Self::at) in whole pixels, its place being one.
    fn shift(self, left: f64) -> Point<i32, Logical> {
        (self.place as i32 + (self.gap * left).round() as i32, 0).into()
    }
}

/// A monitor's Áreas de Trabalho sliding, side by side in their order, one monitor wide each,
/// each from where it was drawn when the slide started: from beside the one shown before, or,
/// sliding already, from where it got to.
#[derive(Debug, Clone)]
pub(crate) struct Slide {
    pub areas: Vec<(WorkspaceId, Lane)>,
    pub start: Duration,
    /// The windows carried along to the shown Área: those carried by this slide stay where they
    /// are, those by one before go on from where they got to.
    pub still: Vec<(WindowElement, Lane)>,
}

impl Slide {
    /// The fraction of each gap left at `now`.
    fn left(&self, duration: Duration, now: Duration) -> f64 {
        1.0 - Curve::MOVEMENT.at(elapsed(self.start, duration, now))
    }

    fn lane(&self, area: WorkspaceId) -> Option<Lane> {
        self.areas
            .iter()
            .find(|(id, _)| *id == area)
            .map(|(_, lane)| *lane)
    }
}

/// A monitor's Áreas de Trabalho at one instant of their slide.
#[derive(Debug)]
pub(crate) struct Sliding {
    /// How far right of their places the windows of the shown Área are drawn.
    pub shift: Point<i32, Logical>,
    /// The windows carried along, each with how far right of its place it is drawn.
    pub still: Vec<(WindowElement, Point<i32, Logical>)>,
    /// The windows of the other Áreas in sight, each where it is drawn in the space: the
    /// fullscreen ones in front of the Top layers, as they were when shown, and the others,
    /// front to back.
    pub fullscreen: Vec<(WindowElement, Point<i32, Logical>)>,
    pub others: Vec<(WindowElement, Point<i32, Logical>)>,
}

impl Sliding {
    /// How far right of its place `window`, of the shown Área, is drawn.
    pub fn shift_of(&self, window: &WindowElement) -> Point<i32, Logical> {
        let carried = self.still.iter().find(|(w, _)| w == window);
        carried.map_or(self.shift, |(_, shift)| *shift)
    }
}

/// A new window opening: in place, or from what was clicked to launch it.
#[derive(Debug, Clone)]
pub(crate) struct Opening {
    pub window: WindowElement,
    /// When its first content came; `None` until then.
    pub start: Option<Duration>,
    /// On the screen, the icon or the Menu Iniciar's row its launch was clicked on, when its app
    /// activated with the launch token before it drew.
    pub from: Option<Rectangle<f64, Logical>>,
}

/// A window gliding from where it was drawn to where a change of its layout put it. Its size
/// on the way goes to the one it has drawn, so it ends exactly as it rests.
#[derive(Debug, Clone)]
pub(crate) struct Moving {
    pub window: WindowElement,
    /// Its title bar and content when the new arrangement showed, in the space.
    pub from: Rectangle<f64, Logical>,
    pub start: Duration,
    /// It was given another size: it is drawn as its picture, stretched on the way, under its
    /// picture as it was before, which fades out. One only moved is drawn live, shifted by
    /// whole pixels. Chosen once, so a buffer that comes late does not change what draws it
    /// halfway.
    pub resized: bool,
    /// The window right in front of it then: its picture as it was stays behind that one.
    pub above: Option<WindowElement>,
    /// How opaque its picture as it was starts: less than whole when this glide started
    /// halfway through another, whose picture goes on fading.
    pub faded: f64,
}

/// How long a window takes to glide to its new place in a layout.
pub const MOVING: Duration = movement::NORMAL;

/// A window that closed: it left the space, the focus and the window lists at once, and its
/// picture is drawn where it was until its closing ends.
#[derive(Debug, Clone)]
pub(crate) struct Closing {
    pub window: WindowElement,
    /// Where its title bar's top left corner was in the space.
    pub location: Point<i32, Logical>,
    /// The window right in front of it then, which its picture stays behind; `None` when it
    /// was the front one.
    pub above: Option<WindowElement>,
    /// From 1, at rest, to 0, gone.
    pub progress: Progress,
    pub handover: Option<Handover>,
    /// Closed on its way to or from an icon: its picture stays in front of the bar, where it
    /// was drawn.
    pub flying: bool,
}

/// A Painel growing from the button that opened it, drawn as its picture, or gone and still drawn
/// going back into it. The keyboard and the clicks go to it, or leave it, at once.
#[derive(Debug, Clone)]
pub(crate) struct Panel {
    pub surface: WlSurface,
    /// On the screen, fixed when it starts: the path does not move.
    pub button: Rectangle<f64, Logical>,
    /// It no longer shows: its picture is drawn as it was last, where it was.
    pub gone: bool,
    /// From 0, at the button, to 1, at rest: toward 1 while it opens, toward 0 once gone.
    pub progress: Progress,
    /// It grows from a Widget of the Ilha, not from a button of the Barra de Tarefas.
    pub island: bool,
    /// It is an Aviso: it hangs from the Ilha as a Painel does, and is one of many that come from
    /// and go back into the same Widget, so it never takes over the closing of another surface.
    pub notice: bool,
    /// It turned around while it was still moving: the Painel as it was then, and when. Opening
    /// and closing go along different curves, so its picture goes from the one it had, over its
    /// new run, and nothing jumps; one that turned before then had a picture of its own that
    /// began so, and the chain goes back as far as the turns do.
    pub turned: Option<Box<(Panel, Duration)>>,
}

/// What a window's animation does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Minimise,
    Restore,
    Open,
    Close,
    Move,
}

impl Motion {
    fn name(self) -> String {
        match self {
            Motion::Minimise => gettext("minimizar"),
            Motion::Restore => gettext("restaurar"),
            Motion::Open => gettext("abrir"),
            Motion::Close => gettext("fechar"),
            Motion::Move => gettext("mover"),
        }
    }
}

/// Where the time of one frame went, for `KOEMA_COMP_DEBUG_FRAMES`: building what is
/// drawn (`BackgroundEffects::output_elements`, the clients' buffers brought in among it),
/// drawing it, waiting for the card to finish it and sending it to the screen.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct FrameTime {
    pub elements: Duration,
    pub render: Duration,
    pub wait: Duration,
    pub send: Duration,
    /// From the retrace read before it to its sending; its own time when none came right before.
    pub turn: Duration,
    /// Within those, by [`Part`]: what Koema Comp's own code took.
    pub parts: [Duration; 7],
}

/// A part of a frame's work timed on its own.
#[derive(Debug, Clone, Copy)]
pub enum Part {
    /// Within the elements: animated windows drawn into their textures.
    Pictures,
    /// Within the drawing: the rounded corners' elements, the Desfoque's captures and its draws.
    Rounded,
    BlurCapture,
    Blur,
    /// Within the captures: those that made their textures anew.
    BlurNew,
    /// Within the elements: a title bar drawn anew, and a window's texture made and first
    /// drawn into.
    Title,
    PictureNew,
}

thread_local! {
    static PARTS: std::cell::Cell<[Duration; 7]> = const { std::cell::Cell::new([Duration::ZERO; 7]) };
}

/// Adds the time it lives to its [`Part`] of the frame being drawn.
pub struct Timed(Part, std::time::Instant);

impl Timed {
    pub fn new(part: Part) -> Self {
        Self(part, std::time::Instant::now())
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        let mut parts = PARTS.get();
        parts[self.0 as usize] += self.1.elapsed();
        PARTS.set(parts);
    }
}

/// The parts timed since the last call.
pub fn take_parts() -> [Duration; 7] {
    PARTS.replace([Duration::ZERO; 7])
}

impl FrameTime {
    /// The four parts together.
    pub fn took(&self) -> Duration {
        self.elements + self.render + self.wait + self.send
    }
}

/// How one window animation's frames came to the screen, for `KOEMA_COMP_DEBUG_FRAMES`: the hand
/// check reads it instead of trusting the eye alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Paced {
    pub motion: Motion,
    pub frames: u32,
    /// The longest time between two of its frames shown.
    pub longest: Duration,
    /// Retraces that passed with no frame of it, but for those of checks that found nothing to
    /// draw: frames that came late. Counted over the whole run, from its first frame shown to
    /// its last, since the card's time for each retrace can be a few ms off: off by
    /// one at most, where counting each interval would add the error of every one.
    pub missed: u32,
    /// Checks that found nothing new to draw while it ran.
    pub unchanged: u32,
    /// The longest one of its frames took to draw, the wait for the card included: a frame
    /// late for its retrace because of it is the drawing's fault.
    pub longest_draw: Duration,
    /// Which of its frames, from 1, took `longest_draw`, and where that time went.
    pub longest_draw_frame: u32,
    pub longest_draw_parts: FrameTime,
    /// Each of its frames, from 1, that took over [`SLOW`], and where that time went.
    pub slow: Vec<(u32, FrameTime)>,
    /// The longest from a retrace read to the frame drawn after it sent to the card: over one
    /// refresh, Koema Comp itself made that frame late.
    pub longest_turn: Duration,
    /// The largest part of its run, 0 to 1, between two of its frames shown.
    pub largest_step: f64,
    /// Which of its frames, from 2, made `largest_step`.
    pub largest_step_frame: u32,
    /// All the steps between two of its frames shown, and how many: with even steps, the
    /// largest is about their mean (the last can be shorter).
    pub steps: (f64, u32),
    pub refresh: Duration,
}

/// A frame that takes longer is told on its own line: over half a retrace at 200 Hz.
const SLOW: Duration = Duration::from_millis(3);

impl Paced {
    /// A line for each frame that took over [`SLOW`], with where its time went: the longest
    /// alone does not tell a cost of one frame from a cost of every frame.
    pub fn slow_lines(&self) -> Vec<String> {
        let ms = |time: Duration| format!("{:.1}", time.as_secs_f64() * 1000.0);
        self.slow
            .iter()
            .map(|(frame, time)| {
                let part = |part: Part| ms(time.parts[part as usize]);
                format!(
                    "Koema Comp: quadro lento ({}, quadro {frame}): {} ms (elementos {}, sendo {} de barra de título \
                     redesenhada e {} de janelas em textura, {} delas em textura nova, desenho {}, sendo {} de cantos, {} de captura do Desfoque, {} dela com \
                     texturas novas, e {} de Desfoque, espera pela placa {}, envio {})",
                    self.motion.name(),
                    ms(time.took()),
                    ms(time.elements),
                    part(Part::Title),
                    part(Part::Pictures),
                    part(Part::PictureNew),
                    ms(time.render),
                    part(Part::Rounded),
                    part(Part::BlurCapture),
                    part(Part::BlurNew),
                    part(Part::Blur),
                    ms(time.wait),
                    ms(time.send),
                )
            })
            .collect()
    }

    /// The mean of its steps, 0 with none.
    pub fn mean_step(&self) -> f64 {
        let (sum, count) = self.steps;
        if count == 0 { 0.0 } else { sum / f64::from(count) }
    }

    /// The line the log gets.
    pub fn line(&self) -> String {
        let ms = |time: Duration| format!("{:.1}", time.as_secs_f64() * 1000.0);
        gettext(
            "Koema Comp: ritmo da animação ({motion}): {frames} quadros, maior intervalo de {longest} ms, \
             {missed} retraços perdidos, {unchanged} verificações vazias, desenho mais longo de \
             {draw} ms (quadro {draw_frame}: elementos {elements}, sendo {pictures} de janelas \
             em textura, desenho {render}, sendo {rounded} de cantos, {capture} de captura do Desfoque e \
             {blur} de Desfoque, espera pela placa {wait}, envio {send}), do retraço lido ao quadro enviado no máximo {turn} ms, \
             maior passo de {step}% do caminho (quadro {step_frame}; média de {mean}%), um retraço \
             a cada {refresh} ms",
        )
        .replace("{motion}", &self.motion.name())
        .replace("{frames}", &self.frames.to_string())
        .replace(
            "{longest}",
            &format!("{:.1}", self.longest.as_secs_f64() * 1000.0),
        )
        .replace("{missed}", &self.missed.to_string())
        .replace("{unchanged}", &self.unchanged.to_string())
        .replace(
            "{draw}",
            &format!("{:.1}", self.longest_draw.as_secs_f64() * 1000.0),
        )
        .replace("{draw_frame}", &self.longest_draw_frame.to_string())
        .replace("{elements}", &ms(self.longest_draw_parts.elements))
        .replace("{render}", &ms(self.longest_draw_parts.render))
        .replace("{wait}", &ms(self.longest_draw_parts.wait))
        .replace("{pictures}", &ms(self.longest_draw_parts.parts[Part::Pictures as usize]))
        .replace("{rounded}", &ms(self.longest_draw_parts.parts[Part::Rounded as usize]))
        .replace("{capture}", &ms(self.longest_draw_parts.parts[Part::BlurCapture as usize]))
        .replace("{blur}", &ms(self.longest_draw_parts.parts[Part::Blur as usize]))
        .replace("{send}", &ms(self.longest_draw_parts.send))
        .replace(
            "{turn}",
            &format!("{:.1}", self.longest_turn.as_secs_f64() * 1000.0),
        )
        .replace("{step_frame}", &self.largest_step_frame.to_string())
        .replace("{step}", &format!("{:.1}", self.largest_step * 100.0))
        .replace("{mean}", &format!("{:.1}", self.mean_step() * 100.0))
        .replace(
            "{refresh}",
            &format!("{:.1}", self.refresh.as_secs_f64() * 1000.0),
        )
    }
}

/// An animation followed by a [`Pace`].
#[derive(Debug)]
struct Run<K> {
    key: K,
    paced: Paced,
    /// When its first frame was shown.
    first: Duration,
    /// When its last frame was shown and how much of its run was done in it.
    last: (Duration, f64),
}

impl<K> Run<K> {
    /// One more frame of it shown at `at`, with `done` of its run done if it is in it.
    fn shown_at(&mut self, at: Duration, refresh: Duration, done: Option<f64>, time: FrameTime) {
        let paced = &mut self.paced;
        if time.took() > SLOW {
            paced.slow.push((paced.frames + 1, time));
        }
        if time.took() > paced.longest_draw {
            paced.longest_draw = time.took();
            paced.longest_draw_frame = paced.frames + 1;
            paced.longest_draw_parts = time;
        }
        paced.longest_turn = paced.longest_turn.max(time.turn);
        let interval = at.saturating_sub(self.last.0);
        if paced.frames > 0 {
            paced.longest = paced.longest.max(interval);
            if let Some(done) = done {
                let step = (done - self.last.1).abs();
                if step > paced.largest_step {
                    paced.largest_step = step;
                    paced.largest_step_frame = paced.frames + 1;
                }
                paced.steps = (paced.steps.0 + step, paced.steps.1 + 1);
            }
        }
        paced.frames += 1;
        if !refresh.is_zero() {
            // a check that found nothing to draw lets a retrace pass with no frame
            let span = at.saturating_sub(self.first).as_secs_f64() / refresh.as_secs_f64();
            let shown = i64::from(paced.frames - 1 + paced.unchanged);
            paced.missed = (span.round() as i64 - shown).max(0) as u32;
        }
        self.last = (at, done.unwrap_or(self.last.1));
    }
}

/// The window animations of one monitor, frame by frame as they are shown: each says how it went
/// ([`Paced`]) on the frame it is no longer in, the one that shows it at rest or gone.
#[derive(Debug)]
pub struct Pace<K> {
    running: Vec<Run<K>>,
    /// How long the frame shown next took to draw, and from the retrace read before it to its
    /// sending to the card.
    took: FrameTime,
}

impl<K> Default for Pace<K> {
    fn default() -> Self {
        Self {
            running: Vec::new(),
            took: FrameTime::default(),
        }
    }
}

impl<K: PartialEq + Clone> Pace<K> {
    /// Where the time of the frame shown next went.
    pub fn drew(&mut self, time: FrameTime) {
        self.took = time;
    }

    /// A frame was shown at `at` on a monitor that retraces every `refresh`, with `shown`: each
    /// animation in it, with the part of its run done. Returns those it no longer has.
    pub fn presented(&mut self, at: Duration, refresh: Duration, shown: &[(K, Motion, f64)]) -> Vec<Paced> {
        let mut ended = Vec::new();
        let mut running = std::mem::take(&mut self.running);
        for (key, motion, done) in shown {
            let new = Run {
                key: key.clone(),
                paced: Paced {
                    motion: *motion,
                    frames: 0,
                    longest: Duration::ZERO,
                    missed: 0,
                    unchanged: 0,
                    longest_draw: Duration::ZERO,
                    longest_draw_frame: 0,
                    longest_draw_parts: FrameTime::default(),
                    slow: Vec::new(),
                    longest_turn: Duration::ZERO,
                    largest_step: 0.0,
                    largest_step_frame: 0,
                    steps: (0.0, 0),
                    refresh,
                },
                first: at,
                last: (at, *done),
            };
            let index = running
                .iter()
                .position(|r| r.key == *key && r.paced.motion == *motion);
            let mut run = index.map_or(new, |index| running.swap_remove(index));
            run.shown_at(at, refresh, Some(*done), self.took);
            // at its end: the next frame may come long after, once something changes
            if *done < 1.0 {
                self.running.push(run);
            } else {
                ended.push(run.paced);
            }
        }
        // the frame shows them at rest or gone
        for mut run in running {
            run.shown_at(at, refresh, None, self.took);
            ended.push(run.paced);
        }
        ended
    }

    /// A check found nothing to draw while `shown` ran.
    pub fn unchanged(&mut self, shown: &[(K, Motion, f64)]) {
        for run in &mut self.running {
            if shown
                .iter()
                .any(|(key, motion, _)| *key == run.key && *motion == run.paced.motion)
            {
                run.paced.unchanged += 1;
            }
        }
    }
}

impl State {
    /// What `window`'s animation does at `now` and the part of its run done then, if it
    /// animates.
    pub(crate) fn window_motion(&self, window: &WindowElement, now: Duration) -> Option<(Motion, f64)> {
        if let Some(c) = self.closings.iter().find(|c| c.window == *window) {
            return Some((
                Motion::Close,
                c.progress.done(self.animation_duration(CLOSING), now),
            ));
        }
        if let Some(m) = self.minimizings.iter().find(|m| m.window == *window) {
            let motion = if m.going() {
                Motion::Minimise
            } else {
                Motion::Restore
            };
            return Some((motion, m.progress.done(self.animation_duration(MINIMIZING), now)));
        }
        if let Some(opens) = self.openings.iter().find(|o| o.window == *window) {
            return Some((
                Motion::Open,
                elapsed(opens.start?, self.animation_duration(OPENING), now),
            ));
        }
        let moves = self.movings.iter().find(|m| m.window == *window)?;
        Some((
            Motion::Move,
            elapsed(moves.start, self.animation_duration(MOVING), now),
        ))
    }

    /// How opaque the picture of `window` as it was before its glide is at `now`; `None` for
    /// one that glides live, or does not glide.
    fn glide_fade(&self, window: &WindowElement, now: Duration) -> Option<f64> {
        let moves = self.movings.iter().find(|m| m.window == *window && m.resized)?;
        let done = elapsed(moves.start, self.animation_duration(MOVING), now);
        Some(moves.faded * (1.0 - done))
    }

    /// `window` glides to another size: what is kept of it as it was drawn is its picture
    /// before the glide, not the one a closing or a minimising one leaves.
    pub(crate) fn glides_resized(&self, window: &WindowElement) -> bool {
        self.movings.iter().any(|m| m.window == *window && m.resized)
    }

    /// Where `window`, gliding to its new place in its layout, has its title bar and content
    /// at `now`, in the space, and whether it is drawn as its picture; `None` once it is there.
    fn gliding(&self, window: &WindowElement, now: Duration) -> Option<(Rectangle<f64, Logical>, bool)> {
        let moves = self.movings.iter().find(|m| m.window == *window)?;
        let done = elapsed(moves.start, self.animation_duration(MOVING), now);
        let place = self.space.element_location(window)?;
        let live = Rectangle::new(place, window.geometry().size).to_f64();
        let rest = |rect| Picture { rect, alpha: 1.0 };
        let on_the_way = Picture::between(rest(moves.from), rest(live), Curve::MOVEMENT.at(done));
        (done < 1.0).then_some((on_the_way.rect, moves.resized))
    }

    /// How far from its place `window` is drawn live at `now`, in whole pixels, while it glides
    /// there without changing size; `None` when it does not.
    pub(crate) fn glide_shift(&self, window: &WindowElement, now: Duration) -> Option<Point<i32, Logical>> {
        let (rect, resized) = self.gliding(window, now)?;
        let place = self.space.element_location(window)?;
        (!resized).then(|| rect.loc.to_i32_round() - place)
    }

    /// `window`, drawn as `before` says, was put in the rectangle a change of its layout gave
    /// it: unless nothing animates, it glides there from how it was drawn, also from halfway
    /// through an earlier glide. One opening or coming back from its icon goes on as it was.
    pub(crate) fn window_glides(&mut self, window: &WindowElement, before: Option<Shown>) {
        let (Some(now), Some((before, _)), Some(tile)) = (self.clock.now(), before, window.tile()) else {
            return;
        };
        let busy = self.openings.iter().any(|o| o.window == *window)
            || self.minimizings.iter().any(|m| m.window == *window);
        if busy || self.animation_duration(MOVING).is_zero() {
            return;
        }
        // halfway through another glide, its picture as it was goes on fading from there
        let faded = self.glide_fade(window, now).unwrap_or(1.0);
        self.movings.retain(|m| m.window != *window);
        let (from, to) = (before.rect, tile.to_f64());
        let near = |a: f64, b: f64| (a - b).abs() < 0.5;
        let resized = !near(from.size.w, to.size.w) || !near(from.size.h, to.size.h);
        if resized || !near(from.loc.x, to.loc.x) || !near(from.loc.y, to.loc.y) {
            let above = self.space.elements().skip_while(|w| *w != window).nth(1).cloned();
            self.movings.push(Moving {
                window: window.clone(),
                from,
                start: now,
                resized,
                above,
                faded,
            });
            self.redraw_queued = true;
        }
    }
}

/// The namespace of the Koema Shell's Avisos.
const NOTICE: &str = "koema-notification";

/// Whether the Painel `layer` opens from a Widget of the Ilha: the Ilha is at the top of the
/// monitor, the Barra de Tarefas at the bottom, and a Painel hangs from the edge of its bar.
fn from_the_island(layer: &LayerSurface) -> bool {
    layer.cached_state().anchor.contains(Anchor::TOP)
}

impl State {
    /// How long an animation of `base` lasts: `base` over the speed of `[motion]`, times the
    /// `[animations]` factor of `koema-comp.toml`; zero when either is off, the level is none or
    /// Menos movimento is on (the more restrictive wins, and none of them changes what is stored).
    pub(crate) fn animation_duration(&self, base: Duration) -> Duration {
        let animations = &self.config.animations;
        let motion = self.motion();
        let factor = if animations.enabled {
            animations.duration_factor * motion.duration_factor()
        } else {
            0.0
        };
        base.mul_f64(factor)
    }

    /// The level and the speed in force: `[motion]`, with Menos movimento over it.
    pub(crate) fn motion(&self) -> ConfiguredMotion {
        self.appearance
            .motion
            .in_force(self.appearance.accessibility.reduce_motion)
    }

    /// A new window was mapped: it will open in place once its first content comes (see
    /// [`window_committed`](Self::window_committed)).
    pub(crate) fn window_opens(&mut self, window: &WindowElement) {
        if self.clock != Clock::Off {
            self.openings.push(Opening {
                window: window.clone(),
                start: None,
                from: None,
            });
        }
    }

    /// `window` activated with `token`, one the Koema Shell asked for to launch an app: if it
    /// has not drawn yet, it will grow from what was clicked to launch it. GTK 4 and Qt 6 apps
    /// activate so between making their window and drawing it; one already drawn is the window
    /// a single-instance app had open, and comes with no opening.
    pub(crate) fn window_launched(&mut self, window: &WindowElement, token: &str) {
        let waiting = self
            .openings
            .iter()
            .position(|o| o.window == *window && o.start.is_none());
        if let Some(index) = waiting {
            let from = self.take_launch_origin(token).map(|at| at.to_f64());
            // as minimising: from another monitor's icon it would grow across the screen
            let own = self.output_of(&self.root_of(window));
            let from = from.filter(|at| {
                let centre = at.loc + at.size.downscale(2.0);
                self.space.output_under(centre).next() == own.as_ref()
            });
            self.openings[index].from = from;
        }
    }

    /// `window`'s surface was committed: if it was waiting to open and now has content, it
    /// opens from now on. An app maps its window before it draws it, sometimes long before.
    pub(crate) fn window_committed(&mut self, window: &WindowElement) {
        let now = self.clock.now();
        let Some(Opening { start, .. }) = self.openings.iter_mut().find(|o| o.window == *window) else {
            return;
        };
        let drawn = window
            .wl_surface()
            .and_then(|surface| with_renderer_surface_state(&surface, |s| s.buffer().is_some()))
            .unwrap_or(false);
        if start.is_none() && drawn {
            *start = now;
        }
    }

    /// Where and how `window` is drawn at `now`, if it is animating; `None` once it is at rest,
    /// from the frame its animation ends at on.
    ///
    /// In the space it is drawn moved along with its Área while the Áreas slide, so its place
    /// is given unmoved and what stays still, its icon, moved back; a window of another Área
    /// still in sight is given where it is drawn.
    pub(crate) fn window_picture(&self, window: &WindowElement, now: Duration) -> Option<Picture> {
        let back = self.minimizings.iter().find(|m| m.window == *window);
        let opens = self.openings.iter().find(|o| o.window == *window);
        if back.is_none() && opens.is_none() {
            // gliding to another size; the Áreas' slide moves what draws it along
            let (rect, resized) = self.gliding(window, now)?;
            // under its picture as it was: one that shows through (`transparent_unfocused`)
            // comes in as that one goes, so the two together are as opaque as the window is
            let over = self.glide_fade(window, now).unwrap_or(0.0);
            let opacity = f64::from(self.tiling_opacity(window));
            let alpha = if opacity < 1.0 {
                (1.0 - over) / (1.0 - over * opacity)
            } else {
                1.0
            };
            return resized.then_some(Picture { rect, alpha });
        }
        let at = self.drawn_location(window, now)?;
        let live = Rectangle::new(at, window.geometry().size).to_f64();
        let picture = match (back, opens) {
            (Some(back), _) => {
                let shown = back.progress.at(self.animation_duration(MINIMIZING), now);
                let done = back.progress.done(self.animation_duration(MINIMIZING), now);
                // coming back with no icon is an entry, as a window opening in place is
                let own = match back.target {
                    None if !back.going() => opening(live, shown),
                    target => minimizing(live, target, shown),
                };
                (shown < 1.0).then(|| handed(back.handover, own, done))
            }
            (None, Some(opens)) => {
                let elapsed = elapsed(opens.start?, self.animation_duration(OPENING), now);
                (elapsed < 1.0).then(|| match opens.from {
                    // as a Painel grows from its button
                    Some(clicked) => panel(live, clicked, elapsed),
                    None => opening(live, elapsed),
                })
            }
            (None, None) => None,
        }?;
        let moved = match self.space.element_location(window) {
            Some(place) => (at - place).to_f64(),
            None => Point::default(),
        };
        Some(Picture {
            rect: Rectangle::new(picture.rect.loc - moved, picture.rect.size),
            ..picture
        })
    }

    /// Where `window`'s title bar's top left corner is drawn at `now`: in the space, at its
    /// place moved along with its Área while the Áreas slide; out of it, where a slide shows it.
    pub(crate) fn drawn_location(
        &self,
        window: &WindowElement,
        now: Duration,
    ) -> Option<Point<i32, Logical>> {
        if let Some(place) = self.space.element_location(window) {
            let output = self.output_of(&self.root_of(window));
            let sliding = output.and_then(|output| self.sliding(&output, now));
            return Some(place + sliding.map_or_else(Point::default, |s| s.shift_of(window)));
        }
        // one just closed too, which its closing then starts from
        let mut sliding = (self.slides.keys()).filter_map(|output| self.slid(output, now, true));
        sliding.find_map(|s| {
            let mut drawn = s.fullscreen.into_iter().chain(s.others);
            drawn.find(|(w, _)| w == window).map(|(_, at)| at)
        })
    }

    /// The window of an Área out of the space, but shown by its slide, that `matches`.
    pub(crate) fn window_in_sight(&self, matches: impl Fn(&WindowElement) -> bool) -> Option<WindowElement> {
        let now = self.clock.now()?;
        let mut sliding = (self.slides.keys()).filter_map(|output| self.slid(output, now, true));
        sliding.find_map(|s| {
            let mut drawn = s.fullscreen.into_iter().chain(s.others);
            drawn.find(|(w, _)| matches(w)).map(|(w, _)| w)
        })
    }

    /// How `window`, alive, is drawn at `now`, as the frame at `now` draws it: its picture, in
    /// the space, and its Gênio; `None` when it is not drawn.
    pub(crate) fn window_shown(&self, window: &WindowElement, now: Duration) -> Option<Shown> {
        let geometry = window.geometry();
        let bbox = window.bbox();
        let whole = Rectangle::new(bbox.loc - geometry.loc, bbox.size);
        let genie = |picture: Picture| (picture, self.window_genie(window, whole, now));
        let frozen = self.closings.iter().any(|c| c.window == *window)
            || self.minimizings.iter().any(|m| m.window == *window && m.going());
        if frozen {
            return self.frozen_picture(window, geometry.size, now).map(genie);
        }
        let at = self.drawn_location(window, now)?;
        let Some(picture) = self.window_picture(window, now) else {
            let at = at + self.glide_shift(window, now).unwrap_or_default();
            let rect = Rectangle::new(at, geometry.size).to_f64();
            return Some((Picture { rect, alpha: 1.0 }, None));
        };
        let moved = match self.space.element_location(window) {
            Some(place) => (at - place).to_f64(),
            None => Point::default(),
        };
        let rect = Rectangle::new(picture.rect.loc + moved, picture.rect.size);
        Some(genie(Picture { rect, ..picture }))
    }

    /// The animation of `window` that just started at `now` starts from `before`, how it was
    /// drawn then, unless it starts so already: along the same path turned around, or from at
    /// rest.
    fn hand_over(&mut self, window: &WindowElement, before: Option<Shown>, now: Duration) {
        let (Some(before), Some(after)) = (before, self.window_shown(window, now)) else {
            return;
        };
        if same(&before, &after) {
            return;
        }
        let handover = Some(Handover {
            picture: before.0,
            genie: before.1.filter(|g| g.way > 0.0),
            size: window.geometry().size.to_f64(),
        });
        if let Some(closing) = self.closings.iter_mut().find(|c| c.window == *window) {
            closing.handover = handover;
        } else if let Some(m) = self.minimizings.iter_mut().find(|m| m.window == *window) {
            m.handover = handover;
        }
    }

    /// `window` closes: unless nothing animates or it is not drawn, its picture will be drawn
    /// where it is, from how it is drawn: from where its opening in place got to, its way back,
    /// and from any other animation's picture, leaving it. An X11 menu just goes, and so does a
    /// window never drawn.
    pub(crate) fn window_closes(&mut self, window: &WindowElement) {
        let Some(now) = self.clock.now() else {
            return;
        };
        let Some(location) = self.drawn_location(window, now) else {
            return;
        };
        if window.is_override_redirect() || self.animation_duration(CLOSING).is_zero() {
            return;
        }
        let from = match self.openings.iter().find(|o| o.window == *window) {
            Some(Opening {
                start: Some(start),
                from: None,
                ..
            }) => elapsed(*start, self.animation_duration(OPENING), now),
            Some(Opening { start: None, .. }) => return,
            _ => 1.0,
        };
        let before = self.window_shown(window, now);
        self.movings.retain(|m| m.window != *window);
        let flying = self.to_or_from_icon(window);
        // one coming back from its icon no longer does
        self.minimizings.retain(|m| m.window != *window);
        let above = self.space.elements().skip_while(|w| *w != window).nth(1).cloned();
        self.closings.push(Closing {
            window: window.clone(),
            location,
            above,
            progress: Progress {
                from,
                to: 0.0,
                start: now,
            },
            handover: None,
            flying,
        });
        self.hand_over(window, before, now);
    }

    /// `window` minimises: unless nothing animates, its picture goes from how it is drawn
    /// toward its icon, or, if it was coming back, turns around from where it got to.
    pub(crate) fn window_minimizes(&mut self, window: &WindowElement) {
        let Some(now) = self.clock.now() else {
            return;
        };
        let Some(location) = self.drawn_location(window, now) else {
            return;
        };
        let duration = self.animation_duration(MINIMIZING);
        if duration.is_zero() {
            return;
        }
        let before = self.window_shown(window, now);
        self.movings.retain(|m| m.window != *window);
        let above = self.space.elements().skip_while(|w| *w != window).nth(1).cloned();
        let (target, progress) = match self.minimizings.iter().position(|m| m.window == *window) {
            Some(index) => {
                let back = self.minimizings.swap_remove(index);
                (back.target, back.progress.toward(0.0, duration, now))
            }
            None => {
                let target = self.minimize_target(window).map(|r| r.to_f64());
                (
                    target,
                    Progress {
                        from: 1.0,
                        to: 0.0,
                        start: now,
                    },
                )
            }
        };
        self.minimizings.push(Minimizing {
            window: window.clone(),
            location,
            above,
            target,
            progress,
            handover: None,
        });
        self.hand_over(window, before, now);
    }

    /// The minimised `window` is back in the space: unless nothing animates, it grows from its
    /// icon to where it is, or, if it was still minimising, turns around from how it is drawn.
    pub(crate) fn window_restores(&mut self, window: &WindowElement) {
        let (Some(now), Some(location)) = (self.clock.now(), self.space.element_location(window)) else {
            return;
        };
        let duration = self.animation_duration(MINIMIZING);
        if duration.is_zero() {
            return;
        }
        // drawn only if still minimising: it is already in the space, but was not there
        let going = self.minimizings.iter().any(|m| m.window == *window);
        let before = going.then(|| self.window_shown(window, now)).flatten();
        let (target, progress) = match self.minimizings.iter().position(|m| m.window == *window) {
            Some(index) => {
                let going = self.minimizings.swap_remove(index);
                (going.target, going.progress.toward(1.0, duration, now))
            }
            None => {
                let target = self.minimize_target(window).map(|r| r.to_f64());
                (
                    target,
                    Progress {
                        from: 0.0,
                        to: 1.0,
                        start: now,
                    },
                )
            }
        };
        self.minimizings.push(Minimizing {
            window: window.clone(),
            location,
            above: None,
            target,
            progress,
            handover: None,
        });
        self.hand_over(window, before, now);
    }

    /// The windows out of the space still drawn as their pictures, closing or minimising, each
    /// with the window it stays behind.
    pub(crate) fn frozen_windows(&self) -> Vec<(WindowElement, Option<WindowElement>)> {
        let closing = self.closings.iter().map(|c| (c.window.clone(), c.above.clone()));
        let going = self.minimizings.iter().filter(|m| m.going());
        let gliding = self.movings.iter().filter(|m| m.resized);
        closing
            .chain(going.map(|m| (m.window.clone(), m.above.clone())))
            .chain(gliding.map(|m| (m.window.clone(), m.above.clone())))
            .collect()
    }

    /// The picture of `window`, one of [`frozen_windows`](Self::frozen_windows), at `now`, its
    /// title bar and content being `size`; `None` from the frame its animation ends at on.
    pub(crate) fn frozen_picture(
        &self,
        window: &WindowElement,
        size: Size<i32, Logical>,
        now: Duration,
    ) -> Option<Picture> {
        if let Some(closed) = self.closings.iter().find(|c| c.window == *window) {
            let duration = self.animation_duration(CLOSING);
            let shown = closed.progress.at(duration, now);
            let rect = Rectangle::new(closed.location, size).to_f64();
            let done = closed.progress.done(duration, now);
            return (shown > 0.0).then(|| handed(closed.handover, closing(rect, shown), done));
        }
        if let Some(alpha) = self.glide_fade(window, now) {
            // as it was, over the window drawn as it is, both filling the glide's rectangle
            let (rect, _) = self.gliding(window, now)?;
            return Some(Picture { rect, alpha });
        }
        let going = self.minimizings.iter().find(|m| m.window == *window)?;
        let duration = self.animation_duration(MINIMIZING);
        let shown = going.progress.at(duration, now);
        let rect = Rectangle::new(going.location, size).to_f64();
        let done = going.progress.done(duration, now);
        (shown > 0.0).then(|| handed(going.handover, minimizing(rect, going.target, shown), done))
    }

    /// The Gênio of `window` at `now`, `whole` its whole picture relative to its title bar's top
    /// left corner, while it minimises or comes back: with `[animations] minimize = "genie"`,
    /// above the low quality level and to an icon below its top. `None` when it shrinks. One
    /// that started from another picture goes from it; one closing that started funnelling
    /// straightens out.
    pub(crate) fn window_genie(
        &self,
        window: &WindowElement,
        whole: Rectangle<i32, Logical>,
        now: Duration,
    ) -> Option<Genie<Logical>> {
        if self.config.animations.minimize != Minimize::Genie || self.quality == Level::Low {
            return None;
        }
        let whole = whole.to_f64();
        let (own, handover, done) = match self.closings.iter().find(|c| c.window == *window) {
            Some(c) => {
                let h = c.handover?;
                let icon = h.genie?.icon;
                let duration = self.animation_duration(CLOSING);
                let shown = c.progress.at(duration, now);
                let picture = closing(Rectangle::new(c.location.to_f64(), h.size), shown);
                let window = whole_of(picture, whole, h.size);
                let own = Genie {
                    window,
                    icon,
                    way: 0.0,
                };
                (own, h, c.progress.done(duration, now))
            }
            None => {
                let m = self.minimizings.iter().find(|m| m.window == *window)?;
                // as the shrink: where it was while it goes, where it is drawn while it comes back
                let at = if m.going() {
                    m.location
                } else {
                    self.drawn_location(window, now)?
                };
                let duration = self.animation_duration(MINIMIZING);
                let shown = m.progress.at(duration, now);
                let rest = Rectangle::new(at.to_f64() + whole.loc, whole.size);
                let own = Genie::new(rest, m.target?, 1.0 - shown)?;
                let Some(h) = m.handover else {
                    return Some(own);
                };
                (own, h, m.progress.done(duration, now))
            }
        };
        let (from, bent) = match handover.genie {
            Some(g) => (g.window, g.way),
            None => (whole_of(handover.picture, whole, handover.size), 0.0),
        };
        let rect = |rect| Picture { rect, alpha: 1.0 };
        let way = mix(bent, own.way, done);
        // not bent, it is the picture, drawn as such: the same pixels as just before
        (way > 0.0).then(|| Genie {
            window: Picture::between(rect(from), rect(own.window), done).rect,
            icon: own.icon,
            way,
        })
    }

    /// `output` shows its Área de Trabalho at `to` instead of the one at `from`: unless nothing
    /// animates, its Áreas slide from where they are drawn, one sliding already going on from
    /// where it got to.
    /// `carried` are the windows carried along to it, which stay where they are drawn.
    pub(crate) fn workspace_slides(
        &mut self,
        output: &Output,
        from: usize,
        to: usize,
        carried: &[WindowElement],
    ) {
        let (Some(now), Some(geometry)) = (self.clock.now(), self.space.output_geometry(output)) else {
            return;
        };
        let duration = self.animation_duration(SLIDING);
        let before = self.slides.remove(output);
        if duration.is_zero() || from == to {
            return;
        }
        let Some(workspaces) = self.workspaces.get(output) else {
            return;
        };
        // where each Área and carried window is drawn now, by the slide going on
        let left = before.as_ref().map_or(0.0, |s| s.left(duration, now));
        let drawn = |id| Some(before.as_ref()?.lane(id)?.at(left));
        let place = |index: usize| (index as f64 - to as f64) * f64::from(geometry.size.w);
        let shown = drawn(workspaces.list[from].id).unwrap_or(0.0);
        // one not drawn yet, a new Área, comes along with the one shown before, as all do at rest
        let gap = shown - place(from);
        let areas = workspaces.list.iter().enumerate().map(|(index, workspace)| {
            let place = place(index);
            let gap = drawn(workspace.id).map_or(gap, |at| at - place);
            (workspace.id, Lane { place, gap })
        });
        let areas = areas.collect();
        let carried_before = |window: &WindowElement| {
            let still = &before.as_ref()?.still;
            still
                .iter()
                .find(|(w, _)| w == window)
                .map(|(_, lane)| lane.at(left))
        };
        // to the shown Área, from where they are drawn
        let mut still: Vec<_> = carried
            .iter()
            .map(|w| {
                (
                    w.clone(),
                    Lane {
                        place: 0.0,
                        gap: carried_before(w).unwrap_or(shown),
                    },
                )
            })
            .collect();
        // those carried before go on from where they got to, toward their Área's place
        for (window, lane) in before.iter().flat_map(|s| &s.still) {
            let index = workspaces
                .list
                .iter()
                .position(|workspace| workspace.hidden.iter().any(|(w, _)| w == window));
            let index = match index {
                Some(index) => index,
                None if self.space.elements().any(|w| w == window) => to,
                None => continue,
            };
            if !carried.contains(window) {
                let place = place(index);
                still.push((
                    window.clone(),
                    Lane {
                        place,
                        gap: lane.at(left) - place,
                    },
                ));
            }
        }
        self.slides.insert(
            output.clone(),
            Slide {
                areas,
                start: now,
                still,
            },
        );
    }

    /// `output`'s Áreas de Trabalho at `now`, while they slide; `None` from the frame their
    /// sliding ends at on.
    pub(crate) fn sliding(&self, output: &Output, now: Duration) -> Option<Sliding> {
        self.slid(output, now, false)
    }

    /// [`sliding`](Self::sliding), with the windows of the other Áreas no longer alive if
    /// `closed_too`.
    fn slid(&self, output: &Output, now: Duration, closed_too: bool) -> Option<Sliding> {
        let slide = self.slides.get(output)?;
        let duration = self.animation_duration(SLIDING);
        if elapsed(slide.start, duration, now) >= 1.0 {
            return None;
        }
        let geometry = self.space.output_geometry(output)?;
        let workspaces = self.workspaces.get(output)?;
        let left = slide.left(duration, now);
        let width = geometry.size.w;
        // an Área not there when it started, at its place
        let shift = |index: usize, id| {
            let place = f64::from((index as i32 - workspaces.visible as i32) * width);
            slide.lane(id).unwrap_or(Lane { place, gap: 0.0 }).shift(left)
        };
        let still: Vec<_> = (slide.still.iter())
            .map(|(w, lane)| (w.clone(), lane.shift(left)))
            .collect();
        let mut sliding = Sliding {
            shift: shift(workspaces.visible, workspaces.list[workspaces.visible].id),
            still,
            fullscreen: Vec::new(),
            others: Vec::new(),
        };
        for (index, workspace) in workspaces.list.iter().enumerate() {
            let shift = shift(index, workspace.id);
            if index == workspaces.visible || shift.x.abs() >= width {
                continue;
            }
            // as `show_workspace` would map them
            let windows: Vec<_> = workspace
                .hidden
                .iter()
                .filter(|(w, _)| (closed_too || w.alive()) && !w.is_override_redirect())
                .map(|(w, at)| {
                    let carried = sliding.still.iter().find(|(c, _)| c == w);
                    let shift = carried.map_or(shift, |(_, s)| *s);
                    (w.clone(), geometry.loc + *at + shift)
                })
                .collect();
            let mut windows = windows.into_iter().rev();
            let front = windows.next();
            let (fullscreen, others) = match front {
                Some(front) if front.0.is_fullscreen() => (Some(front), None),
                front => (None, front),
            };
            sliding.fullscreen.extend(fullscreen);
            sliding.others.extend(others.into_iter().chain(windows));
        }
        Some(sliding)
    }

    /// The Painel `layer` starts showing: unless nothing animates or the Koema Shell told no
    /// button for it, it grows from the button; from where the same button's Painel got to, if
    /// one is still closing into it, as a new surface or the same one shown again.
    pub(crate) fn panel_shows(&mut self, layer: &LayerSurface) {
        let surface = layer.wl_surface();
        let (Some(now), Some(button)) = (self.clock.now(), self.panel_origin(surface)) else {
            return;
        };
        let island = from_the_island(layer);
        let notice = layer.namespace() == NOTICE;
        let duration = self.animation_duration(if island { ISLAND_PANEL } else { PANEL });
        if duration.is_zero() {
            return;
        }
        let button = button.to_f64();
        // a Painel opened again takes over its own closing; an Aviso, and a Painel opening where an
        // Aviso goes back, do not: they are not the same surface coming back
        let closing = (self.panels.iter()).position(|p| p.gone && p.button == button && !p.notice && !notice);
        let (progress, turned) = match closing.map(|index| self.panels.swap_remove(index)) {
            // from where the closing one got to, on its own clock
            Some(closing) => {
                let progress = closing.progress.toward(1.0, self.panel_duration(&closing), now);
                let moving = progress.from > 0.0;
                (progress, moving.then(|| Box::new((closing, now))))
            }
            None => (
                Progress {
                    from: 0.0,
                    to: 1.0,
                    start: now,
                },
                None,
            ),
        };
        self.panels.retain(|p| p.surface != *surface);
        self.panels.push(Panel {
            surface: surface.clone(),
            button,
            gone: false,
            progress,
            island,
            notice,
            turned,
        });
    }

    /// The Painel `layer`, which was showing, stops: unless nothing animates, its picture goes
    /// back into its button from where it is, its opening turned around if still opening.
    pub(crate) fn panel_hides(&mut self, layer: &LayerSurface) {
        let surface = layer.wl_surface();
        let Some(now) = self.clock.now() else {
            return;
        };
        let shown = self.panels.iter().position(|p| p.surface == *surface);
        let shown = shown.map(|index| self.panels.swap_remove(index));
        let island = shown
            .as_ref()
            .map_or_else(|| from_the_island(layer), |panel| panel.island);
        let duration = self.animation_duration(if island { ISLAND_PANEL_CLOSING } else { PANEL });
        let notice = layer.namespace() == NOTICE;
        let button = match &shown {
            Some(panel) => Some(panel.button),
            None => self.panel_origin(surface).map(|r| r.to_f64()),
        };
        let Some(button) = button else {
            return;
        };
        if duration.is_zero() {
            return;
        }
        let (progress, turned) = match shown {
            // from where the opening one got to, on its own clock
            Some(opening) => {
                let progress = opening.progress.toward(0.0, self.panel_duration(&opening), now);
                let moving = progress.from < 1.0;
                (progress, moving.then(|| Box::new((opening, now))))
            }
            None => (
                Progress {
                    from: 1.0,
                    to: 0.0,
                    start: now,
                },
                None,
            ),
        };
        self.panels.push(Panel {
            surface: surface.clone(),
            button,
            gone: true,
            progress,
            island,
            notice,
            turned,
        });
    }

    /// Where and how the Painel of `surface` is drawn at `now`, `rect` its place on the screen
    /// (its live one while it shows, where it was last drawn once gone): `None` at rest, from the
    /// frame its opening ends at on, and once gone from the frame its closing ends at on. And
    /// whether it is a Painel of the Ilha, whose picture is the shape that reveals its content
    /// (see [`revealed`]) and not the content stretched.
    pub(crate) fn panel_picture(
        &self,
        surface: &WlSurface,
        rect: Rectangle<f64, Logical>,
        now: Duration,
    ) -> Option<(Picture, bool)> {
        let p = self.panels.iter().find(|p| p.surface == *surface)?;
        let shown = p.progress.at(self.panel_duration(p), now);
        let moving = if p.gone { shown > 0.0 } else { shown < 1.0 };
        moving.then(|| (self.panel_drawn(p, rect, now), p.island))
    }

    /// How `p` is drawn at `now`, `rect` its place: along its own way, from the picture it had
    /// when it turned around if it did.
    fn panel_drawn(&self, p: &Panel, rect: Rectangle<f64, Logical>, now: Duration) -> Picture {
        let duration = self.panel_duration(p);
        let shown = p.progress.at(duration, now);
        let opening = !p.gone;
        let own = match p.island {
            true => island_panel_with(rect, p.button, shown, opening, self.motion().bounces()),
            false if opening => panel(rect, p.button, shown),
            false => panel_closing(rect, p.button, shown),
        };
        match &p.turned {
            Some(before) => {
                let (was, at) = &**before;
                Picture::between(
                    self.panel_drawn(was, rect, *at),
                    own,
                    p.progress.done(duration, now),
                )
            }
            None => own,
        }
    }

    /// How long `panel`'s opening, or its closing once gone, takes.
    fn panel_duration(&self, panel: &Panel) -> Duration {
        self.animation_duration(match (panel.island, panel.gone) {
            (false, _) => PANEL,
            (true, false) => ISLAND_PANEL,
            (true, true) => ISLAND_PANEL_CLOSING,
        })
    }

    /// The Painéis gone but still drawn as their pictures.
    pub(crate) fn closed_panels(&self) -> Vec<WlSurface> {
        let gone = self.panels.iter().filter(|p| p.gone);
        gone.map(|p| p.surface.clone()).collect()
    }

    /// How many Painéis are growing from their buttons or closing back into them.
    pub fn animating_panels(&self) -> usize {
        self.panels.len()
    }

    /// How many windows are gliding to their new place in a layout.
    pub fn gliding_windows(&self) -> usize {
        self.movings.len()
    }

    /// How many closed windows are still drawn as their pictures.
    pub fn closing_windows(&self) -> usize {
        self.closings.len()
    }

    /// How many windows are minimising or coming back.
    pub fn minimizing_windows(&self) -> usize {
        self.minimizings.len()
    }

    /// Whether `window`, while it animates, goes to or comes from an icon or what was clicked to
    /// launch it: its picture is then drawn in front of the Top layers, the bar among them.
    pub(crate) fn to_or_from_icon(&self, window: &WindowElement) -> bool {
        // one closed on its way closes from there, its opening not yet forgotten
        if let Some(closing) = self.closings.iter().find(|c| c.window == *window) {
            return closing.flying;
        }
        self.minimizings
            .iter()
            .any(|m| m.window == *window && m.target.is_some())
            || self
                .openings
                .iter()
                .any(|o| o.window == *window && o.from.is_some())
    }

    /// Forgets the animations that are over and those of windows that left the screen by other
    /// means (closed, minimised, on an Área de Trabalho not shown): shown again, they are at
    /// rest. So too the Áreas' slides that are over.
    pub(crate) fn forget_animations(&mut self) {
        let now = self.clock.now();
        // an X11 window's first content may come before the window is tied to its surface,
        // and then that commit was not seen as the window's: it opens from now
        for opening in self.openings.iter_mut().filter(|o| o.start.is_none()) {
            let surface = opening.window.x11_surface().and_then(|x11| x11.wl_surface());
            let drawn = surface
                .is_some_and(|s| with_renderer_surface_state(&s, |s| s.buffer().is_some()) == Some(true));
            if drawn {
                opening.start = now;
            }
        }
        // the windows of an Área sliding out of sight are still drawn, and so animate on
        let in_sight: Vec<WindowElement> = now.map_or_else(Vec::new, |now| {
            let sliding = self.slides.keys().filter_map(|output| self.sliding(output, now));
            let drawn = sliding.flat_map(|s| s.fullscreen.into_iter().chain(s.others));
            drawn.map(|(w, _)| w).collect()
        });
        let duration = self.animation_duration(OPENING);
        let space = &self.space;
        let drawn =
            |window: &WindowElement| space.elements().any(|w| w == window) || in_sight.contains(window);
        self.openings.retain(|Opening { window, start, .. }| {
            let over = match (now, start) {
                (Some(now), Some(start)) => elapsed(*start, duration, now) >= 1.0,
                (Some(_), None) => false,
                (None, _) => true,
            };
            !over && drawn(window)
        });
        let duration = self.animation_duration(MOVING);
        self.movings
            .retain(|m| now.is_some_and(|now| elapsed(m.start, duration, now) < 1.0) && drawn(&m.window));
        let duration = self.animation_duration(CLOSING);
        self.closings
            .retain(|c| now.is_some_and(|now| c.progress.at(duration, now) > 0.0));
        let duration = self.animation_duration(MINIMIZING);
        self.minimizings.retain(|m| {
            let Some(shown) = now.map(|now| m.progress.at(duration, now)) else {
                return false;
            };
            // one shown or hidden again by other means is at rest
            if m.going() {
                shown > 0.0 && !space.elements().any(|w| *w == m.window)
            } else {
                shown < 1.0 && drawn(&m.window)
            }
        });
        let duration = self.animation_duration(SLIDING);
        self.slides
            .retain(|_, s| now.is_some_and(|now| elapsed(s.start, duration, now) < 1.0));
        let durations = (
            self.animation_duration(PANEL),
            self.animation_duration(ISLAND_PANEL),
            self.animation_duration(ISLAND_PANEL_CLOSING),
        );
        self.panels.retain(|p| {
            let duration = match (p.island, p.gone) {
                (false, _) => durations.0,
                (true, false) => durations.1,
                (true, true) => durations.2,
            };
            let Some(shown) = now.map(|now| p.progress.at(duration, now)) else {
                return false;
            };
            // one whose surface went without hiding first, as when the shell falls, just goes
            if p.gone {
                shown > 0.0
            } else {
                shown < 1.0 && p.surface.alive()
            }
        });
    }
}
