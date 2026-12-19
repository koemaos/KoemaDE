//! "Configuração e Temas": the `[shortcuts]` of koema-comp.toml. A file goes in, the shortcuts in
//! force and the errors with their lines come out, for the run mode Koema Comp reads it in.

use std::path::PathBuf;

use koema_config::{
    Loaded,
    koema_comp::KoemaComp,
    load,
    shortcuts::{Action, Bound, Keys, Keysym, Modifier, matched_key},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("shortcuts-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Reads `text` as koema-comp.toml in the mode whose `Mod` is `modifier`.
fn read_in(modifier: Modifier, name: &str, text: &str) -> Loaded<KoemaComp> {
    let mut in_force = KoemaComp::default();
    in_force.shortcuts.modifier = modifier;
    read_over(&in_force, name, text)
}

fn read_over(in_force: &KoemaComp, name: &str, text: &str) -> Loaded<KoemaComp> {
    let dir = config_dir(name);
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    load(&dir, in_force)
}

fn keys(text: &str) -> Keys {
    Keys::parse(text).unwrap()
}

/// What the keys `text` do in the mode of `config`, as Koema Comp matches them.
fn bound_to(config: &KoemaComp, text: &str) -> Option<Bound> {
    let pressed = keys(text).resolved(config.shortcuts.modifier);
    config
        .shortcuts
        .bound()
        .find(|(keys, _)| *keys == pressed)
        .map(|(_, bound)| bound)
}

fn lines(loaded: &Loaded<KoemaComp>) -> Vec<Option<usize>> {
    loaded.errors.iter().map(|error| error.line).collect()
}

#[test]
fn with_nothing_in_the_file_the_shortcuts_are_todays_with_mod_read_as_alt_or_super() {
    let window = read_in(Modifier::Alt, "none-window", "").config;
    let real = read_in(Modifier::Super, "none-real", "").config;
    use Action::*;
    for (text, action) in [
        ("Alt+Return", OpenTerminal),
        ("Alt+F4", CloseWindow),
        ("Alt+Up", MaximizeWindow),
        ("Alt+Shift+M", UnminimizeWindow),
        ("Alt+Ctrl+Shift+Right", MoveWindowToNextWorkspace),
        // Ctrl+Alt+F4 would switch the host's TTY
        ("Alt+Ctrl+W", RemoveWorkspace),
        ("Alt+S", StartMenu),
        ("Alt+Shift+E", Quit),
    ] {
        assert_eq!(bound_to(&window, text), Some(Bound::Action(action)), "{text}");
    }
    for (text, action) in [
        ("Super+Return", OpenTerminal),
        ("Alt+F4", CloseWindow),
        ("Super+Up", MaximizeWindow),
        ("Super+Ctrl+F4", RemoveWorkspace),
        ("Super+Shift+E", Quit),
    ] {
        assert_eq!(bound_to(&real, text), Some(Bound::Action(action)), "{text}");
    }
    // the real session opens the Menu Iniciar with a tap of Super, on by default
    assert_eq!(bound_to(&real, "Super+S"), None);
    assert_eq!(bound_to(&real, "Alt+Up"), None);
    assert!(real.shortcuts.super_tap);
    // the new actions have no keys until the file gives them some
    for action in [
        OpenBrowser,
        SendWindowToNextWorkspace,
        SendWindowToPreviousWorkspace,
    ] {
        assert_eq!(window.shortcuts.keys(action), None);
        assert_eq!(real.shortcuts.keys(action), None);
    }
    assert_eq!(window, KoemaComp::default());

    // the Tiling's: Shift with a symbol key is the unshifted key, as Koema Comp matches it
    for (text, action) in [
        ("Alt+T", ToggleTiling),
        ("Alt+H", FocusLeft),
        ("Alt+Shift+L", MoveWindowRight),
        ("Alt+equal", GrowHorizontally),
        ("Alt+minus", ShrinkHorizontally),
        ("Alt+Shift+equal", GrowVertically),
        ("Alt+Shift+minus", ShrinkVertically),
        ("Alt+Ctrl+space", NextTilingLayout),
        ("Alt+Shift+space", PreviousTilingLayout),
        ("Alt+F", ToggleFloating),
        ("Alt+Shift+F", ToggleMonocle),
    ] {
        assert_eq!(bound_to(&window, text), Some(Bound::Action(action)), "{text}");
    }
    for (text, action) in [
        ("Super+T", ToggleTiling),
        ("Super+J", FocusDown),
        ("Super+K", FocusUp),
        ("Super+Shift+H", MoveWindowLeft),
        ("Super+Shift+minus", ShrinkVertically),
        ("Super+Shift+space", PreviousTilingLayout),
        ("Super+Shift+F", ToggleMonocle),
    ] {
        assert_eq!(bound_to(&real, text), Some(Bound::Action(action)), "{text}");
    }
}

/// A Tiling default the file does not write yields to the user's shortcut with its
/// keys, an action's or one of `[[shortcuts.custom]]`, and the file stays whole.
#[test]
fn a_tiling_default_yields_to_the_users_keys_and_the_error_says_which() {
    let loaded = read_in(
        Modifier::Super,
        "tiling-yields",
        "[shortcuts]\n\
         open_browser = \"Mod+H\"\n\
         maximize_window = \"Mod+Shift+Up\"\n\
         \n\
         [[shortcuts.custom]]\n\
         keys = \"Mod+T\"\n\
         command = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| (e.line, e.reason.as_str()))
            .collect::<Vec<_>>(),
        [
            (
                Some(5),
                "toggle_tiling: a combinação Mod+T é de custom no arquivo: fica sem atalho"
            ),
            (
                Some(2),
                "focus_left: a combinação Mod+H é de open_browser no arquivo: fica sem atalho"
            ),
        ]
    );
    let config = &loaded.config;
    assert_eq!(bound_to(config, "Super+T"), Some(Bound::Custom(0)));
    assert_eq!(
        bound_to(config, "Super+H"),
        Some(Bound::Action(Action::OpenBrowser))
    );
    assert_eq!(
        bound_to(config, "Super+Shift+Up"),
        Some(Bound::Action(Action::MaximizeWindow)),
        "the rest of the file is in force"
    );
    assert_eq!(config.shortcuts.keys(Action::ToggleTiling), None);
    assert_eq!(config.shortcuts.keys(Action::FocusLeft), None);
    assert_eq!(
        bound_to(config, "Super+J"),
        Some(Bound::Action(Action::FocusDown)),
        "the other Tiling defaults stay"
    );
}

/// The Pilha's actions have their defaults in both modes, and
/// yield to the user's keys as the other Tiling defaults do.
#[test]
fn the_pilhas_defaults_are_in_both_modes_and_yield_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "stack-window", "").config;
    let real = read_in(Modifier::Super, "stack-real", "").config;
    use Action::*;
    for (config, modifier) in [(&window, "Alt"), (&real, "Super")] {
        for (keys, action) in [
            ("Ctrl+H", StackLeft),
            ("Ctrl+J", StackDown),
            ("Ctrl+K", StackUp),
            ("Ctrl+L", StackRight),
            ("U", Unstack),
            ("Shift+U", UnstackAll),
            ("Ctrl+S", StackAll),
        ] {
            let text = format!("{modifier}+{keys}");
            assert_eq!(bound_to(config, &text), Some(Bound::Action(action)), "{text}");
        }
    }

    let loaded = read_in(
        Modifier::Super,
        "stack-yields",
        "[[shortcuts.custom]]\nkeys = \"Mod+U\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["unstack: a combinação Mod+U é de custom no arquivo: fica sem atalho"]
    );
    assert_eq!(bound_to(&loaded.config, "Super+U"), Some(Bound::Custom(0)));
    assert_eq!(
        bound_to(&loaded.config, "Super+Shift+U"),
        Some(Bound::Action(UnstackAll))
    );
}

