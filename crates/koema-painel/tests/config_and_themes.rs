//! "Configuração e Temas": what a page of the Painel de Configurações writes when an option is
//! changed or reset, the file read again after a change by hand, and the Painel's own style
//! sheet. No window, graphical session or D-Bus: GTK only parses CSS here. Each case gets its own
//! directory standing for `~/.config/koema/`.

use std::path::{Path, PathBuf};

use gtk4::gio;
use koema_config::{
    appearance::ColorScheme,
    koemawm::{Animations, Effects, Frame, Koemawm, Layout, Level, Light, Minimize, Quality},
    load,
    shell::{Clock, Shell},
    toml_edit::{Array, Item, value},
};
use koema_painel::{
    Control, Page, Setting, animations, appearance, change, css, css_with, effects, energia, keyboard, mouse,
    query::Running,
    taskbar, themes, windows,
    xkb::{self, XkbList, XkbValue},
};
use koema_shell::{
    pinned,
    theme::{self, Themes},
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("painel-config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn option<'a>(page: &'a Page, path: &[&str]) -> &'a Setting {
    page.settings.iter().find(|s| s.path == path).unwrap()
}

fn shown(dir: &Path, path: &[&str]) -> String {
    let page = appearance::page(dir);
    option(&page, path).value.as_str().unwrap().to_owned()
}

const COMMENTED: &str = "\
# o meu arquivo
color_scheme = \"dark\" # à noite

[wallpaper]
# minha foto
image = \"/fotos/praia.jpg\"
future_key = 3
";

#[test]
fn a_change_writes_its_key_and_keeps_comments_order_and_unknown_keys() {
    let dir = config_dir("change");
    let file = dir.join("appearance.toml");
    std::fs::write(&file, COMMENTED).unwrap();
    let page = appearance::page(&dir);
    change(&dir, option(&page, &["color_scheme"]), Some(value("light"))).unwrap();
    change(&dir, option(&page, &["wallpaper", "mode"]), Some(value("center"))).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        COMMENTED
            .replace("\"dark\" # à noite", "\"light\" # à noite")
            .replace("future_key = 3\n", "future_key = 3\nmode = \"center\"\n")
    );
    assert_eq!(shown(&dir, &["color_scheme"]), "light");
    assert_eq!(shown(&dir, &["wallpaper", "mode"]), "center");
}

#[test]
fn without_the_file_a_change_makes_it_with_that_key_alone() {
    let dir = config_dir("new-file");
    let page = appearance::page(&dir);
    change(
        &dir,
        option(&page, &["wallpaper", "color"]),
        Some(value("#802020")),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("appearance.toml")).unwrap(),
        "[wallpaper]\ncolor = \"#802020\"\n"
    );
}

/// Review, item 4: the file keeps only what differs from the default (ADR 0008), whichever way
/// the default is chosen: a switch, a slider, a list or the terminal's "Padrão" set to the
/// default take the key out, as the reset button does.
#[test]
fn choosing_the_default_value_takes_the_key_out() {
    let dir = config_dir("default-chosen");
    let file = dir.join("koemawm.toml");
    std::fs::write(
        &file,
        "[keyboard]\nrepeat_delay = 300\noptions = [\"caps:escape\"]\n\n[shortcuts]\n\
         super_tap = false\nterminal = \"foot.desktop\"\n",
    )
    .unwrap();
    let programs = koema_painel::shortcuts::Programs { terminals: vec![] };
    let keyboard = |dir: &Path| keyboard::page(dir, None, xkb::registry());
    let atalhos = |dir: &Path| koema_painel::shortcuts::page_for(dir, None, &programs);
    change(
        &dir,
        option(&keyboard(&dir), &["keyboard", "repeat_delay"]),
        Some(value(200)),
    )
    .unwrap();
    let options = option(&keyboard(&dir), &["keyboard", "options"]).clone();
    let Control::Xkb(list) = &options.control else {
        panic!()
    };
    change(&dir, &options, Some(list.removed(0))).unwrap();
    change(
        &dir,
        option(&atalhos(&dir), &["shortcuts", "super_tap"]),
        Some(value(true)),
    )
    .unwrap();
    change(
        &dir,
        option(&atalhos(&dir), &["shortcuts", "terminal"]),
        Some(value("")),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[keyboard]\n\n[shortcuts]\n"
    );
}

#[test]
fn choosing_the_default_value_and_reset_take_the_key_out() {
    let dir = config_dir("reset");
    let file = dir.join("appearance.toml");
    std::fs::write(&file, COMMENTED).unwrap();
    let page = appearance::page(&dir);
    let scheme = option(&page, &["color_scheme"]);
    // the default chosen by hand takes the key out, with its comment beside it
    change(&dir, scheme, Some(value("dark"))).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        COMMENTED.replace("color_scheme = \"dark\" # à noite\n", "")
    );
    assert!(!option(&appearance::page(&dir), &["color_scheme"]).written);
    // reset: the file keeps only what differs from the default
    for path in [&["color_scheme"][..], &["wallpaper", "image"]] {
        change(&dir, option(&page, path), None).unwrap();
    }
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        text, "# o meu arquivo\n\n[wallpaper]\n# minha foto\nfuture_key = 3\n",
        "{text}"
    );
    let page = appearance::page(&dir);
    for path in [&["color_scheme"][..], &["wallpaper", "image"]] {
        assert!(!option(&page, path).written, "{path:?}");
    }
    assert!(
        option(&page, &["wallpaper", "image"]).value.is_none(),
        "the Plumagem: the key left out"
    );
}

