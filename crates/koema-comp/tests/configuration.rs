//! Koema Comp reads `koema-comp.toml` again when it is saved, and what changed reaches the apps without
//! a restart. Each case gets its own directory standing for `~/.config/koema/`.

mod common;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use common::Headless;
use koema_config::koema_comp::{Column, CustomLayout, TilingLayout};
use smithay::reexports::calloop::EventLoop;

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The (rate, delay) of key repeat an app holding the keyboard was last told.
fn repeat_info(koema_comp: &mut Headless, app: &mut common::App) -> (i32, i32) {
    koema_comp.roundtrip(&mut app.client);
    app.client.events.repeat_info.expect("wl_keyboard.repeat_info")
}

#[test]
fn saving_another_key_repeat_changes_what_apps_receive_without_a_restart() {
    let dir = config_dir("koema-comp-repeat");
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    // as before the file existed
    assert_eq!(repeat_info(&mut koema_comp, &mut app), (25, 200));

    let mut event_loop = EventLoop::try_new().unwrap();
    koema_comp::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    // saved as editors and the Painel de Configurações do: a new file renamed over the old one
    std::fs::write(
        dir.join("koema-comp.toml.new"),
        "[keyboard]\nrepeat_delay = 500\nrepeat_rate = 40\n",
    )
    .unwrap();
    std::fs::rename(dir.join("koema-comp.toml.new"), dir.join("koema-comp.toml")).unwrap();

    assert_eq!(
        wait_for(&mut koema_comp, &mut app, &mut event_loop, (40, 500)),
        (40, 500)
    );

    // saved again in place, as some editors do
    std::fs::write(dir.join("koema-comp.toml"), "[keyboard]\nrepeat_rate = 60\n").unwrap();
    assert_eq!(
        wait_for(&mut koema_comp, &mut app, &mut event_loop, (60, 200)),
        (60, 200)
    );

    // the whole folder taken away and a backup put back in its place
    let backup = dir.with_file_name("config-koema-comp-repeat-backup");
    let _ = std::fs::remove_dir_all(&backup);
    std::fs::create_dir_all(&backup).unwrap();
    std::fs::write(backup.join("koema-comp.toml"), "[keyboard]\nrepeat_rate = 70\n").unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::rename(&backup, &dir).unwrap();
    assert_eq!(
        wait_for(&mut koema_comp, &mut app, &mut event_loop, (70, 200)),
        (70, 200)
    );
    // and still watched after it
    std::fs::write(dir.join("koema-comp.toml"), "[keyboard]\nrepeat_rate = 80\n").unwrap();
    assert_eq!(
        wait_for(&mut koema_comp, &mut app, &mut event_loop, (80, 200)),
        (80, 200)
    );
}

/// Review, item 10 (story 65): a `koema-comp.toml` that is a link into the user's dotfiles, as GNU
/// stow makes it, is read again when the file it points to is saved, by the Painel de
/// Configurações (which writes the file linked to) or by hand.
#[test]
fn a_linked_file_is_read_again_when_the_file_it_points_to_is_saved() {
    let dir = config_dir("koema-comp-linked");
    let dotfiles = dir.with_file_name("config-koema-comp-linked-dotfiles");
    let _ = std::fs::remove_dir_all(&dotfiles);
    std::fs::create_dir_all(&dotfiles).unwrap();
    std::fs::write(dotfiles.join("koema-comp.toml"), "[keyboard]\nrepeat_rate = 30\n").unwrap();
    std::os::unix::fs::symlink(dotfiles.join("koema-comp.toml"), dir.join("koema-comp.toml")).unwrap();
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koema_comp, &mut app), (30, 200));

    let mut event_loop = EventLoop::try_new().unwrap();
    koema_comp::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    let key = koema_config::toml_edit::value(40);
    koema_config::set(
        &dir.join("koema-comp.toml"),
        &["keyboard", "repeat_rate"],
        Some(key),
    )
    .unwrap();
    assert!(dir.join("koema-comp.toml").is_symlink(), "still a link");
    assert_eq!(
        wait_for(&mut koema_comp, &mut app, &mut event_loop, (40, 200)),
        (40, 200)
    );
    // saved in place, by hand, in the dotfiles
    std::fs::write(dotfiles.join("koema-comp.toml"), "[keyboard]\nrepeat_rate = 50\n").unwrap();
    assert_eq!(
        wait_for(&mut koema_comp, &mut app, &mut event_loop, (50, 200)),
        (50, 200)
    );
}

