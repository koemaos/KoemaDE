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
    theme::{self, Blur, ELEMENTS, Glass, StartSymbol, Themes, Tone},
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
    the_tone_properties_declare_the_luminosity_and_saturation_of_the_blur();
    the_tema_in_force_chooses_the_start_buttons_symbol();
    without_a_chosen_tema_koema_escuro_is_in_force_whatever_the_old_key_says();
    the_tema_in_force_says_light_or_dark();
    a_tema_with_an_error_has_the_scheme_its_file_declares_and_the_shell_agrees_with_the_rule();
    a_tema_read_has_its_scheme();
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

/// No Tema chosen is Koema Escuro, and the old `color_scheme` of `appearance.toml`, whatever it
/// says, chooses nothing: the Tema is the only control of claro ou escuro.
fn without_a_chosen_tema_koema_escuro_is_in_force_whatever_the_old_key_says() {
    let dir = config_dir("scheme");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.color_scheme(), ColorScheme::Dark, "dark without the file");

    for old in ["\"light\"", "\"escuro\"", "3"] {
        write(&dir.join("appearance.toml"), &format!("color_scheme = {old}\n"));
        assert_eq!(themes.reload(), Ok(false), "{old}: no error, nothing changed");
        assert_eq!(themes.css(), builtin("koema-escuro.css"), "{old}");
        assert_eq!(themes.color_scheme(), ColorScheme::Dark, "{old}");
    }

    // an empty key, as the example file has it, is no Tema chosen
    write(&dir.join("shell.toml"), "theme = \"\"\n");
    assert_eq!(themes.reload(), Ok(false));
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

/// The Tema in force says claro ou escuro: the built-ins by what they are, a file by what it
/// declares, and one that declares nothing is dark.
fn the_tema_in_force_says_light_or_dark() {
    let dir = config_dir("scheme-fixed");
    let mut themes = Themes::new(dir.clone());
    for (theme, scheme) in [
        ("Koema Claro", ColorScheme::Light),
        ("Koema Escuro", ColorScheme::Dark),
        ("Koema Claro", ColorScheme::Light),
    ] {
        write(&dir.join("shell.toml"), &format!("theme = \"{theme}\"\n"));
        let changed = themes.reload().unwrap();
        assert!(changed, "{theme}");
        assert_eq!(themes.color_scheme(), scheme, "{theme}");
    }

    write(
        &dir.join("themes/mine.css"),
        "* {\n  -koema-color-scheme: light;\n}\n.taskbar { min-height: 40px; }\n",
    );
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(
        themes.color_scheme(),
        ColorScheme::Light,
        "what the file declares"
    );
    assert!(
        !themes.css().contains("-koema-color-scheme"),
        "the declaration is not for GTK: {}",
        themes.css()
    );

    // the declaration changed to one of the same length leaves the same CSS for GTK, and is a change
    write(
        &dir.join("themes/mine.css"),
        "* {\n  -koema-color-scheme: dark ;\n}\n.taskbar { min-height: 40px; }\n",
    );
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.color_scheme(), ColorScheme::Dark);

    write(&dir.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n");
    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    assert_eq!(themes.reload(), Ok(true));
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(
        themes.color_scheme(),
        ColorScheme::Dark,
        "a Tema that says nothing is dark, not the one before"
    );
}

/// A Tema with an error does not replace the one in force, but its claro ou escuro is what its
/// file declares all the same, the one rule every reader goes by (`koema_config::shell`): Koema Comp
/// cannot tell an error of CSS, so the Shell could not keep the one before without the two
/// differing. A Tema whose file is not there is dark, for everybody.
fn a_tema_with_an_error_has_the_scheme_its_file_declares_and_the_shell_agrees_with_the_rule() {
    let dir = config_dir("scheme-broken");
    let mut themes = Themes::new(dir.clone());
    let agrees = |themes: &Themes, what: &str| {
        assert_eq!(
            themes.color_scheme(),
            koema_config::shell::chosen_color_scheme(&dir),
            "{what}: the Shell and the rule for everybody else"
        );
    };
    write(&dir.join("shell.toml"), "theme = \"Koema Escuro\"\n");
    assert_eq!(themes.reload(), Ok(false));
    agrees(&themes, "Koema Escuro");

    write(
        &dir.join("themes/mine.css"),
        "* {\n  -koema-color-scheme: light;\n}\n.taskbar { color: notacolor; }\n",
    );
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    assert!(themes.reload().is_err());
    assert_eq!(
        themes.color_scheme(),
        ColorScheme::Light,
        "what the file declares"
    );
    assert_eq!(
        themes.css(),
        builtin("koema-escuro.css"),
        "the look in force stays"
    );
    agrees(&themes, "an error, light");

    write(
        &dir.join("themes/mine.css"),
        "* {\n  -koema-color-scheme: light;\n}\n.taskbar { color: red; }\n",
    );
    assert_eq!(themes.reload(), Ok(true), "fixed");
    assert_eq!(themes.color_scheme(), ColorScheme::Light);
    agrees(&themes, "fixed");

    // a Tema that is not there, or goes wrong while Koema Claro is in force: dark, as for Koema Comp
    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    assert_eq!(themes.reload(), Ok(true));
    write(&dir.join("shell.toml"), "theme = \"gone.css\"\n");
    assert!(themes.reload().is_err());
    assert_eq!(themes.color_scheme(), ColorScheme::Dark, "no file, no light");
    agrees(&themes, "no file");
    write(&dir.join("themes/mine.css"), ".taskbar { color: notacolor; }\n");
    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    assert_eq!(themes.reload(), Ok(true));
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    assert!(themes.reload().is_err());
    assert_eq!(
        themes.color_scheme(),
        ColorScheme::Dark,
        "an error that declares nothing"
    );
    agrees(&themes, "an error, silent");

    // a Tema chosen by a path outside `themes/` is a file the Shell watches, so saving it is read
    let elsewhere = dir.join("elsewhere/mine.css");
    std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    write(&elsewhere, "* { -koema-color-scheme: light; }\n");
    write(
        &dir.join("shell.toml"),
        &format!("theme = \"{}\"\n", elsewhere.display()),
    );
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.color_scheme(), ColorScheme::Light);
    assert!(themes.watched().contains(&elsewhere), "{:?}", themes.watched());
    write(&elsewhere, "* { -koema-color-scheme: dark; }\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.color_scheme(), ColorScheme::Dark);
    agrees(&themes, "outside themes/");

    // a `theme` that is not text is an error of the key, which keeps the value in force for the
    // Shell; for everybody the Tema is the default one, so claro ou escuro is too
    write(&dir.join("shell.toml"), "theme = \"Koema Claro\"\n");
    assert_eq!(themes.reload(), Ok(true));
    write(&dir.join("shell.toml"), "theme = 5\n");
    assert!(themes.reload().is_err());
    agrees(&themes, "a key with an error");
    assert_eq!(themes.color_scheme(), ColorScheme::Dark);
}

