//! Acessibilidade in the Koema Shell's library: the text scale in the CSS, the alto
//! contraste variant of the built-in Temas, and what is written for the apps. No window and no
//! session: GTK only parses CSS, and the settings go to a memory backend, never to the
//! developer's dconf. GTK must stay on one thread, so everything runs from the one `#[test]`.

use std::path::{Path, PathBuf};

use gtk4::gio::prelude::*;
use koema_config::appearance::{Accessibility, AnimationLevel, ColorScheme, Motion};
use koema_shell::{
    accessibility::{publish, scale_motion, scale_text, settings_of},
    theme::{self, BUILTIN, ELEMENTS, Themes},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    dir
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

#[test]
fn acessibilidade() {
    the_text_scale_changes_only_the_sizes_in_px();
    the_themes_text_grows_with_the_scale_and_a_users_tema_too();
    alto_contraste_has_no_blur_and_every_text_reaches_7_to_1();
    alto_contraste_leaves_a_users_tema_file_as_it_is();
    in_alto_contraste_the_window_switchers_border_stays_the_colour_of_the_text();
    the_apps_are_told_and_put_back_in_a_memory_backend();
    the_speed_scales_the_times_of_every_transition_and_animation_and_only_those();
    in_alto_contraste_the_icon_of_the_network_with_no_connection_is_covered_in_the_text_colour();
    the_themes_follow_the_speed_live_and_a_users_tema_too();
    the_level_none_tells_the_apps_as_menos_movimento_does();
    the_shell_the_lock_and_the_login_screens_all_keep_the_ring_of_the_keyboard_the_same_way();
}

fn the_text_scale_changes_only_the_sizes_in_px() {
    let css =
        ".a { font-size: 12px; color: red; }\n.b{font-size:13px}\n.c { font-size: 1em; font-size: 14.5px }";
    assert_eq!(scale_text(css, 1.0), css);
    assert_eq!(
        scale_text(css, 1.5),
        ".a { font-size: 18px; color: red; }\n.b{font-size:19.5px}\n.c { font-size: 1em; font-size: 21.75px }"
    );
    assert_eq!(
        scale_text("x { font-size: 11px }", 1.25),
        "x { font-size: 13.75px }"
    );
}

/// The first `font-size` of the `.taskbar-clock` rule of `css`, in px.
fn clock_size(css: &str) -> f64 {
    let rule = &css[css.find(".taskbar-clock {").unwrap()..];
    let size = &rule[rule.find("font-size:").unwrap() + "font-size:".len()..];
    size.trim_start().split("px").next().unwrap().parse().unwrap()
}

fn the_themes_text_grows_with_the_scale_and_a_users_tema_too() {
    let dir = config_dir("text-scale");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(false));
    assert_eq!(clock_size(themes.css()), 14.0);
    for (scale, size) in [(1.25, 17.5), (1.5, 21.0)] {
        write(
            &dir.join("appearance.toml"),
            &format!("[accessibility]\ntext_scale = {scale}\n"),
        );
        assert_eq!(themes.reload(), Ok(true), "the CSS changed");
        assert_eq!(clock_size(themes.css()), size);
        assert_eq!(themes.accessibility().text_scale, scale);
    }
    // a Tema file of the user's: its text grows, its colours stay
    write(&dir.join("shell.toml"), "theme = \"meu.css\"\n");
    write(
        &dir.join("themes/meu.css"),
        ".taskbar-clock { font-size: 10px; color: rgb(1, 2, 3); }\n",
    );
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(
        themes.css().trim(),
        ".taskbar-clock { font-size: 15px; color: rgb(1, 2, 3); }"
    );
}

