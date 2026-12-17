//! The image an app gives for its drag, drawn at the pointer until the drop or a cancel
//! ("imagem renderizada"). The pointer itself is not drawn, as in window mode, so only the
//! drag's image is at the pointer.

mod common;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use koema_comp::{BTN_LEFT, render::BackgroundEffects};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{Bind, Offscreen, damage::OutputDamageTracker, gles::GlesRenderer, gles::GlesTexture},
    },
    output::Output,
    utils::{Physical, Rectangle},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop, event_created_child,
    protocol::{
        wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_shm,
        wl_surface,
    },
};

use common::*;

/// The data device events an app received, by name.
type Received = Arc<Mutex<Vec<&'static str>>>;

delegate_noop!(Events: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(Events: ignore wl_data_source::WlDataSource);
delegate_noop!(Events: ignore wl_data_offer::WlDataOffer);

impl Dispatch<wl_data_device::WlDataDevice, Received> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        received: &Received,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let name = match event {
            // a drop target takes the text, so the drop comes to it
            wl_data_device::Event::Enter { serial, id, .. } => {
                if let Some(offer) = id {
                    offer.accept(serial, Some("text/plain".into()));
                    let copy = wl_data_device_manager::DndAction::Copy;
                    offer.set_actions(copy, copy);
                }
                "enter"
            }
            wl_data_device::Event::Leave => "leave",
            wl_data_device::Event::Drop => "drop",
            _ => return,
        };
        received.lock().unwrap().push(name);
    }

    event_created_child!(Events, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

// in the rendered image's RGBA order; buffers are painted in memory order [B, G, R, A]
const GREEN: [u8; 4] = [0, 255, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// RGBA of pixel (x, y) of a rendered image.
fn px(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    image[i..i + 4].try_into().unwrap()
}

/// [`render`] of `output`, a monitor of `OUTPUT_SIZE`.
fn render_on(koema_comp: &mut Headless, output: &Output, renderer: &mut GlesRenderer) -> Vec<u8> {
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(output);
    BackgroundEffects::default()
        .draw(
            &mut koema_comp.state,
            output,
            renderer,
            &mut framebuffer,
            &mut damage_tracker,
            0,
        )
        .unwrap();
    pixels(renderer, &framebuffer)
}

/// A green 400x300 window at (100, 100) with its data device.
struct Dragger {
    app: App,
    device: wl_data_device::WlDataDevice,
    received: Received,
}

fn green_app(koema_comp: &mut Headless) -> Dragger {
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    let green = |_, _| [0, 255, 0, 255];
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(green));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    let manager: wl_data_device_manager::WlDataDeviceManager = app.client.bind(3);
    let received = Received::default();
    let device = manager.get_data_device(&app.seat, &app.client.qh, received.clone());
    koema_comp.roundtrip(&mut app.client);
    Dragger {
        app,
        device,
        received,
    }
}

/// Presses at (200, 200) and starts a drag of text from the window, with an 8x8 red image
/// moved by `offset`, or none; then moves the pointer to (300, 250).
fn start_drag(
    koema_comp: &mut Headless,
    dragger: &mut Dragger,
    offset: Option<(i32, i32)>,
) -> Option<wl_surface::WlSurface> {
    let app = &mut dragger.app;
    koema_comp.motion(200.0, 200.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.roundtrip(&mut app.client);
    let (serial, _) = *app
        .client
        .events
        .button_presses
        .last()
        .expect("the press reached the app");

    let manager: wl_data_device_manager::WlDataDeviceManager = app.client.bind(3);
    let source = manager.create_data_source(&app.client.qh, ());
    source.offer("text/plain".into());
    source.set_actions(wl_data_device_manager::DndAction::Copy);
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let icon = offset.map(|_| compositor.create_surface(&app.client.qh, ()));
    dragger
        .device
        .start_drag(Some(&source), &app.surface, icon.as_ref(), serial);
    // as toolkits do, the image comes after the drag started
    if let (Some(icon), Some((x, y))) = (&icon, offset) {
        let red = |_, _| [0, 0, 255, 255];
        icon.attach(Some(&app.client.painted_buffer(&app.shm, 8, 8, Some(red))), 0, 0);
        icon.offset(x, y);
        icon.commit();
    }
    koema_comp.roundtrip(&mut app.client);
    koema_comp.motion(300.0, 250.0);
    koema_comp.roundtrip(&mut app.client);
    icon
}

#[test]
fn the_drag_image_is_drawn_at_the_pointer_moved_by_its_offset() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut dragger = green_app(&mut koema_comp);
    start_drag(&mut koema_comp, &mut dragger, Some((-4, -4)));

    // the pointer is at (300, 250): the 8x8 square spans (296, 246) to (303, 253)
    let output = koema_comp.output.clone();
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!([px(&image, 296, 246), px(&image, 303, 253)], [RED; 2]);
    assert_eq!([px(&image, 295, 246), px(&image, 304, 253)], [GREEN; 2]);
    let (x, y, size) = (288, 238, 24);
    let crop: Vec<u8> = (y..y + size)
        .flat_map(|row| (x..x + size).map(move |col| (col, row)))
        .flat_map(|(col, row)| px(&image, col, row))
        .collect();
    reference::assert_matches_reference("drag-image", (size as u32, size as u32), &crop);

    // it follows the pointer
    koema_comp.motion(400.0, 300.0);
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!([px(&image, 396, 296), px(&image, 403, 303)], [RED; 2]);
    assert_eq!(px(&image, 296, 246), GREEN);
}

#[test]
fn the_drag_image_follows_the_pointer_to_another_monitor() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    assert_eq!(
        koema_comp.state.space.output_geometry(&second).unwrap().loc.x,
        OUTPUT_SIZE.0
    );
    let mut dragger = green_app(&mut koema_comp);
    start_drag(&mut koema_comp, &mut dragger, Some((-4, -4)));

    koema_comp.motion(f64::from(OUTPUT_SIZE.0) + 300.0, 250.0);
    let image = render_on(&mut koema_comp, &second, &mut renderer);
    assert_eq!([px(&image, 296, 246), px(&image, 303, 253)], [RED; 2]);
    let image = render_on(&mut koema_comp, &first, &mut renderer);
    assert_eq!(px(&image, 296, 246), GREEN, "gone from the first monitor");
}

