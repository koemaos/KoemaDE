//! The user's activity, the idleness notice (`ext-idle-notify-v1`) and an
//! app's request to keep the screen on (`zwp-idle-inhibit-v1`).

mod common;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use common::input::User;
use common::*;
use smithay::reexports::calloop::EventLoop;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, protocol::wl_seat};
use wayland_protocols::{
    ext::idle_notify::v1::client::{
        ext_idle_notification_v1::{self, ExtIdleNotificationV1},
        ext_idle_notifier_v1::ExtIdleNotifierV1,
    },
    wp::idle_inhibit::zv1::client::{
        zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
    },
};

/// What an idleness program was told, in order.
type Told = Arc<Mutex<Vec<&'static str>>>;

impl Dispatch<ExtIdleNotificationV1, Told> for Events {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        told: &Told,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        told.lock().unwrap().push(match event {
            ext_idle_notification_v1::Event::Idled => "idled",
            ext_idle_notification_v1::Event::Resumed => "resumed",
            _ => "other",
        });
    }
}

delegate_noop!(Events: ExtIdleNotifierV1);
delegate_noop!(Events: ZwpIdleInhibitManagerV1);
delegate_noop!(Events: ZwpIdleInhibitorV1);

/// Koema Comp with its event loop, and an idleness program that asked to be told after 20 ms.
fn with_an_idleness_program() -> (Headless, EventLoop<'static, koema_comp::State>, TestClient, Told) {
    let event_loop = EventLoop::<koema_comp::State>::try_new().unwrap();
    let mut koema_comp = Headless::new();
    koema_comp.state.set_loop_handle(event_loop.handle());
    let mut c = koema_comp.connect();
    let seat: wl_seat::WlSeat = c.bind(1);
    let notifier: ExtIdleNotifierV1 = c.bind(1);
    let told = Told::default();
    notifier.get_idle_notification(20, &seat, &c.qh, told.clone());
    koema_comp.roundtrip(&mut c);
    (koema_comp, event_loop, c, told)
}

/// Runs the loop until the program was told `count` things, the last of them `last`.
fn wait_for(
    koema_comp: &mut Headless,
    event_loop: &mut EventLoop<'static, koema_comp::State>,
    c: &mut TestClient,
    told: &Told,
    count: usize,
    last: &str,
) {
    let waiting = Instant::now();
    while told.lock().unwrap().len() < count {
        assert!(
            waiting.elapsed() < Duration::from_secs(10),
            "told only {:?}",
            told.lock().unwrap()
        );
        event_loop
            .dispatch(Some(Duration::from_millis(10)), &mut koema_comp.state)
            .unwrap();
        koema_comp.roundtrip(c);
    }
    assert_eq!(
        told.lock().unwrap()[count - 1],
        last,
        "{:?}",
        told.lock().unwrap()
    );
}

fn told_so_far(told: &Told) -> Vec<&'static str> {
    told.lock().unwrap().clone()
}

#[test]
fn nobody_touching_is_told_and_a_key_from_the_user_ends_it() {
    let (mut koema_comp, mut event_loop, mut c, told) = with_an_idleness_program();
    koema_comp.state.redraw_queued = false;

    // the program silent, as it is while it waits: only the timer runs
    let waiting = Instant::now();
    while told_so_far(&told).is_empty() {
        assert!(waiting.elapsed() < Duration::from_secs(10), "never told");
        event_loop
            .dispatch(Some(Duration::from_millis(10)), &mut koema_comp.state)
            .unwrap();
        koema_comp.state.after_dispatch();
        c.read();
    }
    assert_eq!(told_so_far(&told), ["idled"]);
    assert!(
        !koema_comp.state.redraw_queued,
        "a still screen stays still while the time runs"
    );

    // Koema Comp saying again where a still pointer is, as when a window appears under it
    koema_comp.state.pointer_motion((300.0, 300.0).into(), time());
    koema_comp.roundtrip(&mut c);
    assert_eq!(told_so_far(&told), ["idled"], "not the user's doing");

    koema_comp.user(User::PlugsIn);
    koema_comp.roundtrip(&mut c);
    assert_eq!(
        told_so_far(&told),
        ["idled"],
        "a device plugged in is not the user at it"
    );

    koema_comp.user(User::KeyDown);
    koema_comp.roundtrip(&mut c);
    assert_eq!(told_so_far(&told), ["idled", "resumed"]);

    // and the time runs again from that key
    wait_for(&mut koema_comp, &mut event_loop, &mut c, &told, 3, "idled");
}

