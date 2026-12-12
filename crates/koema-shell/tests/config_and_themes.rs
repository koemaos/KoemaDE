//! "Configuração e Temas": the configuration, Tema and pinned files go in, the Tema in force,
//! the pinned apps or the error with file, line and reason comes out. No window, graphical
//! session or D-Bus: GTK only
//! parses CSS here. Each case gets its own directory standing for `~/.config/koema/`.
//!
//! GTK must stay on one thread, so every case that reaches its CSS parser runs from the one
//! `#[test]` below.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use koema_config::FileError;
use koema_config::{
    appearance::{ColorScheme, Mode, Wallpaper},
    shell::Clock,
};
use koema_shell::{
    pinned,
    theme::{self, Blur, ELEMENTS, Glass, StartSymbol, Themes},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    dir
}

/// A built-in Tema as written in the repository.
fn builtin_file(file: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("themes").join(file)).unwrap()
}

/// A built-in Tema as it goes to GTK: the built-ins put each `-koema-` declaration on a line of
/// its own, which goes as spaces.
fn builtin(file: &str) -> String {
    builtin_file(file)
        .split('\n')
        .map(|line| match line.trim_start().starts_with("-koema-") {
            true => " ".repeat(line.len()),
            false => line.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

#[test]
fn configuration_and_themes() {
    with_no_configuration_koema_escuro_is_in_force();
    the_configuration_chooses_a_builtin_by_its_name();
    the_builtins_pass_the_engine_without_error();
    the_configuration_chooses_a_users_file_in_themes_or_by_its_path();
    saving_the_same_tema_again_changes_nothing();
    a_tema_with_an_error_does_not_replace_the_one_in_force();
    a_broken_tema_at_startup_leaves_koema_escuro_in_force();
    a_configuration_with_an_error_keeps_the_tema_in_force();
    a_binary_or_enormous_configuration_keeps_the_tema_in_force();
    a_missing_tema_file_is_an_error_without_a_line();
    the_files_to_watch_are_the_configuration_and_the_chosen_tema();
    the_koema_properties_leave_the_css_and_declare_the_elements_blur();
    a_koema_property_changed_to_the_same_length_is_a_change();
    a_tema_without_blur_declares_none();
    the_general_strength_multiplies_the_temas_and_zero_turns_the_desfoque_off();
    a_koema_property_koema_shell_cannot_place_is_an_error();
    glass_on_alone_turns_the_glass_on_with_the_defaults();
    the_glass_properties_declare_each_part();
    the_general_strength_leaves_the_glass_without_blur();
    the_tema_in_force_chooses_the_start_buttons_symbol();
    without_a_chosen_tema_light_or_dark_chooses_the_builtin();
    a_chosen_tema_stays_in_light_and_in_dark();
    a_broken_appearance_keeps_the_scheme_and_the_rest_still_applies();
    the_clock_format_follows_the_file_and_a_wrong_one_keeps_it();
    a_tema_is_read_without_being_put_in_force();
    the_temas_are_the_builtins_then_the_css_files_of_the_folder();
    a_scoped_tema_styles_only_inside_its_scope();
    the_builtins_scoped_pass_the_engine_without_error();
}

/// The Painel de Configurações reads each Tema for its sample and its
/// error, as the shell would, and none of them goes in force.
fn a_tema_is_read_without_being_put_in_force() {
    let dir = config_dir("read");
    let mut themes = Themes::new(dir.clone());
    themes.reload().unwrap();
    write(
        &dir.join("themes/mine.css"),
        ".taskbar {\n  min-height: 40px;\n  -koema-blur-strength: 1;\n}\n",
    );
    write(
        &dir.join("themes/broken.css"),
        ".taskbar {\n  color: notacolor;\n}\n",
    );

    let mine = theme::read(&dir, "mine.css").unwrap();
    assert_eq!(
        mine.css,
        ".taskbar {\n  min-height: 40px;\n                          \n}\n"
    );
    assert_eq!(mine.start_symbol, StartSymbol::Builtin(theme::BUILTIN[0].2));
    let claro = theme::read(&dir, "Koema Claro").unwrap();
    assert_eq!(claro.css, builtin("koema-claro.css"));
    assert_eq!(claro.start_symbol, StartSymbol::Builtin(theme::BUILTIN[1].2));
    let errors = theme::read(&dir, "broken.css").unwrap_err();
    assert_eq!(
        (&errors[0].file, errors[0].line),
        (&dir.join("themes/broken.css"), Some(2))
    );
    let errors = theme::read(&dir, "gone.css").unwrap_err();
    assert_eq!(
        (&errors[0].file, errors[0].line),
        (&dir.join("themes/gone.css"), None)
    );

    assert_eq!(themes.css(), builtin("koema-escuro.css"), "none of them in force");
    assert_eq!(themes.reload(), Ok(false));
}

fn the_temas_are_the_builtins_then_the_css_files_of_the_folder() {
    let dir = config_dir("list");
    let builtins = ["Koema Escuro", "Koema Claro"];
    std::fs::remove_dir(dir.join("themes")).unwrap();
    assert_eq!(theme::list(&dir), builtins, "no folder: the built-ins alone");
    std::fs::create_dir_all(dir.join("themes/icons")).unwrap();
    for file in [
        "zeta.css",
        "Alfa.css",
        "notas.txt",
        "icons/start.svg",
        "icons/inside.css",
    ] {
        write(&dir.join("themes").join(file), "");
    }
    assert_eq!(
        theme::list(&dir),
        ["Koema Escuro", "Koema Claro", "Alfa.css", "zeta.css"],
        "the CSS files right in the folder, by name"
    );
}

fn a_scoped_tema_styles_only_inside_its_scope() {
    let css = "/* meu Tema */\n@define-color fundo rgb(1, 2, 3);\n.taskbar, .start-menu > list:not(.a, .b) {\n  color: red;\n}\n\nbutton:hover,\n* { color: blue; }\n@media (prefers-color-scheme: dark) { label { color: white; } }\n";
    assert_eq!(
        theme::scoped(css, ".amostra"),
        "/* meu Tema */\n@define-color fundo rgb(1, 2, 3);\n.amostra .taskbar, .amostra .start-menu > list:not(.a, .b) {\n  color: red;\n}\n\n.amostra button:hover, .amostra * { color: blue; }\n@media (prefers-color-scheme: dark) { label { color: white; } }\n"
    );
}

/// The built-ins as they go to GTK, scoped, are still CSS GTK takes without error.
fn the_builtins_scoped_pass_the_engine_without_error() {
    let dir = config_dir("scoped");
    for (name, _, _) in theme::BUILTIN {
        let css = theme::read(&dir, name).unwrap().css;
        write(&dir.join("themes/scoped.css"), &theme::scoped(&css, ".amostra"));
        assert!(theme::read(&dir, "scoped.css").is_ok(), "{name}");
    }
}

fn the_clock_format_follows_the_file_and_a_wrong_one_keeps_it() {
    let dir = config_dir("clock");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(false));
    assert_eq!(themes.clock(), Clock::Hours24Date);
    write(&dir.join("shell.toml"), "clock = \"12h\"\n");
    assert_eq!(themes.reload(), Ok(false), "the Tema did not change");
    assert_eq!(themes.clock(), Clock::Hours12);
    write(&dir.join("shell.toml"), "clock = \"13h\"\n");
    assert_eq!(themes.reload().unwrap_err().len(), 1);
    assert_eq!(themes.clock(), Clock::Hours12, "kept in force");
}

fn without_a_chosen_tema_light_or_dark_chooses_the_builtin() {
    let dir = config_dir("scheme");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.color_scheme(), ColorScheme::Dark, "dark without the file");

    write(&dir.join("appearance.toml"), "color_scheme = \"light\"\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.css(), builtin("koema-claro.css"));
    assert_eq!(themes.color_scheme(), ColorScheme::Light);

    // an empty key, as the example file has it, is no Tema chosen
    write(&dir.join("shell.toml"), "theme = \"\"\n");
    write(&dir.join("appearance.toml"), "color_scheme = \"dark\"\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.css(), builtin("koema-escuro.css"));
    assert_eq!(themes.color_scheme(), ColorScheme::Dark);
}

#[test]
fn the_wallpaper_is_read_with_light_or_dark_and_a_wrong_key_keeps_its_value() {
    let dir = config_dir("wallpaper");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(
        themes.wallpaper(),
        &Wallpaper::default(),
        "the Plumagem without the file"
    );

    write(
        &dir.join("appearance.toml"),
        "[wallpaper]\nimage = \"praia.jpg\"\nmode = \"fit\"\ncolor = \"#000000\"\n",
    );
    assert_eq!(themes.reload(), Ok(false), "the Tema did not change");
    let chosen = Wallpaper {
        image: Some("praia.jpg".into()),
        mode: Mode::Fit,
        color: [0, 0, 0],
    };
    assert_eq!(themes.wallpaper(), &chosen);
    assert!(themes.watched().contains(&dir.join("appearance.toml")));

    write(
        &dir.join("appearance.toml"),
        "[wallpaper]\nimage = \"serra.png\"\nmode = \"esticar\"\ncolor = \"#000000\"\n",
    );
    let errors = themes.reload().unwrap_err();
    assert_eq!((errors.len(), errors[0].line), (1, Some(3)));
    assert_eq!(
        themes.wallpaper(),
        &Wallpaper {
            image: Some("serra.png".into()),
            ..chosen
        },
        "the mode in force stays, the rest applies"
    );
}

fn a_chosen_tema_stays_in_light_and_in_dark() {
    let dir = config_dir("scheme-fixed");
    // a built-in's name is a choice too
    write(&dir.join("shell.toml"), "theme = \"Koema Escuro\"\n");
    write(&dir.join("appearance.toml"), "color_scheme = \"light\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(false));
    assert_eq!(themes.css(), builtin("koema-escuro.css"));
    assert_eq!(
        themes.color_scheme(),
        ColorScheme::Light,
        "the scheme still goes to the Moldura and the apps"
    );

    write(&dir.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    assert_eq!(themes.reload(), Ok(true));
    let mine = themes.css().to_owned();
    write(&dir.join("appearance.toml"), "color_scheme = \"dark\"\n");
    assert_eq!(themes.reload(), Ok(false));
    assert_eq!(themes.css(), mine);
    assert_eq!(themes.color_scheme(), ColorScheme::Dark);
}

fn a_broken_appearance_keeps_the_scheme_and_the_rest_still_applies() {
    let dir = config_dir("scheme-broken");
    let appearance = dir.join("appearance.toml");
    write(&appearance, "color_scheme = \"light\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));

    write(&appearance, "color_scheme = \"escuro\"\n");
    let errors = themes.reload().unwrap_err();
    assert_eq!(
        errors.iter().map(|e| (&e.file, e.line)).collect::<Vec<_>>(),
        [(&appearance, Some(1))]
    );
    assert_eq!(themes.color_scheme(), ColorScheme::Light);
    assert_eq!(themes.css(), builtin("koema-claro.css"));

    // shell.toml saved meanwhile is put in force, the error still reported
    write(&dir.join("shell.toml"), "theme = \"Koema Escuro\"\n");
    assert!(themes.reload().is_err());
    assert_eq!(themes.css(), builtin("koema-escuro.css"));

    write(&appearance, "color_scheme = \"dark\"\n");
    assert_eq!(
        themes.reload(),
        Ok(false),
        "fixed: no error, nothing else to change"
    );
}

fn with_no_configuration_koema_escuro_is_in_force() {
    let dir = config_dir("none");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.css(), builtin("koema-escuro.css"));
    assert_eq!(themes.reload(), Ok(false), "nothing to change");

    write(&dir.join("shell.toml"), "# no theme chosen\n");
    assert_eq!(themes.reload(), Ok(false), "a configuration without the key");
    assert_eq!(themes.css(), builtin("koema-escuro.css"));
}

fn the_configuration_chooses_a_builtin_by_its_name() {
    let dir = config_dir("builtin");
    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.css(), builtin("koema-claro.css"));

    write(&dir.join("shell.toml"), "theme = \"Koema Escuro\"\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.css(), builtin("koema-escuro.css"));
}

fn the_builtins_pass_the_engine_without_error() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let dir = config_dir("builtins");
        write(&dir.join("themes/copy.css"), &builtin_file(file));
        write(&dir.join("shell.toml"), "theme = \"copy.css\"\n");
        let mut themes = Themes::new(dir);
        let reloaded = themes.reload();
        assert!(reloaded.is_ok(), "{file}: {reloaded:?}");
        assert_eq!(themes.css(), builtin(file));
        assert_ne!(themes.css(), builtin_file(file), "{file} declares its Desfoque");
        // Vidro Líquido over the Desfoque of before, its refraction raised
        // to show under the Tema's background, and a shadow on what floats only
        let floating = Glass {
            refraction: 1.0,
            ..Glass::default()
        };
        assert_eq!(
            themes.blur("taskbar"),
            Some(Blur {
                strength: 0.375,
                corner_radius: 0,
                glass: Some(Glass {
                    shadow: 0.0,
                    ..floating
                })
            }),
            "{file}: the bar's glass, 3 of koemaWM's steps of Desfoque as before the Temas, no shadow"
        );
        for (element, what) in [
            ("calendar-panel", "the calendar Painel's"),
            ("start-menu", "the Menu Iniciar's"),
            ("island", "the Ilha's"),
        ] {
            assert_eq!(
                themes.blur(element),
                Some(Blur {
                    strength: 0.375,
                    corner_radius: 12,
                    glass: Some(floating)
                }),
                "{file}: {what} glass, behind its rounded corners, with its shadow"
            );
        }
    }
}

fn the_configuration_chooses_a_users_file_in_themes_or_by_its_path() {
    let dir = config_dir("user");
    let mine = ".taskbar { min-height: 40px; }\n";
    write(&dir.join("themes/mine.css"), mine);
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true), "a name in ~/.config/koema/themes/");
    assert_eq!(themes.css(), mine);

    let elsewhere = dir.join("elsewhere.css");
    let other = ".taskbar { min-height: 56px; }\n";
    write(&elsewhere, other);
    write(
        &dir.join("shell.toml"),
        &format!("theme = {:?}\n", elsewhere.display().to_string()),
    );
    assert_eq!(themes.reload(), Ok(true), "an absolute path");
    assert_eq!(themes.css(), other);
}

fn saving_the_same_tema_again_changes_nothing() {
    let dir = config_dir("same");
    write(&dir.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));
    write(&dir.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n");
    assert_eq!(themes.reload(), Ok(false));
}

fn a_tema_with_an_error_does_not_replace_the_one_in_force() {
    let dir = config_dir("error");
    let tema = dir.join("themes/mine.css");
    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));

    write(&tema, ".taskbar {\n  min-height: 40px;\n  color: notacolor;\n}\n");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    let errors = themes.reload().unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!((&errors[0].file, errors[0].line), (&tema, Some(3)));
    assert!(errors[0].reason.contains("notacolor"), "{errors:?}");
    assert_eq!(
        themes.css(),
        builtin("koema-claro.css"),
        "Koema Claro stays, not even partly replaced"
    );

    write(&tema, ".taskbar {\n  min-height: 40px;\n  color: red;\n}\n");
    assert_eq!(themes.reload(), Ok(true), "once fixed it applies");
}

