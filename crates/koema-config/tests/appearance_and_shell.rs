//! "Configuração e Temas", the library's part for `appearance.toml` (claro ou escuro, and the
//! Moldura that goes with it) and `shell.toml` (the Tema and the clock). Each case gets its own directory
//! standing for `~/.config/koema/`.

use std::path::{Path, PathBuf};

use koema_config::{
    Model,
    appearance::{Appearance, ColorScheme, Mode, Wallpaper},
    island::Island,
    load,
    shell::{Clock, Shell},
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

fn light() -> Appearance {
    Appearance {
        color_scheme: ColorScheme::Light,
        ..Appearance::default()
    }
}

#[test]
fn without_the_file_it_is_dark() {
    let dir = config_dir("appearance-none");
    let loaded = load(&dir, &light());
    assert_eq!(loaded.config.color_scheme, ColorScheme::Dark);
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
}

#[test]
fn the_file_chooses_light_or_dark() {
    let dir = config_dir("appearance-light");
    write(&dir.join("appearance.toml"), "color_scheme = \"light\"\n");
    let loaded = load(&dir, &Appearance::default());
    assert_eq!(loaded.config, light());
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);

    write(&dir.join("appearance.toml"), "color_scheme = \"dark\"\n");
    assert_eq!(load(&dir, &light()).config.color_scheme, ColorScheme::Dark);
}

#[test]
fn another_value_is_an_error_of_the_key_which_keeps_the_scheme_in_force() {
    let dir = config_dir("appearance-invalid");
    write(
        &dir.join("appearance.toml"),
        "# mine\ncolor_scheme = \"escuro\"\nmood = \"calm\"\n",
    );
    let loaded = load(&dir, &light());
    assert_eq!(loaded.config, light());
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!(loaded.errors[0].line, Some(2));
    assert_eq!(
        loaded.errors[0].reason,
        "color_scheme: precisa ser \"light\" (claro) ou \"dark\" (escuro)"
    );
    assert_eq!(loaded.warnings.len(), 1, "the unknown key is a warning");
    assert_eq!(loaded.warnings[0].line, Some(3));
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
fn without_the_key_the_shell_follows_light_or_dark() {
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
        "color_scheme = \"dark\"",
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
        "left = [\"workspaces\"]\ncenter = [\"window_title\"]\nright = [\"media\", \"volume\", \"keyboard_layout\"]\n",
        "# Os Widgets com nome próprio",
    ]);
}
