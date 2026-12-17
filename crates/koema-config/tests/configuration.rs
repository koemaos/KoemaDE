//! "Configuração e Temas", the library's part: a configuration file goes in, the model in force
//! and the errors with file, line and reason come out; a change made as the Painel de
//! Configurações makes it goes in, the file on disk comes out. Each case gets its own directory
//! standing for `~/.config/koema/`.

use std::path::{Path, PathBuf};

use koema_config::{
    FileError, Loaded, Model,
    koema_comp::{Keyboard, KoemaComp, Layout, Mouse, Touchpad},
    load, set,
    toml_edit::value,
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn keyboard(repeat_delay: u32, repeat_rate: u32) -> KoemaComp {
    KoemaComp {
        keyboard: Keyboard {
            repeat_delay,
            repeat_rate,
            ..Keyboard::default()
        },
        ..KoemaComp::default()
    }
}

#[test]
fn layouts_with_their_variants_and_xkb_options_are_read_with_the_line_of_the_layouts() {
    let dir = config_dir("koema-comp-layouts");
    write(
        &dir.join("koema-comp.toml"),
        "[keyboard]\nrepeat_rate = 30\n\
         layouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\
         options = [\"grp:alt_shift_toggle\", \"caps:escape\"]\n",
    );
    let loaded = load_koema_comp(&dir, &KoemaComp::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    let keyboard = loaded.config.keyboard;
    assert_eq!(
        keyboard.layouts,
        [
            Layout {
                layout: "br".into(),
                variant: "abnt2".into()
            },
            Layout {
                layout: "us".into(),
                variant: String::new()
            },
        ]
    );
    assert_eq!(keyboard.options, ["grp:alt_shift_toggle", "caps:escape"]);
    // Koema Comp finds whether xkb has them, and gives its error on this line
    assert_eq!(keyboard.layouts_line, Some(3));

    // the same as tables of their own
    write(
        &dir.join("koema-comp.toml"),
        "[[keyboard.layouts]]\nlayout = \"br\"\nvariant = \"abnt2\"\n",
    );
    let loaded = load_koema_comp(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.config.keyboard.layouts[0].variant, "abnt2");
    assert_eq!(loaded.config.keyboard.layouts_line, Some(1));
}

#[test]
fn layouts_that_xkb_could_not_take_are_an_error_of_their_key() {
    let dir = config_dir("koema-comp-bad-layouts");
    let file = dir.join("koema-comp.toml");
    let in_force = KoemaComp::default();
    for layouts in [
        "[{ layout = \"\" }]",
        "[{ layout = \"br,us\" }]",
        "[{ layout = \"br\\u0000\" }]",
        "[{ layout = \"br\", variant = \"a,b\" }]",
        "[{ variant = \"abnt2\" }]",
        "[{ layout = \"br\", keymap = \"x\" }]",
        "[\"br\"]",
        "\"br\"",
        "[{ layout = \"a\" }, { layout = \"b\" }, { layout = \"c\" }, { layout = \"d\" }, { layout = \"e\" }]",
    ] {
        write(&file, &format!("[keyboard]\nlayouts = {layouts}\n"));
        let loaded = load_koema_comp(&dir, &in_force);
        assert_eq!(loaded.config, in_force, "{layouts}");
        assert_eq!(
            loaded.errors.iter().map(|e| e.line).collect::<Vec<_>>(),
            [Some(2)],
            "{layouts}"
        );
    }
    for options in ["[\"\"]", "[\"grp:a,grp:b\"]", "[1]", "\"caps:escape\""] {
        write(&file, &format!("[keyboard]\noptions = {options}\n"));
        let loaded = load_koema_comp(&dir, &in_force);
        assert_eq!(loaded.config, in_force, "{options}");
        assert_eq!(loaded.errors.len(), 1, "{options}");
    }
}

/// What reading `dir`'s koema-comp.toml gives, with `in_force` the model in force before.
fn load_koema_comp(dir: &Path, in_force: &KoemaComp) -> Loaded<KoemaComp> {
    load(dir, in_force)
}

#[test]
/// Review, item 3: absent, an option a device has its own default for is `None`, which each
/// device keeps; only tap to click and natural scrolling have a default of their own.
fn the_mouse_and_the_touchpad_each_have_their_own_keys_with_todays_defaults() {
    let dir = config_dir("koema-comp-pointers");
    let file = dir.join("koema-comp.toml");
    let defaults = load_koema_comp(&dir, &KoemaComp::default()).config;
    assert_eq!(
        defaults.mouse,
        Mouse {
            speed: None,
            acceleration: None,
            natural_scroll: false,
            left_handed: None,
        }
    );
    assert_eq!(
        defaults.touchpad,
        Touchpad {
            speed: None,
            acceleration: None,
            natural_scroll: false,
            tap_to_click: true,
            two_finger_click: None,
            disable_while_typing: None,
        }
    );

    write(
        &file,
        "[mouse]\nspeed = -0.5\nacceleration = false\nnatural_scroll = true\nleft_handed = true\n\
         [touchpad]\nspeed = 1\nacceleration = false\nnatural_scroll = true\ntap_to_click = false\n\
         two_finger_click = true\ndisable_while_typing = false\n",
    );
    let loaded = load_koema_comp(&dir, &KoemaComp::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    assert_eq!(
        loaded.config.mouse,
        Mouse {
            speed: Some(-0.5),
            acceleration: Some(false),
            natural_scroll: true,
            left_handed: Some(true),
        }
    );
    assert_eq!(
        loaded.config.touchpad,
        Touchpad {
            speed: Some(1.0),
            acceleration: Some(false),
            natural_scroll: true,
            tap_to_click: false,
            two_finger_click: Some(true),
            disable_while_typing: Some(false),
        }
    );

    let in_force = loaded.config;
    type Keep = fn(&mut KoemaComp, &KoemaComp);
    let speed = "speed: precisa ser um número de -1 a 1";
    let cases: [(&str, &str, Keep); 5] = [
        ("[mouse]\nspeed = 1.5\n", speed, |c, f| {
            c.mouse.speed = f.mouse.speed
        }),
        ("[mouse]\nspeed = nan\n", speed, |c, f| {
            c.mouse.speed = f.mouse.speed
        }),
        ("[touchpad]\nspeed = \"fast\"\n", speed, |c, f| {
            c.touchpad.speed = f.touchpad.speed
        }),
        (
            "[touchpad]\ntap_to_click = 1\n",
            "tap_to_click: precisa ser true ou false",
            |c, f| c.touchpad.tap_to_click = f.touchpad.tap_to_click,
        ),
        (
            "[mouse]\nleft_handed = \"yes\"\n",
            "left_handed: precisa ser true ou false",
            |c, f| c.mouse.left_handed = f.mouse.left_handed,
        ),
    ];
    for (text, reason, keep) in cases {
        write(&file, text);
        let loaded = load_koema_comp(&dir, &in_force);
        let errors: Vec<_> = loaded
            .errors
            .iter()
            .map(|e| (e.line, e.reason.as_str()))
            .collect();
        assert_eq!(errors, [(Some(2), reason)], "{text}");
        // the bad key keeps the value in force; every other key is back at its default
        let mut expected = KoemaComp::default();
        keep(&mut expected, &in_force);
        assert_eq!(loaded.config, expected, "{text}");
    }
}

#[test]
fn with_no_file_or_an_empty_one_the_keyboard_repeats_as_before_the_file_existed() {
    let dir = config_dir("koema-comp-none");
    let in_force = keyboard(900, 5);
    // a missing key is its default, not the value in force
    let loaded = load_koema_comp(&dir, &in_force);
    assert_eq!(loaded.config, keyboard(200, 25));
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));

    write(&dir.join("koema-comp.toml"), "");
    let loaded = load_koema_comp(&dir, &in_force);
    assert_eq!(loaded.config, keyboard(200, 25));
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
}

#[test]
fn the_file_sets_the_keys_it_names_and_the_rest_keep_their_defaults() {
    let dir = config_dir("koema-comp-keys");
    write(&dir.join("koema-comp.toml"), "[keyboard]\nrepeat_rate = 40\n");
    let loaded = load_koema_comp(&dir, &keyboard(900, 5));
    assert_eq!(loaded.config, keyboard(200, 40));
    assert_eq!(loaded.errors, vec![]);

    // the same keys written as dotted keys or an inline table
    write(&dir.join("koema-comp.toml"), "keyboard.repeat_delay = 500\n");
    assert_eq!(
        load_koema_comp(&dir, &KoemaComp::default()).config,
        keyboard(500, 25)
    );
    write(
        &dir.join("koema-comp.toml"),
        "keyboard = { repeat_delay = 300, repeat_rate = 60 }\n",
    );
    assert_eq!(
        load_koema_comp(&dir, &KoemaComp::default()).config,
        keyboard(300, 60)
    );
}

#[test]
fn an_invalid_value_is_an_error_of_its_key_only_which_keeps_the_value_in_force() {
    let dir = config_dir("koema-comp-invalid");
    let file = dir.join("koema-comp.toml");
    write(
        &file,
        "# mine\n[keyboard]\nrepeat_delay = 400\nrepeat_rate = -3\n",
    );
    let loaded = load_koema_comp(&dir, &keyboard(900, 5));
    assert_eq!(loaded.config, keyboard(400, 5));
    assert_eq!(loaded.errors.len(), 1, "{:?}", loaded.errors);
    let error = &loaded.errors[0];
    assert_eq!((&error.file, error.line), (&file, Some(4)));
    assert_eq!(
        error.reason,
        "repeat_rate: precisa ser um número inteiro de 1 a 100"
    );

    write(&file, "[keyboard]\nrepeat_delay = \"long\"\nrepeat_rate = 30\n");
    let loaded = load_koema_comp(&dir, &keyboard(900, 5));
    assert_eq!(loaded.config, keyboard(900, 30));
    assert_eq!(
        loaded.errors.iter().map(|e| e.line).collect::<Vec<_>>(),
        [Some(2)]
    );
}

#[test]
fn an_unknown_key_is_a_warning_with_its_line_and_the_others_still_apply() {
    let dir = config_dir("koema-comp-unknown");
    let file = dir.join("koema-comp.toml");
    write(
        &file,
        "[keyboard]\nrepeat_speed = 3\nrepeat_rate = 30\n\n[pen]\npressure = 1\n",
    );
    let loaded = load_koema_comp(&dir, &KoemaComp::default());
    assert_eq!(loaded.config, keyboard(200, 30));
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(
        loaded.warnings,
        vec![
            FileError {
                file: file.clone(),
                line: Some(2),
                reason: "chave desconhecida, ignorada: repeat_speed".into(),
            },
            FileError {
                file: file.clone(),
                line: Some(5),
                reason: "chave desconhecida, ignorada: pen".into(),
            },
        ]
    );
}

#[test]
fn a_file_that_is_not_toml_changes_nothing() {
    let dir = config_dir("koema-comp-syntax");
    let file = dir.join("koema-comp.toml");
    let in_force = keyboard(900, 5);
    write(&file, "[keyboard]\nrepeat_delay = 400\nrepeat_rate = = 30\n");
    let loaded = load_koema_comp(&dir, &in_force);
    assert_eq!(loaded.config, in_force);
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!((&loaded.errors[0].file, loaded.errors[0].line), (&file, Some(3)));
    assert!(
        loaded.errors[0]
            .reason
            .starts_with("o arquivo não é TOML válido:"),
        "{:?}",
        loaded.errors
    );
}

/// The strip shows the reason to the user, in Portuguese.
#[test]
fn a_syntax_error_says_what_is_wrong_in_portuguese() {
    let dir = config_dir("koema-comp-syntax-words");
    let file = dir.join("koema-comp.toml");
    for (text, line, detail) in [
        (
            "[keyboard]\nrepeat_rate = 30\nrepeat_rate = 40\n",
            3,
            "chave repetida",
        ),
        ("[keyboard\nrepeat_rate = 30\n", 1, "falta o ] da tabela"),
        ("[keyboard]\nrepeat_rate =\n", 2, "chave sem valor"),
        (
            "[keyboard]\nlayout = br\n",
            2,
            "valor inválido (um texto vai entre aspas)",
        ),
        ("a = 1x\n", 1, "valor inválido (um texto vai entre aspas)"),
        ("a = \"x\n", 1, "texto entre aspas inválido"),
        ("a b = 1\n", 1, "chave sem valor"),
        ("[keyboard]\nrepeat_rate = = 30\n", 2, "um = a mais"),
        (
            "a = [\"x\" \"y\"]\n",
            1,
            "falta uma vírgula entre os itens da lista",
        ),
        ("a = [1, 2\n", 1, "falta o ] da lista"),
        ("a = { b = 1\n", 1, "falta o } da tabela"),
    ] {
        write(&file, text);
        let loaded = load_koema_comp(&dir, &KoemaComp::default());
        let error = &loaded.errors[0];
        assert_eq!(
            (error.line, error.reason.as_str()),
            (
                Some(line),
                format!("o arquivo não é TOML válido: {detail}").as_str()
            ),
            "{text:?}"
        );
    }
}

#[test]
fn a_syntax_error_the_library_has_no_words_for_is_still_portuguese() {
    let dir = config_dir("koema-comp-syntax-unworded");
    write(&dir.join("koema-comp.toml"), "a = 0X1\n");
    let loaded = load_koema_comp(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors[0].reason, "o arquivo não é TOML válido");
}

#[test]
fn a_binary_or_enormous_file_is_an_error_and_changes_nothing() {
    let dir = config_dir("koema-comp-binary");
    let file = dir.join("koema-comp.toml");
    let in_force = keyboard(900, 5);
    std::fs::write(&file, [0xff, 0xfe, 0x00, 0x9f, 0x80, 0x00]).unwrap();
    let loaded = load_koema_comp(&dir, &in_force);
    assert_eq!(loaded.config, in_force);
    assert_eq!((loaded.errors.len(), loaded.errors[0].line), (1, None));

    // valid TOML, but more than a configuration ever needs
    let huge = "# padding\n".repeat(200_000);
    write(&file, &huge);
    let loaded = load_koema_comp(&dir, &in_force);
    assert_eq!(loaded.config, in_force);
    assert_eq!(loaded.errors.len(), 1);
    assert!(
        loaded.errors[0].reason.contains("grande demais"),
        "{:?}",
        loaded.errors
    );
}

/// The example file that goes with the code, `crates/koema-config/example/koema-comp.toml`.
fn example_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("example/koema-comp.toml")
}