#[test]
fn a_file_that_is_not_toml_is_never_written() {
    let dir = config_dir("broken");
    let file = dir.join("appearance.toml");
    let broken = "color_scheme = \"light\"\n[wallpaper\n";
    std::fs::write(&file, broken).unwrap();
    let page = appearance::page(&dir);
    let error = change(&dir, option(&page, &["color_scheme"]), Some(value("dark"))).unwrap_err();
    assert_eq!(error.line, Some(2));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

/// `koemawm.toml` with another set's entry, the set of [`TWO_MONITORS`] and other keys.
const ARRANGED: &str = "\
# o meu koemawm.toml
[keyboard]
repeat_delay = 300 # devagar

# só o notebook
[[arrangement]]
[[arrangement.monitor]]
connector = \"eDP-1\"
scale = 2

# na mesa
[[arrangement]]
[[arrangement.monitor]]
connector = \"DP-1\"
[[arrangement.monitor]]
connector = \"eDP-1\"
x = 1920
";

/// koemaWM's `outputs` answer with two monitors side by side.
const TWO_MONITORS: &str = r#"{"version":1,"ok":[
  {"connector":"DP-1","make":"","model":"","serial":"","id":{"connector":"DP-1"},
   "enabled":true,"modes":[{"width":1920,"height":1080,"refresh_mhz":60000,"preferred":true}],
   "current_mode":0,"logical":{"x":0,"y":0,"width":1920,"height":1080},"scale":1.0},
  {"connector":"eDP-1","make":"","model":"","serial":"","id":{"connector":"eDP-1"},
   "enabled":true,"modes":[{"width":1920,"height":1080,"refresh_mhz":60000,"preferred":true}],
   "current_mode":0,"logical":{"x":1920,"y":0,"width":1920,"height":1080},"scale":1.0}
]}"#;

#[test]
fn the_monitores_page_writes_its_sets_entry_alone_and_going_back_writes_the_file_as_it_was() {
    use koema_painel::{monitors, query};
    let dir = config_dir("monitors");
    let file = dir.join("koemawm.toml");
    std::fs::write(&file, ARRANGED).unwrap();
    let session = query::parse(r#"{"version":1,"ok":{"mode":"real-session","modifier":"super"}}"#);
    let mut page = monitors::Monitors::read(&dir, session, query::parse(TWO_MONITORS));
    let now = std::time::Instant::now();
    // the laptop dragged under the monitor on the desk
    page.change(
        monitors::Change::Place {
            monitor: 1,
            x: 0,
            y: 1100,
        },
        now,
    )
    .unwrap();
    let loaded = koema_config::load(&dir, &koema_config::koemawm::Koemawm::default());
    assert_eq!(loaded.errors, []);
    let places: Vec<Vec<(i32, i32)>> = loaded
        .config
        .arrangement
        .iter()
        .map(|set| set.monitors.iter().map(|m| (m.x, m.y)).collect())
        .collect();
    assert_eq!(places, [vec![(0, 0)], vec![(0, 0), (0, 1080)]]);
    assert_eq!(loaded.config.arrangement[0].monitors[0].scale, Some(2.0));
    assert_eq!(loaded.config.keyboard.repeat_delay, 300);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("# o meu koemawm.toml\n[keyboard]\nrepeat_delay = 300 # devagar\n"),
        "{text}"
    );
    page.undo().unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), ARRANGED);
}

#[test]
fn a_change_by_hand_shows_when_the_page_is_read_again() {
    let dir = config_dir("by-hand");
    assert_eq!(shown(&dir, &["color_scheme"]), "dark");
    std::fs::write(dir.join("appearance.toml"), "color_scheme = \"light\"\n").unwrap();
    assert_eq!(shown(&dir, &["color_scheme"]), "light");
}

/// What GTK's parser finds wrong in `css`, warnings aside, without a display: through the
/// shell's check of a Tema, which keeps GTK's parser to one test thread at a time.
fn css_errors(css: &str) -> Vec<String> {
    // one folder for each test thread: two tests parse at the same time
    let dir = config_dir(&format!("css-{:?}", std::thread::current().id()));
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(dir.join("themes/painel.css"), css).unwrap();
    theme::read(&dir, "painel.css")
        .err()
        .into_iter()
        .flatten()
        .map(|error| error.to_string())
        .collect()
}

#[test]
fn the_painels_style_sheet_parses_in_each_scheme_with_its_palette() {
    assert_eq!(
        css_errors(".koema-painel { colr: @undefined; }").len(),
        1,
        "the check sees an error"
    );
    for (scheme, background) in [
        (ColorScheme::Dark, "rgb(32, 37, 46)"),
        (ColorScheme::Light, "rgb(243, 245, 248)"),
    ] {
        let css = css(scheme);
        assert_eq!(css_errors(&css), Vec::<String>::new(), "{scheme:?}");
        assert!(
            css.contains(&format!("@define-color koema_background {background};")),
            "{scheme:?}: {css}"
        );
    }
}

