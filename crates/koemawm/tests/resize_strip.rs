//! "koemaWM sem tela": the narrow strip around a framed window, which resizes it from the edge
//! or corner where the drag starts and shows the matching pointer shape.

mod common;

use koemawm::{BTN_LEFT, frame::TITLE_BAR_HEIGHT};
use smithay::{
    input::pointer::{CursorIcon, CursorImageStatus},
    utils::Rectangle,
};

use common::*;

/// A 400x300 framed window whose title bar starts at (100, 100): with the bar, the window
/// spans x 100..500 and y 100..432.
fn framed_window(koemawm: &mut Headless) -> App {
    let app = koemawm.open_decorated_app(400, 300, None);
    koemawm.place(&app, 100, 100);
    app
}

const HEIGHT: i32 = 300 + TITLE_BAR_HEIGHT;

/// Drags with the left button from one point to another, without the window modifier.
fn drag(koemawm: &mut Headless, from: (f64, f64), to: (f64, f64)) {
    koemawm.motion(from.0, from.1);
    koemawm.press(BTN_LEFT);
    koemawm.motion(to.0, to.1);
    koemawm.release(BTN_LEFT);
}

#[test]
fn dragging_each_edge_and_a_corner_of_the_strip_resizes_the_window_from_it() {
    // each drag starts 4 px outside the window and goes 50 px outwards
    let cases = [
        ("right", (504.0, 266.0), (554.0, 266.0), (100, 100, 450, HEIGHT)),
        ("left", (96.0, 266.0), (46.0, 266.0), (50, 100, 450, HEIGHT)),
        (
            "bottom",
            (300.0, 436.0),
            (300.0, 486.0),
            (100, 100, 400, HEIGHT + 50),
        ),
        ("top", (300.0, 96.0), (300.0, 46.0), (100, 50, 400, HEIGHT + 50)),
        // on the right side but near the bottom: the corner, not only the side
        (
            "bottom-right corner",
            (504.0, 425.0),
            (554.0, 475.0),
            (100, 100, 450, HEIGHT + 50),
        ),
        (
            "top-left corner",
            (96.0, 96.0),
            (46.0, 46.0),
            (50, 50, 450, HEIGHT + 50),
        ),
    ];
    for (name, from, to, (x, y, w, h)) in cases {
        let mut koemawm = Headless::new();
        let mut app = framed_window(&mut koemawm);

        drag(&mut koemawm, from, to);
        koemawm.sync(&mut [&mut app]);
        koemawm.redraw_at_configured_size(&mut app);
        assert_eq!(
            koemawm.geometry(&app),
            Rectangle::new((x, y).into(), (w, h).into()),
            "{name}"
        );
        assert!(
            app.client.events.button_presses.is_empty(),
            "{name}: not the app's"
        );
    }
}

#[test]
fn a_click_on_the_strip_reaches_neither_the_app_nor_the_window_behind() {
    let mut koemawm = Headless::new();
    let mut behind = koemawm.open_app(800, 600);
    let mut app = framed_window(&mut koemawm);

    koemawm.motion(504.0, 266.0);
    koemawm.press(BTN_LEFT);
    koemawm.release(BTN_LEFT);
    koemawm.sync(&mut [&mut behind, &mut app]);

    assert_eq!(behind.client.events.pointer_focus, None);
    assert_eq!(app.client.events.pointer_focus, None);
    assert!(behind.client.events.button_presses.is_empty());
    assert!(app.client.events.button_presses.is_empty());
    assert_eq!(
        koemawm.stacking().last(),
        Some(&koemawm.window(&app)),
        "the framed window stays in front"
    );
}

#[test]
fn over_the_strip_the_pointer_takes_the_resize_shape_and_leaving_brings_it_back() {
    let mut koemawm = Headless::new();
    let mut app = framed_window(&mut koemawm);
    koemawm.motion(300.0, 300.0);
    koemawm.sync(&mut [&mut app]);
    let normal = koemawm.state.cursor.current();

    let shapes = [
        ((504.0, 266.0), CursorIcon::EResize),
        ((96.0, 266.0), CursorIcon::WResize),
        ((300.0, 436.0), CursorIcon::SResize),
        ((300.0, 96.0), CursorIcon::NResize),
        ((96.0, 96.0), CursorIcon::NwResize),
        ((504.0, 96.0), CursorIcon::NeResize),
        ((96.0, 436.0), CursorIcon::SwResize),
        ((504.0, 425.0), CursorIcon::SeResize),
    ];
    for ((x, y), shape) in shapes {
        koemawm.motion(x, y);
        assert_eq!(
            koemawm.state.cursor.current(),
            CursorImageStatus::Named(shape),
            "at ({x}, {y})"
        );
    }

    koemawm.motion(300.0, 300.0);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(koemawm.state.cursor.current(), normal, "back over the app");
    koemawm.motion(700.0, 600.0);
    assert_eq!(koemawm.state.cursor.current(), normal, "away from the window");

    // the shape stays while the drag that started on the strip goes on
    koemawm.motion(504.0, 266.0);
    koemawm.press(BTN_LEFT);
    koemawm.motion(700.0, 266.0);
    assert_eq!(
        koemawm.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EResize)
    );
    koemawm.release(BTN_LEFT);
}

#[test]
fn a_maximised_window_has_no_strip() {
    let mut koemawm = Headless::new();
    let mut app = framed_window(&mut koemawm);
    app.toplevel.set_maximized();
    koemawm.roundtrip(&mut app.client);
    koemawm.redraw_at_configured_size(&mut app);
    // moved off the edges of the monitor, where a strip would have room
    koemawm.place(&app, 100, 100);
    let size = app.client.events.toplevel_sizes.last().copied();
    let geometry = koemawm.geometry(&app);
    let right = f64::from(geometry.loc.x + geometry.size.w) + 4.0;

    koemawm.motion(right, 266.0);
    assert_ne!(
        koemawm.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EResize)
    );
    drag(&mut koemawm, (right, 266.0), (right + 50.0, 266.0));
    koemawm.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.toplevel_sizes.last().copied(),
        size,
        "nothing resized"
    );
}

#[test]
fn a_window_that_moves_from_under_the_still_pointer_takes_its_strip_along() {
    let mut koemawm = Headless::new();
    let app = framed_window(&mut koemawm);
    let mut renderer = software_renderer();
    koemawm.motion(504.0, 266.0);

    koemawm.place(&app, 600, 100);
    render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_ne!(
        koemawm.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EResize),
        "the strip is gone from under the pointer by the next redraw"
    );

    koemawm.place(&app, 100, 100);
    render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(
        koemawm.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EResize),
        "and back"
    );
}