#[test]
fn an_app_keeps_the_screen_on_only_while_its_window_is_shown() {
    let (mut koema_comp, mut event_loop, mut c, told) = with_an_idleness_program();
    let mut app = koema_comp.open_app(400, 300);
    let window = koema_comp.window(&app);
    wait_for(&mut koema_comp, &mut event_loop, &mut c, &told, 1, "idled");

    let manager: ZwpIdleInhibitManagerV1 = app.client.bind(1);
    let inhibitor = manager.create_inhibitor(&app.surface, &app.client.qh, ());
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut c);
    assert_eq!(told_so_far(&told), ["idled", "resumed"]);

    // held: five times the program's time and nothing is told (under load this can only pass)
    event_loop
        .dispatch(Some(Duration::from_millis(100)), &mut koema_comp.state)
        .unwrap();
    koema_comp.roundtrip(&mut c);
    assert_eq!(told_so_far(&told), ["idled", "resumed"]);

    koema_comp.state.minimize_window(&window);
    wait_for(&mut koema_comp, &mut event_loop, &mut c, &told, 3, "idled");

    koema_comp.state.unminimize_window(&window);
    koema_comp.roundtrip(&mut c);
    assert_eq!(told_so_far(&told), ["idled", "resumed", "idled", "resumed"]);

    inhibitor.destroy();
    koema_comp.roundtrip(&mut app.client);
    wait_for(&mut koema_comp, &mut event_loop, &mut c, &told, 5, "idled");
}

#[test]
fn a_window_behind_another_in_fullscreen_or_whose_app_is_gone_does_not_keep_the_screen_on() {
    let (mut koema_comp, mut event_loop, mut c, told) = with_an_idleness_program();
    let mut app = koema_comp.open_app(400, 300);
    let manager: ZwpIdleInhibitManagerV1 = app.client.bind(1);
    let _inhibitor = manager.create_inhibitor(&app.surface, &app.client.qh, ());
    koema_comp.roundtrip(&mut app.client);

    let mut covering = koema_comp.open_app_with(400, 300, |_, toplevel| toplevel.set_fullscreen(None));
    koema_comp.sync(&mut [&mut covering]);
    wait_for(&mut koema_comp, &mut event_loop, &mut c, &told, 1, "idled");

    covering.toplevel.destroy();
    covering.xdg_surface.destroy();
    covering.surface.destroy();
    koema_comp.roundtrip(&mut covering.client);
    koema_comp.roundtrip(&mut c);
    assert_eq!(told_so_far(&told), ["idled", "resumed"], "in view again");

    // its app gone, the request goes with it
    drop(app);
    koema_comp.dispatch();
    wait_for(&mut koema_comp, &mut event_loop, &mut c, &told, 3, "idled");
}

/// Smithay tells an idleness program "resumed" when a request to keep the
/// screen on starts; with the monitors off that would turn them on.
#[test]
fn a_request_to_keep_the_screen_on_that_comes_with_the_monitors_off_waits_for_the_user() {
    let (mut koema_comp, mut event_loop, mut c, told) = with_an_idleness_program();
    let mut app = koema_comp.open_app(400, 300);
    wait_for(&mut koema_comp, &mut event_loop, &mut c, &told, 1, "idled");
    koema_comp.state.power_off_monitors().unwrap();

    let manager: ZwpIdleInhibitManagerV1 = app.client.bind(1);
    let _inhibitor = manager.create_inhibitor(&app.surface, &app.client.qh, ());
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut c);
    assert_eq!(told_so_far(&told), ["idled"]);
    assert!(koema_comp.state.monitors_off());

    koema_comp.user(User::KeyDown);
    koema_comp.roundtrip(&mut c);
    assert_eq!(told_so_far(&told), ["idled", "resumed"]);
    assert!(!koema_comp.state.monitors_off());
}

/// Locked, no window is on a monitor, so a video playing behind the lock
/// screen does not keep the screen on.
#[test]
fn locked_no_app_keeps_the_screen_on() {
    let (mut koema_comp, mut event_loop, mut c, told) = with_an_idleness_program();
    let mut app = koema_comp.open_app(400, 300);
    let manager: ZwpIdleInhibitManagerV1 = app.client.bind(1);
    let _inhibitor = manager.create_inhibitor(&app.surface, &app.client.qh, ());
    koema_comp.roundtrip(&mut app.client);

    let _screen = koema_comp.lock_session();
    wait_for(&mut koema_comp, &mut event_loop, &mut c, &told, 1, "idled");
}
