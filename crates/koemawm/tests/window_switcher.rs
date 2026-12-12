//! The window switcher. koemaWM runs it (the selection, the modifier let
//! go, Esc) and tells the Koema Shell, from `koema_shell_v1` version 15, the list and the
//! selected entry to draw.

mod common;

use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::{backend::input::KeyState, input::keyboard::Keycode};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_protocols::ext::workspace::v1::client::ext_workspace_manager_v1::ExtWorkspaceManagerV1;
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
    zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
};

use common::{koema_shell::Switcher, *};

const KEY_ESC: Keycode = Keycode::new(1 + 8);
const KEY_TAB: Keycode = Keycode::new(15 + 8);
const KEY_Q: Keycode = Keycode::new(16 + 8);
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);

/// The chord of the file in every test below but the one about the defaults: Alt+Tab, in a
/// session whose `Mod` is Alt, as the real session's default is.
const ALT_TAB: &str = "[shortcuts]\nswitch_windows = \"Alt+Tab\"\n";

fn press(koemawm: &mut Headless, key: Keycode) {
    koemawm.state.key(key, KeyState::Pressed, time());
}

fn release(koemawm: &mut Headless, key: Keycode) {
    koemawm.state.key(key, KeyState::Released, time());
}

/// The key of the switcher pressed and let go, the modifier still held.
fn tab(koemawm: &mut Headless) {
    press(koemawm, KEY_TAB);
    release(koemawm, KEY_TAB);
}

fn shift_tab(koemawm: &mut Headless) {
    press(koemawm, KEY_LEFTSHIFT);
    tab(koemawm);
    release(koemawm, KEY_LEFTSHIFT);
}

/// A Koema Shell at version `version` with the window list, the Áreas list and every monitor
/// bound, as the real one has them, before any window opens.
fn shell_at(koemawm: &mut Headless, version: u32) -> (TestClient, Vec<WlOutput>) {
    let mut c = koemawm.connect_shell();
    let _: ZwlrForeignToplevelManagerV1 = c.bind(3);
    let _: ExtWorkspaceManagerV1 = c.bind(1);
    let _: KoemaShellV1 = c.bind(version);
    let count = c.events.globals.iter().filter(|g| g.1 == "wl_output").count();
    let outputs = (0..count).map(|i| c.bind_output(i)).collect();
    koemawm.roundtrip(&mut c);
    (c, outputs)
}

/// An app with a window titled `title`, the one with the keyboard.
fn titled(koemawm: &mut Headless, shell: &mut TestClient, title: &str) -> App {
    let mut app = koemawm.open_app(300, 200);
    app.toplevel.set_title(title.into());
    koemawm.sync(&mut [&mut app]);
    koemawm.roundtrip(shell);
    app
}

/// A window of the machine's, by its title.
fn focused_is(koemawm: &Headless, app: &App) -> bool {
    koemawm.state.focused_window() == Some(koemawm.window(app))
}

/// The titles of `entries`, as the Shell names them.
fn titles(shell: &TestClient, entries: &[ZwlrForeignToplevelHandleV1]) -> Vec<String> {
    let title = |handle: &_| {
        let found = shell.events.toplevels.iter().find(|t| t.handle == *handle);
        found.map(|t| t.title.clone()).unwrap()
    };
    entries.iter().map(title).collect()
}

/// The last thing the Shell was told of the switcher: the titles, the monitor and the selected
/// one; or `None` for "over", or for nothing told.
fn shown(koemawm: &mut Headless, shell: &mut TestClient) -> Option<(Vec<String>, WlOutput, u32)> {
    koemawm.roundtrip(shell);
    match shell.events.switcher.last()? {
        Switcher::Show(entries, output, selected) => {
            Some((titles(shell, entries), output.clone(), *selected))
        }
        Switcher::Hide => None,
    }
}

fn new_workspace(koemawm: &mut Headless) {
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
}

