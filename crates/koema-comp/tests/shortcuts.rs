//! "Koema Comp sem tela": Koema Comp's keyboard shortcuts, and that their keys stay away from apps.

mod common;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;

use koema_comp::{BTN_LEFT, Modifier};
use smithay::input::keyboard::Keycode;
use smithay::{backend::input::KeyState, utils::Rectangle};
use std::{cell::RefCell, path::Path, process::Command, rc::Rc};

use common::*;

const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_F1: Keycode = Keycode::new(59 + 8);
const KEY_F2: Keycode = Keycode::new(60 + 8);
const KEY_F12: Keycode = Keycode::new(88 + 8);

// evdev codes, as the app receives them
const CTRL: u32 = 29;
const F2: u32 = 60;
const ALT: u32 = 56;
const META: u32 = 125;
const SHIFT: u32 = 42;
const UP: u32 = 103;
const E: u32 = 18;

#[test]
fn modifier_and_up_maximizes_the_active_window_and_down_restores_it() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(
        a.client.events.toplevel_sizes.last(),
        Some(&OUTPUT_SIZE),
        "the app is asked to fill the usable area"
    );
    koema_comp.redraw_at_configured_size(&mut a);
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((0, 0).into(), OUTPUT_SIZE.into())
    );

    koema_comp.chord(&[KEY_LEFTALT, KEY_DOWN]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(
        a.client.events.toplevel_sizes.last(),
        Some(&(200, 100)),
        "the app gets its size from before back"
    );
    koema_comp.redraw_at_configured_size(&mut a);
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((100, 100).into(), (200, 100).into()),
        "and its place"
    );

    assert_eq!(
        a.client.events.keys,
        [ALT, ALT],
        "only the modifier reached the app"
    );
    assert_eq!(a.client.events.key_releases, [ALT, ALT], "and only its release");
}

#[test]
fn alt_and_f4_asks_the_active_window_to_close() {
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_app(200, 100);
    let mut active = koema_comp.open_app(200, 100);

    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut behind, &mut active]);

    assert!(active.client.events.close_requested);
    assert!(
        !behind.client.events.close_requested,
        "only the active window is asked"
    );
    assert_eq!(active.client.events.keys, [ALT], "F4 did not reach the app");
    assert_eq!(active.client.events.key_releases, [ALT], "nor did its release");
}

#[test]
fn other_keys_and_other_modifier_combinations_still_reach_the_app() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);

    koema_comp.chord(&[KEY_UP]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_UP]);
    koema_comp.chord(&[KEY_LEFTSHIFT, KEY_E]);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(a.client.events.keys, [UP, ALT, SHIFT, UP, SHIFT, E]);
    assert_eq!(a.client.events.key_releases, [UP, UP, SHIFT, ALT, E, SHIFT]);
    assert!(
        !a.client.events.toplevel_sizes.contains(&OUTPUT_SIZE),
        "Alt+Shift+Up is not Alt+Up: the window is not maximised"
    );
}

#[test]
fn a_shortcut_key_released_after_its_modifier_does_not_reach_the_app() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);

    koema_comp.state.key(KEY_LEFTALT, KeyState::Pressed, time());
    koema_comp.state.key(KEY_UP, KeyState::Pressed, time());
    koema_comp.state.key(KEY_LEFTALT, KeyState::Released, time());
    koema_comp.state.key(KEY_UP, KeyState::Released, time());
    // and the next plain Up goes through whole
    koema_comp.chord(&[KEY_UP]);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(a.client.events.keys, [ALT, UP]);
    assert_eq!(a.client.events.key_releases, [ALT, UP]);
}

