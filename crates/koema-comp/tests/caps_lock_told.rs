//! "Koema Comp sem tela": Caps Lock reaches the Koema Shell through `koema_shell_v1` version 20,
//! from the keymap's modifier state: told on binding and then only when it changes, a keymap that
//! remaps the key never says it on, and a shell of version 19 is told nothing and works as before.

mod common;

use common::*;
use smithay::input::keyboard::Keycode;

const KEY_CAPSLOCK: Keycode = Keycode::new(58 + 8);

#[test]
fn a_shell_is_told_caps_lock_on_binding_and_then_only_when_it_changes() {
    let mut koema_comp = Headless::new();
    let (mut old, _old_shell) = koema_comp.connect_shell_at(19);
    let (mut shell, _proxy) = koema_comp.connect_shell_at(20);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.caps_lock, [0], "told once it binds");

    koema_comp.chord(&[KEY_CAPSLOCK]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.caps_lock, [0, 1]);
    // other keys and other loops change nothing
    koema_comp.chord(&[Keycode::new(30 + 8)]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.caps_lock, [0, 1], "once");
    koema_comp.chord(&[KEY_CAPSLOCK]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.caps_lock, [0, 1, 0]);

    // a shell of before it is told nothing of it
    koema_comp.roundtrip(&mut old);
    assert!(old.events.caps_lock.is_empty());
}

#[test]
fn a_shell_that_binds_with_caps_lock_on_is_told_it_is_on() {
    let mut koema_comp = Headless::new();
    koema_comp.chord(&[KEY_CAPSLOCK]);
    let (mut shell, _proxy) = koema_comp.connect_shell_at(20);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.caps_lock, [1]);
}

#[test]
fn a_keymap_that_remaps_the_key_never_turns_it_on() {
    let mut koema_comp = Headless::new();
    koema_comp.configure("caps-remapped", "[keyboard]\noptions = [\"caps:escape\"]\n");
    assert_eq!(koema_comp.state.config_errors, vec![]);
    let (mut shell, _proxy) = koema_comp.connect_shell_at(20);
    koema_comp.chord(&[KEY_CAPSLOCK]);
    koema_comp.roundtrip(&mut shell);
    koema_comp.chord(&[KEY_CAPSLOCK]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.caps_lock, [0], "the modifier never moved");
}
