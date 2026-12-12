//! "koemaWM sem tela": the Tiling of each Área de Trabalho and window reaches the Koema Shell
//! through `koema_shell_v1` version 6, and the shell asks for changes to the Área a monitor
//! shows. A shell of version 5 is told nothing new.

mod common;

use common::{koema_shell::Tiling, *};
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use koemawm::workspaces::WindowMode;
use wayland_client::protocol::{wl_output::WlOutput, wl_seat::WlSeat};

const BUILTIN: [&str; 7] = [
    "bsp",
    "columns",
    "rows",
    "vertical_stack",
    "horizontal_stack",
    "ultrawide_vertical_stack",
    "grid",
];

fn open_titled(koemawm: &mut Headless, title: &str) -> App {
    koemawm.open_app_with(300, 200, |_, toplevel| toplevel.set_title(title.into()))
}

/// Each app that was asked something hears it and draws the size asked, as apps do.
fn settle(koemawm: &mut Headless, apps: &mut [&mut App]) {
    for app in apps {
        let heard = app.client.events.xdg_configures.len();
        koemawm.roundtrip(&mut app.client);
        if app.client.events.xdg_configures.len() > heard {
            koemawm.redraw_at_configured_size(app);
        }
    }
}

/// The command `name` through the socket's own entry, as a shortcut.
fn command(koemawm: &mut Headless, name: &str) {
    let request = format!(r#"{{"command":"{name}"}}"#);
    let reply = koemawm::query::answer(&mut koemawm.state, request.as_bytes());
    assert!(reply.starts_with(b"{\"ok\""), "{name}");
}

/// The Tiling events `shell` got since this was last called, in order, each in words: a window
/// by its title, and an Área de Trabalho by its monitor and its place there.
fn told(koemawm: &mut Headless, shell: &mut TestClient, outputs: &[WlOutput]) -> Vec<String> {
    koemawm.roundtrip(shell);
    let events = std::mem::take(&mut shell.events.tiling);
    let in_words = events.into_iter().map(|event| match event {
        Tiling::Done => "done".to_owned(),
        Tiling::Window(handle, [floating, stack, index, shown]) => {
            let window = shell.events.toplevels.iter().find(|t| t.handle == handle);
            let title = &window.expect("a window of the list").title;
            format!("{title}: floating {floating}, stack {stack}, index {index}, shown {shown}")
        }
        Tiling::Area(handle, mode, layout, monocle) => {
            let places = outputs.iter().enumerate().flat_map(|(monitor, output)| {
                let group = shell.group_on(output);
                let areas = group.workspaces.iter().enumerate();
                areas.map(move |(place, area)| (monitor, place, area.clone()))
            });
            let mut places = places.filter(|(.., area)| *area == handle);
            let (monitor, place, _) = places.next().expect("an Área of a monitor");
            let mode = ["floating", "tiling"][mode as usize];
            format!("area {monitor}.{place}: {mode}, layout {layout:?}, monocle {monocle}")
        }
    });
    in_words.collect()
}

/// The same, with the lines before the last "done" sorted: windows are told in no set order.
fn sorted(mut told: Vec<String>) -> Vec<String> {
    let end = told.len().saturating_sub(1);
    told[..end].sort();
    told
}

/// Three windows in Tiling, Um and Dois in a Pilha with Dois shown, Tres beside them.
fn a_pilha_and_one(koemawm: &mut Headless, name: &str) -> [App; 3] {
    // a folder for each test: they run at the same time
    koemawm.configure(
        &format!("tiling-told-{name}"),
        "[tiling]\ndefault_layout = \"columns\"\n",
    );
    let mut apps = ["Um", "Dois", "Tres"].map(|title| open_titled(koemawm, title));
    command(koemawm, "toggle-tiling");
    // Tres, the last opened, is the main one and has the focus; Dois is beside it
    command(koemawm, "focus-right");
    command(koemawm, "stack-right");
    let [a, b, c] = &mut apps;
    settle(koemawm, &mut [a, b, c]);
    apps
}

#[test]
fn a_shell_that_binds_is_told_the_layouts_and_the_tiling_of_every_area_and_window_once() {
    for shell_first in [false, true] {
        let mut koemawm = Headless::new();
        let _apps = a_pilha_and_one(&mut koemawm, "bind");
        command(&mut koemawm, "new-workspace");
        let _alone = open_titled(&mut koemawm, "Quatro");
        let (mut shell, _) = koemawm.connect_shell_with_lists_at(6, shell_first);
        let output = shell.bind_output(0);
        let all = told(&mut koemawm, &mut shell, &[output]);
        assert_eq!(shell.events.tiling_layout_lists, [BUILTIN.map(String::from)]);
        assert_eq!(
            sorted(all),
            [
                "Dois: floating 0, stack 1, index 0, shown 0",
                "Quatro: floating 0, stack 0, index 0, shown 1",
                "Tres: floating 0, stack 0, index 0, shown 1",
                "Um: floating 0, stack 1, index 1, shown 1",
                "area 0.0: tiling, layout \"columns\", monocle 0",
                "area 0.1: floating, layout \"\", monocle 0",
                "done",
            ]
        );
        assert_eq!(told(&mut koemawm, &mut shell, &[]), [""; 0], "and nothing more");
    }
}

#[test]
fn each_change_is_told_once_with_one_done_and_nothing_is_told_when_nothing_changes() {
    let mut koemawm = Headless::new();
    let mut a = open_titled(&mut koemawm, "Um");
    let mut b = open_titled(&mut koemawm, "Dois");
    let (mut shell, _) = koemawm.connect_shell_with_lists_at(6, false);
    let outputs = [shell.bind_output(0)];
    told(&mut koemawm, &mut shell, &outputs);
    let mut after = |koemawm: &mut Headless, name: &str| {
        command(koemawm, name);
        settle(koemawm, &mut [&mut a, &mut b]);
        sorted(told(koemawm, &mut shell, &outputs))
    };

    // the Área alone: its windows were in no Pilha and did not float in Tiling before either
    assert_eq!(
        after(&mut koemawm, "toggle-tiling"),
        ["area 0.0: tiling, layout \"bsp\", monocle 0", "done"]
    );
    assert_eq!(
        after(&mut koemawm, "next-tiling-layout"),
        ["area 0.0: tiling, layout \"columns\", monocle 0", "done"]
    );
    assert_eq!(
        after(&mut koemawm, "toggle-monocle"),
        ["area 0.0: tiling, layout \"columns\", monocle 1", "done"]
    );
    assert_eq!(
        after(&mut koemawm, "toggle-monocle"),
        ["area 0.0: tiling, layout \"columns\", monocle 0", "done"]
    );
    // Dois has the focus
    assert_eq!(
        after(&mut koemawm, "toggle-floating"),
        ["Dois: floating 1, stack 0, index 0, shown 1", "done"]
    );
    assert_eq!(
        after(&mut koemawm, "toggle-floating"),
        ["Dois: floating 0, stack 0, index 0, shown 1", "done"]
    );
    let stacked = after(&mut koemawm, "stack-all");
    assert_eq!(stacked.len(), 3, "{stacked:?}");
    assert!(
        stacked
            .iter()
            .all(|line| line == "done" || line.contains("stack 1")),
        "{stacked:?}"
    );
    assert_eq!(after(&mut koemawm, "stack-all"), [""; 0], "nothing changed");
    // Tiling off: the Área and each window of the Pilha once
    assert_eq!(
        after(&mut koemawm, "toggle-tiling"),
        [
            "Dois: floating 0, stack 0, index 0, shown 1",
            "Um: floating 0, stack 0, index 0, shown 1",
            "area 0.0: floating, layout \"columns\", monocle 0",
            "done"
        ]
    );
    assert_eq!(after(&mut koemawm, "focus-left"), [""; 0]);
}

#[test]
fn the_requests_act_on_the_area_a_monitor_shows_wherever_the_focus_is_and_set_what_is_asked() {
    let mut koemawm = Headless::new();
    let laptop = koemawm.output.clone();
    let ext = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.motion(1500.0, 100.0);
    let mut a = open_titled(&mut koemawm, "Um");
    let mut b = open_titled(&mut koemawm, "Dois");
    // the focus goes to the other monitor
    koemawm.motion(100.0, 100.0);
    let mut here = open_titled(&mut koemawm, "Aqui");
    let (mut shell, proxy) = koemawm.connect_shell_with_lists_at(6, false);
    let outputs = [shell.bind_output(0), shell.bind_output(1)];
    told(&mut koemawm, &mut shell, &outputs);
    let area = shell.area_handle(&outputs[1], 0);
    let mode = |koemawm: &Headless, output| {
        let workspaces = &koemawm.state.workspaces[output];
        workspaces.list[workspaces.visible].mode
    };
    let mut asked = |koemawm: &mut Headless, shell: &mut TestClient| {
        koemawm.roundtrip(shell);
        settle(koemawm, &mut [&mut a, &mut b, &mut here]);
        sorted(told(koemawm, shell, &outputs))
    };

    proxy.set_workspace_tiling(&area, 1);
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        ["area 1.0: tiling, layout \"bsp\", monocle 0", "done"]
    );
    assert_eq!(
        (mode(&koemawm, &ext), mode(&koemawm, &laptop)),
        (WindowMode::Tiling, WindowMode::Floating)
    );
    // on the screen too: the two side by side on the other monitor
    let on_ext = |koemawm: &Headless| {
        let rect = |title: &str| {
            let mut windows = koemawm.state.space.elements();
            let window = windows.find(|w| w.title() == title).expect("on screen");
            let r = koemawm.state.space.element_geometry(window).unwrap();
            (r.loc.x, r.loc.y, r.size.w, r.size.h)
        };
        (rect("Um"), rect("Dois"))
    };
    let (um, dois) = on_ext(&koemawm);
    assert!(um.0 >= 1280 && dois.0 >= 1280, "{um:?} {dois:?}");
    assert!(
        um.0 >= dois.0 + dois.2 || dois.0 >= um.0 + um.2,
        "side by side: {um:?} {dois:?}"
    );
    let in_bsp = (um, dois);
    proxy.set_workspace_tiling(&area, 1);
    assert_eq!(asked(&mut koemawm, &mut shell), [""; 0], "on already");

    proxy.set_workspace_layout(&area, "grid".into());
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        ["area 1.0: tiling, layout \"grid\", monocle 0", "done"]
    );
    proxy.set_workspace_layout(&area, "grid".into());
    proxy.set_workspace_layout(&area, "spiral".into());
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        [""; 0],
        "the same one, and one that is none"
    );

    // the focus is on the other monitor: the window of the layout in front, the last opened
    proxy.set_workspace_monocle(&area, 1);
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        ["area 1.0: tiling, layout \"grid\", monocle 1", "done"]
    );
    let in_sight: Vec<String> = (koemawm.state.space.elements())
        .filter(|w| w.title() != "Aqui" && !w.behind_monocle())
        .map(|w| w.title())
        .collect();
    assert_eq!(in_sight, ["Dois"]);
    proxy.set_workspace_monocle(&area, 1);
    assert_eq!(asked(&mut koemawm, &mut shell), [""; 0]);
    proxy.set_workspace_monocle(&area, 0);
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        ["area 1.0: tiling, layout \"grid\", monocle 0", "done"]
    );

    // rows: one over the other, so the layout asked for is the one on screen
    proxy.set_workspace_layout(&area, "rows".into());
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        ["area 1.0: tiling, layout \"rows\", monocle 0", "done"]
    );
    let (um, dois) = on_ext(&koemawm);
    assert_ne!((um, dois), in_bsp);
    assert!(
        um.1 >= dois.1 + dois.3 || dois.1 >= um.1 + um.3,
        "one over the other: {um:?} {dois:?}"
    );
    proxy.set_workspace_layout(&area, "grid".into());
    asked(&mut koemawm, &mut shell);

    let um = shell.toplevel("Um").handle.clone();
    proxy.set_toplevel_floating(&um, 1);
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        ["Um: floating 1, stack 0, index 0, shown 1", "done"]
    );
    // it floats in front of the layout, with the focus still on the other monitor
    let order: Vec<String> = koemawm.stacking().iter().map(|w| w.title()).collect();
    let place = |title: &str| order.iter().position(|t| t == title).unwrap();
    assert!(place("Um") > place("Dois"), "{order:?}");
    proxy.set_toplevel_floating(&um, 1);
    assert_eq!(asked(&mut koemawm, &mut shell), [""; 0]);
    proxy.set_toplevel_floating(&um, 0);
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        ["Um: floating 0, stack 0, index 0, shown 1", "done"]
    );
    // on an Área that floats, a window is not taken out of a layout it is not in
    proxy.set_toplevel_floating(&shell.toplevel("Aqui").handle, 1);
    proxy.set_workspace_monocle(&shell.area_handle(&outputs[0], 0), 1);
    assert_eq!(asked(&mut koemawm, &mut shell), [""; 0]);
    assert_eq!(
        koemawm.state.focused_window().map(|w| w.title()).as_deref(),
        Some("Aqui"),
        "the focus stayed"
    );

    proxy.set_workspace_tiling(&area, 0);
    assert_eq!(
        asked(&mut koemawm, &mut shell),
        ["area 1.0: floating, layout \"grid\", monocle 0", "done"]
    );
}

