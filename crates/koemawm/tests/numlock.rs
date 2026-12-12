//! `[keyboard] numlock`: the real session starts with Num Lock on, so that the keypad's digits
//! count from the start, in the lock screen's password too.

mod common;

use std::path::PathBuf;

use common::*;

fn config_dir(name: &str, text: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-numlock-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("koemawm.toml"), text).unwrap();
    dir
}

fn num_lock(koemawm: &Headless) -> bool {
    koemawm
        .state
        .seat
        .get_keyboard()
        .unwrap()
        .modifier_state()
        .num_lock
}

/// The Num Lock key.
const KEY_NUMLOCK: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(69 + 8);

#[test]
fn the_session_starts_with_num_lock_on_and_the_key_still_turns_it_off() {
    let mut koemawm = Headless::new();
    assert!(!num_lock(&koemawm), "a keymap starts with it off");
    koemawm.state.load_config(&config_dir("default", ""));
    koemawm.state.lock_numlock_as_configured();
    assert!(num_lock(&koemawm));

    // the user's own press stands, through a reload that changes nothing of the keyboard
    koemawm.chord(&[KEY_NUMLOCK]);
    assert!(!num_lock(&koemawm));
    koemawm
        .state
        .load_config(&config_dir("default", "[tiling]\ngap = 4\n"));
    assert!(!num_lock(&koemawm));

    // a new keymap starts as the session does
    koemawm.state.load_config(&config_dir(
        "layouts",
        "[keyboard]\nlayouts = [{ layout = \"br\" }]\n",
    ));
    assert!(num_lock(&koemawm));
}

#[test]
fn the_key_turned_off_leaves_num_lock_alone_and_turned_on_locks_it() {
    let mut koemawm = Headless::new();
    koemawm
        .state
        .load_config(&config_dir("off", "[keyboard]\nnumlock = false\n"));
    koemawm.state.lock_numlock_as_configured();
    assert!(!num_lock(&koemawm));
    koemawm
        .state
        .load_config(&config_dir("off", "[keyboard]\nnumlock = true\n"));
    assert!(num_lock(&koemawm));
}

#[test]
fn in_the_window_mode_num_lock_is_the_host_sessions() {
    let mut koemawm = Headless::new();
    koemawm.state.window_mode = true;
    koemawm.state.load_config(&config_dir("window", ""));
    koemawm.state.lock_numlock_as_configured();
    assert!(!num_lock(&koemawm));
}

/// Turning Num Lock on leaves the layout in force alone.
#[test]
fn locking_num_lock_keeps_the_layout_in_force() {
    const KEY_F8: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(66 + 8);
    let two =
        "layouts = [{ layout = \"us\" }, { layout = \"br\" }]\n[shortcuts]\nswitch_layout = \"Mod+F8\"\n";
    let layout = |koemawm: &mut Headless| {
        let keyboard = koemawm.state.seat.get_keyboard().unwrap();
        keyboard.with_xkb_state(&mut koemawm.state, |context| {
            let xkb = context.xkb().lock().unwrap();
            xkb.layouts().position(|l| l == xkb.active_layout()).unwrap()
        })
    };
    let mut koemawm = Headless::new();
    koemawm
        .state
        .load_config(&config_dir("two", &format!("[keyboard]\nnumlock = false\n{two}")));
    assert_eq!(layout(&mut koemawm), 0);
    koemawm.chord(&[KEY_LEFTALT, KEY_F8]);
    assert_eq!(layout(&mut koemawm), 1);
    assert!(!num_lock(&koemawm));

    koemawm
        .state
        .load_config(&config_dir("two", &format!("[keyboard]\nnumlock = true\n{two}")));
    assert!(num_lock(&koemawm));
    assert_eq!(
        layout(&mut koemawm),
        1,
        "the second layout is still the one in force"
    );
}