#[test]
fn in_the_real_session_super_is_the_modifier_of_shortcuts_and_drags() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut a]);
    assert!(
        !a.client.events.toplevel_sizes.contains(&OUTPUT_SIZE),
        "Alt+Up is an app's key in the real session"
    );

    // Super + left drag moves the window
    koema_comp.state.key(KEY_LEFTMETA, KeyState::Pressed, time());
    koema_comp.motion(150.0, 150.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(250.0, 200.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.state.key(KEY_LEFTMETA, KeyState::Released, time());
    assert_eq!(koema_comp.geometry(&a).loc, (200, 150).into());

    koema_comp.chord(&[KEY_LEFTMETA, KEY_UP]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&OUTPUT_SIZE));

    // Alt+F4 stays Alt in every mode
    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut a]);
    assert!(a.client.events.close_requested);
    assert_eq!(a.client.events.keys, [ALT, UP, META, META, ALT]);
}

#[test]
fn modifier_shift_and_e_ends_koema_comp() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    assert!(!koema_comp.state.quit_requested);

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    koema_comp.sync(&mut [&mut a]);

    assert!(koema_comp.state.quit_requested);
    assert_eq!(a.client.events.keys, [ALT, SHIFT], "E did not reach the app");
}

#[test]
fn in_the_real_session_ctrl_alt_and_a_function_key_switches_to_that_tty() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    let switched = Rc::new(RefCell::new(Vec::new()));
    let record = switched.clone();
    koema_comp.state.switch_vt = Some(Box::new(move |vt| record.borrow_mut().push(vt)));
    let mut a = koema_comp.open_app(200, 100);

    koema_comp.chord(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F1]);
    koema_comp.chord(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F4]);
    koema_comp.chord(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F12]);
    // without Ctrl it is the close shortcut, not a TTY
    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(*switched.borrow(), [1, 4, 12]);
    assert!(a.client.events.close_requested);
    assert_eq!(
        a.client.events.keys,
        [CTRL, ALT, CTRL, ALT, CTRL, ALT, ALT],
        "the function keys did not reach the app"
    );
    assert_eq!(
        a.client.events.key_releases,
        [ALT, CTRL, ALT, CTRL, ALT, CTRL, ALT]
    );
}

#[test]
fn in_the_window_ctrl_alt_and_a_function_key_reach_the_app() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);

    // there is no TTY to switch: the host session has that
    koema_comp.chord(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F2]);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(a.client.events.keys, [CTRL, ALT, F2]);
}

const KEY_G: Keycode = Keycode::new(34 + 8);
const KEY_Q: Keycode = Keycode::new(16 + 8);
const KEY_Y: Keycode = Keycode::new(21 + 8);
const F4: u32 = 62;
const G: u32 = 34;

#[test]
fn an_action_given_other_keys_acts_by_them_and_its_old_keys_reach_the_app() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.place(&a, 100, 100);

    koema_comp.configure("moved", "[shortcuts]\nmaximize_window = \"Mod+Shift+Up\"\n");
    assert_eq!(koema_comp.state.config_errors, vec![]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut a]);
    assert!(
        !a.client.events.toplevel_sizes.contains(&OUTPUT_SIZE),
        "Alt+Up no longer maximises"
    );
    assert_eq!(a.client.events.keys, [ALT, UP], "it is the app's");

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_UP]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&OUTPUT_SIZE));
    assert_eq!(a.client.events.keys, [ALT, UP, ALT, SHIFT]);
}

#[test]
fn an_action_without_keys_leaves_its_combination_to_the_apps() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);

    koema_comp.configure("none", "[shortcuts]\nclose_window = \"\"\n");
    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut a]);
    assert!(!a.client.events.close_requested);
    assert_eq!(a.client.events.keys, [ALT, F4]);
}

#[test]
fn two_actions_with_the_same_keys_are_an_error_and_the_shortcuts_in_force_stay() {
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.configure("clash", "[shortcuts]\nclose_window = \"Mod+Q\"\n");

    koema_comp.configure(
        "clash",
        "[shortcuts]\nclose_window = \"Mod+G\"\nopen_browser = \"Mod+G\"\n",
    );
    assert_eq!(
        koema_comp
            .state
            .config_errors
            .iter()
            .map(|e| e.line)
            .collect::<Vec<_>>(),
        [Some(3), Some(2)],
        "an error of both keys"
    );
    koema_comp.chord(&[KEY_LEFTALT, KEY_G]);
    koema_comp.sync(&mut [&mut a]);
    assert!(!a.client.events.close_requested, "Mod+G is not in force");
    koema_comp.chord(&[KEY_LEFTALT, KEY_Q]);
    koema_comp.sync(&mut [&mut a]);
    assert!(a.client.events.close_requested, "Mod+Q still closes");
    assert_eq!(a.client.events.keys, [ALT, G, ALT]);
}

