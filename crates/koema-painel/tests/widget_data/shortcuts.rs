//! The Atalhos page: `[shortcuts]` of `koema-comp.toml` and the run mode go in, its cards, the
//! recorder's outcome and the mode Koema Comp tells come out.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    path::Path,
};

use koema_config::shortcuts::{Action, Keys, Modifier};
use koema_painel::{
    App, Control, Page, Setting, search,
    shortcuts::{self, Change, Programs, Recorded, Target},
};

use super::config_dir;

fn page(name: &str, text: &str, session: Option<Modifier>, programs: &Programs) -> Page {
    let dir = config_dir(name);
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    shortcuts::page_for(&dir, session, programs)
}

fn none() -> Programs {
    Programs { terminals: vec![] }
}

fn card<'a>(page: &'a Page, name: &str) -> &'a Setting {
    let path = ["shortcuts", name];
    page.settings.iter().find(|s| s.path == path).unwrap()
}

/// The keys an action's card shows.
fn shown<'a>(page: &'a Page, action: &str) -> &'a str {
    match &card(page, action).control {
        Control::Keys { shown, .. } => shown,
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_action_is_listed_once_by_group_with_its_name_and_keys() {
    let page = page("shortcuts-groups", "", Some(Modifier::Alt), &none());
    assert_eq!((page.id, page.name.as_str()), ("shortcuts", "Atalhos"));
    for action in Action::ALL {
        let path = ["shortcuts", action.name()];
        assert_eq!(
            page.settings.iter().filter(|s| s.path == path).count(),
            1,
            "{action:?}"
        );
    }
    let sections: Vec<&str> = page
        .settings
        .iter()
        .filter_map(|s| s.section.as_deref())
        .collect();
    assert_eq!(
        sections,
        [
            "Aplicativos",
            "Janelas",
            "Áreas de Trabalho",
            "Tiling",
            "Foco e posição no Tiling",
            "Tamanho no Tiling",
            "Pilhas",
            "Som, brilho e mídia",
            "Captura de tela",
            "Teclado e sessão",
            "Atalhos que rodam um comando",
            "Voltar ao padrão"
        ]
    );
    let close = card(&page, "close_window");
    assert_eq!(close.name, "Fechar a janela");
    assert_eq!(close.description, "Fecha a janela ativa.");
    let windows = page
        .settings
        .iter()
        .position(|s| s.section.as_deref() == Some("Janelas"));
    assert_eq!(
        page.settings[windows.unwrap()].path,
        ["shortcuts", "close_window"],
        "each group starts at its first card"
    );
}

/// The volume, brightness and media keys are in a group of their own, each with the
/// key of the keyboard as its default, and one is changed as any other.
#[test]
fn the_sound_brightness_and_media_group_lists_the_keys_and_changes_them() {
    let page = page("shortcuts-media", "", Some(Modifier::Super), &none());
    let group = (page.settings.iter())
        .position(|s| s.section.as_deref() == Some("Som, brilho e mídia"))
        .unwrap();
    assert_eq!(page.settings[group].path, ["shortcuts", "volume_up"]);
    assert_eq!(card(&page, "volume_up").name, "Aumentar o volume");
    assert_eq!(shown(&page, "volume_up"), "XF86AudioRaiseVolume");
    assert_eq!(shown(&page, "microphone_mute"), "XF86AudioMicMute");
    assert_eq!(shown(&page, "brightness_down"), "XF86MonBrightnessDown");
    assert_eq!(shown(&page, "media_play_pause"), "XF86AudioPlay");

    let shortcuts = in_force("media", "", Modifier::Super);
    let target = Target::Action(Action::VolumeUp);
    let Recorded::Write(changes) = shortcuts::record(&shortcuts, &target, keys("Mod+Shift+Up")) else {
        panic!()
    };
    assert_eq!(written(&changes), ["volume_up = \"Mod+Shift+Up\""]);
}

/// The three screenshots are in a group of their own with Print as their default, and
/// one is changed as any other.
#[test]
fn the_screenshot_group_lists_the_three_and_changes_them() {
    for modifier in [Modifier::Alt, Modifier::Super] {
        let page = page("shortcuts-screenshots", "", Some(modifier), &none());
        let group = (page.settings.iter())
            .position(|s| s.section.as_deref() == Some("Captura de tela"))
            .unwrap();
        assert_eq!(page.settings[group].path, ["shortcuts", "screenshot"]);
        assert_eq!(card(&page, "screenshot").name, "Abrir a barra de captura");
        assert_eq!(shown(&page, "screenshot"), "Print");
        assert_eq!(shown(&page, "screenshot_area"), "Shift+Print");
        assert_eq!(shown(&page, "screenshot_window"), "Alt+Print");
    }
    let shortcuts = in_force("screenshots", "", Modifier::Super);
    let target = Target::Action(Action::ScreenshotArea);
    let Recorded::Write(changes) = shortcuts::record(&shortcuts, &target, keys("Mod+Shift+S")) else {
        panic!()
    };
    assert_eq!(written(&changes), ["screenshot_area = \"Mod+Shift+S\""]);
}

/// The Tiling's actions in a group of their own, each with its keys, and recorded as
/// any other; one whose default yields to a shortcut of the file shows none, and why.
#[test]
fn the_tiling_group_lists_its_actions_and_says_why_one_has_no_keys() {
    let text = "[[shortcuts.custom]]\nkeys = \"Mod+T\"\ncommand = [\"foot\"]\n";
    let page = page("shortcuts-tiling", text, Some(Modifier::Super), &none());
    let tiling = (page.settings.iter())
        .position(|s| s.section.as_deref() == Some("Tiling"))
        .unwrap();
    assert_eq!(page.settings[tiling].path, ["shortcuts", "toggle_tiling"]);
    let monocle = card(&page, "toggle_monocle");
    assert_eq!(monocle.name, "Monóculo");
    assert_eq!(shown(&page, "toggle_monocle"), "Super+Shift+F");
    assert_eq!(shown(&page, "grow_vertically"), "Super+Shift+equal");
    assert_eq!(shown(&page, "toggle_tiling"), "Nenhum");
    let error = card(&page, "toggle_tiling").error.as_deref().unwrap_or_default();
    assert!(error.contains("Mod+T") && error.contains("custom"), "{error}");

    let shortcuts = in_force("tiling", text, Modifier::Super);
    let floating = Target::Action(Action::ToggleFloating);
    let Recorded::Write(changes) = shortcuts::record(&shortcuts, &floating, keys("Mod+Shift+G")) else {
        panic!()
    };
    assert_eq!(written(&changes), ["toggle_floating = \"Mod+Shift+G\""]);
}

/// The Pilha's actions are in the Pilhas group, each with its name and keys.
#[test]
fn the_tiling_group_lists_the_pilhas_actions() {
    let page = page("shortcuts-stacks", "", Some(Modifier::Super), &none());
    let tiling = (page.settings.iter())
        .position(|s| s.section.as_deref() == Some("Pilhas"))
        .unwrap();
    let next = tiling
        + 1
        + page.settings[tiling + 1..]
            .iter()
            .position(|s| s.section.is_some())
            .unwrap();
    for (action, name, keys) in [
        ("stack_left", "Empilhar com a da esquerda", "Super+Ctrl+H"),
        ("stack_down", "Empilhar com a de baixo", "Super+Ctrl+J"),
        ("stack_up", "Empilhar com a de cima", "Super+Ctrl+K"),
        ("stack_right", "Empilhar com a da direita", "Super+Ctrl+L"),
        ("unstack", "Desempilhar", "Super+U"),
        ("unstack_all", "Desfazer todas as pilhas", "Super+Shift+U"),
        ("stack_all", "Empilhar todas", "Super+Ctrl+S"),
    ] {
        let at = (page.settings.iter()).position(|s| s.path == ["shortcuts", action]);
        assert!(
            at.is_some_and(|at| (tiling..next).contains(&at)),
            "{action} in Tiling"
        );
        assert_eq!(card(&page, action).name, name);
        assert_eq!(shown(&page, action), keys);
    }
}

#[test]
fn in_the_window_mode_the_page_shows_alt_where_the_real_session_has_super() {
    let text = "[shortcuts]\nopen_browser = \"Mod+B\"\nunminimize_window = \"\"\n";
    let window = page("shortcuts-window", text, Some(Modifier::Alt), &none());
    let real = page("shortcuts-real", text, Some(Modifier::Super), &none());
    let outside = page("shortcuts-outside", text, None, &none());
    for (action, in_window, in_real, outside_koema_comp) in [
        ("maximize_window", "Alt+Up", "Super+Up", "Mod+Up"),
        ("close_window", "Alt+F4", "Alt+F4", "Alt+F4"),
        ("quit", "Alt+Shift+E", "Super+Shift+E", "Mod+Shift+E"),
        ("open_browser", "Alt+B", "Super+B", "Mod+B"),
        ("unminimize_window", "Nenhum", "Nenhum", "Nenhum"),
        // the defaults that differ by mode; outside Koema Comp, the real session's
        ("remove_workspace", "Alt+Ctrl+W", "Super+Ctrl+F4", "Mod+Ctrl+F4"),
        ("start_menu", "Alt+S", "Nenhum", "Nenhum"),
    ] {
        assert_eq!(shown(&window, action), in_window, "{action}");
        assert_eq!(shown(&real, action), in_real, "{action}");
        assert_eq!(shown(&outside, action), outside_koema_comp, "{action}");
    }
    // the line that explains it, on the page's first card
    let line = |page: &Page| page.settings.last().unwrap().description.clone();
    assert!(line(&window).contains("Alt"), "{}", line(&window));
    assert!(line(&window).contains("Super"), "{}", line(&window));
    assert!(
        line(&outside).starts_with("Fora do Koema Comp"),
        "{}",
        line(&outside)
    );
}

#[test]
fn quit_cannot_be_removed_and_the_others_can() {
    let page = page("shortcuts-removable", "", Some(Modifier::Super), &none());
    let removable = |action: &str| match card(&page, action).control {
        Control::Keys { removable, .. } => removable,
        _ => unreachable!(),
    };
    assert!(!removable("quit"));
    assert!(removable("close_window"));
}

#[test]
fn putting_every_shortcut_back_is_offered_while_the_file_changes_one_even_in_a_clash() {
    let reset = |name: &str, text: &str| match page(name, text, Some(Modifier::Alt), &none())
        .settings
        .last()
        .unwrap()
        .control
    {
        Control::ResetShortcuts { changed, .. } => changed,
        ref other => panic!("{other:?}"),
    };
    assert!(!reset("shortcuts-reset-none", "[shortcuts]\nsuper_tap = false\n"));
    assert!(reset("shortcuts-reset-one", "[shortcuts]\nquit = \"Mod+Q\"\n"));
    let clash = "[shortcuts]\nclose_window = \"Mod+Up\"\n";
    assert!(reset("shortcuts-reset-clash", clash));
}

#[test]
fn the_tap_of_super_is_dimmed_in_the_window_mode() {
    let window = page("shortcuts-tap-window", "", Some(Modifier::Alt), &none());
    let tap = card(&window, "super_tap");
    assert_eq!(tap.control, Control::Switch);
    assert!(tap.dimmed.as_ref().unwrap().why.contains("sessão real"));
    // review, item 16: to what opens the Menu Iniciar in the window mode
    assert_eq!(
        tap.dimmed.as_ref().unwrap().leads_to,
        Some(koema_painel::Lead::Setting {
            page: shortcuts::ID,
            path: &["shortcuts", "start_menu"],
        })
    );
    let real = page("shortcuts-tap-real", "", Some(Modifier::Super), &none());
    assert_eq!(card(&real, "super_tap").dimmed, None);
}

fn app(id: &str, name: &str) -> App {
    App {
        id: id.into(),
        name: name.into(),
        icon: None,
    }
}

#[test]
fn the_terminal_is_chosen_among_the_installed() {
    let programs = Programs {
        // review, item 19: offered by name, whatever the order they were found in
        terminals: vec![
            app("org.kde.konsole.desktop", "Konsole"),
            app("org.gnome.Ptyxis.desktop", "Ptyxis"),
            app("kitty.desktop", "kitty"),
        ],
    };
    let text = "[shortcuts]\nterminal = \"foot.desktop\"\n";
    let page = page("shortcuts-programs", text, Some(Modifier::Super), &programs);
    let choices = |name: &str| match &card(&page, name).control {
        Control::Program(apps) => apps
            .iter()
            .map(|app| (app.id.clone(), app.name.clone()))
            .collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    let pair = |id: &str, name: &str| (id.to_owned(), name.to_owned());
    assert_eq!(
        choices("terminal"),
        [
            pair("", "Padrão: $TERMINAL, foot ou outro"),
            pair("kitty.desktop", "kitty"),
            pair("org.kde.konsole.desktop", "Konsole"),
            pair("org.gnome.Ptyxis.desktop", "Ptyxis"),
            // the file's, not installed, still shown
            pair("foot.desktop", "foot.desktop"),
        ]
    );
    assert_eq!(card(&page, "terminal").value.as_str(), Some("foot.desktop"));
}

#[test]
fn the_users_shortcuts_show_their_keys_and_command() {
    let text = "[[shortcuts.custom]]\nkeys = \"Mod+Ctrl+Return\"\n\
                command = [\"foot\", \"--title\", \"meu terminal\"]\n";
    let page = page("shortcuts-custom", text, Some(Modifier::Alt), &none());
    let custom = card(&page, "custom");
    // review, item 15: its reset takes them all out, once the Painel asked
    assert!(custom.written);
    assert_eq!(
        custom.control,
        Control::Commands {
            rows: vec![("Alt+Ctrl+Return".into(), "foot --title 'meu terminal'".into())],
            mode: Modifier::Alt,
        }
    );
}

#[test]
fn a_search_finds_a_shortcut_by_its_name_or_what_it_does() {
    let pages = [page("shortcuts-search", "", Some(Modifier::Alt), &none())];
    let found = |text: &str| -> Vec<String> {
        search(&pages, text)
            .into_iter()
            .map(|(p, s)| pages[p].settings[s].name.clone())
            .collect()
    };
    assert_eq!(found("maximizar"), ["Maximizar a janela"]);
    assert_eq!(
        found("ultima minimizada"),
        ["Trazer de volta a janela minimizada"]
    );
}

#[test]
fn a_command_is_typed_as_a_shell_would_split_it() {
    let argv = shortcuts::parse_command("foot --title 'meu terminal'").unwrap();
    assert_eq!(argv, ["foot", "--title", "meu terminal"]);
    assert_eq!(shortcuts::command_text(&argv), "foot --title 'meu terminal'");
    assert!(shortcuts::parse_command("").is_err());
    assert!(shortcuts::parse_command("foot 'sem fim").is_err());
}

fn keys(text: &str) -> Keys {
    Keys::parse(text).unwrap()
}

fn in_force(name: &str, text: &str, modifier: Modifier) -> koema_config::shortcuts::Shortcuts {
    let dir = config_dir(&format!("shortcuts-record-{name}"));
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    shortcuts::in_force(&dir, Some(modifier))
}

/// Each change as `key = value`, or `key: padrão` for one taken out.
fn written(changes: &[Change]) -> Vec<String> {
    changes
        .iter()
        .map(|([_, key], item)| match item {
            Some(item) => format!("{key} = {}", item.to_string().trim()),
            None => format!("{key}: padrão"),
        })
        .collect()
}

#[test]
fn a_recorded_combination_is_written_or_back_to_the_default() {
    let shortcuts = in_force("written", "", Modifier::Alt);
    let close = Target::Action(Action::CloseWindow);
    let Recorded::Write(changes) = shortcuts::record(&shortcuts, &close, keys("Mod+Shift+Q")) else {
        panic!()
    };
    assert_eq!(written(&changes), ["close_window = \"Mod+Shift+Q\""]);
    // Alt is Mod in the window mode: Alt+F4 is close's default, which takes the key out
    let Recorded::Write(changes) = shortcuts::record(&shortcuts, &close, keys("Mod+F4")) else {
        panic!()
    };
    assert_eq!(written(&changes), ["close_window: padrão"]);
}

#[test]
fn a_combination_of_another_action_asks_to_take_it_from_there() {
    let shortcuts = in_force("clash", "", Modifier::Alt);
    let close = Target::Action(Action::CloseWindow);
    let Recorded::Clash { other, replace } = shortcuts::record(&shortcuts, &close, keys("Mod+Up")) else {
        panic!()
    };
    assert_eq!(other, "Maximizar a janela");
    assert_eq!(
        written(&replace.unwrap()),
        ["maximize_window = \"\"", "close_window = \"Mod+Up\""],
        "first freed, then taken"
    );
    // in the real session Alt+Up is nobody's
    let real = in_force("clash-real", "", Modifier::Super);
    assert!(matches!(
        shortcuts::record(&real, &close, keys("Alt+Up")),
        Recorded::Write(_)
    ));
}

#[test]
fn quit_and_a_users_shortcut_never_lose_their_combination_to_another() {
    let text = "[[shortcuts.custom]]\nkeys = \"Mod+B\"\ncommand = [\"firefox\"]\n";
    let shortcuts = in_force("never", text, Modifier::Super);
    let close = Target::Action(Action::CloseWindow);
    let Recorded::Clash { other, replace } = shortcuts::record(&shortcuts, &close, keys("Mod+Shift+E"))
    else {
        panic!()
    };
    assert_eq!(other, "Encerrar a sessão");
    assert!(replace.is_err());
    let Recorded::Clash { other, replace } = shortcuts::record(&shortcuts, &close, keys("Mod+B")) else {
        panic!()
    };
    assert_eq!(other, "o atalho que roda firefox");
    assert!(replace.is_err());
}

#[test]
fn a_users_shortcut_is_made_edited_and_deleted_as_its_list() {
    let text = "[[shortcuts.custom]]\nkeys = \"Mod+B\"\ncommand = [\"firefox\"]\n";
    let shortcuts = in_force("custom", text, Modifier::Super);
    let made = Target::Custom {
        index: None,
        command: vec!["foot".into()],
    };
    let Recorded::Write(changes) = shortcuts::record(&shortcuts, &made, keys("Mod+Y")) else {
        panic!()
    };
    let [(path, Some(list))] = changes.as_slice() else {
        panic!("{changes:?}")
    };
    assert_eq!(path, &["shortcuts", "custom"]);
    let list = list.to_string();
    assert!(list.contains("\"Mod+B\"") && list.contains("\"Mod+Y\""), "{list}");

    // its own combination is no clash when only the command changes
    let edited = Target::Custom {
        index: Some(0),
        command: vec!["chromium".into()],
    };
    assert!(matches!(
        shortcuts::record(&shortcuts, &edited, keys("Mod+B")),
        Recorded::Write(_)
    ));
    // the last one deleted takes the key out
    assert_eq!(
        written(&shortcuts::delete_custom(&shortcuts, 0)),
        ["custom: padrão"]
    );
}

#[test]
fn the_mode_comes_from_koema_comps_canal_de_consultas() {
    let socket = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shortcuts-session.sock");
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        for answer in ["alt", "super"] {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            assert_eq!(line, "{\"query\":\"session\"}\n");
            let mode = if answer == "alt" { "window" } else { "real-session" };
            writeln!(
                &stream,
                "{{\"version\":1,\"ok\":{{\"mode\":\"{mode}\",\"modifier\":\"{answer}\"}}}}"
            )
            .unwrap();
        }
    });
    assert_eq!(shortcuts::ask_session(&socket), Some(Modifier::Alt));
    assert_eq!(shortcuts::ask_session(&socket), Some(Modifier::Super));
    server.join().unwrap();
    std::fs::remove_file(&socket).unwrap();
    assert_eq!(shortcuts::ask_session(&socket), None, "outside Koema Comp");
}

