//! "Configuração e Temas", `island.toml`: the Ilha's bars, each checked on its own and an error
//! on its own line, and the Widgets with a name of their own.

use std::path::{Path, PathBuf};

use koema_config::{
    FileError, Loaded,
    island::{Bar, Island, Position, Widget, Width, rename_bar, set_bars, set_widget},
    koema_comp::MonitorId,
    load, set,
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("island-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// `text` as `island.toml`, read with `in_force` in force.
fn read(name: &str, text: &str, in_force: &Island) -> (PathBuf, Loaded<Island>) {
    let dir = config_dir(name);
    std::fs::write(dir.join("island.toml"), text).unwrap();
    let loaded = load(&dir, in_force);
    (dir.join("island.toml"), loaded)
}

fn error(file: &Path, line: usize, reason: &str) -> FileError {
    FileError {
        file: file.to_owned(),
        line: Some(line),
        reason: reason.into(),
    }
}

/// An Ilha unlike the default, to tell "in force" from "default".
fn other_island() -> Island {
    Island {
        bars: vec![Bar {
            center: names(&["clock"]),
            ..Bar::new("old")
        }],
        ..Island::default()
    }
}

/// A file from before the Tiling Widget names the Widgets it wants and keeps exactly those: the
/// default Ilha has the Tiling Widget, an Ilha somebody wrote does not get it.
#[test]
fn an_island_written_before_the_tiling_widget_keeps_the_widgets_it_names() {
    let old = "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"window_title\"]\n\
               right = [\"media\", \"volume\", \"keyboard_layout\"]\n";
    let (_, loaded) = read("before-tiling-widget", old, &other_island());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    assert_eq!(loaded.config.bars[0].left, names(&["workspaces"]));
    // the title of the window left the default Ilha, not the file that asks for it
    assert_eq!(loaded.config.bars[0].center, names(&["window_title"]));
    assert!(Island::default().bars[0].left.contains(&"tiling".to_owned()));
    // and the Widget is a type to name, with no option
    assert_eq!(Island::default().widget("tiling"), Some(Widget::Tiling));
}

/// The Ilha that came from the factory before the Widgets of the status (the network, the
/// battery, the notifications) joined it, as the page of the Painel de Configurações writes it.
const THE_OLD_FACTORY_ILHA: &str = "[[bar]]\nname = \"main\"\nposition = \"top\"\nwidth = \"content\"\n\
    left = [\"workspaces\", \"tiling\"]\ncenter = []\nright = [\"media\", \"volume\", \"keyboard_layout\"]\n";

/// The Ilha that came from the factory before the weather joined it, as the page writes it.
const THE_FACTORY_ILHA_BEFORE_THE_WEATHER: &str = "[[bar]]\nname = \"main\"\nposition = \"top\"\nwidth = \"content\"\n\
    left = [\"workspaces\", \"tiling\"]\ncenter = [\"media\"]\n\
    right = [\"network\", \"volume\", \"battery\", \"notifications\", \"keyboard_layout\"]\n";

/// A person who saved their own Ilha keeps it, whole, whatever the factory's becomes: the Widgets
/// that came after are theirs to switch on in the Galeria de Widgets.
#[test]
fn a_file_with_an_older_factory_ilha_keeps_it_whole() {
    let (_, loaded) = read("older-factory", THE_OLD_FACTORY_ILHA, &Island::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    let bar = &loaded.config.bars[0];
    assert_eq!(bar.left, names(&["workspaces", "tiling"]));
    assert_eq!(bar.center, names(&[]));
    assert_eq!(bar.right, names(&["media", "volume", "keyboard_layout"]));
    for new in ["network", "battery", "notifications", "weather"] {
        let all = || bar.left.iter().chain(&bar.center).chain(&bar.right);
        assert!(!all().any(|name| name == new), "{new} is not in the file");
    }
    assert_ne!(
        loaded.config,
        Island::default(),
        "the factory's Ilha is another one"
    );
    // the file, with the factory's lists put in it and taken out again, is still that Ilha
    let (file, _) = read("older-factory-written", THE_OLD_FACTORY_ILHA, &other_island());
    set_bars(&file, &loaded.config.bars).unwrap();
    assert_eq!(island_of(&file), loaded.config);
}

/// The factory's Ilha from before the weather came to it, saved by the page, loads whole and
/// without the weather: the weather is on for whoever never saved an Ilha, and for nobody else.
#[test]
fn a_file_with_the_factory_ilha_from_before_the_weather_keeps_it_whole_and_without_the_weather() {
    let (_, loaded) = read(
        "before-the-weather",
        THE_FACTORY_ILHA_BEFORE_THE_WEATHER,
        &Island::default(),
    );
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    let bar = &loaded.config.bars[0];
    assert_eq!(bar.left, names(&["workspaces", "tiling"]));
    assert_eq!(bar.center, names(&["media"]));
    assert_eq!(
        bar.right,
        names(&["network", "volume", "battery", "notifications", "keyboard_layout"])
    );
    assert_ne!(
        loaded.config,
        Island::default(),
        "the factory's Ilha has the weather and the file does not"
    );
    // the factory's Ilha is that one with the weather and the privacy in front, and the keyboard
    // before the bell
    let mut with_the_weather = loaded.config.clone();
    with_the_weather.bars[0].right = names(&[
        "weather",
        "privacy",
        "network",
        "volume",
        "battery",
        "keyboard_layout",
        "notifications",
    ]);
    assert_eq!(with_the_weather, Island::default());
    // the file, with the factory's lists put in it and taken out again, is still that Ilha
    let (file, _) = read(
        "before-the-weather-written",
        THE_FACTORY_ILHA_BEFORE_THE_WEATHER,
        &other_island(),
    );
    set_bars(&file, &loaded.config.bars).unwrap();
    assert_eq!(island_of(&file), loaded.config);
}

/// Every type a file could name before the factory's Ilha changed.
const EVERY_TYPE_THAT_WAS_VALID: [&str; 22] = [
    "workspaces",
    "window_title",
    "media",
    "volume",
    "keyboard_layout",
    "clock",
    "tiling_layout",
    "stack",
    "tiling_control",
    "notifications",
    "do_not_disturb",
    "quick_settings",
    "bluetooth",
    "network",
    "cpu_memory",
    "network_speed",
    "timer",
    "calendar",
    "tiling",
    "privacy",
    "battery",
    "brightness",
];

/// No name of a Widget goes away with a new factory's Ilha: a file that cites one still loads, and a
/// name nobody ever had is still an error.
#[test]
fn every_name_that_was_valid_stays_valid_and_an_unknown_one_is_still_an_error() {
    for name in EVERY_TYPE_THAT_WAS_VALID {
        assert!(Widget::of_type(name).is_some(), "{name} is no type any more");
        let text = format!("[[bar]]\nname = \"a\"\nleft = [\"{name}\"]\n");
        let (_, loaded) = read(&format!("valid-{name}"), &text, &other_island());
        assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]), "{name}");
        assert_eq!(loaded.config.bars[0].left, names(&[name]), "{name}");
    }
    // the factory's Ilha cites only what is a type
    let factory = Island::default();
    let bar = &factory.bars[0];
    for name in bar.left.iter().chain(&bar.center).chain(&bar.right) {
        assert!(factory.widget(name).is_some(), "the factory's {name} is no type");
    }
    // each citing is by the name the file writes, and a typo is still an error, on its line
    let (file, loaded) = read(
        "typo",
        "[[bar]]\nname = \"a\"\nright = [\"batery\"]\n",
        &other_island(),
    );
    assert_eq!(
        loaded.errors,
        vec![error(&file, 3, "bar: right: Widget desconhecido: batery")]
    );
}

