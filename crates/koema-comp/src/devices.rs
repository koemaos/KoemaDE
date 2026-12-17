//! The input devices of the real session and the options of `[mouse]` and `[touchpad]` in
//! `koema-comp.toml`. libinput has them per device; Koema Comp per kind: each device gets its kind's
//! when it is plugged in (those present at the start included, and again after another TTY) and
//! whenever the file changes them. Everything is decided here, on [`Device`], which the tests
//! fake; the real session's glue only hands libinput's added and removed devices to
//! [`State::device_added`] and [`State::device_removed`]. In the window mode there are none:
//! the host session's options are in force.

use gettextrs::gettext;
use koema_config::koema_comp::KoemaComp;
use smithay::reexports::input::{
    self, AccelProfile, ClickMethod, DeviceCapability, DeviceConfigError, DeviceConfigResult,
};

use crate::{State, query::InputDevices};

/// One libinput option, with its value; `None` is the device's own default, libinput's for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Setting {
    AccelProfile(Option<AccelProfile>),
    AccelSpeed(Option<f64>),
    NaturalScroll(bool),
    LeftHanded(Option<bool>),
    Tap(bool),
    ClickMethod(Option<ClickMethod>),
    DisableWhileTyping(Option<bool>),
}

/// An input device as Koema Comp sees it: libinput's (below) or a test's.
pub trait Device {
    /// Its name while it is plugged in.
    fn id(&self) -> &str;
    fn is_keyboard(&self) -> bool;
    fn is_pointer(&self) -> bool;
    /// How many fingers it can tap with; 0 for anything but a touchpad.
    fn tap_fingers(&self) -> u32;
    fn set(&mut self, setting: Setting) -> DeviceConfigResult;
}

fn is_touchpad(device: &dyn Device) -> bool {
    device.tap_fingers() > 0
}

/// Trackpoints and trackballs too.
fn is_mouse(device: &dyn Device) -> bool {
    device.is_pointer() && !is_touchpad(device)
}

/// What `device` gets of `config`, in order: the profile first, since libinput keeps a speed
/// per profile.
fn settings(device: &dyn Device, config: &KoemaComp) -> Vec<Setting> {
    let profile = |acceleration: Option<bool>| {
        Setting::AccelProfile(acceleration.map(|on| match on {
            true => AccelProfile::Adaptive,
            false => AccelProfile::Flat,
        }))
    };
    if is_touchpad(device) {
        let touchpad = &config.touchpad;
        vec![
            profile(touchpad.acceleration),
            Setting::AccelSpeed(touchpad.speed),
            Setting::NaturalScroll(touchpad.natural_scroll),
            Setting::Tap(touchpad.tap_to_click),
            Setting::ClickMethod(touchpad.two_finger_click.map(|on| match on {
                true => ClickMethod::Clickfinger,
                false => ClickMethod::ButtonAreas,
            })),
            Setting::DisableWhileTyping(touchpad.disable_while_typing),
        ]
    } else if is_mouse(device) {
        let mouse = &config.mouse;
        vec![
            profile(mouse.acceleration),
            Setting::AccelSpeed(mouse.speed),
            Setting::NaturalScroll(mouse.natural_scroll),
            Setting::LeftHanded(mouse.left_handed),
        ]
    } else {
        vec![]
    }
}

/// Gives `device` its kind's options; one it does not have is left out.
fn apply(device: &mut dyn Device, config: &KoemaComp) {
    for setting in settings(device, config) {
        if let Err(DeviceConfigError::Invalid) = device.set(setting) {
            // the file's values are checked when read: this is Koema Comp's mistake
            eprintln!(
                "{} {setting:?} ({})",
                gettext("Koema Comp: o dispositivo de entrada recusou o valor"),
                device.id()
            );
        }
    }
}

impl State {
    /// A device was plugged in, or libinput gives it again: it gets the options in force.
    pub fn device_added(&mut self, mut device: Box<dyn Device>) {
        apply(&mut *device, &self.config);
        self.devices.retain(|other| other.id() != device.id());
        self.devices.push(device);
        self.count_devices();
    }

    pub fn device_removed(&mut self, id: &str) {
        self.devices.retain(|device| device.id() != id);
        self.count_devices();
    }

    /// From now on the devices are known, none until the first is added: the real session's.
    pub(crate) fn count_devices(&mut self) {
        let count = |is: fn(&dyn Device) -> bool| self.devices.iter().filter(|d| is(&***d)).count() as u32;
        self.input_devices = Some(InputDevices {
            keyboards: count(|device| device.is_keyboard()),
            mice: count(is_mouse),
            touchpads: count(is_touchpad),
        });
    }

    /// `[mouse]` or `[touchpad]` changed: every device gets its kind's again.
    pub(crate) fn apply_device_options(&mut self) {
        for device in &mut self.devices {
            apply(&mut **device, &self.config);
        }
    }
}

// The glue to libinput, never run by the tests: each option is the one call of the same name.
impl Device for input::Device {
    fn id(&self) -> &str {
        self.sysname()
    }

    fn is_keyboard(&self) -> bool {
        self.has_capability(DeviceCapability::Keyboard)
    }

    fn is_pointer(&self) -> bool {
        self.has_capability(DeviceCapability::Pointer)
    }

    fn tap_fingers(&self) -> u32 {
        self.config_tap_finger_count()
    }

    fn set(&mut self, setting: Setting) -> DeviceConfigResult {
        match setting {
            Setting::AccelProfile(profile) => match profile.or(self.config_accel_default_profile()) {
                Some(profile) => self.config_accel_set_profile(profile),
                None => Err(DeviceConfigError::Unsupported),
            },
            Setting::AccelSpeed(speed) => {
                self.config_accel_set_speed(speed.unwrap_or(self.config_accel_default_speed()))
            }
            Setting::NaturalScroll(on) => self.config_scroll_set_natural_scroll_enabled(on),
            Setting::LeftHanded(on) => {
                self.config_left_handed_set(on.unwrap_or(self.config_left_handed_default()))
            }
            Setting::Tap(on) => self.config_tap_set_enabled(on),
            Setting::ClickMethod(method) => match method.or(self.config_click_default_method()) {
                Some(method) => self.config_click_set_method(method),
                None => Err(DeviceConfigError::Unsupported),
            },
            Setting::DisableWhileTyping(on) => {
                self.config_dwt_set_enabled(on.unwrap_or(self.config_dwt_default_enabled()))
            }
        }
    }
}