/// Two shortcuts the file writes stay an error, a Tiling action's too, even at its
/// default; and an old action's default does not yield.
#[test]
fn a_tiling_action_the_file_writes_clashes_as_any_other() {
    let in_force = read_in(Modifier::Super, "tiling-clash-before", "").config;
    let loaded = read_over(
        &in_force,
        "tiling-clash",
        "[shortcuts]\ntoggle_tiling = \"Mod+T\"\nopen_browser = \"Mod+T\"\n",
    );
    assert_eq!(lines(&loaded), [Some(3), Some(2)]);
    assert_eq!(loaded.config, in_force);

    let loaded = read_over(
        &in_force,
        "tiling-clash-old",
        "[shortcuts]\nopen_browser = \"Mod+Return\"\n",
    );
    assert_eq!(lines(&loaded), [None, Some(2)]);
    assert_eq!(loaded.config, in_force);
}

/// The manual's table of shortcuts, made from the model.
fn readme_table() -> String {
    let mut table = String::from(
        "| Ação | Chave em `[shortcuts]` | Modo janela | Sessão real |\n| --- | --- | --- | --- |\n",
    );
    for &action in Action::ALL {
        let keys = |modifier| {
            action.default_keys(modifier).map_or("nenhum".into(), |keys| {
                keys.resolved(modifier).to_string().replace('+', " + ")
            })
        };
        // the columns say what the description's last words say
        let description = action.description().split(" Padrão:").next().unwrap();
        table.push_str(&format!(
            "| {description} | `{}` | {} | {} |\n",
            action.name(),
            keys(Modifier::Alt),
            keys(Modifier::Super)
        ));
    }
    table
}

