//! The monitors turned off by a command, nothing drawn and no app asked for
//! frames meanwhile, and on again at the user's first press or movement.

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use common::{input::User, *};
use koema_comp::{query::answer, render::BackgroundEffects};
use serde_json::Value;

fn command(koema_comp: &mut Headless, name: &str) -> Value {
    let reply = answer(
        &mut koema_comp.state,
        format!(r#"{{"command":"{name}"}}"#).as_bytes(),
    );
    serde_json::from_slice(&reply).unwrap()
}

#[test]
fn turned_off_nothing_is_drawn_and_no_app_is_asked_for_a_frame_until_they_are_on_again() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let mut app = koema_comp.open_app(400, 300);

    let reply = command(&mut koema_comp, "power-off-monitors");
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(reply.get("error").is_none(), "{reply}");
    assert!(
        koema_comp.state.monitors_off(),
        "and the command itself does not turn them on"
    );

    // an app that draws by itself: a frame would turn the monitor on
    let asked = Arc::new(AtomicBool::new(false));
    app.surface.frame(&app.client.qh, asked.clone());
    let buffer = app.client.shm_buffer(&app.shm, 400, 300);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    assert!(!koema_comp.state.redraw_queued_on(&output));
    let later = Instant::now() + Duration::from_secs(1);
    assert_eq!(koema_comp.state.send_frame_callbacks(&output, false, later), None);
    koema_comp.roundtrip(&mut app.client);
    assert!(
        !asked.load(Ordering::SeqCst),
        "a player or a game may stop drawing"
    );

    let reply = command(&mut koema_comp, "power-on-monitors");
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(!koema_comp.state.monitors_off());
    assert!(
        koema_comp.state.redraw_queued_on(&output),
        "all of it is drawn again"
    );
    koema_comp.state.send_frame_callbacks(&output, true, later);
    koema_comp.roundtrip(&mut app.client);
    assert!(asked.load(Ordering::SeqCst));
}

#[test]
fn a_press_or_a_movement_turns_them_on_and_what_ends_one_or_a_device_plugged_in_does_not() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let mut app = koema_comp.open_app(400, 300);

    for does in [User::KeyUp, User::ButtonUp, User::PlugsIn] {
        koema_comp.state.power_off_monitors().unwrap();
        koema_comp.user(does);
        assert!(koema_comp.state.monitors_off(), "{does:?}");
    }
    for does in [User::KeyDown, User::ButtonDown, User::Moves] {
        koema_comp.state.power_off_monitors().unwrap();
        koema_comp.user(does);
        assert!(!koema_comp.state.monitors_off(), "{does:?}");
        assert!(koema_comp.state.redraw_queued_on(&output), "{does:?}");
    }

    // and the key that turned them on went to the window that had the keyboard
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.keys.len(), 1, "{:?}", app.client.events.keys);
}

#[test]
fn the_picture_query_is_answered_with_the_monitors_off_and_leaves_them_off() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let _app = koema_comp.open_app(400, 300);
    // `--screen-pictures-for-all-apps`
    koema_comp.state.screen_pictures_for_all_apps = true;
    koema_comp.state.power_off_monitors().unwrap();

    let path = std::env::temp_dir().join(format!("koema-comp-off-{}.ppm", std::process::id()));
    let request = format!(r#"{{"query":"picture","path":"{}"}}"#, path.display());
    answer(&mut koema_comp.state, request.as_bytes());
    // what the real session does for a monitor turned off, instead of drawing a frame
    let mut renderer = software_renderer();
    BackgroundEffects::default().picture_without_a_frame(&mut koema_comp.state, &output, &mut renderer);

    let picture = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(picture.starts_with(b"P6\n1280 720\n255\n"));
    assert_eq!(picture.len(), 16 + 1280 * 720 * 3);
    assert!(koema_comp.state.monitors_off());
    assert!(koema_comp.state.picture_asked.is_none());
}

#[test]
fn in_the_window_mode_there_is_no_monitor_to_turn_off() {
    let mut koema_comp = Headless::new();
    koema_comp.state.window_mode = true;
    let reply = command(&mut koema_comp, "power-off-monitors");
    assert_eq!(
        reply["error"],
        "there is no monitor to turn off in the window mode"
    );
    assert!(!koema_comp.state.monitors_off());
}