#[test]
fn a_request_for_a_hidden_area_or_for_what_is_gone_is_ignored_without_a_protocol_error() {
    let mut koemawm = Headless::new();
    let mut a = open_titled(&mut koemawm, "Um");
    let (mut shell, proxy) = koemawm.connect_shell_with_lists_at(6, false);
    let outputs = [shell.bind_output(0)];
    command(&mut koemawm, "new-workspace");
    told(&mut koemawm, &mut shell, &outputs);
    let (hidden, shown) = (
        shell.area_handle(&outputs[0], 0),
        shell.area_handle(&outputs[0], 1),
    );
    let um = shell.toplevel("Um").handle.clone();

    // hidden: the Área, and a window of it
    proxy.set_workspace_tiling(&hidden, 1);
    proxy.set_workspace_layout(&hidden, "grid".into());
    proxy.set_workspace_monocle(&hidden, 1);
    proxy.set_toplevel_floating(&um, 1);
    assert_eq!(told(&mut koemawm, &mut shell, &outputs), [""; 0]);
    let list = &koemawm.state.workspaces[&koemawm.output].list;
    assert_eq!(
        (list[0].mode, list[0].layout.is_none()),
        (WindowMode::Floating, true)
    );

    // gone: the Área removed and the window closed, asked for before the shell hears of it
    command(&mut koemawm, "remove-workspace");
    a.toplevel.destroy();
    a.surface.destroy();
    koemawm.roundtrip(&mut a.client);
    proxy.set_workspace_tiling(&shown, 1);
    proxy.set_workspace_layout(&shown, "grid".into());
    proxy.set_workspace_monocle(&shown, 1);
    proxy.set_toplevel_floating(&um, 1);
    koemawm.roundtrip(&mut shell);
    koemawm.roundtrip(&mut shell);
    let list = &koemawm.state.workspaces[&koemawm.output].list;
    assert_eq!((list.len(), list[0].mode), (1, WindowMode::Floating));
}