#[test]
fn the_example_file_is_the_models_and_reads_as_the_defaults() {
    let generated = koema_config::example::<KoemaComp>();
    // UPDATE_EXAMPLE=1 writes it again after a key is added or changed
    if std::env::var_os("UPDATE_EXAMPLE").is_some() {
        write(&example_file(), &generated);
    }
    assert_eq!(
        read(&example_file()),
        generated,
        "the example file is out of date: run this test with UPDATE_EXAMPLE=1"
    );
    // review, item 20: the real session's shortcuts, the one the file is for
    for key in [
        "[keyboard]",
        "repeat_delay = 200",
        "repeat_rate = 25",
        "remove_workspace = \"Mod+Ctrl+F4\"",
        "start_menu = \"\"",
    ] {
        assert!(generated.contains(key), "{key} in\n{generated}");
    }

    let dir = config_dir("koema-comp-example");
    std::fs::copy(example_file(), dir.join("koema-comp.toml")).unwrap();
    let mut in_force = keyboard(900, 5);
    in_force.shortcuts.modifier = koema_config::shortcuts::Modifier::Super;
    let loaded = load_koema_comp(&dir, &in_force);
    assert_eq!(loaded.config, KoemaComp::for_example());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
}

#[test]
fn a_change_keeps_comments_order_and_unknown_keys() {
    let dir = config_dir("set-keeps");
    let file = dir.join("koema-comp.toml");
    let by_hand = "# my keyboard\n\
                   [keyboard]\n\
                   repeat_rate = 30 # fast\n\
                   layout_of_the_future = \"br\"\n\
                   \n\
                   # one day\n\
                   [island]\n\
                   size = 3\n";
    write(&file, by_hand);
    set(&file, &["keyboard", "repeat_rate"], Some(value(45))).unwrap();
    set(&file, &["keyboard", "repeat_delay"], Some(value(350))).unwrap();
    assert_eq!(
        read(&file),
        "# my keyboard\n\
         [keyboard]\n\
         repeat_rate = 45 # fast\n\
         layout_of_the_future = \"br\"\n\
         repeat_delay = 350\n\
         \n\
         # one day\n\
         [island]\n\
         size = 3\n"
    );
    assert_eq!(
        load_koema_comp(&dir, &KoemaComp::default()).config,
        keyboard(350, 45)
    );
    assert!(!dir.join("koema-comp.toml.new").exists());
}