#[test]
fn the_key_with_the_modifier_held_goes_along_the_windows_most_recently_used_first_and_letting_go_brings_one()
{
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-order", ALT_TAB);
    let (mut shell, outputs) = shell_at(&mut koemawm, 15);
    let a = titled(&mut koemawm, &mut shell, "A");
    let b = titled(&mut koemawm, &mut shell, "B");
    let c = titled(&mut koemawm, &mut shell, "C");
    assert!(focused_is(&koemawm, &c));

    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    let (list, output, selected) = shown(&mut koemawm, &mut shell).expect("it opens");
    assert_eq!(
        list,
        ["C", "B", "A"],
        "the one in use first, then the most recent"
    );
    assert_eq!(selected, 1, "the next one is selected");
    assert_eq!(output, outputs[0]);
    assert!(
        focused_is(&koemawm, &c),
        "nothing changes until the modifier is let go"
    );

    tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().2, 2);
    tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().2, 0, "it goes around");
    shift_tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().2, 2, "Shift goes back");
    shift_tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().2, 1);

    release(&mut koemawm, KEY_LEFTALT);
    assert_eq!(shown(&mut koemawm, &mut shell), None, "it is over");
    assert!(focused_is(&koemawm, &b));

    // the list now has B first, and C, the one left, second
    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().0, ["B", "C", "A"]);
    release(&mut koemawm, KEY_LEFTALT);
    assert!(focused_is(&koemawm, &c));

    // no app heard the key, nor the switcher's selection
    koemawm.sync(&mut [&mut { a }]);
}

#[test]
fn a_quick_tap_goes_to_the_window_used_before_and_back() {
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-tap", ALT_TAB);
    let (mut shell, _) = shell_at(&mut koemawm, 15);
    let a = titled(&mut koemawm, &mut shell, "A");
    let b = titled(&mut koemawm, &mut shell, "B");
    for (wanted, other) in [(&a, &b), (&b, &a), (&a, &b)] {
        koemawm.chord(&[KEY_LEFTALT, KEY_TAB]);
        assert!(focused_is(&koemawm, wanted));
        assert!(!focused_is(&koemawm, other));
    }
}

#[test]
fn shift_with_the_key_opens_it_on_the_oldest_and_esc_changes_nothing() {
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-esc", ALT_TAB);
    let (mut shell, _) = shell_at(&mut koemawm, 15);
    let mut a = titled(&mut koemawm, &mut shell, "A");
    let _b = titled(&mut koemawm, &mut shell, "B");
    let mut c = titled(&mut koemawm, &mut shell, "C");

    press(&mut koemawm, KEY_LEFTALT);
    shift_tab(&mut koemawm);
    assert_eq!(
        shown(&mut koemawm, &mut shell).unwrap().2,
        2,
        "back from the first goes to the last"
    );
    tab(&mut koemawm);
    press(&mut koemawm, KEY_ESC);
    release(&mut koemawm, KEY_ESC);
    assert_eq!(shown(&mut koemawm, &mut shell), None);
    release(&mut koemawm, KEY_LEFTALT);
    assert!(focused_is(&koemawm, &c), "the window in use stays");
    koemawm.sync(&mut [&mut a, &mut c]);
    // Alt itself reached the app; Tab and Esc did not
    for app in [&c, &a] {
        assert!(!app.client.events.keys.contains(&1) && !app.client.events.keys.contains(&15));
    }
    // it is closed: the next key opens it anew, not moves a selection
    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().2, 1);
    release(&mut koemawm, KEY_LEFTALT);
}

#[test]
fn the_current_area_comes_first_and_a_window_of_another_area_brings_its_area() {
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-areas", ALT_TAB);
    let output = koemawm.output.clone();
    let (mut shell, _) = shell_at(&mut koemawm, 15);
    let a = titled(&mut koemawm, &mut shell, "A");
    let d = titled(&mut koemawm, &mut shell, "D");
    new_workspace(&mut koemawm);
    assert_eq!(workspaces(&koemawm, &output), (2, 1));
    let b = titled(&mut koemawm, &mut shell, "B");
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT]);
    assert_eq!(workspaces(&koemawm, &output), (2, 0));
    assert!(focused_is(&koemawm, &d));

    // by use: D, B, A; this Área's windows first: D, A, B
    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().0, ["D", "A", "B"]);
    tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().2, 2);
    release(&mut koemawm, KEY_LEFTALT);
    assert_eq!(workspaces(&koemawm, &output), (2, 1), "B's Área is shown");
    assert!(focused_is(&koemawm, &b));
    koemawm.sync(&mut [&mut { a }]);
}