#[test]
fn the_readmes_table_of_shortcuts_is_the_models() {
    const START: &str = "<!-- shortcuts: UPDATE_README=1 cargo test -p koema-config --test shortcuts -->\n";
    const END: &str = "<!-- end of shortcuts -->";
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/manual.md");
    let readme = std::fs::read_to_string(path).unwrap();
    let (before, rest) = readme.split_once(START).expect("the manual marks its table");
    let (table, after) = rest.split_once(END).expect("the manual marks its table's end");
    if std::env::var_os("UPDATE_README").is_some() {
        std::fs::write(path, format!("{before}{START}{}{END}{after}", readme_table())).unwrap();
        return;
    }
    assert_eq!(
        table,
        readme_table(),
        "the manual is out of date: run this test with UPDATE_README=1"
    );
}

#[test]
fn todays_shortcuts_never_clash_in_either_mode() {
    // in the window, Mod+F4 would be Alt+F4
    for modifier in [Modifier::Alt, Modifier::Super] {
        let loaded = read_in(modifier, "defaults", "");
        assert_eq!(loaded.errors, vec![], "{modifier:?}");
    }
}

#[test]
fn the_file_gives_an_action_other_keys_none_or_a_command_of_the_users() {
    let loaded = read_in(
        Modifier::Super,
        "changed",
        "[shortcuts]\n\
         maximize_window = \"Mod+Shift+Up\"\n\
         unminimize_window = \"\"\n\
         open_browser = \"mod + b\"\n\
         \n\
         [[shortcuts.custom]]\n\
         keys = \"Super+Ctrl+Return\"\n\
         command = [\"foot\", \"--server\"]\n",
    );
    // Mod+B, the taskbar's default since, yields to the file's open_browser
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["focus_taskbar: a combinação Mod+B é de open_browser no arquivo: fica sem atalho"]
    );
    let config = &loaded.config;
    assert_eq!(
        bound_to(config, "Super+Shift+Up"),
        Some(Bound::Action(Action::MaximizeWindow))
    );
    assert_eq!(bound_to(config, "Super+Up"), None, "the old keys are the apps'");
    assert_eq!(config.shortcuts.keys(Action::UnminimizeWindow), None);
    assert_eq!(bound_to(config, "Super+Shift+M"), None);
    assert_eq!(
        bound_to(config, "Super+B"),
        Some(Bound::Action(Action::OpenBrowser))
    );
    assert_eq!(bound_to(config, "Super+Ctrl+Return"), Some(Bound::Custom(0)));
    assert_eq!(config.shortcuts.custom[0].command, ["foot", "--server"]);
    // written back as the file writes them
    assert_eq!(
        config.shortcuts.keys(Action::OpenBrowser).unwrap().to_string(),
        "Mod+B"
    );
}

