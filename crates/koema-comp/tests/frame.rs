//! "Koema Comp sem tela" and "imagem renderizada": the frame Koema Comp draws on the Wayland windows
//! that accept it.

mod common;

use koema_comp::{BTN_LEFT, frame::TITLE_BAR_HEIGHT, render::BackgroundEffects};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Offscreen,
            damage::OutputDamageTracker,
            gles::{GlesRenderer, GlesTexture},
        },
    },
    utils::{Rectangle, Transform},
};
use wayland_client::{WEnum, protocol::wl_shm};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1::Mode,
};

use common::{
    reference::{TOLERANCE, assert_matches_reference, max_channel_diff},
    *,
};

#[test]
fn an_app_that_accepts_gets_the_frame_and_one_that_insists_on_its_own_keeps_it() {
    let mut koema_comp = Headless::new();

    let accepts = koema_comp.open_decorated_app(400, 300, None);
    assert_eq!(
        accepts.client.events.decoration_modes,
        [WEnum::Value(Mode::ServerSide)],
        "Koema Comp says it prefers to draw the frame"
    );
    assert_eq!(
        koema_comp.geometry(&accepts),
        // in the middle of the monitor
        Rectangle::new((440, 194).into(), (400, 300 + TITLE_BAR_HEIGHT).into()),
        "the window counts its title bar"
    );

    let insists = koema_comp.open_decorated_app(400, 300, Some(Mode::ClientSide));
    assert_eq!(
        insists.client.events.decoration_modes.last(),
        Some(&WEnum::Value(Mode::ClientSide))
    );
    assert_eq!(koema_comp.geometry(&insists).size, (400, 300).into(), "no frame");

    let silent = koema_comp.open_app(400, 300);
    assert_eq!(
        koema_comp.geometry(&silent).size,
        (400, 300).into(),
        "an app that never asks draws its own frame"
    );
}

#[test]
fn the_app_is_asked_for_the_content_size_and_the_maximised_window_with_its_bar_fills_the_area() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    open_bar(&mut koema_comp, &mut shell);
    let mut app = koema_comp.open_decorated_app(400, 300, None);

    app.toplevel.set_maximized();
    koema_comp.roundtrip(&mut app.client);
    let area = koema_comp.usable_area();
    assert_eq!(
        app.client.events.toplevel_sizes.last(),
        Some(&(area.size.w, area.size.h - TITLE_BAR_HEIGHT)),
        "the content goes below the title bar"
    );

    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(
        koema_comp.geometry(&app),
        area,
        "the window with its title bar fills the usable area"
    );
}

#[test]
fn a_window_that_opens_maximised_gets_the_content_size_in_its_first_configure() {
    let mut koema_comp = Headless::new();
    let area = koema_comp.usable_area();
    let content = (area.size.w, area.size.h - TITLE_BAR_HEIGHT);
    let app = koema_comp.open_app_with(content.0, content.1, |client, toplevel| {
        let manager: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1 = client.bind(1);
        manager.get_toplevel_decoration(toplevel, &client.qh, ());
        toplevel.set_maximized();
    });
    assert_eq!(app.client.events.toplevel_sizes.first(), Some(&content));
    assert_eq!(koema_comp.geometry(&app), area);
}

/// A 400x300 framed window whose title bar starts at (100, 100).
fn framed_window(koema_comp: &mut Headless) -> App {
    let app = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&app, 100, 100);
    app
}

#[test]
fn dragging_the_title_bar_moves_the_window_without_reaching_the_app() {
    let mut koema_comp = Headless::new();
    let mut app = framed_window(&mut koema_comp);

    koema_comp.motion(150.0, 110.0);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.pointer_focus, None,
        "the title bar is not the app's"
    );

    koema_comp.press(BTN_LEFT);
    koema_comp.motion(250.0, 160.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(koema_comp.geometry(&app).loc, (200, 150).into());
    assert!(app.client.events.button_presses.is_empty());
}

#[test]
fn a_double_click_on_the_title_bar_maximises_and_another_restores() {
    let mut koema_comp = Headless::new();
    let mut app = framed_window(&mut koema_comp);

    koema_comp.click_at_time(150.0, 110.0, 1000);
    koema_comp.click_at_time(150.0, 110.0, 1200);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw_at_configured_size(&mut app);
    let area = koema_comp.usable_area();
    assert_eq!(koema_comp.geometry(&app), area, "maximised");

    koema_comp.click_at_time(150.0, 10.0, 2000);
    koema_comp.click_at_time(150.0, 10.0, 2200);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.toplevel_sizes.last(),
        Some(&(400, 300)),
        "restored: the size from before"
    );
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(
        koema_comp.geometry(&app),
        Rectangle::new((100, 100).into(), (400, 300 + TITLE_BAR_HEIGHT).into()),
        "and the place"
    );
}

#[test]
fn two_slow_clicks_on_the_title_bar_do_not_maximise() {
    let mut koema_comp = Headless::new();
    let mut app = framed_window(&mut koema_comp);
    let configures = app.client.events.toplevel_sizes.len();

    koema_comp.click_at_time(150.0, 110.0, 1000);
    koema_comp.click_at_time(150.0, 110.0, 2000);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(
        app.client.events.toplevel_sizes.len(),
        configures,
        "nothing changed"
    );
}

/// The middle of the maximise and the close buttons of a 400 px wide title bar at (100, 100).
const MINIMIZE: (f64, f64) = (100.0 + 400.0 - 2.0 * 46.0 - 23.0, 116.0);
const MAXIMIZE: (f64, f64) = (100.0 + 400.0 - 46.0 - 23.0, 116.0);
const CLOSE: (f64, f64) = (100.0 + 400.0 - 23.0, 116.0);

#[test]
fn the_close_button_asks_the_app_to_close_on_release_over_it() {
    let mut koema_comp = Headless::new();
    let mut app = framed_window(&mut koema_comp);

    koema_comp.motion(CLOSE.0, CLOSE.1);
    koema_comp.press(BTN_LEFT);
    koema_comp.sync(&mut [&mut app]);
    assert!(!app.client.events.close_requested, "nothing happens on press");

    koema_comp.release(BTN_LEFT);
    koema_comp.sync(&mut [&mut app]);
    assert!(app.client.events.close_requested);
}