/// WCAG's contrast ratio of two colours.
fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    let luminance = |[r, g, b]: [f64; 3]| {
        let linear = |c: f64| match c <= 0.04045 {
            true => c / 12.92,
            false => ((c + 0.055) / 1.055).powf(2.4),
        };
        0.2126 * linear(r / 255.0) + 0.7152 * linear(g / 255.0) + 0.0722 * linear(b / 255.0)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `rgb(r, g, b)` or `rgba(r, g, b, a)` as colour and alpha; `None` for anything else.
fn colour(text: &str) -> Option<([f64; 3], f64)> {
    let body = text
        .trim()
        .strip_prefix("rgba(")
        .or_else(|| text.trim().strip_prefix("rgb("))?;
    let numbers: Vec<f64> = body
        .strip_suffix(')')?
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect();
    Some((
        [numbers[0], numbers[1], numbers[2]],
        numbers.get(3).copied().unwrap_or(1.0),
    ))
}

/// `(selector, property, value)` of every declaration of `css` that is a colour, for the
/// properties `color`, `background` and `background-color`.
fn colour_declarations(css: &str) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for rule in css.split('}') {
        let Some((selector, body)) = rule.split_once('{') else {
            continue;
        };
        let selector = selector
            .lines()
            .filter(|l| !l.trim_start().starts_with("/*"))
            .collect::<String>();
        for declaration in body.split(';') {
            if let Some((property, value)) = declaration.split_once(':') {
                let property = property.trim();
                if ["color", "background", "background-color"].contains(&property) {
                    found.push((
                        selector.trim().to_owned(),
                        property.to_owned(),
                        value.trim().to_owned(),
                    ));
                }
            }
        }
    }
    found
}