/// Runs Koema Comp's event loop until the app is told `expected` or a long while passes; gives
/// what the app was last told.
fn wait_for(
    koema_comp: &mut Headless,
    app: &mut common::App,
    event_loop: &mut EventLoop<koema_comp::State>,
    expected: (i32, i32),
) -> (i32, i32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        event_loop
            .dispatch(Some(Duration::from_millis(50)), &mut koema_comp.state)
            .unwrap();
        let told = repeat_info(koema_comp, app);
        if told == expected || Instant::now() > deadline {
            return told;
        }
    }
}

#[test]
fn with_no_file_or_an_empty_one_the_keyboard_repeats_as_before() {
    let dir = config_dir("koema-comp-empty");
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koema_comp, &mut app), (25, 200));
    std::fs::write(dir.join("koema-comp.toml"), "").unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koema_comp, &mut app), (25, 200));
    assert_eq!(koema_comp.state.config_errors, vec![]);
}

#[test]
fn an_invalid_key_keeps_its_value_while_the_others_apply_and_its_error_is_kept() {
    let dir = config_dir("koema-comp-invalid");
    let file = dir.join("koema-comp.toml");
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nrepeat_rate = 40\n").unwrap();
    koema_comp.state.load_config(&dir);

    std::fs::write(&file, "[keyboard]\nrepeat_delay = 600\nrepeat_rate = -1\n").unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koema_comp, &mut app), (40, 600));
    let errors = &koema_comp.state.config_errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!((&errors[0].file, errors[0].line), (&file, Some(3)));

    // fixed: the error goes
    std::fs::write(&file, "[keyboard]\nrepeat_delay = 600\n").unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koema_comp, &mut app), (25, 600));
    assert_eq!(koema_comp.state.config_errors, vec![]);
}

#[test]
fn koema_comp_stays_up_with_a_binary_an_enormous_or_a_broken_file_which_change_nothing() {
    let dir = config_dir("koema-comp-garbage");
    let file = dir.join("koema-comp.toml");
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nrepeat_rate = 40\n").unwrap();
    koema_comp.state.load_config(&dir);

    let garbage: [&[u8]; 3] = [
        &[0x7f, b'E', b'L', b'F', 0xff, 0x00, 0x9f],
        &b"[keyboard]\n".repeat(200_000),
        b"[keyboard]\nrepeat_rate = = 60\n",
    ];
    for bytes in garbage {
        std::fs::write(&file, bytes).unwrap();
        koema_comp.state.load_config(&dir);
        assert_eq!(repeat_info(&mut koema_comp, &mut app), (40, 200));
        assert_eq!(koema_comp.state.config_errors.len(), 1);
    }
}

/// The keymap the app was last sent, and how many it was sent.
fn keymap(koema_comp: &mut Headless, app: &mut common::App) -> (String, usize) {
    koema_comp.roundtrip(&mut app.client);
    let events = &app.client.events;
    (events.keymap.clone().expect("wl_keyboard.keymap"), events.keymaps)
}

