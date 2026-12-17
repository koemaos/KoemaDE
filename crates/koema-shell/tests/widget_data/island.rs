//! The Ilha's bars on a monitor, from the model `island.toml` gives: which go there, by the
//! monitor's identity, and when a change makes them all anew.

use koema_config::{
    island::{Bar, Island, Width},
    koema_comp::MonitorId,
};
use koema_shell::island::{bars_on, remade};

fn bar(name: &str, right: &[&str]) -> Bar {
    Bar {
        right: right.iter().map(|widget| widget.to_string()).collect(),
        ..Bar::new(name)
    }
}

fn island(bars: Vec<Bar>) -> Island {
    Island {
        bars,
        ..Island::default()
    }
}

fn on(name: &str, monitors: &[MonitorId]) -> Bar {
    Bar {
        monitors: Some(monitors.to_vec()),
        ..bar(name, &["clock"])
    }
}

fn dell(serial: &str) -> MonitorId {
    MonitorId::new("DP-1", "Dell Inc.", "DELL U2720Q", serial)
}

fn connector(name: &str) -> MonitorId {
    MonitorId::Connector(name.into())
}

#[test]
fn a_bar_without_monitors_goes_on_every_monitor_in_the_files_order() {
    let two = island(vec![bar("b", &["clock"]), bar("a", &[])]);
    for monitor in [dell("A1"), connector("HDMI-A-1")] {
        assert_eq!(bars_on(&two, Some(&monitor)), two.bars, "{monitor:?}");
    }
    assert_eq!(bars_on(&two, None), two.bars, "also before the monitor is known");
    assert_eq!(
        bars_on(&island(vec![]), Some(&dell("A1"))),
        [],
        "bar = []: no Ilha"
    );
    assert_eq!(
        bars_on(&Island::default(), Some(&dell("A1"))),
        Island::default().bars,
        "without the file, the default Ilha"
    );
}

#[test]
fn a_bar_with_monitors_goes_only_on_those_it_names() {
    let desk = island(vec![
        on("dell", &[dell("A1")]),
        bar("all", &["clock"]),
        on("laptop", &[connector("eDP-1"), connector("HDMI-A-9")]),
    ]);
    let names = |monitor: &MonitorId| -> Vec<String> {
        bars_on(&desk, Some(monitor))
            .into_iter()
            .map(|bar| bar.name)
            .collect()
    };
    assert_eq!(names(&dell("A1")), ["dell", "all"]);
    assert_eq!(
        names(&MonitorId::new("HDMI-A-1", "Dell Inc.", "DELL U2720Q", "A1")),
        ["dell", "all"],
        "the same monitor on another connector"
    );
    assert_eq!(names(&dell("B2")), ["all"], "another monitor of the same model");
    assert_eq!(
        names(&MonitorId::new("eDP-1", "Unknown", "Unknown", "")),
        ["all", "laptop"],
        "a monitor without a serial, by its connector"
    );
    assert_eq!(
        names(&MonitorId::new("eDP-1", "BOE", "0x0BCA", "Z9")),
        ["all"],
        "as in the arrangement, a connector names only a monitor told apart by it"
    );
}

#[test]
fn a_bar_with_monitors_waits_for_the_monitor_then_all_are_made_in_the_files_order() {
    let desk = island(vec![on("dell", &[dell("A1")]), bar("all", &["clock"])]);
    let before = bars_on(&desk, None);
    assert_eq!(before, [bar("all", &["clock"])], "never on the wrong monitor");
    let known = bars_on(&desk, Some(&dell("A1")));
    assert!(remade(&before, &known), "the named bar first, as in the file");
    assert!(
        !remade(&before, &bars_on(&desk, Some(&dell("B2")))),
        "a monitor it does not name keeps its surfaces"
    );
}

#[test]
fn a_change_to_a_bars_widgets_keeps_every_surface() {
    let shown = [bar("a", &["clock"]), bar("b", &["clock"])];
    let more = [bar("a", &["clock"]), bar("b", &["clock", "clock"])];
    assert!(!remade(&shown, &more), "a Widget more");
    let none = [bar("a", &[]), bar("b", &["clock"])];
    assert!(
        !remade(&shown, &none),
        "a bar left with nothing to show keeps its surface, and with it its space"
    );
    assert!(!remade(&shown, &shown), "nothing changed");
}

#[test]
fn a_bar_that_comes_goes_moves_or_changes_width_makes_them_all_anew() {
    let shown = [bar("a", &["clock"]), bar("b", &["clock"])];
    let cases = [
        (vec![bar("b", &["clock"]), bar("a", &["clock"])], "the order"),
        (vec![bar("a", &["clock"])], "one gone"),
        (
            vec![bar("a", &["clock"]), bar("c", &[]), bar("b", &["clock"])],
            "one more, between them",
        ),
        (vec![bar("a", &["clock"]), bar("c", &["clock"])], "one renamed"),
        (
            vec![
                Bar {
                    width: Width::Full,
                    ..bar("a", &["clock"])
                },
                bar("b", &["clock"]),
            ],
            "one full width",
        ),
    ];
    for (wanted, why) in cases {
        assert!(remade(&shown, &wanted), "{why}");
    }
}