/// What the Painel de Configurações and the lock screen read a Tema's claro ou escuro from.
fn a_tema_read_has_its_scheme() {
    let dir = config_dir("scheme-read");
    write(&dir.join("themes/dark.css"), "* { -koema-color-scheme: dark; }\n");
    write(
        &dir.join("themes/light.css"),
        "* { -koema-color-scheme: light; }\n",
    );
    write(&dir.join("themes/silent.css"), ".taskbar { color: red; }\n");
    for (chosen, scheme) in [
        ("Koema Escuro", ColorScheme::Dark),
        ("Koema Claro", ColorScheme::Light),
        ("dark.css", ColorScheme::Dark),
        ("light.css", ColorScheme::Light),
        ("silent.css", ColorScheme::Dark),
    ] {
        assert_eq!(theme::read(&dir, chosen).unwrap().scheme, scheme, "{chosen}");
    }
    // the built-ins say it in their own CSS too, where a copy for a Tema of one's own takes it
    // from, and agree with what koema-config knows them by
    for (i, (name, scheme)) in koema_config::shell::BUILTIN_THEMES.into_iter().enumerate() {
        assert_eq!(theme::BUILTIN[i].0, name);
        let css = builtin_file(["koema-escuro.css", "koema-claro.css"][i]);
        assert_eq!(koema_config::shell::declared_scheme(&css), Some(scheme), "{name}");
    }
    assert_eq!(theme::chosen(""), theme::BUILTIN[0].0);
    assert_eq!(theme::chosen("mine.css"), "mine.css");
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
        // a copy for a Tema of one's own stays the light or the dark one it was
        let scheme = match file {
            "koema-escuro.css" => ColorScheme::Dark,
            _ => ColorScheme::Light,
        };
        assert_eq!(themes.color_scheme(), scheme, "{file}");
        assert_ne!(themes.css(), builtin_file(file), "{file} declares its Desfoque");
        // Vidro Líquido over the Desfoque of before, its refraction raised
        // to show under the Tema's background, a thin ring of light of each element's own
        // intensity, and a shadow on what floats only (the identity's: `sombra` of the scheme,
        // as far as a menu's shadow reaches on what is as large as a menu, less on the small)
        // The Desfoque's tone: the dark Tema pulls what is behind toward the identity's dark
        // `camada` and the light one toward a light one, so the tint (0,72 and 0,78) lies on
        // a surface of the scheme's own luminosity whatever the papel de parede is
        let (shadow, shadow_color, rims, tone) = match file {
            "koema-escuro.css" => (
                0.42,
                0x000000ff,
                [0.40, 0.55, 0.5, 0.5, 0.45],
                Tone {
                    luminance: 0.1,
                    strength: 0.8,
                    saturation: 1.25,
                },
            ),
            _ => (
                0.14,
                0x0b1e36ff,
                [0.4, 0.4, 0.4, 0.4, 0.4],
                Tone {
                    luminance: 0.94,
                    strength: 0.8,
                    saturation: 1.0,
                },
            ),
        };
        let [bar, island, panel, menu, notice] = rims;
        // the light bar's ring is the dark of the text, a hairline at its top: a white one on a
        // light bar over a light papel de parede is not seen, and the bar, with no shadow, would
        // all but vanish at the lower level of quality
        let bar_rim_color = match file {
            "koema-escuro.css" => Glass::default().rim_color,
            _ => 0x1b1f24ff,
        };
        let thin = |rim, shadow_size| Glass {
            refraction: 1.0,
            rim,
            rim_width: 1,
            shadow,
            shadow_color,
            shadow_size,
            ..Glass::default()
        };
        assert_eq!(
            themes.blur("taskbar"),
            Some(Blur {
                strength: 0.375,
                corner_radius: 0,
                glass: Some(Glass {
                    shadow: 0.0,
                    shadow_color: Glass::default().shadow_color,
                    rim_color: bar_rim_color,
                    ..thin(bar, 16)
                }),
                tone
            }),
            "{file}: the bar's glass, 3 of Koema Comp's steps of Desfoque as before the Temas, no shadow"
        );
        // the Menu Iniciar's corners are the identity's menu's, 8; the panels that float, 12; the
        // light Tema gives the Ilha, the Painéis, the Menu Iniciar and the Aviso the bar's dark
        // line, of the same colour and strength, and not the white ring that is not seen on a
        // light papel de parede
        for (element, what, corner_radius, rim, size) in [
            ("calendar-panel", "the calendar Painel's", 12, panel, 16),
            ("quick-settings", "the Ajustes rápidos'", 12, panel, 16),
            ("widget-panel", "a Widget's Painel's", 12, panel, 16),
            ("start-menu", "the Menu Iniciar's", 8, menu, 16),
            ("island", "the Ilha's", 12, island, 12),
            ("notification", "an Aviso's", 12, notice, 12),
        ] {
            assert_eq!(
                themes.blur(element),
                Some(Blur {
                    strength: 0.375,
                    corner_radius,
                    glass: Some(Glass {
                        rim_color: bar_rim_color,
                        ..thin(rim, size)
                    }),
                    tone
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
            glass: None,
            ..Blur::default()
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
        (".taskbar { -koema-blur-luminance: 1.5; }\n", 1, "1.5"),
        (".taskbar {\n  -koema-blur-luminance: escuro;\n}\n", 2, "escuro"),
        (".taskbar { -koema-blur-luminance-strength: -0.1; }\n", 1, "-0.1"),
        (".taskbar { -koema-blur-luminance-strength: 75%; }\n", 1, "75%"),
        (".taskbar { -koema-blur-saturation: 2.5; }\n", 1, "2.5"),
        (".taskbar { -koema-blur-saturation: -1; }\n", 1, "-1"),
        (".taskbar { -koema-blur-saturation: muita; }\n", 1, "muita"),
        (".clock { -koema-blur-saturation: 1.2; }\n", 1, ".clock"),
        ("* { -koema-color-scheme: blue; }\n", 1, "blue"),
        (
            "@media (prefers-color-scheme: dark) {\n  * {\n    -koema-color-scheme: light;\n  }\n}\n",
            3,
            "-koema-color-scheme",
        ),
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
            glass: Some(DEFAULT_GLASS),
            ..Blur::default()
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
            }),
            ..Blur::default()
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
            glass: None,
            ..Blur::default()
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
            glass,
            ..Blur::default()
        })
    );
    assert_eq!(themes.blur("start-menu"), None, "a Desfoque alone goes");
}

/// `-koema-blur-luminance`, `-koema-blur-luminance-strength` and `-koema-blur-saturation` are the
/// Desfoque's tone, for the glass or the Desfoque alone; a Tema that declares none has the tone
/// that changes nothing, and the general strength of `shell.toml` does not touch it.
fn the_tone_properties_declare_the_luminosity_and_saturation_of_the_blur() {
    let dir = config_dir("tone");
    let tema = dir.join("themes/mine.css");
    write(
        &dir.join("shell.toml"),
        "theme = \"mine.css\"\nblur_strength = 0.5\n",
    );
    write(
        &tema,
        concat!(
            ".taskbar {\n",
            "  -koema-glass: on;\n",
            "  -koema-blur-saturation: 1.25;\n",
            "  -koema-blur-luminance: 0.12;\n",
            "  -koema-blur-luminance-strength: 0.75;\n",
            "}\n",
            ".island { -koema-blur-strength: 0.5; -koema-blur-saturation: 2; }\n",
            ".start-menu { -koema-glass: on; -koema-blur-luminance-strength: 1; -koema-blur-saturation: 0; }\n",
            ".start-menu { -koema-blur-saturation: 0.5; }\n",
            ".calendar-panel { -koema-glass: on; }\n",
            ".quick-settings { -koema-blur-luminance: 0.9; -koema-blur-luminance-strength: 0.6; }\n",
        ),
    );
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(true));
    let tone = |element| themes.blur(element).map(|blur| blur.tone);
    assert_eq!(
        tone("taskbar"),
        Some(Tone {
            luminance: 0.12,
            strength: 0.75,
            saturation: 1.25
        }),
        "each part as declared, in any order"
    );
    assert_eq!(
        tone("island"),
        Some(Tone {
            saturation: 2.0,
            ..Tone::default()
        }),
        "what is left out is the default, and 2 is the most"
    );
    assert_eq!(
        tone("start-menu"),
        Some(Tone {
            luminance: 0.5,
            strength: 1.0,
            saturation: 0.5
        }),
        "the last declaration wins"
    );
    assert_eq!(
        tone("calendar-panel"),
        Some(Tone::default()),
        "a Tema without them changes nothing"
    );
    assert_eq!(
        Tone::default().thousandths(),
        (500, 0, 1000),
        "the default asks for no strength and the saturation as it is"
    );
    assert_eq!(
        Tone {
            luminance: 0.12,
            strength: 0.75,
            saturation: 1.25
        }
        .thousandths(),
        (120, 750, 1250)
    );
    assert_eq!(
        themes.blur("quick-settings"),
        None,
        "a tone with no Desfoque or glass to apply to is no Desfoque"
    );
    assert!(!themes.css().contains("-koema-"), "{}", themes.css());
}