/// The Painel's style sheet in alto contraste has the palette of the variant, the
/// text on the accent in its own colour, and its text at the scale.
#[test]
fn the_painels_style_sheet_follows_high_contrast_and_the_text_scale() {
    use koema_config::appearance::Accessibility;
    let plain = css(ColorScheme::Dark);
    let both = Accessibility {
        text_scale: 1.5,
        high_contrast: true,
        ..Accessibility::default()
    };
    let css = css_with(ColorScheme::Dark, &both);
    assert_eq!(css_errors(&css), Vec::<String>::new());
    assert!(
        css.contains("@define-color koema_background rgb(0, 0, 0);"),
        "{css}"
    );
    assert!(
        css.contains("@define-color koema_on_accent rgb(0, 0, 0);"),
        "{css}"
    );
    assert!(plain.contains("@define-color koema_on_accent rgb(255, 255, 255);"));
    // the sheet's 14px of the page text is 21px
    assert!(plain.contains("font-size: 14px;") && css.contains("font-size: 21px;"));
    assert!(!css.contains("font-size: 14px;"));
}

fn option_of<'a>(page: &'a Page, path: &[&str]) -> &'a Setting {
    page.settings.iter().find(|s| s.path == path).unwrap()
}

/// The Painel writes the Tema chosen in the list and the bar's model takes it; one
/// with an error leaves the bar's Tema in force; Automático takes the key out.
#[test]
fn choosing_a_tema_writes_it_the_bar_takes_it_and_automatico_takes_the_key_out() {
    let dir = config_dir("tema");
    let file = dir.join("shell.toml");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(dir.join("themes/mine.css"), ".taskbar { min-height: 40px; }\n").unwrap();
    std::fs::write(dir.join("themes/broken.css"), ".taskbar { color: notacolor; }\n").unwrap();
    std::fs::write(
        &file,
        "# o meu\ntheme = \"Koema Claro\" # de dia\nclock = \"12h\"\n",
    )
    .unwrap();
    let mut bar = Themes::new(dir.clone());
    bar.reload().unwrap();

    let tema = |dir: &Path| option_of(&themes::page(dir), &["theme"]).clone();
    change(&dir, &tema(&dir), Some(value("mine.css"))).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# o meu\ntheme = \"mine.css\" # de dia\nclock = \"12h\"\n"
    );
    assert_eq!(bar.reload(), Ok(true));
    assert_eq!(bar.css(), ".taskbar { min-height: 40px; }\n", "the bar takes it");

    change(&dir, &tema(&dir), Some(value("broken.css"))).unwrap();
    assert!(bar.reload().is_err());
    assert_eq!(
        bar.css(),
        ".taskbar { min-height: 40px; }\n",
        "the one in force stays"
    );

    // Automático
    change(&dir, &tema(&dir), None).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# o meu\nclock = \"12h\"\n"
    );
    assert!(!tema(&dir).written);
    assert_eq!(bar.reload(), Ok(true));
    assert_eq!(bar.css(), theme::read(&dir, "Koema Escuro").unwrap().css);
}

/// The pinned apps, reordered and taken out by the Painel, are what the bar reads;
/// reset pins the defaults again.
#[test]
fn reordering_and_removing_the_pinned_apps_writes_the_list_and_reset_pins_the_defaults() {
    let dir = config_dir("pinned");
    let file = dir.join("pinned.toml");
    let apps = |dir: &Path| option_of(&taskbar::page(dir), &["apps"]).clone();
    let list = |ids: &[&str]| value(ids.iter().copied().collect::<Array>());

    // without the file, the first change starts from the defaults the bar shows
    assert_eq!(apps(&dir).value.to_string(), apps(&dir).default.to_string());
    change(
        &dir,
        &apps(&dir),
        Some(list(&["b.desktop", "a.desktop", "c.desktop"])),
    )
    .unwrap();
    assert_eq!(
        pinned::read(&dir),
        Ok(Some(vec![
            "b.desktop".into(),
            "a.desktop".into(),
            "c.desktop".into()
        ]))
    );

    std::fs::write(&file, "# fixados\napps = [\"b.desktop\", \"a.desktop\"] # meus\n").unwrap();
    change(&dir, &apps(&dir), Some(list(&["a.desktop"]))).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# fixados\napps = [\"a.desktop\"] # meus\n"
    );
    assert_eq!(pinned::read(&dir), Ok(Some(vec!["a.desktop".into()])));

    change(&dir, &apps(&dir), None).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "# fixados\n");
    assert_eq!(pinned::read(&dir), Ok(None), "the bar pins its defaults");
    assert!(!apps(&dir).written);
    let default = pinned::default(&gio::AppInfo::all());
    let shown: Vec<_> = apps(&dir)
        .value
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(shown, default);
}

