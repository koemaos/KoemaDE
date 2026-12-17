//! What a Painel or a window does on its way out. Frame by frame at 60 Hz, it must already move
//! in the first frame, a part of its way a person can see, and move more in each frame after
//! that until it is gone; it never goes back and never passes its end (no bounce). The pure
//! parts; the pixels are in `animations.rs`.

use std::time::Duration;

use koema_comp::animation::{self, Picture};
use smithay::utils::{Logical, Rectangle};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rectangle<f64, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// How much of its way, 0 to 1 (1 for all of it), something leaving moves in each frame at 60 Hz,
/// from its first to the last whole one: `at(shown)` says how far along it is drawn, 1 at rest to
/// 0 gone, when `shown` of the way is left, which the clock takes from 1 to 0 at a steady pace.
fn steps(time: Duration, at: impl Fn(f64) -> f64) -> Vec<f64> {
    let frame = 1000.0 / 60.0;
    let total = time.as_secs_f64() * 1000.0;
    let drawn = |n: usize| at(1.0 - (n as f64 * frame / total).min(1.0));
    let whole = (total / frame) as usize;
    (0..whole).map(|n| drawn(n) - drawn(n + 1)).collect()
}

/// At least this much of its way in the first frame: a person sees it begin.
const SEEN: f64 = 0.03;

fn leaves_at_once_and_speeds_up(what: &str, steps: &[f64]) {
    assert!(
        steps[0] >= SEEN,
        "{what}: {:.4} of its way in the first frame, {steps:.4?}",
        steps[0]
    );
    for pair in steps.windows(2) {
        assert!(pair[1] >= pair[0] - 1e-9, "{what}: it slows down: {steps:.4?}");
    }
    assert!(
        steps.iter().all(|&s| s >= 0.0),
        "{what}: it goes back: {steps:.4?}"
    );
}

#[test]
fn a_painel_of_the_barra_closing_moves_in_its_first_frame_and_speeds_up() {
    let place = rect(100.0, 272.0, 300.0, 400.0);
    let button = rect(110.0, 676.0, 48.0, 40.0);
    let start = animation::panel_closing(place, button, 0.0).rect.size.h;
    let along = |shown: f64| {
        (animation::panel_closing(place, button, shown).rect.size.h - start) / (place.size.h - start)
    };
    leaves_at_once_and_speeds_up("the Barra's Painel", &steps(animation::PANEL, along));
}

#[test]
fn a_painel_of_the_ilha_closing_moves_its_height_in_the_first_frame_and_keeps_moving() {
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let place = rect(520.0, 48.0, 300.0, 360.0);
    let along = |shown: f64| {
        let tall = animation::island_panel(place, widget, shown, false).rect.size.h;
        (tall - widget.size.h) / (place.size.h - widget.size.h)
    };
    let steps = steps(animation::ISLAND_PANEL_CLOSING, along);
    // the height has the first nine tenths of the time; the width is held for the first three
    assert!(
        steps[0] >= SEEN,
        "{:.4} in the first frame, {steps:.4?}",
        steps[0]
    );
    assert!(steps[..4].windows(2).all(|p| p[1] >= p[0] - 1e-9), "{steps:.4?}");
    assert!(steps.iter().all(|&s| s >= 0.0), "it goes back: {steps:.4?}");
}

#[test]
fn a_window_closing_moves_in_its_first_frame_and_speeds_up() {
    let live = rect(100.0, 100.0, 400.0, 300.0);
    leaves_at_once_and_speeds_up(
        "a window closing",
        &steps(animation::CLOSING, |shown| animation::closing(live, shown).alpha),
    );
}

#[test]
fn a_window_minimising_to_its_icon_does_not_start_still_either() {
    let live = rect(100.0, 100.0, 400.0, 300.0);
    let icon = rect(500.0, 680.0, 40.0, 40.0);
    let wide = |shown: f64| animation::minimizing(live, Some(icon), shown).rect.size.w;
    let (rest, there) = (wide(1.0), wide(0.0));
    let steps = steps(animation::MINIMIZING, |shown| {
        (wide(shown) - there) / (rest - there)
    });
    // it eases in and out by design, so its first frame is small, but it is not still: a closing
    // Painel's was 0.0015 of its way, this one's is 0.009 and ten times that by the fourth frame
    assert!(steps[0] >= 0.005 && steps[3] >= 0.05, "{steps:.4?}");
    assert!(steps.iter().all(|&s| s >= 0.0), "it goes back: {steps:.4?}");
}

#[test]
fn nothing_leaving_ever_passes_its_end() {
    let place = rect(520.0, 48.0, 300.0, 360.0);
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    for step in 0..=1000 {
        let shown = f64::from(step) / 1000.0;
        let Picture { rect: p, alpha } = animation::island_panel(place, widget, shown, false);
        assert!(
            p.size.w <= place.size.w && p.size.h <= place.size.h,
            "{shown}: {p:?}"
        );
        assert!((0.0..=1.0).contains(&alpha));
    }
}
