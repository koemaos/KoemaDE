//! The volume keys' follow of the device a player holds in the exclusive mode, against a made-up
//! player on a private D-Bus bus that each test starts and stops (`private_bus`). Nothing here
//! reads `DBUS_SESSION_BUS_ADDRESS`, nor touches the sound system.

#[allow(dead_code)]
mod fake_onda;
#[allow(dead_code)]
mod private_bus;

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use fake_onda::{FakeOnda, holding};
use koema_shell::{
    exclusive::{Exclusive, Held, Step},
    osd,
};
use private_bus::Bus;

fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A key: what it came to, and how long the answer took.
fn press(context: &glib::MainContext, exclusive: &Exclusive, up: bool) -> (Step, Duration) {
    let answer: Rc<RefCell<Option<Step>>> = Rc::default();
    let sink = answer.clone();
    let began = Instant::now();
    exclusive.step(up, move |step| *sink.borrow_mut() = Some(step));
    until(context, "the key's answer", || answer.borrow().is_some());
    let step = answer.borrow_mut().take().unwrap();
    (step, began.elapsed())
}

fn device(name: &str, volume: Option<f64>) -> Held {
    Held {
        device: name.to_owned(),
        volume,
    }
}

#[test]
fn holding_a_device_with_volume_the_keys_call_the_player_and_the_indicator_says_it() {
    in_own_context(|context| {
        let bus = Bus::start("exclusive-volume");
        let onda = FakeOnda::start(&bus.address, holding("DAC de mentira", Some(0.5)));
        let exclusive = Exclusive::start(&bus.connect());
        until(context, "the device is known", || exclusive.held().is_some());
        assert_eq!(exclusive.held(), Some(device("DAC de mentira", Some(0.5))));

        let (step, _) = press(context, &exclusive, true);
        assert_eq!(onda.calls(), ["VolumeUp"]);
        let Step::Moved(held) = step else { panic!("moved, not {step:?}") };
        assert!((held.volume.unwrap() - 0.55).abs() < 1e-9, "the level after the step");
        let indicator = osd::device_volume(&held);
        assert_eq!(indicator.text, "Volume do aparelho (DAC de mentira): 55%");
        assert_eq!(indicator.level.map(|level| (level * 100.0).round() as u32), Some(55));

        let (step, _) = press(context, &exclusive, false);
        assert_eq!(onda.calls(), ["VolumeUp", "VolumeDown"]);
        assert!(matches!(step, Step::Moved(held) if (held.volume.unwrap() - 0.5).abs() < 1e-9));
    });
}

#[test]
fn holding_a_device_with_no_volume_control_nothing_is_asked_and_the_indicator_says_so() {
    in_own_context(|context| {
        let bus = Bus::start("exclusive-no-volume");
        let onda = FakeOnda::start(&bus.address, holding("DAC sem controle", None));
        let exclusive = Exclusive::start(&bus.connect());
        until(context, "the device is known", || exclusive.held().is_some());

        let (step, _) = press(context, &exclusive, true);
        assert_eq!(step, Step::NoControl(device("DAC sem controle", None)));
        assert!(onda.calls().is_empty(), "no call for a device with no control");
        let Step::NoControl(held) = step else { unreachable!() };
        let indicator = osd::device_volume(&held);
        assert_eq!(indicator.text, "O volume é o do aparelho (DAC sem controle)");
        assert_eq!(indicator.level, None);
    });
}

#[test]
fn a_step_the_player_answers_with_no_control_is_shown_so_and_not_asked_again() {
    in_own_context(|context| {
        let bus = Bus::start("exclusive-refused");
        let onda = FakeOnda::start(&bus.address, holding("DAC", Some(0.5)));
        let exclusive = Exclusive::start(&bus.connect());
        until(context, "the device is known", || exclusive.held().is_some());
        onda.set_silently(|state| state.refuse = Some("org.koema.Onda.Error.NoControl"));
        let (step, _) = press(context, &exclusive, true);
        assert_eq!(step, Step::NoControl(device("DAC", None)));
        let (step, _) = press(context, &exclusive, true);
        assert_eq!(step, Step::NoControl(device("DAC", None)));
        assert_eq!(onda.calls(), ["VolumeUp"], "asked once");
    });
}

#[test]
fn not_holding_the_keys_are_the_system_volumes_and_nothing_is_asked() {
    in_own_context(|context| {
        let bus = Bus::start("exclusive-not-holding");
        let mut idle = holding("", None);
        idle.holding = false;
        let onda = FakeOnda::start(&bus.address, idle);
        let exclusive = Exclusive::start(&bus.connect());
        // known and not holding: the player's answer is in once it says so after a change
        onda.set(|_| {});
        std::thread::sleep(Duration::from_millis(100));
        let (step, _) = press(context, &exclusive, true);
        assert_eq!(step, Step::NotHeld);
        assert!(onda.calls().is_empty());

        // it takes a device, and says so: the keys follow, with no polling
        onda.set(|state| *state = holding("DAC", Some(0.3)));
        until(context, "holding", || exclusive.held().is_some());
        // and lets go
        onda.set(|state| state.holding = false);
        until(context, "not holding", || exclusive.held().is_none());
    });
}

#[test]
fn without_a_player_on_the_bus_the_keys_are_the_system_volumes() {
    in_own_context(|context| {
        let bus = Bus::start("exclusive-absent");
        let exclusive = Exclusive::start(&bus.connect());
        let (step, took) = press(context, &exclusive, true);
        assert_eq!(step, Step::NotHeld);
        assert!(took < Duration::from_millis(300));
    });
}

#[test]
fn a_player_that_quits_gives_the_keys_back_to_the_system_volume_at_once() {
    in_own_context(|context| {
        let bus = Bus::start("exclusive-vanish");
        let onda = FakeOnda::start(&bus.address, holding("DAC", Some(0.5)));
        let exclusive = Exclusive::start(&bus.connect());
        until(context, "the device is known", || exclusive.held().is_some());
        onda.quit();
        until(context, "the name is gone", || exclusive.held().is_none());
        let (step, took) = press(context, &exclusive, true);
        assert_eq!(step, Step::NotHeld);
        assert!(took < Duration::from_millis(300));
    });
}

#[test]
fn a_player_that_hangs_mid_way_costs_one_short_wait_and_then_the_keys_are_the_system_volumes() {
    in_own_context(|context| {
        let bus = Bus::start("exclusive-hung");
        let onda = FakeOnda::start(&bus.address, holding("DAC", Some(0.5)));
        let exclusive = Exclusive::start(&bus.connect());
        until(context, "the device is known", || exclusive.held().is_some());
        onda.hang(true);
        let (step, took) = press(context, &exclusive, true);
        assert_eq!(step, Step::NotHeld, "this press goes to the system volume");
        assert!(took < Duration::from_millis(1500), "a short wait: {took:?}");
        // the next ones at once: the player is not trusted until it says something again
        assert!(exclusive.held().is_none());
        let (step, took) = press(context, &exclusive, false);
        assert_eq!(step, Step::NotHeld);
        assert!(took < Duration::from_millis(300), "{took:?}");
        // it wakes and says what it holds: the keys follow it again
        onda.hang(false);
        onda.set(|_| {});
        until(context, "held again", || exclusive.held().is_some());
    });
}