/// What goes to a Koema Comp that offers the Vidro Líquido (version 2 of
/// `koema-effects-v1`) and to one that does not (version 1).
#[test]
fn without_the_glass_offered_the_shell_asks_for_its_blur() {
    let glass = Blur {
        strength: 0.375,
        corner_radius: 12,
        glass: Some(Glass::default()),
        ..Blur::default()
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
fn the_temas_strength_from_0_to_1_is_koema_comps_steps_from_0_to_8() {
    for (strength, steps) in [(0.0, 0), (0.06, 0), (0.07, 1), (0.375, 3), (0.5, 4), (1.0, 8)] {
        let blur = Blur {
            strength,
            corner_radius: 0,
            glass: None,
            ..Blur::default()
        };
        assert_eq!(blur.steps(), steps, "{strength}");
    }
}

/// What the rule of `selector` (alone, or one of a list) says for `property` in a built-in Tema,
/// comments left out; the last such rule that says anything wins, as in CSS for rules of the same
/// weight.
fn rule_value(file: &str, selector: &str, property: &str) -> Option<String> {
    let mut css = builtin_file(file);
    while let Some(open) = css.find("/*") {
        let close = open + css[open..].find("*/").unwrap() + 2;
        css.replace_range(open..close, "");
    }
    let mut found = None;
    for rule in css.split('}').filter(|rule| rule.contains('{')) {
        let (selectors, body) = rule.split_once('{').unwrap();
        if !selectors
            .split(',')
            .any(|s| s.split_whitespace().collect::<Vec<_>>().join(" ") == selector)
        {
            continue;
        }
        for declaration in body.split(';').filter_map(|d| d.split_once(':')) {
            if declaration.0.trim() == property {
                found = Some(declaration.1.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        }
    }
    found
}

/// The pixels of a CSS length in a built-in Tema's rule.
fn px(file: &str, selector: &str, property: &str) -> i32 {
    let value =
        rule_value(file, selector, property).unwrap_or_else(|| panic!("{file}: {selector} {property}"));
    value
        .split_whitespace()
        .next()
        .unwrap()
        .trim_end_matches("px")
        .parse()
        .unwrap_or_else(|_| panic!("{file}: {selector} {property} is {value}"))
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
    // the light Tema gives its surfaces the bar's dark line with a ring colour of their own; the dark
    // Tema leaves the engine's white ring as it is, which declaring it would only redraw. The
    // Indicador das teclas has no glass, so its line is a shadow of the light Tema only
    assert_eq!(
        claro
            .difference(&escuro)
            .filter(|(selector, property)| property != "-koema-glass-rim-color"
                && !(selector == ".key-indicator" && property == "box-shadow"))
            .collect::<Vec<_>>(),
        Vec::<&(String, String)>::new(),
        "in Koema Claro only"
    );
}

/// The Aviso, the Indicador das teclas and the alternador de janelas of Koema Claro have the dark
/// line of the Ilha, the Painéis, the Menu Iniciar and the bar: the Aviso the same ring, and the two
/// flat cards, which have no glass, a line of the ring's colour at what the ring's strength comes to
/// on the pixel. Koema Escuro, whose white ring shows on a dark papel de parede, is as it was.
#[test]
fn koema_claro_gives_the_aviso_the_indicator_and_the_switcher_the_dark_line_of_the_ilha() {
    /// A ring of strength 0.4 reaches the pixel as 11 to 14% of its colour: measured on the Ilha,
    /// the Painéis and the Aviso, over the card's own colour, in the pictures of the test session.
    const RING_ON_THE_PIXEL: &str = "0.13";
    let claro = builtin_file("koema-claro.css");
    let colour = declared(&claro, ".island", "-koema-glass-rim-color");
    let strength = declared(&claro, ".island", "-koema-glass-rim");
    let numbers = colour.strip_prefix("rgb(").and_then(|c| c.strip_suffix(')')).unwrap();
    let line = format!("rgba({numbers}, {RING_ON_THE_PIXEL})");
    assert_eq!(
        declared(&claro, ".key-indicator", "box-shadow"),
        format!("inset 0 0 0 1px {line}")
    );
    assert_eq!(declared(&claro, ".window-switcher", "border"), format!("1px solid {line}"));
    assert_eq!(declared(&claro, ".notification", "-koema-glass-rim"), strength);
    assert_eq!(declared(&claro, ".notification", "-koema-glass-rim-color"), colour);

    let escuro = declarations("koema-escuro.css");
    for (selector, property) in [
        (".key-indicator", "box-shadow"),
        (".notification", "-koema-glass-rim-color"),
    ] {
        assert!(
            !escuro.contains(&(selector.into(), property.into())),
            "Koema Escuro has no {property} on {selector}"
        );
    }
    assert_eq!(
        declared(&builtin_file("koema-escuro.css"), ".window-switcher", "border"),
        "1px solid rgb(50, 58, 70)"
    );
}

/// The desktop's GTK theme also styles the nodes the Koema Shell builds, at a lower priority
/// than a Tema: what the Tema leaves out shows the desktop's colours. Breeze Dark, for one,
/// paints `list row` and `entry` dark, gives `button` its own background, `button.flat` and
/// `label:backdrop` a light text and `popover modelbutton:backdrop` a dark background: under
/// Koema Claro the Menu Iniciar showed dark text on dark rows.
#[test]
fn the_builtins_colour_every_node_a_desktop_gtk_theme_paints() {
    const PAINTED: [(&str, &str); 18] = [
        (".start-menu-list > row", "background"),
        (".start-menu-search", "background"),
        (".start-menu-search", "color"),
        (".start-menu-search", "border-color"),
        // the buttons, entries and switch of the Painel do calendário, each by its own class
        (".calendar-day", "background"),
        (".calendar-day", "color"),
        (".calendar-event", "background"),
        (".calendar-event", "color"),
        (".calendar-new", "background"),
        (".calendar-new", "color"),
        (".calendar-entry", "background"),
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
        // The glass's rim, drawn by Koema Comp in front of the surface, shows
        // any corner of the background other than the one Koema Comp is told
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
        ".island-volume.unavailable image {",
        // the title of the media Widget is a button: under a Tema of the user's with no Ilha
        // rules it is not given the height and background GTK gives a button
        ".island-media-title {",
        ".island-media-title.open {",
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

/// foot, the terminal Koema Comp's shortcut opens, is the one pinned, not the first terminal found.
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

// ---- the Menu Iniciar's pinned apps: a key of their own in the same file ----

#[test]
fn the_menu_iniciars_pinned_apps_have_their_own_key_and_none_in_an_old_file() {
    let dir = config_dir("pinned-start");
    assert_eq!(pinned::read_start(&dir), Ok(None), "no file");
    // a file from before the key, as every user has it: the Menu gets its default
    write(&dir.join(pinned::FILE), "apps = [\"firefox.desktop\"]\n");
    assert_eq!(pinned::read_start(&dir), Ok(None));
    assert_eq!(pinned::read(&dir), Ok(Some(apps(&["firefox.desktop"]))));

    write(
        &dir.join(pinned::FILE),
        "apps = [\"firefox.desktop\"]\nstart_apps = [\"foot.desktop\", \"kate.desktop\"]\n",
    );
    assert_eq!(
        pinned::read_start(&dir),
        Ok(Some(apps(&["foot.desktop", "kate.desktop"])))
    );
    assert_eq!(
        pinned::read(&dir),
        Ok(Some(apps(&["firefox.desktop"]))),
        "the bar's apps are its own"
    );
    write(&dir.join(pinned::FILE), "start_apps = []\n");
    assert_eq!(
        pinned::read_start(&dir),
        Ok(Some(vec![])),
        "none pinned is not the default"
    );
    assert_eq!(pinned::read(&dir), Ok(None), "and the bar still has the default");
}

#[test]
fn pinning_to_the_menu_keeps_the_bars_apps_and_the_files_comments_and_the_bar_keeps_the_menus() {
    let dir = config_dir("pinned-start-set");
    let file = dir.join(pinned::FILE);
    write(&file, "# by hand\napps = [\"kate.desktop\"] # the bar\n");
    // no key: the apps the Menu shows stand for it
    let shown = apps(&["foot.desktop"]);
    let now = pinned::set_start(&dir, "code.desktop", true, &shown).unwrap();
    assert_eq!(now, apps(&["foot.desktop", "code.desktop"]));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# by hand\napps = [\"kate.desktop\"] # the bar\nstart_apps = [\"foot.desktop\", \"code.desktop\"]\n"
    );
    assert_eq!(pinned::read(&dir), Ok(Some(apps(&["kate.desktop"]))));

    // the bar pins one: the Menu's key stays
    pinned::set(&dir, "org.gnome.Nautilus.desktop", true, &[]).unwrap();
    assert_eq!(pinned::read_start(&dir), Ok(Some(now.clone())));

    // an edit made outside the shell is kept, not the Menu's older list
    write(&file, "start_apps = [\"kate.desktop\"]\n");
    let now = pinned::set_start(&dir, "org.gnome.Nautilus.desktop", true, &now).unwrap();
    assert_eq!(now, apps(&["kate.desktop", "org.gnome.Nautilus.desktop"]));
    let now = pinned::set_start(&dir, "kate.desktop", false, &now).unwrap();
    assert_eq!(now, apps(&["org.gnome.Nautilus.desktop"]));
    assert_eq!(pinned::read_start(&dir), Ok(Some(now)));
}

#[test]
fn a_pinned_file_with_an_error_is_never_overwritten_by_pinning_to_the_menu() {
    let dir = config_dir("pinned-start-kept");
    let file = dir.join(pinned::FILE);
    let broken = "start_apps = [\"firefox.desktop\" \"code.desktop\"]\n";
    write(&file, broken);
    let error = pinned::set_start(&dir, "kate.desktop", true, &[]).unwrap_err();
    assert_eq!(error.file, file);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

/// What the Menu pins without the key: the bar's, then a text editor, an image viewer and
/// the Painel de Configurações; each only if it is installed.
#[test]
fn the_default_pinned_apps_of_the_menu_are_the_systems_and_the_painel_when_it_is_installed() {
    use gio::prelude::*;
    let dir = config_dir("pinned-start-default");
    let installed = |ids: &[&str]| -> Vec<gio::AppInfo> {
        ids.iter()
            .map(|id| {
                let file = dir.join(id);
                let entry = "[Desktop Entry]\nType=Application\nName=T\nExec=true\n\
                             Categories=System;TerminalEmulator;\n";
                write(&file, entry);
                gio_unix::DesktopAppInfo::from_filename(&file).unwrap().upcast()
            })
            .collect()
    };
    let painel = "org.koema.PainelDeConfiguracoes.desktop";
    let with = pinned::start_default(&installed(&["foot.desktop", painel]));
    assert!(with.contains(&"foot.desktop".to_owned()), "{with:?}");
    assert_eq!(with.last().map(String::as_str), Some(painel), "{with:?}");
    let without = pinned::start_default(&installed(&["foot.desktop"]));
    assert!(!without.contains(&painel.to_owned()), "{without:?}");
    // the Loja: last on the bar, and before the Painel in the Menu
    let loja = "org.koema.Loja.desktop";
    let all = installed(&[loja, "foot.desktop", painel]);
    let (bar, menu) = (pinned::default(&all), pinned::start_default(&all));
    assert_eq!(bar.last().map(String::as_str), Some(loja), "{bar:?}");
    assert!(menu.starts_with(&bar), "{menu:?}");
    assert!(menu.len() <= koema_shell::start_menu::COLUMNS, "more than one row of the grid: {menu:?}");
    assert_eq!(menu.last().map(String::as_str), Some(painel), "{menu:?}");
    assert!(!pinned::default(&installed(&["foot.desktop"])).contains(&loja.to_owned()));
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

/// The Painel a Widget of the Ilha opens, painted by both built-in Temas with the glass of the
/// Ajustes rápidos (the block of the class alone: a `-koema-` property sits nowhere else), the
/// Widget's own state while it is open, and their names told in Koema Escuro.
#[test]
fn the_builtins_style_the_painel_do_widget_with_the_glass_of_the_ajustes_rapidos() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for property in [
            "padding",
            "border-radius",
            "background",
            "color",
            "-koema-blur-strength",
            "-koema-blur-corner-radius",
            "-koema-glass",
            "-koema-glass-rim",
            "-koema-glass-shadow",
        ] {
            assert!(
                declared.contains(&((".widget-panel").into(), property.into())),
                "{file} gives .widget-panel its {property}"
            );
        }
        // what the Painel do Widget draws is what the Ajustes rápidos draw
        let glass = |selector: &str| -> Vec<(String, String)> {
            let css = builtin_file(file);
            let start = css.find(&format!("\n{selector} {{")).unwrap();
            let block = &css[start..start + css[start..].find('}').unwrap()];
            (block.lines())
                .filter(|line| line.contains("-koema-") || line.contains("background:"))
                .map(|line| {
                    let (name, value) = line.split_once(':').unwrap();
                    (name.trim().to_owned(), value.trim().to_owned())
                })
                .collect()
        };
        assert_eq!(glass(".widget-panel"), glass(".quick-settings"), "{file}");
        // the Widget that opened it
        for selector in [
            ".island-volume.open",
            ".island-quick-settings.open",
            ".island-notifications.open",
            ".island-bluetooth.open",
            ".island-network.open",
        ] {
            assert!(
                declared.contains(&(selector.into(), "background".into())),
                "{file} gives {selector} its background"
            );
        }
        // the Painel do volume's own parts: the rule, the slider (trough, filled part and
        // knob), the controls' states and the focus ring of the keyboard
        for (selector, property) in [
            (".volume-panel", "padding"),
            (".volume-panel .volume-title", "color"),
            (".volume-panel .volume-detail", "color"),
            (".volume-device.volume-twin", "min-height"),
            (".volume-choice.volume-twin", "min-height"),
            (".volume-apps", "margin-top"),
            (".volume-apps undershoot.top", "background-image"),
            (".volume-apps undershoot.bottom", "background-image"),
            (".calendar-agenda-list undershoot.top", "background-image"),
            (".calendar-agenda-list undershoot.bottom", "background-image"),
            (".volume-panel .volume-none image", "color"),
            (".volume-rule", "background"),
            (".volume-device", "background"),
            (".volume-device:hover", "background"),
            (".volume-device:focus-visible", "outline"),
            (".volume-mute", "background"),
            (".volume-slider trough", "background"),
            (".volume-slider highlight", "background"),
            (".volume-slider slider", "background"),
            (".volume-slider:hover slider", "transform"),
            (".volume-slider:focus-visible slider", "outline"),
            (".volume-control.muted highlight", "background"),
            (".volume-value", "min-width"),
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
        ".widget-panel",
        ".island-volume.open",
        ".volume-panel",
        ".volume-rule",
        ".volume-slider",
        ".volume-value",
        ".volume-none",
        ".volume-detail",
        ".volume-footer",
    ] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The keyboard's ring of a switch is outside it: inside, it is over the track, which is of the
/// ring's own colour when the switch is on.
#[test]
fn the_ring_of_the_switches_of_the_painels_is_outside_the_track() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let css = builtin_file(file);
        for panel in [".quick-settings", ".network-panel", ".bluetooth-panel"] {
            let selector = format!("{panel} switch:focus-visible");
            let rule = &css[css
                .find(&selector)
                .unwrap_or_else(|| panic!("{file} has {selector}"))..];
            let rule = &rule[..rule.find('}').unwrap()];
            assert!(rule.contains("outline-offset: 2px;"), "{file}: {rule}");
        }
    }
}

/// The Painéis that the Ilha's network, Bluetooth, media and notifications Widgets open, painted
/// by both built-in Temas: the respiro and the rule and footer of the Painel do volume, the row of
/// the Ajustes rápidos under their own classes (the switch with a track that reads against the
/// glass, the state in the quiet text, the list that fades where it scrolls), the cover and the
/// buttons of the player, the title of the media Widget as a button, and their names told in Koema
/// Escuro.
#[test]
fn the_builtins_style_the_painels_of_the_network_bluetooth_media_and_notifications() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for (selector, property) in [
            (".network-panel", "padding"),
            (".media-panel", "padding"),
            (".notifications-panel", "padding"),
            (".panel-rule", "background"),
            (".panel-footer", "background"),
            (".panel-footer:hover", "background"),
            (".panel-footer:focus-visible", "outline"),
            (".network-panel .quick-settings-item:hover", "background"),
            (".network-panel .quick-settings-item:focus-visible", "outline"),
            (
                ".network-panel .quick-settings-item image:first-child",
                "min-width",
            ),
            (".network-panel .quick-settings-item", "padding"),
            (".network-panel .quick-settings-status", "color"),
            (".network-panel .quick-settings-status", "opacity"),
            (
                ".network-panel .quick-settings-item.connected .quick-settings-status",
                "color",
            ),
            (".network-panel .quick-settings-network:disabled", "opacity"),
            (".network-panel switch", "background"),
            (".network-panel switch:checked", "background"),
            (".network-panel switch slider", "background"),
            (".network-panel switch:focus-visible", "outline"),
            (".network-panel button.suggested-action", "background"),
            (".network-panel button.suggested-action", "color"),
            (".network-panel .quick-settings-password", "margin-top"),
            (".network-panel scrolledwindow undershoot.top", "background-image"),
            (
                ".network-panel scrolledwindow undershoot.bottom",
                "background-image",
            ),
            (
                ".bluetooth-panel scrolledwindow undershoot.top",
                "background-image",
            ),
            (".bluetooth-panel .quick-settings-bluetooth:disabled", "opacity"),
            (".media-cover", "border-radius"),
            (".media-cover-none", "color"),
            (".media-panel .media-title", "font-weight"),
            (".media-panel .media-artists", "color"),
            (".media-button", "background"),
            (".media-button:hover", "background"),
            (".media-button:focus-visible", "outline"),
            (".media-button:disabled", "opacity"),
            (".notifications-panel .calendar-panel-notifications", "border-top"),
            (".island-media-title:hover", "background"),
            (".island-media-title.open", "background"),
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
        ".network-panel",
        ".bluetooth-panel",
        ".media-panel",
        ".media-cover",
        ".media-button",
        ".notifications-panel",
        ".panel-rule",
        ".panel-footer",
    ] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The Ilha's Widgets of the processor and memory and of the network speed, and the Painel each
/// opens, painted by both built-in Temas: the Widgets' states (open, the keyboard on them, the
/// warning colour), the lines and grid of the graph, which the drawing reads from the Tema, and
/// the Painel's parts; their names told in Koema Escuro.
#[test]
fn the_builtins_style_the_usage_widgets_and_their_painel() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for selector in [".island-cpu-memory", ".island-network-speed"] {
            for property in ["min-height", "padding", "background", "color", "transition"] {
                assert!(
                    declared.contains(&(selector.into(), property.into())),
                    "{file} gives {selector} its {property}"
                );
            }
        }
        for (selector, property) in [
            (".island-cpu-memory:hover", "background"),
            (".island-cpu-memory.open", "background"),
            (".island-network-speed.open", "background"),
            (".island-cpu-memory:focus-visible", "outline"),
            (".island-network-speed:focus-visible", "outline"),
            (".island-cpu-memory .alarm", "color"),
            (".island-network-speed .usage-calm", "color"),
            (".usage-panel", "padding"),
            (".usage-panel .usage-title", "color"),
            (".usage-panel .usage-quiet", "color"),
            (".usage-panel .usage-number", "font-size"),
            (".usage-rule", "background"),
            (".usage-graph", "color"),
            (".usage-line-cpu", "color"),
            (".usage-line-down", "color"),
            (".usage-line-up", "color"),
            (".usage-bar trough", "background"),
            (".usage-bar progress", "background"),
            (".usage-bar.alarm progress", "background"),
            (".usage-footer", "background"),
            (".usage-footer:focus-visible", "outline"),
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
        ".island-cpu-memory",
        ".island-network-speed",
        ".usage-panel",
        ".usage-graph",
        ".usage-line-up",
        ".usage-bar",
        ".usage-footer",
    ] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The Ilha's battery and brightness Widgets and the Painel each opens, painted by both built-in
/// Temas: the Widgets' states (open, the keyboard on them, low and critical, without a screen),
/// the Painéis' parts, the slider of the brightness, and the bar of the charge in the colours of
/// the Widget; their names told in Koema Escuro.
#[test]
fn the_builtins_style_the_battery_and_brightness_widgets_and_their_painel() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for selector in [".island-battery", ".island-brightness"] {
            for property in ["min-height", "padding", "background", "color", "transition"] {
                assert!(
                    declared.contains(&(selector.into(), property.into())),
                    "{file} gives {selector} its {property}"
                );
            }
        }
        for (selector, property) in [
            (".island-battery:hover", "background"),
            (".island-battery.open", "background"),
            (".island-brightness.open", "background"),
            (".island-battery:focus-visible", "outline"),
            (".island-brightness:focus-visible", "outline"),
            (".island-battery.low", "color"),
            (".island-battery.critical", "color"),
            (".island-brightness.unavailable", "opacity"),
            (".battery-panel", "padding"),
            (".brightness-panel", "padding"),
            (".battery-panel .battery-title", "color"),
            (".brightness-panel .brightness-title", "color"),
            (".battery-panel .battery-number", "font-size"),
            (".battery-bar progress", "background"),
            (".battery-bar.low progress", "background"),
            (".battery-bar.critical progress", "background"),
            (".battery-choice", "background"),
            (".brightness-choice", "background"),
            (".battery-choice:focus-visible", "outline"),
            (".brightness-choice:focus-visible", "outline"),
            (".battery-mark", "color"),
            (".brightness-mark", "color"),
            (".battery-none", "min-height"),
            (".brightness-none", "min-height"),
            (".battery-icon", "min-width"),
            (".brightness-panel .brightness-detail", "color"),
            (".brightness-slider trough", "background"),
            (".brightness-slider highlight", "background"),
            (".brightness-slider slider", "background"),
            (".brightness-slider:focus-visible slider", "outline"),
            (".brightness-panel .brightness-value", "min-width"),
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
        ".island-battery",
        ".island-battery.critical",
        ".island-brightness",
        ".island-brightness.unavailable",
        ".battery-panel",
        ".battery-bar",
        ".battery-choice",
        ".brightness-panel",
        ".brightness-slider",
        ".brightness-choice",
    ] {
        assert!(comment.contains(class), "Koema Escuro tells {class}");
    }
}

/// The Painéis of the battery and of the brightness end as the other Painéis of the Ilha do: the
/// thin rule between parts and the foot that leads to a page are `.panel-rule` and `.panel-footer`,
/// and not a pair of classes of their own in each, which a Tema would have to style twice.
#[test]
fn the_painels_of_the_battery_and_the_brightness_use_the_common_rule_and_foot() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let declared = declarations(file);
        for own in [".battery-rule", ".brightness-rule", ".battery-footer", ".brightness-footer"] {
            let found: Vec<_> = declared.iter().filter(|(s, _)| s.starts_with(own)).collect();
            assert!(found.is_empty(), "{file} still styles {own}: {found:?}");
        }
        for common in [".panel-rule", ".panel-footer", ".panel-footer:focus-visible"] {
            assert!(
                declared.iter().any(|(selector, _)| selector == common),
                "{file} styles {common}"
            );
        }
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
            // what the other Painéis have: a switch that reads against the glass, the state in the
            // quiet text, the pressed state and the keyboard's ring
            (".quick-settings switch", "border"),
            (".quick-settings switch:checked slider", "background"),
            (".quick-settings switch:focus-visible", "outline"),
            (".quick-settings-status", "color"),
            (".quick-settings-item.connected .quick-settings-status", "color"),
            (".quick-settings-network:disabled switch", "opacity"),
            (".quick-settings-item:active", "background"),
            (".quick-settings-power-button:active", "background"),
            (".quick-settings-item:focus-visible", "outline"),
            (".quick-settings-power-button:focus-visible", "outline"),
            (".quick-settings scale:focus-visible slider", "outline"),
            (".quick-settings-volume button:hover", "background"),
            (".quick-settings-volume button:active", "background"),
            (".quick-settings-volume button:focus-visible", "outline"),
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
            (".island-volume.unavailable", "opacity"),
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
        ".island-volume.unavailable",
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

// The identity: the colours, radii and shadows of the built-in Temas are the ones of
// `identidade/tokens.json`, the copy in this repository of the identity's own file.

fn tokens() -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("identidade/tokens.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// `#1A1F27` as `[26, 31, 39]`.
fn hex_rgb(hex: &str) -> [u32; 3] {
    let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
    [n >> 16, (n >> 8) & 0xff, n & 0xff]
}

/// `[26, 31, 39]` as the Tema writes it, `rgb(26, 31, 39)`.
fn css_rgb([r, g, b]: [u32; 3]) -> String {
    format!("rgb({r}, {g}, {b})")
}

/// What `property` is in the rule of `selector` (written at the start of a line), without the `;`.
fn declared(css: &str, selector: &str, property: &str) -> String {
    let rule = &css[css
        .find(&format!("\n{selector} {{"))
        .unwrap_or_else(|| panic!("a rule for {selector}"))..];
    let rule = &rule[..rule.find('}').unwrap()];
    let at = rule
        .find(&format!("\n  {property}:"))
        .unwrap_or_else(|| panic!("{selector} has no {property}"));
    rule[at + property.len() + 4..]
        .split(';')
        .next()
        .unwrap()
        .trim()
        .to_owned()
}

/// The numbers of every `rgb(...)` and `rgba(...)` in `css`, with the alpha dropped.
fn colours_in(css: &str) -> BTreeSet<[u32; 3]> {
    let mut found = BTreeSet::new();
    for part in css.split("rgb").skip(1) {
        let part = part.strip_prefix('a').unwrap_or(part);
        let Some(body) = part.strip_prefix('(').and_then(|p| p.split(')').next()) else {
            continue;
        };
        let numbers: Vec<u32> = body
            .split(',')
            .filter_map(|n| n.trim().parse::<f64>().ok().map(|n| n as u32))
            .collect();
        if numbers.len() >= 3 {
            found.insert([numbers[0], numbers[1], numbers[2]]);
        }
    }
    found
}

#[test]
fn the_builtins_follow_the_identitys_colours_radii_and_shadows() {
    let tokens = tokens();
    assert_eq!(
        tokens["versao"], 2,
        "the identity's version this repository was written for"
    );
    let radii = &tokens["raios"];
    let radius = |name: &str| format!("{}px", radii[name].as_u64().unwrap());
    // the shadow of a menu: `0 8px 16px`, its blur is how far the glass's shadow reaches
    let menu_shadow = tokens["sombras"]["menu"].as_str().unwrap();
    let reach = menu_shadow.split_whitespace().nth(2).unwrap().to_owned();
    for (file, scheme) in [("koema-escuro.css", "escuro"), ("koema-claro.css", "claro")] {
        let css = builtin_file(file);
        let theme = &tokens["temas"][scheme];
        let colour = |name: &str| hex_rgb(theme[name].as_str().unwrap());
        let (text, dimmed, border) = (colour("texto"), colour("texto-secundario"), colour("borda"));
        let (accent, on_accent, background) =
            (colour("acento"), colour("texto-sobre-acento"), colour("fundo"));
        let acrylic = theme["acrilico"].as_str().unwrap();
        assert!(
            acrylic.starts_with(&format!(
                "rgba({}, {}, {}, ",
                background[0], background[1], background[2]
            )),
            "{scheme}: the acrylic is the background's"
        );

        // the bar, the Ilha and the panels: the acrylic of the identity (.72 dark, .78 light)
        for selector in [
            ".taskbar",
            ".island",
            ".calendar-panel",
            ".quick-settings",
            ".start-menu",
            ".notification",
        ] {
            assert_eq!(
                declared(&css, selector, "background"),
                acrylic,
                "{file}: {selector}"
            );
        }
        assert_eq!(
            declared(&css, ".taskbar", "color"),
            css_rgb(text),
            "{file}: the text"
        );
        assert_eq!(
            declared(&css, ".start-menu-search", "border-color"),
            css_rgb(border),
            "{file}: the border"
        );
        assert_eq!(
            declared(&css, ".island-do-not-disturb:checked", "background"),
            css_rgb(accent),
            "{file}: the accent"
        );
        assert_eq!(
            declared(&css, ".island-do-not-disturb:checked", "color"),
            css_rgb(on_accent),
            "{file}: the text on the accent"
        );
        assert_eq!(
            declared(&css, ".taskbar-app-marker", "background"),
            css_rgb(dimmed),
            "{file}: the dimmed text is the secondary one"
        );

        // radii: the floating panels 12, the menu 8
        for selector in [".island", ".calendar-panel", ".quick-settings", ".widget-panel"] {
            assert_eq!(
                declared(&css, selector, "border-radius"),
                radius("painel-flutuante"),
                "{file}: {selector}"
            );
        }
        assert_eq!(
            declared(&css, ".start-menu", "border-radius"),
            radius("menu"),
            "{file}: the menu"
        );
        assert_eq!(
            declared(&css, ".start-menu", "-koema-blur-corner-radius"),
            radius("menu"),
            "{file}: the menu's glass follows its corners"
        );
        // every radius is one of the identity's, or a pill or a circle that follows a size
        let allowed: BTreeSet<String> = ["controle", "cartao", "menu", "painel-flutuante"]
            .iter()
            .map(|name| radius(name))
            .chain(["0", "3px", "9px", "10px", "11px", "16px"].map(str::to_owned))
            .collect();
        for line in css
            .lines()
            .filter(|line| line.trim_start().starts_with("border-radius:"))
        {
            let value = line
                .trim()
                .trim_start_matches("border-radius:")
                .trim()
                .trim_end_matches(';');
            assert!(
                allowed.contains(value),
                "{file}: border-radius {value} is not on the identity's scale"
            );
        }

        // the shadow of what floats: the identity's strength and colour, as far as a menu's
        let shadow = theme["sombra"].as_str().unwrap();
        let numbers: Vec<&str> = shadow
            .trim_start_matches("rgba(")
            .trim_end_matches(')')
            .split(", ")
            .collect();
        // the Menu Iniciar and the two Painéis are the size the identity's menu shadow is for;
        // the Ilha and the Avisos are smaller, and reach less far
        let px = |text: &str| text.trim_end_matches("px").parse::<u32>().unwrap();
        for (selector, whole) in [
            (".island", false),
            (".calendar-panel", true),
            (".quick-settings", true),
            (".widget-panel", true),
            (".start-menu", true),
            (".notification", false),
        ] {
            let strength: f64 = declared(&css, selector, "-koema-glass-shadow").parse().unwrap();
            assert_eq!(
                strength,
                numbers[3].parse::<f64>().unwrap(),
                "{file}: {selector}'s shadow"
            );
            let colour = css_rgb([numbers[0], numbers[1], numbers[2]].map(|n| n.parse().unwrap()));
            assert_eq!(
                declared(&css, selector, "-koema-glass-shadow-color"),
                colour,
                "{file}: {selector}"
            );
            let size = declared(&css, selector, "-koema-glass-shadow-size");
            if whole {
                assert_eq!(size, reach, "{file}: {selector}");
            } else {
                assert!(
                    px(&size) < px(&reach),
                    "{file}: {selector} reaches less far than a menu"
                );
            }
        }

        // the light: a thin ring (up to 2 px, which brings the sheen and the cool light), each
        // element with an intensity of its own
        for selector in [
            ".taskbar",
            ".island",
            ".calendar-panel",
            ".quick-settings",
            ".widget-panel",
            ".start-menu",
            ".notification",
        ] {
            assert!(
                px(&declared(&css, selector, "-koema-glass-rim-width")) <= 2,
                "{file}: {selector}'s rim is a thin ring"
            );
            let rim: f64 = declared(&css, selector, "-koema-glass-rim").parse().unwrap();
            assert!(rim > 0.0 && rim < 1.0, "{file}: {selector}'s rim");
        }

        // and no colour of the old palette: all are the scheme's, the brand's, black or white, or the
        // red of a button that closes
        let mut known: BTreeSet<[u32; 3]> = theme
            .as_object()
            .unwrap()
            .values()
            .filter_map(|v| v.as_str())
            .filter(|v| v.starts_with('#'))
            .map(hex_rgb)
            .collect();
        known.extend(
            tokens["marca"]
                .as_object()
                .unwrap()
                .values()
                .map(|v| hex_rgb(v.as_str().unwrap())),
        );
        known.extend([[0, 0, 0], [255, 255, 255], [200, 60, 60]]);
        let strays: Vec<_> = colours_in(&css).difference(&known).copied().collect();
        assert_eq!(
            strays,
            Vec::<[u32; 3]>::new(),
            "{file}: colours that are not the identity's"
        );
    }
}

/// The fallback sheets (under every Tema) of the screens and windows that carry their own: login,
/// lock, Avisos, config errors, password window, key indicator, window switcher. They use the
/// identity's colours, not the older ones.
#[test]
fn the_fallback_sheets_use_the_identitys_colours() {
    let tokens = tokens();
    let dark = &tokens["temas"]["escuro"];
    let light = &tokens["temas"]["claro"];
    let rgb = |theme: &serde_json::Value, name: &str| css_rgb(hex_rgb(theme[name].as_str().unwrap()));
    let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let crates = shell.join("../..");
    let files = [
        (shell.join("avisos.rs"), true),
        (shell.join("errors.rs"), true),
        (shell.join("password_window.rs"), true),
        (shell.join("bar/media_keys.rs"), true),
        (shell.join("bar/switcher.rs"), true),
        (crates.join("koema-login/src/ui.rs"), true),
        (crates.join("koema-lock/src/ui.rs"), true),
    ];
    for (path, _) in &files {
        let source = std::fs::read_to_string(path).unwrap();
        let name = path.display().to_string();
        assert!(
            source.contains(&rgb(dark, "fundo")),
            "{name}: the dark background"
        );
        assert!(source.contains(&rgb(dark, "texto")), "{name}: the dark text");
        for old in [
            "230, 233, 239",
            "74, 144, 226",
            "rgb(15, 18, 23)",
            "226, 230, 236",
            "30, 34, 41",
        ] {
            assert!(!source.contains(old), "{name}: still has the old colour {old}");
        }
    }
    let lock = std::fs::read_to_string(crates.join("koema-lock/src/ui.rs")).unwrap();
    assert!(
        lock.contains(&rgb(light, "fundo")) && lock.contains(&rgb(light, "texto")),
        "the light lock screen"
    );
    let switcher = std::fs::read_to_string(shell.join("bar/switcher.rs")).unwrap();
    let accent = hex_rgb(dark["acento"].as_str().unwrap());
    assert!(switcher.contains(&format!(
        "rgba({}, {}, {}, 0.45)",
        accent[0], accent[1], accent[2]
    )));
}

/// The Barra de Tarefas has one table for its three sizes, in multiples of 4 px: the bar, the
/// target of each item (a square that lights up), its icon, centred in it, and the space between
/// the targets; every item of the bar is on it.
#[test]
fn the_barra_de_tarefas_has_one_table_for_its_three_sizes_in_both_temas() {
    // (size, the bar, the target, the icon, the space between targets)
    const TABLE: [(&str, i32, i32, i32, i32); 3] = [
        ("small", 44, 36, 24, 4),
        ("medium", 52, 44, 28, 8),
        ("large", 64, 56, 36, 8),
    ];
    for file in ["koema-escuro.css", "koema-claro.css"] {
        for (size, bar, target, icon, space) in TABLE {
            // the medium bar is the rules of the base
            let (bar_rule, scope) = match size {
                "medium" => (".taskbar".to_owned(), String::new()),
                size => (format!(".taskbar-{size}"), format!(".taskbar-{size} ")),
            };
            assert_eq!(px(file, &bar_rule, "min-height"), bar, "{file}: the {size} bar");
            // an item in the table: the size the Tema gives it here
            let of = |item: &str, property: &str| -> i32 {
                let own = rule_value(file, &format!("{scope}.taskbar-{item}"), property);
                match own {
                    Some(_) => px(file, &format!("{scope}.taskbar-{item}"), property),
                    None => px(file, &format!(".taskbar-{item}"), property),
                }
            };
            for item in [
                "app",
                "start-button",
                "quick-settings",
                "tray-item",
                "clock",
                "workspace",
            ] {
                assert_eq!(of(item, "min-height"), target, "{file}: the {size} bar's {item}");
                // 4 px above and below: the target is the bar less 8
                let margin = |side: usize| {
                    let selector = format!("{scope}.taskbar-{item}");
                    let value = rule_value(file, &selector, "margin")
                        .or_else(|| rule_value(file, &format!(".taskbar-{item}"), "margin"))
                        .unwrap();
                    let sides: Vec<i32> = value
                        .split_whitespace()
                        .map(|v| v.trim_end_matches("px").parse().unwrap())
                        .collect();
                    sides[side.min(sides.len() - 1)]
                };
                assert_eq!(margin(0), 4, "{file}: {size} {item}'s margin above and below");
                assert_eq!(bar, target + 2 * margin(0), "{file}: {size} {item}");
            }
            for item in ["app", "start-button", "quick-settings", "tray-item"] {
                assert_eq!(
                    of(item, "min-width"),
                    target,
                    "{file}: the {size} {item} is a square"
                );
            }
            // the space between two targets: the margins of both
            let horizontal = |item: &str| {
                let selector = format!("{scope}.taskbar-{item}");
                let value = rule_value(file, &selector, "margin")
                    .or_else(|| rule_value(file, &format!(".taskbar-{item}"), "margin"))
                    .unwrap();
                value
                    .split_whitespace()
                    .nth(1)
                    .or_else(|| value.split_whitespace().next())
                    .unwrap()
                    .trim_end_matches("px")
                    .parse::<i32>()
                    .unwrap()
            };
            assert_eq!(
                2 * horizontal("app"),
                space,
                "{file}: the {size} bar's space between apps"
            );
            assert_eq!(of("app", "-gtk-icon-size"), icon, "{file}: the {size} bar's icon");
            assert_eq!(
                of("start-button", "-gtk-icon-size"),
                icon,
                "{file}: the Menu Iniciar's symbol"
            );
            assert!(
                of("quick-settings", "-gtk-icon-size") < icon,
                "{file}: the tray's icons are smaller"
            );
            for number in [bar, target, icon, space] {
                assert_eq!(number % 4, 0, "{file}: {size}: {number} is a multiple of 4");
            }
            // the icon in the middle of the target, with air on every side
            assert!(icon + 8 <= target, "{file}: {size}: air around the icon");
        }
        // the target's corners are the identity's control radius
        for item in [
            "app",
            "start-button",
            "quick-settings",
            "tray-item",
            "clock",
            "workspace",
        ] {
            assert_eq!(
                px(file, &format!(".taskbar-{item}"), "border-radius"),
                4,
                "{file}: {item}"
            );
        }
    }
}

/// The Marcador de aplicativo aberto: a small rounded mark under the icon of an app with a window,
/// short and in the secondary text while the app is behind, longer and in the accent while it is
/// in front, longer still with several windows, in the warning colour when the app asks for
/// attention, and gone with no window; it changes by the Regra de movimento.
#[test]
fn the_marcador_de_aplicativo_aberto_follows_the_apps_state_in_both_temas() {
    use koema_config::movement;
    let tokens = tokens();
    for (file, scheme) in [("koema-escuro.css", "escuro"), ("koema-claro.css", "claro")] {
        let theme = &tokens["temas"][scheme];
        let colour = |name: &str| css_rgb(hex_rgb(theme[name].as_str().unwrap()));
        let marker = ".taskbar-app-marker";
        let width = |selector: &str| px(file, selector, "min-width");
        let behind = width(marker);
        let several = width(".taskbar-app-marker.several");
        let front = width(".taskbar-app-marker.active");
        let front_several = width(".taskbar-app-marker.active.several");
        assert!(
            behind > 0 && behind < several && behind < front && front < front_several && several <= front,
            "{file}: {behind} < {several} <= {front} < {front_several}"
        );
        assert_eq!(px(file, marker, "min-height"), 3, "{file}: a mark, not a bar");
        assert_eq!(px(file, marker, "border-radius"), 4, "{file}: rounded");
        // the number of px is the Tema's, but a mark far from the bar's edge would not be next to it
        assert!(
            px(file, marker, "margin-bottom") <= 4,
            "{file}: next to the bar's edge"
        );
        let background = |selector: &str| rule_value(file, selector, "background").unwrap();
        assert_eq!(
            background(marker),
            colour("texto-secundario"),
            "{file}: behind: the secondary text"
        );
        assert_eq!(
            background(".taskbar-app-marker.active"),
            colour("acento"),
            "{file}: in front: the accent"
        );
        assert_eq!(
            background(".taskbar-app.attention .taskbar-app-marker"),
            colour("aviso"),
            "{file}: asking attention: the warning colour"
        );
        assert_eq!(
            rule_value(file, ".taskbar-tray-item.attention", "color").unwrap(),
            colour("aviso"),
            "{file}: a tray item that asks for attention: its icon in the warning colour"
        );
        assert_eq!(
            width(".taskbar-app-marker.closed"),
            0,
            "{file}: no window, no mark"
        );
        assert_eq!(
            rule_value(file, ".taskbar-app-marker.closed", "opacity").as_deref(),
            Some("0"),
            "{file}"
        );
        // no 2 px line under the icon any more
        assert_eq!(
            rule_value(file, ".taskbar-app", "box-shadow"),
            None,
            "{file}: the line is gone"
        );
        // the change of width and colour takes the time and the curve of the Regra de movimento
        let transition = rule_value(file, marker, "transition").unwrap();
        let normal = format!("{}ms {}", movement::NORMAL.as_millis(), movement::CURVE_CSS);
        for property in ["min-width", "background", "opacity"] {
            assert!(
                transition.contains(&format!("{property} {normal}")),
                "{file}: {property} in {transition}"
            );
        }
    }
}

/// WCAG 2's contrast ratio of two opaque colours.
fn wcag_contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    let luminance = |c: [f64; 3]| {
        let lin = |v: f64| {
            let v = v / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The numbers of the first `rgb(...)` or `rgba(...)` in `value`, as colour and alpha.
fn rgba_of(value: &str) -> ([f64; 3], f64) {
    let open = value
        .find("rgb")
        .and_then(|at| value[at..].find('(').map(|p| at + p));
    let inside = &value[open.unwrap_or_else(|| panic!("a colour in {value}")) + 1..];
    let inside = &inside[..inside.find(')').unwrap()];
    let numbers: Vec<f64> = inside.split(',').map(|n| n.trim().parse().unwrap()).collect();
    (
        [numbers[0], numbers[1], numbers[2]],
        numbers.get(3).copied().unwrap_or(1.0),
    )
}

/// `over` seen through `veil` of `alpha`.
fn veiled(veil: [f64; 3], alpha: f64, over: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|c| veil[c] * alpha + over[c] * (1.0 - alpha))
}

/// The target of the app in front, and the ones that ask for attention, show against the bar: the
/// 1 px line round each is 3 to 1 or more against the bar's colour (WCAG 2's contrast of a
/// graphic that says a state), and the tray item's icon stays 3 to 1 or more against its plate.
/// The alternador de Áreas is of the same family: the number of the Área shown has the line of the
/// app in front, and the one of an Área that is not shown with a window asking for attention has
/// the plate and the line of an app that asks, with its number as legible as text (4,5 to 1) on
/// the plate.
#[test]
fn the_target_of_the_app_in_front_and_the_ones_asking_for_attention_show_against_the_bar() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let (bar, _) = rgba_of(&rule_value(file, ".taskbar", "background").unwrap());
        for (workspace, app) in [
            (".taskbar-workspace:checked", ".taskbar-app.active"),
            (".taskbar-workspace.attention", ".taskbar-app.attention"),
        ] {
            for property in ["box-shadow", "background"] {
                assert_eq!(
                    rule_value(file, workspace, property),
                    rule_value(file, app, property),
                    "{file}: {workspace} has the {property} of {app}"
                );
            }
        }
        // its colour, or the bar's text where the Tema leaves it
        let number = rule_value(file, ".taskbar-workspace.attention", "color")
            .or_else(|| rule_value(file, ".taskbar", "color"))
            .unwrap();
        let (plate, alpha) =
            rgba_of(&rule_value(file, ".taskbar-workspace.attention", "background").unwrap());
        let ratio = wcag_contrast(rgba_of(&number).0, veiled(plate, alpha, bar));
        assert!(
            ratio >= 4.5,
            "{file}: the number of an Área asking is {ratio:.2} on its plate"
        );
        for selector in [
            ".taskbar-app.active",
            ".taskbar-app.attention",
            ".taskbar-tray-item.attention",
            ".taskbar-workspace:checked",
            ".taskbar-workspace.attention",
        ] {
            let line = rule_value(file, selector, "box-shadow")
                .unwrap_or_else(|| panic!("{file}: {selector} has a line round it"));
            assert!(line.starts_with("inset 0 0 0 1px"), "{file}: {selector}: {line}");
            let (colour, alpha) = rgba_of(&line);
            let ratio = wcag_contrast(veiled(colour, alpha, bar), bar);
            assert!(
                ratio >= 3.0,
                "{file}: {selector}: the line is {ratio:.2} against the bar"
            );
        }
        // the icon of a tray item asking for attention, on its plate
        let (icon, _) = rgba_of(&rule_value(file, ".taskbar-tray-item.attention", "color").unwrap());
        let plate = rule_value(file, ".taskbar-tray-item.attention", "background").unwrap();
        let (plate, alpha) = rgba_of(&plate);
        let ratio = wcag_contrast(icon, veiled(plate, alpha, bar));
        assert!(
            ratio >= 3.0,
            "{file}: the attention icon is {ratio:.2} against its plate"
        );
    }
}

/// The Ilha's Widget of the Áreas lights the number of an Área that is not shown, while a window of
/// it asks for attention, as the Barra's alternador does: the same plate, line and number, the line
/// 3 to 1 and the number 4,5 to 1 or more against the Ilha's colour.
#[test]
fn the_ilhas_area_that_asks_for_attention_looks_as_the_bars_does_and_shows_against_the_ilha() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let (island, _) = rgba_of(&rule_value(file, ".island", "background").unwrap());
        for property in ["box-shadow", "background", "color"] {
            let asks = rule_value(file, ".island-workspace.attention", property);
            assert!(
                asks.is_some(),
                "{file}: .island-workspace.attention has a {property}"
            );
            assert_eq!(
                asks,
                rule_value(file, ".taskbar-workspace.attention", property),
                "{file}: .island-workspace.attention has the {property} of the bar's"
            );
        }
        let number = rule_value(file, ".island-workspace.attention", "color").unwrap();
        let (plate, alpha) = rgba_of(&rule_value(file, ".island-workspace.attention", "background").unwrap());
        let ratio = wcag_contrast(rgba_of(&number).0, veiled(plate, alpha, island));
        assert!(
            ratio >= 4.5,
            "{file}: the number of an Área asking is {ratio:.2} on its plate"
        );
        let line = rule_value(file, ".island-workspace.attention", "box-shadow").unwrap();
        assert!(line.starts_with("inset 0 0 0 1px"), "{file}: {line}");
        let (colour, alpha) = rgba_of(&line);
        let ratio = wcag_contrast(veiled(colour, alpha, island), island);
        assert!(ratio >= 3.0, "{file}: the line is {ratio:.2} against the Ilha");
    }
}

/// The app that asks for attention pulses the line round its target and its Marcador a few times
/// (three, in the time of the Regra de movimento that nothing else of the bar uses) and then rests
/// as the static rules say; the plate does not pulse. It is a CSS animation, which "Menos
/// movimento" turns off with GTK's own animations.
#[test]
fn the_app_that_asks_for_attention_pulses_its_line_and_its_mark_three_times_and_then_rests() {
    use koema_config::movement;
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let target = ".taskbar-app.attention";
        let mark = ".taskbar-app.attention .taskbar-app-marker";
        for (selector, name) in [(target, "taskbar-attention"), (mark, "taskbar-attention-marker")] {
            let get = |property: &str| {
                rule_value(file, selector, property)
                    .unwrap_or_else(|| panic!("{file}: {selector} {property}"))
            };
            assert_eq!(get("animation-name"), name, "{file}: {selector}");
            assert_eq!(
                get("animation-duration"),
                format!("{}ms", movement::ENTRY.as_millis()),
                "{file}: a time of the Regra de movimento"
            );
            assert_eq!(get("animation-timing-function"), movement::CURVE_CSS, "{file}");
            // three there-and-backs, which end where the static look is
            assert_eq!(get("animation-iteration-count"), "6", "{file}");
            assert_eq!(get("animation-direction"), "alternate", "{file}");
            // a button made anew for another icon's change does not blink again
            let noticed = format!(".taskbar-app.attention.noticed{}", &selector[target.len()..]);
            assert_eq!(
                rule_value(file, &noticed, "animation-name").as_deref(),
                Some("none"),
                "{file}: {noticed}"
            );
        }
        let css = builtin_file(file);
        let keyframes = |name: &str| {
            let at = css
                .find(&format!("@keyframes {name} "))
                .unwrap_or_else(|| panic!("{file}: the keyframes {name}"));
            let block = &css[at..];
            block[..block.find("\n}\n").unwrap()].to_owned()
        };
        // it starts from the resting line and gets thicker and full from there: the line is a
        // graphic that says the request, and the end that is lower is the one it rests on
        let attention = keyframes("taskbar-attention");
        assert!(
            !attention.contains("background"),
            "{file}: the plate does not pulse"
        );
        let (from, to) = (
            &attention[attention.find("from").unwrap()..attention.find("to").unwrap()],
            &attention[attention.find("to").unwrap()..],
        );
        let rest = rule_value(file, target, "box-shadow").unwrap();
        assert_eq!(
            from.split_once(':').unwrap().1.split(';').next().unwrap().trim(),
            rest,
            "{file}: the first frame is the resting line"
        );
        let (rest_colour, rest_alpha) = rgba_of(&rest);
        let (peak_colour, peak_alpha) = rgba_of(to);
        assert_eq!(peak_colour, rest_colour, "{file}: the same colour");
        assert!(
            peak_alpha > rest_alpha && to.contains("inset 0 0 0 2px"),
            "{file}: and the line is thicker and full: {to}"
        );
        // the mark is longer at the peak than at rest, and the rest is the static width
        let mark_blink = keyframes("taskbar-attention-marker");
        assert!(
            !mark_blink.contains("background"),
            "{file}: the mark keeps its colour"
        );
        let width_of = |text: &str| -> i32 {
            let at = text.find("min-width:").unwrap() + "min-width:".len();
            text[at..].split("px").next().unwrap().trim().parse().unwrap()
        };
        let (from, to) = (
            &mark_blink[mark_blink.find("from").unwrap()..mark_blink.find("to").unwrap()],
            &mark_blink[mark_blink.find("to").unwrap()..],
        );
        assert_eq!(
            width_of(from),
            px(file, mark, "min-width"),
            "{file}: it starts as long as it rests"
        );
        assert!(width_of(to) > width_of(from), "{file}: and it gets longer");
    }
}

/// The two ends of the pulse of the app that asks for attention show against the bar as the line
/// at rest does: 3 to 1 or more (WCAG 2), the peak more than the rest.
#[test]
fn both_ends_of_the_pulse_of_an_app_asking_for_attention_show_against_the_bar() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let (bar, _) = rgba_of(&rule_value(file, ".taskbar", "background").unwrap());
        let css = builtin_file(file);
        let at = css.find("@keyframes taskbar-attention ").unwrap();
        let block = &css[at..];
        let block = &block[..block.find("\n}\n").unwrap()];
        let ratio = |part: &str| {
            let (colour, alpha) = rgba_of(part);
            wcag_contrast(veiled(colour, alpha, bar), bar)
        };
        let (rest, peak) = (
            ratio(&block[block.find("from").unwrap()..block.find("to").unwrap()]),
            ratio(&block[block.find("to").unwrap()..]),
        );
        assert!(
            rest >= 3.0,
            "{file}: the rest of the pulse is {rest:.2} against the bar"
        );
        assert!(
            peak >= rest,
            "{file}: the peak of the pulse is {peak:.2}, the rest {rest:.2}"
        );
    }
}