#[test]
fn two_shortcuts_with_the_same_keys_are_an_error_of_both_and_the_ones_in_force_stay() {
    let in_force = read_in(
        Modifier::Alt,
        "clash-before",
        "[shortcuts]\nopen_browser = \"Mod+B\"\n",
    )
    .config;
    let loaded = read_over(
        &in_force,
        "clash",
        "[shortcuts]\n\
         maximize_window = \"Mod+Ctrl+M\"\n\
         close_window = \"Mod+Q\"\n\
         new_workspace = \"Mod+Q\"\n",
    );
    assert_eq!(lines(&loaded), [Some(3), Some(4)]);
    assert_eq!(
        loaded.errors[0].reason,
        "close_window: a combinação Mod+Q também é de new_workspace"
    );
    assert_eq!(loaded.config, in_force, "even the key without a clash");

    // a user's shortcut clashes as an action does, on the line of its entry
    let loaded = read_over(
        &in_force,
        "clash-custom",
        "[shortcuts]\nquit = \"Mod+Shift+Q\"\n\n[[shortcuts.custom]]\nkeys = \"Alt+Shift+Q\"\ncommand = [\"x\"]\n",
    );
    assert_eq!(lines(&loaded), [Some(2), Some(4)]);
    assert_eq!(loaded.config, in_force);
}

#[test]
fn a_clash_is_checked_in_the_mode_in_use() {
    // Alt+F4 closes in both modes: Mod+F4 is it only where Mod is Alt
    let text = "[shortcuts]\nopen_browser = \"Mod+F4\"\nopen_terminal = \"Mod+S\"\n";
    let window = read_in(Modifier::Alt, "mode-window", text);
    // open_terminal and open_browser, then the two they took the keys of, which the file
    // leaves at their defaults
    assert_eq!(lines(&window), [Some(3), Some(2), None, None]);
    let real = read_in(Modifier::Super, "mode-real", text);
    assert_eq!(real.errors, vec![]);
    assert_eq!(
        bound_to(&real.config, "Super+F4"),
        Some(Bound::Action(Action::OpenBrowser))
    );
}

#[test]
fn quit_cannot_be_left_without_keys_but_may_have_others() {
    let loaded = read_in(Modifier::Alt, "quit", "[shortcuts]\nquit = \"\"\n");
    assert_eq!(lines(&loaded), [Some(2)]);
    assert_eq!(
        loaded.errors[0].reason,
        "quit: encerrar a sessão não pode ficar sem atalho"
    );
    assert_eq!(
        bound_to(&loaded.config, "Alt+Shift+E"),
        Some(Bound::Action(Action::Quit))
    );

    let loaded = read_in(
        Modifier::Alt,
        "quit-other",
        "[shortcuts]\nquit = \"Ctrl+Alt+Q\"\n",
    );
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(bound_to(&loaded.config, "Alt+Shift+E"), None);
    assert_eq!(
        bound_to(&loaded.config, "Alt+Ctrl+Q"),
        Some(Bound::Action(Action::Quit))
    );
}

#[test]
fn keys_that_do_not_read_are_an_error_of_their_key_only() {
    let loaded = read_in(
        Modifier::Alt,
        "unreadable",
        "[shortcuts]\n\
         maximize_window = \"Mod+Shift+Up\"\n\
         close_window = \"Hyper+F4\"\n\
         restore_window = \"Mod+NoSuchKey\"\n\
         open_terminal = \"Mod+\"\n\
         quit = 5\n\
         [[shortcuts.custom]]\n\
         keys = \"Mod+B\"\n\
         [[shortcuts.custom]]\n\
         keys = \"Mod+C\"\n\
         command = [\"c\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| (e.line, e.reason.as_str()))
            .collect::<Vec<_>>(),
        [
            (Some(3), "close_window: modificador desconhecido: Hyper"),
            (Some(4), "restore_window: tecla desconhecida: NoSuchKey"),
            (
                Some(5),
                "open_terminal: falta a tecla depois dos modificadores, como em \"Mod+Shift+E\""
            ),
            (
                Some(6),
                "quit: precisa ser uma combinação como \"Mod+Shift+E\", ou \"\" para nenhuma"
            ),
            (
                Some(7),
                "custom: command: precisa ser o programa e os argumentos dele, como [\"firefox\", \"--new-window\"]"
            ),
        ]
    );
    let config = &loaded.config;
    assert_eq!(
        bound_to(config, "Alt+Shift+Up"),
        Some(Bound::Action(Action::MaximizeWindow))
    );
    assert_eq!(
        bound_to(config, "Alt+F4"),
        Some(Bound::Action(Action::CloseWindow))
    );
    assert_eq!(config.shortcuts.custom, [], "the user's keep the ones in force");
}

