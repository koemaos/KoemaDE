//! What the user does, as a mode's glue hands it to Koema Comp (`State::process_input_event`): the
//! other calls of the tests (`key`, `motion`, `press`) skip that entry, where activity is noted
//! and monitors turned off come on.

use smithay::{
    backend::input::{
        ButtonState, Device, DeviceCapability, Event, InputBackend, InputEvent, InputTime, KeyState,
        KeyboardKeyEvent, PointerButtonEvent, PointerMotionEvent, UnusedEvent,
    },
    input::keyboard::Keycode,
};

use super::{Headless, KEY_ENTER, time};

/// One thing the user does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum User {
    /// Enter goes down.
    KeyDown,
    KeyUp,
    /// The left button goes down.
    ButtonDown,
    ButtonUp,
    /// The mouse moves 3 to the right.
    Moves,
    /// A device is plugged in: nothing done at it yet.
    PlugsIn,
}

impl Headless {
    pub fn user(&mut self, does: User) {
        self.state.process_input_event(match does {
            User::KeyDown => InputEvent::<Hands>::Keyboard {
                event: Key(KeyState::Pressed),
            },
            User::KeyUp => InputEvent::Keyboard {
                event: Key(KeyState::Released),
            },
            User::ButtonDown => InputEvent::PointerButton {
                event: Button(ButtonState::Pressed),
            },
            User::ButtonUp => InputEvent::PointerButton {
                event: Button(ButtonState::Released),
            },
            User::Moves => InputEvent::PointerMotion { event: Motion },
            User::PlugsIn => InputEvent::DeviceAdded { device: Plugged },
        });
    }
}

struct Hands;

#[derive(PartialEq, Eq, Hash)]
struct Plugged;

impl Device for Plugged {
    fn id(&self) -> String {
        "hands".into()
    }
    fn name(&self) -> String {
        "hands".into()
    }
    fn has_capability(&self, capability: DeviceCapability) -> bool {
        matches!(capability, DeviceCapability::Keyboard | DeviceCapability::Pointer)
    }
    fn usb_id(&self) -> Option<(u32, u32)> {
        None
    }
    fn syspath(&self) -> Option<std::path::PathBuf> {
        None
    }
}

macro_rules! event {
    ($($name:ty),*) => {$(
        impl Event<Hands> for $name {
            fn time(&self) -> InputTime {
                time()
            }
            fn device(&self) -> Plugged {
                Plugged
            }
        }
    )*};
}

struct Key(KeyState);
struct Button(ButtonState);
struct Motion;
event!(Key, Button, Motion);

impl KeyboardKeyEvent<Hands> for Key {
    fn key_code(&self) -> Keycode {
        KEY_ENTER
    }
    fn state(&self) -> KeyState {
        self.0
    }
    fn count(&self) -> u32 {
        1
    }
}

impl PointerButtonEvent<Hands> for Button {
    fn button_code(&self) -> u32 {
        koema_comp::BTN_LEFT
    }
    fn state(&self) -> ButtonState {
        self.0
    }
}

impl PointerMotionEvent<Hands> for Motion {
    fn delta_x(&self) -> f64 {
        3.0
    }
    fn delta_y(&self) -> f64 {
        0.0
    }
    fn delta_x_unaccel(&self) -> f64 {
        3.0
    }
    fn delta_y_unaccel(&self) -> f64 {
        0.0
    }
}

impl InputBackend for Hands {
    type Device = Plugged;
    type KeyboardKeyEvent = Key;
    type PointerAxisEvent = UnusedEvent;
    type PointerButtonEvent = Button;
    type PointerMotionEvent = Motion;
    type PointerMotionAbsoluteEvent = UnusedEvent;
    type GestureSwipeBeginEvent = UnusedEvent;
    type GestureSwipeUpdateEvent = UnusedEvent;
    type GestureSwipeEndEvent = UnusedEvent;
    type GesturePinchBeginEvent = UnusedEvent;
    type GesturePinchUpdateEvent = UnusedEvent;
    type GesturePinchEndEvent = UnusedEvent;
    type GestureHoldBeginEvent = UnusedEvent;
    type GestureHoldEndEvent = UnusedEvent;
    type TouchDownEvent = UnusedEvent;
    type TouchUpEvent = UnusedEvent;
    type TouchMotionEvent = UnusedEvent;
    type TouchCancelEvent = UnusedEvent;
    type TouchFrameEvent = UnusedEvent;
    type TabletToolAxisEvent = UnusedEvent;
    type TabletToolProximityEvent = UnusedEvent;
    type TabletToolTipEvent = UnusedEvent;
    type TabletToolButtonEvent = UnusedEvent;
    type SwitchToggleEvent = UnusedEvent;
    type SpecialEvent = ();
}