#[test]
fn releasing_a_button_away_from_it_does_nothing() {
    let mut koema_comp = Headless::new();
    let mut app = framed_window(&mut koema_comp);
    let configures = app.client.events.toplevel_sizes.len();

    for button in [CLOSE, MAXIMIZE, MINIMIZE] {
        koema_comp.motion(button.0, button.1);
        koema_comp.press(BTN_LEFT);
        koema_comp.motion(150.0, 110.0);
        koema_comp.release(BTN_LEFT);
    }
    koema_comp.sync(&mut [&mut app]);
    assert!(!app.client.events.close_requested);
    assert_eq!(app.client.events.toplevel_sizes.len(), configures);
    assert_eq!(
        koema_comp.geometry(&app).loc,
        (100, 100).into(),
        "nor moves the window"
    );
}

#[test]
fn the_maximise_button_maximises_and_then_restores() {
    let mut koema_comp = Headless::new();
    let mut app = framed_window(&mut koema_comp);

    koema_comp.click(MAXIMIZE.0, MAXIMIZE.1);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw_at_configured_size(&mut app);
    let area = koema_comp.usable_area();
    assert_eq!(koema_comp.geometry(&app), area);

    // the button is now at the right end of the maximised bar
    koema_comp.click(f64::from(area.loc.x + area.size.w) - 46.0 - 23.0, 16.0);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(400, 300)));
}

// "Imagem renderizada": needs Mesa's software EGL device, like tests/blur.rs.

/// Solid blue content, as [B, G, R, A] in the app's buffer.
const BLUE: [u8; 4] = [255, 0, 0, 255];
const TITLE: &str = "Relatório trimestral de vendas de 2026 — Editor de texto";
/// The title bar of [`framed_window`] on the output: x, y, width, height.
const BAR: (i32, i32, i32, i32) = (100, 100, 400, 32);
/// Where the title may be written in that bar, left of the buttons; the font installed
/// decides its pixels, so the reference image leaves this part out.
const TEXT: (i32, i32, i32, i32) = (8, 0, 400 - 3 * 46 - 8, 32);

/// [`framed_window`] with solid blue content and no title, so no text drawn by the fonts
/// installed: its pixels are the same wherever the test runs.
fn blue_window(koema_comp: &mut Headless) -> App {
    let mut app = framed_window(koema_comp);
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(|_, _| BLUE));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