#[test]
fn the_terminal_the_browser_and_the_tap_of_super_come_from_the_file() {
    let loaded = read_in(
        Modifier::Super,
        "programs",
        "[shortcuts]\n\
         terminal = \"org.kde.konsole.desktop\"\n\
         browser = \"firefox.desktop\"\n\
         super_tap = false\n",
    );
    assert_eq!(loaded.errors, vec![]);
    let shortcuts = &loaded.config.shortcuts;
    assert_eq!(
        (
            shortcuts.terminal.as_str(),
            shortcuts.browser.as_str(),
            shortcuts.super_tap
        ),
        ("org.kde.konsole.desktop", "firefox.desktop", false)
    );

    let loaded = read_in(
        Modifier::Super,
        "programs-invalid",
        "[shortcuts]\nterminal = \"konsole\"\nbrowser = \"/usr/bin/firefox.desktop\"\n",
    );
    assert_eq!(lines(&loaded), [Some(2), Some(3)]);
    assert_eq!(
        loaded.config,
        read_in(Modifier::Super, "programs-none", "").config
    );
}

// The shortcut recorder: a key pressed in the Painel de Configurações, as the file writes it.

/// The first keysym of the key `keycode` (xkb's, evdev's plus 8) in each layout of `layouts`.
fn unshifted(layouts: &str, keycode: u32) -> Vec<Keysym> {
    use xkbcommon::xkb;
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(&context, "evdev", "", layouts, "", None, 0).unwrap();
    (0..keymap.num_layouts())
        .map(|layout| {
            let syms = keymap.key_get_syms_by_level(keycode.into(), layout, 0);
            syms.first().copied().unwrap_or(Keysym::NoSymbol)
        })
        .collect()
}

const KEY_1: u32 = 2 + 8;
const KEY_2: u32 = 3 + 8;
const KEY_A: u32 = 30 + 8;

fn plain(key: Keysym) -> Keys {
    Keys {
        main: false,
        logo: false,
        alt: false,
        ctrl: false,
        shift: false,
        key,
    }
}

#[test]
fn the_recorder_writes_the_key_koema_comp_matches_in_any_layout() {
    for (layouts, keycode, active, written) in [
        ("us", KEY_1, 0, "1"),
        // AZERTY: the key 1 is & unshifted, which Koema Comp compares
        ("fr", KEY_1, 0, "ampersand"),
        ("fr", KEY_2, 0, "eacute"),
        // a key not Latin in the layout in use is its Latin key in another layout
        ("us,ru", KEY_A, 1, "A"),
        ("us,ru", KEY_A, 0, "A"),
        ("ru,us", KEY_A, 0, "A"),
        // with no Latin layout, the layout's own
        ("ru", KEY_A, 0, "Cyrillic_ef"),
    ] {
        let key = matched_key(&unshifted(layouts, keycode), active);
        let keys = plain(key);
        assert_eq!(keys.to_string(), written, "{layouts} {keycode}");
        assert_eq!(Keys::parse(written), Ok(keys), "{written} reads back");
    }
}

#[test]
fn the_recorder_writes_the_modes_own_key_as_mod() {
    let pressed = |alt, logo, shift| Keys {
        alt,
        logo,
        shift,
        ..plain(Keysym::_1)
    };
    let written = |keys: Keys, modifier| keys.written(modifier).map(|keys| keys.to_string());
    assert_eq!(
        written(pressed(false, false, true), Modifier::Alt),
        Some("Shift+1".into())
    );
    assert_eq!(
        written(pressed(true, false, true), Modifier::Alt),
        Some("Mod+Shift+1".into())
    );
    assert_eq!(
        written(pressed(false, true, false), Modifier::Alt),
        Some("Super+1".into())
    );
    assert_eq!(
        written(pressed(false, true, false), Modifier::Super),
        Some("Mod+1".into())
    );
    assert_eq!(
        written(pressed(true, true, false), Modifier::Super),
        Some("Mod+Alt+1".into())
    );
    // a modifier alone is no combination yet
    let shift = Keys {
        shift: true,
        ..plain(Keysym::Shift_L)
    };
    assert_eq!(shift.written(Modifier::Alt), None);
}

