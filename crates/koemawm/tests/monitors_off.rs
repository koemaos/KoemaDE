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
use koemawm::{query::answer, render::BackgroundEffects};
use serde_json::Value;

fn command(koemawm: &mut Headless, name: &str) -> Value {
    let reply = answer(
        &mut koemawm.state,
        format!(r#"{{"command":"{name}"}}"#).as_bytes(),
    );
    serde_json::from_slice(&reply).unwrap()
}

#[test]
fn turned_off_nothing_is_drawn_and_no_app_is_asked_for_a_frame_until_they_are_on_again() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut app = koemawm.open_app(400, 300);

    let reply = command(&mut koemawm, "power-off-monitors");
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(reply.get("error").is_none(), "{reply}");
    assert!(
        koemawm.state.monitors_off(),
        "and the command itself does not turn them on"
    );

    // an app that draws by itself: a frame would turn the monitor on
    let asked = Arc::new(AtomicBool::new(false));
    app.surface.frame(&app.client.qh, asked.clone());
    let buffer = app.client.shm_buffer(&app.shm, 400, 300);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koemawm.roundtrip(&mut app.client);
    assert!(!koemawm.state.redraw_queued_on(&output));
    let later = Instant::now() + Duration::from_secs(1);
    assert_eq!(koemawm.state.send_frame_callbacks(&output, false, later), None);
    koemawm.roundtrip(&mut app.client);
    assert!(
        !asked.load(Ordering::SeqCst),
        "a player or a game may stop drawing"
    );

    let reply = command(&mut koemawm, "power-on-monitors");
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(!koemawm.state.monitors_off());
    assert!(
        koemawm.state.redraw_queued_on(&output),
        "all of it is drawn again"
    );
    koemawm.state.send_frame_callbacks(&output, true, later);
    koemawm.roundtrip(&mut app.client);
    assert!(asked.load(Ordering::SeqCst));
}

#[test]
fn a_press_or_a_movement_turns_them_on_and_what_ends_one_or_a_device_plugged_in_does_not() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut app = koemawm.open_app(400, 300);

    for does in [User::KeyUp, User::ButtonUp, User::PlugsIn] {
        koemawm.state.power_off_monitors().unwrap();
        koemawm.user(does);
        assert!(koemawm.state.monitors_off(), "{does:?}");
    }
    for does in [User::KeyDown, User::ButtonDown, User::Moves] {
        koemawm.state.power_off_monitors().unwrap();
        koemawm.user(does);
        assert!(!koemawm.state.monitors_off(), "{does:?}");
        assert!(koemawm.state.redraw_queued_on(&output), "{does:?}");
    }

    // and the key that turned them on went to the window that had the keyboard
    koemawm.roundtrip(&mut app.client);
    assert_eq!(app.client.events.keys.len(), 1, "{:?}", app.client.events.keys);
}

#[test]
fn the_picture_query_is_answered_with_the_monitors_off_and_leaves_them_off() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let _app = koemawm.open_app(400, 300);
    koemawm.state.power_off_monitors().unwrap();

    let path = std::env::temp_dir().join(format!("koemawm-off-{}.ppm", std::process::id()));
    let request = format!(r#"{{"query":"picture","path":"{}"}}"#, path.display());
    answer(&mut koemawm.state, request.as_bytes());
    // what the real session does for a monitor turned off, instead of drawing a frame
    let mut renderer = software_renderer();
    BackgroundEffects::default().picture_without_a_frame(&mut koemawm.state, &output, &mut renderer);

    let picture = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(picture.starts_with(b"P6\n1280 720\n255\n"));
    assert_eq!(picture.len(), 16 + 1280 * 720 * 3);
    assert!(koemawm.state.monitors_off());
    assert!(koemawm.state.picture_asked.is_none());
}

#[test]
fn in_the_window_mode_there_is_no_monitor_to_turn_off() {
    let mut koemawm = Headless::new();
    koemawm.state.window_mode = true;
    let reply = command(&mut koemawm, "power-off-monitors");
    assert_eq!(
        reply["error"],
        "there is no monitor to turn off in the window mode"
    );
    assert!(!koemawm.state.monitors_off());
}
