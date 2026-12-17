//! "Koema Comp sem tela": the keyboard's layouts and the one in force reach the Koema Shell through
//! `koema_shell_v1` version 4, however the layout changes, and the shell can put another in
//! force; a shell of version 3 is told nothing new and works as before.

mod common;

use common::*;
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::input::keyboard::Keycode;

const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_Y: Keycode = Keycode::new(21 + 8);
const KEY_CAPSLOCK: Keycode = Keycode::new(58 + 8);

const BR_US: &str = "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n";

fn layout(code: &str, variant: &str, name: &str) -> (String, String, String) {
    (code.into(), variant.into(), name.into())
}

/// Koema Comp with `config` in force and a shell of version 4.
fn with_shell(name: &str, config: &str) -> (Headless, TestClient, KoemaShellV1) {
    let mut koema_comp = Headless::new();
    koema_comp.configure(name, config);
    assert_eq!(koema_comp.state.config_errors, vec![]);
    let (shell, proxy) = koema_comp.connect_shell_at(4);
    (koema_comp, shell, proxy)
}

#[test]
fn a_shell_that_binds_is_told_the_layouts_with_their_codes_and_names_and_the_one_in_force() {
    let (_koema_comp, shell, _) = with_shell("layouts-bind", BR_US);
    let lists = &shell.events.keyboard_layout_lists;
    assert_eq!(lists.len(), 1, "{lists:?}");
    assert_eq!((&lists[0][0].0, &lists[0][0].1), (&"br".into(), &"abnt2".into()));
    assert!(lists[0][0].2.starts_with("Portuguese (Brazil"), "{lists:?}");
    assert_eq!(lists[0][1], layout("us", "", "English (US)"));
    assert_eq!(shell.events.active_keyboard_layouts, [0]);
}

#[test]
fn the_shortcut_tells_the_shell_the_layout_in_force_and_not_the_list_again() {
    let config = format!("{BR_US}[shortcuts]\nswitch_layout = \"Mod+Ctrl+Y\"\n");
    let (mut koema_comp, mut shell, _) = with_shell("layouts-shortcut", &config);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_Y]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.active_keyboard_layouts, [0, 1]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_Y]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.active_keyboard_layouts, [0, 1, 0]);
    assert_eq!(shell.events.keyboard_layout_lists.len(), 1);
}

#[test]
fn an_xkb_group_option_tells_the_shell_the_layout_in_force() {
    for (option, keys) in [
        ("grp:caps_toggle", &[KEY_CAPSLOCK][..]),
        ("grp:alt_shift_toggle", &[KEY_LEFTALT, KEY_LEFTSHIFT][..]),
    ] {
        let config = format!("{BR_US}options = [\"{option}\"]\n");
        let (mut koema_comp, mut shell, _) = with_shell(option, &config);
        koema_comp.chord(keys);
        koema_comp.roundtrip(&mut shell);
        assert_eq!(shell.events.active_keyboard_layouts, [0, 1], "{option}");
    }
}

#[test]
fn new_layouts_in_the_file_send_the_new_list_at_its_first_layout() {
    let (mut koema_comp, mut shell, _) = with_shell("layouts-file", BR_US);
    koema_comp.state.switch_layout();
    koema_comp.roundtrip(&mut shell);
    koema_comp.configure(
        "layouts-file",
        "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"us\", variant = \"intl\" }, { layout = \"fr\" }]\n",
    );
    koema_comp.roundtrip(&mut shell);
    let lists = &shell.events.keyboard_layout_lists;
    assert_eq!(lists.len(), 2, "{lists:?}");
    let codes: Vec<_> = lists[1]
        .iter()
        .map(|(l, v, _)| (l.as_str(), v.as_str()))
        .collect();
    assert_eq!(codes, [("us", ""), ("us", "intl"), ("fr", "")]);
    assert_eq!(shell.events.active_keyboard_layouts, [0, 1, 0]);

    // read again unchanged: nothing new
    koema_comp.configure("layouts-file", "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"us\", variant = \"intl\" }, { layout = \"fr\" }]\n");
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_layout_lists.len(), 2);
    assert_eq!(shell.events.active_keyboard_layouts.len(), 3);
}

#[test]
fn the_shells_request_puts_a_layout_in_force_and_one_past_the_list_is_ignored() {
    let (mut koema_comp, mut shell, proxy) = with_shell("layouts-request", BR_US);
    let mut app = koema_comp.open_app(200, 100);
    proxy.set_keyboard_layout(1);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.active_keyboard_layouts, [0, 1]);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        app.client.events.modifiers.1, 1,
        "the app with the keyboard is told too"
    );

    // xkb would wrap 3 round to 1 of two layouts
    proxy.set_keyboard_layout(3);
    koema_comp.roundtrip(&mut shell);
    proxy.set_keyboard_layout(2);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.active_keyboard_layouts, [0, 1]);
    assert!(shell.events.keyboard_layout_lists.len() == 1);
}

#[test]
fn a_shell_of_version_3_is_told_no_layouts_and_still_gets_its_errors() {
    let mut koema_comp = Headless::new();
    koema_comp.configure("layouts-version-3", BR_US);
    let (mut shell, _) = koema_comp.connect_shell_at(3);
    koema_comp.state.switch_layout();
    koema_comp.configure("layouts-version-3", "[keyboard]\nrepeat_rate = 0\n");
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.keyboard_layout_lists.is_empty());
    assert!(shell.events.keyboard_layouts.is_empty());
    assert!(shell.events.active_keyboard_layouts.is_empty());
    assert_eq!(shell.events.config_error_lists.len(), 1);
}