/// The clock: the hour in the typographic scale's strong body and under it the date in its
/// caption, in the secondary text, with digits of one width; a target like the others.
#[test]
fn the_taskbars_clock_has_the_hour_in_strong_body_and_the_date_small_in_the_secondary_text() {
    let tokens = tokens();
    let scale = |name: &str| {
        tokens["tipografia"]["escala"]
            .as_array()
            .unwrap()
            .iter()
            .find(|step| step["nome"] == name)
            .unwrap_or_else(|| panic!("{name} in the scale"))
            .clone()
    };
    let (strong, caption) = (scale("corpo-forte"), scale("legenda"));
    for (file, scheme) in [("koema-escuro.css", "escuro"), ("koema-claro.css", "claro")] {
        let value = |selector: &str, property: &str| rule_value(file, selector, property).unwrap();
        assert_eq!(
            value(".taskbar-clock-time", "font-size"),
            format!("{}px", strong["px"]),
            "{file}"
        );
        assert_eq!(
            value(".taskbar-clock-time", "font-weight"),
            strong["peso"].to_string(),
            "{file}"
        );
        assert_eq!(
            value(".taskbar-clock-date", "font-size"),
            format!("{}px", caption["px"]),
            "{file}"
        );
        assert_eq!(
            value(".taskbar-clock-date", "font-weight"),
            caption["peso"].to_string(),
            "{file}"
        );
        assert_eq!(
            value(".taskbar-clock-date", "color"),
            css_rgb(hex_rgb(
                tokens["temas"][scheme]["texto-secundario"].as_str().unwrap()
            )),
            "{file}: the date is the secondary text"
        );
        for selector in [".taskbar-clock-time", ".taskbar-clock-date"] {
            assert_eq!(
                value(selector, "font-feature-settings"),
                "\"tnum\"",
                "{file}: {selector} digits of one width"
            );
        }
        assert!(
            value(".taskbar-clock", "padding").ends_with("12px"),
            "{file}: room at the sides"
        );
        // only the large bar reads the hour larger, in the subtitle step, beside its 36 px icons;
        // the date and the other two sizes keep what is above
        assert_eq!(
            value(".taskbar-large .taskbar-clock-time", "font-size"),
            format!("{}px", scale("subtitulo")["px"]),
            "{file}: the large bar's hour"
        );
        for selector in [
            ".taskbar-large .taskbar-clock-date",
            ".taskbar-small .taskbar-clock-time",
            ".taskbar-medium .taskbar-clock-time",
            ".taskbar-large .taskbar-clock",
        ] {
            assert_eq!(
                rule_value(file, selector, "font-size"),
                None,
                "{file}: {selector}"
            );
        }
    }
}

