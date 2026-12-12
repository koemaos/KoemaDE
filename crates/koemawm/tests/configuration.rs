//! koemaWM reads `koemawm.toml` again when it is saved, and what changed reaches the apps without
//! a restart. Each case gets its own directory standing for `~/.config/koema/`.

mod common;

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use common::Headless;
use koema_config::koemawm::{Column, CustomLayout, TilingLayout};
use smithay::reexports::calloop::EventLoop;

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The (rate, delay) of key repeat an app holding the keyboard was last told.
fn repeat_info(koemawm: &mut Headless, app: &mut common::App) -> (i32, i32) {
    koemawm.roundtrip(&mut app.client);
    app.client.events.repeat_info.expect("wl_keyboard.repeat_info")
}

#[test]
fn saving_another_key_repeat_changes_what_apps_receive_without_a_restart() {
    let dir = config_dir("koemawm-repeat");
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    // as before the file existed
    assert_eq!(repeat_info(&mut koemawm, &mut app), (25, 200));

    let mut event_loop = EventLoop::try_new().unwrap();
    koemawm::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    // saved as editors and the Painel de Configurações do: a new file renamed over the old one
    std::fs::write(
        dir.join("koemawm.toml.new"),
        "[keyboard]\nrepeat_delay = 500\nrepeat_rate = 40\n",
    )
    .unwrap();
    std::fs::rename(dir.join("koemawm.toml.new"), dir.join("koemawm.toml")).unwrap();

    assert_eq!(
        wait_for(&mut koemawm, &mut app, &mut event_loop, (40, 500)),
        (40, 500)
    );

    // saved again in place, as some editors do
    std::fs::write(dir.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 60\n").unwrap();
    assert_eq!(
        wait_for(&mut koemawm, &mut app, &mut event_loop, (60, 200)),
        (60, 200)
    );

    // the whole folder taken away and a backup put back in its place
    let backup = dir.with_file_name("config-koemawm-repeat-backup");
    let _ = std::fs::remove_dir_all(&backup);
    std::fs::create_dir_all(&backup).unwrap();
    std::fs::write(backup.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 70\n").unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::rename(&backup, &dir).unwrap();
    assert_eq!(
        wait_for(&mut koemawm, &mut app, &mut event_loop, (70, 200)),
        (70, 200)
    );
    // and still watched after it
    std::fs::write(dir.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 80\n").unwrap();
    assert_eq!(
        wait_for(&mut koemawm, &mut app, &mut event_loop, (80, 200)),
        (80, 200)
    );
}

/// Review, item 10 (story 65): a `koemawm.toml` that is a link into the user's dotfiles, as GNU
/// stow makes it, is read again when the file it points to is saved, by the Painel de
/// Configurações (which writes the file linked to) or by hand.
#[test]
fn a_linked_file_is_read_again_when_the_file_it_points_to_is_saved() {
    let dir = config_dir("koemawm-linked");
    let dotfiles = dir.with_file_name("config-koemawm-linked-dotfiles");
    let _ = std::fs::remove_dir_all(&dotfiles);
    std::fs::create_dir_all(&dotfiles).unwrap();
    std::fs::write(dotfiles.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 30\n").unwrap();
    std::os::unix::fs::symlink(dotfiles.join("koemawm.toml"), dir.join("koemawm.toml")).unwrap();
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    koemawm.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koemawm, &mut app), (30, 200));

    let mut event_loop = EventLoop::try_new().unwrap();
    koemawm::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    let key = koema_config::toml_edit::value(40);
    koema_config::set(&dir.join("koemawm.toml"), &["keyboard", "repeat_rate"], Some(key)).unwrap();
    assert!(dir.join("koemawm.toml").is_symlink(), "still a link");
    assert_eq!(
        wait_for(&mut koemawm, &mut app, &mut event_loop, (40, 200)),
        (40, 200)
    );
    // saved in place, by hand, in the dotfiles
    std::fs::write(dotfiles.join("koemawm.toml"), "[keyboard]\nrepeat_rate = 50\n").unwrap();
    assert_eq!(
        wait_for(&mut koemawm, &mut app, &mut event_loop, (50, 200)),
        (50, 200)
    );
}

/// Runs koemaWM's event loop until the app is told `expected` or a long while passes; gives
/// what the app was last told.
fn wait_for(
    koemawm: &mut Headless,
    app: &mut common::App,
    event_loop: &mut EventLoop<koemawm::State>,
    expected: (i32, i32),
) -> (i32, i32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        event_loop
            .dispatch(Some(Duration::from_millis(50)), &mut koemawm.state)
            .unwrap();
        let told = repeat_info(koemawm, app);
        if told == expected || Instant::now() > deadline {
            return told;
        }
    }
}

#[test]
fn with_no_file_or_an_empty_one_the_keyboard_repeats_as_before() {
    let dir = config_dir("koemawm-empty");
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    koemawm.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koemawm, &mut app), (25, 200));
    std::fs::write(dir.join("koemawm.toml"), "").unwrap();
    koemawm.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koemawm, &mut app), (25, 200));
    assert_eq!(koemawm.state.config_errors, vec![]);
}