#[test]
fn the_recorder_takes_a_key_alone_only_if_no_app_types_or_moves_with_it() {
    for key in [Keysym::a, Keysym::Return, Keysym::space, Keysym::Up, Keysym::Tab] {
        assert_eq!(plain(key).written(Modifier::Super), None, "{key:?}");
        let ctrl = Keys {
            ctrl: true,
            ..plain(key)
        };
        assert!(ctrl.written(Modifier::Super).is_some(), "Ctrl+{key:?}");
    }
    for key in [Keysym::F5, Keysym::XF86_AudioPlay, Keysym::Print] {
        assert_eq!(plain(key).written(Modifier::Super), Some(plain(key)), "{key:?}");
    }
}

/// The actions that go round, reorder and stack new windows in a Pilha have
/// their defaults in both modes, and yield to the user's keys as the other Tiling
/// defaults do.
#[test]
fn going_round_the_pilha_has_its_defaults_in_both_modes_and_yields_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "stack-round-window", "").config;
    let real = read_in(Modifier::Super, "stack-round-real", "").config;
    use Action::*;
    for (config, modifier) in [(&window, "Alt"), (&real, "Super")] {
        for (keys, action) in [
            ("bracketright", StackNext),
            ("bracketleft", StackPrevious),
            ("Shift+bracketright", StackMoveNext),
            ("Shift+bracketleft", StackMovePrevious),
            ("Ctrl+A", ToggleStackNewWindows),
        ] {
            let text = format!("{modifier}+{keys}");
            assert_eq!(bound_to(config, &text), Some(Bound::Action(action)), "{text}");
        }
    }

    let loaded = read_in(
        Modifier::Super,
        "stack-round-yields",
        "[[shortcuts.custom]]\nkeys = \"Mod+bracketright\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["stack_next: a combinação Mod+bracketright é de custom no arquivo: fica sem atalho"]
    );
    assert_eq!(
        bound_to(&loaded.config, "Super+bracketright"),
        Some(Bound::Custom(0))
    );
    assert_eq!(
        bound_to(&loaded.config, "Super+bracketleft"),
        Some(Bound::Action(StackPrevious))
    );
}

/// The taskbar's keyboard has Mod+B in both modes, and a file from before
/// it that already uses those keys keeps them.
#[test]
fn focus_taskbar_has_its_default_and_yields_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "focus-taskbar-window", "").config;
    let real = read_in(Modifier::Super, "focus-taskbar-real", "").config;
    assert_eq!(
        bound_to(&window, "Alt+B"),
        Some(Bound::Action(Action::FocusTaskbar))
    );
    assert_eq!(
        bound_to(&real, "Super+B"),
        Some(Bound::Action(Action::FocusTaskbar))
    );

    let loaded = read_in(
        Modifier::Super,
        "focus-taskbar-yields",
        "[[shortcuts.custom]]\nkeys = \"Mod+B\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["focus_taskbar: a combinação Mod+B é de custom no arquivo: fica sem atalho"]
    );
    assert_eq!(bound_to(&loaded.config, "Super+B"), Some(Bound::Custom(0)));
}

/// The Ilha's keyboard has Mod+Shift+B in both modes, free of every other default, and a file
/// from before it that already uses those keys keeps them.
#[test]
fn focus_island_has_its_default_and_yields_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "focus-island-window", "").config;
    let real = read_in(Modifier::Super, "focus-island-real", "").config;
    assert_eq!(
        bound_to(&window, "Alt+Shift+B"),
        Some(Bound::Action(Action::FocusIsland))
    );
    assert_eq!(
        bound_to(&real, "Super+Shift+B"),
        Some(Bound::Action(Action::FocusIsland))
    );
    // the taskbar's own is still there, and the two are not one
    assert_eq!(
        bound_to(&real, "Super+B"),
        Some(Bound::Action(Action::FocusTaskbar))
    );

    let loaded = read_in(
        Modifier::Super,
        "focus-island-yields",
        "[[shortcuts.custom]]\nkeys = \"Mod+Shift+B\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["focus_island: a combinação Mod+Shift+B é de custom no arquivo: fica sem atalho"]
    );
    assert_eq!(bound_to(&loaded.config, "Super+Shift+B"), Some(Bound::Custom(0)));
}