const KEY_MINUS: Keycode = Keycode::new(12 + 8);
const KEY_EQUAL: Keycode = Keycode::new(13 + 8);
const KEY_T: Keycode = Keycode::new(20 + 8);

/// Super+Shift+= types `plus` and Super+Shift+- `underscore`, and still match the
/// Tiling's vertical resize, whose defaults are the unshifted keys.
#[test]
fn shift_with_a_symbol_key_matches_its_shortcut() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    let mut a = koema_comp.open_app(200, 100);

    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_EQUAL]);
    koema_comp.chord(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_MINUS]);
    koema_comp.sync(&mut [&mut a]);

    assert_eq!(
        a.client.events.keys,
        [META, SHIFT, META, SHIFT],
        "= and - did not reach the app"
    );
}

/// A file that gives another shortcut the keys of a Tiling default stays in force;
/// the Tiling action goes without keys, and the faixa de erros says which.
#[test]
fn a_tiling_default_yields_to_a_shortcut_of_the_users() {
    let mark = format!("{TMP}/koema-custom-over-tiling");
    let _ = std::fs::remove_file(&mark);
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.configure(
        "tiling-yields",
        &format!("[[shortcuts.custom]]\nkeys = \"Mod+T\"\ncommand = [\"touch\", \"{mark}\"]\n"),
    );
    let reasons: Vec<_> = (koema_comp.state.config_errors.iter())
        .map(|e| e.reason.as_str())
        .collect();
    assert_eq!(
        reasons,
        ["toggle_tiling: a combinação Mod+T é de custom no arquivo: fica sem atalho"]
    );

    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(a.client.events.keys, [ALT], "T did not reach the app");
    let started = std::time::Instant::now();
    while !Path::new(&mark).exists() {
        assert!(started.elapsed().as_secs() < 5, "the user's command never ran");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn a_shortcut_of_the_users_runs_its_command() {
    let mark = format!("{TMP}/koema-custom-ran");
    let _ = std::fs::remove_file(&mark);
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.configure(
        "custom",
        &format!("[[shortcuts.custom]]\nkeys = \"Mod+G\"\ncommand = [\"touch\", \"{mark}\"]\n"),
    );

    koema_comp.chord(&[KEY_LEFTALT, KEY_G]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(a.client.events.keys, [ALT], "G did not reach the app");
    let started = std::time::Instant::now();
    while !Path::new(&mark).exists() {
        assert!(started.elapsed().as_secs() < 5, "the command never ran");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Atalhos e o gravador de atalho: a shortcut of the user's deleted in the
/// Painel de Configurações is no longer in the file, and its keys are the apps' again.
#[test]
fn a_shortcut_of_the_users_taken_out_of_the_file_gives_its_keys_back_to_the_apps() {
    let mark = format!("{TMP}/koema-custom-gone");
    let _ = std::fs::remove_file(&mark);
    let mut koema_comp = Headless::new();
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.configure(
        "custom-gone",
        &format!("[[shortcuts.custom]]\nkeys = \"Mod+G\"\ncommand = [\"touch\", \"{mark}\"]\n"),
    );
    koema_comp.configure("custom-gone", "[shortcuts]\n");

    koema_comp.chord(&[KEY_LEFTALT, KEY_G]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(a.client.events.keys, [ALT, G], "G reaches the app");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!Path::new(&mark).exists(), "the command did not run");
}

#[test]
fn in_the_real_session_the_tty_switch_wins_over_any_shortcut_of_the_file() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    let switched = Rc::new(RefCell::new(Vec::new()));
    let record = switched.clone();
    koema_comp.state.switch_vt = Some(Box::new(move |vt| record.borrow_mut().push(vt)));
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.configure("vt", "[shortcuts]\nclose_window = \"Ctrl+Alt+F2\"\n");

    koema_comp.chord(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F2]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(*switched.borrow(), [2]);
    assert!(!a.client.events.close_requested);
}

#[test]
fn a_shortcut_the_file_gives_the_layout_switch_tells_the_app_the_next_layout() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.configure(
        "layout",
        "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"br\" }]\n\
         [shortcuts]\nswitch_layout = \"Mod+Ctrl+Y\"\n",
    );
    assert_eq!(koema_comp.state.config_errors, vec![]);

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_Y]);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.modifiers.1, 1, "the second layout");
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_Y]);
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.modifiers.1, 0, "and round to the first");
    assert_eq!(
        app.client.events.keys,
        [ALT, CTRL, ALT, CTRL],
        "Space did not reach the app"
    );
}

