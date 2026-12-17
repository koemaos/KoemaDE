//! The keyboard layout from the XKB variables: in force while `koema-comp.toml` names none, and one
//! xkb does not have must not stop Koema Comp. Its own test binary, because it changes the process
//! environment.

mod common;

use std::path::PathBuf;

#[test]
fn an_unknown_keyboard_layout_falls_back_instead_of_stopping_koema_comp() {
    // SAFETY: the only test of this binary, so no other thread reads the environment
    unsafe { std::env::set_var("XKB_DEFAULT_LAYOUT", "s") };
    let koema_comp = common::Headless::new();
    assert!(koema_comp.state.seat.get_keyboard().is_some());

    // without layouts in the file, the variables' layout is in force
    // SAFETY: as above
    unsafe {
        std::env::set_var("XKB_DEFAULT_LAYOUT", "br");
        std::env::set_var("XKB_DEFAULT_VARIANT", "abnt2");
    }
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("config-koema-comp-xkb-variables");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut koema_comp = common::Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let mut keymap = |koema_comp: &mut common::Headless| {
        koema_comp.state.load_config(&dir);
        koema_comp.roundtrip(&mut app.client);
        app.client.events.keymap.clone().expect("wl_keyboard.keymap")
    };
    assert!(keymap(&mut koema_comp).contains("Portuguese (Brazil)"));
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"us\" }]\n",
    )
    .unwrap();
    assert!(keymap(&mut koema_comp).contains("English (US)"));
    // the key taken out again
    std::fs::write(dir.join("koema-comp.toml"), "").unwrap();
    assert!(keymap(&mut koema_comp).contains("Portuguese (Brazil)"));
    assert_eq!(koema_comp.state.config_errors, vec![]);
}