#[test]
fn activating_a_window_hidden_in_a_pilha_or_behind_the_monocle_shows_it_with_the_focus() {
    let mut koemawm = Headless::new();
    let [mut a, mut b, mut c] = a_pilha_and_one(&mut koemawm, "activate");
    let (mut shell, _) = koemawm.connect_shell_with_lists_at(6, false);
    let outputs = [shell.bind_output(0)];
    let seat: WlSeat = shell.bind(9);
    told(&mut koemawm, &mut shell, &outputs);
    let focus = |koemawm: &Headless| {
        let focused = koemawm.state.focused_window().expect("a window");
        assert!(!focused.behind_monocle(), "the focus is on a window in sight");
        focused.title()
    };
    let hidden = if focus(&koemawm) == "Um" { "Dois" } else { "Um" };

    shell.toplevel(hidden).handle.activate(&seat);
    koemawm.roundtrip(&mut shell);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focus(&koemawm), hidden);
    let lines = told(&mut koemawm, &mut shell, &outputs);
    assert_eq!(hidden, "Dois");
    assert_eq!(
        sorted(lines),
        [
            "Dois: floating 0, stack 1, index 0, shown 1",
            "Um: floating 0, stack 1, index 1, shown 0",
            "done"
        ]
    );

    // behind the monóculo of the Pilha's window
    command(&mut koemawm, "toggle-monocle");
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    shell.toplevel("Tres").handle.activate(&seat);
    koemawm.roundtrip(&mut shell);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focus(&koemawm), "Tres");
}