#[test]
fn an_invalid_key_keeps_its_value_while_the_others_apply_and_its_error_is_kept() {
    let dir = config_dir("koemawm-invalid");
    let file = dir.join("koemawm.toml");
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nrepeat_rate = 40\n").unwrap();
    koemawm.state.load_config(&dir);

    std::fs::write(&file, "[keyboard]\nrepeat_delay = 600\nrepeat_rate = -1\n").unwrap();
    koemawm.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koemawm, &mut app), (40, 600));
    let errors = &koemawm.state.config_errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!((&errors[0].file, errors[0].line), (&file, Some(3)));

    // fixed: the error goes
    std::fs::write(&file, "[keyboard]\nrepeat_delay = 600\n").unwrap();
    koemawm.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koemawm, &mut app), (25, 600));
    assert_eq!(koemawm.state.config_errors, vec![]);
}

#[test]
fn koemawm_stays_up_with_a_binary_an_enormous_or_a_broken_file_which_change_nothing() {
    let dir = config_dir("koemawm-garbage");
    let file = dir.join("koemawm.toml");
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nrepeat_rate = 40\n").unwrap();
    koemawm.state.load_config(&dir);

    let garbage: [&[u8]; 3] = [
        &[0x7f, b'E', b'L', b'F', 0xff, 0x00, 0x9f],
        &b"[keyboard]\n".repeat(200_000),
        b"[keyboard]\nrepeat_rate = = 60\n",
    ];
    for bytes in garbage {
        std::fs::write(&file, bytes).unwrap();
        koemawm.state.load_config(&dir);
        assert_eq!(repeat_info(&mut koemawm, &mut app), (40, 200));
        assert_eq!(koemawm.state.config_errors.len(), 1);
    }
}

/// The keymap the app was last sent, and how many it was sent.
fn keymap(koemawm: &mut Headless, app: &mut common::App) -> (String, usize) {
    koemawm.roundtrip(&mut app.client);
    let events = &app.client.events;
    (events.keymap.clone().expect("wl_keyboard.keymap"), events.keymaps)
}

#[test]
fn saving_another_layout_changes_the_keymap_of_every_app_and_one_xkb_lacks_keeps_the_one_in_force() {
    let dir = config_dir("koemawm-layouts");
    let file = dir.join("koemawm.toml");
    let mut koemawm = Headless::new();
    let mut behind = koemawm.open_app(200, 100);
    let mut app = koemawm.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nlayouts = [{ layout = \"us\" }]\n").unwrap();
    koemawm.state.load_config(&dir);
    assert!(keymap(&mut koemawm, &mut app).0.contains("English (US)"));

    std::fs::write(
        &file,
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }]\n",
    )
    .unwrap();
    koemawm.state.load_config(&dir);
    // the window without the keyboard too
    for app in [&mut app, &mut behind] {
        assert!(keymap(&mut koemawm, app).0.contains("Portuguese (Brazil)"));
    }
    assert_eq!(koemawm.state.config_errors, vec![]);

    let (_, sent) = keymap(&mut koemawm, &mut app);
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
            koemawm.state.load_config(&dir);
            assert_eq!(keymap(&mut koemawm, &mut app).1, sent, "{bogus}");
            let errors = &koemawm.state.config_errors;
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert_eq!((&errors[0].file, errors[0].line), (&file, Some(4)));
            assert!(errors[0].reason.starts_with("layouts: "), "{}", errors[0].reason);
            // the other keys apply
            assert_eq!(repeat_info(&mut koemawm, &mut app), (40, 200));
        }
    }

    // an option xkb does not know it leaves out, with no error
    std::fs::write(
        &file,
        "[keyboard]\nlayouts = [{ layout = \"us\" }]\noptions = [\"grp:nonsense\"]\n",
    )
    .unwrap();
    koemawm.state.load_config(&dir);
    assert!(keymap(&mut koemawm, &mut app).0.contains("English (US)"));
    assert_eq!(koemawm.state.config_errors, vec![]);
}