fn a_broken_tema_at_startup_leaves_koema_escuro_in_force() {
    let dir = config_dir("startup");
    write(&dir.join("themes/mine.css"), ".taskbar { foo: 1; }\n");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    let mut themes = Themes::new(dir.clone());
    let errors = themes.reload().unwrap_err();
    assert_eq!(errors[0].line, Some(1), "{errors:?}");
    assert!(errors[0].reason.contains("foo"), "{errors:?}");
    assert_eq!(themes.css(), builtin("koema-escuro.css"));
}

fn a_configuration_with_an_error_keeps_the_tema_in_force() {
    let dir = config_dir("bad-config");
    let config = dir.join("shell.toml");
    write(&config, "theme = \"Koema Claro\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));

    write(&config, "# chosen by hand\ntheme = Koema Escuro\n");
    let errors = themes.reload().unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!((&errors[0].file, errors[0].line), (&config, Some(2)));
    assert!(!errors[0].reason.is_empty());
    assert_eq!(themes.css(), builtin("koema-claro.css"));

    write(&config, "theme = 3\n");
    let errors = themes.reload().unwrap_err();
    assert_eq!(
        (&errors[0].file, errors[0].line),
        (&config, Some(1)),
        "{errors:?}"
    );
}

fn a_binary_or_enormous_configuration_keeps_the_tema_in_force() {
    let dir = config_dir("garbage-config");
    let config = dir.join("shell.toml");
    write(&config, "theme = \"Koema Claro\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));

    let enormous = format!("theme = \"Koema Escuro\"\n{}", "# padding\n".repeat(200_000));
    for bytes in [
        &[0x7f, b'E', b'L', b'F', 0xff, 0x00, 0x9f][..],
        enormous.as_bytes(),
    ] {
        std::fs::write(&config, bytes).unwrap();
        let errors = themes.reload().unwrap_err();
        assert_eq!(
            (errors.len(), &errors[0].file, errors[0].line),
            (1, &config, None)
        );
        assert_eq!(themes.css(), builtin("koema-claro.css"));
    }
}

fn a_missing_tema_file_is_an_error_without_a_line() {
    let dir = config_dir("missing");
    write(&dir.join("shell.toml"), "theme = \"gone.css\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(
        themes
            .reload()
            .map_err(|errors| errors.iter().map(|e| (e.file.clone(), e.line)).collect()),
        Err::<bool, Vec<_>>(vec![(dir.join("themes/gone.css"), None)])
    );
    assert_eq!(themes.css(), builtin("koema-escuro.css"));
}

fn the_files_to_watch_are_the_configuration_and_the_chosen_tema() {
    let dir = config_dir("watched");
    let mut themes = Themes::new(dir.clone());
    let configuration = [dir.join("shell.toml"), dir.join("appearance.toml")];
    assert_eq!(themes.watched(), configuration);

    // watched even when it does not exist yet or has an error: saving it fixed must reload
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    assert!(themes.reload().is_err());
    assert_eq!(
        themes.watched(),
        [
            dir.join("shell.toml"),
            dir.join("appearance.toml"),
            dir.join("themes/mine.css")
        ]
    );

    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    themes.reload().unwrap();
    assert_eq!(themes.watched(), configuration);

    // review, item 10 (story 65): a file that is a link (dotfiles, GNU stow) is saved where it
    // points to, which is watched too
    let dotfiles = dir.with_file_name("config-watched-dotfiles");
    let _ = std::fs::remove_dir_all(&dotfiles);
    std::fs::create_dir_all(&dotfiles).unwrap();
    write(&dotfiles.join("appearance.toml"), "");
    std::os::unix::fs::symlink(dotfiles.join("appearance.toml"), dir.join("appearance.toml")).unwrap();
    let target = std::fs::canonicalize(dotfiles.join("appearance.toml")).unwrap();
    assert!(themes.watched().contains(&dir.join("appearance.toml")));
    assert!(themes.watched().contains(&target), "{:?}", themes.watched());
}

fn the_koema_properties_leave_the_css_and_declare_the_elements_blur() {
    let dir = config_dir("koema-properties");
    write(
        &dir.join("themes/mine.css"),
        concat!(
            "/* -koema-blur-strength: 1; in a comment stays */\n",
            ".taskbar {\n",
            "  min-height: 40px;\n",
            "  -koema-blur-strength: 0.5;\n",
            "  font-family: \"a;b}\", sans-serif;\n",
            "  -koema-blur-corner-radius: 12px; color: red;\n",
            "  /* the last one has no ; */ -koema-blur-strength: .75\n",
            "}\n",
        ),
    );
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(
        themes.css(),
        concat!(
            "/* -koema-blur-strength: 1; in a comment stays */\n",
            ".taskbar {\n",
            "  min-height: 40px;\n",
            "                            \n",
            "  font-family: \"a;b}\", sans-serif;\n",
            "                                   color: red;\n",
            "  /* the last one has no ; */                          \n",
            "}\n",
        ),
        "the rest reaches GTK as written, on the same lines"
    );
    assert_eq!(
        themes.blur("taskbar"),
        Some(Blur {
            strength: 0.75,
            corner_radius: 12,
            glass: None
        }),
        "the last declaration wins"
    );
    assert_eq!(themes.blur("start-menu"), None, "an element no Tema rule names");

    // GTK's errors keep the file's lines
    write(
        &dir.join("themes/mine.css"),
        ".taskbar {\n  -koema-blur-strength: 0.5;\n  min-height: 40px;\n  color: notacolor;\n}\n",
    );
    let errors = themes.reload().unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].line, Some(4), "{errors:?}");
}