#[test]
fn the_tap_of_super_alone_can_be_turned_off() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    let (mut shell, _) = koema_comp.connect_shell_with_outputs();
    koema_comp.configure("tap", "[shortcuts]\nsuper_tap = false\n");

    koema_comp.chord(&[KEY_LEFTMETA]);
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.start_menus.is_empty());

    koema_comp.configure("tap", "");
    koema_comp.chord(&[KEY_LEFTMETA]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.start_menus.len(), 1, "on by default");
}

/// The test terminals' folder, so that no test ever starts the user's own terminal.
const TMP: &str = env!("CARGO_TARGET_TMPDIR");

/// Writes a terminal at `path` that leaves a mark next to itself when it runs, presses
/// modifier + Enter in a child copy of this test binary whose environment `set_env` adjusts,
/// and waits for the mark. Changing this process's environment instead would race with the
/// tests running beside it.
fn terminal_started_with(path: &str, set_env: impl FnOnce(&mut Command) -> &mut Command) {
    let mark = format!("{path}-ran");
    std::fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
    executable_file::write_executable(path, format!("#!/bin/sh\necho \"$@\" > '{mark}'\n"));
    let _ = std::fs::remove_file(&mark);

    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", "press_modifier_and_enter", "--ignored", "--quiet"]);
    assert!(set_env(&mut child).status().unwrap().success());

    let started = std::time::Instant::now();
    while !Path::new(&mark).exists() {
        assert!(started.elapsed().as_secs() < 5, "the terminal never ran");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn modifier_and_enter_starts_the_terminal_named_in_the_environment() {
    let terminal = format!("{TMP}/koema-terminal");
    terminal_started_with(&terminal, |child| child.env("TERMINAL", &terminal));
}

/// With no terminal in the file nor in `$TERMINAL`, the first installed terminal by its name: the
/// one the KoemaOS ships, or one the user installed. Not an app of another kind.
#[test]
fn without_the_variable_modifier_and_enter_starts_the_first_installed_terminal() {
    let xdg = format!("{TMP}/koema-xdg-installed-terminal");
    let program = format!("{TMP}/koema-installed-terminal");
    terminal_started_with(&program, |child| {
        // koema-test.desktop, an app that is no terminal, would run the wrong program
        desktop(&xdg, &format!("{TMP}/koema-no-terminal"), "", child);
        let apps = format!("{xdg}/data/applications");
        for (file, name, exec) in [
            (
                "koema-zeta.desktop",
                "Zeta",
                format!("{TMP}/koema-other-terminal"),
            ),
            ("koema-alfa.desktop", "Alfa", program.clone()),
        ] {
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{exec}\"\n\
                 Categories=System;TerminalEmulator;\n"
            );
            std::fs::write(format!("{apps}/{file}"), entry).unwrap();
        }
        child.env_remove("TERMINAL")
    });
}

/// foot, the terminal the KoemaOS ships, comes before a terminal whose name sorts first.
#[test]
fn without_the_variable_foot_comes_before_another_installed_terminal() {
    let xdg = format!("{TMP}/koema-xdg-foot-first");
    let program = format!("{TMP}/koema-foot-first");
    terminal_started_with(&program, |child| {
        desktop(&xdg, &format!("{TMP}/koema-no-terminal-foot"), "", child);
        let apps = format!("{xdg}/data/applications");
        for (file, name, exec) in [
            (
                "koema-alfa.desktop",
                "Alfa",
                format!("{TMP}/koema-other-terminal-foot"),
            ),
            ("foot.desktop", "Foot", program.clone()),
        ] {
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{exec}\"\n\
                 Categories=System;TerminalEmulator;\n"
            );
            std::fs::write(format!("{apps}/{file}"), entry).unwrap();
        }
        child.env_remove("TERMINAL")
    });
}