/// [`blue_window`] with a long title.
fn titled_window(koema_comp: &mut Headless) -> App {
    let mut app = blue_window(koema_comp);
    app.toplevel.set_title(TITLE.into());
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

#[test]
fn a_window_whose_buffer_has_no_alpha_channel_is_drawn_opaque_inside_the_frame() {
    let mut koema_comp = Headless::new();
    let mut app = framed_window(&mut koema_comp);
    // the X byte of XRGB8888 is padding; clients may leave it 0
    let buffer = app.client.painted_buffer_in(
        &app.shm,
        wl_shm::Format::Xrgb8888,
        400,
        300,
        Some(|_, _| [255, 0, 0, 0]),
    );
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
    let (left, top, right, bottom) = WINDOW;

    // the middle is in the opaque region, drawn without blending; the corner square is not
    assert_eq!(
        [
            pixel(&image, (left + right) / 2, (top + bottom) / 2),
            pixel(&image, left + 3, bottom - 4),
        ],
        [BLUE_ON_SCREEN; 2],
        "the middle of the content and inside the corner's curve"
    );
}

/// The window of [`framed_window`] on the output, title bar included: left, top, right and
/// bottom edges.
const WINDOW: (i32, i32, i32, i32) = (100, 100, 500, 432);
/// The output's pixel for the app's [`BLUE`].
const BLUE_ON_SCREEN: [u8; 4] = [0, 0, 255, 255];

/// The RGBA pixels of the part `(x, y, width, height)` of an output image.
fn crop(image: &[u8], (x, y, width, height): (i32, i32, i32, i32)) -> Vec<u8> {
    (y..y + height)
        .flat_map(|row| {
            let start = ((row * OUTPUT_SIZE.0 + x) * 4) as usize;
            image[start..start + (width * 4) as usize].to_vec()
        })
        .collect()
}

fn pixel(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    crop(image, (x, y, 1, 1)).try_into().unwrap()
}

/// The brightest channel in the text part of the bar at `BAR`.
fn brightest_text(image: &[u8]) -> u8 {
    let text = (BAR.0 + TEXT.0, BAR.1 + TEXT.1, TEXT.2, TEXT.3);
    crop(image, text)
        .chunks(4)
        .map(|p| p[..3].iter().copied().max().unwrap())
        .max()
        .unwrap()
}

#[test]
fn the_title_bar_shows_the_title_and_the_buttons_above_the_content() {
    let mut koema_comp = Headless::new();
    let _app = titled_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let image = render(&mut koema_comp, &mut Default::default(), &mut renderer);

    // left of the title, away from the rounded corner
    let background = pixel(&image, BAR.0 + 4, BAR.1 + 16);
    let mut bar = crop(&image, BAR);
    for y in TEXT.1..TEXT.1 + TEXT.3 {
        let start = ((y * BAR.2 + TEXT.0) * 4) as usize;
        bar[start..start + (TEXT.2 * 4) as usize].fill(0);
    }
    assert_matches_reference("title-bar", (BAR.2 as u32, BAR.3 as u32), &bar);

    assert!(
        brightest_text(&image) > background[0].max(background[1]).max(background[2]) + 100,
        "the title is written in light letters on the bar"
    );
    assert_eq!(
        pixel(&image, 300, BAR.1 + BAR.3),
        [0, 0, 255, 255],
        "the content is right below"
    );
    assert_ne!(pixel(&image, 300, BAR.1 + BAR.3 - 1), [0, 0, 255, 255]);
}

/// The close and the maximise buttons of the bar at `BAR`.
fn buttons(image: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let close = (BAR.0 + BAR.2 - 46, BAR.1, 46, 32);
    let maximize = (close.0 - 46, BAR.1, 46, 32);
    (crop(image, close), crop(image, maximize))
}

fn is_red([r, g, b, _]: [u8; 4]) -> bool {
    r > 150 && g < 90 && b < 90
}

#[test]
fn the_buttons_look_normal_under_the_pointer_and_pressed_and_close_turns_red() {
    let mut koema_comp = Headless::new();
    let _app = titled_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let mut draw = |koema_comp: &mut Headless| render(koema_comp, &mut Default::default(), &mut renderer);
    // a corner of the close button, away from its icon
    let corner = (BAR.0 + BAR.2 - 46 + 3, BAR.1 + 3);
    let minimize_button = (BAR.0 + BAR.2 - 3 * 46, BAR.1, 46, 32);

    let minimize = crop(&draw(&mut koema_comp), minimize_button);
    koema_comp.motion(MINIMIZE.0, MINIMIZE.1);
    let image = draw(&mut koema_comp);
    let hovered_minimize = crop(&image, minimize_button);
    assert_ne!(hovered_minimize, minimize);
    assert!(!is_red(pixel(&image, minimize_button.0 + 3, corner.1)));
    koema_comp.press(BTN_LEFT);
    let pressed_minimize = crop(&draw(&mut koema_comp), minimize_button);
    assert_ne!(pressed_minimize, hovered_minimize);
    assert_ne!(pressed_minimize, minimize);
    koema_comp.motion(150.0, 300.0);
    koema_comp.release(BTN_LEFT);

    let (close, maximize) = buttons(&draw(&mut koema_comp));

    koema_comp.motion(CLOSE.0, CLOSE.1);
    let image = draw(&mut koema_comp);
    let (hovered_close, same_maximize) = buttons(&image);
    assert!(
        is_red(pixel(&image, corner.0, corner.1)),
        "close turns red under the pointer"
    );
    assert_ne!(hovered_close, close);
    assert_eq!(same_maximize, maximize);

    koema_comp.press(BTN_LEFT);
    let image = draw(&mut koema_comp);
    let (pressed_close, _) = buttons(&image);
    assert!(is_red(pixel(&image, corner.0, corner.1)));
    assert_ne!(
        pressed_close, hovered_close,
        "pressed looks different from under the pointer"
    );
    koema_comp.motion(150.0, 300.0);
    koema_comp.release(BTN_LEFT);

    koema_comp.motion(MAXIMIZE.0, MAXIMIZE.1);
    let image = draw(&mut koema_comp);
    let (_, hovered_maximize) = buttons(&image);
    assert_ne!(hovered_maximize, maximize);
    assert!(!is_red(pixel(&image, corner.0 - 46, corner.1)));
    koema_comp.press(BTN_LEFT);
    let (_, pressed_maximize) = buttons(&draw(&mut koema_comp));
    assert_ne!(pressed_maximize, hovered_maximize);
}

#[test]
fn the_maximise_button_turns_into_restore_on_a_maximised_window() {
    let mut koema_comp = Headless::new();
    let mut app = titled_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let (_, maximize) = buttons(&render(&mut koema_comp, &mut Default::default(), &mut renderer));

    koema_comp.click(MAXIMIZE.0, MAXIMIZE.1);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw_at_configured_size(&mut app);
    koema_comp.motion(600.0, 600.0);
    let image = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    let restore = crop(&image, (OUTPUT_SIZE.0 - 2 * 46, 0, 46, 32));
    assert_ne!(restore, maximize);
}

#[test]
fn a_button_that_moves_away_from_the_still_pointer_is_no_longer_lit() {
    let mut koema_comp = Headless::new();
    let mut app = titled_window(&mut koema_comp);
    let mut renderer = software_renderer();

    koema_comp.click(MAXIMIZE.0, MAXIMIZE.1);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw_at_configured_size(&mut app);
    // the maximised bar is at the top now, away from the pointer
    let restore = (OUTPUT_SIZE.0 - 2 * 46, 0, 46, 32);
    let still = crop(
        &render(&mut koema_comp, &mut Default::default(), &mut renderer),
        restore,
    );
    koema_comp.motion(600.0, 600.0);
    let moved = crop(
        &render(&mut koema_comp, &mut Default::default(), &mut renderer),
        restore,
    );
    assert_eq!(still, moved);
}

#[test]
fn a_pressed_button_looks_pressed_only_under_the_pointer() {
    let mut koema_comp = Headless::new();
    let _app = titled_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let mut draw = |koema_comp: &mut Headless| render(koema_comp, &mut Default::default(), &mut renderer);

    koema_comp.motion(CLOSE.0, CLOSE.1);
    let (hovered_close, _) = buttons(&draw(&mut koema_comp));
    koema_comp.motion(MAXIMIZE.0, MAXIMIZE.1);
    let (_, hovered_maximize) = buttons(&draw(&mut koema_comp));
    koema_comp.motion(150.0, 300.0);
    let (close, _) = buttons(&draw(&mut koema_comp));

    koema_comp.motion(CLOSE.0, CLOSE.1);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(MAXIMIZE.0, MAXIMIZE.1);
    let (pressed_close, maximize) = buttons(&draw(&mut koema_comp));
    assert_eq!(pressed_close, close, "close is no longer under the pointer");
    assert_ne!(pressed_close, hovered_close);
    assert_eq!(maximize, hovered_maximize, "maximise is only under the pointer");
}

#[test]
fn the_title_of_an_inactive_window_is_dimmer() {
    let mut koema_comp = Headless::new();
    let _app = titled_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let active = brightest_text(&render(&mut koema_comp, &mut Default::default(), &mut renderer));

    let _other = koema_comp.open_app(50, 50); // takes the focus, away from the bar
    let inactive = brightest_text(&render(&mut koema_comp, &mut Default::default(), &mut renderer));
    assert!(inactive + 40 < active, "{inactive} is not dimmer than {active}");
}

#[test]
fn a_title_bar_is_drawn_again_only_when_it_changes() {
    let mut koema_comp = Headless::new();
    let mut app = titled_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(&koema_comp.output);
    let mut effects = BackgroundEffects::default();
    let mut drawn = |koema_comp: &mut Headless| {
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        effects
            .draw(
                &mut koema_comp.state,
                &koema_comp.output,
                &mut renderer,
                &mut framebuffer,
                &mut damage_tracker,
                1,
            )
            .unwrap()
            .is_some()
    };

    assert!(drawn(&mut koema_comp));
    assert!(!drawn(&mut koema_comp), "nothing changed");
    koema_comp.motion(150.0, 110.0);
    koema_comp.motion(250.0, 120.0);
    assert!(
        !drawn(&mut koema_comp),
        "the pointer crossing the title changes nothing"
    );
    koema_comp.motion(CLOSE.0, CLOSE.1);
    assert!(drawn(&mut koema_comp), "the button under the pointer lights up");
    koema_comp.motion(150.0, 110.0);
    assert!(drawn(&mut koema_comp));
    app.toplevel.set_title("Outro título".into());
    koema_comp.sync(&mut [&mut app]);
    assert!(drawn(&mut koema_comp), "a new title");
    assert!(!drawn(&mut koema_comp));
}

/// What Koema Comp draws behind the windows.
const CLEAR: [u8; 4] = [26, 26, 26, 255];

/// The left part of [`WINDOW`] with what is drawn around it, away from the buttons, whose
/// icons Cairo antialiases.
fn left_of_window(image: &[u8]) -> ((u32, u32), Vec<u8>) {
    let (left, top, _, bottom) = WINDOW;
    let margin = 24;
    let part = (left - margin, top - margin, 200, bottom - top + 2 * margin);
    ((part.2 as u32, part.3 as u32), crop(image, part))
}

#[test]
fn the_window_has_a_1px_border_highlighted_when_active_and_a_shadow() {
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let active = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    let (left, top, _, _) = WINDOW;
    let side = top + 100;

    let [r, g, b, _] = pixel(&active, left - 1, side);
    assert!(
        b > r + 60 && b > g + 40,
        "a highlighted border, not ({r}, {g}, {b})"
    );
    let shadow = pixel(&active, left - 4, side);
    assert!(
        shadow[..3].iter().all(|&c| c < CLEAR[0]),
        "a shadow, not {shadow:?}"
    );
    assert_eq!(pixel(&active, left - 23, side), CLEAR, "fading out");
    let (size, part) = left_of_window(&active);
    assert_matches_reference("frame-active", size, &part);

    let _other = koema_comp.open_app(50, 50); // takes the focus
    let inactive = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    let [r, g, b, _] = pixel(&inactive, left - 1, side);
    assert!(
        r.abs_diff(b) < 30 && r.abs_diff(g) < 30 && r > CLEAR[0],
        "a neutral border, not ({r}, {g}, {b})"
    );
    assert_eq!(pixel(&inactive, left - 4, side), shadow, "the same shadow");
    let (size, part) = left_of_window(&inactive);
    assert_matches_reference("frame-inactive", size, &part);
}

#[test]
fn a_maximised_window_has_square_corners_and_no_shadow() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    open_bar(&mut koema_comp, &mut shell); // transparent: a shadow would show through it
    let mut app = blue_window(&mut koema_comp);
    koema_comp.click(MAXIMIZE.0, MAXIMIZE.1);
    koema_comp.sync(&mut [&mut app]);
    let serial = *app.client.events.xdg_configures.last().unwrap();
    app.xdg_surface.ack_configure(serial);
    let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
    let buffer = app
        .client
        .painted_buffer(&app.shm, width, height, Some(|_, _| BLUE));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    koema_comp.motion(600.0, 300.0);
    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());

    let area = koema_comp.usable_area();
    let (right, bottom) = (area.size.w - 1, area.size.h - 1);
    assert_eq!(
        pixel(&image, 0, 0),
        pixel(&image, 20, 16),
        "the title bar's corner"
    );
    assert_eq!(pixel(&image, 0, bottom), BLUE_ON_SCREEN, "the content's corners");
    assert_eq!(pixel(&image, right, bottom), BLUE_ON_SCREEN);
    assert_eq!(
        pixel(&image, 300, bottom + 1),
        CLEAR,
        "no border nor shadow under it"
    );
    assert_eq!(pixel(&image, 300, bottom + 4), CLEAR);
    let corner = (0, bottom + 1 - 40, 64, 48);
    assert_matches_reference(
        "frame-maximized",
        (corner.2 as u32, corner.3 as u32),
        &crop(&image, corner),
    );
}