fn a_koema_property_changed_to_the_same_length_is_a_change() {
    let dir = config_dir("same-length");
    let tema = dir.join("themes/mine.css");
    write(&tema, ".taskbar { -koema-blur-strength: 0.50; }\n");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));
    write(&tema, ".taskbar { -koema-blur-strength: 0.75; }\n");
    assert_eq!(
        themes.reload(),
        Ok(true),
        "the text for GTK is the same, the Desfoque is not"
    );
    assert_eq!(themes.blur("taskbar").map(|blur| blur.steps()), Some(6));
}

/// `blur_strength` in `shell.toml` multiplies what the Tema declares, and
/// 0 turns the Desfoque off everywhere.
fn the_general_strength_multiplies_the_temas_and_zero_turns_the_desfoque_off() {
    let dir = config_dir("blur-strength");
    write(
        &dir.join("themes/mine.css"),
        ".taskbar { -koema-blur-strength: 0.75; -koema-blur-corner-radius: 12px; }\n\
         .calendar-panel { -koema-blur-strength: 1; }\n",
    );
    let config = dir.join("shell.toml");
    write(&config, "theme = \"mine.css\"\nblur_strength = 0.5\n");
    let mut themes = Themes::new(dir.clone());
    assert!(themes.reload().is_ok());
    let taskbar = themes.blur("taskbar").unwrap();
    assert_eq!((taskbar.steps(), taskbar.corner_radius), (3, 12), "0.75 x 0.5");
    assert_eq!(themes.blur("calendar-panel").map(|blur| blur.steps()), Some(4));

    write(&config, "theme = \"mine.css\"\nblur_strength = 0\n");
    assert!(themes.reload().is_ok());
    assert_eq!(
        ELEMENTS.map(|element| themes.blur(element)),
        [None; ELEMENTS.len()]
    );

    // a built-in too: the Desfoque goes from every element, and the Vidro Líquido of all but
    // the faixa de erros stays, without blur
    write(&config, "blur_strength = 0\n");
    assert!(themes.reload().is_ok());
    assert_eq!(
        ELEMENTS.map(|element| themes
            .blur(element)
            .map(|blur| (blur.steps(), blur.glass.is_some()))),
        [
            Some((0, true)),
            Some((0, true)),
            Some((0, true)),
            Some((0, true)),
            Some((0, true)),
            None,
            Some((0, true))
        ],
        "{ELEMENTS:?}"
    );
    write(&config, "");
    assert!(themes.reload().is_ok());
    assert!(themes.blur("taskbar").is_some(), "back when the key goes");
}