/// The hints (tooltips) of the whole Koema Shell are drawn by one `tooltip` rule in each built-in
/// Tema: the Tema's glass colour (opaque, as nothing blurs what is behind a hint), the corners of 8,
/// a line of 1 px, the identity's low shadow of the card and text of 12 px, with a margin to hold
/// the shadow; and the hint of the strip that shows the desktop is the same drawing. A Tema
/// without the rule has no `tooltip` put under it, and its hints are the GTK's.
#[test]
fn the_builtins_draw_the_hints_with_the_glass_of_the_tema_and_the_strips_hint_the_same() {
    let tokens = tokens();
    for (file, scheme) in [("koema-escuro.css", "escuro"), ("koema-claro.css", "claro")] {
        let theme = &tokens["temas"][scheme];
        let hint = |selector: &str, property: &str| {
            rule_value(file, selector, property).unwrap_or_else(|| panic!("{file}: {selector} {property}"))
        };
        for property in [
            "border",
            "border-radius",
            "background",
            "color",
            "box-shadow",
            "font-family",
            "font-size",
        ] {
            assert_eq!(
                hint("tooltip", property),
                hint(".taskbar-hint > contents", property),
                "{file}: the hint of the strip draws {property} as a tooltip does"
            );
        }
        assert_eq!(hint("tooltip", "border-radius"), "8px", "{file}");
        assert_eq!(hint("tooltip", "font-size"), "12px", "{file}");
        assert_eq!(
            hint("tooltip", "border"),
            format!("1px solid {}", css_rgb(hex_rgb(theme["borda"].as_str().unwrap()))),
            "{file}"
        );
        // the glass of the Tema, which is the bar's, without its translucency
        let (glass, _) = rgba_of(&hint(".taskbar", "background"));
        let (background, alpha) = rgba_of(&hint("tooltip", "background"));
        assert_eq!(
            (background, alpha),
            (glass, 1.0),
            "{file}: the Tema's glass colour, opaque"
        );
        // the identity's shadow of a card, in the Tema's shadow colour
        assert_eq!(
            hint("tooltip", "box-shadow"),
            format!("0 2px 4px {}", theme["sombra"].as_str().unwrap()),
            "{file}"
        );
        // the shadow has room to be drawn: a margin of the shadow's reach (blur and offset) or more
        assert!(px(file, "tooltip", "margin") >= 6, "{file}: room for the shadow");
        // its text, on the glass, is as legible as text on a surface of the Tema: 4,5 to 1 or more
        let (text, _) = rgba_of(&hint("tooltip", "color"));
        assert!(wcag_contrast(text, background) >= 4.5, "{file}");
        // and the border draws no wider than its line: nothing else says a width or a padding
        assert_eq!(
            rule_value(file, "tooltip", "padding"),
            None,
            "{file}: the GTK's room round the text"
        );
    }
    // a Tema of the user's that says nothing of the hint keeps the GTK's: nothing is put under it
    let dir = config_dir("dica-do-gtk");
    let mine = ".taskbar { min-height: 40px; }\n";
    write(&dir.join("themes/mine.css"), mine);
    write(&dir.join("shell.toml"), "theme = \"mine.css\"\n");
    let mut themes = Themes::new(dir);
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(themes.css(), mine);
    assert!(!theme::island_fallback().contains("tooltip"));
}