/// The window mode draws its monitor upside down (`Flipped180`), as GL counts rows from the
/// bottom: the corners must be cut there just as on an upright monitor.
#[test]
fn the_corners_are_cut_alike_on_a_monitor_drawn_upside_down() {
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let upright = render(&mut koema_comp, &mut Default::default(), &mut renderer);

    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    let mut damage_tracker = OutputDamageTracker::new(OUTPUT_SIZE, 1.0, Transform::Flipped180);
    BackgroundEffects::default()
        .draw(
            &mut koema_comp.state,
            &koema_comp.output,
            &mut renderer,
            &mut framebuffer,
            &mut damage_tracker,
            0,
        )
        .unwrap();
    let upside_down = pixels(&mut renderer, &framebuffer);
    let turned: Vec<u8> = upside_down
        .chunks(OUTPUT_SIZE.0 as usize * 4)
        .rev()
        .flatten()
        .copied()
        .collect();
    assert!(max_channel_diff(&turned, &upright) <= TOLERANCE);
}

#[test]
fn a_still_window_on_two_monitors_is_drawn_once_on_each() {
    let mut koema_comp = Headless::new();
    let next = koema_comp.add_output(OUTPUT_SIZE);
    // each monitor has its own bar and shadow for the window
    koema_comp.state.set_output_scale(&next, 2.0);
    let app = blue_window(&mut koema_comp);
    // its frame reaches the next monitor
    koema_comp.place(&app, OUTPUT_SIZE.0 - 200, 100);

    let mut renderer = software_renderer();
    let mut monitors: Vec<_> = [koema_comp.output.clone(), next]
        .into_iter()
        .map(|output| {
            let texture: GlesTexture = renderer
                .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
                .unwrap();
            let damage_tracker = OutputDamageTracker::from_output(&output);
            (output, texture, damage_tracker, BackgroundEffects::default())
        })
        .collect();
    let mut drawn = |koema_comp: &mut Headless| -> Vec<bool> {
        monitors
            .iter_mut()
            .map(|(output, texture, damage_tracker, effects)| {
                let mut framebuffer = renderer.bind(texture).unwrap();
                effects
                    .draw(
                        &mut koema_comp.state,
                        output,
                        &mut renderer,
                        &mut framebuffer,
                        damage_tracker,
                        1,
                    )
                    .unwrap()
                    .is_some()
            })
            .collect()
    };
    assert_eq!(drawn(&mut koema_comp), [true, true]);
    assert_eq!(drawn(&mut koema_comp), [false, false], "nothing changed");
}

#[test]
fn the_shadow_shows_on_the_next_monitor_though_the_window_does_not_reach_it() {
    let mut koema_comp = Headless::new();
    let next = koema_comp.add_output(OUTPUT_SIZE); // right of the first one
    let app = blue_window(&mut koema_comp);
    // 10 px short of the next monitor: further than the resize strip, nearer than the shadow
    koema_comp.place(&app, OUTPUT_SIZE.0 - 400 - 10, 100);

    let mut renderer = software_renderer();
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    BackgroundEffects::default()
        .draw(
            &mut koema_comp.state,
            &next,
            &mut renderer,
            &mut framebuffer,
            &mut OutputDamageTracker::from_output(&next),
            0,
        )
        .unwrap();
    let image = pixels(&mut renderer, &framebuffer);
    let [r, ..] = pixel(&image, 0, 200);
    assert!(r < CLEAR[0], "the shadow's end, not {r}");
}