fn a_tema_without_blur_declares_none() {
    let dir = config_dir("no-blur");
    let tema = dir.join("themes/mine.css");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    let mut themes = Themes::new(dir.clone());
    for (css, why) in [
        (".taskbar { min-height: 40px; }\n", "nothing declared"),
        (".taskbar { -koema-blur-strength: 0; }\n", "strength 0"),
        (
            ".taskbar { -koema-blur-strength: 0.05; }\n",
            "less than half a step",
        ),
        (
            ".taskbar { -koema-blur-corner-radius: 8px; }\n",
            "corners without strength",
        ),
    ] {
        write(&tema, css);
        assert!(themes.reload().is_ok(), "{why}");
        assert_eq!(themes.blur("taskbar"), None, "{why}");
    }
}

fn a_koema_property_koema_shell_cannot_place_is_an_error() {
    let dir = config_dir("koema-errors");
    let tema = dir.join("themes/mine.css");
    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    for (css, line, quoted) in [
        (".clock { -koema-blur-strength: 0.5; }\n", 1, ".clock"),
        (
            ".taskbar box {\n  -koema-blur-strength: 0.5;\n}\n",
            2,
            ".taskbar box",
        ),
        ("#taskbar { -koema-blur-strength: 0.5; }\n", 1, "#taskbar"),
        (
            "@media (prefers-color-scheme: dark) {\n  .taskbar {\n    -koema-blur-strength: 0.5;\n  }\n}\n",
            3,
            "-koema-blur-strength",
        ),
        (
            ".taskbar { -koema-blur-strenght: 0.5; }\n",
            1,
            "-koema-blur-strenght",
        ),
        (".taskbar { -koema-blur-strength: 2; }\n", 1, "2"),
        (".taskbar { -koema-blur-strength: forte; }\n", 1, "forte"),
        (".taskbar { -koema-blur-corner-radius: 12; }\n", 1, "12"),
        (".taskbar {\n  -koema-glass: yes;\n}\n", 2, "yes"),
        (
            ".taskbar { -koema-glass: on; -koema-glass-refraction: 1.5; }\n",
            1,
            "1.5",
        ),
        (
            ".taskbar { -koema-glass: on;\n  -koema-glass-rim: -0.1; }\n",
            2,
            "-0.1",
        ),
        (".taskbar { -koema-glass-shadow: forte; }\n", 1, "forte"),
        (".taskbar { -koema-glass-refraction-width: 12; }\n", 1, "12"),
        (".taskbar { -koema-glass-rim-width: 2.5px; }\n", 1, "2.5px"),
        (".taskbar { -koema-glass-shadow-size: -4px; }\n", 1, "-4px"),
        (".taskbar { -koema-glass-rim-color: branco; }\n", 1, "branco"),
        (".taskbar { -koema-glass-shadow-color: @accent; }\n", 1, "@accent"),
        (".taskbar { -koema-glass-tint: red; }\n", 1, "-koema-glass-tint"),
        (".clock { -koema-glass: on; }\n", 1, ".clock"),
    ] {
        write(&tema, css);
        let errors = themes.reload().unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.file == tema && e.line == Some(line) && e.reason.contains(quoted)),
            "{css:?}: {errors:?}"
        );
        assert_eq!(
            themes.css(),
            builtin("koema-claro.css"),
            "{css:?}: Koema Claro stays"
        );
    }
}

/// The Vidro Líquido's defaults, which the built-in Temas and the manual describe.
const DEFAULT_GLASS: Glass = Glass {
    refraction: 0.5,
    refraction_width: 12,
    rim: 0.6,
    rim_width: 3,
    rim_color: 0xffffffff,
    shadow: 0.35,
    shadow_color: 0x000000ff,
    shadow_size: 16,
};

/// `-koema-glass: on` is all a Tema needs, under the Desfoque of the
/// built-in Temas.
fn glass_on_alone_turns_the_glass_on_with_the_defaults() {
    let dir = config_dir("glass-on");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    write(
        &dir.join("themes/mine.css"),
        ".island { -koema-blur-corner-radius: 12px; -koema-glass: on; }\n",
    );
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(
        themes.blur("island"),
        Some(Blur {
            strength: 0.375,
            corner_radius: 12,
            glass: Some(DEFAULT_GLASS)
        })
    );
    assert_eq!(Glass::default(), DEFAULT_GLASS);
    assert!(!themes.css().contains("-koema-"), "{}", themes.css());
}