#[test]
fn saving_another_layout_changes_the_keymap_of_every_app_and_one_xkb_lacks_keeps_the_one_in_force() {
    let dir = config_dir("koema-comp-layouts");
    let file = dir.join("koema-comp.toml");
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_app(200, 100);
    let mut app = koema_comp.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nlayouts = [{ layout = \"us\" }]\n").unwrap();
    koema_comp.state.load_config(&dir);
    assert!(keymap(&mut koema_comp, &mut app).0.contains("English (US)"));

    std::fs::write(
        &file,
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }]\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    // the window without the keyboard too
    for app in [&mut app, &mut behind] {
        assert!(keymap(&mut koema_comp, app).0.contains("Portuguese (Brazil)"));
    }
    assert_eq!(koema_comp.state.config_errors, vec![]);

    let (_, sent) = keymap(&mut koema_comp, &mut app);
    for bogus in [
        "[{ layout = \"zz\" }]",
        "[{ layout = \"us\" }, { layout = \"br\", variant = \"nope\" }]",
    ] {
        std::fs::write(
            &file,
            format!("# mine\n[keyboard]\nrepeat_rate = 40\nlayouts = {bogus}\n"),
        )
        .unwrap();
        // read twice: the file is still wrong the second time
        for _ in 0..2 {
            koema_comp.state.load_config(&dir);
            assert_eq!(keymap(&mut koema_comp, &mut app).1, sent, "{bogus}");
            let errors = &koema_comp.state.config_errors;
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert_eq!((&errors[0].file, errors[0].line), (&file, Some(4)));
            assert!(errors[0].reason.starts_with("layouts: "), "{}", errors[0].reason);
            // the other keys apply
            assert_eq!(repeat_info(&mut koema_comp, &mut app), (40, 200));
        }
    }

    // an option xkb does not know it leaves out, with no error
    std::fs::write(
        &file,
        "[keyboard]\nlayouts = [{ layout = \"us\" }]\noptions = [\"grp:nonsense\"]\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert!(keymap(&mut koema_comp, &mut app).0.contains("English (US)"));
    assert_eq!(koema_comp.state.config_errors, vec![]);
}

/// Review, item 5: a layout xkb lacks is the layouts' error alone: the XKB options saved with it
/// still apply, over the layouts in force.
#[test]
fn a_layout_xkb_lacks_keeps_the_layouts_in_force_but_not_the_options_before() {
    let dir = config_dir("koema-comp-layouts-options");
    let file = dir.join("koema-comp.toml");
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nlayouts = [{ layout = \"br\" }]\n").unwrap();
    koema_comp.state.load_config(&dir);
    // whether Caps Lock's entry gives Escape, keysym 0xff1b
    let caps = |keymap: &str| {
        let symbols = keymap.split("key <CAPS>").nth(1).unwrap_or_default();
        symbols.split("};").next().unwrap_or_default().contains("0xff1b")
    };
    assert!(!caps(&keymap(&mut koema_comp, &mut app).0));

    std::fs::write(
        &file,
        "[keyboard]\nlayouts = [{ layout = \"zz\" }]\noptions = [\"caps:escape\"]\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    let errors = &koema_comp.state.config_errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].reason.starts_with("layouts: "), "{}", errors[0].reason);
    let (keymap, _) = keymap(&mut koema_comp, &mut app);
    assert!(keymap.contains("Portuguese (Brazil)"), "{keymap}");
    assert!(caps(&keymap), "Caps Lock is Esc");
}

#[test]
fn with_two_layouts_the_switch_action_tells_the_app_the_layout_in_force() {
    let dir = config_dir("koema-comp-switch");
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"br\" }]\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.state.switch_layout();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.modifiers.1, 1);
    // and round to the first
    koema_comp.state.switch_layout();
    koema_comp.roundtrip(&mut app.client);
    assert_eq!(app.client.events.modifiers.1, 0);
}

#[test]
fn a_save_that_leaves_the_layouts_as_they_are_keeps_the_keymap_and_caps_lock() {
    let dir = config_dir("koema-comp-same-layouts");
    let file = dir.join("koema-comp.toml");
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nlayouts = [{ layout = \"br\" }]\n").unwrap();
    koema_comp.state.load_config(&dir);
    let (_, sent) = keymap(&mut koema_comp, &mut app);
    koema_comp.type_key(58); // Caps Lock
    koema_comp.roundtrip(&mut app.client);
    let caps_locked = app.client.events.modifiers.0;
    assert_ne!(caps_locked, 0);

    // another key, and the layouts a line further down
    std::fs::write(
        &file,
        "[keyboard]\nrepeat_rate = 40\nlayouts = [{ layout = \"br\" }]\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koema_comp, &mut app), (40, 200));
    assert_eq!(keymap(&mut koema_comp, &mut app).1, sent);
    assert_eq!(app.client.events.modifiers.0, caps_locked);
    // the same keymap made again would be sent to no app, but would let go of Caps Lock
    let keyboard = koema_comp.state.seat.get_keyboard().unwrap();
    assert!(keyboard.modifier_state().caps_lock);
}

/// Trocar o layout do teclado nos aplicativos: the layout is Koema Comp's, not
/// the window's, so an app that gets the keyboard after the switch types in the layout in force.
#[test]
fn an_app_that_gets_the_keyboard_after_the_switch_is_told_the_layout_in_force() {
    let dir = config_dir("koema-comp-switch-other");
    let mut koema_comp = Headless::new();
    let mut first = koema_comp.open_app(200, 100);
    koema_comp.place(&first, 0, 0);
    let second = koema_comp.open_app(200, 100);
    koema_comp.place(&second, 400, 0);
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"br\" }]\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    koema_comp.roundtrip(&mut first.client);
    assert_eq!(first.client.events.modifiers.1, 0);

    // switched with the second app active
    koema_comp.state.switch_layout();
    koema_comp.click(50.0, 50.0);
    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&first)));
    koema_comp.roundtrip(&mut first.client);
    assert_eq!(first.client.events.modifiers.1, 1);
}

/// A file of `layouts/` made, changed or taken away while Koema Comp runs is
/// read again at once, the folder made, taken away and made again after Koema Comp started
/// included: an Área de Trabalho with its layout takes it as the file says, and the default
/// once it is gone.
#[test]
fn a_layout_file_made_changed_or_removed_is_read_again_at_once() {
    let dir = config_dir("koema-comp-layouts-watched");
    let mut koema_comp = Headless::new();
    let mut event_loop = EventLoop::try_new().unwrap();
    koema_comp::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    let file = dir.join("layouts/leitura.toml");
    let text = |width: u32| {
        format!("[[column]]\nkind = \"primary\"\nwidth = {width}\n\n[[column]]\nkind = \"rest\"\n")
    };

    on_leitura(&mut koema_comp);
    std::fs::create_dir(dir.join("layouts")).unwrap();
    std::fs::write(&file, text(45)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koema_comp, &mut event_loop, Some(45)),
        Some(45)
    );
    // saved again in place
    std::fs::write(&file, text(30)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koema_comp, &mut event_loop, Some(30)),
        Some(30)
    );
    std::fs::remove_file(&file).unwrap();
    assert_eq!(wait_for_primary(&mut koema_comp, &mut event_loop, None), None);
    let workspaces = &koema_comp.state.workspaces[&koema_comp.output];
    assert_eq!(
        workspaces.list[workspaces.visible].layout,
        Some(TilingLayout::Bsp)
    );

    // the folder taken away with its file, and made again
    on_leitura(&mut koema_comp);
    std::fs::write(&file, text(20)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koema_comp, &mut event_loop, Some(20)),
        Some(20)
    );
    std::fs::remove_dir_all(dir.join("layouts")).unwrap();
    assert_eq!(wait_for_primary(&mut koema_comp, &mut event_loop, None), None);
    on_leitura(&mut koema_comp);
    std::fs::create_dir(dir.join("layouts")).unwrap();
    std::fs::write(&file, text(60)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koema_comp, &mut event_loop, Some(60)),
        Some(60)
    );
    // and still watched after it
    std::fs::write(&file, text(70)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koema_comp, &mut event_loop, Some(70)),
        Some(70)
    );
}

