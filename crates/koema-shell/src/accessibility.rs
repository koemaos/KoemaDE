//! Acessibilidade, as `[accessibility]` of `appearance.toml` reaches what the Koema Shell, the
//! Painel, the login and the lock screen draw: the text scale in the CSS and in GTK, Menos
//! movimento in GTK, Alto contraste as a variant of the built-in Temas, and the three settings
//! the apps follow (`org.gnome.desktop.interface text-scaling-factor` and `enable-animations`,
//! `org.gnome.desktop.a11y.interface high-contrast`), written as claro ou escuro's `color-scheme`
//! is.

use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::appearance::{Accessibility, ColorScheme, Motion};

/// GTK's `gtk-xft-dpi` at a text scale of 1: 96 dpi, in 1/1024 of a dpi.
pub const NORMAL_DPI: f64 = 96.0 * 1024.0;

/// `base` px at a text scale of 1, and as many as the text scale makes of it when GTK's
/// `gtk-xft-dpi` is `dpi`: a gap, or an icon, stays in proportion with the text it sits by.
pub fn scaled(base: i32, dpi: i32) -> i32 {
    let scale = (f64::from(dpi) / NORMAL_DPI).max(1.0);
    (f64::from(base) * scale).round() as i32
}

/// Makes the length `property` of `object` (the "spacing" of a box, the "column-spacing" of a grid,
/// the "pixel-size" of an icon, the "width-request" of anything) `base` px at a text scale of 1
/// and more as the text grows, as long as the object lives.
pub fn length_follows_text(object: &impl IsA<glib::Object>, property: &str, base: i32) {
    if let Some(settings) = gtk::Settings::default() {
        settings
            .bind_property("gtk-xft-dpi", object, property)
            .transform_to(move |_, dpi: i32| Some(scaled(base, dpi)))
            .sync_create()
            .build();
    }
}

