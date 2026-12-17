//! The options of `[mouse]` and `[touchpad]` reach the input devices of the real session: each
//! kind gets its own, a device plugged in gets the ones in force, and saving the file gives them
//! again. libinput's devices cannot be made without a seat, so a fake device stands in for them
//! where the real session's glue hands them over; what libinput does with each option is the
//! left to manual testing.

mod common;

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use common::Headless;
use koema_comp::{
    devices::{Device, Setting},
    query::answer,
};
use serde_json::{Value, json};
use smithay::reexports::input::{AccelProfile, ClickMethod, DeviceConfigError};

/// What each fake device was set to, in order, by its id.
type Log = Rc<RefCell<Vec<(&'static str, Setting)>>>;

struct Fake {
    id: &'static str,
    keyboard: bool,
    pointer: bool,
    tap_fingers: u32,
    /// The options it does not have.
    lacks: fn(&Setting) -> bool,
    log: Log,
}

impl Device for Fake {
    fn id(&self) -> &str {
        self.id
    }

    fn is_keyboard(&self) -> bool {
        self.keyboard
    }

    fn is_pointer(&self) -> bool {
        self.pointer
    }

    fn tap_fingers(&self) -> u32 {
        self.tap_fingers
    }

    fn set(&mut self, setting: Setting) -> Result<(), DeviceConfigError> {
        if (self.lacks)(&setting) {
            return Err(DeviceConfigError::Unsupported);
        }
        self.log.borrow_mut().push((self.id, setting));
        Ok(())
    }
}

fn mouse(id: &'static str, log: &Log) -> Box<Fake> {
    Box::new(Fake {
        id,
        keyboard: false,
        pointer: true,
        tap_fingers: 0,
        lacks: |_| false,
        log: log.clone(),
    })
}

fn touchpad(id: &'static str, log: &Log) -> Box<Fake> {
    Box::new(Fake {
        tap_fingers: 3,
        ..*mouse(id, log)
    })
}

fn keyboard(id: &'static str, log: &Log) -> Box<Fake> {
    Box::new(Fake {
        keyboard: true,
        pointer: false,
        ..*mouse(id, log)
    })
}

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn taken(log: &Log) -> Vec<(&'static str, Setting)> {
    std::mem::take(&mut log.borrow_mut())
}

fn input_devices(koema_comp: &mut Headless) -> Value {
    let reply: Value =
        serde_json::from_slice(&answer(&mut koema_comp.state, br#"{"query": "input-devices"}"#)).unwrap();
    reply["ok"].clone()
}

/// Review, item 3: without the file a device keeps libinput's own defaults for it (a clickpad
/// its click method), as before the file existed; only tap to click on and natural scrolling off are
/// set, as they were then. `None` is the device's own default.
#[test]
fn each_kind_of_device_gets_its_own_options_at_todays_defaults() {
    let log = Log::default();
    let mut koema_comp = Headless::new();
    koema_comp.state.device_added(mouse("mouse", &log));
    koema_comp.state.device_added(touchpad("touchpad", &log));
    koema_comp.state.device_added(keyboard("keyboard", &log));
    assert_eq!(
        taken(&log),
        [
            ("mouse", Setting::AccelProfile(None)),
            ("mouse", Setting::AccelSpeed(None)),
            ("mouse", Setting::NaturalScroll(false)),
            ("mouse", Setting::LeftHanded(None)),
            ("touchpad", Setting::AccelProfile(None)),
            ("touchpad", Setting::AccelSpeed(None)),
            ("touchpad", Setting::NaturalScroll(false)),
            ("touchpad", Setting::Tap(true)),
            ("touchpad", Setting::ClickMethod(None)),
            ("touchpad", Setting::DisableWhileTyping(None)),
        ]
    );
}

#[test]
fn saving_the_file_gives_the_devices_present_their_new_options_and_one_plugged_in_later_too() {
    let dir = config_dir("input-devices-save");
    let log = Log::default();
    let mut koema_comp = Headless::new();
    koema_comp.state.device_added(mouse("mouse", &log));
    koema_comp.state.device_added(touchpad("touchpad", &log));
    taken(&log);

    std::fs::write(
        dir.join("koema-comp.toml"),
        "[mouse]\nspeed = -0.5\nacceleration = false\nleft_handed = true\n\
         [touchpad]\nnatural_scroll = true\ntap_to_click = false\ntwo_finger_click = true\n\
         disable_while_typing = false\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(
        taken(&log),
        [
            ("mouse", Setting::AccelProfile(Some(AccelProfile::Flat))),
            ("mouse", Setting::AccelSpeed(Some(-0.5))),
            ("mouse", Setting::NaturalScroll(false)),
            ("mouse", Setting::LeftHanded(Some(true))),
            ("touchpad", Setting::AccelProfile(None)),
            ("touchpad", Setting::AccelSpeed(None)),
            ("touchpad", Setting::NaturalScroll(true)),
            ("touchpad", Setting::Tap(false)),
            ("touchpad", Setting::ClickMethod(Some(ClickMethod::Clickfinger))),
            ("touchpad", Setting::DisableWhileTyping(Some(false))),
        ]
    );

    // a save that leaves them as they are sets nothing again
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[keyboard]\nrepeat_rate = 30\n[mouse]\nspeed = -0.5\nacceleration = false\nleft_handed = true\n\
         [touchpad]\nnatural_scroll = true\ntap_to_click = false\ntwo_finger_click = true\n\
         disable_while_typing = false\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(taken(&log), []);

    koema_comp.state.device_added(mouse("another mouse", &log));
    assert_eq!(
        taken(&log),
        [
            ("another mouse", Setting::AccelProfile(Some(AccelProfile::Flat))),
            ("another mouse", Setting::AccelSpeed(Some(-0.5))),
            ("another mouse", Setting::NaturalScroll(false)),
            ("another mouse", Setting::LeftHanded(Some(true))),
        ]
    );

    // unplugged, it gets nothing more; the keys taken out put each device's own defaults back
    koema_comp.state.device_removed("another mouse");
    std::fs::write(dir.join("koema-comp.toml"), "").unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(
        taken(&log),
        [
            ("mouse", Setting::AccelProfile(None)),
            ("mouse", Setting::AccelSpeed(None)),
            ("mouse", Setting::NaturalScroll(false)),
            ("mouse", Setting::LeftHanded(None)),
            ("touchpad", Setting::AccelProfile(None)),
            ("touchpad", Setting::AccelSpeed(None)),
            ("touchpad", Setting::NaturalScroll(false)),
            ("touchpad", Setting::Tap(true)),
            ("touchpad", Setting::ClickMethod(None)),
            ("touchpad", Setting::DisableWhileTyping(None)),
        ]
    );
}

#[test]
fn an_option_a_device_does_not_have_is_left_out_without_an_error() {
    let dir = config_dir("input-devices-lacking");
    let log = Log::default();
    let mut koema_comp = Headless::new();
    // a touchpad with physical buttons: no click method, and no disable while typing
    koema_comp.state.device_added(Box::new(Fake {
        lacks: |setting| matches!(setting, Setting::ClickMethod(_) | Setting::DisableWhileTyping(_)),
        ..*touchpad("touchpad", &log)
    }));
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[touchpad]\ntwo_finger_click = true\nspeed = 0.5\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(koema_comp.state.config_errors, []);
    assert_eq!(
        taken(&log)[4..],
        [
            ("touchpad", Setting::AccelProfile(None)),
            ("touchpad", Setting::AccelSpeed(Some(0.5))),
            ("touchpad", Setting::NaturalScroll(false)),
            ("touchpad", Setting::Tap(true)),
        ]
    );
}

#[test]
fn the_canal_de_consultas_tells_no_touchpad_from_not_knowing() {
    let log = Log::default();
    let mut koema_comp = Headless::new();
    // nothing counted them, as in the window mode, where the devices are the other session's
    assert_eq!(input_devices(&mut koema_comp), Value::Null);

    // a keyboard and mouse in one, as some wireless receivers are, counts as both
    koema_comp.state.device_added(Box::new(Fake {
        keyboard: true,
        ..*mouse("receiver", &log)
    }));
    koema_comp.state.device_added(touchpad("touchpad", &log));
    assert_eq!(
        input_devices(&mut koema_comp),
        json!({"keyboards": 1, "mice": 1, "touchpads": 1})
    );

    // libinput may give a device again, after another TTY, without saying it went away
    koema_comp.state.device_added(touchpad("touchpad", &log));
    assert_eq!(input_devices(&mut koema_comp)["touchpads"], 1);

    koema_comp.state.device_removed("touchpad");
    assert_eq!(
        input_devices(&mut koema_comp),
        json!({"keyboards": 1, "mice": 1, "touchpads": 0})
    );
    koema_comp.state.device_removed("receiver");
    assert_eq!(
        input_devices(&mut koema_comp),
        json!({"keyboards": 0, "mice": 0, "touchpads": 0})
    );
}