/// Gives the shown Área de Trabalho the layout `leitura` by its name only, as `default_layout`
/// names it before Koema Comp reads the folder; it floats, so nothing is laid out with it.
fn on_leitura(koema_comp: &mut Headless) {
    let workspaces = koema_comp.state.workspaces.get_mut(&koema_comp.output).unwrap();
    let leitura = CustomLayout {
        name: "leitura".into(),
        columns: vec![],
    };
    workspaces.list[workspaces.visible].layout = Some(TilingLayout::Custom(Arc::new(leitura)));
}

/// Runs Koema Comp's event loop until the width of the primary column of the shown Área de
/// Trabalho's layout, one of `layouts/`, is `expected` or a long while passes; gives it.
fn wait_for_primary(
    koema_comp: &mut Headless,
    event_loop: &mut EventLoop<koema_comp::State>,
    expected: Option<u32>,
) -> Option<u32> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        event_loop
            .dispatch(Some(Duration::from_millis(50)), &mut koema_comp.state)
            .unwrap();
        let workspaces = &koema_comp.state.workspaces[&koema_comp.output];
        let width = match &workspaces.list[workspaces.visible].layout {
            Some(TilingLayout::Custom(custom)) => custom.columns.iter().find_map(|column| match *column {
                Column::Primary { width } => width,
                _ => None,
            }),
            _ => None,
        };
        if width == expected || Instant::now() > deadline {
            return width;
        }
    }
}

/// How many inotify watches this process has on `folder`, as the kernel lists them in
/// `/proc/self/fdinfo` (the folder's inode, in hex).
fn watches_on(folder: &Path) -> usize {
    use std::os::unix::fs::MetadataExt;
    let inode = format!(" ino:{:x} ", std::fs::metadata(folder).unwrap().ino());
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .flatten()
        .filter(|fd| {
            std::fs::read_link(fd.path()).is_ok_and(|link| link.to_string_lossy() == "anon_inode:inotify")
        })
        .map(|fd| {
            std::fs::read_to_string(Path::new("/proc/self/fdinfo").join(fd.file_name())).unwrap_or_default()
        })
        .map(|info| {
            info.lines()
                .filter(|line| line.starts_with("inotify") && line.contains(&inode))
                .count()
        })
        .sum()
}