/// Points the child at a configuration and app folders of its own in `xdg`, with `koema-comp`
/// as its koema-comp.toml and an app `koema-test.desktop` that runs `program`, which the system
/// takes for its browser. Its `$TERMINAL` runs nothing of the user's either.
fn desktop<'a>(xdg: &str, program: &str, koema_comp: &str, child: &'a mut Command) -> &'a mut Command {
    let _ = std::fs::remove_dir_all(xdg);
    let (config, data) = (format!("{xdg}/config"), format!("{xdg}/data"));
    std::fs::create_dir_all(format!("{config}/koema")).unwrap();
    std::fs::create_dir_all(format!("{data}/applications")).unwrap();
    std::fs::write(format!("{config}/koema/koema-comp.toml"), koema_comp).unwrap();
    std::fs::write(
        format!("{config}/mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/https=koema-test.desktop\n",
    )
    .unwrap();
    std::fs::write(
        format!("{data}/applications/koema-test.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Koema test\nExec=\"{program}\" %U\n\
             MimeType=x-scheme-handler/https;\n"
        ),
    )
    .unwrap();
    child
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_CONFIG_DIRS", &config)
        .env("XDG_DATA_HOME", &data)
        .env("XDG_DATA_DIRS", &data)
        .env("TERMINAL", format!("{xdg}/none"))
}

#[test]
fn modifier_and_enter_starts_the_terminal_the_file_names() {
    let xdg = format!("{TMP}/koema-xdg-terminal");
    let program = format!("{TMP}/koema-desktop-terminal");
    let koema_comp = "[shortcuts]\nterminal = \"koema-test.desktop\"\n";
    terminal_started_with(&program, |child| desktop(&xdg, &program, koema_comp, child));
}

#[test]
fn the_browser_shortcut_starts_the_systems_browser_or_the_one_the_file_names() {
    // the key of the browser, which has none by default, is pressed as the terminal's
    let keys = "[shortcuts]\nopen_terminal = \"\"\nopen_browser = \"Mod+Return\"\n";
    let xdg = format!("{TMP}/koema-xdg-browser");
    let program = format!("{TMP}/koema-desktop-browser");
    terminal_started_with(&program, |child| desktop(&xdg, &program, keys, child));

    let xdg = format!("{TMP}/koema-xdg-browser-named");
    let program = format!("{TMP}/koema-desktop-browser-named");
    let koema_comp = format!("{keys}browser = \"koema-named.desktop\"\n");
    terminal_started_with(&program, |child| {
        desktop(&xdg, &program, &koema_comp, child);
        // the system has no browser, and the app named does not say it is one
        let apps = format!("{xdg}/data/applications");
        std::fs::remove_file(format!("{apps}/koema-test.desktop")).unwrap();
        std::fs::write(
            format!("{apps}/koema-named.desktop"),
            format!("[Desktop Entry]\nType=Application\nName=Koema named\nExec=\"{program}\"\n"),
        )
        .unwrap();
        child
    });
}