#[test]
fn without_the_file_the_ilha_is_one_bar_at_the_top() {
    let loaded = load::<Island>(&config_dir("none"), &other_island());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    let island = loaded.config;
    assert_eq!(island, Island::default());
    assert_eq!(island.bars.len(), 1);
    let bar = &island.bars[0];
    assert_eq!(bar.position, Position::Top);
    assert_eq!(bar.width, Width::Content);
    assert_eq!(bar.monitors, None);
    assert_eq!(bar.left, names(&["workspaces", "tiling"]));
    // the title of the window repeats the window's own title bar: a Widget to ask for
    assert_eq!(bar.center, names(&["media"]));
    // the weather goes first, the privacy between it and the network, the keyboard before the bell
    assert_eq!(
        bar.right,
        names(&[
            "weather",
            "privacy",
            "network",
            "volume",
            "battery",
            "keyboard_layout",
            "notifications"
        ])
    );
    assert!(island.widgets.is_empty());

    // a file without the bars' key is the default Ilha too
    let (_, loaded) = read(
        "no-bar-key",
        "[widget.short]\ntype = \"clock\"\n",
        &other_island(),
    );
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.config.bars, Island::default().bars);
}

const TWO_BARS: &str = r#"# at the desk
[[bar]]
name = "desk"
position = "top"
width = "full"
monitors = [{ make = "Dell Inc.", model = "DELL U2720Q", serial = "A1" }, { connector = "HDMI-A-1" }]
left = ["workspaces"]
center = ["short_title"]
right = ["media", "volume", "keyboard_layout", "clock"]