/// Runs Koema Comp's event loop until `folder` has `expected` watches or a long while passes; gives
/// how many it has.
fn wait_for_watches(
    koema_comp: &mut Headless,
    event_loop: &mut EventLoop<koema_comp::State>,
    folder: &Path,
    expected: usize,
) -> usize {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        event_loop
            .dispatch(Some(Duration::from_millis(50)), &mut koema_comp.state)
            .unwrap();
        let watches = watches_on(folder);
        if watches == expected || Instant::now() > deadline {
            return watches;
        }
    }
}

/// The folder of the file of a Tema chosen by a path outside `themes/` is watched while the Tema is
/// the chosen one, and no more once another is: not even a watch left until Koema Comp restarts.
#[test]
fn the_folder_of_a_tema_chosen_outside_themes_is_not_watched_once_another_tema_is_chosen() {
    let dir = config_dir("koema-comp-tema-outside-watched");
    let outside = dir.with_file_name("config-koema-comp-tema-outside-watched-elsewhere");
    let _ = std::fs::remove_dir_all(&outside);
    let (first, second) = (outside.join("first"), outside.join("second"));
    for folder in [&first, &second] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("mine.css"), "* { -koema-color-scheme: dark; }\n").unwrap();
    }
    let choose = |tema: &str| {
        std::fs::write(dir.join("shell.toml.new"), format!("theme = \"{tema}\"\n")).unwrap();
        std::fs::rename(dir.join("shell.toml.new"), dir.join("shell.toml")).unwrap();
    };
    choose(&first.join("mine.css").display().to_string());
    let mut koema_comp = Headless::new();
    let mut event_loop = EventLoop::try_new().unwrap();
    koema_comp::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    assert_eq!(watches_on(&first), 1, "watched while it is the Tema chosen");
    assert_eq!(watches_on(&second), 0, "and the other not");

    choose(&second.join("mine.css").display().to_string());
    assert_eq!(wait_for_watches(&mut koema_comp, &mut event_loop, &second, 1), 1);
    assert_eq!(watches_on(&first), 0, "no more once it is not the chosen one");

    // a Tema of the built-ins: no folder of a Tema is watched but `themes/`
    choose("Koema Claro");
    assert_eq!(wait_for_watches(&mut koema_comp, &mut event_loop, &second, 0), 0);
    assert_eq!(watches_on(&first), 0);
}

/// The folder a Tema chosen in `themes/` is watched by is `themes/` itself, which Koema Comp watches
/// for the Temas of the user's whatever is chosen: giving up the Tema's folder does not end that
/// watch (nor the one of the folder of `shell.toml`, when the Tema is a file next to it).
#[test]
fn the_folders_koema_comp_watches_anyway_stay_watched_when_the_tema_chosen_in_one_gives_way() {
    let dir = config_dir("koema-comp-tema-in-themes-watched");
    let themes = dir.join("themes");
    let elsewhere = dir.with_file_name("config-koema-comp-tema-in-themes-watched-elsewhere");
    let _ = std::fs::remove_dir_all(&elsewhere);
    std::fs::create_dir_all(&themes).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    for file in [
        themes.join("mine.css"),
        dir.join("beside.css"),
        elsewhere.join("mine.css"),
    ] {
        std::fs::write(file, "* { -koema-color-scheme: dark; }\n").unwrap();
    }
    let choose = |tema: &str| {
        std::fs::write(dir.join("shell.toml.new"), format!("theme = \"{tema}\"\n")).unwrap();
        std::fs::rename(dir.join("shell.toml.new"), dir.join("shell.toml")).unwrap();
    };
    choose("mine.css");
    let mut koema_comp = Headless::new();
    let mut event_loop = EventLoop::try_new().unwrap();
    koema_comp::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    assert_eq!(watches_on(&themes), 1);

    // one outside `themes/`: `themes/` is not the Tema's folder any more, and still watched
    choose(&elsewhere.join("mine.css").display().to_string());
    assert_eq!(
        wait_for_watches(&mut koema_comp, &mut event_loop, &elsewhere, 1),
        1
    );
    assert_eq!(watches_on(&themes), 1, "themes/ is still watched");

    // one next to `shell.toml`, and then one outside again
    choose(&dir.join("beside.css").display().to_string());
    assert_eq!(
        wait_for_watches(&mut koema_comp, &mut event_loop, &elsewhere, 0),
        0
    );
    assert_eq!(
        watches_on(&dir),
        1,
        "the folder of the configuration is watched once"
    );
    choose(&elsewhere.join("mine.css").display().to_string());
    assert_eq!(
        wait_for_watches(&mut koema_comp, &mut event_loop, &elsewhere, 1),
        1
    );
    assert_eq!(watches_on(&dir), 1, "and still");
    assert_eq!(watches_on(&themes), 1, "and so is themes/");
}
