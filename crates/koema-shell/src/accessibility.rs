//! Acessibilidade, as `[accessibility]` of `appearance.toml` reaches what the Koema Shell, the
//! Painel, the login and the lock screen draw: the text scale in the CSS and in GTK, Menos
//! movimento in GTK, Alto contraste as a variant of the built-in Temas, and the three settings
//! the apps follow (`org.gnome.desktop.interface text-scaling-factor` and `enable-animations`,
//! `org.gnome.desktop.a11y.interface high-contrast`), written as claro ou escuro's `color-scheme`
//! is.

use gtk4::{self as gtk, gio, prelude::*};
use koema_config::appearance::{Accessibility, ColorScheme};

/// GTK's `gtk-xft-dpi` at a text scale of 1: 96 dpi, in 1/1024 of a dpi.
const NORMAL_DPI: f64 = 96.0 * 1024.0;

/// Only `font-size` in px is scaled (not em, pt or `font:`), and it must be applied once: scaling
/// the result again scales it again.
///
/// `css` with each `font-size: Npx` as `N * scale` px: GTK scales the text with no size of its
/// own, but a size in px stays as it is.
pub fn scale_text(css: &str, scale: f64) -> String {
    const NAME: &str = "font-size:";
    if scale == 1.0 {
        return css.to_owned();
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find(NAME) {
        let (head, tail) = rest.split_at(at + NAME.len());
        out.push_str(head);
        let value = tail.trim_start();
        let number = value
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(value.len());
        match (value[..number].parse::<f64>(), value[number..].strip_prefix("px")) {
            (Ok(size), Some(after)) => {
                out.push_str(&tail[..tail.len() - value.len()]);
                out.push_str(&format!("{}px", (size * scale * 100.0).round() / 100.0));
                rest = after;
            }
            _ => rest = tail,
        }
    }
    out.push_str(rest);
    out
}

/// What a built-in Tema's colours are: background, text, border, dimmed, the accents and the
/// other colours with theirs in the variant.
type Base = (
    [u8; 3],
    [u8; 3],
    [u8; 3],
    [u8; 3],
    &'static [[u8; 3]],
    &'static [([u8; 3], [u8; 3])],
);

/// A built-in Tema's CSS in alto contraste: its colours are changed for the ones of the variant
/// (the text and the background as far apart as can be, the borders as strong as the text, no
/// translucency), and every surface gets a border that shows.
pub fn high_contrast(css: &str, scheme: ColorScheme) -> String {
    let p = scheme.high_contrast_palette();
    let (background, text, accent, on_accent, dimmed) = (
        triple(p.background),
        triple(p.text),
        triple(p.accent),
        triple(p.on_accent),
        triple(p.dimmed),
    );
    // each colour of the Tema, which is the one of the variant
    let (base_background, base_text, base_border, base_dimmed, accents, others): Base = match scheme {
        ColorScheme::Dark => (
            [26, 31, 39],
            [240, 242, 246],
            [64, 71, 84],
            [128, 136, 150],
            &[[74, 144, 226], [46, 110, 190], [82, 148, 226], [122, 176, 240]],
            // red buttons and the error text: lighter, for the black
            &[([200, 60, 60], [255, 140, 130])],
        ),
        ColorScheme::Light => (
            [243, 245, 248],
            [32, 37, 46],
            [204, 209, 217],
            [96, 104, 118],
            &[
                [53, 122, 204],
                [30, 92, 168],
                [43, 100, 170],
                [38, 110, 196],
                [20, 90, 170],
                [74, 144, 226],
            ],
            // the reds and the amber: darker, for the white
            &[
                ([200, 60, 60], [160, 20, 30]),
                ([170, 30, 30], [140, 0, 20]),
                ([176, 42, 32], [140, 0, 20]),
                ([150, 82, 0], [110, 55, 0]),
                ([200, 205, 214], [0, 0, 0]),
            ],
        ),
    };
    let on_accent_from = [255, 255, 255];
    let changed = rewrite_colors(css, |rgb, alpha| {
        let opaque = |color: [u8; 3]| (color, 1.0);
        match rgb {
            _ if rgb == base_background => Some(opaque(background)),
            // a veil of the text colour (a hover, a trough): stronger
            _ if rgb == base_text && alpha < 1.0 => Some((text, (alpha * 2.5).min(1.0))),
            _ if rgb == base_text => Some(opaque(text)),
            _ if rgb == base_border => Some(opaque(text)),
            _ if rgb == base_dimmed => Some(opaque(dimmed)),
            _ if rgb == on_accent_from => Some(opaque(on_accent)),
            _ if accents.contains(&rgb) => Some((accent, alpha)),
            _ => others
                .iter()
                .find(|(from, _)| *from == rgb)
                .map(|(_, to)| (*to, alpha)),
        }
    });
    let text = hex(text);
    let accent = hex(accent);
    // the sharing signal, a hex colour, red enough on the black or the white
    let sharing = match scheme {
        ColorScheme::Dark => ("#e5484d", "#ff8a8f"),
        ColorScheme::Light => ("#d12f35", "#a00020"),
    };
    let changed = changed.replace(sharing.0, sharing.1);
    let background = hex(background);
    format!(
        "{changed}\n\
         /* alto contraste: a borda de cada superfície aparece, e o interruptor também */\n\
         .taskbar {{ box-shadow: inset 0 2px 0 {text}; }}\n\
         .island, .calendar-panel, .quick-settings, .start-menu, .notification, .config-errors,\n\
         .key-indicator, .window-switcher, .password-window {{ box-shadow: inset 0 0 0 2px {text}; }}\n\
         .quick-settings switch slider, .calendar-panel-quiet switch > slider {{ border: 2px solid {background}; }}\n\
         .taskbar button:focus-visible, .taskbar .taskbar-item:focus-visible {{ outline: 3px solid {accent}; }}\n"
    )
}

fn triple([r, g, b, _]: [f64; 4]) -> [u8; 3] {
    [r, g, b].map(|c| (c * 255.0).round() as u8)
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// `css` with each `rgb(r, g, b)` and `rgba(r, g, b, a)` that `map` gives a colour for written
/// as that colour, with its alpha.
fn rewrite_colors(css: &str, map: impl Fn([u8; 3], f64) -> Option<([u8; 3], f64)>) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("rgb") {
        let (head, tail) = rest.split_at(at);
        out.push_str(head);
        let parsed = (|| {
            let body = tail.strip_prefix("rgba(").or_else(|| tail.strip_prefix("rgb("))?;
            let (body, after) = body.split_once(')')?;
            let numbers: Vec<f64> = body
                .split(',')
                .map(|n| n.trim().parse().ok())
                .collect::<Option<_>>()?;
            let (rgb, alpha) = match numbers[..] {
                [r, g, b] => ([r, g, b], 1.0),
                [r, g, b, a] => ([r, g, b], a),
                _ => return None,
            };
            Some((rgb.map(|c| c as u8), alpha, after, tail.len() - after.len()))
        })();
        match parsed {
            Some((rgb, alpha, after, length)) => match map(rgb, alpha) {
                Some(([r, g, b], alpha)) if alpha < 1.0 => {
                    out.push_str(&format!("rgba({r}, {g}, {b}, {alpha})"));
                    rest = after;
                }
                Some(([r, g, b], _)) => {
                    out.push_str(&format!("rgb({r}, {g}, {b})"));
                    rest = after;
                }
                None => {
                    out.push_str(&tail[..length]);
                    rest = after;
                }
            },
            None => {
                out.push_str("rgb");
                rest = &tail[3..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// What GTK itself does here: the text scale, and the animations of its own widgets and CSS
/// transitions. In this process only, so it holds in the window mode too.
pub fn apply_to_gtk(settings: &gtk::Settings, accessibility: &Accessibility) {
    settings.set_gtk_xft_dpi((NORMAL_DPI * accessibility.text_scale).round() as i32);
    settings.set_gtk_enable_animations(!accessibility.reduce_motion);
}

/// The settings schema `schema` for `backend`, or `None` when it or `key` is not installed
/// (`gio::Settings` aborts on one that is not).
pub fn settings_of(schema: &str, key: &str, backend: Option<&gio::SettingsBackend>) -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(schema, true))
        .filter(|schema| schema.has_key(key))?;
    Some(gio::Settings::new_full(&schema, backend, None))
}

/// Tells the apps: `text-scaling-factor` and `enable-animations` of `interface` and
/// `high-contrast` of `a11y`, each only when it differs. Returns what could not be written.
pub fn publish(
    interface: &gio::Settings,
    a11y: &gio::Settings,
    accessibility: &Accessibility,
) -> Vec<String> {
    let mut failed = Vec::new();
    let mut check = |result: Result<(), gtk::glib::BoolError>| {
        if let Err(error) = result {
            failed.push(error.to_string());
        }
    };
    if interface.double("text-scaling-factor") != accessibility.text_scale {
        check(interface.set_double("text-scaling-factor", accessibility.text_scale));
    }
    if interface.boolean("enable-animations") == accessibility.reduce_motion {
        check(interface.set_boolean("enable-animations", !accessibility.reduce_motion));
    }
    if a11y.boolean("high-contrast") != accessibility.high_contrast {
        check(a11y.set_boolean("high-contrast", accessibility.high_contrast));
    }
    failed
}

/// Orca's D-Bus service: its name, object and interface (Orca 51).
const ORCA_SERVICE: &str = "org.gnome.Orca1.Service";
const ORCA_PATH: &str = "/org/gnome/Orca1/Service";

/// Has Orca say `message` on the bus of `connection`, if Orca is there (nothing starts it, and
/// no answer is waited for). For what appears with no keyboard focus, which the screen reader
/// does not hear of from the toolkit: the window switcher, the Avisos.
pub fn say_on(connection: &gio::DBusConnection, message: &str) {
    connection.call(
        Some(ORCA_SERVICE),
        ORCA_PATH,
        ORCA_SERVICE,
        "PresentMessage",
        Some(&(message,).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1000,
        gio::Cancellable::NONE,
        |_| {},
    );
}

/// [`say_on`] the session's bus.
pub fn say(message: &str) {
    if let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        say_on(&bus, message);
    }
}