#[test]
fn a_minimised_window_comes_back_and_one_in_tela_cheia_is_a_window_like_the_others() {
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-states", ALT_TAB);
    let (mut shell, _) = shell_at(&mut koemawm, 15);
    let mut a = titled(&mut koemawm, &mut shell, "A");
    let b = titled(&mut koemawm, &mut shell, "B");
    let mut c = titled(&mut koemawm, &mut shell, "C");
    let window = koemawm.window(&b);
    koemawm.state.minimize_window(&window);
    assert!(koemawm.state.is_minimized(&window));
    koemawm.sync(&mut [&mut a, &mut c]);

    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    let (list, _, selected) = shown(&mut koemawm, &mut shell).unwrap();
    assert!(list.contains(&"B".to_owned()), "{list:?}");
    assert_eq!(
        list[selected as usize], "B",
        "the one used before the one in use, minimised"
    );
    release(&mut koemawm, KEY_LEFTALT);
    assert!(!koemawm.state.is_minimized(&window));
    assert!(focused_is(&koemawm, &b));

    // C in tela cheia, then A: the switcher goes through both
    c.toplevel.set_fullscreen(None);
    koemawm.sync(&mut [&mut c]);
    koemawm.redraw_at_configured_size(&mut c);
    assert!(focused_is(&koemawm, &b), "it did not ask for the focus");
    koemawm.chord(&[KEY_LEFTALT, KEY_TAB]);
    assert!(focused_is(&koemawm, &c));
    koemawm.chord(&[KEY_LEFTALT, KEY_TAB]);
    assert!(focused_is(&koemawm, &b));
    // and out of it, to a window in tela cheia
    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    tab(&mut koemawm);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().0.len(), 3);
    release(&mut koemawm, KEY_LEFTALT);
    assert!(focused_is(&koemawm, &a));
}

#[test]
fn it_is_drawn_on_the_monitor_of_the_window_in_use_and_brings_a_window_of_another_monitor() {
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-monitors", ALT_TAB);
    let second = koemawm.add_output(OUTPUT_SIZE);
    let (mut shell, outputs) = shell_at(&mut koemawm, 15);
    let a = titled(&mut koemawm, &mut shell, "A");
    koemawm.motion(1280.0 + 300.0, 300.0);
    let b = titled(&mut koemawm, &mut shell, "B");
    assert_eq!(koemawm.state.output_of(&koemawm.window(&b)), Some(second));

    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    let (list, output, _) = shown(&mut koemawm, &mut shell).unwrap();
    assert_eq!(list, ["B", "A"]);
    assert_eq!(output, outputs[1], "where the window in use is");
    release(&mut koemawm, KEY_LEFTALT);
    assert!(focused_is(&koemawm, &a));

    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    let (_, output, _) = shown(&mut koemawm, &mut shell).unwrap();
    assert_eq!(output, outputs[0], "now on the first monitor");
    release(&mut koemawm, KEY_LEFTALT);
}

#[test]
fn with_nothing_to_switch_to_it_does_not_open() {
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-nothing", ALT_TAB);
    let (mut shell, _) = shell_at(&mut koemawm, 15);
    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    release(&mut koemawm, KEY_LEFTALT);
    assert_eq!(shown(&mut koemawm, &mut shell), None, "no window");
    let mut a = titled(&mut koemawm, &mut shell, "A");
    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    release(&mut koemawm, KEY_LEFTALT);
    assert!(shell.events.switcher.is_empty(), "one window, the one in use");
    assert!(focused_is(&koemawm, &a));
    koemawm.sync(&mut [&mut a]);
    assert!(
        !a.client.events.keys.contains(&15),
        "the key is the switcher's anyway"
    );
}