#[test]
fn a_window_that_draws_its_own_frame_gets_no_corners_border_nor_shadow() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_decorated_app(400, 300, Some(Mode::ClientSide));
    koema_comp.place(&app, 100, 100);
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(|_, _| BLUE));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());

    for (x, y) in [(100, 100), (499, 100), (100, 399), (499, 399)] {
        assert_eq!(pixel(&image, x, y), BLUE_ON_SCREEN, "the corner at ({x}, {y})");
    }
    for x in [99, 96] {
        assert_eq!(pixel(&image, x, 200), CLEAR, "nothing beside it at x {x}");
    }
}

#[test]
fn rounded_corners_clip_the_frame_and_the_apps_solid_content() {
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
    let (left, top, right, bottom) = WINDOW;
    let bar = pixel(&image, left + 20, top + 2);

    for (x, y) in [(left, top), (right - 1, top)] {
        assert_ne!(
            pixel(&image, x, y),
            bar,
            "the title bar's corner at ({x}, {y}) is cut"
        );
    }
    for (x, y) in [(left, bottom - 1), (right - 1, bottom - 1)] {
        assert_ne!(
            pixel(&image, x, y),
            BLUE_ON_SCREEN,
            "the content's corner at ({x}, {y}) is cut"
        );
    }
    assert_eq!(
        pixel(&image, left, bottom - 9),
        BLUE_ON_SCREEN,
        "the side, above the curve"
    );
    assert_eq!(
        pixel(&image, left + 8, bottom - 1),
        BLUE_ON_SCREEN,
        "the bottom, right of the curve"
    );
    assert_eq!(
        pixel(&image, left + 3, bottom - 4),
        BLUE_ON_SCREEN,
        "inside the curve"
    );

    let corner = 12;
    assert_matches_reference(
        "corners-clip-solid-content",
        (corner as u32, corner as u32),
        &crop(&image, (left, bottom - corner, corner, corner)),
    );
}

/// `rect`, in logical pixels, on a monitor at `scale`: in its pixels, rounded.
fn scaled((x, y, width, height): (i32, i32, i32, i32), scale: f64) -> (i32, i32, i32, i32) {
    let at = |v: i32| (f64::from(v) * scale).round() as i32;
    (at(x), at(y), at(x + width) - at(x), at(y + height) - at(y))
}

/// How sharp the title is: the biggest step in brightness between two neighbour pixels of
/// the text, against the step from the bar to the brightest letter. A bar drawn at scale 1
/// and stretched spreads every edge over more pixels, so its steps are smaller.
fn title_sharpness(image: &[u8], scale: f64) -> f64 {
    let (x, y, width, height) = scaled((BAR.0 + TEXT.0, BAR.1 + TEXT.1, TEXT.2, TEXT.3), scale);
    let light = |x: i32, y: i32| i32::from(*pixel(image, x, y)[..3].iter().max().unwrap());
    let background = light(x - 2, y + height / 2);
    let mut brightest = 0;
    let mut step = 0;
    for row in y..y + height - 1 {
        for column in x..x + width - 1 {
            let here = light(column, row);
            brightest = brightest.max(here);
            step = step
                .max(here.abs_diff(light(column + 1, row)))
                .max(here.abs_diff(light(column, row + 1)));
        }
    }
    f64::from(step) / f64::from(brightest - background)
}

/// [`blue_window`] on a monitor at `scale`, drawn.
fn blue_window_at(renderer: &mut GlesRenderer, scale: f64) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, scale);
    let _app = blue_window(&mut koema_comp);
    render(&mut koema_comp, &mut Default::default(), renderer)
}

#[test]
fn the_border_and_shadow_are_drawn_in_the_monitors_pixels() {
    let mut renderer = software_renderer();
    let (left, top, _, _) = WINDOW;
    let border = pixel(&blue_window_at(&mut renderer, 1.0), left - 1, top + 100);

    for (scale, wide) in [(2.0, 2), (1.25, 1)] {
        let image = blue_window_at(&mut renderer, scale);
        let (x, y, _, _) = scaled((left, top + 100, 0, 0), scale);
        assert_eq!(pixel(&image, x, y), BLUE_ON_SCREEN, "the content at {scale}");
        for i in 1..=wide {
            let edge = pixel(&image, x - i, y);
            assert!(
                max_channel_diff(&edge, &border) <= TOLERANCE,
                "a sharp border {i} px out at {scale}: {edge:?}, not {border:?}"
            );
        }
        let shadow = pixel(&image, x - wide - 2, y);
        assert!(
            shadow[..3].iter().all(|&c| c < CLEAR[0]),
            "a shadow at {scale}: {shadow:?}"
        );
        let (part, size) = (left_of_window_at(scale), scaled_size(scale));
        assert_matches_reference(&format!("frame-scale-{scale}"), size, &crop(&image, part));
    }
}

#[test]
fn the_border_meets_the_content_on_a_monitor_at_a_fractional_place_and_scale() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    // 1280 pixels at 1.5 are 853.33 logical: the next monitor starts at 854
    koema_comp.state.set_output_scale(&first, 1.5);
    // chosen, so that plugging the next one in, which may change the scales, keeps it
    koema_comp.state.chosen_scales.insert(first.name(), 1.5);
    let next = koema_comp.add_output(OUTPUT_SIZE);
    koema_comp.state.set_output_scale(&next, 1.25);
    let app = blue_window(&mut koema_comp);
    koema_comp.place(&app, 854 + 102, 100);

    let mut renderer = software_renderer();
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    BackgroundEffects::default()
        .draw(
            &mut koema_comp.state,
            &next,
            &mut renderer,
            &mut framebuffer,
            &mut OutputDamageTracker::from_output(&next),
            0,
        )
        .unwrap();
    let image = pixels(&mut renderer, &framebuffer);
    drop(framebuffer);

    let border = [106, 174, 240, 255];
    let row = 250;
    let blue: Vec<i32> = (0..OUTPUT_SIZE.0)
        .filter(|&x| pixel(&image, x, row) == BLUE_ON_SCREEN)
        .collect();
    let (first_blue, last_blue) = (blue[0], *blue.last().unwrap());
    for x in [first_blue - 1, last_blue + 1] {
        let edge = pixel(&image, x, row);
        assert!(
            max_channel_diff(&edge, &border) <= TOLERANCE,
            "the border right beside the content at x {x}: {edge:?}"
        );
    }
}

/// The top left part of [`WINDOW`] with what is drawn around it, on a monitor at `scale`,
/// in its pixels: away from the buttons, whose icons Cairo antialiases.
fn left_of_window_at(scale: f64) -> (i32, i32, i32, i32) {
    let (left, top, _, _) = WINDOW;
    scaled((left - 24, top - 24, 120, 200), scale)
}