/// The clock's format, written by the Painel, is the shell's.
#[test]
fn the_clock_format_chosen_is_written_and_read_as_the_bar_reads_it() {
    let dir = config_dir("clock");
    let clock = option_of(&taskbar::page(&dir), &["clock"]).clone();
    change(&dir, &clock, Some(value("12h-date"))).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("shell.toml")).unwrap(),
        "clock = \"12h-date\"\n"
    );
    assert_eq!(load(&dir, &Shell::default()).config.clock, Clock::Hours12Date);
}

/// Each option of the Janelas and Efeitos de Fundo pages writes its own key, as the
/// view writes it (an integer slider as an integer), and koemaWM and the shell read it back.
#[test]
fn the_windows_and_effects_options_write_their_keys_read_as_koemawm_and_the_shell_read_them() {
    let dir = config_dir("windows-effects");
    let windows = |dir: &Path| windows::page(dir);
    for (path, written) in [
        (&["frame", "corner_radius"][..], value(0)),
        (&["frame", "shadow"], value(false)),
        (&["workspaces", "initial"], value(3)),
    ] {
        change(&dir, option(&windows(&dir), path), Some(written)).unwrap();
    }
    let blur = option(&effects::page(&dir, None), &["blur_strength"]).clone();
    change(&dir, &blur, Some(value(0.67))).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("koemawm.toml")).unwrap(),
        "[frame]\ncorner_radius = 0\nshadow = false\n\n[workspaces]\ninitial = 3\n"
    );
    let koemawm = load(&dir, &Koemawm::default());
    assert!(koemawm.errors.is_empty(), "{:?}", koemawm.errors);
    let frame = Frame {
        corner_radius: 0,
        shadow: false,
    };
    assert_eq!(
        (koemawm.config.frame, koemawm.config.workspaces.initial),
        (frame, 3)
    );
    assert_eq!(load(&dir, &Shell::default()).config.blur_strength, 0.67);

    change(&dir, option(&windows(&dir), &["frame", "shadow"]), None).unwrap();
    assert!(load(&dir, &Koemawm::default()).config.frame.shadow, "reset");
}

/// The Animações options and the quality and the light of Efeitos de Fundo each
/// write their key in `koemawm.toml` where it is, a comment of the user's and the order of the
/// file kept, and koemaWM reads them back; the default, chosen or by the reset, takes it out.
#[test]
fn the_animations_quality_and_light_options_write_their_keys_in_place() {
    let dir = config_dir("animations-effects");
    let file = dir.join("koemawm.toml");
    std::fs::write(
        &file,
        "# o meu koemaWM\n[effects]\nlight = \"top\" # de cima\n\n[animations]\n# devagar\n\
         duration_factor = 2.0\n\n[frame]\nshadow = false\n",
    )
    .unwrap();
    let effects = |dir: &Path| effects::page(dir, None);
    let animations = |dir: &Path| animations::page(dir, None);
    change(
        &dir,
        option(&effects(&dir), &["effects", "light"]),
        Some(value("bottom_right")),
    )
    .unwrap();
    change(
        &dir,
        option(&effects(&dir), &["effects", "quality"]),
        Some(value("low")),
    )
    .unwrap();
    let animation = |path: &[&str], written: Item| {
        change(&dir, option(&animations(&dir), path), Some(written)).unwrap();
    };
    animation(&["animations", "duration_factor"], value(0.5));
    animation(&["animations", "minimize"], value("genie"));
    animation(&["animations", "enabled"], value(false));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# o meu koemaWM\n[effects]\nlight = \"bottom_right\" # de cima\nquality = \"low\"\n\n\
         [animations]\n# devagar\nduration_factor = 0.5\nminimize = \"genie\"\nenabled = false\n\n\
         [frame]\nshadow = false\n"
    );
    let koemawm = load(&dir, &Koemawm::default());
    assert!(koemawm.errors.is_empty(), "{:?}", koemawm.errors);
    assert_eq!(
        koemawm.config.effects,
        Effects {
            quality: Quality::Fixed(Level::Low),
            light: Light::BottomRight
        }
    );
    assert_eq!(
        koemawm.config.animations,
        Animations {
            enabled: false,
            duration_factor: 0.5,
            minimize: Minimize::Genie
        }
    );

    // turned off, the duration is not changed, only goes back to its default
    let duration = option(&animations(&dir), &["animations", "duration_factor"]).clone();
    assert!(change(&dir, &duration, Some(value(1.0))).is_err());
    change(&dir, &duration, None).unwrap();
    change(&dir, option(&effects(&dir), &["effects", "light"]), None).unwrap();
    change(
        &dir,
        option(&effects(&dir), &["effects", "quality"]),
        Some(value("auto")),
    )
    .unwrap();
    change(
        &dir,
        option(&animations(&dir), &["animations", "enabled"]),
        Some(value(true)),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# o meu koemaWM\n[effects]\n\n[animations]\n# devagar\nminimize = \"genie\"\n\n\
         [frame]\nshadow = false\n"
    );
}