fn the_glass_properties_declare_each_part() {
    let dir = config_dir("glass-parts");
    let tema = dir.join("themes/mine.css");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    write(
        &tema,
        concat!(
            ".taskbar {\n",
            "  -koema-glass-refraction: 0.25;\n",
            "  -koema-glass: on;\n",
            "  -koema-blur-strength: 0;\n",
            "  -koema-blur-corner-radius: 20px;\n",
            "  -koema-glass-refraction-width: 18px;\n",
            "  -koema-glass-rim: 1;\n",
            "  -koema-glass-rim-width: 0;\n",
            "  -koema-glass-rim-color: rgba(255, 128, 0, 0.5);\n",
            "  -koema-glass-shadow: 0;\n",
            "  -koema-glass-shadow-color: #10203040;\n",
            "  -koema-glass-shadow-size: 40px;\n",
            "}\n",
            ".start-menu { -koema-glass: on; -koema-glass-rim-color: #abc; }\n",
            ".island { -koema-glass: on; -koema-glass-rim-color: black; -koema-glass-shadow-color: #102030; }\n",
            ".config-errors { -koema-glass: on; -koema-glass-rim-color: rgb(1, 2, 3); -koema-glass-shadow-color: white; }\n",
            ".start-menu { -koema-glass-shadow-color: rgba(0,0,0,0); }\n",
            ".calendar-panel { -koema-glass: on; -koema-blur-strength: 0.5; }\n",
            ".calendar-panel { -koema-glass: off; }\n",
        ),
    );
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(
        themes.blur("taskbar"),
        Some(Blur {
            strength: 0.0,
            corner_radius: 20,
            glass: Some(Glass {
                refraction: 0.25,
                refraction_width: 18,
                rim: 1.0,
                rim_width: 0,
                rim_color: 0xff800080,
                shadow: 0.0,
                shadow_color: 0x10203040,
                shadow_size: 40,
            })
        }),
        "each part as declared, before or after -koema-glass: on; a declared strength of 0 is \
         glass without blur"
    );
    assert_eq!(
        themes.blur("start-menu").and_then(|blur| blur.glass),
        Some(Glass {
            rim_color: 0xaabbccff,
            shadow_color: 0x00000000,
            ..DEFAULT_GLASS
        }),
        "over two rules"
    );
    let colors = |element| {
        let glass = themes.blur(element).and_then(|blur| blur.glass).unwrap();
        (glass.rim_color, glass.shadow_color)
    };
    assert_eq!(colors("island"), (0x000000ff, 0x102030ff), "a name, #rrggbb");
    assert_eq!(colors("config-errors"), (0x010203ff, 0xffffffff), "rgb(), a name");
    assert_eq!(
        themes.blur("calendar-panel"),
        Some(Blur {
            strength: 0.5,
            corner_radius: 0,
            glass: None
        }),
        "off leaves the Desfoque"
    );
}

/// `blur_strength` in `shell.toml` multiplies only the Desfoque under the glass: at 0 the glass
/// stays, clear.
fn the_general_strength_leaves_the_glass_without_blur() {
    let dir = config_dir("glass-blur-strength");
    let config = dir.join("shell.toml");
    write(
        &dir.join("themes/mine.css"),
        ".taskbar { -koema-glass: on; -koema-glass-rim: 0.8; }\n\
         .start-menu { -koema-blur-strength: 1; }\n",
    );
    write(&config, "theme = \"mine.css\"\nblur_strength = 0.5\n");
    let mut themes = Themes::new(dir.clone());
    assert!(themes.reload().is_ok());
    let glass = Some(Glass {
        rim: 0.8,
        ..DEFAULT_GLASS
    });
    let taskbar = themes.blur("taskbar").unwrap();
    assert_eq!((taskbar.strength, taskbar.glass), (0.1875, glass));

    write(&config, "theme = \"mine.css\"\nblur_strength = 0\n");
    assert!(themes.reload().is_ok());
    assert_eq!(
        themes.blur("taskbar"),
        Some(Blur {
            strength: 0.0,
            corner_radius: 0,
            glass
        })
    );
    assert_eq!(themes.blur("start-menu"), None, "a Desfoque alone goes");
}

/// What goes to a koemaWM that offers the Vidro Líquido (version 2 of
/// `koema-effects-v1`) and to one that does not (version 1).
#[test]
fn without_the_glass_offered_the_shell_asks_for_its_blur() {
    let glass = Blur {
        strength: 0.375,
        corner_radius: 12,
        glass: Some(Glass::default()),
    };
    assert_eq!(glass.as_offered(true), Some(glass));
    assert_eq!(
        glass.as_offered(false),
        Some(Blur { glass: None, ..glass }),
        "the Desfoque under the glass, the same region, radius and strength"
    );
    let clear = Blur {
        strength: 0.0,
        ..glass
    };
    assert_eq!(clear.as_offered(true), Some(clear), "glass without blur");
    assert_eq!(clear.as_offered(false), None, "nothing to blur");
    let blur = Blur { glass: None, ..glass };
    assert_eq!(
        [blur.as_offered(true), blur.as_offered(false)],
        [Some(blur); 2],
        "a Desfoque alone, either way"
    );
    let none = Blur::default();
    assert_eq!([none.as_offered(true), none.as_offered(false)], [None; 2]);
}

#[test]
fn the_temas_strength_from_0_to_1_is_koemawms_steps_from_0_to_8() {
    for (strength, steps) in [(0.0, 0), (0.06, 0), (0.07, 1), (0.375, 3), (0.5, 4), (1.0, 8)] {
        let blur = Blur {
            strength,
            corner_radius: 0,
            glass: None,
        };
        assert_eq!(blur.steps(), steps, "{strength}");
    }
}

/// Each selector of a built-in Tema with each property it declares, comments left out.
fn declarations(file: &str) -> BTreeSet<(String, String)> {
    let mut css = builtin_file(file);
    while let Some(open) = css.find("/*") {
        let close = open + css[open..].find("*/").unwrap() + 2;
        css.replace_range(open..close, "");
    }
    let mut found = BTreeSet::new();
    for rule in css.split('}').filter(|rule| rule.contains('{')) {
        let (selectors, body) = rule.split_once('{').unwrap();
        for selector in selectors.split(',') {
            let selector = selector.split_whitespace().collect::<Vec<_>>().join(" ");
            for declaration in body.split(';').filter_map(|d| d.split_once(':')) {
                found.insert((selector.clone(), declaration.0.trim().to_owned()));
            }
        }
    }
    found
}

