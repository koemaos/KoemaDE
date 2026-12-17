//! "Configuração e Temas": what a page of the Painel de Configurações writes when an option is
//! changed or reset, the file read again after a change by hand, and the Painel's own style
//! sheet. No window, graphical session or D-Bus: GTK only parses CSS here. Each case gets its own
//! directory standing for `~/.config/koema/`.

use std::path::{Path, PathBuf};

use gtk4::gio;
use koema_config::{
    appearance::ColorScheme,
    koema_comp::{Animations, Effects, Frame, KoemaComp, Layout, Level, Light, Minimize, Quality},
    load,
    shell::{Clock, Shell},
    toml_edit::{Array, Item, value},
};
use koema_painel::{
    Control, Page, Setting, animations, appearance, change, css, css_in, css_with, effects, energia,
    keyboard, mouse,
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

[wallpaper]
mode = \"fit\" # ajustada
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
    change(&dir, option(&page, &["wallpaper", "mode"]), Some(value("center"))).unwrap();
    change(
        &dir,
        option(&page, &["wallpaper", "color"]),
        Some(value("#802020")),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        COMMENTED
            .replace("\"fit\" # ajustada", "\"center\" # ajustada")
            .replace("future_key = 3\n", "future_key = 3\ncolor = \"#802020\"\n")
    );
    assert_eq!(shown(&dir, &["wallpaper", "mode"]), "center");
    assert_eq!(shown(&dir, &["wallpaper", "color"]), "#802020");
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
    let file = dir.join("koema-comp.toml");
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
    let mode = option(&page, &["wallpaper", "mode"]);
    // the default chosen by hand takes the key out, with its comment beside it
    change(&dir, mode, Some(value("fill"))).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        COMMENTED.replace("mode = \"fit\" # ajustada\n", "")
    );
    assert!(!option(&appearance::page(&dir), &["wallpaper", "mode"]).written);
    // reset: the file keeps only what differs from the default
    for path in [&["wallpaper", "mode"][..], &["wallpaper", "image"]] {
        change(&dir, option(&page, path), None).unwrap();
    }
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        text, "# o meu arquivo\n\n[wallpaper]\n# minha foto\nfuture_key = 3\n",
        "{text}"
    );
    let page = appearance::page(&dir);
    for path in [&["wallpaper", "mode"][..], &["wallpaper", "image"]] {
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
    let error = change(&dir, option(&page, &["wallpaper", "mode"]), Some(value("fit"))).unwrap_err();
    assert_eq!(error.line, Some(2));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
}

/// `koema-comp.toml` with another set's entry, the set of [`TWO_MONITORS`] and other keys.
const ARRANGED: &str = "\
# o meu koema-comp.toml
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

/// Koema Comp's `outputs` answer with two monitors side by side.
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
    let file = dir.join("koema-comp.toml");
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
    let loaded = koema_config::load(&dir, &koema_config::koema_comp::KoemaComp::default());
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
        text.starts_with("# o meu koema-comp.toml\n[keyboard]\nrepeat_delay = 300 # devagar\n"),
        "{text}"
    );
    page.undo().unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), ARRANGED);
}

#[test]
fn a_change_by_hand_shows_when_the_page_is_read_again() {
    let dir = config_dir("by-hand");
    assert_eq!(shown(&dir, &["wallpaper", "mode"]), "fill");
    std::fs::write(dir.join("appearance.toml"), "[wallpaper]\nmode = \"fit\"\n").unwrap();
    assert_eq!(shown(&dir, &["wallpaper", "mode"]), "fit");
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
        (ColorScheme::Dark, "rgb(26, 31, 39)"),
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
    // the identity's: the night blue on the dark accent
    assert!(plain.contains("@define-color koema_on_accent rgb(11, 30, 54);"));
    // the sheet's 14px of the page text is 21px
    assert!(plain.contains("font-size: 14px;") && css.contains("font-size: 21px;"));
    assert!(!css.contains("font-size: 14px;"));
}

fn option_of<'a>(page: &'a Page, path: &[&str]) -> &'a Setting {
    page.settings.iter().find(|s| s.path == path).unwrap()
}