/// Review, items 1 and 9: two shortcuts with the same combination show why on both cards, and the
/// user's shortcuts, which Koema Comp then leaves out, are dimmed: the page cannot show them.
#[test]
fn a_clash_shows_on_both_cards_and_dims_the_users_shortcuts() {
    let text = "[shortcuts]\nclose_window = \"Mod+Return\"\n\n[[shortcuts.custom]]\nkeys = \"Mod+B\"\ncommand = [\"firefox\"]\n";
    let page = page("shortcuts-clash-shown", text, Some(Modifier::Super), &none());
    for (action, other) in [
        ("close_window", "open_terminal"),
        ("open_terminal", "close_window"),
    ] {
        let error = card(&page, action).error.as_deref().unwrap_or_default();
        assert!(
            error.contains("Mod+Return") && error.contains(other),
            "{action}: {error}"
        );
    }
    assert!(card(&page, "maximize_window").error.is_none());
    let custom = card(&page, "custom");
    assert!(matches!(&custom.control, Control::Commands { rows, .. } if rows.is_empty()));
    let why = &custom.dimmed.as_ref().unwrap().why;
    assert!(why.contains("Mod+Return"), "{why}");
}

/// Review, item 6 (story 54): putting an action back to its default checks its default, as
/// recording it does: after a "Trocar", the action that lost its keys asks before taking them
/// back, and an action whose default is free goes back at once.
#[test]
fn putting_an_action_back_asks_first_when_another_has_its_default() {
    let text = "[shortcuts]\nmaximize_window = \"\"\nclose_window = \"Mod+Up\"\n";
    let shortcuts = in_force("reset-one", text, Modifier::Alt);
    let Recorded::Clash { other, replace } = shortcuts::reset(&shortcuts, Action::MaximizeWindow) else {
        panic!()
    };
    assert_eq!(other, "Fechar a janela");
    assert_eq!(
        written(&replace.unwrap()),
        ["close_window = \"\"", "maximize_window: padrão"]
    );
    let Recorded::Write(changes) = shortcuts::reset(&shortcuts, Action::CloseWindow) else {
        panic!()
    };
    assert_eq!(written(&changes), ["close_window: padrão"]);
    // an action with no default has nothing to clash with
    let Recorded::Write(changes) = shortcuts::reset(&shortcuts, Action::OpenBrowser) else {
        panic!()
    };
    assert_eq!(written(&changes), ["open_browser: padrão"]);
}