#[test]
fn the_layouts_of_the_folder_are_told_after_the_others_and_again_when_they_change() {
    let mut koemawm = Headless::new();
    let (mut shell, _) = koemawm.connect_shell_with_lists_at(6, false);
    let dir = common::config_dir("tiling-told-folder");
    let folder = dir.join("layouts");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let leitura = "[[column]]\nkind = \"primary\"\nwidth = 45\n\n[[column]]\nkind = \"secondary\"\nwindows = 2\n\n[[column]]\nkind = \"rest\"\n";
    std::fs::write(folder.join("leitura.toml"), leitura).unwrap();
    koemawm.configure("tiling-told-folder", "");
    assert_eq!(koemawm.state.config_errors, vec![]);
    koemawm.roundtrip(&mut shell);
    let lists = &shell.events.tiling_layout_lists;
    assert_eq!(lists.len(), 2, "{lists:?}");
    assert_eq!(lists[1][..7], BUILTIN.map(String::from));
    assert_eq!(lists[1][7..], ["leitura"]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.tiling_layout_lists.len(), 2, "not again");

    // the layout an Área de Trabalho has goes away with its file: the name told is of the list
    let output = shell.bind_output(0);
    told(&mut koemawm, &mut shell, std::slice::from_ref(&output));
    let request = br#"{"command":"set-tiling-layout","layout":"leitura"}"#;
    assert!(koemawm::query::answer(&mut koemawm.state, request).starts_with(b"{\"ok\""));
    let lines = told(&mut koemawm, &mut shell, std::slice::from_ref(&output));
    assert_eq!(
        lines,
        ["area 0.0: floating, layout \"leitura\", monocle 0", "done"]
    );
    std::fs::remove_file(folder.join("leitura.toml")).unwrap();
    koemawm.configure("tiling-told-folder", "");
    let lines = told(&mut koemawm, &mut shell, &[output]);
    assert_eq!(shell.events.tiling_layout_lists[2], BUILTIN.map(String::from));
    assert_eq!(lines.len(), 2, "{lines:?}");
    let name = lines[0].split('"').nth(1).unwrap();
    assert!(BUILTIN.contains(&name), "{lines:?}");
}