/// In alto contraste the hint follows the variant: its glass, line and text are the variant's.
#[test]
fn in_alto_contraste_the_hint_follows_the_variant() {
    use koema_config::appearance::{Accessibility, ColorScheme};
    for (name, scheme) in [
        ("Koema Escuro", ColorScheme::Dark),
        ("Koema Claro", ColorScheme::Light),
    ] {
        let dir = config_dir("dica-alto-contraste");
        let high = Accessibility {
            high_contrast: true,
            ..Accessibility::default()
        };
        let css = theme::read_with(&dir, name, &high).unwrap().css;
        let palette = scheme.high_contrast_palette();
        let hex = |c: [f64; 4]| {
            let [r, g, b] = [c[0], c[1], c[2]].map(|v| (v * 255.0).round() as u32);
            format!("rgb({r}, {g}, {b})")
        };
        let at = css
            .find("\ntooltip,")
            .unwrap_or_else(|| panic!("{name}: the tooltip rule"));
        let rule = &css[at..at + css[at..].find('}').unwrap()];
        let value = |property: &str| {
            let from = rule
                .find(&format!("{property}:"))
                .unwrap_or_else(|| panic!("{name}: {property}"));
            rule[from + property.len() + 1..]
                .split(';')
                .next()
                .unwrap()
                .trim()
                .to_owned()
        };
        assert_eq!(value("background"), hex(palette.background), "{name}");
        assert_eq!(value("color"), hex(palette.text), "{name}");
        assert!(
            value("border").ends_with(&hex(palette.text)),
            "{name}: {}",
            value("border")
        );
    }
}