/// Review, item 5: a layout xkb lacks is the layouts' error alone: the XKB options saved with it
/// still apply, over the layouts in force.
#[test]
fn a_layout_xkb_lacks_keeps_the_layouts_in_force_but_not_the_options_before() {
    let dir = config_dir("koemawm-layouts-options");
    let file = dir.join("koemawm.toml");
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nlayouts = [{ layout = \"br\" }]\n").unwrap();
    koemawm.state.load_config(&dir);
    // whether Caps Lock's entry gives Escape, keysym 0xff1b
    let caps = |keymap: &str| {
        let symbols = keymap.split("key <CAPS>").nth(1).unwrap_or_default();
        symbols.split("};").next().unwrap_or_default().contains("0xff1b")
    };
    assert!(!caps(&keymap(&mut koemawm, &mut app).0));

    std::fs::write(
        &file,
        "[keyboard]\nlayouts = [{ layout = \"zz\" }]\noptions = [\"caps:escape\"]\n",
    )
    .unwrap();
    koemawm.state.load_config(&dir);
    let errors = &koemawm.state.config_errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].reason.starts_with("layouts: "), "{}", errors[0].reason);
    let (keymap, _) = keymap(&mut koemawm, &mut app);
    assert!(keymap.contains("Portuguese (Brazil)"), "{keymap}");
    assert!(caps(&keymap), "Caps Lock is Esc");
}

#[test]
fn with_two_layouts_the_switch_action_tells_the_app_the_layout_in_force() {
    let dir = config_dir("koemawm-switch");
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    std::fs::write(
        dir.join("koemawm.toml"),
        "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"br\" }]\n",
    )
    .unwrap();
    koemawm.state.load_config(&dir);
    koemawm.state.switch_layout();
    koemawm.roundtrip(&mut app.client);
    assert_eq!(app.client.events.modifiers.1, 1);
    // and round to the first
    koemawm.state.switch_layout();
    koemawm.roundtrip(&mut app.client);
    assert_eq!(app.client.events.modifiers.1, 0);
}

#[test]
fn a_save_that_leaves_the_layouts_as_they_are_keeps_the_keymap_and_caps_lock() {
    let dir = config_dir("koemawm-same-layouts");
    let file = dir.join("koemawm.toml");
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);
    std::fs::write(&file, "[keyboard]\nlayouts = [{ layout = \"br\" }]\n").unwrap();
    koemawm.state.load_config(&dir);
    let (_, sent) = keymap(&mut koemawm, &mut app);
    koemawm.type_key(58); // Caps Lock
    koemawm.roundtrip(&mut app.client);
    let caps_locked = app.client.events.modifiers.0;
    assert_ne!(caps_locked, 0);

    // another key, and the layouts a line further down
    std::fs::write(
        &file,
        "[keyboard]\nrepeat_rate = 40\nlayouts = [{ layout = \"br\" }]\n",
    )
    .unwrap();
    koemawm.state.load_config(&dir);
    assert_eq!(repeat_info(&mut koemawm, &mut app), (40, 200));
    assert_eq!(keymap(&mut koemawm, &mut app).1, sent);
    assert_eq!(app.client.events.modifiers.0, caps_locked);
    // the same keymap made again would be sent to no app, but would let go of Caps Lock
    let keyboard = koemawm.state.seat.get_keyboard().unwrap();
    assert!(keyboard.modifier_state().caps_lock);
}

