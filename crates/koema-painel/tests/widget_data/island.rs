//! The Ilha page: `island.toml` goes in, its bars, their Zonas and monitors, the preview, and
//! what each change writes come out. Every reordering is the one move, from (Zona, place) to
//! (Zona, place), that the buttons ask for.

use std::path::Path;

use koema_config::{
    island::{Island, Widget, Width},
    koemawm::MonitorId,
};
use koema_painel::{
    Control, Lead, Page,
    island::{self, Bars, Change, Half, MonitorChoice, Spot, Zone},
    monitors::Output,
};
use serde_json::json;

use super::config_dir;

fn bars(page: &Page) -> &Bars {
    match &page.settings[0].control {
        Control::Island(bars) => bars,
        other => panic!("{other:?}"),
    }
}

fn read(dir: &Path) -> Bars {
    bars(&island::page(dir)).clone()
}

fn text(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("island.toml")).unwrap_or_default()
}

/// The names in each Zona of the bar `bar`.
fn zones(bars: &Bars, bar: usize) -> [Vec<String>; 3] {
    Zone::ALL.map(|zone| bars.rows(bar, zone).into_iter().map(|row| row.name).collect())
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn at(zone: Zone, position: usize) -> Spot {
    Spot { zone, position }
}

const TWO_BARS: &str = r#"# my Ilha
[[bar]]
# the desk
name = "desk"
width = "full"
left = ["workspaces", "clock"] # first
center = ["short"]
right = ["volume"]

[widget.short]
type = "window_title"
max_length = 30

[[bar]]
name = "laptop"
monitors = [{ connector = "eDP-1" }]
right = ["media"]
"#;

#[test]
fn the_page_is_in_the_koema_shell_group_with_the_bars_of_the_file_in_order() {
    let dir = config_dir("island-page");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    let page = island::page(&dir);
    assert_eq!((page.id, page.name.as_str()), ("island", "Ilha"));
    assert_eq!(page.group, "Koema Shell");
    let setting = &page.settings[0];
    assert_eq!((setting.file, setting.path), ("island.toml", &["bar"][..]));
    assert_eq!(setting.name, "Barras da Ilha");
    assert!(setting.written && setting.dimmed.is_none());

    let bars = bars(&page);
    let found: Vec<&str> = bars.island.bars.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(found, ["desk", "laptop"]);
    assert_eq!(
        zones(bars, 0),
        [
            names(&["workspaces", "clock"]),
            names(&["short"]),
            names(&["volume"])
        ]
    );
    assert_eq!(zones(bars, 1), [vec![], vec![], names(&["media"])]);
    // each row by its label, a Widget of its own with its name
    let labels: Vec<String> = bars.rows(0, Zone::Left).into_iter().map(|r| r.label).collect();
    assert_eq!(labels, ["Áreas de Trabalho", "Relógio"]);
    let title = &bars.rows(0, Zone::Center)[0];
    assert_eq!(
        (title.label.as_str(), title.max_length),
        ("Título da janela ativa (short)", Some(30))
    );
    assert_eq!(bars.island.bars[0].width, Width::Full);
}

#[test]
fn without_the_file_the_page_shows_the_default_ilha() {
    let dir = config_dir("island-default");
    let page = island::page(&dir);
    assert!(!page.settings[0].written, "nothing to go back from");
    let bars = bars(&page);
    assert_eq!(bars.island, Island::default());
    assert_eq!(
        zones(bars, 0),
        [
            names(&["workspaces"]),
            names(&["window_title"]),
            names(&["media", "volume", "keyboard_layout"])
        ]
    );
    // the letters of the default title
    assert_eq!(bars.rows(0, Zone::Center)[0].max_length, Some(50));
}

#[test]
fn the_preview_is_the_ilha_of_the_file_and_follows_each_change() {
    let dir = config_dir("island-preview");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    let bars = read(&dir);
    let preview = bars.preview();
    assert_eq!(preview.len(), 2);
    assert_eq!(preview[0].width, Width::Full);
    assert_eq!(
        preview[0].zones,
        [
            vec![Widget::Workspaces, Widget::Clock],
            vec![Widget::WindowTitle { max_length: 30 }],
            vec![Widget::Volume],
        ]
    );
    assert_eq!(preview[1].zones, [vec![], vec![], vec![Widget::Media]]);

    // added, moved and taken out: the preview is the file's again
    bars.change(Change::Add {
        bar: 1,
        zone: Zone::Left,
        name: "keyboard_layout".into(),
    })
    .unwrap();
    assert_eq!(
        read(&dir).preview()[1].zones,
        [vec![Widget::KeyboardLayout], vec![], vec![Widget::Media]]
    );
    let bars = read(&dir);
    bars.change(Change::Move {
        bar: 1,
        from: at(Zone::Left, 0),
        to: at(Zone::Right, 1),
    })
    .unwrap();
    assert_eq!(
        read(&dir).preview()[1].zones,
        [vec![], vec![], vec![Widget::Media, Widget::KeyboardLayout]]
    );
    read(&dir)
        .change(Change::Remove {
            bar: 1,
            at: at(Zone::Right, 0),
        })
        .unwrap();
    assert_eq!(
        read(&dir).preview()[1].zones,
        [vec![], vec![], vec![Widget::KeyboardLayout]]
    );
}

#[test]
fn a_widget_added_or_taken_out_is_written_and_the_comments_stay() {
    let dir = config_dir("island-add");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    // what a Zona can be given: the types, then the file's own
    let addable: Vec<(String, String)> = read(&dir).addable();
    assert_eq!(
        addable.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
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
            "short"
        ]
    );
    assert_eq!(addable[5].1, "Relógio");
    // The three of the Tiling, each with its name
    let labels: Vec<&str> = addable[6..9].iter().map(|(_, label)| label.as_str()).collect();
    assert_eq!(
        labels,
        ["Layout do Tiling", "Pilha da janela ativa", "Controle do Tiling"]
    );

    read(&dir)
        .change(Change::Add {
            bar: 0,
            zone: Zone::Right,
            name: "clock".into(),
        })
        .unwrap();
    assert_eq!(
        text(&dir),
        TWO_BARS.replace(r#"right = ["volume"]"#, r#"right = ["volume", "clock"]"#)
    );
    read(&dir)
        .change(Change::Remove {
            bar: 0,
            at: at(Zone::Left, 0),
        })
        .unwrap();
    assert_eq!(
        text(&dir),
        TWO_BARS
            .replace(r#"right = ["volume"]"#, r#"right = ["volume", "clock"]"#)
            .replace(r#"["workspaces", "clock"] # first"#, r#"["clock"] # first"#)
    );
}

#[test]
fn up_and_down_move_inside_a_zona_and_across_to_the_next() {
    let dir = config_dir("island-move");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    let bars = read(&dir);
    // inside a Zona
    assert_eq!(bars.up(0, at(Zone::Left, 1)), Some(at(Zone::Left, 0)));
    assert_eq!(bars.down(0, at(Zone::Left, 0)), Some(at(Zone::Left, 1)));
    // the first of a Zona to the end of the one before, the last to the start of the next
    assert_eq!(bars.up(0, at(Zone::Center, 0)), Some(at(Zone::Left, 2)));
    assert_eq!(bars.down(0, at(Zone::Left, 1)), Some(at(Zone::Center, 0)));
    assert_eq!(bars.down(0, at(Zone::Center, 0)), Some(at(Zone::Right, 0)));
    // an empty Zona is gone through too
    assert_eq!(bars.up(1, at(Zone::Right, 0)), Some(at(Zone::Center, 0)));
    // dimmed at the two ends
    assert_eq!(bars.up(0, at(Zone::Left, 0)), None);
    assert_eq!(bars.down(0, at(Zone::Right, 0)), None);

    // what the buttons write: the one move, to the place they were given
    let moved = |from: Spot, to: Option<Spot>| {
        read(&dir)
            .change(Change::Move {
                bar: 0,
                from,
                to: to.unwrap(),
            })
            .unwrap();
        zones(&read(&dir), 0)
    };
    let down = read(&dir).down(0, at(Zone::Left, 0));
    assert_eq!(
        moved(at(Zone::Left, 0), down),
        [
            names(&["clock", "workspaces"]),
            names(&["short"]),
            names(&["volume"])
        ]
    );
    let down = read(&dir).down(0, at(Zone::Left, 1));
    assert_eq!(
        moved(at(Zone::Left, 1), down),
        [
            names(&["clock"]),
            names(&["workspaces", "short"]),
            names(&["volume"])
        ]
    );
    let up = read(&dir).up(0, at(Zone::Right, 0));
    assert_eq!(
        moved(at(Zone::Right, 0), up),
        [
            names(&["clock"]),
            names(&["workspaces", "short", "volume"]),
            vec![]
        ]
    );
    let up = read(&dir).up(0, at(Zone::Center, 0));
    assert_eq!(
        moved(at(Zone::Center, 0), up),
        [
            names(&["clock", "workspaces"]),
            names(&["short", "volume"]),
            vec![]
        ]
    );
    // a drop is the same move, to any place
    assert_eq!(
        moved(at(Zone::Left, 0), Some(at(Zone::Center, 2))),
        [
            names(&["workspaces"]),
            names(&["short", "volume", "clock"]),
            vec![]
        ]
    );
    // the comments and the order of the file stay
    let written = text(&dir);
    assert!(
        written.starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \"desk\""),
        "{written}"
    );
    assert!(written.contains(r#"left = ["workspaces"] # first"#), "{written}");
}

#[test]
fn a_drop_on_a_half_of_a_row_or_on_an_empty_zona_is_the_one_move() {
    let dir = config_dir("island-drop");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    let bars = read(&dir);
    let moved = |from: Spot, to: Spot| Some(Change::Move { bar: 0, from, to });
    let (left, right) = (Zone::Left, Zone::Right);
    // in its Zona, below its place: the place it ends at is one less once it leaves its own
    let dropped = bars.dropped(0, at(left, 0), left, Some((1, Half::Lower)));
    assert_eq!(dropped, moved(at(left, 0), at(left, 1)));
    // above its place
    let dropped = bars.dropped(0, at(left, 1), left, Some((0, Half::Upper)));
    assert_eq!(dropped, moved(at(left, 1), at(left, 0)));
    // another Zona: before the row on its upper half, the first place; after it on its lower
    // half, the last place
    let dropped = bars.dropped(0, at(left, 0), right, Some((0, Half::Upper)));
    assert_eq!(dropped, moved(at(left, 0), at(right, 0)));
    let dropped = bars.dropped(0, at(left, 0), right, Some((0, Half::Lower)));
    assert_eq!(dropped, moved(at(left, 0), at(right, 1)));
    // an empty Zona, no row under the drop
    let dropped = bars.dropped(1, at(right, 0), left, None);
    assert_eq!(
        dropped,
        Some(Change::Move {
            bar: 1,
            from: at(right, 0),
            to: at(left, 0)
        })
    );
    // where it is: on itself, or next to itself on the row before or after
    for (from, on) in [
        (0, (0, Half::Upper)),
        (0, (0, Half::Lower)),
        (0, (1, Half::Upper)),
        (1, (0, Half::Lower)),
        (1, (1, Half::Upper)),
        (1, (1, Half::Lower)),
    ] {
        assert_eq!(
            bars.dropped(0, at(left, from), left, Some(on)),
            None,
            "{from} {on:?}"
        );
    }
    // no row under it in its own Zona: its end, where the last already is
    assert_eq!(bars.dropped(0, at(left, 1), left, None), None);

    // what the drop writes is what the buttons write
    bars.change(
        bars.dropped(0, at(left, 0), right, Some((0, Half::Upper)))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        zones(&read(&dir), 0),
        [
            names(&["clock"]),
            names(&["short"]),
            names(&["workspaces", "volume"])
        ]
    );
    let written = text(&dir);
    assert!(written.contains(r#"left = ["clock"] # first"#), "{written}");
}

#[test]
fn the_width_is_chosen_on_the_page() {
    let dir = config_dir("island-width");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    read(&dir)
        .change(Change::Width {
            bar: 0,
            width: Width::Content,
        })
        .unwrap();
    // its default: the key goes
    assert_eq!(text(&dir), TWO_BARS.replace("width = \"full\"\n", ""));
    read(&dir)
        .change(Change::Width {
            bar: 1,
            width: Width::Full,
        })
        .unwrap();
    assert_eq!(read(&dir).island.bars[1].width, Width::Full);
}

fn output(connector: &str, make: &str, serial: &str) -> serde_json::Value {
    let id = match serial.is_empty() {
        true => json!({ "connector": connector }),
        false => json!({ "make": make, "model": "M", "serial": serial }),
    };
    json!({
        "connector": connector, "make": make, "model": "M", "serial": serial, "id": id,
        "enabled": true, "modes": [], "current_mode": null, "logical": null, "scale": null,
    })
}

#[test]
fn the_monitors_are_koemawms_and_those_the_file_names_written_as_koemawm_tells_them() {
    let dir = config_dir("island-monitors");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    let answer = json!([output("DP-1", "Dell", "A1"), output("HDMI-A-1", "", "")]);
    let outputs: Vec<Output> = island::outputs(Some(answer)).unwrap();
    let dell = MonitorId::Edid {
        make: "Dell".into(),
        model: "M".into(),
        serial: "A1".into(),
    };
    let hdmi = MonitorId::Connector("HDMI-A-1".into());
    let edp = MonitorId::Connector("eDP-1".into());

    // a bar on every monitor
    let choices = read(&dir).monitors(0, Some(&outputs));
    assert!(choices.all && choices.dimmed.is_none());
    let shown = |choices: &[MonitorChoice]| -> Vec<(String, bool)> {
        choices.iter().map(|c| (c.label.clone(), c.chosen)).collect()
    };
    assert_eq!(
        shown(&choices.each),
        [("Dell M".to_owned(), false), ("HDMI-A-1".to_owned(), false)]
    );
    // a bar naming a monitor that is not plugged in keeps it, saying so
    let choices = read(&dir).monitors(1, Some(&outputs));
    assert!(!choices.all);
    assert_eq!(
        shown(&choices.each),
        [
            ("Dell M".to_owned(), false),
            ("HDMI-A-1".to_owned(), false),
            ("eDP-1 (não ligado)".to_owned(), true)
        ]
    );

    // the Dell is written by what koemaWM tells, never by its connector
    read(&dir)
        .change(Change::Monitor {
            bar: 0,
            monitor: choices.each[0].id.clone(),
            on: true,
        })
        .unwrap();
    assert_eq!(read(&dir).island.bars[0].monitors, Some(vec![dell.clone()]));
    assert!(
        text(&dir).contains(r#"monitors = [{ make = "Dell", model = "M", serial = "A1" }]"#),
        "{}",
        text(&dir)
    );
    read(&dir)
        .change(Change::Monitor {
            bar: 1,
            monitor: hdmi.clone(),
            on: true,
        })
        .unwrap();
    assert_eq!(read(&dir).island.bars[1].monitors, Some(vec![edp.clone(), hdmi]));
    // the last left out is every monitor, not `monitors = []`
    read(&dir)
        .change(Change::Monitor {
            bar: 0,
            monitor: dell,
            on: false,
        })
        .unwrap();
    assert_eq!(read(&dir).island.bars[0].monitors, None);
    read(&dir).change(Change::AllMonitors { bar: 1 }).unwrap();
    assert_eq!(read(&dir).island.bars[1].monitors, None);
}

#[test]
fn outside_koemawm_the_monitors_are_dimmed_with_the_reason() {
    let dir = config_dir("island-outside");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    assert_eq!(island::outputs(None), None);
    let choices = read(&dir).monitors(1, None);
    assert_eq!(
        choices.dimmed.as_deref(),
        Some(
            "Fora do koemaWM o Painel de Configurações não sabe quais monitores há: os \
             monitores de uma barra se escolhem dentro dele."
        )
    );
    // the file's still shown
    assert_eq!(choices.each.len(), 1);
    assert_eq!(choices.each[0].label, "eDP-1");
}

#[test]
fn a_bar_is_added_with_a_name_renamed_and_taken_out() {
    let dir = config_dir("island-bars");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    let bars = read(&dir);
    assert_eq!(bars.why_not_named(" "), Some("Dê um nome à barra.".into()));
    assert_eq!(
        bars.why_not_named("laptop"),
        Some("Já há uma barra com esse nome.".into())
    );
    assert_eq!(bars.why_not_named("extra"), None);
    bars.change(Change::AddBar { name: "extra".into() }).unwrap();
    assert_eq!(
        text(&dir),
        format!(
            "{TWO_BARS}\n[[bar]]\nname = \"extra\"\nleft = [\"workspaces\"]\ncenter = \
             [\"window_title\"]\nright = [\"media\", \"volume\", \"keyboard_layout\"]\n"
        )
    );

    read(&dir)
        .change(Change::Rename {
            bar: 0,
            name: "office".into(),
        })
        .unwrap();
    assert!(
        text(&dir).starts_with("# my Ilha\n[[bar]]\n# the desk\nname = \"office\"\n"),
        "{}",
        text(&dir)
    );
    // the first taken out: the comment above it stays
    read(&dir).change(Change::RemoveBar { bar: 0 }).unwrap();
    let names: Vec<String> = read(&dir).island.bars.into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["laptop", "extra"]);
    assert!(text(&dir).starts_with("# my Ilha\n"), "{}", text(&dir));
}

#[test]
fn the_letters_of_the_title_are_set_on_the_page_with_a_widget_of_its_own_when_needed() {
    let dir = config_dir("island-letters");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    // a Widget of its own: its option changes in place
    read(&dir)
        .change(Change::MaxLength {
            bar: 0,
            at: at(Zone::Center, 0),
            max_length: 20,
        })
        .unwrap();
    assert_eq!(text(&dir), TWO_BARS.replace("max_length = 30", "max_length = 20"));

    // the type: a Widget of its own is made, named, and the Zona cites it
    let dir = config_dir("island-letters-type");
    read(&dir)
        .change(Change::MaxLength {
            bar: 0,
            at: at(Zone::Center, 0),
            max_length: 25,
        })
        .unwrap();
    let bars = read(&dir);
    assert_eq!(zones(&bars, 0)[1], ["window_title_1"]);
    assert_eq!(
        bars.island.widget("window_title_1"),
        Some(Widget::WindowTitle { max_length: 25 })
    );
    assert_eq!(bars.rows(0, Zone::Center)[0].max_length, Some(25));
    assert_eq!(
        bars.preview()[0].zones[1],
        [Widget::WindowTitle { max_length: 25 }]
    );
    // the type at its default: nothing to write
    let dir = config_dir("island-letters-default");
    read(&dir)
        .change(Change::MaxLength {
            bar: 0,
            at: at(Zone::Center, 0),
            max_length: 50,
        })
        .unwrap();
    assert_eq!(text(&dir), "");
}

#[test]
fn back_to_the_default_takes_the_bars_out_and_keeps_the_rest() {
    let dir = config_dir("island-reset");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    let page = island::page(&dir);
    assert!(page.settings[0].resettable());
    koema_painel::change(&dir, &page.settings[0], None).unwrap();
    let written = text(&dir);
    assert!(!written.contains("[[bar]]"), "{written}");
    assert!(written.contains("[widget.short]"), "{written}");
    let page = island::page(&dir);
    assert_eq!(bars(&page).island.bars, Island::default().bars);
    assert!(!page.settings[0].resettable(), "nothing left to take out");
}

#[test]
fn an_ilha_in_error_is_dimmed_with_the_file_to_open() {
    for (name, wrong) in [
        ("syntax", "[[bar]\nname = \"a\"\n"),
        ("bar", "[[bar]]\nname = \"a\"\nleft = [\"tittle\"]\n"),
        ("widget", "[widget.short]\ntype = \"nothing\"\n"),
    ] {
        let dir = config_dir(&format!("island-error-{name}"));
        std::fs::write(dir.join("island.toml"), wrong).unwrap();
        let page = island::page(&dir);
        let dimmed = page.settings[0].dimmed.as_ref().expect(name);
        assert_eq!(
            dimmed.leads_to,
            Some(Lead::File(dir.join("island.toml"))),
            "{name}"
        );
        assert!(!dimmed.why.is_empty());
        // the Ilha in force is shown, and nothing is written over the file
        assert_eq!(bars(&page).island, Island::default(), "{name}");
        assert!(bars(&page).change(Change::AddBar { name: "b".into() }).is_err());
        assert_eq!(text(&dir), wrong);
    }
}

/// A new bar has the default Ilha's Widgets, in the same Zonas.
#[test]
fn a_new_bar_has_the_widgets_of_the_default_ilha_in_the_same_zonas() {
    let dir = config_dir("island-new-bar");
    std::fs::write(dir.join("island.toml"), TWO_BARS).unwrap();
    read(&dir)
        .change(Change::AddBar { name: "extra".into() })
        .unwrap();
    let bars = read(&dir);
    let default = &Island::default().bars[0];
    assert_eq!(
        zones(&bars, 2),
        [
            default.left.clone(),
            default.center.clone(),
            default.right.clone()
        ]
    );
    assert_eq!(
        zones(&bars, 2),
        [
            names(&["workspaces"]),
            names(&["window_title"]),
            names(&["media", "volume", "keyboard_layout"])
        ]
    );
}

/// The letters of the title first in `zone` of the bar `bar`, which make a Widget of the
/// Painel's own named `window_title_1`.
fn made(dir: &Path, bar: usize, zone: Zone) {
    read(dir)
        .change(Change::MaxLength {
            bar,
            at: at(zone, 0),
            max_length: 25,
        })
        .unwrap();
}

const ONE_TITLE: &str = "# my Ilha\n[[bar]]\nname = \"desk\"\ncenter = [\"window_title\"]\n";

/// A Widget of its own the Painel made goes out of the file once no Zona
/// cites it; while another Zona does, it stays.
#[test]
fn a_widget_the_painel_made_goes_once_no_zona_cites_it() {
    let dir = config_dir("island-made");
    std::fs::write(dir.join("island.toml"), ONE_TITLE).unwrap();
    made(&dir, 0, Zone::Center);
    let made_text = format!(
        "# my Ilha\n[[bar]]\nname = \"desk\"\ncenter = [\"window_title_1\"]\n\n{}\n\
         [widget.window_title_1]\ntype = \"window_title\"\nmax_length = 25\n",
        koema_config::island::MADE
    );
    assert_eq!(text(&dir), made_text);
    // cited by another Zona too: taken out of one, it stays
    let add = Change::Add {
        bar: 0,
        zone: Zone::Right,
        name: "window_title_1".into(),
    };
    read(&dir).change(add).unwrap();
    read(&dir)
        .change(Change::Remove {
            bar: 0,
            at: at(Zone::Center, 0),
        })
        .unwrap();
    assert!(read(&dir).island.widgets.contains_key("window_title_1"));
    // cited by none: it goes, and nothing else
    read(&dir)
        .change(Change::Remove {
            bar: 0,
            at: at(Zone::Right, 0),
        })
        .unwrap();
    assert_eq!(text(&dir), "# my Ilha\n[[bar]]\nname = \"desk\"\n");
}

/// With no file, the default Ilha's title given its letters, then taken
/// out: the Widget the Painel made, first in the file, goes too.
#[test]
fn without_the_file_a_widget_the_painel_made_goes_once_taken_out() {
    let dir = config_dir("island-made-fresh");
    made(&dir, 0, Zone::Center);
    assert!(
        text(&dir).starts_with(koema_config::island::MADE),
        "{}",
        text(&dir)
    );
    read(&dir)
        .change(Change::Remove {
            bar: 0,
            at: at(Zone::Center, 0),
        })
        .unwrap();
    let left = text(&dir);
    assert!(!left.contains("widget") && !left.contains("Painel"), "{left}");
    assert_eq!(zones(&read(&dir), 0)[1], Vec::<String>::new());
}

/// A Widget of its own written by hand stays when no Zona cites it, even
/// named as the Painel names its own, or with the Painel's comment and one of its own above.
#[test]
fn a_widget_written_by_hand_stays_when_no_zona_cites_it() {
    let dir = config_dir("island-by-hand");
    let mark = koema_config::island::MADE;
    let written = format!(
        "[[bar]]\nname = \"desk\"\nleft = [\"window_title_1\", \"short\", \"window_title_2\"]\n\n\
         [widget.window_title_1]\ntype = \"window_title\"\nmax_length = 25\n\n\
         [widget.short]\ntype = \"window_title\"\nmax_length = 30\n\n\
         # mine\n{mark}\n[widget.window_title_2]\ntype = \"window_title\"\nmax_length = 20\n"
    );
    std::fs::write(dir.join("island.toml"), &written).unwrap();
    for _ in 0..3 {
        read(&dir)
            .change(Change::Remove {
                bar: 0,
                at: at(Zone::Left, 0),
            })
            .unwrap();
    }
    let read_back = read(&dir);
    assert_eq!(read_back.island.widgets.len(), 3, "{}", text(&dir));
    assert!(
        text(&dir).contains(&format!("# mine\n{mark}\n")),
        "{}",
        text(&dir)
    );
}

/// A bar taken out takes with it the Widgets the Painel made that only it
/// cited, and the comment above the file's first bar stays.
#[test]
fn a_bar_taken_out_takes_the_widgets_the_painel_made_only_it_cited() {
    let dir = config_dir("island-bar-made");
    std::fs::write(
        dir.join("island.toml"),
        format!("{ONE_TITLE}\n[[bar]]\nname = \"laptop\"\nright = [\"window_title\"]\n"),
    )
    .unwrap();
    made(&dir, 1, Zone::Right);
    assert!(read(&dir).island.widgets.contains_key("window_title_1"));
    read(&dir).change(Change::RemoveBar { bar: 1 }).unwrap();
    assert_eq!(text(&dir), ONE_TITLE);

    // the only bar, under the file's header: the header stays, the Widget goes
    made(&dir, 0, Zone::Center);
    read(&dir).change(Change::RemoveBar { bar: 0 }).unwrap();
    let left = text(&dir);
    assert!(left.starts_with("# my Ilha\n"), "{left}");
    assert!(!left.contains("[widget"), "{left}");
    assert_eq!(read(&dir).island.bars, vec![]);
}