[widget.short_title]
type = "window_title"
max_length = 30

# the laptop
[[bar]]
name = "laptop"
center = ["window_title"]
"#;

#[test]
fn a_bar_has_a_name_a_position_a_width_monitors_and_three_zones() {
    let (_, loaded) = read("two-bars", TWO_BARS, &Island::default());
    assert_eq!((loaded.errors, loaded.warnings), (vec![], vec![]));
    let desk = Bar {
        width: Width::Full,
        monitors: Some(vec![
            MonitorId::Edid {
                make: "Dell Inc.".into(),
                model: "DELL U2720Q".into(),
                serial: "A1".into(),
            },
            MonitorId::Connector("HDMI-A-1".into()),
        ]),
        left: names(&["workspaces"]),
        center: names(&["short_title"]),
        right: names(&["media", "volume", "keyboard_layout", "clock"]),
        ..Bar::new("desk")
    };
    // position and width at their defaults, every monitor, empty zones
    let laptop = Bar {
        center: names(&["window_title"]),
        ..Bar::new("laptop")
    };
    let island = loaded.config;
    assert_eq!(island.bars, vec![desk, laptop]);
    assert_eq!(island.bars[1].position, Position::Top);
    assert_eq!(island.bars[1].monitors, None);

    // a zone's name is a type with its defaults, or a Widget of the file's
    assert_eq!(
        island.widget("short_title"),
        Some(Widget::WindowTitle { max_length: 30 })
    );
    assert_eq!(
        island.widget("window_title"),
        Some(Widget::WindowTitle { max_length: 30 })
    );
    assert_eq!(island.widget("clock"), Some(Widget::Clock));
    assert_eq!(island.widget("tittle"), None);
    let types: Vec<&str> = Widget::TYPES.iter().map(Widget::type_name).collect();
    assert_eq!(
        types,
        [
            "workspaces",
            "window_title",
            "media",
            "volume",
            "keyboard_layout",
            "clock",
            "tiling_layout",
            "stack",
            "tiling_control",
            "notifications",
            "do_not_disturb",
            "quick_settings",
            "bluetooth",
            "network",
            "cpu_memory",
            "network_speed",
            "timer",
            "calendar",
            "tiling",
            "weather",
            "privacy",
            "battery",
            "brightness"
        ]
    );
    assert_eq!(island.widget("calendar"), Some(Widget::Calendar));
    assert_eq!(island.widget("battery"), Some(Widget::Battery));
    assert_eq!(island.widget("brightness"), Some(Widget::Brightness));
    // the weather and the privacy are types, and are on the Ilha it comes with
    assert_eq!(island.widget("weather"), Some(Widget::Weather));
    let on_the_default = |widget: &str| {
        Island::default().bars.iter().any(|bar| {
            [&bar.left, &bar.center, &bar.right]
                .iter()
                .any(|zone| zone.iter().any(|name| name == widget))
        })
    };
    assert!(on_the_default("weather"));
    assert!(on_the_default("privacy"));
}