#[test]
fn koema_claro_styles_every_node_koema_escuro_styles_with_the_same_properties() {
    let escuro = declarations("koema-escuro.css");
    let claro = declarations("koema-claro.css");
    assert!(escuro.len() > 50, "{escuro:?}");
    assert_eq!(
        escuro.difference(&claro).collect::<Vec<_>>(),
        Vec::<&(String, String)>::new(),
        "in Koema Escuro only"
    );
    assert_eq!(
        claro.difference(&escuro).collect::<Vec<_>>(),
        Vec::<&(String, String)>::new(),
        "in Koema Claro only"
    );
}

/// The desktop's GTK theme also styles the nodes the Koema Shell builds, at a lower priority
/// than a Tema: what the Tema leaves out shows the desktop's colours. Breeze Dark, for one,
/// paints `list row` and `entry` dark, gives `button` its own background, `button.flat` and
/// `label:backdrop` a light text and `popover modelbutton:backdrop` a dark background: under
/// Koema Claro the Menu Iniciar showed dark text on dark rows.
#[test]
fn the_builtins_colour_every_node_a_desktop_gtk_theme_paints() {
    const PAINTED: [(&str, &str); 14] = [
        (".start-menu-list > row", "background"),
        (".start-menu-search", "background"),
        (".start-menu-search", "color"),
        (".start-menu-search", "border-color"),
        (".calendar-panel button", "background"),
        (".calendar-panel button", "color"),
        (".calendar-panel button", "border-color"),
        // a bar never has the keyboard, so GTK draws it as a window in the background
        (".taskbar-clock", "color"),
        // symbolic icons take the text colour
        (".taskbar-app", "color"),
        (".taskbar-tray-item", "color"),
        (".taskbar-app-menu modelbutton", "background"),
        (".taskbar-tray-menu modelbutton", "background"),
        (".start-menu-app-menu modelbutton", "background"),
        // the Ilha never has the keyboard either
        (".island-clock", "color"),
    ];
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        let missing: Vec<_> = PAINTED
            .iter()
            .filter(|(selector, property)| !declared.contains(&(selector.to_string(), property.to_string())))
            .collect();
        assert_eq!(missing, Vec::<&(&str, &str)>::new(), "{file}");
    }
}

/// The Ilha and its Zonas in both built-in Temas, its Desfoque behind the
/// corners its background has, and every name a Tema styles it by told in Koema Escuro.
#[test]
fn the_builtins_style_the_ilha_and_its_zonas_and_koema_escuro_names_them() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for zone in [".island-left", ".island-center", ".island-right"] {
            assert!(
                declared.iter().any(|(selector, _)| selector == zone),
                "{file} styles {zone}"
            );
        }
        // The glass's rim, drawn by koemaWM in front of the surface, shows
        // any corner of the background other than the one koemaWM is told
        let css = builtin_file(file);
        for element in [".island", ".calendar-panel", ".start-menu"] {
            let rule = &css[css.find(&format!("\n{element} {{")).expect("a rule")..];
            let rule = &rule[..rule.find('}').unwrap()];
            let value = |property: &str| {
                let at = (rule.find(&format!("\n  {property}:")))
                    .unwrap_or_else(|| panic!("{file}: {element} {property}"));
                rule[at + property.len() + 4..]
                    .split(';')
                    .next()
                    .unwrap()
                    .trim()
                    .to_owned()
            };
            assert_eq!(
                value("-koema-blur-corner-radius"),
                value("border-radius"),
                "{file}: {element}'s glass's corners are the background's"
            );
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    for class in [
        ".island ",
        ".island-left",
        ".island-center",
        ".island-right",
        ".island-clock",
    ] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The Ilha's style under every Tema is Koema Escuro's Ilha, rule for rule, opaque as nothing is
/// blurred behind it, and with no `-koema-` property for GTK to refuse.
#[test]
fn the_ilhas_fallback_is_koema_escuros_ilha_made_opaque() {
    let fallback = theme::island_fallback();
    let escuro = builtin_file("koema-escuro.css");
    for rule in [
        ".island {",
        ".island-left,",
        ".island-workspace:checked {",
        ".island-volume:disabled image {",
    ] {
        assert!(escuro.contains(rule) && fallback.contains(rule), "{rule}");
    }
    assert!(
        !fallback.contains("-koema-") && !fallback.contains(".taskbar"),
        "{fallback}"
    );
    assert!(
        fallback
            .trim_end()
            .ends_with(".island { background: rgb(26, 31, 39); }"),
        "{fallback}"
    );
}

/// The Widget of the keyboard layout, a button, painted by both built-in
/// Temas over what a desktop GTK theme gives a button, and named in Koema Escuro.
#[test]
fn the_builtins_style_the_keyboard_layout_widget_and_koema_escuro_names_it() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for property in ["color", "background", "min-height", "padding"] {
            assert!(
                declared.contains(&(".island-keyboard-layout".into(), property.into())),
                "{file} gives .island-keyboard-layout its {property}"
            );
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    assert!(comment.contains(".island-keyboard-layout"));
}

/// The Ilha's title of the active window in both built-in Temas, its text
/// coloured as the Ilha's, which never has the keyboard, and its name told in Koema Escuro.
#[test]
fn the_builtins_style_the_ilhas_window_title_and_koema_escuro_names_it() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let colour = (".island-window-title".to_string(), "color".to_string());
        assert!(declarations(file).contains(&colour), "{file}");
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    assert!(comment.contains(".island-window-title"));
}

#[test]
fn an_error_reads_file_line_and_reason() {
    let error = FileError {
        file: "/home/ana/.config/koema/themes/mine.css".into(),
        line: Some(3),
        reason: "\"notacolor\" is not a valid color name.".into(),
    };
    assert_eq!(
        error.to_string(),
        "/home/ana/.config/koema/themes/mine.css:3: \"notacolor\" is not a valid color name."
    );
}