/// The strip that shows the desktop is not seen at rest: it is there (as wide as ever), and shows
/// itself, fading in by the fast time of the Regra de movimento, with the pointer on it or the keyboard.
#[test]
fn the_show_desktop_strip_shows_itself_only_with_the_pointer_or_the_keyboard() {
    use koema_config::movement;
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let strip = ".taskbar-show-desktop";
        assert_eq!(px(file, strip, "min-width"), 8, "{file}: the target stays");
        assert_eq!(
            rule_value(file, strip, "background").as_deref(),
            Some("none"),
            "{file}"
        );
        assert_eq!(
            rule_value(file, strip, "box-shadow").as_deref(),
            Some("none"),
            "{file}"
        );
        for state in [":hover", ":focus-visible"] {
            let selector = format!("{strip}{state}");
            for property in ["background", "box-shadow"] {
                let value =
                    rule_value(file, &selector, property).unwrap_or_else(|| panic!("{selector} {property}"));
                assert!(value != "none", "{file}: {selector} {property}");
            }
        }
        let transition = rule_value(file, strip, "transition").unwrap();
        let fast = format!("{}ms {}", movement::FAST.as_millis(), movement::CURVE_CSS);
        for property in ["background", "box-shadow"] {
            assert!(
                transition.contains(&format!("{property} {fast}")),
                "{file}: {transition}"
            );
        }
    }
}