#[test]
fn a_shell_of_version_5_is_told_nothing_of_the_tiling_and_still_the_area_of_each_window() {
    let mut koemawm = Headless::new();
    let _a = open_titled(&mut koemawm, "Um");
    let (mut shell, _): (_, KoemaShellV1) = koemawm.connect_shell_with_lists_at(5, false);
    let output = shell.bind_output(0);
    command(&mut koemawm, "toggle-tiling");
    koemawm.roundtrip(&mut shell);
    assert!(shell.events.tiling.is_empty() && shell.events.tiling_layout_lists.is_empty());
    assert_eq!(shell.area_of_window("Um"), Some(shell.area_handle(&output, 0)));
}

#[test]
fn a_window_hidden_in_a_pilha_asked_to_float_comes_in_sight_in_front_and_the_other_stays_shown() {
    let mut koemawm = Headless::new();
    let [mut a, mut b, mut c] = a_pilha_and_one(&mut koemawm, "float");
    let (mut shell, proxy) = koemawm.connect_shell_with_lists_at(6, false);
    let outputs = [shell.bind_output(0)];
    told(&mut koemawm, &mut shell, &outputs);
    // Dois is hidden behind Um
    proxy.set_toplevel_floating(&shell.toplevel("Dois").handle, 1);
    koemawm.roundtrip(&mut shell);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        sorted(told(&mut koemawm, &mut shell, &outputs)),
        [
            "Dois: floating 1, stack 0, index 0, shown 1",
            "Um: floating 0, stack 0, index 0, shown 1",
            "done"
        ]
    );
    let order: Vec<(String, bool)> = (koemawm.stacking().iter())
        .map(|w| (w.title(), w.behind_monocle()))
        .collect();
    assert!(
        order.iter().all(|(_, hidden)| !hidden),
        "all three in sight: {order:?}"
    );
    assert_eq!(
        order.last().map(|(title, _)| title.as_str()),
        Some("Dois"),
        "in front: {order:?}"
    );
}

#[test]
fn a_still_screen_stays_still_with_a_shell_told_the_tiling_and_a_request_that_changes_nothing() {
    let mut koemawm = Headless::new();
    let [mut a, mut b, mut c] = a_pilha_and_one(&mut koemawm, "still");
    let (mut shell, proxy) = koemawm.connect_shell_with_lists_at(6, false);
    let outputs = [shell.bind_output(0)];
    told(&mut koemawm, &mut shell, &outputs);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.state.redraw_queued = false;
    for _ in 0..5 {
        koemawm.state.after_dispatch();
    }
    assert!(
        !koemawm.state.redraw_queued,
        "what runs after each turn of the loop draws nothing"
    );
    assert_eq!(told(&mut koemawm, &mut shell, &outputs), [""; 0]);

    // what is so already: no app is asked anything
    let heard = |apps: [&App; 3]| apps.map(|app| app.client.events.xdg_configures.len());
    let before = heard([&a, &b, &c]);
    let area = shell.area_handle(&outputs[0], 0);
    proxy.set_workspace_tiling(&area, 1);
    proxy.set_workspace_layout(&area, "columns".into());
    proxy.set_workspace_monocle(&area, 0);
    proxy.set_toplevel_floating(&shell.toplevel("Tres").handle, 0);
    koemawm.roundtrip(&mut shell);
    for app in [&mut a, &mut b, &mut c] {
        koemawm.roundtrip(&mut app.client);
    }
    assert_eq!(heard([&a, &b, &c]), before);
    assert_eq!(told(&mut koemawm, &mut shell, &outputs), [""; 0]);
}
