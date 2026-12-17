//! The open apps of the visible Área de Trabalho: windows as the window list would report them
//! (named by a number, on monitors named by a letter), the Área of each as the Koema protocol
//! would tell it and the visible Áreas as the Área list would mark them (named by a string).
//! Then the Ilha's Widget of the Áreas de Trabalho, from the Área list alone.

use koema_shell::apps::{App, Click, Icon, Window, click, icons};
use koema_shell::workspaces::{Listed, areas_asking, on_monitor, on_visible_areas};

fn window(handle: u32, app_id: &str, monitor: &'static str) -> Window<u32, &'static str> {
    Window {
        handle,
        app_id: app_id.into(),
        title: format!("Janela {handle}"),
        monitors: vec![monitor],
        active: false,
        minimized: false,
        attention: false,
    }
}

fn installed() -> Vec<App> {
    ["org.gnome.Nautilus", "org.gnome.TextEditor"]
        .map(|app| App {
            id: format!("{app}.desktop"),
            name: app.into(),
            wm_class: None,
        })
        .into()
}

/// What the bar of `monitor` shows: each icon's windows.
fn bar(
    windows: &[Window<u32, &'static str>],
    areas: &[(u32, &str)],
    visible: &[&str],
    monitor: &'static str,
) -> Vec<Vec<u32>> {
    let windows = on_visible_areas(windows.to_vec(), areas, visible);
    let icons = icons(&windows, &installed(), &[], &monitor);
    icons.into_iter().map(|icon| icon.windows).collect()
}

#[test]
fn switching_the_area_on_a_monitor_switches_its_bars_icons_and_not_the_other_monitors() {
    let windows = [
        window(1, "org.gnome.Nautilus", "A"),
        window(2, "org.gnome.TextEditor", "A"),
        window(3, "org.gnome.Nautilus", "B"),
    ];
    let areas = [(1, "A1"), (2, "A2"), (3, "B1")];
    assert_eq!(bar(&windows, &areas, &["A1", "B1"], "A"), [vec![1]]);
    assert_eq!(bar(&windows, &areas, &["A1", "B1"], "B"), [vec![3]]);
    assert_eq!(bar(&windows, &areas, &["A2", "B1"], "A"), [vec![2]]);
    assert_eq!(bar(&windows, &areas, &["A2", "B1"], "B"), [vec![3]]);
}

#[test]
fn an_area_that_is_not_shown_asks_while_a_window_of_it_does_and_the_one_shown_never_does() {
    // windows 1 and 2 are on A2, 3 on A1, 4 on B2; the Área of a window not told yet is not known
    let of_windows = [(1, "A2"), (2, "A2"), (3, "A1"), (4, "B2")];
    // monitor A's Áreas in their order, the first one shown
    let on_a = [("A1", true), ("A2", false)];
    assert_eq!(areas_asking(&on_a, &of_windows, &[]), [false, false]);
    assert_eq!(areas_asking(&on_a, &of_windows, &[1]), [false, true]);
    // two windows of the Área ask, and one stops: the Área still asks
    assert_eq!(areas_asking(&on_a, &of_windows, &[1, 2]), [false, true]);
    assert_eq!(areas_asking(&on_a, &of_windows, &[2]), [false, true]);
    // a window of the Área shown asks: it shows on the bar's icons, and its number stays
    assert_eq!(areas_asking(&on_a, &of_windows, &[3]), [false, false]);
    // the Área that asks is shown: it stops asking at its number; shown again behind, it asks again
    let shown = [("A1", false), ("A2", true)];
    assert_eq!(areas_asking(&shown, &of_windows, &[1]), [false, false]);
    assert_eq!(areas_asking(&on_a, &of_windows, &[1]), [false, true]);
    // another monitor's Área is not on this list, so another monitor's window does not light it
    assert_eq!(areas_asking(&on_a, &of_windows, &[4]), [false, false]);
    assert_eq!(
        areas_asking(&[("B1", true), ("B2", false)], &of_windows, &[4]),
        [false, true]
    );
    // a window with no Área told yet lights nothing
    assert_eq!(areas_asking(&on_a, &of_windows, &[9]), [false, false]);
    assert_eq!(
        areas_asking::<u32, &str>(&[], &of_windows, &[1]),
        Vec::<bool>::new()
    );
}

#[test]
fn minimised_windows_of_the_visible_area_stay_on_the_bar() {
    let minimized = Window {
        minimized: true,
        attention: false,
        ..window(1, "org.gnome.Nautilus", "A")
    };
    let windows = [minimized, window(2, "org.gnome.TextEditor", "A")];
    let areas = [(1, "A1"), (2, "A2")];
    assert_eq!(bar(&windows, &areas, &["A1"], "A"), [vec![1]]);
}

#[test]
fn moving_a_window_to_another_area_takes_its_icon_off_when_it_was_the_apps_only_one_there() {
    let active = Window {
        active: true,
        ..window(1, "org.gnome.Nautilus", "A")
    };
    let windows = [
        active,
        window(2, "org.gnome.TextEditor", "A"),
        window(3, "org.gnome.TextEditor", "A"),
    ];
    let before = [(1, "A1"), (2, "A1"), (3, "A1")];
    assert_eq!(bar(&windows, &before, &["A1"], "A"), [vec![1], vec![2, 3]]);
    // the active window moved, and one of two of an app
    let after = [(1, "A2"), (2, "A2"), (3, "A1")];
    assert_eq!(bar(&windows, &after, &["A1"], "A"), [vec![3]]);
}

#[test]
fn a_click_decides_on_the_windows_of_the_visible_area_only() {
    let active = Window {
        active: true,
        ..window(1, "org.gnome.Nautilus", "A")
    };
    let windows = [active, window(2, "org.gnome.Nautilus", "A")];
    // the icon was drawn with both windows; the second has gone to another Área since
    let areas = [(1, "A1"), (2, "A2")];
    let visible = on_visible_areas(windows.to_vec(), &areas, &["A1"]);
    assert_eq!(
        click(&visible, &nautilus(&[1, 2], false)),
        Some(Click::Minimize(1))
    );
    assert_eq!(click(&visible, &nautilus(&[2], false)), None);
}

/// Nautilus's icon with `windows`, pinned or not.
fn nautilus(windows: &[u32], pinned: bool) -> Icon<u32> {
    Icon {
        app: Some("org.gnome.Nautilus.desktop".into()),
        name: "org.gnome.Nautilus".into(),
        windows: windows.to_vec(),
        active: false,
        attention: false,
        pinned,
    }
}

#[test]
fn a_pinned_app_with_windows_only_on_another_area_shows_closed_and_its_click_opens_a_new_one() {
    let windows = [
        window(1, "org.gnome.Nautilus", "A"),
        window(2, "org.gnome.TextEditor", "A"),
    ];
    let areas = [(1, "A2"), (2, "A1")];
    let visible = on_visible_areas(windows.to_vec(), &areas, &["A1"]);
    let pinned = ["org.gnome.Nautilus.desktop".to_owned()];
    let shown = icons(&visible, &installed(), &pinned, &"A");
    assert_eq!(shown[0], nautilus(&[], true));
    assert_eq!(click(&visible, &shown[0]), Some(Click::Launch));
    // drawn while its window was on the visible Área, clicked after the Área changed
    assert_eq!(click(&visible, &nautilus(&[1], true)), Some(Click::Launch));
}

#[test]
fn the_area_of_a_monitor_that_goes_away_joins_the_other_hidden_with_its_windows() {
    // before: each monitor shows its own Área and its window
    let mut windows = [
        window(1, "org.gnome.Nautilus", "A"),
        window(2, "org.gnome.TextEditor", "B"),
    ];
    let areas = [(1, "A1"), (2, "B1")];
    assert_eq!(bar(&windows, &areas, &["A1", "B1"], "A"), [vec![1]]);
    assert_eq!(bar(&windows, &areas, &["A1", "B1"], "B"), [vec![2]]);

    // monitor B goes, as Koema Comp tells it: the window list moves its window to A, and the Área
    // list keeps B1, in A's group behind A1, no longer active; each window keeps its Área
    windows[1].monitors = vec!["A"];
    assert_eq!(bar(&windows, &areas, &["A1"], "A"), [vec![1]]);
    // B1 shown on A: its window with it
    assert_eq!(bar(&windows, &areas, &["B1"], "A"), [vec![2]]);
}

#[test]
fn a_window_not_yet_told_its_area_is_left_out() {
    let windows = [
        window(1, "org.gnome.Nautilus", "A"),
        window(2, "org.gnome.TextEditor", "A"),
    ];
    assert_eq!(bar(&windows, &[(2, "A1")], &["A1"], "A"), [vec![2]]);
}

/// An Área as Koema Comp's Área list tells it: named by a number, in the group of `monitor` (none:
/// kept with no monitor), at `place` among that monitor's Áreas.
fn told(area: u32, monitor: Option<&'static str>, place: u32, visible: bool) -> Listed<u32, &'static str> {
    Listed {
        area,
        monitors: monitor.into_iter().collect(),
        place,
        visible,
    }
}

#[test]
fn the_ilha_shows_its_monitors_areas_in_their_places_with_the_visible_one_marked() {
    // told in the order they were made: 3 was made after 1, between 1 and 2
    let list = [
        told(1, Some("A"), 0, false),
        told(2, Some("A"), 2, false),
        told(3, Some("A"), 1, true),
        told(4, Some("B"), 0, true),
        told(5, None, 0, false),
    ];
    assert_eq!(on_monitor(&list, &"A"), [(1, false), (3, true), (2, false)]);
    assert_eq!(on_monitor(&list, &"B"), [(4, true)], "each monitor its own");
    assert_eq!(on_monitor(&list, &"C"), [], "a monitor the list has not told yet");
}

#[test]
fn creating_removing_and_switching_areas_change_the_entries_and_the_mark() {
    let one = [told(1, Some("A"), 0, true), told(9, Some("B"), 0, true)];
    assert_eq!(on_monitor(&one, &"A"), [(1, true)]);
    // Koema Comp makes the new one after the visible one and shows it
    let created = [
        told(1, Some("A"), 0, false),
        told(9, Some("B"), 0, true),
        told(2, Some("A"), 1, true),
    ];
    assert_eq!(on_monitor(&created, &"A"), [(1, false), (2, true)], "created");
    assert_eq!(
        on_monitor(&created, &"B"),
        [(9, true)],
        "the other monitor unchanged"
    );
    let switched = [
        told(1, Some("A"), 0, true),
        told(9, Some("B"), 0, true),
        told(2, Some("A"), 1, false),
    ];
    assert_eq!(on_monitor(&switched, &"A"), [(1, true), (2, false)], "switched");
    assert_eq!(on_monitor(&one, &"A"), [(1, true)], "removed");
}
