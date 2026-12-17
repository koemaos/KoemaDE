//! "Koema Comp sem tela": the login mode (`--login`), where Koema Comp only hosts the login screen: its
//! window is whole, and no shortcut is Koema Comp's but the switch to another TTY.

mod common;

use std::{cell::RefCell, rc::Rc};

use smithay::input::keyboard::Keycode;

use common::*;

const FULLSCREEN: u32 = 2;
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_F2: Keycode = Keycode::new(60 + 8);
const KEY_F4: Keycode = Keycode::new(62 + 8);

#[test]
fn the_login_screen_is_whole_on_the_monitor_though_it_never_asks_for_it() {
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.sync(&mut [&mut app]);

    // told at the first configure: it drew its 400x300 only after that
    assert_eq!(app.client.events.toplevel_sizes.last(), Some(&OUTPUT_SIZE));
    assert!(app.client.events.toplevel_states.contains(&FULLSCREEN));
    assert!(koema_comp.window(&app).is_fullscreen());
    assert_eq!(koema_comp.geometry(&app).loc, (0, 0).into());
}

#[test]
fn without_the_login_mode_a_new_window_is_not_whole() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.sync(&mut [&mut app]);
    assert!(!app.client.events.toplevel_states.contains(&FULLSCREEN));
}

#[test]
fn in_the_login_mode_only_the_tty_switch_is_a_shortcut() {
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    let switched = Rc::new(RefCell::new(Vec::new()));
    let record = switched.clone();
    koema_comp.state.switch_vt = Some(Box::new(move |vt| record.borrow_mut().push(vt)));
    let mut app = koema_comp.open_app(200, 100);

    koema_comp.chord(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F2]);
    // close the window and quit Koema Comp: for the login screen they are keys like any other
    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(*switched.borrow(), [2]);
    assert!(!app.client.events.close_requested);
    assert!(!koema_comp.state.quit_requested);
}

// in the rendered image's RGBA order; buffers are painted in memory order [B, G, R, A]
const GREEN: [u8; 4] = [0, 255, 0, 255];

/// RGBA of pixel (x, y) of the image of `output`, a monitor of `OUTPUT_SIZE`, drawn by the
/// software renderer.
fn pixel_on(koema_comp: &mut Headless, output: &smithay::output::Output, x: i32, y: i32) -> [u8; 4] {
    use smithay::backend::{
        allocator::Fourcc,
        renderer::{Bind, Offscreen, damage::OutputDamageTracker, gles::GlesTexture},
    };
    let mut renderer = software_renderer();
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut framebuffer = renderer.bind(&mut texture).unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(output);
    koema_comp::render::BackgroundEffects::default()
        .draw(
            &mut koema_comp.state,
            output,
            &mut renderer,
            &mut framebuffer,
            &mut damage_tracker,
            0,
        )
        .unwrap();
    let image = pixels(&mut renderer, &framebuffer);
    let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    image[i..i + 4].try_into().unwrap()
}

#[test]
fn the_login_screen_is_drawn_the_same_on_every_monitor() {
    let mut koema_comp = Headless::new();
    koema_comp.state.login_mode = true;
    let first = koema_comp.state.space.outputs().next().unwrap().clone();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let mut app = koema_comp.open_app(400, 300);
    // the whole monitor, painted green, as the login screen draws itself at the size it is told
    let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
    let green = |_, _| [0, 255, 0, 255];
    let buffer = app.client.painted_buffer(&app.shm, width, height, Some(green));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, width, height);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);

    assert_eq!(pixel_on(&mut koema_comp, &first, 100, 100), GREEN);
    assert_eq!(
        pixel_on(&mut koema_comp, &second, 100, 100),
        GREEN,
        "the second monitor shows it too"
    );
}

#[test]
fn without_the_login_mode_the_window_is_on_one_monitor_only() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    assert_ne!(pixel_on(&mut koema_comp, &second, 100, 100), GREEN);
}