#[test]
fn an_empty_list_of_bars_is_no_ilha() {
    let (_, loaded) = read("empty", "bar = []\n", &other_island());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.config.bars, vec![]);
}

#[test]
fn a_bar_needs_a_name_of_its_own() {
    let text = r#"[[bar]]
left = ["clock"]

[[bar]]
name = "main"

[[bar]]
name = "main"
"#;
    let (file, loaded) = read("names", text, &other_island());
    assert_eq!(
        loaded.errors,
        vec![
            error(&file, 1, "bar: uma barra precisa de name, o nome dela"),
            error(&file, 7, "bar: já há uma barra com o nome main"),
        ]
    );
    assert_eq!(loaded.config, other_island());
}

#[test]
fn a_bar_is_at_the_top_and_the_bar_standing_up_does_not_exist_yet() {
    let (_, loaded) = read(
        "top",
        "[[bar]]\nname = \"a\"\nposition = \"top\"\n",
        &other_island(),
    );
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(loaded.config.bars, vec![Bar::new("a")]);

    for side in ["left", "right"] {
        let text = format!("[[bar]]\nname = \"a\"\n\n[[bar]]\nname = \"b\"\nposition = \"{side}\"\n");
        let (file, loaded) = read(side, &text, &other_island());
        assert_eq!(
            loaded.errors,
            vec![error(
                &file,
                4,
                "bar: position: a barra em pé, na esquerda ou na direita, ainda não existe; por enquanto só \"top\""
            )],
            "{side}"
        );
        assert_eq!(loaded.config, other_island());
    }

    for written in ["\"bottom\"", "\"middle\"", "3"] {
        let text = format!("[[bar]]\nname = \"a\"\nposition = {written}\n");
        let (file, loaded) = read("bottom", &text, &other_island());
        assert_eq!(
            loaded.errors,
            vec![error(&file, 3, "bar: position: precisa ser \"top\"")],
            "{written}"
        );
        assert_eq!(loaded.config, other_island());
    }
}

#[test]
fn an_invalid_width_or_monitor_is_an_error_on_its_line() {
    let text = r#"[[bar]]
name = "a"
width = "half"

[[bar]]
name = "b"
monitors = []

[[bar]]
name = "c"
monitors = [{ make = "Dell Inc." }]
"#;
    let (file, loaded) = read("width-monitors", text, &other_island());
    let monitors = "bar: monitors: precisa ser uma lista de monitores, como [{ connector = \"DP-1\" }] ou \
                    [{ make = \"…\", model = \"…\", serial = \"…\" }]";
    assert_eq!(
        loaded.errors,
        vec![
            error(&file, 3, "bar: width: precisa ser \"content\" ou \"full\""),
            error(&file, 7, monitors),
            error(&file, 11, monitors),
        ]
    );
    assert_eq!(loaded.config, other_island());
}

#[test]
fn a_name_in_a_zone_that_is_neither_a_type_nor_a_widget_is_an_error_on_its_line() {
    let text = r#"[[bar]]
name = "a"
left = [
    "workspaces",
    "tittle",
]
right = [3]
"#;
    let (file, loaded) = read("unknown-widget", text, &other_island());
    assert_eq!(
        loaded.errors,
        vec![error(&file, 5, "bar: left: Widget desconhecido: tittle")]
    );
    assert_eq!(loaded.config, other_island());

    let (file, loaded) = read(
        "not-a-name",
        "[[bar]]\nname = \"a\"\nright = [3]\n",
        &other_island(),
    );
    assert_eq!(
        loaded.errors,
        vec![error(
            &file,
            3,
            "bar: right: precisa ser uma lista de nomes de Widgets"
        )]
    );
}