#[test]
fn taking_a_key_out_brings_back_its_default() {
    let dir = config_dir("set-remove");
    let file = dir.join("koema-comp.toml");
    write(&file, "[keyboard]\nrepeat_delay = 500\nrepeat_rate = 30\n");
    set(&file, &["keyboard", "repeat_rate"], None).unwrap();
    assert_eq!(read(&file), "[keyboard]\nrepeat_delay = 500\n");
    assert_eq!(
        load_koema_comp(&dir, &KoemaComp::default()).config,
        keyboard(500, 25)
    );
    // taking out what is not there changes nothing
    set(&file, &["keyboard", "repeat_rate"], None).unwrap();
    set(&file, &["mouse", "speed"], None).unwrap();
    assert_eq!(read(&file), "[keyboard]\nrepeat_delay = 500\n");
}

#[test]
fn taking_a_key_out_keeps_the_comments_above_it_and_the_keys_beside_it() {
    let dir = config_dir("set-remove-comments");
    let file = dir.join("koema-comp.toml");
    // the file's first comment is part of the first key for TOML
    write(
        &file,
        "# meu teclado\n\n# devagar\nkeyboard.repeat_delay = 500 # ms\n[mouse]\nspeed = 1\n",
    );
    set(&file, &["keyboard", "repeat_delay"], None).unwrap();
    assert_eq!(read(&file), "# meu teclado\n\n# devagar\n[mouse]\nspeed = 1\n");
    // in an inline table only the key goes
    write(
        &file,
        "# meu teclado\nkeyboard = { repeat_delay = 500, repeat_rate = 30 }\n",
    );
    set(&file, &["keyboard", "repeat_delay"], None).unwrap();
    assert_eq!(read(&file), "# meu teclado\nkeyboard = { repeat_rate = 30 }\n");
}