#[test]
fn it_does_not_open_under_the_lock_screen_and_the_lock_closes_it() {
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-lock", ALT_TAB);
    let (mut shell, _) = shell_at(&mut koemawm, 15);
    let _a = titled(&mut koemawm, &mut shell, "A");
    let b = titled(&mut koemawm, &mut shell, "B");
    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    assert!(shown(&mut koemawm, &mut shell).is_some());
    let _screen = koemawm.lock_session();
    assert_eq!(shown(&mut koemawm, &mut shell), None, "the lock takes it down");
    release(&mut koemawm, KEY_LEFTALT);
    press(&mut koemawm, KEY_LEFTALT);
    let told = shell.events.switcher.len();
    tab(&mut koemawm);
    release(&mut koemawm, KEY_LEFTALT);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.switcher.len(), told, "locked, nothing opens");
    assert!(koemawm.state.is_locked());
    let _ = b;
}

#[test]
fn the_chord_is_the_files_and_the_default_is_alt_tab_in_the_session_and_mod_ctrl_tab_in_the_window_mode() {
    // the window mode, as these tests run: no file, Mod is Alt, and Alt+Tab is the host's
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-default", "");
    let (mut shell, _) = shell_at(&mut koemawm, 15);
    let a = titled(&mut koemawm, &mut shell, "A");
    let _b = titled(&mut koemawm, &mut shell, "B");
    koemawm.chord(&[KEY_LEFTALT, KEY_TAB]);
    assert!(shell.events.switcher.is_empty() && !focused_is(&koemawm, &a));
    press(&mut koemawm, KEY_LEFTALT);
    press(&mut koemawm, KEY_LEFTCTRL);
    tab(&mut koemawm);
    assert!(shown(&mut koemawm, &mut shell).is_some());
    release(&mut koemawm, KEY_LEFTCTRL);
    assert_eq!(
        shown(&mut koemawm, &mut shell),
        None,
        "one of the chord's modifiers let go ends it"
    );
    assert!(focused_is(&koemawm, &a));
    release(&mut koemawm, KEY_LEFTALT);

    // the user's: Ctrl+Q, which has no Alt
    koemawm.configure("switcher-own", "[shortcuts]\nswitch_windows = \"Ctrl+Q\"\n");
    press(&mut koemawm, KEY_LEFTCTRL);
    press(&mut koemawm, KEY_Q);
    release(&mut koemawm, KEY_Q);
    assert_eq!(shown(&mut koemawm, &mut shell).unwrap().2, 1);
    shift_tab_like(&mut koemawm, KEY_Q);
    assert_eq!(
        shown(&mut koemawm, &mut shell).unwrap().2,
        0,
        "Shift goes back with the user's chord too"
    );
    tab_like(&mut koemawm, KEY_Q);
    release(&mut koemawm, KEY_LEFTCTRL);
    assert_eq!(shown(&mut koemawm, &mut shell), None);
    assert!(!focused_is(&koemawm, &a), "it went to B");
}

fn tab_like(koemawm: &mut Headless, key: Keycode) {
    press(koemawm, key);
    release(koemawm, key);
}

/// Shift and `key`, with the modifier of the chord still held.
fn shift_tab_like(koemawm: &mut Headless, key: Keycode) {
    press(koemawm, KEY_LEFTSHIFT);
    press(koemawm, key);
    release(koemawm, key);
    release(koemawm, KEY_LEFTSHIFT);
}

#[test]
fn a_shell_before_version_15_is_told_nothing_and_a_new_one_is() {
    let mut koemawm = Headless::new();
    koemawm.configure("switcher-old", ALT_TAB);
    let (mut old, _) = shell_at(&mut koemawm, 14);
    let (mut new, _) = shell_at(&mut koemawm, 15);
    let a = titled(&mut koemawm, &mut new, "A");
    let _b = titled(&mut koemawm, &mut new, "B");
    press(&mut koemawm, KEY_LEFTALT);
    tab(&mut koemawm);
    assert!(shown(&mut koemawm, &mut new).is_some());
    release(&mut koemawm, KEY_LEFTALT);
    koemawm.roundtrip(&mut new);
    koemawm.roundtrip(&mut old);
    assert!(old.events.switcher.is_empty() && old.events.switcher_entries.is_empty());
    assert!(focused_is(&koemawm, &a), "it switches all the same");
    assert!(new.events.switcher.len() >= 2);
}