/// Review, item 6: every action back to its default is refused while a user's shortcut has one
/// of those combinations, which would clash.
#[test]
fn putting_every_action_back_is_refused_while_a_users_shortcut_has_a_default() {
    let text = "[shortcuts]\nopen_terminal = \"\"\n\n[[shortcuts.custom]]\nkeys = \"Mod+Return\"\ncommand = [\"foot\"]\n";
    let why = shortcuts::reset_all(&in_force("reset-all-clash", text, Modifier::Super)).unwrap_err();
    assert!(why.contains("foot") && why.contains("Abrir o terminal"), "{why}");
    // Mod+J is the Tiling's focus_down, whose default yields to the user's shortcut
    let free = text.replace("Mod+Return", "Mod+J");
    let changes = shortcuts::reset_all(&in_force("reset-all", &free, Modifier::Super)).unwrap();
    assert_eq!(changes.len(), Action::ALL.len());
    assert!(changes.iter().all(|(_, item)| item.is_none()));
}

/// Review, item 15 (story 8): "Seus atalhos" goes back to its default, none, as any option
/// written in the file (the Painel asks first); "Todos os atalhos" has its own button.
#[test]
fn the_users_shortcuts_can_go_back_to_none() {
    let text = "[[shortcuts.custom]]\nkeys = \"Mod+B\"\ncommand = [\"firefox\"]\n";
    let written = page("shortcuts-reset-custom", text, Some(Modifier::Super), &none());
    let custom = (written.settings.iter())
        .find(|setting| setting.path == ["shortcuts", "custom"])
        .unwrap();
    assert!(custom.resettable());
    let all = &written.settings.last().unwrap();
    assert!(matches!(
        all.control,
        Control::ResetShortcuts { changed: false, .. }
    ));
    assert!(!all.resettable(), "its own button, lit by what changed");
    let empty = page("shortcuts-reset-none", "", Some(Modifier::Super), &none());
    let custom = (empty.settings.iter())
        .find(|setting| setting.path == ["shortcuts", "custom"])
        .unwrap();
    assert!(!custom.resettable(), "nothing written");
}