fn apps(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

#[test]
fn the_pinned_apps_written_read_back_the_same_also_into_a_new_directory() {
    let dir = config_dir("pinned").join("not-yet");
    // an app not installed now keeps its place too
    let written = apps(&["firefox.desktop", "gone.desktop", "org.gnome.Nautilus.desktop"]);
    pinned::write(&dir, &written).unwrap();
    assert_eq!(pinned::read(&dir), Ok(Some(written)));

    pinned::write(&dir, &[]).unwrap();
    assert_eq!(pinned::read(&dir), Ok(Some(vec![])), "none pinned is not no file");
}

#[test]
fn without_the_file_or_its_key_the_default_apps_are_pinned() {
    let dir = config_dir("pinned-none");
    assert_eq!(pinned::read(&dir), Ok(None));
    // as every key: one left out, or taken out by the Painel's reset, is its default
    write(&dir.join(pinned::FILE), "# só um comentário\n");
    assert_eq!(pinned::read(&dir), Ok(None));
    write(&dir.join(pinned::FILE), "apps = []\n");
    assert_eq!(
        pinned::read(&dir),
        Ok(Some(vec![])),
        "none pinned is not the default"
    );
}

/// foot, the terminal koemaWM's shortcut opens, is the one pinned, not the first terminal found.
#[test]
fn the_default_pinned_terminal_is_foot_when_it_is_installed() {
    use gio::prelude::*;
    let dir = config_dir("pinned-foot-first");
    let installed: Vec<gio::AppInfo> = ["aaa-term.desktop", "foot.desktop"]
        .iter()
        .map(|id| {
            let file = dir.join(id);
            let entry = "[Desktop Entry]\nType=Application\nName=T\nExec=true\n\
                         Categories=System;TerminalEmulator;\n";
            write(&file, entry);
            gio_unix::DesktopAppInfo::from_filename(&file).unwrap().upcast()
        })
        .collect();
    let pinned = pinned::default(&installed);
    assert!(pinned.contains(&"foot.desktop".to_owned()), "{pinned:?}");
    assert!(!pinned.contains(&"aaa-term.desktop".to_owned()), "{pinned:?}");
}

#[test]
fn a_pinned_file_with_an_error_reads_file_and_line() {
    let dir = config_dir("pinned-error");
    let file = dir.join(pinned::FILE);
    write(
        &file,
        "# by hand\napps = [\"firefox.desktop\" \"code.desktop\"]\n",
    );
    let error = pinned::read(&dir).unwrap_err();
    assert_eq!((&error.file, error.line), (&file, Some(2)));
    // In Portuguese, for the faixa de erros
    assert_eq!(
        error.reason,
        "o arquivo não é TOML válido: falta uma vírgula entre os itens da lista"
    );

    write(&file, "# by hand\napps = \"firefox.desktop\"\n");
    let error = pinned::read(&dir).unwrap_err();
    assert_eq!(
        (error.line, error.reason.as_str()),
        (Some(2), "um valor não é do tipo esperado")
    );
}

#[test]
fn pinning_starts_from_the_file_as_it_is_now_on_disk() {
    let dir = config_dir("pinned-set");
    let shown = apps(&["firefox.desktop"]);
    // no file: what the bar shows, the default pinned, is the start
    let now = pinned::set(&dir, "code.desktop", true, &shown).unwrap();
    assert_eq!(now, apps(&["firefox.desktop", "code.desktop"]));

    // an edit made outside the shell is kept, not the bar's older list
    pinned::write(&dir, &apps(&["kate.desktop"])).unwrap();
    let now = pinned::set(&dir, "org.gnome.Nautilus.desktop", true, &now).unwrap();
    assert_eq!(now, apps(&["kate.desktop", "org.gnome.Nautilus.desktop"]));
    assert_eq!(pinned::read(&dir), Ok(Some(now.clone())));
    let now = pinned::set(&dir, "kate.desktop", false, &now).unwrap();
    assert_eq!(pinned::read(&dir), Ok(Some(now)));
}

#[test]
fn pinning_keeps_the_pinned_files_comments() {
    let dir = config_dir("pinned-comments");
    let file = dir.join(pinned::FILE);
    write(&file, "# by hand\napps = [\"kate.desktop\"] # mine\n");
    pinned::set(&dir, "code.desktop", true, &[]).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# by hand\napps = [\"kate.desktop\", \"code.desktop\"] # mine\n"
    );
}

#[test]
fn a_pinned_file_with_an_error_is_never_overwritten() {
    let dir = config_dir("pinned-kept");
    let file = dir.join(pinned::FILE);
    let broken = "apps = [\"firefox.desktop\" \"code.desktop\"]\n";
    write(&file, broken);

    let error = pinned::set(&dir, "kate.desktop", true, &[]).unwrap_err();
    assert_eq!(error.file, file);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
    assert!(!dir.join(format!("{}.new", pinned::FILE)).exists());
}

fn the_tema_in_force_chooses_the_start_buttons_symbol() {
    let symbol = |file: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("themes").join(file);
        StartSymbol::Builtin(std::fs::read(path).unwrap().leak())
    };
    let (escuro, claro) = (symbol("koema-escuro-start.svg"), symbol("koema-claro-start.svg"));
    assert_ne!(escuro, claro);
    let dir = config_dir("start-symbol");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.start_symbol(), &escuro, "before the configuration is read");

    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.start_symbol(), &claro);

    // a user's Tema that sets none: Koema Escuro's
    let tema = dir.join("themes/mine.css");
    write(&tema, ".taskbar { min-height: 40px; }\n");
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.start_symbol(), &escuro);

    // one that sets its own, by a path from the Tema's folder or an absolute one
    let css = ".taskbar-start-button {\n  -koema-start-symbol: url(\"icons/start.svg\");\n}\n";
    write(&tema, css);
    assert_eq!(themes.reload(), Ok(true));
    let mine = dir.join("themes/icons/start.svg");
    assert_eq!(themes.start_symbol(), &StartSymbol::File(mine));
    assert!(!themes.css().contains("-koema-"), "GTK never sees it");
    let elsewhere = dir.join("start.svg");
    let css = format!(
        ".taskbar-start-button {{ -koema-start-symbol: url({}); }}\n",
        elsewhere.display()
    );
    write(&tema, &css);
    assert_eq!(themes.reload(), Ok(true));
    let absolute = StartSymbol::File(elsewhere);
    assert_eq!(themes.start_symbol(), &absolute);

    for (css, quoted) in [
        (
            ".taskbar { -koema-start-symbol: url(\"start.svg\"); }\n",
            ".taskbar",
        ),
        (
            ".taskbar-start-button { -koema-start-symbol: start.svg; }\n",
            "start.svg",
        ),
        (".taskbar-start-button { -koema-start-symbol: url(); }\n", "url()"),
    ] {
        write(&tema, css);
        let errors = themes.reload().unwrap_err();
        assert_eq!(errors.len(), 1, "{css}");
        assert_eq!(errors[0].line, Some(1), "{css}");
        assert!(errors[0].reason.ends_with(quoted), "{css}: {}", errors[0].reason);
        assert_eq!(themes.start_symbol(), &absolute, "{css}: the Tema in force stays");
    }
}

