//! The keyboard layout from the XKB variables: in force while `koemawm.toml` names none, and one
//! xkb does not have must not stop koemaWM. Its own test binary, because it changes the process
//! environment.

mod common;

use std::path::PathBuf;

#[test]
fn an_unknown_keyboard_layout_falls_back_instead_of_stopping_koemawm() {
    // SAFETY: the only test of this binary, so no other thread reads the environment
    unsafe { std::env::set_var("XKB_DEFAULT_LAYOUT", "s") };
    let koemawm = common::Headless::new();
    assert!(koemawm.state.seat.get_keyboard().is_some());

    // without layouts in the file, the variables' layout is in force
    // SAFETY: as above
    unsafe {
        std::env::set_var("XKB_DEFAULT_LAYOUT", "br");
        std::env::set_var("XKB_DEFAULT_VARIANT", "abnt2");
    }
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("config-koemawm-xkb-variables");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut koemawm = common::Headless::new();
    let mut app = koemawm.open_app(200, 100);
    let mut keymap = |koemawm: &mut common::Headless| {
        koemawm.state.load_config(&dir);
        koemawm.roundtrip(&mut app.client);
        app.client.events.keymap.clone().expect("wl_keyboard.keymap")
    };
    assert!(keymap(&mut koemawm).contains("Portuguese (Brazil)"));
    std::fs::write(
        dir.join("koemawm.toml"),
        "[keyboard]\nlayouts = [{ layout = \"us\" }]\n",
    )
    .unwrap();
    assert!(keymap(&mut koemawm).contains("English (US)"));
    // the key taken out again
    std::fs::write(dir.join("koemawm.toml"), "").unwrap();
    assert!(keymap(&mut koemawm).contains("Portuguese (Brazil)"));
    assert_eq!(koemawm.state.config_errors, vec![]);
}