#[test]
fn a_widget_of_its_own_has_a_type_and_that_types_options() {
    let text = r#"[widget.short]
type = "window_title"
max_length = 0

[widget.nothing]
max_length = 10

[widget.what]
type = "forecast"

[widget.clock]
type = "clock"

[[bar]]
name = "a"
"#;
    let (file, loaded) = read("widgets", text, &other_island());
    assert_eq!(
        loaded.errors,
        vec![
            error(
                &file,
                3,
                "widget: max_length: precisa ser um número inteiro de 1 a 200"
            ),
            error(&file, 5, "widget: nothing: falta o type, o tipo do Widget"),
            error(
                &file,
                9,
                "widget: type: tipo de Widget desconhecido: forecast; os tipos são workspaces, window_title, \
                 media, volume, keyboard_layout, clock, tiling_layout, stack, tiling_control, notifications, \
                 do_not_disturb, quick_settings, bluetooth, network, cpu_memory, network_speed, timer, calendar, tiling, weather, privacy, battery e brightness"
            ),
            error(
                &file,
                11,
                "widget: clock é o nome de um tipo de Widget; um Widget com nome próprio precisa de outro"
            ),
        ]
    );
    // the bars and the Widgets as a whole stay the ones in force
    assert_eq!(loaded.config, other_island());

    // a zone citing a Widget in error is an error too, on its line
    let text = "[widget.short]\ntype = \"forecast\"\n\n[[bar]]\nname = \"a\"\ncenter = [\"short\"]\n";
    let (file, loaded) = read("cited", text, &other_island());
    let lines: Vec<Option<usize>> = loaded.errors.iter().map(|error| error.line).collect();
    assert_eq!(lines, [Some(2), Some(6)]);
    assert_eq!(
        loaded.errors[1],
        error(&file, 6, "bar: center: Widget desconhecido: short")
    );

    // an error in a Widget with no bars in the file keeps the Ilha in force too
    let (_, loaded) = read("widget-no-bar", "[widget.short]\ntype = 3\n", &other_island());
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!(loaded.config, other_island());
}

#[test]
fn an_unknown_key_inside_a_bar_or_a_widget_is_a_warning() {
    let text = r#"[[bar]]
name = "a"
colour = "red"
center = ["short"]

[widget.short]
type = "clock"
max_length = 30
"#;
    let (file, loaded) = read("unknown-keys", text, &other_island());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(
        loaded.warnings,
        vec![
            error(&file, 8, "chave desconhecida, ignorada: max_length"),
            error(&file, 3, "chave desconhecida, ignorada: colour"),
        ]
    );
    assert_eq!(loaded.config.bars[0].center, names(&["short"]));
    assert_eq!(loaded.config.widget("short"), Some(Widget::Clock));
}

#[test]
fn a_list_of_bars_of_the_wrong_shape_keeps_the_ilha_in_force() {
    for text in ["bar = 3\n", "widget = 3\n[[bar]]\nname = \"a\"\n"] {
        let (_, loaded) = read("shape", text, &other_island());
        assert_eq!(loaded.errors.len(), 1, "{text}: {:?}", loaded.errors);
        assert_eq!(loaded.errors[0].line, Some(1));
        assert_eq!(loaded.config, other_island(), "{text}");
    }
}

#[test]
fn a_file_that_is_not_toml_changes_nothing() {
    let (_, loaded) = read("not-toml", "[[bar]\nname = \"a\"\n", &other_island());
    assert_eq!(loaded.errors.len(), 1);
    assert_eq!(loaded.config, other_island());
}

/// The file's Ilha, which must have no error.
fn island_of(file: &Path) -> Island {
    let loaded = load::<Island>(file.parent().unwrap(), &Island::default());
    assert_eq!(loaded.errors, vec![]);
    loaded.config
}

fn text_of(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap()
}