/// The actions that go round, reorder and stack new windows in a Pilha are
/// in the Pilhas group, each with its name and keys.
#[test]
fn the_tiling_group_lists_the_actions_that_go_round_the_pilha() {
    let page = page("shortcuts-stack-round", "", Some(Modifier::Super), &none());
    let tiling = (page.settings.iter())
        .position(|s| s.section.as_deref() == Some("Pilhas"))
        .unwrap();
    let next = tiling
        + 1
        + page.settings[tiling + 1..]
            .iter()
            .position(|s| s.section.is_some())
            .unwrap();
    for (action, name, keys) in [
        ("stack_next", "Próxima janela da pilha", "Super+bracketright"),
        ("stack_previous", "Janela anterior da pilha", "Super+bracketleft"),
        (
            "stack_move_next",
            "Levar adiante na pilha",
            "Super+Shift+bracketright",
        ),
        (
            "stack_move_previous",
            "Levar para trás na pilha",
            "Super+Shift+bracketleft",
        ),
        (
            "toggle_stack_new_windows",
            "Empilhar as janelas novas",
            "Super+Ctrl+A",
        ),
    ] {
        let at = (page.settings.iter()).position(|s| s.path == ["shortcuts", action]);
        assert!(
            at.is_some_and(|at| (tiling..next).contains(&at)),
            "{action} in Tiling"
        );
        assert_eq!(card(&page, action).name, name);
        assert_eq!(shown(&page, action), keys);
    }
}

/// The window switcher is in the group of the windows, with Alt+Tab in the session
/// and the window mode's own keys, and is changed as any other.
#[test]
fn the_window_switcher_is_listed_with_its_default_and_changes() {
    let real = page("shortcuts-switcher", "", Some(Modifier::Super), &none());
    assert_eq!(card(&real, "switch_windows").name, "Alternar entre as janelas");
    assert_eq!(shown(&real, "switch_windows"), "Alt+Tab");
    let window = page("shortcuts-switcher-window", "", Some(Modifier::Alt), &none());
    assert_eq!(shown(&window, "switch_windows"), "Alt+Ctrl+Tab");
    let shortcuts = in_force("switcher", "", Modifier::Super);
    let target = Target::Action(Action::SwitchWindows);
    let Recorded::Write(changes) = shortcuts::record(&shortcuts, &target, keys("Mod+Q")) else {
        panic!()
    };
    assert_eq!(written(&changes), ["switch_windows = \"Mod+Q\""]);
}