/// The layouts, added, reordered and taken out as the Teclado page's list does it, and
/// the options, are written as koemaWM reads them, the first one first; the rest of the file
/// stays.
#[test]
fn the_layouts_and_options_lists_write_their_keys_in_their_order() {
    let dir = config_dir("keyboard");
    let file = dir.join("koemawm.toml");
    std::fs::write(&file, "# meu teclado\n[keyboard]\nrepeat_rate = 30 # rápido\n").unwrap();
    let layout = |layout: &str, variant: &str| Layout {
        layout: layout.into(),
        variant: variant.into(),
    };
    // each edit as the list on the page makes it, from the file as it is then
    let edit = |path: &'static [&'static str], key: &dyn Fn(&XkbList) -> Item| {
        let page = keyboard::page(&dir, None, xkb::registry());
        let setting = option(&page, path);
        let Control::Xkb(list) = &setting.control else {
            panic!("{:?}", setting.control)
        };
        change(&dir, setting, Some(key(list))).unwrap();
    };
    let layouts = &["keyboard", "layouts"][..];
    let added = |value: Layout| move |list: &XkbList| list.added(&XkbValue::Layout(value.clone()));
    edit(layouts, &added(layout("br", "")));
    edit(layouts, &added(layout("us", "intl")));
    edit(layouts, &|list| list.moved(1, true));
    edit(&["keyboard", "options"], &|list| {
        list.added(&XkbValue::Option("caps:escape".into()))
    });
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# meu teclado\n[keyboard]\nrepeat_rate = 30 # rápido\n\
         layouts = [{ layout = \"us\", variant = \"intl\" }, { layout = \"br\" }]\n\
         options = [\"caps:escape\"]\n"
    );
    let keyboard = load(&dir, &Koemawm::default());
    assert!(keyboard.errors.is_empty(), "{:?}", keyboard.errors);
    assert_eq!(
        keyboard.config.keyboard.layouts,
        [layout("us", "intl"), layout("br", "")],
        "the first one is the one at the start"
    );
    assert_eq!(keyboard.config.keyboard.options, ["caps:escape"]);

    // the first moved down, then the first taken out; the last option taken out leaves an
    // empty list, which is the system's
    edit(layouts, &|list| list.moved(0, false));
    edit(layouts, &|list| list.removed(0));
    edit(&["keyboard", "options"], &|list| list.removed(0));
    let keyboard = load(&dir, &Koemawm::default()).config.keyboard;
    assert_eq!(
        (keyboard.layouts, keyboard.options),
        (vec![layout("us", "intl")], vec![])
    );
    assert_eq!(keyboard.repeat_rate, 30);

    // four is the most: a fifth is not added
    for (name, variant) in [("br", ""), ("de", ""), ("fr", "")] {
        edit(layouts, &added(layout(name, variant)));
    }
    edit(layouts, &added(layout("it", "")));
    assert_eq!(load(&dir, &Koemawm::default()).config.keyboard.layouts.len(), 4);
}

/// Each repetition, mouse and touchpad option writes its own key, as the view writes
/// it, and koemaWM reads it.
#[test]
fn the_repetition_mouse_and_touchpad_options_each_write_their_key() {
    let dir = config_dir("mouse");
    let real = Running {
        touchpads: Some(1),
        ..Running::default()
    };
    let cases = [
        (&["keyboard", "repeat_delay"][..], value(650)),
        (&["keyboard", "repeat_rate"], value(40)),
        (&["mouse", "speed"], value(-0.3)),
        (&["mouse", "acceleration"], value(false)),
        (&["mouse", "natural_scroll"], value(true)),
        (&["mouse", "left_handed"], value(true)),
        (&["touchpad", "speed"], value(0.5)),
        (&["touchpad", "acceleration"], value(false)),
        (&["touchpad", "natural_scroll"], value(true)),
        (&["touchpad", "tap_to_click"], value(false)),
        (&["touchpad", "two_finger_click"], value(true)),
        (&["touchpad", "disable_while_typing"], value(false)),
    ];
    for (path, written) in cases {
        let pages = [
            keyboard::page(&dir, Some(&real), xkb::registry()),
            mouse::page(&dir, Some(&real)),
        ];
        let setting = pages
            .iter()
            .flat_map(|p| &p.settings)
            .find(|s| s.path == path)
            .unwrap();
        assert!(setting.dimmed.is_none(), "{}", setting.name);
        change(&dir, setting, Some(written)).unwrap();
    }
    let loaded = load(&dir, &Koemawm::default());
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    let config = loaded.config;
    assert_eq!(
        (config.keyboard.repeat_delay, config.keyboard.repeat_rate),
        (650, 40)
    );
    assert_eq!(
        config.mouse,
        koema_config::koemawm::Mouse {
            speed: Some(-0.3),
            acceleration: Some(false),
            natural_scroll: true,
            left_handed: Some(true),
        }
    );
    assert_eq!(
        config.touchpad,
        koema_config::koemawm::Touchpad {
            speed: Some(0.5),
            acceleration: Some(false),
            natural_scroll: true,
            tap_to_click: false,
            two_finger_click: Some(true),
            disable_while_typing: Some(false),
        }
    );
}

/// What the Atalhos page writes to koemawm.toml.
mod shortcuts_page {
    use koema_config::shortcuts::{Action, Keys, Modifier};
    use koema_painel::shortcuts::{self, Recorded, Target};

    use super::config_dir;