const COMMENTED: &str = r#"# my Ilha
[[bar]]
# the desk's bar
name = "desk" # the big one
width = "full"
left = [
    "workspaces", # first
]

[widget.short]
# short title
type = "window_title"
max_length = 30

# the laptop
[[bar]]
name = "laptop" # small
center = ["short"]
"#;

const LAPTOP: &str = "# the laptop\n[[bar]]\nname = \"laptop\" # small\ncenter = [\"short\"]\n";

#[test]
fn a_bar_is_changed_in_place_found_by_its_name() {
    let file = config_dir("in-place").join("island.toml");
    std::fs::write(&file, COMMENTED).unwrap();
    let mut bars = island_of(&file).bars;
    bars[1].center.push("clock".into());
    bars[1].width = Width::Full;
    set_bars(&file, &bars).unwrap();
    let laptop = "# the laptop\n[[bar]]\nname = \"laptop\" # small\ncenter = [\"short\", \"clock\"]\nwidth = \"full\"\n";
    assert_eq!(text_of(&file), COMMENTED.replace(LAPTOP, laptop));
    assert_eq!(island_of(&file).bars, bars);

    // a key back at its default is taken out, as everywhere
    bars[0].width = Width::Content;
    set_bars(&file, &bars).unwrap();
    assert_eq!(
        text_of(&file),
        COMMENTED
            .replace("width = \"full\"\nleft", "left")
            .replace(LAPTOP, laptop)
    );
    assert_eq!(island_of(&file).bars, bars);
}

#[test]
fn a_bar_is_added_and_taken_out_without_touching_the_others() {
    let file = config_dir("add-remove").join("island.toml");
    std::fs::write(&file, COMMENTED).unwrap();
    let mut bars = island_of(&file).bars;
    bars.remove(0);
    bars.push(Bar {
        center: names(&["clock"]),
        ..Bar::new("extra")
    });
    set_bars(&file, &bars).unwrap();
    // the comment above the first bar, the file's header, stays
    let widget = "\n[widget.short]\n# short title\ntype = \"window_title\"\nmax_length = 30\n\n";
    assert_eq!(
        text_of(&file),
        format!("# my Ilha\n{widget}{LAPTOP}\n[[bar]]\nname = \"extra\"\ncenter = [\"clock\"]\n")
    );
    assert_eq!(island_of(&file).bars, bars);

    // the only bar too, above the empty list
    let file = config_dir("remove-only").join("island.toml");
    std::fs::write(&file, "# my Ilha\n[[bar]]\n# inside\nname = \"a\"\n").unwrap();
    set_bars(&file, &[]).unwrap();
    assert_eq!(text_of(&file), "# my Ilha\nbar = []\n");
}

#[test]
fn a_bar_renamed_keeps_its_comments() {
    let file = config_dir("rename").join("island.toml");
    std::fs::write(&file, COMMENTED).unwrap();
    rename_bar(&file, "desk", "office").unwrap();
    assert_eq!(
        text_of(&file),
        COMMENTED.replace("name = \"desk\"", "name = \"office\"")
    );
    assert_eq!(island_of(&file).bars[0].name, "office");

    // a name another bar has, or none, is refused, the file unchanged
    let before = text_of(&file);
    let taken = rename_bar(&file, "office", "laptop").unwrap_err();
    assert_eq!(taken.reason, "bar: já há uma barra com o nome laptop");
    assert!(rename_bar(&file, "office", "").is_err());
    assert!(rename_bar(&file, "nowhere", "x").is_err());
    assert_eq!(text_of(&file), before);

    // the default Ilha, not in the file, is written with its new name
    let file = config_dir("rename-default").join("island.toml");
    rename_bar(&file, "main", "top").unwrap();
    let bars = island_of(&file).bars;
    assert_eq!(
        bars,
        vec![Bar {
            name: "top".into(),
            ..Island::default().bars[0].clone()
        }]
    );
}