/// The Regra de movimento: the times and the curve of the identity's `movimento` are the ones the
/// code names (`koema_config::movement`) and the ones the Temas' highlights use.
#[test]
fn the_movement_rule_is_the_identitys_and_the_highlights_follow_it() {
    use koema_config::movement;
    let tokens = tokens();
    let movimento = &tokens["movimento"];
    let ms = |name: &str| {
        movimento[name]
            .as_str()
            .unwrap()
            .trim_end_matches("ms")
            .parse::<u128>()
            .unwrap()
    };
    assert_eq!(movement::FAST.as_millis(), ms("rapido"));
    assert_eq!(movement::NORMAL.as_millis(), ms("normal"));
    assert_eq!(movement::SLOW.as_millis(), ms("lento"));
    assert_eq!(movement::ENTRY.as_millis(), ms("entrada"));
    assert_eq!(movement::CURVE_CSS, movimento["curva"].as_str().unwrap());
    let fast = format!("{}ms {}", ms("rapido"), movement::CURVE_CSS);
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let css = builtin_file(file);
        assert!(
            css.contains(&format!("transition: background {fast}, box-shadow {fast};")),
            "{file}: the highlight of the Ilha and the Barra"
        );
        assert!(css.contains(".island-volume:active"), "{file}: and the click");
        assert!(
            !css.contains("ease-out") && !css.contains("150ms"),
            "{file}: no time of its own"
        );
    }
}

/// Without a city the weather Widget shows the word «Clima», which invites to choose one: in the
/// normal weight of the Ilha's text, and not the only strong word of the Ilha. The temperature, with
/// a city, stays strong.
#[test]
fn the_word_of_the_weather_widget_without_a_city_is_in_the_normal_weight_and_the_temperature_stays_strong() {
    for file in ["koema-escuro.css", "koema-claro.css"] {
        let css = builtin_file(file);
        assert_eq!(
            declared(&css, ".island-weather-text", "font-weight"),
            "600",
            "{file}: the temperature"
        );
        assert_eq!(
            declared(&css, ".island-weather.invites .island-weather-text", "font-weight"),
            "normal",
            "{file}: the word that invites"
        );
    }
}
