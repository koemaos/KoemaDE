//! "Koema Comp sem tela": what is wrong with Koema Comp's configuration files reaches the Koema Shell
//! through `koema_shell_v1` version 3, for its faixa de erros; a shell of version 2 is told
//! nothing new and works as before.

mod common;

use std::path::PathBuf;

use common::*;
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::input::keyboard::Keycode;

const KEY_S: Keycode = Keycode::new(31 + 8);

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn shell_at(koema_comp: &mut Headless, version: u32) -> TestClient {
    let mut shell = koema_comp.connect_shell();
    let _: KoemaShellV1 = shell.bind(version);
    koema_comp.roundtrip(&mut shell);
    shell
}

#[test]
fn the_shell_is_told_the_errors_in_force_when_they_change_and_when_it_binds() {
    let dir = config_dir("errors-told");
    let file = dir.join("koema-comp.toml").display().to_string();
    let mut koema_comp = Headless::new();
    let mut shell = shell_at(&mut koema_comp, 3);
    koema_comp.state.load_config(&dir);
    koema_comp.roundtrip(&mut shell);
    assert!(
        shell.events.config_error_lists.is_empty(),
        "nothing wrong, nothing told"
    );

    std::fs::write(dir.join("koema-comp.toml"), "[keyboard]\nrepeat_rate = 0\n").unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.roundtrip(&mut shell);
    let repeat = (
        file.clone(),
        2,
        "repeat_rate: precisa ser um número inteiro de 1 a 100".to_owned(),
    );
    assert_eq!(shell.events.config_error_lists, [vec![repeat.clone()]]);

    koema_comp.state.load_config(&dir);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        shell.events.config_error_lists.len(),
        1,
        "read again unchanged: nothing new"
    );

    // a layout the XKB does not have is found only when the keymap is made
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[keyboard]\nrepeat_rate = 0\nlayouts = [{ layout = \"xx\" }]\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.roundtrip(&mut shell);
    let told = shell.events.config_error_lists.last().unwrap().clone();
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(told[0], repeat);
    assert_eq!((&told[1].0, told[1].1), (&file, 3));
    assert!(told[1].2.starts_with("layouts: "), "{told:?}");

    let restarted = shell_at(&mut koema_comp, 3);
    assert_eq!(
        restarted.events.config_error_lists,
        [told],
        "a shell started again is told at once"
    );

    std::fs::write(dir.join("koema-comp.toml"), "").unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        shell.events.config_error_lists.last(),
        Some(&vec![]),
        "fixed: an empty list"
    );
}

#[test]
fn a_reason_too_long_for_one_message_is_cut_and_the_shell_stays_connected() {
    let dir = config_dir("errors-long");
    let mut koema_comp = Headless::new();
    let mut shell = shell_at(&mut koema_comp, 3);
    let layout = "x".repeat(10_000);
    std::fs::write(
        dir.join("koema-comp.toml"),
        format!("[keyboard]\nlayouts = [{{ layout = \"{layout}\" }}]\n"),
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.roundtrip(&mut shell);
    let told = &shell.events.config_error_lists[0];
    assert_eq!(told.len(), 1);
    assert!(told[0].2.starts_with("layouts: ") && told[0].2.len() < 4096);
}

#[test]
fn a_shell_of_version_2_is_told_no_errors_and_still_gets_the_menu_gesture() {
    let dir = config_dir("errors-version-2");
    let mut koema_comp = Headless::new();
    koema_comp.add_output(OUTPUT_SIZE);
    let (mut shell, _) = koema_comp.connect_shell_with_outputs();
    std::fs::write(dir.join("koema-comp.toml"), "[keyboard]\nrepeat_rate = 0\n").unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.chord(&[KEY_LEFTALT, KEY_S]);
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.config_error_lists.is_empty());
    assert!(shell.events.config_errors.is_empty());
    assert_eq!(shell.events.start_menus.len(), 1);
}