#[test]
fn the_bars_written_over_the_default_ilha_or_no_ilha_are_all_written() {
    // without the bars' key the default bar is in force: writing a second writes both
    let file = config_dir("over-default").join("island.toml");
    let widget = "# mine\n[widget.short]\ntype = \"clock\"\n";
    std::fs::write(&file, widget).unwrap();
    let mut bars = island_of(&file).bars;
    bars.push(Bar {
        left: names(&["short"]),
        ..Bar::new("second")
    });
    set_bars(&file, &bars).unwrap();
    let main = "\n[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = [\"media\"]\n\
                right = [\"weather\", \"privacy\", \"network\", \"volume\", \"battery\", \"keyboard_layout\", \"notifications\"]\n";
    assert_eq!(
        text_of(&file),
        format!("{widget}{main}\n[[bar]]\nname = \"second\"\nleft = [\"short\"]\n")
    );
    assert_eq!(island_of(&file).bars, bars);

    // no bars is `bar = []`, not the key taken out, which would be the default Ilha
    set_bars(&file, &[]).unwrap();
    assert_eq!(text_of(&file), format!("bar = []\n{widget}"));
    assert_eq!(island_of(&file).bars, vec![]);
    set_bars(&file, &[Bar::new("again")]).unwrap();
    assert_eq!(island_of(&file).bars, vec![Bar::new("again")]);
}

#[test]
fn a_widget_of_its_own_is_written_with_its_type_and_options() {
    let file = config_dir("widget").join("island.toml");
    let bar = "[[bar]]\nname = \"a\"\ncenter = [\"window_title\"]\n";
    std::fs::write(&file, bar).unwrap();
    set_widget(&file, "short", Some(&Widget::WindowTitle { max_length: 20 })).unwrap();
    // no empty [widget] above it
    let short = "\n[widget.short]\ntype = \"window_title\"\nmax_length = 20\n";
    assert_eq!(text_of(&file), format!("{bar}{short}"));
    assert_eq!(
        island_of(&file).widget("short"),
        Some(Widget::WindowTitle { max_length: 20 })
    );

    // changed in place, its comments kept
    let commented = "[widget.short]\n# short title\ntype = \"window_title\"\nmax_length = 20 # twenty\n";
    std::fs::write(&file, format!("{bar}{commented}")).unwrap();
    set_widget(&file, "short", Some(&Widget::WindowTitle { max_length: 40 })).unwrap();
    assert_eq!(text_of(&file), format!("{bar}{}", commented.replace("20", "40")));
    // back at its default, the option is taken out
    set_widget(&file, "short", Some(&Widget::WindowTitle { max_length: 30 })).unwrap();
    assert_eq!(
        text_of(&file),
        format!("{bar}[widget.short]\n# short title\ntype = \"window_title\"\n")
    );

    // a Widget's name cannot be a type's
    let before = text_of(&file);
    assert!(set_widget(&file, "clock", Some(&Widget::Clock)).is_err());
    assert_eq!(text_of(&file), before);
}

#[test]
fn a_widget_of_its_own_no_zone_cites_is_taken_out() {
    let file = config_dir("widget-out").join("island.toml");
    let text = "[[bar]]\nname = \"a\"\ncenter = [\"short\"]\n\n[widget.short]\ntype = \"clock\"\n\n\
                [widget.long]\ntype = \"clock\"\n";
    std::fs::write(&file, text).unwrap();
    // cited, it stays
    let error = set_widget(&file, "short", None).unwrap_err();
    assert_eq!(error.reason, "bar: center: Widget desconhecido: short");
    assert_eq!(text_of(&file), text);
    // no longer cited, it goes
    set_bars(&file, &[Bar::new("a")]).unwrap();
    set_widget(&file, "short", None).unwrap();
    assert_eq!(
        text_of(&file),
        "[[bar]]\nname = \"a\"\n\n[widget.long]\ntype = \"clock\"\n"
    );
    // nothing to take out
    set_widget(&file, "short", None).unwrap();
    assert_eq!(island_of(&file).widgets.len(), 1);
}

