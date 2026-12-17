//! The pointer Koema Comp draws: the shape in force after each app request and after a shape the
//! common code imposes ("Koema Comp sem tela"), and the pointer in the frame ("imagem
//! renderizada").

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use koema_comp::render::BackgroundEffects;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{Bind, Offscreen, damage::OutputDamageTracker, gles::GlesTexture},
    },
    input::pointer::{CursorIcon, CursorImageStatus},
    utils::{Physical, Rectangle},
};
use wayland_client::{
    delegate_noop,
    protocol::{wl_compositor, wl_shm},
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{self, Shape},
    wp_cursor_shape_manager_v1,
};

use common::*;

delegate_noop!(Events: wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Events: wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

/// An app with a window at (100, 100) and the pointer over it.
fn app_under_pointer(koema_comp: &mut Headless) -> App {
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    koema_comp.motion(200.0, 200.0);
    koema_comp.roundtrip(&mut app.client);
    assert!(app.client.events.pointer_focus.is_some());
    app
}

fn shape_device(
    koema_comp: &mut Headless,
    app: &mut App,
) -> wp_cursor_shape_device_v1::WpCursorShapeDeviceV1 {
    let manager: wp_cursor_shape_manager_v1::WpCursorShapeManagerV1 = app.client.bind(2);
    let device = manager.get_pointer(&app.pointer, &app.client.qh, ());
    koema_comp.roundtrip(&mut app.client);
    device
}

#[test]
fn an_app_names_its_pointer_shape_with_the_enter_serial_only() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named()
    );
    let device = shape_device(&mut koema_comp, &mut app);

    let serial = app.client.events.pointer_enter_serial;
    device.set_shape(serial + 1000, Shape::Text);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named(),
        "a request with another serial is ignored"
    );

    device.set_shape(serial, Shape::Text);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::Text)
    );
}

#[test]
fn an_app_hides_the_pointer_or_gives_its_own_surface_for_it() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let serial = app.client.events.pointer_enter_serial;

    app.pointer.set_cursor(serial, None, 0, 0);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(koema_comp.state.cursor.current(), CursorImageStatus::Hidden);

    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let surface = compositor.create_surface(&app.client.qh, ());
    let buffer = app.client.shm_buffer(&app.shm, 16, 16);
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    app.pointer.set_cursor(serial, Some(&surface), 3, 4);
    koema_comp.roundtrip(&mut app.client);
    let server_surface = koema_comp.server_surface(&app.client, &surface);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Surface(server_surface)
    );

    surface.destroy();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named(),
        "the default comes back when the app destroys its pointer surface"
    );
}

#[test]
fn the_apps_pointer_surface_gets_frame_callbacks_to_animate() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let surface = compositor.create_surface(&app.client.qh, ());
    surface.attach(Some(&app.client.shm_buffer(&app.shm, 16, 16)), 0, 0);
    let done = Arc::new(AtomicBool::new(false));
    surface.frame(&app.client.qh, done.clone());
    surface.commit();
    app.pointer
        .set_cursor(app.client.events.pointer_enter_serial, Some(&surface), 0, 0);
    koema_comp.roundtrip(&mut app.client);

    let other = koema_comp.add_output((1280, 720));
    koema_comp
        .state
        .send_frame_callbacks(&other, true, Instant::now());
    koema_comp.roundtrip(&mut app.client);
    assert!(
        !done.load(Ordering::SeqCst),
        "not from a monitor the pointer is not on"
    );

    let output = koema_comp.output.clone();
    koema_comp
        .state
        .send_frame_callbacks(&output, true, Instant::now());
    koema_comp.roundtrip(&mut app.client);
    assert!(done.load(Ordering::SeqCst));
}

#[test]
fn an_imposed_shape_wins_over_the_apps_while_imposed() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let device = shape_device(&mut koema_comp, &mut app);
    let serial = app.client.events.pointer_enter_serial;

    koema_comp.state.redraw_queued = false;
    koema_comp.state.impose_cursor(Some(CursorIcon::EwResize));
    assert!(koema_comp.state.redraw_queued);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EwResize)
    );
    device.set_shape(serial, Shape::Text);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EwResize),
        "the app's request does not override the imposed shape"
    );
    app.pointer.set_cursor(serial, None, 0, 0);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::EwResize)
    );

    koema_comp.state.redraw_queued = false;
    koema_comp.state.impose_cursor(None);
    assert!(koema_comp.state.redraw_queued);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Hidden,
        "the app's latest request is back"
    );
}

#[test]
fn leaving_the_app_brings_the_default_pointer_back() {
    let mut koema_comp = Headless::new();
    let mut app = app_under_pointer(&mut koema_comp);
    let device = shape_device(&mut koema_comp, &mut app);
    device.set_shape(app.client.events.pointer_enter_serial, Shape::Text);
    koema_comp.roundtrip(&mut app.client);

    koema_comp.motion(900.0, 600.0);
    koema_comp.roundtrip(&mut app.client);
    assert!(app.client.events.pointer_focus.is_none());
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named()
    );
}

// "Imagem renderizada": the pointer in the frame, drawn by Mesa's software EGL device. The
// built-in arrow (64x64, hotspot (1, 1)) stands for the theme, so no installed theme matters:
// its pixel (2, 2) is white and (4, 10) black.

// in the rendered image's RGBA order; buffers are painted in memory order [B, G, R, A]
const GREEN: [u8; 4] = [0, 255, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// RGBA of pixel (x, y) of a rendered image.
fn px(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    image[i..i + 4].try_into().unwrap()
}

/// `app_under_pointer` with a green window and the drawn pointer turned on.
fn green_app_under_drawn_pointer(koema_comp: &mut Headless) -> App {
    let mut app = app_under_pointer(koema_comp);
    let green = |_, _| [0, 255, 0, 255];
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(green));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    koema_comp.state.cursor.draw(None, 24);
    app
}