/// Show-desktop has Mod+D in both modes, and a file from before it that
/// already uses those keys keeps them.
#[test]
fn show_desktop_has_its_default_and_yields_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "show-desktop-window", "").config;
    let real = read_in(Modifier::Super, "show-desktop-real", "").config;
    assert_eq!(
        bound_to(&window, "Alt+D"),
        Some(Bound::Action(Action::ShowDesktop))
    );
    assert_eq!(
        bound_to(&real, "Super+D"),
        Some(Bound::Action(Action::ShowDesktop))
    );

    let loaded = read_in(
        Modifier::Super,
        "show-desktop-yields",
        "[[shortcuts.custom]]\nkeys = \"Mod+D\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["show_desktop: a combinação Mod+D é de custom no arquivo: fica sem atalho"]
    );
    assert_eq!(bound_to(&loaded.config, "Super+D"), Some(Bound::Custom(0)));
}

/// The list of shortcuts opens by Mod+Shift+A in both modes, and a file
/// that already uses those keys keeps them.
#[test]
fn show_shortcuts_has_its_default_and_yields_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "show-shortcuts-window", "").config;
    let real = read_in(Modifier::Super, "show-shortcuts-real", "").config;
    assert_eq!(
        bound_to(&window, "Alt+Shift+A"),
        Some(Bound::Action(Action::ShowShortcuts))
    );
    assert_eq!(
        bound_to(&real, "Super+Shift+A"),
        Some(Bound::Action(Action::ShowShortcuts))
    );

    let loaded = read_in(
        Modifier::Super,
        "show-shortcuts-yields",
        "[[shortcuts.custom]]\nkeys = \"Mod+Shift+A\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["show_shortcuts: a combinação Mod+Shift+A é de custom no arquivo: fica sem atalho"]
    );
}

/// Keeping a window on top is Mod+P in both modes, and a file that already uses those keys
/// keeps them.
#[test]
fn keeping_on_top_has_its_default_and_yields_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "kept-on-top-window", "").config;
    let real = read_in(Modifier::Super, "kept-on-top-real", "").config;
    assert_eq!(bound_to(&window, "Alt+P"), Some(Bound::Action(Action::ToggleKeptOnTop)));
    assert_eq!(bound_to(&real, "Super+P"), Some(Bound::Action(Action::ToggleKeptOnTop)));

    let loaded = read_in(
        Modifier::Super,
        "kept-on-top-yields",
        "[[shortcuts.custom]]\nkeys = \"Mod+P\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded.errors.iter().map(|e| e.reason.as_str()).collect::<Vec<_>>(),
        ["toggle_kept_on_top: a combinação Mod+P é de custom no arquivo: fica sem atalho"]
    );
}

#[test]
fn the_lock_has_its_default_only_in_the_real_session_and_yields_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "lock-window", "").config;
    let real = read_in(Modifier::Super, "lock-real", "").config;
    assert_eq!(bound_to(&real, "Super+Escape"), Some(Bound::Action(Action::Lock)));
    assert_eq!(bound_to(&window, "Alt+Escape"), None);

    // a file from before the lock that already uses its keys keeps them
    let loaded = read_in(
        Modifier::Super,
        "lock-yields",
        "[[shortcuts.custom]]\nkeys = \"Mod+Escape\"\ncommand = [\"foot\"]\n",
    );
    let reasons: Vec<_> = loaded.errors.iter().map(|e| e.reason.as_str()).collect();
    assert_eq!(
        reasons,
        ["lock: a combinação Mod+Escape é de custom no arquivo: fica sem atalho"]
    );
    assert_eq!(bound_to(&loaded.config, "Super+Escape"), Some(Bound::Custom(0)));
}