fn scaled_size(scale: f64) -> (u32, u32) {
    let (_, _, width, height) = left_of_window_at(scale);
    (width as u32, height as u32)
}

#[test]
fn the_title_is_drawn_at_the_monitors_scale_whole_or_fractional() {
    let mut renderer = software_renderer();
    let sharpness = [1.0, 2.0, 1.25].map(|scale| {
        let mut koema_comp = Headless::new();
        let output = koema_comp.output.clone();
        koema_comp.state.set_output_scale(&output, scale);
        let _app = titled_window(&mut koema_comp);
        let image = render(&mut koema_comp, &mut Default::default(), &mut renderer);
        title_sharpness(&image, scale)
    });
    eprintln!("sharpness at scales 1, 2 and 1.25: {sharpness:?}");
    // as sharp as at scale 1, with the fonts installed; stretched, it was 0.55 and 0.85 of it
    assert!(
        sharpness[1..].iter().all(|&s| s > 0.93 * sharpness[0]),
        "a blurry title: {sharpness:?}"
    );
}

/// A directory standing for `~/.config/koema/`, with `shell.toml` choosing the built-in Tema that
/// is `scheme`, "light" or "dark".
fn appearance(name: &str, scheme: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    save_scheme(&dir, scheme);
    dir
}

fn save_scheme(dir: &std::path::Path, scheme: &str) {
    let tema = match scheme {
        "light" => "Koema Claro",
        _ => "Koema Escuro",
    };
    std::fs::write(dir.join("shell.toml"), format!("theme = \"{tema}\"\n")).unwrap();
}

/// The darkest channel in the text part of the bar at `BAR`.
fn darkest_text(image: &[u8]) -> u8 {
    let text = (BAR.0 + TEXT.0, BAR.1 + TEXT.1, TEXT.2, TEXT.3);
    crop(image, text)
        .chunks(4)
        .map(|p| p[..3].iter().copied().min().unwrap())
        .min()
        .unwrap()
}

/// The Tema chosen, read again, draws the Moldura of the windows already open in the palette of
/// its claro ou escuro, the active and the inactive ones, and back.
#[test]
fn the_tema_chosen_draws_the_open_windows_moldura_again_in_its_palette() {
    let dir = appearance("moldura-light", "light");
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let (left, top, _, _) = WINDOW;
    let side = top + 100;

    // drawn dark first, as without the file, so the light one must replace what is kept
    let (size, part) = left_of_window(&render(&mut koema_comp, &mut Default::default(), &mut renderer));
    assert_matches_reference("frame-active", size, &part);
    koema_comp.state.load_config(&dir);
    let active = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    let bar = pixel(&active, left + 4, top + 16);
    assert!(bar[..3].iter().all(|&c| c > 230), "a light bar, not {bar:?}");
    let [r, g, b, _] = pixel(&active, left - 1, side);
    assert!(
        b > r + 60 && b > g + 40,
        "a highlighted border, not ({r}, {g}, {b})"
    );
    let (size, part) = left_of_window(&active);
    assert_matches_reference("frame-light-active", size, &part);

    let _other = koema_comp.open_app(50, 50); // takes the focus
    let inactive = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    let [r, g, b, _] = pixel(&inactive, left - 1, side);
    assert!(
        r.abs_diff(b) < 30 && r.abs_diff(g) < 30 && r > CLEAR[0] + 100,
        "a neutral light border, not ({r}, {g}, {b})"
    );
    let (size, part) = left_of_window(&inactive);
    assert_matches_reference("frame-light-inactive", size, &part);

    save_scheme(&dir, "dark");
    koema_comp.state.load_config(&dir);
    let (size, part) = left_of_window(&render(&mut koema_comp, &mut Default::default(), &mut renderer));
    assert_matches_reference("frame-inactive", size, &part);
}

/// Alto contraste: the Moldura's borders are 2 px and strong, the active one in the
/// highlight of the variant's palette, the inactive one in its dimmed colour.
#[test]
fn high_contrast_draws_a_thicker_stronger_border() {
    let dir = appearance("moldura-high-contrast", "dark");
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let (left, top, _, _) = WINDOW;
    let side = top + 100;
    let normal = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    assert!(pixel(&normal, left - 2, side)[2] < 100, "only 1 px without it");

    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nhigh_contrast = true\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    let active = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    for x in [left - 1, left - 2] {
        let [r, g, b, _] = pixel(&active, x, side);
        assert!(
            r.abs_diff(130) < 12 && g.abs_diff(190) < 12 && b.abs_diff(255) < 12,
            "the highlight at {x}, not ({r}, {g}, {b})"
        );
    }
    let _other = koema_comp.open_app(50, 50); // takes the focus
    let inactive = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    let [r, g, b, _] = pixel(&inactive, left - 1, side);
    assert!(
        r.abs_diff(190) < 12 && g.abs_diff(190) < 12 && b.abs_diff(190) < 12,
        "a strong neutral border, not ({r}, {g}, {b})"
    );
}

#[test]
fn the_light_moldura_writes_the_title_and_the_buttons_dark_dimmer_when_inactive() {
    let dir = appearance("moldura-light-title", "light");
    let mut koema_comp = Headless::new();
    koema_comp.state.load_config(&dir);
    let _app = titled_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let image = render(&mut koema_comp, &mut Default::default(), &mut renderer);

    let background = pixel(&image, BAR.0 + 4, BAR.1 + 16);
    let active = darkest_text(&image);
    assert!(
        active + 150 < background[0].min(background[1]).min(background[2]),
        "the title is written in dark letters on the light bar: {active} on {background:?}"
    );
    let (close, maximize) = buttons(&image);
    for icon in [close, maximize] {
        let darkest = icon
            .chunks(4)
            .map(|p| p[..3].iter().copied().min().unwrap())
            .min();
        assert!(darkest.unwrap() < 100, "a dark icon on the light bar");
    }

    let _other = koema_comp.open_app(50, 50); // takes the focus
    let inactive = darkest_text(&render(&mut koema_comp, &mut Default::default(), &mut renderer));
    assert!(inactive > active + 40, "{inactive} is not dimmer than {active}");
    assert!(inactive + 80 < background[0], "and still readable");
}