/// The shortcut that shows the list of shortcuts starts the Painel on its
/// page `shortcuts` (a `koema-painel` of the test's own, found on the `PATH`).
#[test]
fn the_shortcuts_list_shortcut_starts_the_painel_on_the_shortcuts_page() {
    let keys = "[shortcuts]\nopen_terminal = \"\"\nshow_shortcuts = \"Mod+Return\"\n";
    let xdg = format!("{TMP}/koema-xdg-show-shortcuts");
    let bin = format!("{TMP}/koema-fake-painel-bin");
    let program = format!("{bin}/koema-painel");
    terminal_started_with(&program, |child| {
        let path = format!("{bin}:{}", std::env::var("PATH").unwrap_or_default());
        desktop(&xdg, &program, keys, child).env("PATH", path)
    });
    let started = std::time::Instant::now();
    loop {
        let said = std::fs::read_to_string(format!("{program}-ran")).unwrap();
        if !said.is_empty() {
            assert_eq!(said.trim(), "--pagina shortcuts");
            break;
        }
        assert!(
            started.elapsed().as_secs() < 5,
            "the Painel was started with no page"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
#[ignore = "run by the tests above"]
fn press_modifier_and_enter() {
    // the program that would start must be one of the test programs
    let apps = std::env::var("XDG_DATA_DIRS").is_ok_and(|d| d.starts_with(TMP));
    // with no `$TERMINAL`, the installed terminals are the test's own
    let ours = std::env::var("TERMINAL").map_or(apps, |t| t.starts_with(TMP));
    let config = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|c| c.starts_with(TMP));
    assert!(ours && (config.is_none() || apps), "run by the tests above");

    let mut koema_comp = Headless::new();
    if let Some(config) = config {
        koema_comp.state.load_config(&Path::new(&config).join("koema"));
        assert_eq!(koema_comp.state.config_errors, vec![]);
    }
    let mut a = koema_comp.open_app(200, 100);
    koema_comp.chord(&[KEY_LEFTALT, KEY_ENTER]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(a.client.events.keys, [ALT], "Enter did not reach the app");
}

// The Painel de Configurações' shortcut recorder: Koema Comp hands its window the keys of the
// shortcuts, through the standard keyboard-shortcuts-inhibit request.

#[test]
fn while_the_painel_records_its_window_gets_the_shortcuts_keys_but_quit_still_quits() {
    let mut koema_comp = Headless::new();
    // quit by the keys of the file, not by its default's
    koema_comp.configure("recorder-quit", "[shortcuts]\nquit = \"Mod+Q\"\n");
    let mut painel = koema_comp.open_painel(200, 100);
    let inhibitor = koema_comp.inhibit_shortcuts(&mut painel);
    assert!(inhibitor.is_active(), "Koema Comp grants it to the Painel");

    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.sync(&mut [&mut painel]);
    assert!(!painel.client.events.close_requested);
    assert!(!painel.client.events.toplevel_sizes.contains(&OUTPUT_SIZE));
    assert_eq!(
        painel.client.events.keys,
        [ALT, F4, ALT, UP],
        "the keys reach the Painel"
    );

    koema_comp.chord(&[KEY_LEFTALT, KEY_Q]);
    assert!(
        koema_comp.state.quit_requested,
        "quitting the session is never suspended"
    );
}

#[test]
fn while_the_painel_records_the_tty_switch_still_acts_and_a_tap_of_super_opens_no_menu() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_modifier(Modifier::Super);
    let switched = Rc::new(RefCell::new(Vec::new()));
    let record = switched.clone();
    koema_comp.state.switch_vt = Some(Box::new(move |vt| record.borrow_mut().push(vt)));
    let (mut shell, _) = koema_comp.connect_shell_with_outputs();
    let mut painel = koema_comp.open_painel(200, 100);
    let inhibitor = koema_comp.inhibit_shortcuts(&mut painel);
    assert!(inhibitor.is_active());

    koema_comp.chord(&[KEY_LEFTMETA]);
    koema_comp.chord(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F2]);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut painel]);

    assert!(
        shell.events.start_menus.is_empty(),
        "the tap reached the Painel instead"
    );
    assert_eq!(*switched.borrow(), [2]);
    assert_eq!(painel.client.events.keys, [META, CTRL, ALT]);
}