/// The Painel writes the Tema chosen in the list and the bar's model takes it; one
/// with an error leaves the bar's Tema in force; the reset takes the key out, back to Koema Escuro.
#[test]
fn choosing_a_tema_writes_it_the_bar_takes_it_and_the_reset_takes_the_key_out() {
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

    // the reset: no Tema chosen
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
/// view writes it (an integer slider as an integer), and Koema Comp and the shell read it back.
#[test]
fn the_windows_and_effects_options_write_their_keys_read_as_koema_comp_and_the_shell_read_them() {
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
        std::fs::read_to_string(dir.join("koema-comp.toml")).unwrap(),
        "[frame]\ncorner_radius = 0\nshadow = false\n\n[workspaces]\ninitial = 3\n"
    );
    let koema_comp = load(&dir, &KoemaComp::default());
    assert!(koema_comp.errors.is_empty(), "{:?}", koema_comp.errors);
    let frame = Frame {
        corner_radius: 0,
        shadow: false,
    };
    assert_eq!(
        (koema_comp.config.frame, koema_comp.config.workspaces.initial),
        (frame, 3)
    );
    assert_eq!(load(&dir, &Shell::default()).config.blur_strength, 0.67);

    change(&dir, option(&windows(&dir), &["frame", "shadow"]), None).unwrap();
    assert!(load(&dir, &KoemaComp::default()).config.frame.shadow, "reset");
}

/// The Animações options and the quality and the light of Efeitos de Fundo each
/// write their key in `koema-comp.toml` where it is, a comment of the user's and the order of the
/// file kept, and Koema Comp reads them back; the default, chosen or by the reset, takes it out.
#[test]
fn the_animations_quality_and_light_options_write_their_keys_in_place() {
    let dir = config_dir("animations-effects");
    let file = dir.join("koema-comp.toml");
    std::fs::write(
        &file,
        "# o meu Koema Comp\n[effects]\nlight = \"top\" # de cima\n\n[animations]\n# devagar\n\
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
        "# o meu Koema Comp\n[effects]\nlight = \"bottom_right\" # de cima\nquality = \"low\"\n\n\
         [animations]\n# devagar\nduration_factor = 0.5\nminimize = \"genie\"\nenabled = false\n\n\
         [frame]\nshadow = false\n"
    );
    let koema_comp = load(&dir, &KoemaComp::default());
    assert!(koema_comp.errors.is_empty(), "{:?}", koema_comp.errors);
    assert_eq!(
        koema_comp.config.effects,
        Effects {
            quality: Quality::Fixed(Level::Low),
            light: Light::BottomRight
        }
    );
    assert_eq!(
        koema_comp.config.animations,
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
        "# o meu Koema Comp\n[effects]\n\n[animations]\n# devagar\nminimize = \"genie\"\n\n\
         [frame]\nshadow = false\n"
    );
}

/// The layouts, added, reordered and taken out as the Teclado page's list does it, and
/// the options, are written as Koema Comp reads them, the first one first; the rest of the file
/// stays.
#[test]
fn the_layouts_and_options_lists_write_their_keys_in_their_order() {
    let dir = config_dir("keyboard");
    let file = dir.join("koema-comp.toml");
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
    let keyboard = load(&dir, &KoemaComp::default());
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
    let keyboard = load(&dir, &KoemaComp::default()).config.keyboard;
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
    assert_eq!(load(&dir, &KoemaComp::default()).config.keyboard.layouts.len(), 4);
}

/// Each repetition, mouse and touchpad option writes its own key, as the view writes
/// it, and Koema Comp reads it.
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
    let loaded = load(&dir, &KoemaComp::default());
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
    let config = loaded.config;
    assert_eq!(
        (config.keyboard.repeat_delay, config.keyboard.repeat_rate),
        (650, 40)
    );
    assert_eq!(
        config.mouse,
        koema_config::koema_comp::Mouse {
            speed: Some(-0.3),
            acceleration: Some(false),
            natural_scroll: true,
            left_handed: Some(true),
        }
    );
    assert_eq!(
        config.touchpad,
        koema_config::koema_comp::Touchpad {
            speed: Some(0.5),
            acceleration: Some(false),
            natural_scroll: true,
            tap_to_click: false,
            two_finger_click: Some(true),
            disable_while_typing: Some(false),
        }
    );
}