/// The Ilha's Áreas de Trabalho in both built-in Temas, the visible one
/// with a look of its own, and their names told in Koema Escuro.
#[test]
fn the_builtins_style_the_ilhas_areas_with_the_visible_one_distinct_and_koema_escuro_names_them() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for (selector, property) in [
            (".island-workspace", "background"),
            (".island-workspace", "color"),
            // the Ilha never has the keyboard: a desktop theme colours a label of such a window
            (".island-workspace label", "color"),
            (".island-workspace:checked", "background"),
            (".island-workspace:checked", "color"),
        ] {
            assert!(
                declared.contains(&(selector.to_owned(), property.to_owned())),
                "{file}: {selector} {{ {property} }}"
            );
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    for class in [".island-workspaces", ".island-workspace:checked"] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The Ilha's media Widget in both built-in Temas, its text coloured as
/// the Ilha's, its buttons painted over what a desktop GTK theme gives a button, a dimmed one
/// with a look of its own, and their names told in Koema Escuro.
#[test]
fn the_builtins_style_the_media_widget_with_its_dimmed_buttons_and_koema_escuro_names_them() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for (selector, property) in [
            (".island-media-title", "color"),
            (".island-media-button", "color"),
            (".island-media-button", "background"),
            (".island-media-button", "min-height"),
            (".island-media-button", "padding"),
            (".island-media-button:disabled", "color"),
        ] {
            assert!(
                declared.contains(&(selector.to_owned(), property.to_owned())),
                "{file}: {selector} {{ {property} }}"
            );
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    for class in [
        ".island-media ",
        ".island-media-title",
        ".island-media-button ",
        ".island-media-button:disabled",
    ] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The Ajustes rápidos and the bar's button for them, painted by both built-in
/// Temas, the glass declared, and their names told in Koema Escuro.
#[test]
fn the_builtins_style_the_ajustes_rapidos_and_koema_escuro_names_them() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for (selector, property) in [
            (".quick-settings", "background"),
            (".quick-settings", "color"),
            (".quick-settings", "padding"),
            (".quick-settings", "-koema-blur-strength"),
            (".quick-settings", "-koema-glass"),
            (".quick-settings scale trough", "background"),
            (".quick-settings scale slider", "background"),
            (".quick-settings-volume:disabled", "opacity"),
            (".taskbar-quick-settings", "color"),
        ] {
            assert!(
                declared.contains(&(selector.into(), property.into())),
                "{file} gives {selector} its {property}"
            );
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    for class in [
        ".quick-settings",
        ".quick-settings-volume",
        ".quick-settings-value",
        ".taskbar-quick-settings",
    ] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The Ilha's button of the Ajustes rápidos and its count of Notificações,
/// buttons both, painted by both built-in Temas over what a desktop GTK theme gives a button.
#[test]
fn the_builtins_style_the_ilhas_two_buttons_that_open_a_painel() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for selector in [".island-quick-settings", ".island-notifications"] {
            for property in ["min-height", "padding", "background", "color"] {
                assert!(
                    declared.contains(&(selector.into(), property.into())),
                    "{file} gives {selector} its {property}"
                );
            }
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    assert!(comment.contains(".island-quick-settings"));
}

/// The Bluetooth, on the Ilha and in the Ajustes rápidos, painted by both
/// built-in Temas, a connected device distinct, and its names told in Koema Escuro.
#[test]
fn the_builtins_style_the_bluetooth_and_koema_escuro_names_it() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        let has = |selector: &str, property: &str| declared.contains(&(selector.into(), property.into()));
        for property in ["min-height", "padding", "background", "color"] {
            assert!(
                has(".island-bluetooth", property),
                "{file} gives the Widget its {property}"
            );
        }
        for (selector, property) in [
            (".island-bluetooth.connected", "color"),
            (".quick-settings-item", "padding"),
            (".quick-settings-item", "background"),
            (".quick-settings-item.connected", "color"),
            (".quick-settings-status", "font-size"),
            (".quick-settings-error", "color"),
            (".quick-settings-bluetooth:disabled", "opacity"),
            (".quick-settings switch", "background"),
            (".quick-settings switch:checked", "background"),
            (".quick-settings switch slider", "background"),
        ] {
            assert!(has(selector, property), "{file} gives {selector} its {property}");
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    for class in [
        ".island-bluetooth",
        ".quick-settings-bluetooth",
        ".quick-settings-status",
        ".quick-settings-item",
        ".quick-settings-error",
    ] {
        assert!(comment.contains(class), "Koema Escuro names {class}");
    }
}

/// The network, on the Ilha and in the Ajustes rápidos, painted by both
/// built-in Temas, an item that takes no click distinct, and its names told in Koema Escuro.
#[test]
fn the_builtins_style_the_network_and_koema_escuro_names_it() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        let has = |selector: &str, property: &str| declared.contains(&(selector.into(), property.into()));
        for property in ["min-height", "padding", "background", "color"] {
            assert!(
                has(".island-network", property),
                "{file} gives the Widget its {property}"
            );
        }
        for selector in [
            ".quick-settings-network:disabled",
            ".quick-settings-item:disabled",
        ] {
            assert!(has(selector, "opacity"), "{file} dims {selector}");
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    for class in [
        ".island-network",
        ".quick-settings-network",
        ".quick-settings-item",
        ".quick-settings-password",
    ] {
        assert!(comment.contains(class), "Koema Escuro names {class}");
    }
}

/// The Ilha's volume Widget, a button, painted by both built-in Temas over
/// what a desktop GTK theme gives a button, muted and without an output each distinct, and its
/// names told in Koema Escuro.
#[test]
fn the_builtins_style_the_volume_widget_with_its_muted_state_and_koema_escuro_names_it() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for (selector, property) in [
            (".island-volume", "color"),
            (".island-volume", "background"),
            (".island-volume", "min-height"),
            (".island-volume", "padding"),
            (".island-volume.muted", "color"),
            (".island-volume:disabled", "opacity"),
        ] {
            assert!(
                declared.contains(&(selector.into(), property.into())),
                "{file} gives {selector} its {property}"
            );
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    for class in [
        ".island-volume",
        ".island-volume.muted",
        ".island-volume:disabled",
    ] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The power menu's buttons, painted by both built-in Temas, one that takes
/// no click distinct, and their names told in Koema Escuro.
#[test]
fn the_builtins_style_the_power_menu_and_koema_escuro_names_it() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        let has = |selector: &str, property: &str| declared.contains(&(selector.into(), property.into()));
        for (selector, property) in [
            (".quick-settings-power-button", "padding"),
            (".quick-settings-power-button", "background"),
            (".quick-settings-power-button:hover", "background"),
            (".quick-settings-power-button:disabled", "opacity"),
            // seen by hand: GTK's grey for a dimmed label is light, lost on the light glass
            (".quick-settings label:disabled", "color"),
        ] {
            assert!(has(selector, property), "{file} gives {selector} its {property}");
        }
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    for class in [
        ".quick-settings-power",
        ".quick-settings-power-button",
        ".quick-settings-confirm",
    ] {
        assert!(comment.contains(class), "Koema Escuro names {class}");
    }
}

/// The brightness's row dims as the volume's does in both built-in Temas,
/// its slider is the one they already paint, and Koema Escuro names it.
#[test]
fn the_builtins_dim_the_brightness_and_koema_escuro_names_it() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        let has = |selector: &str, property: &str| declared.contains(&(selector.into(), property.into()));
        assert!(
            has(".quick-settings-brightness:disabled", "opacity"),
            "{file} dims the row"
        );
        // any scale of the Ajustes rápidos, not the volume's alone
        assert!(
            has(".quick-settings scale trough", "background"),
            "{file} paints the slider"
        );
    }
    let escuro = builtin_file("koema-escuro.css");
    let comment = &escuro[..escuro.find("*/").unwrap()];
    assert!(
        comment.contains(".quick-settings-brightness"),
        "Koema Escuro names the row"
    );
    // And the external monitors' rows
    assert!(
        comment.contains(".quick-settings-monitors"),
        "Koema Escuro names the monitors' rows"
    );
}