    const FILE: &str = "\
# meus atalhos
[shortcuts]
maximize_window = \"Mod+Shift+Up\" # gosto assim
terminal = \"foot.desktop\"

[[shortcuts.custom]]
keys = \"Mod+G\"
command = [\"firefox\"]

[keyboard]
repeat_delay = 300
";

    fn read(dir: &std::path::Path) -> (String, koema_config::shortcuts::Shortcuts) {
        let text = std::fs::read_to_string(dir.join("koemawm.toml")).unwrap();
        let mut in_force = koema_config::koemawm::Koemawm::default();
        in_force.shortcuts.modifier = Modifier::Super;
        let loaded = koema_config::load(dir, &in_force);
        assert_eq!(loaded.errors, vec![], "{text}");
        (text, loaded.config.shortcuts)
    }

    fn keys(text: &str) -> Keys {
        Keys::parse(text).unwrap()
    }

    #[test]
    fn taking_another_actions_combination_writes_both_keys_and_keeps_the_rest() {
        let dir = config_dir("shortcuts-replace");
        std::fs::write(dir.join("koemawm.toml"), FILE).unwrap();
        let in_force = shortcuts::in_force(&dir, Some(Modifier::Super));
        let close = Target::Action(Action::CloseWindow);
        let Recorded::Clash { replace, .. } = shortcuts::record(&in_force, &close, keys("Mod+Shift+Up"))
        else {
            panic!()
        };
        shortcuts::apply(&dir, Modifier::Super, &replace.unwrap()).unwrap();

        let (text, shortcuts) = read(&dir);
        assert!(text.starts_with("# meus atalhos\n[shortcuts]\n"), "{text}");
        assert!(text.contains("maximize_window = \"\" # gosto assim"), "{text}");
        assert!(text.contains("repeat_delay = 300"), "{text}");
        assert_eq!(shortcuts.keys(Action::CloseWindow), Some(keys("Mod+Shift+Up")));
        assert_eq!(shortcuts.keys(Action::MaximizeWindow), None);
        assert_eq!(shortcuts.terminal, "foot.desktop");
    }

    #[test]
    fn a_users_shortcut_is_made_edited_and_deleted_in_the_file() {
        let dir = config_dir("shortcuts-custom");
        std::fs::write(dir.join("koemawm.toml"), FILE).unwrap();
        let record = |target: Target, combination: &str| {
            let in_force = shortcuts::in_force(&dir, Some(Modifier::Super));
            let Recorded::Write(changes) = shortcuts::record(&in_force, &target, keys(combination)) else {
                panic!()
            };
            shortcuts::apply(&dir, Modifier::Super, &changes).unwrap();
        };
        record(
            Target::Custom {
                index: None,
                command: vec!["foot".into(), "--title".into(), "meu terminal".into()],
            },
            "Mod+Ctrl+Return",
        );
        let (_, made) = read(&dir);
        assert_eq!(made.custom.len(), 2);
        assert_eq!(made.custom[1].command, ["foot", "--title", "meu terminal"]);

        record(
            Target::Custom {
                index: Some(0),
                command: vec!["chromium".into()],
            },
            "Mod+G",
        );
        let (text, edited) = read(&dir);
        assert_eq!(edited.custom[0].command, ["chromium"]);
        assert_eq!(edited.custom[0].keys, keys("Mod+G"));
        assert!(text.starts_with("# meus atalhos\n"), "{text}");

        for _ in 0..2 {
            let in_force = shortcuts::in_force(&dir, Some(Modifier::Super));
            shortcuts::apply(&dir, Modifier::Super, &shortcuts::delete_custom(&in_force, 0)).unwrap();
        }
        let (text, deleted) = read(&dir);
        assert!(deleted.custom.is_empty());
        assert!(!text.contains("custom"), "{text}");
        assert!(text.contains("repeat_delay = 300"), "{text}");
    }

    #[test]
    fn every_action_back_to_its_default_in_one_write_keeps_the_rest() {
        let dir = config_dir("shortcuts-reset-all");
        let file = FILE.replace(
            "terminal",
            "close_window = \"\"\nunminimize_window = \"Mod+U\"\nterminal",
        );
        std::fs::write(dir.join("koemawm.toml"), file).unwrap();
        shortcuts::apply(
            &dir,
            Modifier::Super,
            &shortcuts::reset_all(&shortcuts::in_force(&dir, Some(Modifier::Super))).unwrap(),
        )
        .unwrap();
        let (text, shortcuts) = read(&dir);
        assert_eq!(shortcuts.changed, vec![]);
        assert_eq!(shortcuts.custom.len(), 1);
        assert_eq!(shortcuts.terminal, "foot.desktop");
        assert!(text.starts_with("# meus atalhos\n[shortcuts]\n"), "{text}");
    }

    #[test]
    fn leaving_an_action_without_a_shortcut_writes_an_empty_combination() {
        let dir = config_dir("shortcuts-remove");
        shortcuts::apply(&dir, Modifier::Super, &shortcuts::remove(Action::OpenTerminal)).unwrap();
        let (text, shortcuts) = read(&dir);
        assert_eq!(text, "[shortcuts]\nopen_terminal = \"\"\n");
        assert_eq!(shortcuts.keys(Action::OpenTerminal), None);
    }
}

/// Review, item 1: a page never writes a whole list over one the file holds in error (an entry
/// it cannot read, or shortcuts that clash): the page cannot show the user's entries, so writing
/// its own would lose them. The file stays as the user wrote it, comments and all.
mod lists_in_error {
    use koema_config::{
        koemawm::Layout,
        shortcuts::{Action, Keys, Modifier},
        toml_edit::{Array, value},
    };
    use koema_painel::{
        Control, change, keyboard,
        shortcuts::{self, Recorded, Target},
        taskbar,
        xkb::{self, XkbValue},
    };