/// The volume, microphone, brightness and media keys are a shortcut alone by default,
/// in both modes, and a file from before them that already uses one keeps it.
#[test]
fn the_media_keys_have_their_defaults_and_yield_to_the_users_keys() {
    let all = [
        ("XF86AudioRaiseVolume", Action::VolumeUp),
        ("XF86AudioLowerVolume", Action::VolumeDown),
        ("XF86AudioMute", Action::VolumeMute),
        ("XF86AudioMicMute", Action::MicrophoneMute),
        ("XF86MonBrightnessUp", Action::BrightnessUp),
        ("XF86MonBrightnessDown", Action::BrightnessDown),
        ("XF86AudioPlay", Action::MediaPlayPause),
        ("XF86AudioNext", Action::MediaNext),
        ("XF86AudioPrev", Action::MediaPrevious),
        ("XF86AudioStop", Action::MediaStop),
    ];
    for modifier in [Modifier::Alt, Modifier::Super] {
        let loaded = read_in(modifier, "media-keys", "");
        assert_eq!(loaded.errors, vec![], "{modifier:?}");
        for (keys, action) in all {
            assert_eq!(
                bound_to(&loaded.config, keys),
                Some(Bound::Action(action)),
                "{keys} in {modifier:?}"
            );
            assert!(action.is_media_key());
        }
    }

    let loaded = read_in(
        Modifier::Super,
        "media-keys-yield",
        "[[shortcuts.custom]]\nkeys = \"XF86AudioMute\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["volume_mute: a combinação XF86AudioMute é de custom no arquivo: fica sem atalho"]
    );
    assert_eq!(bound_to(&loaded.config, "XF86AudioMute"), Some(Bound::Custom(0)));
}

/// Print, Shift+Print and Alt+Print are the screenshots by default, in both modes, and a
/// file from before them that already uses one of the keys keeps it.
#[test]
fn the_screenshots_have_print_by_default_and_yield_to_the_users_keys() {
    let all = [
        ("Print", Action::Screenshot),
        ("Shift+Print", Action::ScreenshotArea),
        ("Alt+Print", Action::ScreenshotWindow),
        ("Ctrl+Print", Action::RecordScreen),
        ("Ctrl+Shift+Print", Action::RecordArea),
    ];
    for modifier in [Modifier::Alt, Modifier::Super] {
        let loaded = read_in(modifier, "screenshots", "");
        assert_eq!(loaded.errors, vec![], "{modifier:?}");
        for (keys, action) in all {
            assert_eq!(
                bound_to(&loaded.config, keys),
                Some(Bound::Action(action)),
                "{keys} in {modifier:?}"
            );
        }
    }
    let loaded = read_in(
        Modifier::Super,
        "screenshots-yield",
        "[[shortcuts.custom]]\nkeys = \"Print\"\ncommand = [\"flameshot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["screenshot: a combinação Print é de custom no arquivo: fica sem atalho"]
    );
    assert_eq!(bound_to(&loaded.config, "Print"), Some(Bound::Custom(0)));
}

/// The window switcher is Alt+Tab in the real session, where `Mod` is Super,
/// and Mod+Ctrl+Tab in the window mode, where the host keeps Alt+Tab; the user's keys win.
#[test]
fn switch_windows_is_literally_alt_tab_in_the_session_and_yields_to_the_users_keys() {
    let window = read_in(Modifier::Alt, "switch-windows-window", "").config;
    let real = read_in(Modifier::Super, "switch-windows-real", "").config;
    assert_eq!(
        bound_to(&real, "Alt+Tab"),
        Some(Bound::Action(Action::SwitchWindows))
    );
    assert_eq!(
        bound_to(&window, "Alt+Ctrl+Tab"),
        Some(Bound::Action(Action::SwitchWindows))
    );
    assert_eq!(bound_to(&window, "Alt+Tab"), None);

    let own = read_in(
        Modifier::Super,
        "switch-windows-own",
        "[shortcuts]\nswitch_windows = \"Super+Tab\"\n",
    );
    assert_eq!(
        bound_to(&own.config, "Super+Tab"),
        Some(Bound::Action(Action::SwitchWindows))
    );
    assert_eq!(bound_to(&own.config, "Alt+Tab"), None);

    let loaded = read_in(
        Modifier::Super,
        "switch-windows-yields",
        "[[shortcuts.custom]]\nkeys = \"Alt+Tab\"\ncommand = [\"foot\"]\n",
    );
    assert_eq!(
        loaded
            .errors
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>(),
        ["switch_windows: a combinação Alt+Tab é de custom no arquivo: fica sem atalho"]
    );
}