/// The pixel of the Moldura's bar, after `event_loop` has had up to 10 s to change it from `before`.
fn bar_after_saving(
    koema_comp: &mut Headless,
    renderer: &mut GlesRenderer,
    event_loop: &mut smithay::reexports::calloop::EventLoop<'_, koema_comp::State>,
    before: [u8; 4],
) -> [u8; 4] {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        event_loop
            .dispatch(Some(std::time::Duration::from_millis(50)), &mut koema_comp.state)
            .unwrap();
        let image = render(koema_comp, &mut Default::default(), renderer);
        let now = pixel(&image, WINDOW.0 + 4, WINDOW.1 + 16);
        if now != before || std::time::Instant::now() > deadline {
            break now;
        }
    }
}

/// Saving `shell.toml`, or the file of the Tema it chooses, changes the Moldura without a restart:
/// the Tema says claro ou escuro, and `appearance.toml` no longer does.
#[test]
fn saving_the_tema_changes_the_moldura_without_a_restart() {
    let dir = appearance("moldura-saved", "dark");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let mut event_loop = smithay::reexports::calloop::EventLoop::try_new().unwrap();
    koema_comp::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    let dark = pixel(
        &render(&mut koema_comp, &mut Default::default(), &mut renderer),
        WINDOW.0 + 4,
        WINDOW.1 + 16,
    );
    assert!(dark[..3].iter().all(|&c| c < 60), "dark, not {dark:?}");

    // saved as editors and the Painel de Configurações do: a new file renamed over the old one
    std::fs::write(dir.join("shell.toml.new"), "theme = \"Koema Claro\"\n").unwrap();
    std::fs::rename(dir.join("shell.toml.new"), dir.join("shell.toml")).unwrap();
    let light = bar_after_saving(&mut koema_comp, &mut renderer, &mut event_loop, dark);
    assert!(light[..3].iter().all(|&c| c > 230), "light, not {light:?}");

    // the old key of appearance.toml chooses nothing, saved or not
    std::fs::write(dir.join("appearance.toml.new"), "color_scheme = \"dark\"\n").unwrap();
    std::fs::rename(dir.join("appearance.toml.new"), dir.join("appearance.toml")).unwrap();
    for _ in 0..4 {
        event_loop
            .dispatch(Some(std::time::Duration::from_millis(50)), &mut koema_comp.state)
            .unwrap();
    }
    let still = pixel(
        &render(&mut koema_comp, &mut Default::default(), &mut renderer),
        WINDOW.0 + 4,
        WINDOW.1 + 16,
    );
    assert_eq!(still, light, "the Tema alone says claro ou escuro");

    // a Tema of the user's, which says it is dark, and then the same file saying it is light
    std::fs::write(dir.join("themes/mine.css"), "* { -koema-color-scheme: dark; }\n").unwrap();
    std::fs::write(dir.join("shell.toml.new"), "theme = \"mine.css\"\n").unwrap();
    std::fs::rename(dir.join("shell.toml.new"), dir.join("shell.toml")).unwrap();
    let mine = bar_after_saving(&mut koema_comp, &mut renderer, &mut event_loop, light);
    assert!(
        mine[..3].iter().all(|&c| c < 60),
        "the file says dark, not {mine:?}"
    );
    std::fs::write(
        dir.join("themes/mine.css.new"),
        "* { -koema-color-scheme: light; }\n",
    )
    .unwrap();
    std::fs::rename(dir.join("themes/mine.css.new"), dir.join("themes/mine.css")).unwrap();
    let edited = bar_after_saving(&mut koema_comp, &mut renderer, &mut event_loop, mine);
    assert!(
        edited[..3].iter().all(|&c| c > 230),
        "the file says light now, not {edited:?}"
    );
}

/// The file of a Tema chosen by a path outside `themes/` is read again when it is saved, as one in
/// `themes/` is, and so is the one `shell.toml` chooses next.
#[test]
fn a_tema_chosen_by_a_path_outside_themes_changes_the_moldura_when_its_file_is_saved() {
    let dir = appearance("moldura-outside", "dark");
    let outside = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("outside-themes-moldura");
    let _ = std::fs::remove_dir_all(&outside);
    let (first, second) = (outside.join("first/mine.css"), outside.join("second/mine.css"));
    for file in [&first, &second] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "* { -koema-color-scheme: dark; }\n").unwrap();
    }
    let choose = |file: &std::path::Path| {
        std::fs::write(
            dir.join("shell.toml.new"),
            format!("theme = \"{}\"\n", file.display()),
        )
        .unwrap();
        std::fs::rename(dir.join("shell.toml.new"), dir.join("shell.toml")).unwrap();
    };
    let save = |file: &std::path::Path, scheme: &str| {
        let new = file.with_extension("css.new");
        std::fs::write(&new, format!("* {{ -koema-color-scheme: {scheme}; }}\n")).unwrap();
        std::fs::rename(new, file).unwrap();
    };
    choose(&first);
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    koema_comp.state.load_config(&dir);
    let mut renderer = software_renderer();
    let mut event_loop = smithay::reexports::calloop::EventLoop::try_new().unwrap();
    koema_comp::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    let dark = pixel(
        &render(&mut koema_comp, &mut Default::default(), &mut renderer),
        WINDOW.0 + 4,
        WINDOW.1 + 16,
    );
    assert!(dark[..3].iter().all(|&c| c < 60), "dark, not {dark:?}");

    save(&first, "light");
    let light = bar_after_saving(&mut koema_comp, &mut renderer, &mut event_loop, dark);
    assert!(light[..3].iter().all(|&c| c > 230), "light, not {light:?}");

    // another Tema chosen, which says dark; its folder is watched from the saving of `shell.toml`
    choose(&second);
    let dark = bar_after_saving(&mut koema_comp, &mut renderer, &mut event_loop, light);
    assert!(dark[..3].iter().all(|&c| c < 60), "dark again, not {dark:?}");
    save(&second, "light");
    let light = bar_after_saving(&mut koema_comp, &mut renderer, &mut event_loop, dark);
    assert!(light[..3].iter().all(|&c| c > 230), "light again, not {light:?}");
    // the one that is no longer chosen changes nothing
    save(&first, "dark");
    for _ in 0..4 {
        event_loop
            .dispatch(Some(std::time::Duration::from_millis(50)), &mut koema_comp.state)
            .unwrap();
    }
    let still = pixel(
        &render(&mut koema_comp, &mut Default::default(), &mut renderer),
        WINDOW.0 + 4,
        WINDOW.1 + 16,
    );
    assert_eq!(still, light);
}

