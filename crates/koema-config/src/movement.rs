//! The Regra de movimento: the times and the curve every animation of the KoemaDE takes, in one
//! place. Koema Comp's animations read these constants; the Temas' and the Painel de Configurações'
//! CSS write the same numbers (a test compares them with the identity's tokens, which they are).
//!
//! Each animation of the desktop is one of the four times, by what it does:
//!
//! | time | what |
//! |---|---|
//! | [`FAST`] 83 ms | a highlight on hover and on click |
//! | [`NORMAL`] 167 ms | a window closing, windows gliding to their place in a layout, a Painel of the Ilha closing, the Marcador de aplicativo aberto of the Barra de Tarefas changing its width and colour |
//! | [`SLOW`] 250 ms | a window opening or minimising, a Painel opening from the Barra de Tarefas, the Áreas de Trabalho sliding |
//! | [`ENTRY`] 333 ms | a Painel opening from a Widget of the Ilha |
//!
//! Something entering moves along [`CURVE`], which never passes its target. Something leaving
//! moves along [`EXIT`], which already moves in the first frame and speeds up until it is gone;
//! it does not pass its end either. The one exception is [`BOUNCE`]: a Painel opening from a
//! Widget of the Ilha may pass its size a little before settling.

use std::time::Duration;

/// A highlight on hover and on click.
pub const FAST: Duration = Duration::from_millis(83);
/// The usual time for something to move.
pub const NORMAL: Duration = Duration::from_millis(167);
/// Something large or far moving.
pub const SLOW: Duration = Duration::from_millis(250);
/// Something entering.
pub const ENTRY: Duration = Duration::from_millis(333);

/// A CSS `cubic-bezier(x1, y1, x2, y2)`.
pub type Bezier = (f64, f64, f64, f64);

/// The curve of the identity: `cubic-bezier(0, 0, 0, 1)`, fast at the start and slow to rest.
pub const CURVE: Bezier = (0.0, 0.0, 0.0, 1.0);

/// The curve of a Painel opening from a Widget of the Ilha: [`CURVE`] with its last ordinate
/// raised, so it passes its target by about 4.5% at three quarters of the time and settles at the
/// end. The only curve of the desktop that passes its target.
pub const BOUNCE: Bezier = (0.0, 0.0, 0.0, 1.3);

/// The same curve as CSS writes it.
pub const CURVE_CSS: &str = "cubic-bezier(0, 0, 0, 1)";

/// The curve of something leaving: `cubic-bezier(0.4, 0.2, 0.8, 0.5)`. [`CURVE`] played backwards
/// starts almost still, so a closing Painel looked frozen for its first three frames at 60 Hz.
/// This one starts at half the average speed (about 5% of the way in the first frame of a
/// 167 ms closing, 3.4% of a 250 ms one) and speeds up to two and a half times the average. It is
/// used as a CSS timing function is, from the start of the leaving: the fraction of the way gone
/// is the curve of the fraction of the time that has passed.
pub const EXIT: Bezier = (0.4, 0.2, 0.8, 0.5);

/// [`EXIT`] as CSS writes it.
pub const EXIT_CSS: &str = "cubic-bezier(0.4, 0.2, 0.8, 0.5)";