    use super::{config_dir, option_of};

    /// Writes `text` as `file` of a new directory, runs `write` on it, and gives the file then.
    fn after(name: &str, file: &str, text: &str, write: impl Fn(&std::path::Path)) -> String {
        let dir = config_dir(name);
        std::fs::write(dir.join(file), text).unwrap();
        write(&dir);
        std::fs::read_to_string(dir.join(file)).unwrap()
    }

    /// A new shortcut of the user's, as the page records it.
    fn new_custom(dir: &std::path::Path) {
        let in_force = shortcuts::in_force(dir, Some(Modifier::Super));
        let target = Target::Custom {
            index: None,
            command: vec!["foot".into()],
        };
        if let Recorded::Write(changes) = shortcuts::record(&in_force, &target, Keys::parse("Mod+Y").unwrap())
        {
            let _ = shortcuts::apply(dir, Modifier::Super, &changes);
        }
    }

    const CUSTOM: &str = "\
[shortcuts]
# os meus atalhos
[[shortcuts.custom]]
keys = \"Mod+G\"
command = [\"firefox\"]

[[shortcuts.custom]]
keys = \"Mod+N\"
command = []
";

    /// [`CUSTOM`] with both entries valid and two actions with the same combination.
    fn clashing() -> String {
        CUSTOM.replace("command = []", "command = [\"gimp\"]").replace(
            "[shortcuts]\n",
            "[shortcuts]\nclose_window = \"Mod+Return\" # o mesmo do terminal\n",
        )
    }

    #[test]
    fn a_new_shortcut_never_drops_the_users_others_when_one_is_invalid() {
        assert_eq!(
            after("lost-custom-invalid", "koemawm.toml", CUSTOM, new_custom),
            CUSTOM
        );
    }

    #[test]
    fn a_new_shortcut_never_drops_the_users_others_when_two_actions_clash() {
        let text = clashing();
        assert_eq!(
            after("lost-custom-clash", "koemawm.toml", &text, new_custom),
            text
        );
    }

    #[test]
    fn every_action_back_to_its_default_keeps_the_users_shortcuts_in_a_clash() {
        let text = clashing();
        let written = after("lost-custom-reset-all", "koemawm.toml", &text, |dir| {
            shortcuts::apply(
                dir,
                Modifier::Super,
                &shortcuts::reset_all(&shortcuts::in_force(dir, Some(Modifier::Super))).unwrap(),
            )
            .unwrap();
        });
        assert_eq!(
            written,
            text.replace("close_window = \"Mod+Return\" # o mesmo do terminal\n", "")
        );
    }

    #[test]
    fn taking_an_actions_combination_keeps_the_users_shortcuts_when_one_is_invalid() {
        let written = after("lost-custom-swap", "koemawm.toml", CUSTOM, |dir| {
            let in_force = shortcuts::in_force(dir, Some(Modifier::Super));
            let close = Target::Action(Action::CloseWindow);
            if let Recorded::Clash {
                replace: Ok(changes), ..
            } = shortcuts::record(&in_force, &close, Keys::parse("Mod+Return").unwrap())
            {
                shortcuts::apply(dir, Modifier::Super, &changes).unwrap();
            }
        });
        assert!(written.ends_with(&CUSTOM["[shortcuts]\n".len()..]), "{written}");
        assert!(written.contains("open_terminal = \"\""), "{written}");
    }

    fn add_to(path: &'static [&'static str], added: XkbValue) -> impl Fn(&std::path::Path) {
        move |dir| {
            let page = keyboard::page(dir, None, xkb::registry());
            let setting = option_of(&page, path);
            let Control::Xkb(list) = &setting.control else {
                panic!()
            };
            let _ = change(dir, setting, Some(list.added(&added)));
        }
    }

    #[test]
    fn a_layout_added_never_drops_the_users_others_when_one_is_invalid() {
        let text =
            "[keyboard]\n# meus layouts\nlayouts = [{ layout = \"br\" }, { layout = \"us\", oops = 1 }]\n";
        let layout = XkbValue::Layout(Layout {
            layout: "de".into(),
            variant: String::new(),
        });
        let written = after(
            "lost-layouts",
            "koemawm.toml",
            text,
            add_to(&["keyboard", "layouts"], layout),
        );
        assert_eq!(written, text);
    }