#[test]
fn the_request_falls_when_the_painel_loses_the_focus_and_stays_fallen() {
    let mut koema_comp = Headless::new();
    let mut painel = koema_comp.open_painel(200, 100);
    koema_comp.place(&painel, 0, 0);
    let inhibitor = koema_comp.inhibit_shortcuts(&mut painel);
    assert!(inhibitor.is_active());

    let mut other = koema_comp.open_app(200, 100);
    koema_comp.place(&other, 600, 300);
    koema_comp.sync(&mut [&mut painel]);
    assert!(!inhibitor.is_active(), "Koema Comp tells the Painel it fell");
    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut other]);
    assert!(
        other.client.events.close_requested,
        "the other window's shortcuts act"
    );

    // back on the Painel, the old request does not come back by itself
    koema_comp.click(50.0, 50.0);
    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut painel]);
    assert!(!inhibitor.is_active());
    assert!(painel.client.events.close_requested);
}

#[test]
fn the_shortcuts_come_back_when_the_painel_withdraws_its_request() {
    let mut koema_comp = Headless::new();
    let mut painel = koema_comp.open_painel(200, 100);
    let inhibitor = koema_comp.inhibit_shortcuts(&mut painel);
    inhibitor.object.destroy();
    koema_comp.sync(&mut [&mut painel]);

    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut painel]);
    assert!(painel.client.events.close_requested);
}

#[test]
fn on_azerty_the_key_the_recorder_writes_for_1_acts() {
    let mut koema_comp = Headless::new();
    // what the Painel's recorder writes for Alt and the key 1 on a French keyboard
    koema_comp.configure(
        "recorder-azerty",
        "[keyboard]\nlayouts = [{ layout = \"fr\" }]\n\
         [shortcuts]\nmaximize_window = \"Mod+ampersand\"\n",
    );
    let mut a = koema_comp.open_app(200, 100);

    koema_comp.chord(&[KEY_LEFTALT, Keycode::new(2 + 8)]);
    koema_comp.sync(&mut [&mut a]);
    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&OUTPUT_SIZE));
}

#[test]
fn the_shortcuts_come_back_when_the_painels_window_closes() {
    let mut koema_comp = Headless::new();
    let mut other = koema_comp.open_app(200, 100);
    let mut painel = koema_comp.open_painel(200, 100);
    let inhibitor = koema_comp.inhibit_shortcuts(&mut painel);
    assert!(inhibitor.is_active());

    // the window goes, its request left behind
    painel.toplevel.destroy();
    painel.xdg_surface.destroy();
    painel.surface.destroy();
    koema_comp.sync(&mut [&mut painel, &mut other]);

    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut other]);
    assert!(other.client.events.close_requested);
}

#[test]
fn another_app_cannot_have_the_shortcuts_keys() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    let inhibitor = koema_comp.inhibit_shortcuts(&mut app);
    assert!(!inhibitor.is_active());

    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut app]);
    assert!(app.client.events.close_requested);
    assert_eq!(app.client.events.keys, [ALT]);
}

#[test]
fn the_painel_cannot_ask_for_a_window_without_the_focus() {
    let mut koema_comp = Headless::new();
    let mut painel = koema_comp.open_painel(200, 100);
    let mut other = koema_comp.open_app(200, 100);
    let inhibitor = koema_comp.inhibit_shortcuts(&mut painel);
    assert!(!inhibitor.is_active());

    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.sync(&mut [&mut other]);
    assert!(other.client.events.close_requested);
}

#[test]
fn koema_comp_knows_the_painel_by_the_executable_beside_its_own() {
    let dir = Path::new(TMP).join("painel-beside");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let koema_comp = dir.join("koema-comp");
    let me = std::process::id() as i32;
    assert!(
        !koema_comp::shell::runs_painel(me, &koema_comp),
        "no Painel beside Koema Comp"
    );

    // this test's own executable, as the Painel beside Koema Comp
    let this = std::env::current_exe().unwrap();
    std::os::unix::fs::symlink(&this, dir.join("koema-painel")).unwrap();
    assert!(koema_comp::shell::runs_painel(me, &koema_comp));

    std::fs::remove_file(dir.join("koema-painel")).unwrap();
    std::os::unix::fs::symlink("/bin/sh", dir.join("koema-painel")).unwrap();
    assert!(
        !koema_comp::shell::runs_painel(me, &koema_comp),
        "another program"
    );
}