/// A Tema whose CSS has an error still says its claro ou escuro to Koema Comp, which cannot read CSS:
/// the one rule, which the Koema Shell, the Painel de Configurações and the lock go by too.
#[test]
fn a_tema_with_an_error_in_its_css_still_says_its_claro_ou_escuro_to_the_moldura() {
    let dir = appearance("moldura-broken-css", "dark");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes/broken.css"),
        "* { -koema-color-scheme: light; }\n.taskbar { color: notacolor;\n",
    )
    .unwrap();
    std::fs::write(dir.join("shell.toml"), "theme = \"broken.css\"\n").unwrap();
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    koema_comp.state.load_config(&dir);
    let bar = pixel(
        &render(&mut koema_comp, &mut Default::default(), &mut renderer),
        WINDOW.0 + 4,
        WINDOW.1 + 16,
    );
    assert!(
        bar[..3].iter().all(|&c| c > 230),
        "the file says light, not {bar:?}"
    );
}

/// A Tema of the user's with no claro ou escuro in it is dark, as is one that is not there.
#[test]
fn a_tema_that_says_nothing_or_is_gone_draws_the_dark_moldura() {
    let dir = appearance("moldura-silent", "light");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let bar = |koema_comp: &mut Headless, renderer: &mut GlesRenderer| {
        let image = render(koema_comp, &mut Default::default(), renderer);
        pixel(&image, WINDOW.0 + 4, WINDOW.1 + 16)
    };
    koema_comp.state.load_config(&dir);
    let light = bar(&mut koema_comp, &mut renderer);
    assert!(light[..3].iter().all(|&c| c > 230), "light, not {light:?}");

    std::fs::write(dir.join("themes/silent.css"), ".taskbar { color: red; }\n").unwrap();
    std::fs::write(dir.join("shell.toml"), "theme = \"silent.css\"\n").unwrap();
    koema_comp.state.load_config(&dir);
    let silent = bar(&mut koema_comp, &mut renderer);
    assert!(silent[..3].iter().all(|&c| c < 60), "dark, not {silent:?}");

    std::fs::write(dir.join("shell.toml"), "theme = \"Koema Claro\"\n").unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(bar(&mut koema_comp, &mut renderer), light);
    std::fs::write(dir.join("shell.toml"), "theme = \"gone.css\"\n").unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(bar(&mut koema_comp, &mut renderer), silent);
}

/// Saving `koema-comp.toml` changes the corners and the shadow of the windows
/// already open, and the border stays.
#[test]
fn saving_koema_comp_toml_changes_the_corners_and_the_shadow_without_a_restart() {
    let dir = appearance("frame-corners-saved", "dark");
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let mut event_loop = smithay::reexports::calloop::EventLoop::try_new().unwrap();
    koema_comp::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    let (left, top, _, bottom) = WINDOW;
    let side = top + 100;
    let before = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    assert_ne!(pixel(&before, left, bottom - 1), BLUE_ON_SCREEN, "a round corner");
    assert_ne!(pixel(&before, left - 4, side), CLEAR, "a shadow");

    std::fs::write(
        dir.join("koema-comp.toml.new"),
        "[frame]\ncorner_radius = 0\nshadow = false\n",
    )
    .unwrap();
    std::fs::rename(dir.join("koema-comp.toml.new"), dir.join("koema-comp.toml")).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let square = loop {
        event_loop
            .dispatch(Some(std::time::Duration::from_millis(50)), &mut koema_comp.state)
            .unwrap();
        let now = render(&mut koema_comp, &mut Default::default(), &mut renderer);
        if pixel(&now, left, bottom - 1) == BLUE_ON_SCREEN || std::time::Instant::now() > deadline {
            break now;
        }
    };
    assert_eq!(
        pixel(&square, left, bottom - 1),
        BLUE_ON_SCREEN,
        "a square corner"
    );
    assert_eq!(
        pixel(&square, left, top),
        pixel(&square, left + 20, top + 2),
        "the title bar's corner too"
    );
    assert_eq!(pixel(&square, left - 4, side), CLEAR, "no shadow");
    assert_eq!(pixel(&square, left - 2, side), CLEAR);
    let [r, g, b, _] = pixel(&square, left - 1, side);
    assert!(
        b > r + 60 && b > g + 40,
        "the highlighted border stays, not ({r}, {g}, {b})"
    );
}

/// Drawn only where damaged, as the real backends draw, another radius or shadow still leaves
/// the screen as a drawing from scratch would.
#[test]
fn a_new_radius_or_shadow_is_drawn_where_only_the_damage_is_drawn_again() {
    let mut koema_comp = Headless::new();
    let _app = blue_window(&mut koema_comp);
    let mut renderer = software_renderer();
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(&koema_comp.output);
    let mut effects = BackgroundEffects::default();
    for (name, text) in [
        ("damage-16", "[frame]\ncorner_radius = 16\n"),
        ("damage-0", "[frame]\ncorner_radius = 0\nshadow = false\n"),
        ("damage-8", "[frame]\nshadow = true\n"),
        ("damage-12", "[frame]\ncorner_radius = 12\nshadow = false\n"),
    ] {
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        effects
            .draw(
                &mut koema_comp.state,
                &koema_comp.output,
                &mut renderer,
                &mut framebuffer,
                &mut damage_tracker,
                0,
            )
            .unwrap();
        drop(framebuffer);
        koema_comp.configure(name, text);
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        effects
            .draw(
                &mut koema_comp.state,
                &koema_comp.output,
                &mut renderer,
                &mut framebuffer,
                &mut damage_tracker,
                // the buffer holds the last frame: only the damage is drawn
                1,
            )
            .unwrap();
        let damaged = pixels(&mut renderer, &framebuffer);
        drop(framebuffer);
        let fresh = render(&mut koema_comp, &mut Default::default(), &mut renderer);
        assert!(max_channel_diff(&damaged, &fresh) <= TOLERANCE, "after {text:?}");
    }
}

#[test]
fn the_largest_corners_are_cut_round_with_the_border_and_the_shadow() {
    let mut koema_comp = Headless::new();
    koema_comp.configure("frame-corners-16", "[frame]\ncorner_radius = 16\n");
    let _app = blue_window(&mut koema_comp);
    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
    let (left, _, _, bottom) = WINDOW;
    // inside the default curve of 8, outside this one
    assert_ne!(pixel(&image, left + 3, bottom - 4), BLUE_ON_SCREEN);
    assert_eq!(pixel(&image, left + 8, bottom - 8), BLUE_ON_SCREEN);
    let corner = (left - 16, bottom - 24, 40, 40);
    assert_matches_reference(
        "frame-corners-16",
        (corner.2 as u32, corner.3 as u32),
        &crop(&image, corner),
    );
}