#[test]
fn the_first_write_makes_the_file() {
    let file = config_dir("fresh").join("koema").join("island.toml");
    set_widget(&file, "short", Some(&Widget::WindowTitle { max_length: 20 })).unwrap();
    assert_eq!(
        text_of(&file),
        "[widget.short]\ntype = \"window_title\"\nmax_length = 20\n"
    );
    std::fs::remove_file(&file).unwrap();
    set_bars(&file, &Island::default().bars).unwrap();
    assert_eq!(island_of(&file), Island::default());
}

#[test]
fn back_to_the_default_takes_the_bars_out_of_the_file() {
    let file = config_dir("reset").join("island.toml");
    std::fs::write(&file, TWO_BARS).unwrap();
    set(&file, &["bar"], None).unwrap();
    let text = text_of(&file);
    assert!(!text.contains("[[bar]]"), "{text}");
    assert!(
        text.contains("[widget.short_title]\ntype = \"window_title\"\nmax_length = 30\n"),
        "{text}"
    );
    assert_eq!(island_of(&file).bars, Island::default().bars);
}

#[test]
fn a_file_that_is_not_toml_or_whose_ilha_has_an_error_is_never_written_over() {
    let file = config_dir("refused").join("island.toml");
    for text in [
        "[[bar]\nname = \"a\"\n",
        "[[bar]]\nname = \"a\"\nleft = [\"tittle\"]\n",
        "bar = 3\n",
    ] {
        std::fs::write(&file, text).unwrap();
        assert!(set_bars(&file, &[Bar::new("b")]).is_err(), "{text}");
        assert!(
            set_widget(&file, "short", Some(&Widget::Clock)).is_err(),
            "{text}"
        );
        assert_eq!(text_of(&file), text);
    }

    // nor written to give an Ilha with an error
    std::fs::write(&file, "").unwrap();
    let tittle = Bar {
        left: names(&["tittle"]),
        ..Bar::new("a")
    };
    let error = set_bars(&file, &[tittle]).unwrap_err();
    assert_eq!(error.reason, "bar: left: Widget desconhecido: tittle");
    assert!(set_bars(&file, &[Bar::new("a"), Bar::new("a")]).is_err());
    assert_eq!(text_of(&file), "");
}

/// The control of the Tiling hides each of its buttons by an option, which
/// is true or false, written back whole.
#[test]
fn the_control_of_the_tiling_hides_each_button_by_an_option() {
    let file = config_dir("tiling-control").join("island.toml");
    let bar = "[[bar]]\nname = \"a\"\nleft = [\"tiling_layout\", \"stack\", \"tiling_control\", \"mine\"]\n";
    let mine = "\n[widget.mine]\ntype = \"tiling_control\"\nmonocle = false\n";
    std::fs::write(&file, format!("{bar}{mine}")).unwrap();
    let island = island_of(&file);
    assert_eq!(island.widget("tiling_layout"), Some(Widget::TilingLayout));
    assert_eq!(island.widget("stack"), Some(Widget::Stack));
    let control = |tiling, monocle, floating| Widget::TilingControl {
        tiling,
        monocle,
        floating,
    };
    assert_eq!(island.widget("tiling_control"), Some(control(true, true, true)));
    assert_eq!(island.widget("mine"), Some(control(true, false, true)));

    // written with its three options, and read back the same
    set_widget(&file, "mine", Some(&control(false, true, false))).unwrap();
    assert_eq!(island_of(&file).widget("mine"), Some(control(false, true, false)));

    // neither true nor false: an error on its line, the Ilha in force kept
    std::fs::write(&file, format!("{bar}{}", mine.replace("false", "\"no\""))).unwrap();
    let loaded = load::<Island>(file.parent().unwrap(), &island);
    // the Zona that cites it is an error too, as with any Widget that does not read
    assert_eq!(
        loaded.errors[0],
        error(&file, 7, "widget: monocle: precisa ser true ou false")
    );
    assert_eq!(loaded.config, island);
}
