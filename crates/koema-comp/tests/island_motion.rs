//! The Regra de movimento's one exception: a Painel opening from a Widget of the Ilha grows from
//! it, width first and then height, and passes its size a little before it settles. Closing goes
//! back, faster, without passing anything. The pure parts; the frames are in `animations.rs`.

use koema_comp::animation::{self, Curve};
use smithay::utils::{Logical, Rectangle};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rectangle<f64, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// The Widget, in the Ilha at the top of the monitor, and the Painel at rest under it.
fn widget_and_place() -> (Rectangle<f64, Logical>, Rectangle<f64, Logical>) {
    (rect(600.0, 8.0, 60.0, 24.0), rect(520.0, 48.0, 300.0, 360.0))
}

#[test]
fn the_bounce_curve_passes_its_target_a_few_percent_and_ends_on_it_and_the_others_never_do() {
    let peak = (0..=10_000)
        .map(|step| Curve::BOUNCE.at_free(f64::from(step) / 10_000.0))
        .fold(0.0_f64, f64::max);
    assert!((1.03..1.06).contains(&peak), "a slight bounce: {peak}");
    assert_eq!(
        (
            Curve::BOUNCE.at_free(0.0),
            Curve::BOUNCE.at_free(1.0),
            Curve::BOUNCE.at_free(2.0)
        ),
        (0.0, 1.0, 1.0)
    );
    // the clamped one, for the same curve and for the identity's, is held between 0 and 1
    for step in 0..=1000 {
        let x = f64::from(step) / 1000.0;
        assert!(Curve::BOUNCE.at(x) <= 1.0 && Curve::MOVEMENT.at_free(x) <= 1.0);
    }
}

#[test]
fn a_painel_of_the_ilha_starts_as_its_widget_and_opens_at_rest_where_it_is() {
    let (widget, place) = widget_and_place();
    let start = animation::island_panel(place, widget, 0.0, true);
    assert_eq!(start.rect, widget);
    assert_eq!(start.alpha, 0.0);
    let end = animation::island_panel(place, widget, 1.0, true);
    assert_eq!(end.rect, place);
    assert_eq!(end.alpha, 1.0);
}

#[test]
fn it_grows_wide_before_it_grows_tall() {
    let (widget, place) = widget_and_place();
    for step in 1..=9 {
        let shown = f64::from(step) / 20.0;
        let p = animation::island_panel(place, widget, shown, true);
        let wide = (p.rect.size.w - widget.size.w) / (place.size.w - widget.size.w);
        let tall = (p.rect.size.h - widget.size.h) / (place.size.h - widget.size.h);
        assert!(
            wide > tall,
            "at {shown}: {wide} of the width, {tall} of the height"
        );
    }
}

#[test]
fn it_passes_its_size_a_little_only_while_opening() {
    let (widget, place) = widget_and_place();
    let widest = |opening: bool| {
        (0..=1000)
            .map(|step| animation::island_panel(place, widget, f64::from(step) / 1000.0, opening))
            .fold((0.0_f64, 0.0_f64), |(w, h), p| {
                (w.max(p.rect.size.w), h.max(p.rect.size.h))
            })
    };
    let (w, h) = widest(true);
    assert!(w > place.size.w * 1.02 && w < place.size.w * 1.07, "width {w}");
    assert!(h > place.size.h * 1.02 && h < place.size.h * 1.07, "height {h}");
    let (w, h) = widest(false);
    assert!(w <= place.size.w && h <= place.size.h, "closing: {w} x {h}");
}

#[test]
fn closing_is_shorter_than_opening_and_both_are_the_rules_times() {
    assert!(animation::ISLAND_PANEL_CLOSING < animation::ISLAND_PANEL);
    assert_eq!(animation::ISLAND_PANEL.as_millis(), 333);
    assert_eq!(animation::ISLAND_PANEL_CLOSING.as_millis(), 167);
    // the rest of the rule: 250 ms for what opens, 167 for what closes or glides
    assert_eq!(
        [
            animation::OPENING,
            animation::PANEL,
            animation::MINIMIZING,
            animation::SLIDING
        ]
        .map(|t| t.as_millis()),
        [250; 4]
    );
    assert_eq!(
        [animation::CLOSING, animation::MOVING].map(|t| t.as_millis()),
        [167; 2]
    );
}

/// The shape of the Painel at each of 1000 steps of its way, opening or closing, with the place
/// of its content for that shape.
fn contents(opening: bool) -> Vec<(Rectangle<f64, Logical>, Rectangle<f64, Logical>)> {
    let (widget, place) = widget_and_place();
    (0..=1000)
        .map(|step| {
            let shape = animation::island_panel(place, widget, f64::from(step) / 1000.0, opening).rect;
            (shape, animation::revealed(shape, place))
        })
        .collect()
}

#[test]
fn the_content_of_a_painel_of_the_ilha_always_covers_its_shape_so_no_part_of_it_shows_bare() {
    for opening in [true, false] {
        for (shape, content) in contents(opening) {
            let (right, bottom) = (shape.loc.x + shape.size.w, shape.loc.y + shape.size.h);
            assert!(
                content.loc.x <= shape.loc.x + 1e-9
                    && content.loc.y <= shape.loc.y + 1e-9
                    && content.loc.x + content.size.w >= right - 1e-9
                    && content.loc.y + content.size.h >= bottom - 1e-9,
                "opening {opening}: {content:?} does not cover {shape:?}"
            );
        }
    }
}

#[test]
fn the_content_keeps_its_size_while_the_shape_is_smaller_and_only_the_excess_grows_it() {
    let (_, place) = widget_and_place();
    let mut stretched = 0;
    for opening in [true, false] {
        for (shape, content) in contents(opening) {
            // never stretched where the shape is not past the place
            if shape.size.w <= place.size.w {
                assert_eq!(content.size.w, place.size.w, "{shape:?}");
            }
            if shape.size.h <= place.size.h {
                assert_eq!(content.size.h, place.size.h, "{shape:?}");
            }
            // past it, it is as big as the shape and no more: the bounce's few percent
            assert!(content.size.w <= shape.size.w.max(place.size.w) + 1e-9);
            assert!(content.size.h <= shape.size.h.max(place.size.h) + 1e-9);
            assert!(content.size.w <= place.size.w * 1.07 && content.size.h <= place.size.h * 1.07);
            stretched += usize::from(content.size != place.size);
        }
    }
    assert!(
        stretched > 0,
        "the bounce does stretch it a little, while it opens"
    );
}

#[test]
fn the_content_hangs_from_the_shapes_top_edge_and_centre_and_ends_where_the_place_is() {
    let (widget, place) = widget_and_place();
    for opening in [true, false] {
        for (shape, content) in contents(opening) {
            assert!(
                (content.loc.y - shape.loc.y).abs() < 1e-9,
                "top edge: {content:?} {shape:?}"
            );
            let (a, b) = (
                content.loc.x + content.size.w / 2.0,
                shape.loc.x + shape.size.w / 2.0,
            );
            assert!((a - b).abs() < 1e-9, "centre: {a} {b}");
        }
    }
    // at rest it is the place; closing, at its end, it is in the Widget
    assert_eq!(animation::revealed(place, place), place);
    let into_the_widget = animation::island_panel(place, widget, 0.0, false).rect;
    assert_eq!(animation::revealed(into_the_widget, place).loc.y, widget.loc.y);
}
