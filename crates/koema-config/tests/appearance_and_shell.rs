//! "Configuração e Temas", the library's part for `appearance.toml` (claro ou escuro, and the
//! Moldura that goes with it) and `shell.toml` (the Tema and the clock). Each case gets its own directory
//! standing for `~/.config/koema/`.

use std::path::{Path, PathBuf};

use koema_config::{
    Model,
    appearance::{Appearance, ColorScheme, Mode, Wallpaper},
    island::Island,
    load,
    shell::{BUILTIN_THEMES, Clock, Shell, chosen_color_scheme, color_scheme, declared_scheme, theme_file},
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

#[test]
fn without_the_file_the_defaults_are_read_without_a_word() {
    let dir = config_dir("appearance-none");
    let loaded = load(&dir, &Appearance::default());
    assert_eq!(loaded.config, Appearance::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
}

/// The key of the versions that had a second control for claro ou escuro: a file that still has
/// it, with any value, is read without an error or a warning, and the value decides nothing;
/// the rest of the file applies as it did.
#[test]
fn the_old_color_scheme_key_is_read_without_a_word_and_decides_nothing() {
    let dir = config_dir("appearance-old-key");
    for old in ["\"light\"", "\"dark\"", "\"escuro\"", "3"] {
        write(
            &dir.join("appearance.toml"),
            &format!("# mine\ncolor_scheme = {old}\n[wallpaper]\nmode = \"fit\"\n"),
        );
        let loaded = load(&dir, &Appearance::default());
        assert_eq!(
            (&loaded.errors, &loaded.warnings),
            (&vec![], &vec![]),
            "color_scheme = {old}"
        );
        assert_eq!(loaded.config.wallpaper.mode, Mode::Fit, "{old}");
        assert_eq!(
            loaded.config.frame(ColorScheme::Light),
            ColorScheme::Light.frame()
        );
        assert_eq!(loaded.config.frame(ColorScheme::Dark), ColorScheme::Dark.frame());
    }
    // another key the version does not know is still a warning
    write(
        &dir.join("appearance.toml"),
        "color_scheme = \"light\"\nmood = \"calm\"\n",
    );
    let loaded = load(&dir, &Appearance::default());
    assert_eq!((loaded.errors.len(), loaded.warnings.len()), (0, 1));
    assert_eq!(loaded.warnings[0].line, Some(2));
}

#[test]
fn the_built_in_temas_say_whether_they_are_light_or_dark() {
    let dir = config_dir("scheme-builtin");
    assert_eq!(
        BUILTIN_THEMES,
        [
            ("Koema Escuro", ColorScheme::Dark),
            ("Koema Claro", ColorScheme::Light)
        ]
    );
    for (name, scheme) in BUILTIN_THEMES {
        assert_eq!(color_scheme(&dir, name), scheme, "{name}");
        assert_eq!(theme_file(&dir, name), None, "{name} is not a file");
    }
    // no Tema chosen is the first built-in, as the Koema Shell puts it in force
    assert_eq!(color_scheme(&dir, ""), ColorScheme::Dark);
}

#[test]
fn a_tema_file_declares_light_or_dark_and_one_that_says_nothing_is_dark() {
    let dir = config_dir("scheme-file");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    for (css, declared) in [
        ("* { -koema-color-scheme: light; }", Some(ColorScheme::Light)),
        ("* { -koema-color-scheme: dark; }", Some(ColorScheme::Dark)),
        (
            ".taskbar { color: red; }\nwindow {\n  -koema-color-scheme:light\n}",
            Some(ColorScheme::Light),
        ),
        // a comment is not a declaration
        ("/* -koema-color-scheme: light; */ .taskbar { color: red; }", None),
        // says nothing, says what is not a value, or names another property
        (".taskbar { color: red; }", None),
        ("* { -koema-color-scheme: blue; }", None),
        ("* { -koema-color-scheme-x: light; }", None),
        ("* { x-koema-color-scheme: light; }", None),
        ("", None),
    ] {
        write(&dir.join("themes/mine.css"), css);
        assert_eq!(declared_scheme(css), declared, "{css}");
        // what a Tema leaves unsaid is dark, as before the Temas said it
        assert_eq!(
            color_scheme(&dir, "mine.css"),
            declared.unwrap_or(ColorScheme::Dark),
            "{css}"
        );
    }
    assert_eq!(theme_file(&dir, "mine.css"), Some(dir.join("themes/mine.css")));
    // an absolute path replaces the folder
    let elsewhere = dir.join("elsewhere.css");
    write(&elsewhere, "* { -koema-color-scheme: light; }");
    let absolute = elsewhere.to_str().unwrap();
    assert_eq!(theme_file(&dir, absolute), Some(elsewhere.clone()));
    assert_eq!(color_scheme(&dir, absolute), ColorScheme::Light);
    // a file that is not there, or not readable text, is the safe default too
    assert_eq!(color_scheme(&dir, "gone.css"), ColorScheme::Dark);
    write(&dir.join("themes/binary.css"), "");
    std::fs::write(dir.join("themes/binary.css"), [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(color_scheme(&dir, "binary.css"), ColorScheme::Dark);
}

/// The one rule of claro ou escuro, whoever reads it: what the file of the Tema `shell.toml` chooses
/// declares, whether the CSS of the Tema is right or not, and dark when the file says nothing or is
/// not there.
#[test]
fn claro_ou_escuro_is_the_chosen_files_to_say_also_with_an_error_in_its_css() {
    let dir = config_dir("scheme-chosen");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    let choose = |theme: &str| write(&dir.join("shell.toml"), &format!("theme = \"{theme}\"\n"));
    assert_eq!(chosen_color_scheme(&dir), ColorScheme::Dark, "no shell.toml");
    choose("Koema Claro");
    assert_eq!(chosen_color_scheme(&dir), ColorScheme::Light);
    // CSS that GTK refuses, in a file that says light
    write(
        &dir.join("themes/broken.css"),
        "* { -koema-color-scheme: light; }\n.taskbar { color: notacolor;\n",
    );
    choose("broken.css");
    assert_eq!(
        chosen_color_scheme(&dir),
        ColorScheme::Light,
        "the file says light"
    );
    choose("gone.css");
    assert_eq!(chosen_color_scheme(&dir), ColorScheme::Dark, "no file");
    // a Tema outside `themes/`
    let elsewhere = dir.join("elsewhere/mine.css");
    std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    write(&elsewhere, "* { -koema-color-scheme: light; }");
    choose(elsewhere.to_str().unwrap());
    assert_eq!(chosen_color_scheme(&dir), ColorScheme::Light);
}

/// Decided by the user on 2026-11-26: the Plumagem by default, the plain colour by `image = ""`.
#[test]
fn without_an_image_key_it_is_the_plumagem_and_an_empty_one_the_colour_alone() {
    let dir = config_dir("wallpaper-none");
    write(&dir.join("appearance.toml"), "color_scheme = \"light\"\n");
    let wallpaper = load(&dir, &Appearance::default()).config.wallpaper;
    assert_eq!(
        wallpaper,
        Wallpaper {
            image: None,
            mode: Mode::Fill,
            color: [0x24, 0x36, 0x4d],
        }
    );
    write(&dir.join("appearance.toml"), "[wallpaper]\nimage = \"\"\n");
    let loaded = load(&dir, &Appearance::default());
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    assert_eq!(loaded.config.wallpaper.image.as_deref(), Some(""));
}

#[test]
fn the_file_chooses_the_image_its_mode_and_the_colour() {
    let dir = config_dir("wallpaper-chosen");
    write(
        &dir.join("appearance.toml"),
        "[wallpaper]\nimage = \"/home/eu/praia.jpg\"\nmode = \"center\"\ncolor = \"#FF8000\"\n",
    );
    let loaded = load(&dir, &Appearance::default());
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    assert_eq!(
        loaded.config.wallpaper,
        Wallpaper {
            image: Some("/home/eu/praia.jpg".into()),
            mode: Mode::Center,
            color: [255, 128, 0],
        }
    );
    for (mode, expected) in [("fill", Mode::Fill), ("fit", Mode::Fit)] {
        write(
            &dir.join("appearance.toml"),
            &format!("[wallpaper]\nmode = \"{mode}\"\n"),
        );
        assert_eq!(load(&dir, &Appearance::default()).config.wallpaper.mode, expected);
    }
}

#[test]
fn an_invalid_mode_or_colour_is_an_error_of_its_key_which_keeps_the_value_in_force() {
    let dir = config_dir("wallpaper-invalid");
    write(
        &dir.join("appearance.toml"),
        "[wallpaper]\nimage = \"praia.jpg\"\nmode = \"esticar\"\ncolor = \"azul\"\n",
    );
    let mut in_force = Appearance::default();
    in_force.wallpaper.mode = Mode::Fit;
    in_force.wallpaper.color = [1, 2, 3];
    let loaded = load(&dir, &in_force);
    assert_eq!(
        loaded.config.wallpaper.image.as_deref(),
        Some("praia.jpg"),
        "the rest applies"
    );
    assert_eq!(loaded.config.wallpaper.mode, Mode::Fit);
    assert_eq!(loaded.config.wallpaper.color, [1, 2, 3]);
    let reasons: Vec<_> = loaded
        .errors
        .iter()
        .map(|e| (e.line, e.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            (
                Some(3),
                "mode: precisa ser \"fill\" (preencher), \"fit\" (ajustar) ou \"center\" (centralizar)"
            ),
            (Some(4), "color: precisa ser uma cor como \"#24364d\""),
        ]
    );
    for color in ["\"#12345\"", "\"#1234567\"", "\"123456\"", "\"#gg0000\"", "3"] {
        write(
            &dir.join("appearance.toml"),
            &format!("[wallpaper]\ncolor = {color}\n"),
        );
        assert_eq!(load(&dir, &in_force).errors.len(), 1, "{color}");
    }
}

#[test]
fn the_moldura_has_a_palette_for_each_scheme() {
    let (dark, light) = (ColorScheme::Dark.frame(), ColorScheme::Light.frame());
    let luminance = |[r, g, b, _]: [f64; 4]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    // the title stands out from the bar in both, and more on the active window
    for frame in [dark, light] {
        let bar = luminance(frame.bar);
        assert!((luminance(frame.title) - bar).abs() > 0.6, "{frame:?}");
        assert!((luminance(frame.inactive_title) - bar).abs() > 0.3, "{frame:?}");
        assert!(
            (luminance(frame.title) - bar).abs() > (luminance(frame.inactive_title) - bar).abs(),
            "{frame:?}"
        );
        assert_ne!(frame.border, frame.active_border);
        assert_eq!(frame.corner_radius, 8.0);
    }
    assert!(luminance(dark.bar) < 0.2 && luminance(light.bar) > 0.9);
}

#[test]
fn without_the_key_the_shell_has_the_default_tema() {
    let dir = config_dir("shell-none");
    let loaded = load(&dir, &Shell::default());
    assert_eq!(loaded.config.theme, "");
    assert!(loaded.errors.is_empty());

    write(&dir.join("shell.toml"), "theme = \"Koema Escuro\"\nfuture = 24\n");
    let loaded = load(&dir, &Shell::default());
    assert_eq!(loaded.config.theme, "Koema Escuro");
    assert_eq!(loaded.warnings.len(), 1, "an unknown key is a warning");

    write(&dir.join("shell.toml"), "theme = 3\n");
    let in_force = Shell {
        theme: "mine.css".into(),
        ..Shell::default()
    };
    let loaded = load(&dir, &in_force);
    assert_eq!(loaded.config, in_force);
    assert_eq!(loaded.errors[0].line, Some(1));
}

#[test]
fn the_clock_shows_24_hours_and_the_date_unless_the_file_says_otherwise() {
    let dir = config_dir("shell-clock");
    assert_eq!(load(&dir, &Shell::default()).config.clock, Clock::Hours24Date);
    for (written, clock) in [
        ("24h-date", Clock::Hours24Date),
        ("24h", Clock::Hours24),
        ("12h-date", Clock::Hours12Date),
        ("12h", Clock::Hours12),
    ] {
        write(&dir.join("shell.toml"), &format!("clock = \"{written}\"\n"));
        let loaded = load(&dir, &Shell::default());
        assert_eq!((loaded.config.clock, loaded.errors), (clock, vec![]), "{written}");
    }

    // a wrong value keeps the format in force, and the Tema beside it still applies
    write(
        &dir.join("shell.toml"),
        "theme = \"Koema Claro\"\nclock = \"25h\"\n",
    );
    let in_force = Shell {
        clock: Clock::Hours12,
        ..Shell::default()
    };
    let loaded = load(&dir, &in_force);
    assert_eq!(loaded.config.clock, Clock::Hours12);
    assert_eq!(loaded.config.theme, "Koema Claro");
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!(loaded.errors[0].line, Some(2));
    assert!(
        loaded.errors[0].reason.contains("12h"),
        "{}",
        loaded.errors[0].reason
    );
}

/// Writes `crates/koema-config/example/<file>` again with `UPDATE_EXAMPLE=1`; checks it is the
/// model's and reads as the defaults.
fn check_example<C: Model + std::fmt::Debug>(expected: &[&str]) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("example")
        .join(C::FILE);
    let generated = koema_config::example::<C>();
    if std::env::var_os("UPDATE_EXAMPLE").is_some() {
        write(&file, &generated);
    }
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        generated,
        "the example file is out of date: run this test with UPDATE_EXAMPLE=1"
    );
    for key in expected {
        assert!(generated.contains(key), "{key} in\n{generated}");
    }
    let dir = config_dir(&format!("example-{}", C::FILE));
    std::fs::copy(&file, dir.join(C::FILE)).unwrap();
    let loaded = load(&dir, &C::default());
    assert_eq!(loaded.config, C::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
}

#[test]
fn the_example_files_are_the_models_and_read_as_the_defaults() {
    check_example::<Appearance>(&[
        "[accessibility]",
        "text_scale = 1.0",
        "[wallpaper]",
        "# A imagem do papel de parede:",
        "mode = \"fill\"",
        "color = \"#24364d\"",
    ]);
    assert!(
        !koema_config::example::<Appearance>().contains("\nimage ="),
        "the Plumagem is the image key left out"
    );
    check_example::<Shell>(&["theme = \"\"", "blur_strength = 1.0", "clock = \"24h-date\""]);
    check_example::<Island>(&[
        "[[bar]]\nname = \"main\"\nposition = \"top\"\nwidth = \"content\"\n",
        "left = [\"workspaces\", \"tiling\"]\ncenter = [\"media\"]\nright = [\"weather\", \"privacy\", \"network\", \"volume\", \"battery\", \"keyboard_layout\", \"notifications\"]\n",
        "# Os Widgets com nome próprio",
    ]);
}