/// What the Atalhos page writes to koema-comp.toml.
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
        let text = std::fs::read_to_string(dir.join("koema-comp.toml")).unwrap();
        let mut in_force = koema_config::koema_comp::KoemaComp::default();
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
        std::fs::write(dir.join("koema-comp.toml"), FILE).unwrap();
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
        std::fs::write(dir.join("koema-comp.toml"), FILE).unwrap();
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
        std::fs::write(dir.join("koema-comp.toml"), file).unwrap();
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
        koema_comp::Layout,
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
            after("lost-custom-invalid", "koema-comp.toml", CUSTOM, new_custom),
            CUSTOM
        );
    }

    #[test]
    fn a_new_shortcut_never_drops_the_users_others_when_two_actions_clash() {
        let text = clashing();
        assert_eq!(
            after("lost-custom-clash", "koema-comp.toml", &text, new_custom),
            text
        );
    }

    #[test]
    fn every_action_back_to_its_default_keeps_the_users_shortcuts_in_a_clash() {
        let text = clashing();
        let written = after("lost-custom-reset-all", "koema-comp.toml", &text, |dir| {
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
        let written = after("lost-custom-swap", "koema-comp.toml", CUSTOM, |dir| {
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
            "koema-comp.toml",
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
            "koema-comp.toml",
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
        let file = dir.join("koema-comp.toml");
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
        let file = dir.join("koema-comp.toml");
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

    /// Review, item 15 (story 8): the page's reset takes the set's own entry out, Koema Comp's
    /// automatic arrangement then, with the time to keep it as any change; going back puts it
    /// back. Without an entry there is nothing to reset.
    #[test]
    fn the_reset_takes_the_sets_entry_out_and_asks_to_keep_it() {
        let dir = config_dir("monitors-reset");
        let file = dir.join("koema-comp.toml");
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
    let file = dir.join("koema-comp.toml");
    std::fs::write(
        &file,
        "# o meu Koema Comp\n[idle]\nlock_after = 600 # dez minutos\n",
    )
    .unwrap();
    let page = energia::page(&dir);
    change(&dir, option(&page, energia::SUSPEND), Some(value(0))).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("# o meu Koema Comp") && text.contains("lock_after = 600 # dez minutos"),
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
        load(&dir, &KoemaComp::default())
            .config
            .idle
            .suspend_on_battery_after,
        0
    );
}

/// The Painel's colours, the corners of its cards and their shadow are the identity's:
/// `koema-shell/identidade/tokens.json` is the shell's copy of the identity's own file.
#[test]
fn the_painels_style_sheet_follows_the_identity() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../koema-shell/identidade/tokens.json");
    let tokens: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        tokens["versao"], 2,
        "the identity's version this repository was written for"
    );
    let rgb = |hex: &str| {
        let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
        format!("rgb({}, {}, {})", n >> 16, (n >> 8) & 0xff, n & 0xff)
    };
    for (scheme, name) in [(ColorScheme::Dark, "escuro"), (ColorScheme::Light, "claro")] {
        let sheet = css(scheme);
        let theme = &tokens["temas"][name];
        for (defined, token) in [
            ("background", "fundo"),
            ("card", "cartao"),
            ("text", "texto"),
            ("dimmed", "texto-secundario"),
            ("border", "borda"),
            ("accent", "acento"),
            ("on_accent", "texto-sobre-acento"),
        ] {
            let line = format!(
                "@define-color koema_{defined} {};",
                rgb(theme[token].as_str().unwrap())
            );
            assert!(sheet.contains(&line), "{name}: {line}");
        }
    }
    // a card: the identity's corner and its card shadow (`0 2px 4px`, 10% of the night blue)
    let sheet = css(ColorScheme::Dark);
    // a control (a button, an entry): the identity's smallest corner
    let control = format!("border-radius: {}px;", tokens["raios"]["controle"]);
    for selector in [
        "\n.koema-painel colorbutton > button {",
        "\n.koema-painel searchentry {",
    ] {
        let rule = &sheet[sheet.find(selector).unwrap()..];
        assert!(rule[..rule.find('}').unwrap()].contains(&control), "{selector}");
    }
    let card = &sheet[sheet.find("\n.koema-painel .card {").unwrap()..];
    let card = &card[..card.find('}').unwrap()];
    assert!(
        card.contains(&format!("border-radius: {}px;", tokens["raios"]["cartao"])),
        "the card's corner: {card}"
    );
    let shadow = tokens["sombras"]["cartao"].as_str().unwrap().replace(' ', "");
    assert!(
        card.replace(' ', "").contains(&format!("box-shadow:{shadow};")),
        "the card's shadow, {shadow}: {card}"
    );
}

/// The line a search led to blinks once in the times of the Regra de movimento, and with "Menos
/// movimento" (GTK without animations) is highlighted still for a while: the blink's own numbers
/// are the keyframes' in the style sheet, which has the still highlight too.
#[test]
fn the_blink_of_the_line_a_search_led_to_follows_the_movement_rule() {
    use koema_painel::blink;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../koema-shell/identidade/tokens.json");
    let tokens: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let ms = |name: &str| -> u64 {
        let time = tokens["movimento"][name].as_str().unwrap();
        time.trim_end_matches("ms").parse().unwrap()
    };
    let (up, held, gone) = (ms("normal"), ms("entrada"), ms("entrada"));
    let whole = up + held + gone;
    let animated = blink::of(true, 1.0);
    assert_eq!(animated.class, "found");
    assert_eq!(animated.lasts.as_millis() as u64, whole);
    // the CSS runs the blink at the speed too, and the class stays as long as it takes
    for speed in [0.5, 2.0, 4.0] {
        let faster = blink::of(true, speed);
        assert_eq!(faster.lasts, animated.lasts.div_f64(speed), "{speed}");
    }
    let still = blink::of(false, 2.0);
    assert_eq!(still, blink::of(false, 1.0), "a still highlight has no speed");
    assert_eq!(still.class, "found-still");
    assert!(
        still.lasts.as_millis() >= 1000,
        "long enough to find it with the eyes"
    );

    let sheet =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/painel.css")).unwrap();
    // one blink, in the whole of its times, linear: GTK puts a curve on the whole run, and the
    // identity's would be over the steps in the first tenth of it
    assert!(
        sheet.contains(&format!(
            ".koema-painel .found {{\n  animation: found {whole}ms linear;\n}}"
        )),
        "the animation of the blink"
    );
    // the keyframes' steps are where the times put them: up, held, gone
    let percent = |time: u64| (time as f64 / whole as f64 * 100.0).round() as u64;
    let keyframes = &sheet[sheet.find("@keyframes found {").unwrap()..];
    let keyframes = &keyframes[..keyframes.find("\n}\n").unwrap()];
    for step in [
        "from {",
        &format!("{}% {{", percent(up)),
        &format!("{}% {{", percent(up + held)),
        "to {",
    ] {
        assert!(keyframes.contains(step), "{step} in:\n{keyframes}");
    }
    // and the still highlight is the blink's highest point
    let shown =
        "background-color: @koema_found_fill;\n  box-shadow: inset 0 0 0 2px alpha(@koema_accent, 0.8);";
    assert!(sheet.contains(&format!(".koema-painel .setting.found-still {{\n  {shown}\n}}")));
    assert_eq!(
        keyframes
            .matches(shown.replace("\n  ", "\n    ").as_str())
            .count(),
        2
    );
}

/// The colour `name` the style sheet defines (`@define-color koema_<name>`), as red, green and blue
/// in 0 to 255 and its alpha.
fn defined(sheet: &str, name: &str) -> [f64; 4] {
    let line = sheet
        .lines()
        .find_map(|line| line.strip_prefix(&format!("@define-color koema_{name} ")))
        .unwrap_or_else(|| panic!("koema_{name} is not defined"));
    let numbers: Vec<f64> = (line.trim_end_matches(';').split(['(', ')', ',']).skip(1))
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    [
        numbers[0],
        numbers[1],
        numbers[2],
        *numbers.get(3).unwrap_or(&1.0),
    ]
}

/// The WCAG contrast of two colours of red, green and blue in 0 to 255.
fn contrast_of(a: [f64; 4], b: [f64; 4]) -> f64 {
    let light = |c: [f64; 4]| {
        let channel = |v: f64| {
            let v = v / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The fill of the highlight of the line a search led to is seen over the card in every look (the
/// three channels together differ from the card by 60 of 255 or more, which the light Tema's
/// highlight did and the dark one did not) and the line's secondary text is still read over it, 4.5
/// to 1 or more: the highlight and the colour the text takes while it lasts are the sheet's, by
/// look.
#[test]
fn the_fill_of_the_highlight_of_the_line_found_is_seen_and_the_text_over_it_is_read() {
    use koema_config::appearance::Accessibility;
    for scheme in [ColorScheme::Dark, ColorScheme::Light] {
        for high_contrast in [false, true] {
            let look = format!("{scheme:?}, high contrast {high_contrast}");
            let sheet = css_with(
                scheme,
                &Accessibility {
                    high_contrast,
                    ..Accessibility::default()
                },
            );
            let (card, fill, text) = (
                defined(&sheet, "card"),
                defined(&sheet, "found_fill"),
                defined(&sheet, "found_text"),
            );
            let lit = [0, 1, 2].map(|c| card[c] + (fill[c] - card[c]) * fill[3]);
            let seen: f64 = (0..3).map(|c| (lit[c] - card[c]).abs()).sum();
            assert!(seen >= 60.0, "{look}: the fill differs from the card by {seen}");
            let read = contrast_of(text, [lit[0], lit[1], lit[2], 1.0]);
            assert!(read >= 4.5, "{look}: the text over the fill, {read:.2} to 1");
        }
    }
}

/// The Painel's transitions take the Regra de movimento's times and curve: a highlight on hover is
/// the identity's `rapido`, a change of state of a card its `normal`.
#[test]
fn the_painels_transitions_follow_the_movement_rule() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../koema-shell/identidade/tokens.json");
    let tokens: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let movimento = &tokens["movimento"];
    let (fast, normal, curve) = (
        movimento["rapido"].as_str().unwrap(),
        movimento["normal"].as_str().unwrap(),
        movimento["curva"].as_str().unwrap(),
    );
    let sheet =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/painel.css")).unwrap();
    assert!(sheet.contains(&format!("transition: background {fast} {curve};")));
    // an option's line: the hover is `rapido`, the highlight of an option led to `normal`
    assert!(sheet.contains(&format!(
        "transition: background {fast} {curve}, box-shadow {normal} {curve};"
    )));
    // the reset button beside an option's name: full when the pointer or the keyboard is on the
    // line, a mark otherwise, the hover's time
    assert!(sheet.contains(&format!("transition: opacity {fast} {curve};")));
    for selector in [
        ".setting:hover .reset",
        ".setting:focus-within .reset",
        ".setting .reset:focus-visible",
    ] {
        assert!(sheet.contains(selector), "{selector}");
    }
    assert!(!sheet.contains("ease-out"), "no curve of its own");
    assert_eq!(
        koema_config::movement::NORMAL.as_millis(),
        normal.trim_end_matches("ms").parse::<u128>().unwrap(),
        "the pages' crossfade"
    );
}

/// The speed of `[motion]` reaches the Painel's own transitions and its blink, and the usual
/// speed leaves the sheet as it was.
#[test]
fn the_painels_style_sheet_runs_at_the_speed_and_the_blink_keeps_up_with_it() {
    use koema_config::appearance::{Accessibility, AnimationLevel, Motion};
    use koema_painel::blink;
    let usual = css_in(ColorScheme::Dark, &Accessibility::default(), &Motion::default());
    assert_eq!(usual, css(ColorScheme::Dark), "the usual speed changes nothing");
    let speed = |speed| Motion {
        level: AnimationLevel::All,
        speed,
    };
    let fast = css_in(ColorScheme::Dark, &Accessibility::default(), &speed(2.0));
    assert!(
        fast.contains("transition: background 41.5ms cubic-bezier(0, 0, 0, 1)"),
        "{fast}"
    );
    assert!(
        fast.contains("animation: found 416.5ms linear"),
        "the blink runs twice as fast"
    );
    assert_eq!(
        blink::of(true, 2.0).lasts.as_micros(),
        416_500,
        "and is kept as long as it runs"
    );
    // the level does not touch the sheet: GTK turns the animations off
    let none = css_in(
        ColorScheme::Dark,
        &Accessibility::default(),
        &Motion {
            level: AnimationLevel::Off,
            speed: 1.0,
        },
    );
    assert_eq!(none, usual);
}

/// `property` in the rule that starts at `selector` in `sheet`, as a colour (0 to 255 for each
/// of the three channels) and its opacity; `None` when the rule is not there.
fn colour_of(sheet: &str, selector: &str, property: &str) -> Option<([f64; 3], f64)> {
    let rule = &sheet[sheet.find(selector)?..];
    let rule = &rule[..rule.find('}')?];
    let at = rule.find(&format!("{property}:"))? + property.len() + 1;
    let value = rule[at..].split(';').next()?.trim();
    if let Some(hex) = value.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return Some((
            [
                f64::from(n >> 16),
                f64::from((n >> 8) & 0xff),
                f64::from(n & 0xff),
            ],
            1.0,
        ));
    }
    let numbers: Vec<f64> = (value.split('(').nth(1)?.trim_end_matches(')').split(','))
        .map(|number| number.trim().parse().unwrap())
        .collect();
    Some((
        [numbers[0], numbers[1], numbers[2]],
        numbers.get(3).copied().unwrap_or(1.0),
    ))
}

/// A Tema's sample bar is translucent, and is drawn over a desktop of the colour its scheme is
/// meant for: a light bar over a dark desktop is grey (a bar of 243 came out at 197), so what shows
/// through tints the bar's own colour by a tenth of the range at most (it was 18%).
#[test]
fn the_sample_of_a_tema_is_drawn_over_a_desktop_that_does_not_tint_it() {
    let sheet =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/painel.css")).unwrap();
    for ((name, scheme), (_, tema, _)) in koema_config::shell::BUILTIN_THEMES.iter().zip(theme::BUILTIN) {
        let (bar, opacity) = colour_of(tema, "\n.taskbar {", "background").unwrap();
        let dark = colour_of(&sheet, "\n.koema-painel .taskbar-stage-fill {", "background")
            .unwrap()
            .0;
        let stage = match scheme {
            ColorScheme::Light => colour_of(
                &sheet,
                "\n.koema-painel .bar-stage.stage-light .taskbar-stage-fill {",
                "background",
            )
            .map_or(dark, |stage| stage.0),
            ColorScheme::Dark => dark,
        };
        let tint = (0..3)
            .map(|channel| ((1.0 - opacity) * (stage[channel] - bar[channel])).abs())
            .fold(0.0, f64::max);
        assert!(
            tint <= 26.0,
            "{name}: what is behind its bar tints it by {tint:.0} of 255"
        );
    }
}

/// A Painel of after the update, in a session open since before it: the compositor there reads the
/// file under its old name, and a change goes to that one.
#[test]
fn an_option_is_written_to_the_file_the_open_session_reads() {
    let dir = config_dir("old-name");
    let old = dir.join("koemawm.toml");
    std::fs::write(&old, "[animations]\nduration_factor = 2.0\n").unwrap();
    let page = animations::page(&dir, None);
    change(&dir, option(&page, &["animations", "duration_factor"]), Some(value(0.5))).unwrap();
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "[animations]\nduration_factor = 0.5\n");
    assert!(!dir.join("koema-comp.toml").exists());
}