/// Trocar o layout do teclado nos aplicativos: the layout is koemaWM's, not
/// the window's, so an app that gets the keyboard after the switch types in the layout in force.
#[test]
fn an_app_that_gets_the_keyboard_after_the_switch_is_told_the_layout_in_force() {
    let dir = config_dir("koemawm-switch-other");
    let mut koemawm = Headless::new();
    let mut first = koemawm.open_app(200, 100);
    koemawm.place(&first, 0, 0);
    let second = koemawm.open_app(200, 100);
    koemawm.place(&second, 400, 0);
    std::fs::write(
        dir.join("koemawm.toml"),
        "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"br\" }]\n",
    )
    .unwrap();
    koemawm.state.load_config(&dir);
    koemawm.roundtrip(&mut first.client);
    assert_eq!(first.client.events.modifiers.1, 0);

    // switched with the second app active
    koemawm.state.switch_layout();
    koemawm.click(50.0, 50.0);
    assert_eq!(koemawm.state.focused_window(), Some(koemawm.window(&first)));
    koemawm.roundtrip(&mut first.client);
    assert_eq!(first.client.events.modifiers.1, 1);
}

/// A file of `layouts/` made, changed or taken away while koemaWM runs is
/// read again at once, the folder made, taken away and made again after koemaWM started
/// included: an Área de Trabalho with its layout takes it as the file says, and the default
/// once it is gone.
#[test]
fn a_layout_file_made_changed_or_removed_is_read_again_at_once() {
    let dir = config_dir("koemawm-layouts-watched");
    let mut koemawm = Headless::new();
    let mut event_loop = EventLoop::try_new().unwrap();
    koemawm::config::watch(&event_loop.handle(), dir.clone()).unwrap();
    let file = dir.join("layouts/leitura.toml");
    let text = |width: u32| {
        format!("[[column]]\nkind = \"primary\"\nwidth = {width}\n\n[[column]]\nkind = \"rest\"\n")
    };

    on_leitura(&mut koemawm);
    std::fs::create_dir(dir.join("layouts")).unwrap();
    std::fs::write(&file, text(45)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koemawm, &mut event_loop, Some(45)),
        Some(45)
    );
    // saved again in place
    std::fs::write(&file, text(30)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koemawm, &mut event_loop, Some(30)),
        Some(30)
    );
    std::fs::remove_file(&file).unwrap();
    assert_eq!(wait_for_primary(&mut koemawm, &mut event_loop, None), None);
    let workspaces = &koemawm.state.workspaces[&koemawm.output];
    assert_eq!(
        workspaces.list[workspaces.visible].layout,
        Some(TilingLayout::Bsp)
    );

    // the folder taken away with its file, and made again
    on_leitura(&mut koemawm);
    std::fs::write(&file, text(20)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koemawm, &mut event_loop, Some(20)),
        Some(20)
    );
    std::fs::remove_dir_all(dir.join("layouts")).unwrap();
    assert_eq!(wait_for_primary(&mut koemawm, &mut event_loop, None), None);
    on_leitura(&mut koemawm);
    std::fs::create_dir(dir.join("layouts")).unwrap();
    std::fs::write(&file, text(60)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koemawm, &mut event_loop, Some(60)),
        Some(60)
    );
    // and still watched after it
    std::fs::write(&file, text(70)).unwrap();
    assert_eq!(
        wait_for_primary(&mut koemawm, &mut event_loop, Some(70)),
        Some(70)
    );
}

/// Gives the shown Área de Trabalho the layout `leitura` by its name only, as `default_layout`
/// names it before koemaWM reads the folder; it floats, so nothing is laid out with it.
fn on_leitura(koemawm: &mut Headless) {
    let workspaces = koemawm.state.workspaces.get_mut(&koemawm.output).unwrap();
    let leitura = CustomLayout {
        name: "leitura".into(),
        columns: vec![],
    };
    workspaces.list[workspaces.visible].layout = Some(TilingLayout::Custom(Arc::new(leitura)));
}

/// Runs koemaWM's event loop until the width of the primary column of the shown Área de
/// Trabalho's layout, one of `layouts/`, is `expected` or a long while passes; gives it.
fn wait_for_primary(
    koemawm: &mut Headless,
    event_loop: &mut EventLoop<koemawm::State>,
    expected: Option<u32>,
) -> Option<u32> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        event_loop
            .dispatch(Some(Duration::from_millis(50)), &mut koemawm.state)
            .unwrap();
        let workspaces = &koemawm.state.workspaces[&koemawm.output];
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
