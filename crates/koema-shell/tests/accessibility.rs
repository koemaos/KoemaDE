//! Acessibilidade in the Koema Shell's library: the text scale in the CSS, the alto
//! contraste variant of the built-in Temas, and what is written for the apps. No window and no
//! session: GTK only parses CSS, and the settings go to a memory backend, never to the
//! developer's dconf. GTK must stay on one thread, so everything runs from the one `#[test]`.

use std::path::{Path, PathBuf};

use gtk4::gio::prelude::*;
use koema_config::appearance::{Accessibility, ColorScheme};
use koema_shell::{
    accessibility::{publish, scale_text, settings_of},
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
    the_apps_are_told_and_put_back_in_a_memory_backend();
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
    assert_eq!(clock_size(themes.css()), 12.0);
    for (scale, size) in [(1.25, 15.0), (1.5, 18.0)] {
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
        write(
            &dir.join("appearance.toml"),
            &format!("color_scheme = \"{name}\"\n"),
        );
        assert!(themes.reload().is_ok());
        let normal = themes.css().to_owned();
        assert!(
            ELEMENTS.iter().any(|e| themes.blur(e).is_some()),
            "{name}: blur without it"
        );
        write(
            &dir.join("appearance.toml"),
            &format!("color_scheme = \"{name}\"\n[accessibility]\nhigh_contrast = true\n"),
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
                if paint != rgb(palette.accent)[..3]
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
    assert_eq!(publish(&interface, &a11y, &all), Vec::<String>::new());
    assert_eq!(
        (
            interface.double("text-scaling-factor"),
            interface.boolean("enable-animations"),
            a11y.boolean("high-contrast")
        ),
        (1.5, false, true)
    );
    // everything off again puts the apps back
    assert!(publish(&interface, &a11y, &Accessibility::default()).is_empty());
    assert_eq!(
        (
            interface.double("text-scaling-factor"),
            interface.boolean("enable-animations"),
            a11y.boolean("high-contrast")
        ),
        (1.0, true, false)
    );
}