/// The text scale GTK draws with now (1 for none).
pub fn text_scale() -> f64 {
    gtk::Settings::default().map_or(1.0, |settings| {
        (f64::from(settings.gtk_xft_dpi()) / NORMAL_DPI).max(1.0)
    })
}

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
            [241, 244, 248],
            [50, 58, 70],
            [169, 178, 191],
            &[[106, 174, 240], [76, 149, 224], [134, 190, 243]],
            // red buttons and the error text: lighter, for the black
            &[([200, 60, 60], [255, 140, 130])],
        ),
        ColorScheme::Light => (
            [243, 245, 248],
            [27, 31, 36],
            [225, 230, 237],
            [91, 100, 114],
            &[[31, 95, 168], [42, 108, 186]],
            // the red, the amber and the copper (the upload line of a graph): darker, for the white
            &[
                ([192, 57, 43], [160, 20, 30]),
                ([143, 95, 7], [110, 55, 0]),
                ([152, 88, 38], [110, 55, 0]),
                ([201, 209, 220], [0, 0, 0]),
                // the green of the camera in the privacy Widget
                ([29, 122, 87], [0, 92, 52]),
            ],
        ),
    };
    // what the text on the accent is: white on the light Tema's, the identity's dark blue on the
    // dark one's (and the white on its red buttons)
    let on_accent_from: &[[u8; 3]] = match scheme {
        ColorScheme::Dark => &[[255, 255, 255], [11, 30, 54]],
        ColorScheme::Light => &[[255, 255, 255]],
    };
    let changed = rewrite_colors(css, |rgb, alpha| {
        let opaque = |color: [u8; 3]| (color, 1.0);
        match rgb {
            _ if rgb == base_background => Some(opaque(background)),
            // a veil of the text colour (a hover, a trough): stronger
            _ if rgb == base_text && alpha < 1.0 => Some((text, (alpha * 2.5).min(1.0))),
            _ if rgb == base_text => Some(opaque(text)),
            _ if rgb == base_border => Some(opaque(text)),
            _ if rgb == base_dimmed => Some(opaque(dimmed)),
            _ if on_accent_from.contains(&rgb) => Some(opaque(on_accent)),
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
    // the same red, lighter, on the Ilha's privacy Widget of the dark Tema (it keeps 3 to 1 on the
    // highlight of its open Painel)
    let changed = changed.replace("#ff6369", sharing.1);
    let background = hex(background);
    // eight copies of the icon under it, each in the colour of the text, bring an arrow drawn at 35%
    // to 98%
    let cover = vec![format!("0 0 {text}"); 8].join(", ");
    format!(
        "{changed}\n\
         /* alto contraste: a borda de cada superfície aparece, e o interruptor também */\n\
         .taskbar {{ box-shadow: inset 0 2px 0 {text}; }}\n\
         /* o ícone da rede sem conexão: o tema de ícones apaga as setas (35%), e aqui nada fica apagado; cada sombra é uma cópia dele na cor do texto */\n\
         .island-network.offline image {{ -gtk-icon-shadow: {cover}; }}\n\
         .island, .calendar-panel, .quick-settings, .widget-panel, .start-menu, .notification, .config-errors,\n\
         .key-indicator, .window-switcher, .capture-bar, .password-window {{ box-shadow: inset 0 0 0 2px {text}; }}\n\
         .window-switcher {{ border-color: {text}; }}\n\
         .quick-settings switch slider, .calendar-panel-quiet switch > slider, .network-panel switch slider, .bluetooth-panel switch slider {{ border: 2px solid {background}; }}\n\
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
    apply_to_gtk_with(settings, accessibility, &Motion::default());
}

/// [`apply_to_gtk`] with the level of the animations: GTK animates only when neither "Menos
/// movimento" nor the level "none" says not to. The speed is not GTK's to take: it is in the CSS
/// ([`scale_motion`]).
pub fn apply_to_gtk_with(settings: &gtk::Settings, accessibility: &Accessibility, motion: &Motion) {
    settings.set_gtk_xft_dpi((NORMAL_DPI * accessibility.text_scale).round() as i32);
    settings.set_gtk_enable_animations(motion.in_force(accessibility.reduce_motion).animates());
    keep_the_focus_ring(settings);
    SPEED.set(motion.speed);
}

/// The ring of the keyboard stays where the keyboard is: GTK takes it off a few seconds after the
/// last key, and a person who led the keyboard to a Widget and reads would lose where it is. The
/// property is GTK's, in a version that has it; it holds for every window of the process, till a
/// press of the pointer.
fn keep_the_focus_ring(settings: &gtk::Settings) {
    const TIMEOUT: &str = "gtk-keyboard-focus-visible-timeout";
    if settings.find_property(TIMEOUT).is_some() {
        settings.set_property(TIMEOUT, 0i32);
    }
}

thread_local! {
    static SPEED: std::cell::Cell<f64> = const { std::cell::Cell::new(1.0) };
}

/// The speed of the animations `apply_to_gtk_with` last set on this thread, which is GTK's: for
/// the code that times something beside a CSS animation, as the CSS runs at it ([`scale_motion`]).
pub fn speed() -> f64 {
    SPEED.get()
}

/// `css` with the time of each `transition` and `animation` (and their `-duration` and `-delay`)
/// divided by `speed`, as CSS writes a time (`83ms`, `.2s`): at twice the speed, half the time.
/// GTK only turns animations on or off; the times are in the sheets, a Tema's own included, so
/// this is how the speed reaches them. Only those declarations: a `min-height`, a keyframe's
/// name or a curve is left as it is, and a `speed` of 1 (or no sensible one) gives the CSS back
/// as it came.
pub fn scale_motion(css: &str, speed: f64) -> String {
    const NAMES: [&str; 6] = [
        "transition",
        "transition-duration",
        "transition-delay",
        "animation",
        "animation-duration",
        "animation-delay",
    ];
    if speed == 1.0 || !speed.is_finite() || speed <= 0.0 {
        return css.to_owned();
    }
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let (mut at, mut copied) = (0, 0);
    while at < css.len() {
        let name_starts = css[at..].starts_with("transition") || css[at..].starts_with("animation");
        // not the end of a longer name, such as `-gtk-transition`
        let whole =
            at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'-' | b'_'));
        if name_starts && whole {
            let name_end = css[at..]
                .find(|c: char| !(c.is_ascii_lowercase() || c == '-'))
                .map_or(css.len(), |n| at + n);
            let after = css[name_end..].trim_start();
            if NAMES.contains(&&css[at..name_end]) && after.starts_with(':') {
                let value = css.len() - after.len() + 1;
                let end = css[value..].find([';', '}']).map_or(css.len(), |n| value + n);
                out.push_str(&css[copied..value]);
                out.push_str(&scale_times(&css[value..end], speed));
                (at, copied) = (end, end);
                continue;
            }
        }
        at += css[at..].chars().next().map_or(1, char::len_utf8);
    }
    out.push_str(&css[copied..]);
    out
}

/// The times of the value of a declaration, divided by `speed`.
fn scale_times(value: &str, speed: f64) -> String {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let (mut at, mut copied) = (0, 0);
    while at < bytes.len() {
        let number = bytes[at].is_ascii_digit() || bytes[at] == b'.';
        // a number of its own, not the end of a name such as `slide-2s`
        let alone = at == 0 || bytes[at - 1].is_ascii_whitespace() || bytes[at - 1] == b',';
        if !(number && alone) {
            at += 1;
            continue;
        }
        let end = (at..bytes.len())
            .find(|&n| !(bytes[n].is_ascii_digit() || bytes[n] == b'.'))
            .unwrap_or(bytes.len());
        let unit = match &value[end..] {
            rest if rest.starts_with("ms") => 2,
            rest if rest.starts_with('s') => 1,
            _ => 0,
        };
        let finished = end + unit;
        let ends_there = finished == bytes.len()
            || !(bytes[finished].is_ascii_alphanumeric() || matches!(bytes[finished], b'-' | b'_'));
        match value[at..end].parse::<f64>() {
            Ok(time) if unit > 0 && ends_there => {
                out.push_str(&value[copied..at]);
                out.push_str(&format!(
                    "{}{}",
                    (time / speed * 100.0).round() / 100.0,
                    &value[end..finished]
                ));
                (at, copied) = (finished, finished);
            }
            _ => at = end.max(at + 1),
        }
    }
    out.push_str(&value[copied..]);
    out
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
/// `high-contrast` of `a11y`, each only when it differs; the apps animate unless "Menos
/// movimento" or the level "none" says not to. Returns what could not be written.
pub fn publish(
    interface: &gio::Settings,
    a11y: &gio::Settings,
    accessibility: &Accessibility,
    motion: &Motion,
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
    let animates = motion.in_force(accessibility.reduce_motion).animates();
    if interface.boolean("enable-animations") != animates {
        check(interface.set_boolean("enable-animations", animates));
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