#[test]
fn the_drag_image_goes_away_on_the_drop() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut dragger = green_app(&mut koema_comp);
    start_drag(&mut koema_comp, &mut dragger, Some((0, 0)));
    let output = koema_comp.output.clone();
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!(px(&image, 300, 250), RED);

    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut dragger.app.client);
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!(px(&image, 300, 250), GREEN);
}

#[test]
fn the_drag_image_goes_away_when_the_drag_is_cancelled() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let other = koema_comp.open_app(100, 100);
    koema_comp.place(&other, 900, 100);
    let mut dragger = green_app(&mut koema_comp);
    start_drag(&mut koema_comp, &mut dragger, Some((0, 0)));
    let output = koema_comp.output.clone();
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!(px(&image, 300, 250), RED);

    // minimising a window ends any drag under way
    let window = koema_comp.window(&other);
    koema_comp.state.minimize_window(&window);
    assert!(!koema_comp.state.seat.get_pointer().unwrap().is_grabbed());
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!(px(&image, 300, 250), GREEN);
}

#[test]
fn the_drag_image_is_drawn_in_front_of_the_bar() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let bar = open_bar(&mut koema_comp, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    let blue = |_, _| [255, 0, 0, 255];
    let buffer = shell.painted_buffer(&shm, OUTPUT_SIZE.0, BAR_HEIGHT as i32, Some(blue));
    bar.surface.attach(Some(&buffer), 0, 0);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    let mut dragger = green_app(&mut koema_comp);
    start_drag(&mut koema_comp, &mut dragger, Some((0, 0)));

    koema_comp.motion(600.0, 690.0);
    let output = koema_comp.output.clone();
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!(px(&image, 640, 700), BLUE, "the bar");
    assert_eq!(
        [px(&image, 600, 690), px(&image, 607, 697)],
        [RED; 2],
        "the image over the bar"
    );
}

#[test]
fn a_drag_without_an_image_still_reaches_the_app_and_draws_nothing() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut dragger = green_app(&mut koema_comp);
    start_drag(&mut koema_comp, &mut dragger, None);
    assert!(koema_comp.state.seat.get_pointer().unwrap().is_grabbed());
    assert_eq!(dragger.received.lock().unwrap().first(), Some(&"enter"));
    let output = koema_comp.output.clone();
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!(px(&image, 300, 250), GREEN);

    // the app's acceptance reaches Koema Comp before the drop
    koema_comp.roundtrip(&mut dragger.app.client);
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut dragger.app.client);
    assert!(!koema_comp.state.seat.get_pointer().unwrap().is_grabbed());
    assert!(dragger.received.lock().unwrap().ends_with(&["drop", "leave"]));
}

#[test]
fn the_drag_image_gets_frame_callbacks_from_the_pointers_monitor() {
    let mut koema_comp = Headless::new();
    let mut dragger = green_app(&mut koema_comp);
    let icon = start_drag(&mut koema_comp, &mut dragger, Some((0, 0))).unwrap();
    let done = Arc::new(AtomicBool::new(false));
    icon.frame(&dragger.app.client.qh, done.clone());
    icon.commit();
    koema_comp.roundtrip(&mut dragger.app.client);

    let output = koema_comp.output.clone();
    koema_comp
        .state
        .send_frame_callbacks(&output, true, Instant::now());
    koema_comp.roundtrip(&mut dragger.app.client);
    assert!(done.load(Ordering::SeqCst));
}

#[test]
fn the_drag_image_goes_away_when_the_app_destroys_it() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut dragger = green_app(&mut koema_comp);
    let icon = start_drag(&mut koema_comp, &mut dragger, Some((0, 0))).unwrap();

    // as an app may do when Esc cancels its drag, before the button is released
    icon.destroy();
    koema_comp.roundtrip(&mut dragger.app.client);
    let output = koema_comp.output.clone();
    let image = render_on(&mut koema_comp, &output, &mut renderer);
    assert_eq!(px(&image, 300, 250), GREEN);
    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut dragger.app.client);
}

#[test]
fn a_moving_drag_image_redraws_where_it_was_and_where_it_is() {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut dragger = green_app(&mut koema_comp);
    start_drag(&mut koema_comp, &mut dragger, Some((0, 0)));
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
    let square = |x, y| Rectangle::<i32, Physical>::new((x, y).into(), (8, 8).into());

    koema_comp.motion(400.0, 300.0);
    let damage = draw(&mut koema_comp, 1).expect("the image moved: a frame is drawn");
    for at in [square(300, 250), square(400, 300)] {
        assert!(
            damage.iter().any(|r| r.contains_rect(at)),
            "{at:?} not in {damage:?}"
        );
    }

    koema_comp.release(BTN_LEFT);
    koema_comp.roundtrip(&mut dragger.app.client);
    let damage = draw(&mut koema_comp, 1).expect("the image went away: a frame is drawn");
    assert!(
        damage.iter().any(|r| r.contains_rect(square(400, 300))),
        "{damage:?}"
    );
}