    #[test]
    fn an_option_added_never_drops_the_users_others_when_one_is_invalid() {
        let text = "[keyboard]\noptions = [\"caps:escape\", 3] # minhas\n";
        let option = XkbValue::Option("compose:ralt".into());
        let written = after(
            "lost-options",
            "koemawm.toml",
            text,
            add_to(&["keyboard", "options"], option),
        );
        assert_eq!(written, text);
    }

    #[test]
    fn the_pinned_apps_reordered_never_drop_the_users_when_the_list_is_invalid() {
        let text = "# fixados\napps = [\"firefox.desktop\", 3, \"foot.desktop\"]\n";
        let written = after("lost-pinned", "pinned.toml", text, |dir| {
            let page = taskbar::page(dir);
            let apps = option_of(&page, &["apps"]);
            let Control::Apps(shown) = &apps.control else {
                panic!()
            };
            let mut ids: Vec<&str> = shown.iter().map(|app| app.id.as_str()).collect();
            ids.reverse();
            let _ = change(dir, apps, Some(value(ids.into_iter().collect::<Array>())));
        });
        assert_eq!(written, text);
    }
}

/// Review, item 2: the Monitores page changes its set's entry in the file as it is on disk; the
/// other sets' entries, comments and all, are never written again, neither by a change nor by
/// going back.
mod monitores_and_the_other_sets {
    use std::time::Instant;

    use koema_painel::{monitors, query};

    use super::{ARRANGED, TWO_MONITORS, config_dir};

    /// [`ARRANGED`] with comments inside the laptop's own entry.
    fn commented() -> String {
        ARRANGED.replace("scale = 2\n", "scale = 2 # retina\n# fim do notebook\n")
    }

    fn page(dir: &std::path::Path) -> monitors::Monitors {
        let session = query::parse(r#"{"version":1,"ok":{"mode":"real-session","modifier":"super"}}"#);
        monitors::Monitors::read(dir, session, query::parse(TWO_MONITORS))
    }

    /// The laptop dragged under the monitor on the desk.
    const UNDER: monitors::Change = monitors::Change::Place {
        monitor: 1,
        x: 0,
        y: 1100,
    };

    /// The text of the laptop's own set, from its comment to the desk's.
    fn laptop(text: &str) -> &str {
        let start = text.find("# só o notebook").unwrap();
        &text[start..text.find("# na mesa").unwrap()]
    }

    #[test]
    fn a_change_keeps_the_other_sets_entries_as_written() {
        let dir = config_dir("monitors-other-sets");
        let file = dir.join("koemawm.toml");
        std::fs::write(&file, commented()).unwrap();
        page(&dir).change(UNDER, Instant::now()).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(laptop(&text), laptop(&commented()), "{text}");
        assert!(text.contains("# na mesa\n[[arrangement]]\n"), "{text}");
        assert!(text.contains("y = 1080"), "{text}");
    }

    #[test]
    fn going_back_keeps_a_change_by_hand_made_while_it_waits() {
        let dir = config_dir("monitors-undo-by-hand");
        let file = dir.join("koemawm.toml");
        std::fs::write(&file, ARRANGED).unwrap();
        let mut page = page(&dir);
        page.change(UNDER, Instant::now()).unwrap();
        // the user edits the laptop's own set by hand while the page counts
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("scale = 2\n", "scale = 3\n")).unwrap();
        page.undo().unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            ARRANGED.replace("scale = 2\n", "scale = 3\n")
        );
    }

    /// Review, item 15 (story 8): the page's reset takes the set's own entry out, koemaWM's
    /// automatic arrangement then, with the time to keep it as any change; going back puts it
    /// back. Without an entry there is nothing to reset.
    #[test]
    fn the_reset_takes_the_sets_entry_out_and_asks_to_keep_it() {
        let dir = config_dir("monitors-reset");
        let file = dir.join("koemawm.toml");
        std::fs::write(&file, ARRANGED).unwrap();
        let mut page = page(&dir);
        assert!(page.written());
        let now = Instant::now();
        page.reset(now).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("# na mesa"), "{text}");
        assert!(
            text.contains(laptop(ARRANGED).trim_end()),
            "the other set stays:\n{text}"
        );
        assert!(page.seconds_left(now).is_some(), "it asks to keep it");
        assert!(!page.written());
        page.undo().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), ARRANGED);
    }
}

/// The two times of `[idle]` are written as any option is: in place, only what
/// differs from the default, and "Nunca" is 0.
#[test]
fn the_energia_times_write_their_keys_in_place() {
    let dir = config_dir("energia");
    let file = dir.join("koemawm.toml");
    std::fs::write(&file, "# o meu koemaWM\n[idle]\nlock_after = 600 # dez minutos\n").unwrap();
    let page = energia::page(&dir);
    change(&dir, option(&page, energia::SUSPEND), Some(value(0))).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("# o meu koemaWM") && text.contains("lock_after = 600 # dez minutos"),
        "{text}"
    );
    assert!(text.contains("suspend_on_battery_after = 0"), "{text}");
    // the default is not written: the key goes
    change(
        &dir,
        option(&energia::page(&dir), energia::LOCK),
        Some(value(300)),
    )
    .unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("lock_after"));
    assert_eq!(
        load(&dir, &Koemawm::default())
            .config
            .idle
            .suspend_on_battery_after,
        0
    );
}
