//! How the option a search led to shows where it is: it blinks once. With "Menos movimento" (GTK
//! with its animations off) a blink would be a flash, so the option is highlighted, still, for a
//! while instead. The classes are painel.css's, and a test keeps `lasts` with the keyframes there.

use std::time::Duration;

use koema_config::movement::{ENTRY, NORMAL};

/// The style class the line gets, and how long it keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blink {
    pub class: &'static str,
    pub lasts: Duration,
}

/// How long the still highlight stays: long enough to find the line with the eyes, short enough
/// not to look like the line's own state.
pub const STILL: Duration = Duration::from_secs(2);

/// The highlight of a line, given whether GTK animates and the speed of the animations. Animated,
/// the highlight is up in `NORMAL`, held for `ENTRY` and out in `ENTRY`, the times of the Regra
/// de movimento, over the speed as `painel.css` is (see `css_in`); the keyframes there have those
/// three parts.
pub fn of(animations: bool, speed: f64) -> Blink {
    match animations {
        true => Blink {
            class: "found",
            lasts: (NORMAL + ENTRY + ENTRY).div_f64(speed),
        },
        false => Blink {
            class: "found-still",
            lasts: STILL,
        },
    }
}