#[test]
fn a_change_makes_the_file_and_its_folder_when_there_are_none() {
    let dir = config_dir("set-new").join("koema");
    let file = dir.join("koema-comp.toml");
    set(&file, &["keyboard", "repeat_rate"], Some(value(50))).unwrap();
    assert_eq!(read(&file), "[keyboard]\nrepeat_rate = 50\n");
    assert_eq!(
        load_koema_comp(&dir, &KoemaComp::default()).config,
        keyboard(200, 50)
    );
}

#[test]
fn a_file_with_a_syntax_error_is_never_overwritten() {
    let dir = config_dir("set-broken");
    let file = dir.join("koema-comp.toml");
    let broken = "[keyboard]\nrepeat_rate = = 30\n";
    write(&file, broken);
    let error = set(&file, &["keyboard", "repeat_rate"], Some(value(45))).unwrap_err();
    assert_eq!((&error.file, error.line), (&file, Some(2)));
    assert_eq!(read(&file), broken);
    assert!(!dir.join("koema-comp.toml.new").exists());
}

#[test]
fn a_change_to_a_linked_file_writes_where_the_link_points() {
    let dir = config_dir("set-link");
    let kept = dir.join("dotfiles-koema-comp.toml");
    write(&kept, "[keyboard]\nrepeat_rate = 30\n");
    let file = dir.join("koema-comp.toml");
    std::os::unix::fs::symlink(&kept, &file).unwrap();
    set(&file, &["keyboard", "repeat_rate"], Some(value(45))).unwrap();
    assert!(file.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(read(&kept), "[keyboard]\nrepeat_rate = 45\n");
}

#[test]
fn an_error_reads_file_line_and_reason() {
    let error = FileError {
        file: "/home/ana/.config/koema/koema-comp.toml".into(),
        line: Some(3),
        reason: "repeat_rate: precisa ser um número inteiro de 1 a 100".into(),
    };
    assert_eq!(
        error.to_string(),
        "/home/ana/.config/koema/koema-comp.toml:3: repeat_rate: precisa ser um número inteiro de 1 a 100"
    );
}

/// The settings saved while Koema Comp was called koemaWM: read and written where they are until the
/// compositor gives the file its new name, and never over a file that has it.
#[test]
fn the_settings_under_the_old_name_count_until_the_compositor_renames_the_file() {
    use koema_config::{file_in, koema_comp::rename_old_file};
    let dir = config_dir("koema-comp-old-name");
    let (old, new) = (dir.join("koemawm.toml"), dir.join("koema-comp.toml"));
    let rate = |dir: &Path| load(dir, &KoemaComp::default()).config.keyboard.repeat_rate;
    let of = |rate: u32| format!("# meu\n[keyboard]\nrepeat_rate = {rate}\n");
    // neither: the new name
    assert_eq!(file_in(&dir, "koema-comp.toml"), new);
    rename_old_file(&dir).unwrap();
    assert!(!new.exists());

    // only the old one: read, and changed where it is, as a session open since before reads it
    write(&old, &of(31));
    assert_eq!(rate(&dir), 31);
    set(&file_in(&dir, "koema-comp.toml"), &["keyboard", "repeat_rate"], Some(value(32))).unwrap();
    assert_eq!((read(&old), new.exists()), (of(32), false));
    assert_eq!(file_in(&dir, "appearance.toml"), dir.join("appearance.toml"));

    // the compositor, as the session starts
    rename_old_file(&dir).unwrap();
    assert_eq!((read(&new), old.exists()), (of(32), false));
    assert_eq!(rate(&dir), 32);

    // one of each name: the new one counts, and the old one is left as it is
    write(&old, &of(40));
    rename_old_file(&dir).unwrap();
    assert_eq!((read(&new), read(&old), rate(&dir)), (of(32), of(40), 32));

    // a link of the dotfiles is renamed as a link
    let kept = dir.join("dotfiles-koemawm.toml");
    std::fs::remove_file(&new).unwrap();
    std::fs::rename(&old, &kept).unwrap();
    std::os::unix::fs::symlink(&kept, &old).unwrap();
    rename_old_file(&dir).unwrap();
    assert_eq!((std::fs::read_link(&new).unwrap(), rate(&dir)), (kept, 40));
}