fn alto_contraste_has_no_blur_and_every_text_reaches_7_to_1() {
    let dir = config_dir("high-contrast");
    let mut themes = Themes::new(dir.clone());
    for (scheme, name) in [(ColorScheme::Dark, "dark"), (ColorScheme::Light, "light")] {
        let tema = if scheme == ColorScheme::Dark {
            "Koema Escuro"
        } else {
            "Koema Claro"
        };
        write(&dir.join("shell.toml"), &format!("theme = \"{tema}\"\n"));
        write(&dir.join("appearance.toml"), "");
        assert!(themes.reload().is_ok());
        assert_eq!(themes.color_scheme(), scheme);
        let normal = themes.css().to_owned();
        assert!(
            ELEMENTS.iter().any(|e| themes.blur(e).is_some()),
            "{name}: blur without it"
        );
        write(
            &dir.join("appearance.toml"),
            "[accessibility]\nhigh_contrast = true\n",
        );
        assert_eq!(themes.reload(), Ok(true), "{name}");
        assert!(
            ELEMENTS.iter().all(|e| themes.blur(e).is_none()),
            "{name}: no Desfoque nor Vidro Líquido behind text"
        );
        let css = themes.css().to_owned();
        assert_ne!(css, normal);

        let palette = scheme.high_contrast_palette();
        let rgb = |c: [f64; 4]| [c[0] * 255.0, c[1] * 255.0, c[2] * 255.0].map(f64::round);
        let (background, text) = (rgb(palette.background), rgb(palette.text));
        let mut checked = 0;
        for (selector, property, value) in colour_declarations(&css) {
            let Some((paint, alpha)) = colour(&value) else {
                continue;
            };
            // a veil over the background: what it makes of it
            let over =
                |c: [f64; 3], base: [f64; 3]| [0, 1, 2].map(|i| c[i] * alpha + base[i] * (1.0 - alpha));
            if property == "color" && paint == rgb(palette.on_accent)[..3] {
                // text on the accent's fill: its own pair, checked below
                continue;
            } else if property == "color" {
                // text: on the background of the variant, however translucent it is
                let shown = over(paint, background);
                let ratio = contrast(shown, background);
                assert!(
                    ratio >= 7.0,
                    "{name}: {selector} {property} {value} is {ratio:.2} to 1"
                );
                checked += 1;
            } else if alpha == 1.0
                && [
                    ".taskbar",
                    ".island",
                    ".calendar-panel",
                    ".quick-settings",
                    ".start-menu",
                    ".notification",
                    ".password-window",
                ]
                .iter()
                .any(|surface| selector.contains(surface))
            {
                // a surface's opaque fill: the text of the variant on it
                if selector.contains("-marker") {
                    // a mark has no text on it: it has to show against the background
                    let ratio = contrast(paint, background);
                    assert!(
                        ratio >= 3.0,
                        "{name}: the mark {value} is {ratio:.2} to 1 against the background"
                    );
                    checked += 1;
                } else if paint != rgb(palette.accent)[..3]
                    && !selector.contains(':')
                    && !selector.contains("switch")
                    && !selector.contains("scale")
                {
                    let ratio = contrast(text, paint);
                    assert!(
                        ratio >= 7.0,
                        "{name}: text on {selector} {value} is {ratio:.2} to 1"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked >= 30, "{name}: only {checked} pairs looked at");
        // the borders show: every surface has the text colour as an outline
        let (r, g, b) = (text[0], text[1], text[2]);
        assert!(
            css.contains(&format!(
                "inset 0 0 0 2px #{:02x}{:02x}{:02x}",
                r as u8, g as u8, b as u8
            )),
            "{name}: borders"
        );
        // the text on the fill of the accent, in the pairs the Tema has them
        let on_accent = rgb(palette.on_accent);
        assert!(contrast(on_accent, rgb(palette.accent)) >= 7.0);
    }
}

fn alto_contraste_leaves_a_users_tema_file_as_it_is() {
    let dir = config_dir("high-contrast-user");
    write(&dir.join("shell.toml"), "theme = \"meu.css\"\n");
    write(
        &dir.join("themes/meu.css"),
        ".taskbar { background: rgb(1, 2, 3); }\n",
    );
    write(
        &dir.join("appearance.toml"),
        "[accessibility]\nhigh_contrast = true\n",
    );
    let mut themes = Themes::new(dir);
    themes.reload().unwrap();
    assert_eq!(themes.css().trim(), ".taskbar { background: rgb(1, 2, 3); }");
    // and a built-in chosen by name goes to the variant of its own scheme
    let claro = theme::read_with(
        Path::new(""),
        BUILTIN[1].0,
        &Accessibility {
            high_contrast: true,
            ..Accessibility::default()
        },
    )
    .unwrap();
    assert!(
        claro.css.contains("background: rgb(255, 255, 255)"),
        "a white claro"
    );
    assert!(claro.blurs.is_empty());
}

/// Koema Claro draws the line round the alternador de janelas as a veil of the text colour, which
/// alto contraste would make a translucent line: its border stays the colour of the text, as it was.
fn in_alto_contraste_the_window_switchers_border_stays_the_colour_of_the_text() {
    for (scheme, file) in [(ColorScheme::Dark, BUILTIN[0].0), (ColorScheme::Light, BUILTIN[1].0)] {
        let css = theme::read_with(
            Path::new(""),
            file,
            &Accessibility {
                high_contrast: true,
                ..Accessibility::default()
            },
        )
        .unwrap()
        .css;
        let text = scheme.high_contrast_palette().text;
        let [r, g, b] = [text[0], text[1], text[2]].map(|c| (c * 255.0).round() as u8);
        let rule = &css[css.rfind(".window-switcher {").unwrap()..];
        let rule = &rule[..rule.find('}').unwrap()];
        assert!(
            rule.contains(&format!("border-color: #{r:02x}{g:02x}{b:02x}")),
            "{file}: {rule}"
        );
    }
}

fn the_apps_are_told_and_put_back_in_a_memory_backend() {
    let backend = gio::memory_settings_backend_new();
    let interface = settings_of(
        "org.gnome.desktop.interface",
        "text-scaling-factor",
        Some(&backend),
    )
    .unwrap();
    let a11y = settings_of(
        "org.gnome.desktop.a11y.interface",
        "high-contrast",
        Some(&backend),
    )
    .unwrap();
    // what the schemas say before: normal size, animations on, no high contrast
    assert_eq!(
        (
            interface.double("text-scaling-factor"),
            interface.boolean("enable-animations"),
            a11y.boolean("high-contrast")
        ),
        (1.0, true, false)
    );
    let all = Accessibility {
        text_scale: 1.5,
        high_contrast: true,
        reduce_motion: true,
        screen_reader: false,
    };
    assert_eq!(
        publish(&interface, &a11y, &all, &Motion::default()),
        Vec::<String>::new()
    );
    assert_eq!(
        (
            interface.double("text-scaling-factor"),
            interface.boolean("enable-animations"),
            a11y.boolean("high-contrast")
        ),
        (1.5, false, true)
    );
    // everything off again puts the apps back
    assert!(publish(&interface, &a11y, &Accessibility::default(), &Motion::default()).is_empty());
    assert_eq!(
        (
            interface.double("text-scaling-factor"),
            interface.boolean("enable-animations"),
            a11y.boolean("high-contrast")
        ),
        (1.0, true, false)
    );
}

fn the_speed_scales_the_times_of_every_transition_and_animation_and_only_those() {
    // at the usual speed the CSS is not touched, byte for byte
    let css = ".a { transition: background 83ms cubic-bezier(0, 0, 0, 1); }\n";
    assert_eq!(scale_motion(css, 1.0), css);
    // twice as fast: half the time, the curve as it is
    assert_eq!(
        scale_motion(css, 2.0),
        ".a { transition: background 41.5ms cubic-bezier(0, 0, 0, 1); }\n"
    );
    // in ms and in s, the delay too, and not the other properties of a rule
    assert_eq!(
        scale_motion(
            ".a { transition: background 83ms ease, box-shadow .2s linear 0.1s; }\n\
             .b{animation:found 833ms linear;margin-left:5s}\n\
             .c { transition-duration: 167ms; transition-delay: 40ms; transition-property: all; }\n\
             .d { animation-duration: 1s; animation-name: slide-2s; animation-delay: 2s }",
            0.5
        ),
        ".a { transition: background 166ms ease, box-shadow 0.4s linear 0.2s; }\n\
         .b{animation:found 1666ms linear;margin-left:5s}\n\
         .c { transition-duration: 334ms; transition-delay: 80ms; transition-property: all; }\n\
         .d { animation-duration: 2s; animation-name: slide-2s; animation-delay: 4s }"
    );
    // a speed of 1.5 leaves tidy numbers
    assert_eq!(
        scale_motion(".a { transition: all 250ms; }", 1.5),
        ".a { transition: all 166.67ms; }"
    );
    // nothing else with a unit of time or a name like these is touched
    let other = ".a { min-height: 83ms; font: 12s; color: red; } @keyframes found { 0% { opacity: 0 } 100% { opacity: 1 } }";
    assert_eq!(scale_motion(other, 4.0), other);
    assert_eq!(scale_motion("", 2.0), "");
    // a value that is not a speed leaves the CSS alone
    for speed in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(scale_motion(css, speed), css, "{speed}");
    }
}

/// The icon theme draws the arrows of the network with no connection dimmed, and alto contraste
/// has no dimmed item: under it, only there, copies of it in the colour of the text.
fn in_alto_contraste_the_icon_of_the_network_with_no_connection_is_covered_in_the_text_colour() {
    for (scheme, file) in [(ColorScheme::Dark, BUILTIN[0].0), (ColorScheme::Light, BUILTIN[1].0)] {
        let css = |high_contrast| {
            theme::read_with(
                Path::new(""),
                file,
                &Accessibility {
                    high_contrast,
                    ..Accessibility::default()
                },
            )
            .unwrap()
            .css
        };
        assert!(!css(false).contains("-gtk-icon-shadow"), "{file}: outside alto contraste");
        let high = css(true);
        let text = scheme.high_contrast_palette().text;
        let [r, g, b] = [text[0], text[1], text[2]].map(|c| (c * 255.0).round() as u8);
        let rule = &high[high.find(".island-network.offline image").unwrap()..];
        let rule = &rule[..rule.find('}').unwrap()];
        assert_eq!(
            rule.matches(&format!("0 0 #{r:02x}{g:02x}{b:02x}")).count(),
            8,
            "{file}: {rule}"
        );
    }
}

/// Every time, in ms, of the `transition` and `animation` declarations of `css`.
fn times_in(css: &str) -> Vec<f64> {
    let mut times = Vec::new();
    for declaration in css.split([';', '{', '}']) {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        if !(name.trim() == "transition" || name.trim() == "animation") {
            continue;
        }
        for token in value.split(|c: char| c.is_whitespace() || c == ',') {
            if let Some(ms) = token.strip_suffix("ms").and_then(|n| n.parse::<f64>().ok()) {
                times.push(ms);
            }
        }
    }
    times
}

fn the_themes_follow_the_speed_live_and_a_users_tema_too() {
    let dir = config_dir("motion-speed");
    let mut themes = Themes::new(dir.clone());
    assert_eq!(themes.reload(), Ok(false));
    assert_eq!(themes.motion(), Motion::default());
    let usual = times_in(themes.css());
    assert!(!usual.is_empty(), "the built-in Tema has transitions");
    // saved with a speed, while it runs: the CSS changes, and every time is half of what it was
    write(&dir.join("appearance.toml"), "[motion]\nspeed = 2\n");
    assert_eq!(themes.reload(), Ok(true), "the CSS changed");
    assert_eq!(themes.motion().speed, 2.0);
    let fast = times_in(themes.css());
    assert_eq!(fast.len(), usual.len());
    for (usual, fast) in usual.iter().zip(&fast) {
        assert!((fast * 2.0 - usual).abs() < 0.02, "{usual} ms -> {fast} ms");
    }
    // the level alone does not touch the CSS: GTK turns the animations off or on
    write(&dir.join("appearance.toml"), "[motion]\nlevel = \"none\"\n");
    assert_eq!(themes.reload(), Ok(true), "back to the usual speed");
    assert_eq!(times_in(themes.css()), usual);
    assert_eq!(themes.motion().level, AnimationLevel::Off);
    write(&dir.join("appearance.toml"), "[motion]\nlevel = \"reduced\"\n");
    assert_eq!(themes.reload(), Ok(false), "the level is no CSS");
    // a Tema of the user's, which knows nothing of this, follows the speed all the same
    write(&dir.join("shell.toml"), "theme = \"meu.css\"\n");
    write(
        &dir.join("themes/meu.css"),
        ".taskbar-clock { transition: color 200ms ease-out; font-size: 10px; }\n",
    );
    write(&dir.join("appearance.toml"), "[motion]\nspeed = 0.5\n");
    assert_eq!(themes.reload(), Ok(true));
    assert_eq!(
        themes.css().trim(),
        ".taskbar-clock { transition: color 400ms ease-out; font-size: 10px; }"
    );
}

fn the_level_none_tells_the_apps_as_menos_movimento_does() {
    let backend = gio::memory_settings_backend_new();
    let interface = settings_of(
        "org.gnome.desktop.interface",
        "text-scaling-factor",
        Some(&backend),
    )
    .unwrap();
    let a11y = settings_of(
        "org.gnome.desktop.a11y.interface",
        "high-contrast",
        Some(&backend),
    )
    .unwrap();
    let told = |access: &Accessibility, level| {
        let motion = Motion { level, speed: 1.0 };
        assert!(publish(&interface, &a11y, access, &motion).is_empty());
        interface.boolean("enable-animations")
    };
    let usual = Accessibility::default();
    assert!(told(&usual, AnimationLevel::All));
    assert!(told(&usual, AnimationLevel::Reduced), "reduced still animates");
    assert!(!told(&usual, AnimationLevel::Off));
    assert!(told(&usual, AnimationLevel::All), "put back");
    // the more restrictive wins: Menos movimento turns them off whatever the level
    let less = Accessibility {
        reduce_motion: true,
        ..usual
    };
    assert!(!told(&less, AnimationLevel::All));
    assert!(!told(&less, AnimationLevel::Off));
    assert!(told(&usual, AnimationLevel::Reduced));
}

/// GTK takes the ring of the keyboard off a few seconds after the last key. The Painel de
/// Configurações, the Shell, the lock screen and the login screen set the time to 0 in one place,
/// `apply_to_gtk_with` (the login screen through `apply_to_gtk`, which calls it), and each program
/// calls it with its settings: a program that stopped calling it would lose the ring after a few
/// seconds, and nothing else would say so.
fn the_shell_the_lock_and_the_login_screens_all_keep_the_ring_of_the_keyboard_the_same_way() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let read = |file: &str| std::fs::read_to_string(crates.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    let library = read("koema-shell/src/accessibility.rs");
    let body = &library[library.find("pub fn apply_to_gtk_with").unwrap()..];
    let body = &body[..body.find("\n}\n").unwrap()];
    let code = |text: &str, call: &str| {
        text.lines()
            .any(|line| !line.trim_start().starts_with("//") && line.contains(call))
    };
    assert!(code(body, "keep_the_focus_ring(settings);"), "{body}");
    let ring = &library[library.find("fn keep_the_focus_ring").unwrap()..];
    let ring = &ring[..ring.find("\n}\n").unwrap()];
    assert!(ring.contains("gtk-keyboard-focus-visible-timeout") && ring.contains("0i32"), "{ring}");
    for (program, file, call) in [
        ("the Shell", "koema-shell/src/main.rs", "accessibility::apply_to_gtk_with("),
        ("the lock screen", "koema-lock/src/ui.rs", "accessibility::apply_to_gtk_with("),
        ("the login screen", "koema-login/src/ui.rs", "accessibility::apply_to_gtk("),
        ("the Painel de Configurações", "koema-painel/src/view.rs", "accessibility::apply_to_gtk_with("),
    ] {
        assert!(code(&read(file), call), "{program} ({file}) calls {call}");
    }
}