#[test]
fn the_pointer_is_drawn_over_a_window_with_its_hotspot_at_the_pointer() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let _app = green_app_under_drawn_pointer(&mut koema_comp);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);

    let white = px(&image, 201, 201);
    assert!(white.iter().all(|&c| c > 240), "the arrow's edge: {white:?}");
    assert_eq!(px(&image, 203, 209), [0, 0, 0, 255], "the arrow's inside");
    assert_eq!(px(&image, 240, 240), GREEN, "the window around the arrow");
    let (x, y, size) = (190, 190, 48);
    let crop: Vec<u8> = (y..y + size)
        .flat_map(|row| (x..x + size).map(move |col| (col, row)))
        .flat_map(|(col, row)| px(&image, col, row))
        .collect();
    reference::assert_matches_reference("pointer-over-window", (size as u32, size as u32), &crop);
}

#[test]
fn a_hidden_pointer_is_not_drawn() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut app = green_app_under_drawn_pointer(&mut koema_comp);
    app.pointer
        .set_cursor(app.client.events.pointer_enter_serial, None, 0, 0);
    koema_comp.roundtrip(&mut app.client);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    for (x, y) in [(201, 201), (203, 209)] {
        assert_eq!(px(&image, x, y), GREEN);
    }
}

#[test]
fn the_apps_own_pointer_surface_is_drawn_with_its_hotspot_at_the_pointer() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut app = green_app_under_drawn_pointer(&mut koema_comp);
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let surface = compositor.create_surface(&app.client.qh, ());
    let red = |_, _| [0, 0, 255, 255];
    surface.attach(Some(&app.client.painted_buffer(&app.shm, 8, 8, Some(red))), 0, 0);
    surface.commit();
    app.pointer
        .set_cursor(app.client.events.pointer_enter_serial, Some(&surface), 3, 4);
    koema_comp.roundtrip(&mut app.client);

    // the pointer is at (200, 200): the 8x8 square spans (197, 196) to (204, 203)
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!([px(&image, 197, 196), px(&image, 204, 203)], [RED; 2]);
    assert_eq!([px(&image, 196, 196), px(&image, 205, 203)], [GREEN; 2]);

    // wl_surface.offset moves the image by (1, 1) and so the hotspot to (2, 3)
    surface.offset(1, 1);
    surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!([px(&image, 198, 197), px(&image, 205, 204)], [RED; 2]);
    assert_eq!(px(&image, 197, 196), GREEN);
}

/// The shell's bar, opaque blue, blurring what is behind it.
fn blue_bar(koema_comp: &mut Headless) -> (TestClient, Bar) {
    let mut shell = koema_comp.connect_shell();
    let (bar, effects) = open_bar_with_effects(koema_comp, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    let blue = |_, _| [255, 0, 0, 255];
    let buffer = shell.painted_buffer(&shm, OUTPUT_SIZE.0, BAR_HEIGHT as i32, Some(blue));
    bar.surface.attach(Some(&buffer), 0, 0);
    effects.set_blur(0, 0, OUTPUT_SIZE.0, BAR_HEIGHT as i32, 12, 3);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    (shell, bar)
}

#[test]
fn the_pointer_is_drawn_in_front_of_the_bar() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let _app = green_app_under_drawn_pointer(&mut koema_comp);
    let _bar = blue_bar(&mut koema_comp);
    koema_comp.motion(600.0, 680.0);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert_eq!(px(&image, 640, 700), BLUE, "the bar");
    assert_eq!(px(&image, 603, 689), [0, 0, 0, 255], "the arrow over the bar");
}

#[test]
fn moving_the_pointer_redraws_only_where_it_was_and_where_it_is() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let _app = green_app_under_drawn_pointer(&mut koema_comp);
    let _bar = blue_bar(&mut koema_comp);
    let mut effects = BackgroundEffects::default();
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(&koema_comp.output);
    let mut draw = |koema_comp: &mut Headless, age| {
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        effects
            .draw(
                &mut koema_comp.state,
                &koema_comp.output,
                &mut renderer,
                &mut framebuffer,
                &mut damage_tracker,
                age,
            )
            .unwrap()
    };
    draw(&mut koema_comp, 0);

    // over the window, then over the bar and its Desfoque, then along the bar
    for (from, to) in [
        ((200, 200), (300, 250)),
        ((300, 250), (600, 680)),
        ((600, 680), (700, 690)),
    ] {
        koema_comp.motion(to.0 as f64, to.1 as f64);
        let damage = draw(&mut koema_comp, 1).expect("the pointer moved: a frame is drawn");
        // the arrow's 64x64 image, its hotspot (1, 1) at the pointer, within the monitor
        let rect = |(x, y): (i32, i32)| {
            Rectangle::<i32, Physical>::new((x - 1, y - 1).into(), (64, 64).into())
                .intersection(Rectangle::from_size(OUTPUT_SIZE.into()))
                .unwrap()
        };
        let (old, new) = (rect(from), rect(to));
        for r in &damage {
            assert!(
                old.contains_rect(*r) || new.contains_rect(*r),
                "{from:?} to {to:?}: {r:?} is outside {old:?} and {new:?}"
            );
        }
        let area = |r: &Rectangle<i32, Physical>| r.size.w * r.size.h;
        assert!(damage.iter().any(|r| r.overlaps(old)) && damage.iter().any(|r| r.overlaps(new)));
        assert!(damage.iter().map(area).sum::<i32>() >= area(&old) + area(&new));
    }
}