/// A CSS `cubic-bezier(x1, y1, x2, y2)` from (0, 0) to (1, 1). With both ordinates between 0 and
/// 1 the progress never goes back nor past the target: no bounce. [`at`](Self::at) keeps it so
/// whatever the ordinates; only [`at_free`](Self::at_free) lets a curve pass its target, and only
/// the [`BOUNCE`](Self::BOUNCE) of a Painel opening from the Ilha uses it. Entering moves along
/// [`MOVEMENT`](Self::MOVEMENT), leaving along [`EXIT`](Self::EXIT).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl Curve {
    const fn of((x1, y1, x2, y2): Bezier) -> Curve {
        Curve { x1, y1, x2, y2 }
    }

    /// The curve of the Regra de movimento, fast at the start and slow to rest: CSS
    /// `cubic-bezier(0, 0, 0, 1)`.
    pub const MOVEMENT: Curve = Curve::of(CURVE);

    /// The curve of a Painel opening from a Widget of the Ilha: it passes its target by a few
    /// percent and settles ([`BOUNCE`]).
    pub const BOUNCE: Curve = Curve::of(BOUNCE);

    /// The curve of something leaving: it moves in the first frame and speeds up until it is
    /// gone ([`EXIT`]). See [`at_leaving`](Self::at_leaving).
    pub const EXIT: Curve = Curve::of(EXIT);

    /// Starts and ends slowly, the same run either way: CSS `cubic-bezier(0.4, 0, 0.6, 1)`.
    pub const EASE_IN_OUT: Curve = Curve {
        x1: 0.4,
        y1: 0.0,
        x2: 0.6,
        y2: 1.0,
    };

    /// The progress, 0 to 1, once the fraction `x` of the time has passed; `x` is clamped to 0
    /// to 1, and so is the progress.
    pub fn at(self, x: f64) -> f64 {
        self.at_free(x).clamp(0.0, 1.0)
    }

    /// How far along something leaving is, 1 at rest to 0 gone, when `shown` of its way is left,
    /// which the clock takes from 1 to 0 at a steady pace: the part gone is the curve of the
    /// part of the time that has passed, `at(1 - shown)`, as a CSS timing function runs.
    pub fn at_leaving(self, shown: f64) -> f64 {
        1.0 - self.at(1.0 - shown)
    }

    /// The same, but the progress may pass 1 (and go under 0) where the curve's ordinates do:
    /// exactly 0 at 0 and exactly 1 from 1 on. For the curves that bounce; the rest use [`at`](Self::at).
    pub fn at_free(self, x: f64) -> f64 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let bezier = |p1: f64, p2: f64, t: f64| {
            let u = 1.0 - t;
            3.0 * p1 * u * u * t + 3.0 * p2 * u * t * t + t * t * t
        };
        // x(t) only rises when x1 and x2 are between 0 and 1: halving finds the t of x
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..48 {
            let mid = (low + high) / 2.0;
            if bezier(self.x1, self.x2, mid) < x {
                low = mid;
            } else {
                high = mid;
            }
        }
        bezier(self.y1, self.y2, (low + high) / 2.0)
    }
}

/// Of the time a Painel of the Ilha takes to open, how much its width takes to grow, from the
/// start; its height starts [`HEIGHT_FROM`] in and takes the rest.
pub const WIDTH_SPAN: f64 = 0.7;
pub const HEIGHT_FROM: f64 = 0.1;

/// How far a Painel of the Ilha has grown, as a fraction of the way from its Widget's size (0) to
/// its own (1), in the width and in the height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Growth {
    pub width: f64,
    pub height: f64,
}

/// A Painel of the Ilha `shown` of the way from its Widget (0) to at rest (1) on a clock that goes
/// steadily: the width grows first and the height after it, each in its own part of the time.
/// `opening` it follows [`Curve::BOUNCE`] when `bounce`, and passes its size by a few percent
/// before it settles, or else [`Curve::MOVEMENT`], which never passes it; closing it is the same
/// way back along [`Curve::EXIT`], with no bounce either way. The compositor draws it and the
/// preview of the Painel de Configurações draws it, from this.
pub fn island_growth(shown: f64, opening: bool, bounce: bool) -> Growth {
    let part = |from: f64, span: f64| {
        let x = (shown - from) / span;
        match (opening, bounce) {
            (true, true) => Curve::BOUNCE.at_free(x),
            (true, false) => Curve::MOVEMENT.at(x),
            (false, _) => Curve::EXIT.at_leaving(x),
        }
    };
    Growth {
        width: part(0.0, WIDTH_SPAN),
        height: part(HEIGHT_FROM, 1.0 - HEIGHT_FROM),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_are_the_identitys() {
        assert_eq!(
            [FAST, NORMAL, SLOW, ENTRY].map(|time| time.as_millis()),
            [83, 167, 250, 333]
        );
        assert_eq!(CURVE_CSS, "cubic-bezier(0, 0, 0, 1)");
        assert_eq!(CURVE, (0.0, 0.0, 0.0, 1.0));
    }

    #[test]
    fn the_exit_curve_and_its_css_say_the_same_numbers_and_never_pass_the_end() {
        let (x1, y1, x2, y2) = EXIT;
        assert_eq!(EXIT_CSS, format!("cubic-bezier({x1}, {y1}, {x2}, {y2})"));
        // both ordinates and abscissas in 0 to 1: the progress only rises and stops at its end
        assert!([x1, y1, x2, y2].iter().all(|n| (0.0..=1.0).contains(n)));
    }
}
