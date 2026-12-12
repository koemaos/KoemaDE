//! "koemaWM sem tela": Tiling, the Modo de Janelas in which a layout places the windows of an
//! Área de Trabalho.

mod common;

use std::time::{Duration, Instant};

use koema_config::koemawm::TilingLayout;
use koemawm::{animation::Clock, frame::TITLE_BAR_HEIGHT, window::WindowElement, workspaces::WindowMode};
use smithay::{
    input::keyboard::Keycode,
    reexports::calloop::EventLoop,
    utils::{Logical, Rectangle},
};
use wayland_client::protocol::wl_compositor;
use wayland_protocols::xdg::shell::client::{
    xdg_toplevel::{self, State as Told},
    xdg_wm_base,
};

use common::*;

const KEY_T: Keycode = Keycode::new(20 + 8);
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
/// In the window mode, where the modifier is Alt.
const TOGGLE_TILING: [Keycode; 2] = [KEY_LEFTALT, KEY_T];
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
const NEXT_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT];

/// The monitor is 1280x720 and nothing takes room from it.
fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}
macro_rules! tiles {
    ($($name:ident = $x:expr, $y:expr, $w:expr, $h:expr;)*) => {
        $(#[allow(non_snake_case)] fn $name() -> Rectangle<i32, Logical> { rect($x, $y, $w, $h) })*
    };
}
tiles! {
    LEFT = 0, 0, 640, 720;
    RIGHT = 640, 0, 640, 720;
    TOP_RIGHT = 640, 0, 640, 360;
    BOTTOM_RIGHT = 640, 360, 640, 360;
}

/// With no gap, margin nor border, so each window of a layout is its tile.
fn new() -> Headless {
    let mut koemawm = Headless::new();
    koemawm.without_tiling_room();
    koemawm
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

fn mode(koemawm: &Headless) -> WindowMode {
    let workspaces = &koemawm.state.workspaces[&koemawm.output];
    workspaces.list[workspaces.visible].mode
}

#[test]
fn the_shortcut_puts_the_windows_of_the_area_in_bsp_and_again_back_where_they_floated() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.place(&a, 50, 60);
    let mut b = koemawm.open_app(400, 250);
    koemawm.place(&b, 500, 300);
    let floating = (koemawm.geometry(&a), koemawm.geometry(&b));

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(mode(&koemawm), WindowMode::Tiling);
    // the front window is the main one
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());
    assert_eq!(koemawm.window(&a).tile(), Some(RIGHT()));

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(mode(&koemawm), WindowMode::Floating);
    assert_eq!((koemawm.geometry(&a), koemawm.geometry(&b)), floating);
    assert_eq!(koemawm.window(&a).tile(), None);
}

#[test]
fn the_sockets_command_does_what_the_shortcut_does_and_asks_for_the_screen_to_be_drawn() {
    let command = |koemawm: &mut Headless, request: &str| {
        let reply = koemawm::query::answer(&mut koemawm.state, request.as_bytes());
        String::from_utf8(reply).unwrap()
    };
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.place(&a, 50, 60);
    let mut b = koemawm.open_app(400, 250);
    koemawm.place(&b, 500, 300);
    let floating = (koemawm.geometry(&a), koemawm.geometry(&b));

    // what changes nothing draws nothing
    koemawm.state.redraw_queued = false;
    command(&mut koemawm, r#"{"query":"session"}"#);
    command(&mut koemawm, r#"{"command":"nope"}"#);
    assert!(!koemawm.state.redraw_queued);

    let reply = command(&mut koemawm, r#"{"command":"toggle-tiling"}"#);
    assert_eq!(reply, "{\"ok\":null,\"version\":1}\n");
    assert!(koemawm.state.redraw_queued, "the new arrangement is drawn");
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(mode(&koemawm), WindowMode::Tiling);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());

    koemawm.state.redraw_queued = false;
    command(&mut koemawm, r#"{"command":"toggle-tiling"}"#);
    assert!(koemawm.state.redraw_queued);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(mode(&koemawm), WindowMode::Floating);
    assert_eq!((koemawm.geometry(&a), koemawm.geometry(&b)), floating);
}

/// Sends the command `name`, with `arguments` written as JSON keys, and gives the reply's line.
fn command(koemawm: &mut Headless, name: &str, arguments: &str) -> String {
    let request = format!(r#"{{"command":"{name}"{arguments}}}"#);
    String::from_utf8(koemawm::query::answer(&mut koemawm.state, request.as_bytes())).unwrap()
}

/// The command `name` is done, and every app has drawn what it was asked.
/// A command that acts on a window replies with the one it acted on.
fn done(koemawm: &mut Headless, apps: &mut [&mut App], name: &str) {
    let on_window = koemawm::query::commands_on().0.iter().any(|n| n == name);
    let on = focused(koemawm).filter(|_| on_window);
    let ok = on.map_or("null".into(), |w| format!("{{\"window\":{}}}", w.number()));
    assert_eq!(
        command(koemawm, name, ""),
        format!("{{\"ok\":{ok},\"version\":1}}\n"),
        "{name}"
    );
    settle(koemawm, apps);
}

/// The `ok` of the query `name`.
fn asked(koemawm: &mut Headless, name: &str) -> serde_json::Value {
    let request = format!(r#"{{"query":"{name}"}}"#);
    let reply = koemawm::query::answer(&mut koemawm.state, request.as_bytes());
    serde_json::from_slice::<serde_json::Value>(&reply).unwrap()["ok"].take()
}

/// The `ok` or the `error` of the command `name`.
fn replied(koemawm: &mut Headless, name: &str, arguments: &str) -> serde_json::Value {
    let mut reply: serde_json::Value = serde_json::from_str(&command(koemawm, name, arguments)).unwrap();
    let error = reply["error"].take();
    if error.is_null() {
        reply["ok"].take()
    } else {
        error
    }
}

/// A window's number stays while it lives and no later window gets it.
#[test]
fn a_windows_number_stays_and_is_never_given_again() {
    let mut koemawm = new();
    let a = koemawm.open_app(300, 200);
    let first = koemawm.window(&a).number();
    assert_eq!(koemawm.window(&a).number(), first);
    assert_eq!(asked(&mut koemawm, "windows")[0]["id"], first);
    a.toplevel.destroy();
    a.surface.destroy();
    let mut a = a;
    koemawm.roundtrip(&mut a.client);
    assert_eq!(asked(&mut koemawm, "windows"), serde_json::json!([]));
    let b = koemawm.open_app(300, 200);
    let c = koemawm.open_app(300, 200);
    let (b, c) = (koemawm.window(&b).number(), koemawm.window(&c).number());
    assert!(b != first && c != first && b != c, "{first} {b} {c}");
}

/// `workspaces` and `windows` tell two Áreas de Trabalho, a Pilha, a
/// floating window and a minimised one, by numbers a command takes; asking draws nothing.
#[test]
fn the_queries_tell_the_areas_and_the_windows_and_ask_for_no_redraw() {
    use serde_json::json;
    let mut koemawm = new();
    // b shown over c on the left, a on the right, then out of the layout
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let tiling_layout = layout_name(&koemawm);
    let [na, nb, nc] = [&a, &b, &c].map(|app| koemawm.window(app).number());
    koemawm.chord(&NEW_WORKSPACE);
    let mut d = open_with_app_id(&mut koemawm, "calc", false);
    let mut e = koemawm.open_app(300, 200);
    let minimised = koemawm.window(&d);
    koemawm.state.minimize_window(&minimised);
    koemawm.sync(&mut [&mut a, &mut b, &mut c, &mut d, &mut e]);
    koemawm.state.redraw_queued = false;

    let (a, b, c, d, e) = (na, nb, nc, minimised.number(), koemawm.window(&e).number());
    let list = &koemawm.state.workspaces[&koemawm.output].list;
    let (first, second) = (list[0].id.number(), list[1].id.number());
    let output = koemawm.output.name();
    assert_eq!(
        asked(&mut koemawm, "workspaces"),
        json!([
            {
                "id": first, "output": output, "index": 1, "shown": false, "mode": "tiling",
                "layout": tiling_layout, "monocle": null, "stack_new_windows": false,
                "places": [[b, c]],
            },
            {
                "id": second, "output": output, "index": 2, "shown": true, "mode": "floating",
                "layout": null, "monocle": null, "stack_new_windows": false, "places": [],
            },
        ])
    );
    let windows = asked(&mut koemawm, "windows");
    let told = |id: u64, key: &str| {
        let mut all = windows.as_array().unwrap().iter();
        all.find(|w| w["id"] == id)
            .unwrap_or_else(|| panic!("window {id}"))[key]
            .clone()
    };
    assert_eq!(windows.as_array().unwrap().len(), 5);
    for (id, workspace, floating, minimized, focused) in [
        (a, first, true, false, false),
        (b, first, false, false, false),
        (c, first, false, false, false),
        (d, second, true, true, false),
        (e, second, true, false, true),
    ] {
        assert_eq!(told(id, "workspace"), workspace, "{id}");
        assert_eq!(told(id, "floating"), floating, "{id}");
        assert_eq!(told(id, "minimized"), minimized, "{id}");
        assert_eq!(told(id, "focused"), focused, "{id}");
        for key in ["maximized", "fullscreen", "ignored"] {
            assert_eq!(told(id, key), false, "{id} {key}");
        }
        assert!(told(id, "title").is_string());
    }
    assert_eq!(told(d, "app_id"), "calc");
    assert!(!koemawm.state.redraw_queued, "a query draws nothing");
}

/// A command acts on the window or the Área de Trabalho given, and replies
/// with the window; a number that is none, and a key a command does not take, are named.
#[test]
fn a_command_acts_on_the_window_or_the_area_given_and_names_what_it_does_not_know() {
    use serde_json::json;
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    let (wa, wb) = (koemawm.window(&a), koemawm.window(&b));
    let (na, nb) = (wa.number(), wb.number());
    assert_eq!(focused(&koemawm), Some(wb.clone()));
    let window = |n: u64| format!(r#","window":{n}"#);
    let workspace = |n: u64| format!(r#","workspace":{n}"#);

    assert_eq!(
        replied(&mut koemawm, "maximize-window", &window(na)),
        json!({"window": na})
    );
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(wa.is_maximized() && !wb.is_maximized());
    assert_eq!(
        replied(&mut koemawm, "restore-window", ""),
        json!({"window": nb}),
        "the focused one"
    );
    assert_eq!(
        replied(&mut koemawm, "restore-window", &window(na)),
        json!({"window": na})
    );
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(!wa.is_maximized());

    for (name, arguments, error) in [
        (
            "close-window",
            r#","window":999999"#,
            r#""window": there is no window 999999"#,
        ),
        (
            "close-window",
            r#","window":"x""#,
            r#""window" is not a number: "x""#,
        ),
        ("focus-left", &*window(na), r#"focus-left does not take "window""#),
        (
            "next-workspace",
            r#","workspace":0"#,
            r#"next-workspace does not take "workspace""#,
        ),
        (
            "focus-workspace",
            r#","workspace":999999"#,
            r#""workspace": there is no workspace 999999"#,
        ),
        (
            "focus-workspace",
            "",
            r#"focus-workspace: "workspace" is missing"#,
        ),
        ("focus-window", "", r#"focus-window: "window" is missing"#),
    ] {
        assert_eq!(
            replied(&mut koemawm, name, arguments),
            error,
            "{name} {arguments}"
        );
    }

    // from another Área de Trabalho
    koemawm.chord(&NEW_WORKSPACE);
    let ids = |koemawm: &Headless| {
        let workspaces = &koemawm.state.workspaces[&koemawm.output];
        let ids: Vec<u64> = workspaces.list.iter().map(|w| w.id.number()).collect();
        (ids, workspaces.visible)
    };
    let (areas, shown) = ids(&koemawm);
    assert_eq!((areas.len(), shown), (2, 1));
    // Maximised there, where it stays
    assert_eq!(
        replied(&mut koemawm, "maximize-window", &window(na)),
        json!({"window": na})
    );
    assert!(wa.is_maximized());
    assert_eq!(
        replied(&mut koemawm, "restore-window", &window(na)),
        json!({"window": na})
    );
    assert!(!wa.is_maximized());
    assert_eq!(ids(&koemawm).1, 1);
    assert_eq!(
        replied(&mut koemawm, "close-window", &window(na)),
        json!({"window": na})
    );
    koemawm.sync(&mut [&mut a, &mut b]);
    assert!(a.client.events.close_requested && !b.client.events.close_requested);
    assert_eq!(ids(&koemawm).1, 1, "its Área de Trabalho is not brought");

    assert_eq!(
        replied(&mut koemawm, "focus-workspace", &workspace(areas[0])),
        json!(null)
    );
    assert_eq!(ids(&koemawm), (areas.clone(), 0));
    assert_eq!(focused(&koemawm), Some(wb.clone()));
    assert_eq!(
        replied(&mut koemawm, "remove-workspace", &workspace(areas[1])),
        json!(null)
    );
    assert_eq!(ids(&koemawm), (vec![areas[0]], 0), "the hidden one is removed");
    assert_eq!(focused(&koemawm), Some(wb));
}

/// The commands that move a window to another Área de Trabalho or monitor
/// act on the one given, not the focused one, and the focus stays where it was unless the
/// screen goes with the window.
#[test]
fn a_window_that_is_not_the_focused_one_is_sent_and_moved_and_the_focus_stays() {
    use serde_json::json;
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koemawm.window(app));
    let window = |w: &WindowElement| format!(r#","window":{}"#, w.number());
    let area = |koemawm: &mut Headless, w: &WindowElement| {
        let windows = asked(koemawm, "windows");
        let mut all = windows.as_array().unwrap().iter();
        all.find(|told| told["id"] == w.number()).unwrap()["workspace"].clone()
    };
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let list = &koemawm.state.workspaces[&koemawm.output].list;
    let (first, second) = (list[0].id.number(), list[1].id.number());
    // the focus on a window of the layout, behind one that floats in front
    let floating = focused(&koemawm).expect("one of the three");
    koemawm.chord(&TOGGLE_FLOATING);
    let mut tiled = [&wa, &wb, &wc].into_iter().filter(|w| **w != floating);
    let (had, other) = (tiled.next().unwrap().clone(), tiled.next().unwrap().clone());
    command(&mut koemawm, "focus-window", &window(&had));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(had.clone()));
    assert_eq!(
        koemawm.stacking().last(),
        Some(&floating),
        "in front of the layout"
    );

    // sent: the screen and the focus stay
    let reply = replied(&mut koemawm, "send-window-to-next-workspace", &window(&other));
    assert_eq!(reply, json!({"window": other.number()}));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(area(&mut koemawm, &other), second);
    assert_eq!(area(&mut koemawm, &had), first);
    assert_eq!(koemawm.state.workspaces[&koemawm.output].visible, 0);
    assert_eq!(focused(&koemawm), Some(had.clone()));

    // moved: the screen goes with it, and it has the focus there
    let third = floating;
    let reply = replied(&mut koemawm, "move-window-to-next-workspace", &window(&third));
    assert_eq!(reply, json!({"window": third.number()}));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(area(&mut koemawm, &third), second);
    assert_eq!(area(&mut koemawm, &had), first);
    assert_eq!(koemawm.state.workspaces[&koemawm.output].visible, 1);
    assert_eq!(focused(&koemawm), Some(third.clone()));

    // to another monitor: the one given goes, the focus stays
    koemawm.add_output(OUTPUT_SIZE);
    let reply = replied(&mut koemawm, "window-to-right-monitor", &window(&other));
    assert_eq!(reply, json!({"window": other.number()}));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let x = |w: &WindowElement| koemawm.state.space.element_geometry(w).unwrap().loc.x;
    assert!(x(&other) >= 1280 && x(&third) < 1280);
    assert_eq!(focused(&koemawm), Some(third));
}

/// A window hidden in a Pilha is on screen for a command: maximised, it is
/// the one seen; sent away, the one shown and the focus stay.
#[test]
fn a_window_hidden_in_a_pilha_is_maximised_and_sent_by_its_number() {
    use serde_json::json;
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    let (wb, wc) = (koemawm.window(&b), koemawm.window(&c));
    let window = format!(r#","window":{}"#, wc.number());
    assert!(hidden(&koemawm, &c));

    assert_eq!(
        replied(&mut koemawm, "maximize-window", &window),
        json!({"window": wc.number()})
    );
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(wc.is_maximized());
    let focus = focused(&koemawm).expect("a window");
    assert!(!focus.behind_monocle(), "the focus is on a window in sight");
    assert_eq!(
        replied(&mut koemawm, "restore-window", &window),
        json!({"window": wc.number()})
    );
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let before = focused(&koemawm).expect("a window");
    assert!(!before.behind_monocle());
    let hidden_one = if before == wc { wb.clone() } else { wc.clone() };
    let window = format!(r#","window":{}"#, hidden_one.number());
    let reply = replied(&mut koemawm, "send-window-to-next-workspace", &window);
    assert_eq!(reply, json!({"window": hidden_one.number()}));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(before.clone()));
    assert!(!before.behind_monocle());
    assert!(
        koemawm.state.space.elements().all(|w| *w != hidden_one),
        "it went"
    );
}

/// `focus-window` brings the window's Área de Trabalho and gives it the
/// focus; one hidden in a Pilha is shown there, one minimised comes back. The focus never
/// stays on a window out of sight.
#[test]
fn focus_window_brings_the_area_shows_the_window_in_its_pilha_and_gives_it_the_focus() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    let (wa, wc) = (koemawm.window(&a), koemawm.window(&c));
    koemawm.state.minimize_window(&wa);
    koemawm.chord(&NEW_WORKSPACE);
    assert_eq!(focused(&koemawm), None);

    let reply = command(
        &mut koemawm,
        "focus-window",
        &format!(r#","window":{}"#, wc.number()),
    );
    assert_eq!(
        reply,
        format!("{{\"ok\":{{\"window\":{}}},\"version\":1}}\n", wc.number())
    );
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.state.workspaces[&koemawm.output].visible, 0);
    assert_eq!(focused(&koemawm), Some(wc.clone()));
    assert!(
        !hidden(&koemawm, &c) && hidden(&koemawm, &b),
        "c is the one shown of the Pilha"
    );

    command(
        &mut koemawm,
        "focus-window",
        &format!(r#","window":{}"#, wa.number()),
    );
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(!koemawm.state.is_minimized(&wa));
    assert_eq!(focused(&koemawm), Some(wa));
}

/// The commands of the Tiling do what their shortcuts do, a family at a time.
#[test]
fn the_commands_of_the_tiling_focus_move_resize_change_the_layout_the_states_and_the_pilhas() {
    let whole = rect(0, 0, 1280, 720);
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let first = at(&koemawm, &c);
    let main = koemawm.window(&c);
    let is_c = |koemawm: &Headless| focused(koemawm).as_ref() == Some(&main);

    // focus
    assert!(is_c(&koemawm));
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "focus-right");
    assert!(!is_c(&koemawm));
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "focus-left");
    assert!(is_c(&koemawm));

    // move: c changes places with its neighbour, and back
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "move-window-right");
    assert_ne!(at(&koemawm, &c), first);
    assert!(is_c(&koemawm), "the focus goes with it");
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "move-window-left");
    assert_eq!(at(&koemawm, &c), first);

    // resize
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "grow-horizontally");
    assert!(at(&koemawm, &c).2 > first.2, "wider");
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "shrink-horizontally");
    assert_eq!(at(&koemawm, &c), first);

    // the layout: the next, the previous, and one by its name
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "next-tiling-layout");
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns));
    assert_eq!([at(&koemawm, &c), at(&koemawm, &b), at(&koemawm, &a)], IN_COLUMNS);
    done(
        &mut koemawm,
        &mut [&mut a, &mut b, &mut c],
        "previous-tiling-layout",
    );
    assert_eq!(layout(&koemawm), Some(TilingLayout::Bsp));
    let reply = command(&mut koemawm, "set-tiling-layout", r#","layout":"columns""#);
    assert_eq!(reply, "{\"ok\":null,\"version\":1}\n");
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!([at(&koemawm, &c), at(&koemawm, &b), at(&koemawm, &a)], IN_COLUMNS);
    command(&mut koemawm, "set-tiling-layout", r#","layout":"bsp""#);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(at(&koemawm, &c), first);

    // the states
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "toggle-monocle");
    assert_eq!(koemawm.geometry(&c), whole);
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "toggle-monocle");
    assert_eq!(at(&koemawm, &c), first);
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "toggle-floating");
    assert_eq!(koemawm.window(&c).tile(), None);
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "toggle-floating");
    assert!(koemawm.window(&c).tile().is_some());

    // the Pilhas
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "stack-all");
    assert_eq!(
        koemawm.window(&c).tile(),
        Some(whole),
        "one Pilha with the whole area"
    );
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "stack-next");
    assert!(!is_c(&koemawm), "another window of the Pilha is shown");
    done(&mut koemawm, &mut [&mut a, &mut b, &mut c], "unstack-all");
    assert_ne!(koemawm.window(&c).tile(), Some(whole));

    // on or off, whatever it was
    for (on, mode_after) in [
        (false, WindowMode::Floating),
        (false, WindowMode::Floating),
        (true, WindowMode::Tiling),
    ] {
        command(&mut koemawm, "set-tiling", &format!(r#","on":{on}"#));
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        assert_eq!(mode(&koemawm), mode_after);
    }
}

/// The commands of windows, Áreas de Trabalho and monitors.
#[test]
fn the_commands_of_windows_areas_and_monitors_do_what_their_shortcuts_do() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.place(&a, 50, 60);
    let visible = |koemawm: &Headless| {
        let workspaces = &koemawm.state.workspaces[&koemawm.output];
        (workspaces.visible, workspaces.list.len())
    };

    // the window
    done(&mut koemawm, &mut [&mut a], "maximize-window");
    assert!(koemawm.window(&a).is_maximized());
    done(&mut koemawm, &mut [&mut a], "restore-window");
    assert!(!koemawm.window(&a).is_maximized());
    assert_eq!(at(&koemawm, &a), (50, 60, 300, 200));

    // the Áreas de Trabalho
    assert_eq!(visible(&koemawm), (0, 1));
    done(&mut koemawm, &mut [&mut a], "new-workspace");
    assert_eq!(visible(&koemawm), (1, 2));
    done(&mut koemawm, &mut [&mut a], "previous-workspace");
    assert_eq!(visible(&koemawm), (0, 2));
    done(&mut koemawm, &mut [&mut a], "move-window-to-next-workspace");
    assert_eq!(visible(&koemawm), (1, 2), "the screen goes with the window");
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    done(&mut koemawm, &mut [&mut a], "send-window-to-previous-workspace");
    assert_eq!(visible(&koemawm), (1, 2), "the screen stays");
    assert_eq!(focused(&koemawm), None);
    done(&mut koemawm, &mut [&mut a], "remove-workspace");
    assert_eq!(visible(&koemawm), (0, 1));

    // the monitors
    koemawm.add_output(OUTPUT_SIZE);
    assert!(koemawm.geometry(&a).loc.x < 1280);
    done(&mut koemawm, &mut [&mut a], "window-to-right-monitor");
    assert!(koemawm.geometry(&a).loc.x >= 1280);
    done(&mut koemawm, &mut [&mut a], "window-to-left-monitor");
    assert!(koemawm.geometry(&a).loc.x < 1280);

    // minimised by its button, back by the command
    let window = koemawm.window(&a);
    koemawm.state.minimize_window(&window);
    assert_eq!(focused(&koemawm), None);
    done(&mut koemawm, &mut [&mut a], "unminimize-window");
    assert_eq!(focused(&koemawm), Some(window));

    done(&mut koemawm, &mut [&mut a], "close-window");
    koemawm.roundtrip(&mut a.client);
    assert!(a.client.events.close_requested, "the app is asked to close");
}

/// The list is closed. No command starts a program or ends the session,
/// under any spelling, and a bad argument gets an error that names its key.
#[test]
fn no_command_runs_a_program_or_quits_and_a_bad_argument_is_named() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.configure(
        "no-command",
        "[[shortcuts.custom]]\nkeys = \"Mod+Y\"\ncommand = [\"touch\", \"/nonexistent/koema\"]\n",
    );
    for name in [
        "quit",
        "Quit",
        "open-terminal",
        "open_terminal",
        "open-browser",
        "open_browser",
        "start-menu",
        "switch-layout",
        "custom",
        "touch",
        "Mod+Y",
        "0",
        "",
    ] {
        let reply = command(&mut koemawm, name, "");
        assert_eq!(
            reply,
            format!("{{\"error\":\"unknown command \\\"{name}\\\"\",\"version\":1}}\n")
        );
    }
    assert!(!koemawm.state.quit_requested);
    // the action's name as the file writes it is not the command's
    assert!(command(&mut koemawm, "focus_left", "").contains("unknown command"));

    // every command there is runs on a scene without a panic, whatever it finds to act on
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a]);
    for name in koemawm::query::commands() {
        let reply = command(&mut koemawm, &name, "");
        assert!(!reply.contains("unknown command"), "{name}: {reply}");
        settle(&mut koemawm, &mut [&mut a]);
    }
    assert!(!koemawm.state.quit_requested);

    for (name, arguments, error) in [
        (
            "set-tiling",
            "",
            r#"set-tiling: \"on\" is missing, or is not true or false"#,
        ),
        (
            "set-tiling",
            r#","on":"yes""#,
            r#"set-tiling: \"on\" is missing, or is not true or false"#,
        ),
        (
            "set-tiling",
            r#","on":1"#,
            r#"set-tiling: \"on\" is missing, or is not true or false"#,
        ),
        (
            "set-tiling-layout",
            "",
            r#"set-tiling-layout: \"layout\" is missing, or is not a string"#,
        ),
        (
            "set-tiling-layout",
            r#","layout":3"#,
            r#"set-tiling-layout: \"layout\" is missing, or is not a string"#,
        ),
        (
            "set-tiling-layout",
            r#","layout":"spiral""#,
            r#"unknown layout \"spiral\": bsp, columns, rows, vertical_stack, horizontal_stack, ultrawide_vertical_stack, grid"#,
        ),
    ] {
        let reply = command(&mut koemawm, name, arguments);
        assert_eq!(
            reply,
            format!("{{\"error\":\"{error}\",\"version\":1}}\n"),
            "{name} {arguments}"
        );
    }
}

/// A command that changes nothing draws nothing and tells no app anything:
/// a refused argument, and the state or the layout the Área de Trabalho already has.
#[test]
fn a_command_that_changes_nothing_asks_for_no_redraw_and_no_app_hears_of_it() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let places = [at(&koemawm, &a), at(&koemawm, &b), at(&koemawm, &c)];
    koemawm.state.redraw_queued = false;
    let told = heard([&a, &b, &c]);
    for (name, arguments) in [
        ("set-tiling", r#","on":true"#),
        ("set-tiling-layout", r#","layout":"bsp""#),
        ("set-tiling", r#","on":"yes""#),
        ("set-tiling-layout", r#","layout":"spiral""#),
        ("quit", ""),
        // A window that is none (not a small number: window numbers are counted
        // across the tests of this binary, so 1 is a real window when this test runs first)
        ("close-window", r#","window":999999"#),
        ("toggle-floating", r#","window":999999"#),
        ("focus-window", ""),
    ] {
        command(&mut koemawm, name, arguments);
        assert!(!koemawm.state.redraw_queued, "{name} {arguments}");
        for app in [&mut a, &mut b, &mut c] {
            koemawm.roundtrip(&mut app.client);
        }
        assert_eq!(heard([&a, &b, &c]), told, "{name} {arguments}");
        koemawm.state.redraw_queued = false;
    }
    assert_eq!([at(&koemawm, &a), at(&koemawm, &b), at(&koemawm, &c)], places);
}

/// A layout of the folder is set by its name, and is among the names an
/// unknown one is answered with; in Flutuante the Área keeps the layout for when Tiling is on.
#[test]
fn a_layout_of_the_folder_is_set_by_name_and_a_floating_area_keeps_the_one_it_is_given() {
    let mut koemawm = new();
    with_layouts(&mut koemawm, "command-layouts", "", &[("leitura.toml", LEITURA)]);
    assert_eq!(mode(&koemawm), WindowMode::Floating);
    command(&mut koemawm, "set-tiling-layout", r#","layout":"leitura""#);
    assert_eq!(layout_name(&koemawm).as_deref(), Some("leitura"));
    assert_eq!(mode(&koemawm), WindowMode::Floating, "it turns nothing on");
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(
        layout_name(&koemawm).as_deref(),
        Some("leitura"),
        "kept, and not the file's default"
    );
    let reply = command(&mut koemawm, "set-tiling-layout", r#","layout":"spiral""#);
    assert!(reply.contains("grid, leitura"), "{reply}");
}

#[test]
fn a_tiled_window_is_told_it_is_held_on_four_sides_within_its_rectangle_and_not_maximised() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);

    koemawm.chord(&TOGGLE_TILING);
    koemawm.roundtrip(&mut a.client);

    let states = &a.client.events.toplevel_states;
    for side in [
        Told::TiledLeft,
        Told::TiledRight,
        Told::TiledTop,
        Told::TiledBottom,
    ] {
        assert!(states.contains(&(side as u32)), "{side:?} in {states:?}");
    }
    assert!(!states.contains(&(Told::Maximized as u32)));
    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&(1280, 720)));
    assert_eq!(a.client.events.toplevel_bounds, Some((1280, 720)));

    koemawm.chord(&TOGGLE_TILING);
    koemawm.roundtrip(&mut a.client);

    let states = &a.client.events.toplevel_states;
    assert!(!states.contains(&(Told::TiledLeft as u32)), "{states:?}");
    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&(300, 200)));
}

#[test]
fn a_new_window_enters_after_the_focused_one_and_a_closed_one_leaves_its_room_to_the_others() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    // b is the main one and has the focus
    assert_eq!(koemawm.geometry(&b), LEFT());

    // it draws the size its first configure asks for
    let mut c = koemawm.open_app(640, 360);
    assert_eq!(c.client.events.toplevel_sizes.last(), Some(&(640, 360)));
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(
        koemawm.geometry(&c),
        TOP_RIGHT(),
        "right after b, which had the focus"
    );
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());

    c.toplevel.destroy();
    c.surface.destroy();
    koemawm.roundtrip(&mut c.client);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());
}

#[test]
fn a_minimised_window_leaves_its_room_and_comes_back_to_its_place_in_the_layout() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    let mut c = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    let b_window = koemawm.window(&b);

    koemawm.state.minimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut a, &mut c]);

    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());

    koemawm.state.unminimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT(), "second again");
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
}

#[test]
fn each_area_keeps_its_own_mode_and_its_arrangement() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    koemawm.chord(&NEW_WORKSPACE);
    assert_eq!(mode(&koemawm), WindowMode::Floating, "the new one floats");
    let mut c = koemawm.open_app(300, 200);
    koemawm.roundtrip(&mut c.client);
    assert_eq!(koemawm.geometry(&c).size, (300, 200).into());
    assert_eq!(koemawm.window(&c).tile(), None);

    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(mode(&koemawm), WindowMode::Tiling);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());

    koemawm.chord(&NEXT_WORKSPACE);
    assert_eq!(koemawm.geometry(&c).size, (300, 200).into());
}

#[test]
fn the_layout_fills_the_room_the_bar_leaves_and_follows_it() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    let mut shell = koemawm.connect_shell();
    let _bar = open_bar(&mut koemawm, &mut shell);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    let area = koemawm.usable_area();
    assert!(area.size.h < 720, "the bar takes room: {area:?}");
    let half = Rectangle::new(area.loc, (640, area.size.h).into());
    assert_eq!(koemawm.geometry(&b), half);
    assert_eq!(koemawm.geometry(&a).loc, (640, area.loc.y).into());
    assert_eq!(koemawm.geometry(&a).size, half.size);
}

#[test]
fn a_tiled_window_keeps_its_title_bar_inside_its_rectangle_and_has_no_strip_nor_shadow() {
    let mut koemawm = new();
    let mut a = koemawm.open_decorated_app(300, 200, None);
    let floating_bbox = koemawm.window(&a).bbox();
    assert!(
        floating_bbox.size.w > 300,
        "a shadow around it: {floating_bbox:?}"
    );

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a]);

    assert_eq!(
        a.client.events.toplevel_sizes.last(),
        Some(&(1280, 720 - TITLE_BAR_HEIGHT))
    );
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 1280, 720));
    let window = koemawm.window(&a);
    assert_eq!(
        window.bbox().size,
        window.geometry().size,
        "nothing drawn around it"
    );
}

#[test]
fn a_maximised_window_of_the_layout_goes_back_to_its_rectangle_not_to_where_it_floated() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.place(&b, 50, 60);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    // b has the focus
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    assert_eq!(
        koemawm.geometry(&a),
        rect(0, 0, 1280, 720),
        "alone in the layout meanwhile"
    );

    koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());

    // and its floating place was kept all along
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b), rect(50, 60, 300, 200));
}

#[test]
fn a_still_screen_in_tiling_asks_for_no_redraw() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.state.redraw_queued = false;
    let heard = a.client.events.xdg_configures.len();

    // what runs on every commit of a bar
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);
    koemawm.sync(&mut [&mut a, &mut b]);

    assert_eq!(
        a.client.events.xdg_configures.len(),
        heard,
        "nothing new asked of the app"
    );
}

#[test]
fn a_window_minimised_when_tiling_is_turned_off_comes_back_where_it_floated() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.place(&a, 50, 60);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let a_window = koemawm.window(&a);
    koemawm.state.minimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut b]);

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.state.unminimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(koemawm.geometry(&a), rect(50, 60, 300, 200));
    assert!(!a_window.is_tiled());
}

/// Two floating windows at known places, a 300x200 at (50, 60) and b 400x250 at (500, 300), b
/// in front with the focus; Tiling just turned on and no app has answered yet.
fn two_turned_to_tiling(koemawm: &mut Headless) -> (App, App) {
    let a = koemawm.open_app(300, 200);
    koemawm.place(&a, 50, 60);
    let b = koemawm.open_app(400, 250);
    koemawm.place(&b, 500, 300);
    koemawm.chord(&TOGGLE_TILING);
    (a, b)
}

const A_FLOATING: (i32, i32, i32, i32) = (50, 60, 300, 200);
const B_FLOATING: (i32, i32, i32, i32) = (500, 300, 400, 250);
/// b at its floating size, centred in [`LEFT`].
const B_CENTRED_LEFT: (i32, i32, i32, i32) = (120, 235, 400, 250);

fn at(koemawm: &Headless, app: &App) -> (i32, i32, i32, i32) {
    let geometry = koemawm.geometry(app);
    (geometry.loc.x, geometry.loc.y, geometry.size.w, geometry.size.h)
}

/// A layout change shows once every window it resized drew its new size;
/// until then each stays where it was, at the size it had.
#[test]
fn a_layout_change_shows_once_every_window_drew_its_new_size() {
    let mut koemawm = new();
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);

    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(at(&koemawm, &a), A_FLOATING, "a drew its new size, b not yet");
    assert_eq!(at(&koemawm, &b), B_FLOATING);

    settle(&mut koemawm, &mut [&mut b]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());
}

/// An app that never answers holds the change 300 ms on the animations'
/// clock; then its window goes to its place at the size it last drew, centred in it.
#[test]
fn a_window_that_never_answers_holds_the_change_300_ms_at_most() {
    let start = Duration::from_secs(10);
    let mut koemawm = new();
    koemawm.state.clock = Clock::Fixed(start);
    let (mut a, b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a]);

    koemawm.state.clock = Clock::Fixed(start + Duration::from_millis(299));
    koemawm.dispatch();
    assert_eq!(at(&koemawm, &a), A_FLOATING, "still waiting for b");
    assert_eq!(at(&koemawm, &b), B_FLOATING);

    koemawm.state.clock = Clock::Fixed(start + Duration::from_millis(300));
    koemawm.dispatch();
    assert_eq!(koemawm.geometry(&a), RIGHT());
    assert_eq!(at(&koemawm, &b), B_CENTRED_LEFT);
}

/// A second change before the first shows starts from what is on screen,
/// and only the last arrangement shows, with what each window drew last.
#[test]
fn a_second_change_during_the_wait_starts_from_the_screen_and_the_last_one_shows() {
    let mut koemawm = new();
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    // a draws the half it was asked first
    settle(&mut koemawm, &mut [&mut a]);

    let mut c = koemawm.open_app(640, 360);
    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(at(&koemawm, &a), A_FLOATING, "b has not answered either change");
    assert_eq!(at(&koemawm, &b), B_FLOATING);
    assert!(
        koemawm.geometry(&c).is_empty(),
        "the new window's first drawing waits too"
    );

    settle(&mut koemawm, &mut [&mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&c), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
}

/// A window that closes during the wait, after drawing its new size or
/// before, holds it no longer.
#[test]
fn a_window_closing_during_the_wait_does_not_hold_it() {
    for answered in [false, true] {
        let mut koemawm = new();
        let mut a = koemawm.open_app(300, 200);
        let mut b = koemawm.open_app(300, 200);
        let mut c = koemawm.open_app(300, 200);
        koemawm.chord(&TOGGLE_TILING);
        if answered {
            settle(&mut koemawm, &mut [&mut c]);
        }

        c.toplevel.destroy();
        c.surface.destroy();
        koemawm.roundtrip(&mut c.client);
        settle(&mut koemawm, &mut [&mut a, &mut b]);

        assert_eq!(koemawm.geometry(&b), LEFT(), "answered: {answered}");
        assert_eq!(koemawm.geometry(&a), RIGHT());
    }
}

/// In the real loop, with no app talking, a timer wakes koemaWM at the
/// deadline, and what was held is drawn.
#[test]
fn the_loop_wakes_at_the_deadline_with_no_app_talking() {
    let mut event_loop = EventLoop::<koemawm::State>::try_new().unwrap();
    let mut koemawm = new();
    koemawm.state.loop_handle = Some(event_loop.handle());
    let (mut a, b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a]);
    koemawm.state.redraw_queued = false;

    let waiting = Instant::now();
    event_loop
        .dispatch(Some(Duration::from_secs(2)), &mut koemawm.state)
        .unwrap();
    koemawm.state.after_dispatch();
    assert!(waiting.elapsed() < Duration::from_secs(1), "woken by the timer");

    assert_eq!(koemawm.geometry(&a), RIGHT());
    assert_eq!(at(&koemawm, &b), B_CENTRED_LEFT);
    assert!(koemawm.state.redraw_queued);
}

/// During a wait, a window drawing again, one that already drew
/// its new size or one yet to answer, is not put in its rectangle of the new arrangement.
#[test]
fn during_a_wait_a_window_drawing_again_stays_in_the_old_arrangement() {
    let mut koemawm = new();
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a]);

    draw_unasked(&mut koemawm, &mut a, 640, 720);
    draw_unasked(&mut koemawm, &mut b, 400, 250);
    assert_eq!(at(&koemawm, &a), A_FLOATING, "b has not answered");
    assert_eq!(at(&koemawm, &b), B_FLOATING, "not centred in its rectangle yet");

    koemawm.redraw_at_configured_size(&mut b);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());
}

/// A window moved by a layout change at the size it had is asked
/// nothing, and drawing again during the wait does not put it in its new place before the
/// others.
#[test]
fn during_a_wait_a_window_moved_at_its_size_stays_in_the_old_arrangement() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    // the first column one window, the second two
    shown(&mut koemawm).layout = Some(TilingLayout::Grid);
    koemawm.state.fit_maximized_windows();
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    koemawm.click(960.0, 540.0);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let heard = b.client.events.xdg_configures.len();

    // d enters after a: two columns of two, c to the top left, b below it and a to the top
    // right, b and a at the size they had
    let d = koemawm.open_app(640, 360);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert_eq!(b.client.events.xdg_configures.len(), heard, "nothing asked of b");
    assert_eq!(
        a.client.events.toplevel_sizes.last(),
        Some(&(640, 360)),
        "a, losing the focus to d, is asked no new size"
    );
    draw_unasked(&mut koemawm, &mut b, 640, 360);
    koemawm.redraw_at_configured_size(&mut a);
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT(), "c has not answered");
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());

    settle(&mut koemawm, &mut [&mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 640, 360));
    assert_eq!(koemawm.geometry(&b), rect(0, 360, 640, 360));
    assert_eq!(koemawm.geometry(&a), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&d), BOTTOM_RIGHT());
}

/// A window dragged by its title bar stays under the pointer while
/// a layout change waits and once it shows, and dropped away from any window goes to its
/// rectangle of the new arrangement.
#[test]
fn a_window_dragged_during_a_wait_stays_under_the_pointer_and_drops_into_the_new_place() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    koemawm.motion(110.0, 26.0);
    koemawm.press(koemawm::BTN_LEFT);
    koemawm.motion(900.0, 400.0);
    let dragged = (10 + 790, 10 + 374);
    assert_eq!(at(&koemawm, &b), (dragged.0, dragged.1, 624, 700));

    // no gap: both get wider
    shown(&mut koemawm).gap = Some(0);
    koemawm.state.fit_maximized_windows();
    settle(&mut koemawm, &mut [&mut b]);
    assert_eq!(
        at(&koemawm, &b),
        (dragged.0, dragged.1, 624, 700),
        "a has not answered"
    );
    assert_eq!(at(&koemawm, &a), SECOND_OF_TWO);

    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(
        at(&koemawm, &b),
        (dragged.0, dragged.1, 628, 700),
        "still under the pointer"
    );
    assert_eq!(at(&koemawm, &a), (642, 10, 628, 700));

    koemawm.motion(5.0, 700.0);
    koemawm.release(koemawm::BTN_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &b), (10, 10, 628, 700));
    assert_eq!(at(&koemawm, &a), (642, 10, 628, 700));
}

const KEY_SPACE: Keycode = Keycode::new(57 + 8);
const NEXT_LAYOUT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_SPACE];
const PREVIOUS_LAYOUT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_SPACE];

fn layout(koemawm: &Headless) -> Option<TilingLayout> {
    let workspaces = &koemawm.state.workspaces[&koemawm.output];
    workspaces.list[workspaces.visible].layout.clone()
}

/// Three windows opened a, b, c, in Tiling: c is the main one and has the focus.
fn three_in_tiling(koemawm: &mut Headless) -> (App, App, App) {
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    let mut c = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(koemawm, &mut [&mut a, &mut b, &mut c]);
    (a, b, c)
}

/// Where the three of [`three_in_tiling`] are in columns, c first.
const IN_COLUMNS: [(i32, i32, i32, i32); 3] = [(0, 0, 426, 720), (426, 0, 426, 720), (852, 0, 428, 720)];

/// The next layout's shortcut goes through the seven in Komorebi's order
/// and round to the first; with Shift, the other way, skipping none.
#[test]
fn the_layout_shortcuts_go_through_the_seven_layouts_both_ways() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Bsp));

    koemawm.chord(&NEXT_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns));
    assert_eq!([at(&koemawm, &c), at(&koemawm, &b), at(&koemawm, &a)], IN_COLUMNS);

    let mut forward = vec![TilingLayout::Columns];
    for _ in 0..7 {
        koemawm.chord(&NEXT_LAYOUT);
        forward.push(layout(&koemawm).unwrap());
    }
    let order: Vec<_> = TilingLayout::VALUES.iter().map(|(l, _)| l.clone()).collect();
    assert_eq!(forward[..6], order[1..]);
    assert_eq!(forward[6..], order[..2], "round to the first");

    let mut backward = vec![layout(&koemawm).unwrap()];
    for _ in 0..7 {
        koemawm.chord(&PREVIOUS_LAYOUT);
        backward.push(layout(&koemawm).unwrap());
    }
    backward.reverse();
    assert_eq!(backward, forward[..8]);

    koemawm.chord(&PREVIOUS_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Bsp));
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
}

/// Each Área de Trabalho keeps its layout when another shows and while
/// Tiling is off in it; a floating one's shortcuts change nothing.
#[test]
fn each_area_keeps_its_layout_across_areas_and_turning_tiling_off_and_on() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&NEXT_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&NEXT_LAYOUT);
    assert_eq!(layout(&koemawm), None, "a floating one has none yet");
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Bsp));

    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns));
    assert_eq!([at(&koemawm, &c), at(&koemawm, &b), at(&koemawm, &a)], IN_COLUMNS);

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&NEXT_LAYOUT);
    assert_eq!(
        layout(&koemawm),
        Some(TilingLayout::Columns),
        "nothing while it floats"
    );
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns));
    assert_eq!(at(&koemawm, &a), IN_COLUMNS[2]);
}

/// `[tiling] default_layout` is the layout of an Área where Tiling is
/// turned on for the first time; a wrong value is an error and keeps the one in force, and a
/// change of the file leaves the layout of the Áreas that have one.
#[test]
fn the_default_layout_of_the_file_is_for_an_area_that_has_none_yet() {
    let mut koemawm = new();
    koemawm.configure(
        "tiling-default",
        "[tiling]\ndefault_layout = \"columns\"\ngap = 0\nmargin = 0\nborder_width = 0\n",
    );
    assert_eq!(koemawm.state.config_errors, vec![]);
    let (a, b, c) = three_in_tiling(&mut koemawm);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns));
    assert_eq!([at(&koemawm, &c), at(&koemawm, &b), at(&koemawm, &a)], IN_COLUMNS);

    koemawm.configure(
        "tiling-default",
        "[tiling]\ndefault_layout = \"diagonal\"\ngap = 0\nmargin = 0\nborder_width = 0\n",
    );
    assert_eq!(koemawm.state.config_errors.len(), 1);
    assert!(
        koemawm.state.config_errors[0].reason.contains("default_layout"),
        "{:?}",
        koemawm.state.config_errors
    );
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns), "the one in force");

    koemawm.configure(
        "tiling-default",
        "[tiling]\ndefault_layout = \"grid\"\ngap = 0\nmargin = 0\nborder_width = 0\n",
    );
    koemawm.chord(&PREVIOUS_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns), "it had one");
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Grid));
}

const KEY_H: Keycode = Keycode::new(35 + 8);
const KEY_J: Keycode = Keycode::new(36 + 8);
const KEY_K: Keycode = Keycode::new(37 + 8);
const KEY_L: Keycode = Keycode::new(38 + 8);
const FOCUS_LEFT: [Keycode; 2] = [KEY_LEFTALT, KEY_H];
const FOCUS_DOWN: [Keycode; 2] = [KEY_LEFTALT, KEY_J];
const FOCUS_UP: [Keycode; 2] = [KEY_LEFTALT, KEY_K];
const FOCUS_RIGHT: [Keycode; 2] = [KEY_LEFTALT, KEY_L];
const MOVE_LEFT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_H];
const MOVE_RIGHT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_L];

fn focused(koemawm: &Headless) -> Option<WindowElement> {
    koemawm.state.focused_window()
}

/// The focus goes to the neighbour in the layout's rules, which comes to
/// the front; with none in that direction nothing changes.
#[test]
fn the_focus_goes_to_the_neighbour_in_the_layout_and_brings_it_to_the_front() {
    let mut koemawm = new();
    // c on the left, b top right, a bottom right
    let (a, b, c) = three_in_tiling(&mut koemawm);
    let [a, b, c] = [&a, &b, &c].map(|app| koemawm.window(app));
    assert_eq!(focused(&koemawm), Some(c.clone()));

    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(b.clone()));
    assert_eq!(koemawm.stacking().last(), Some(&b), "in front");
    koemawm.chord(&FOCUS_DOWN);
    assert_eq!(focused(&koemawm), Some(a.clone()));
    assert_eq!(koemawm.stacking().last(), Some(&a));
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&FOCUS_DOWN);
    assert_eq!(focused(&koemawm), Some(a.clone()), "no neighbour there");
    koemawm.chord(&FOCUS_UP);
    assert_eq!(focused(&koemawm), Some(b.clone()));
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), Some(c.clone()));
    koemawm.chord(&FOCUS_LEFT);
    koemawm.chord(&FOCUS_UP);
    assert_eq!(focused(&koemawm), Some(c));
}

/// A window of the layout closed or minimised with
/// the focus gives it to the window that takes its place in the list, or to the one before it
/// when it was the last, not to the one right behind it; one without the focus leaves it be.
#[test]
fn the_focus_goes_to_the_window_taking_the_place_of_the_one_closed_or_minimised() {
    let mut koemawm = new();
    // the list is c, b, a; b gets the focus, c right behind it
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let [a_window, b_window] = [&a, &b].map(|app| koemawm.window(app));
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(b_window.clone()));

    koemawm.state.minimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut a, &mut c]);
    assert_eq!(focused(&koemawm), Some(a_window.clone()), "a, second now");

    // a, the last, gets the focus with c right behind it
    koemawm.state.unminimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&FOCUS_LEFT);
    koemawm.click(900.0, 600.0);
    assert_eq!(focused(&koemawm), Some(a_window));
    a.toplevel.destroy();
    a.surface.destroy();
    koemawm.roundtrip(&mut a.client);
    assert_eq!(focused(&koemawm), Some(b_window.clone()), "b, before it");

    c.toplevel.destroy();
    c.surface.destroy();
    koemawm.roundtrip(&mut c.client);
    assert_eq!(focused(&koemawm), Some(b_window), "it stays");
}

/// Moving swaps the focused window with its neighbour in the list, the
/// focus going with it, and the layout is made again; a minimised window between the two keeps
/// its place in the list.
#[test]
fn moving_swaps_the_focused_window_with_its_neighbour_and_the_focus_goes_with_it() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let c_window = koemawm.window(&c);

    koemawm.chord(&MOVE_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&c), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    assert_eq!(focused(&koemawm), Some(c_window.clone()));

    koemawm.chord(&MOVE_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());

    // the list is c, b, a: with b minimised, a is c's neighbour on the right
    let b_window = koemawm.window(&b);
    koemawm.state.minimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut a, &mut c]);
    koemawm.chord(&MOVE_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut c]);
    assert_eq!(koemawm.geometry(&a), LEFT());
    assert_eq!(koemawm.geometry(&c), RIGHT());
    assert_eq!(focused(&koemawm), Some(c_window));

    koemawm.state.unminimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&a), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT(), "still second");
    assert_eq!(koemawm.geometry(&c), BOTTOM_RIGHT());
}

/// In a floating Área de Trabalho the focus and move shortcuts do nothing.
#[test]
fn in_a_floating_area_the_focus_and_move_shortcuts_do_nothing() {
    let mut koemawm = new();
    let a = koemawm.open_app(300, 200);
    koemawm.place(&a, 700, 100);
    let b = koemawm.open_app(300, 200);
    koemawm.place(&b, 50, 100);
    let before = (koemawm.geometry(&a), koemawm.geometry(&b), focused(&koemawm));

    for keys in [&FOCUS_LEFT[..], &FOCUS_RIGHT, &MOVE_LEFT, &MOVE_RIGHT] {
        koemawm.chord(keys);
    }
    assert_eq!(
        (koemawm.geometry(&a), koemawm.geometry(&b), focused(&koemawm)),
        before
    );
}

/// A window of `parent`'s app whose parent it is, mapped at width x height, as a dialog.
fn open_child(koemawm: &mut Headless, parent: &mut App, width: i32, height: i32) {
    let c = &parent.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_parent(Some(&parent.toplevel));
    surface.commit();
    koemawm.roundtrip(&mut parent.client);
    xdg_surface.ack_configure(*parent.client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&parent.client.shm_buffer(&parent.shm, width, height)), 0, 0);
    surface.commit();
    koemawm.roundtrip(&mut parent.client);
}

/// A window floating in an Área de Trabalho in Tiling is no one's
/// neighbour, and with the focus its shortcuts do nothing.
#[test]
fn a_floating_window_in_a_tiling_area_is_no_neighbour_and_its_shortcuts_do_nothing() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    open_child(&mut koemawm, &mut a, 200, 100);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let [a_window, b_window] = [&a, &b].map(|app| koemawm.window(app));
    let (main, second) = match koemawm.geometry(&a) == LEFT() {
        true => (a_window, b_window),
        false => (b_window, a_window),
    };
    let dialog = focused(&koemawm).unwrap();
    assert!(dialog != main && dialog != second, "the dialog has the focus");
    let places = (koemawm.geometry(&a), koemawm.geometry(&b));

    for keys in [&FOCUS_LEFT[..], &FOCUS_RIGHT, &MOVE_LEFT, &MOVE_RIGHT] {
        koemawm.chord(keys);
    }
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(focused(&koemawm), Some(dialog));
    assert_eq!((koemawm.geometry(&a), koemawm.geometry(&b)), places);

    koemawm.click(5.0, 715.0);
    assert_eq!(focused(&koemawm), Some(main));
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(second.clone()));
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&FOCUS_DOWN);
    assert_eq!(focused(&koemawm), Some(second), "only two in the layout");
}

const KEY_MINUS: Keycode = Keycode::new(12 + 8);
const KEY_EQUAL: Keycode = Keycode::new(13 + 8);
const GROW_HORIZONTALLY: [Keycode; 2] = [KEY_LEFTALT, KEY_EQUAL];
const SHRINK_HORIZONTALLY: [Keycode; 2] = [KEY_LEFTALT, KEY_MINUS];
const GROW_VERTICALLY: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_EQUAL];
const SHRINK_VERTICALLY: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_MINUS];

/// The resize shortcuts move the edges of the focused window that have a
/// neighbour half a step each, and the size stays with the place in the list when two windows
/// swap.
#[test]
fn the_resize_shortcuts_move_the_edges_with_a_neighbour_and_the_size_stays_with_the_place() {
    let mut koemawm = new();
    // c on the left, b top right, a bottom right; c has the focus
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);

    koemawm.chord(&GROW_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 665, 720));
    assert_eq!(koemawm.geometry(&b), rect(665, 0, 615, 360));
    koemawm.chord(&GROW_VERTICALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        koemawm.geometry(&c),
        rect(0, 0, 665, 720),
        "no neighbour above nor below"
    );

    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&SHRINK_VERTICALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), rect(665, 0, 615, 335));
    assert_eq!(koemawm.geometry(&a), rect(665, 335, 615, 385));

    // b goes first, to c's place, and takes its size; c takes b's
    koemawm.chord(&MOVE_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 665, 720));
    assert_eq!(koemawm.geometry(&c), rect(665, 0, 615, 335));

    koemawm.chord(&SHRINK_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
}

/// The rectangles of a, b and c.
fn places(koemawm: &Headless, apps: [&App; 3]) -> [Rectangle<i32, Logical>; 3] {
    apps.map(|app| koemawm.geometry(app))
}

/// Going through the grid, which takes no resize, and back keeps the
/// resizes, and the Área de Trabalho keeps them when another shows and while it floats.
#[test]
fn the_resizes_outlive_the_grid_another_area_and_turning_tiling_off_and_on() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&GROW_HORIZONTALLY);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&GROW_VERTICALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let resized = places(&koemawm, [&a, &b, &c]);
    assert_eq!(resized[1], rect(665, 0, 615, 385));

    for _ in 0..7 {
        koemawm.chord(&NEXT_LAYOUT);
    }
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Bsp));
    assert_eq!(
        places(&koemawm, [&a, &b, &c]),
        resized,
        "through the grid and back"
    );

    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(places(&koemawm, [&a, &b, &c]), resized, "another Área and back");

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    // the list is made again from the front window, b now, but the places keep their sizes
    let mut again = places(&koemawm, [&a, &b, &c]);
    let mut resized = resized;
    again.sort_by_key(|r| (r.loc.x, r.loc.y));
    resized.sort_by_key(|r| (r.loc.x, r.loc.y));
    assert_eq!(again, resized, "Tiling off and on");
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 665, 720));
}

/// Each layout of an Área de Trabalho has its own
/// resizes: one made in Columns does not show in BSP, and is there again back in Columns.
#[test]
fn each_layout_keeps_its_own_resizes() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let bsp = places(&koemawm, [&a, &b, &c]);

    koemawm.chord(&NEXT_LAYOUT);
    koemawm.chord(&GROW_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 451, 720));
    let columns = places(&koemawm, [&a, &b, &c]);

    koemawm.chord(&PREVIOUS_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(places(&koemawm, [&a, &b, &c]), bsp, "BSP untouched");

    koemawm.chord(&NEXT_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(places(&koemawm, [&a, &b, &c]), columns, "Columns keeps its own");
}

/// With a resize in a layout other than BSP, a still screen asks for no
/// redraw and nothing of the apps.
#[test]
fn a_still_screen_after_a_resize_in_columns_asks_for_no_redraw() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&NEXT_LAYOUT);
    koemawm.chord(&GROW_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 451, 720));
    koemawm.state.redraw_queued = false;
    let heard = [&a, &b, &c].map(|app| app.client.events.xdg_configures.len());

    // what runs on every commit of a bar
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        [&a, &b, &c].map(|app| app.client.events.xdg_configures.len()),
        heard
    );
}

const KEY_F: Keycode = Keycode::new(33 + 8);
const TOGGLE_FLOATING: [Keycode; 2] = [KEY_LEFTALT, KEY_F];
const WHOLE: (i32, i32, i32, i32) = (0, 0, 1280, 720);

/// a and b in Tiling, settled: b, in front, is the main one and has the focus.
fn two_settled_in_tiling(koemawm: &mut Headless) -> (App, App) {
    let (mut a, mut b) = two_turned_to_tiling(koemawm);
    settle(koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    (a, b)
}

/// In an Área de Trabalho in Tiling, a window with a parent opens
/// floating centred over its parent, in front of the layout, which is
/// not touched; put in the layout and out again, it floats back there.
#[test]
fn a_window_with_a_parent_opens_floating_in_front_of_the_layout() {
    let mut koemawm = new();
    let (mut a, b) = two_settled_in_tiling(&mut koemawm);
    let heard = b.client.events.xdg_configures.len();

    open_child(&mut koemawm, &mut a, 200, 100);

    let child = focused(&koemawm).unwrap();
    assert_eq!(
        a.client.events.toplevel_sizes.last(),
        Some(&(0, 0)),
        "its app picks its size"
    );
    assert!(!child.is_tiled());
    assert_eq!(koemawm.stacking().last(), Some(&child));
    // a, its parent, is on the right
    let centred = rect(640 + 320 - 100, 360 - 50, 200, 100);
    assert_eq!(koemawm.state.space.element_geometry(&child), Some(centred));
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));
    assert_eq!(b.client.events.xdg_configures.len(), heard, "b is told nothing");

    koemawm.chord(&TOGGLE_FLOATING);
    koemawm.roundtrip(&mut a.client);
    assert!(child.is_tiled());
    koemawm.chord(&TOGGLE_FLOATING);
    koemawm.roundtrip(&mut a.client);
    assert_eq!(koemawm.state.space.element_geometry(&child), Some(centred));
}

/// Found by hand with Firefox (2026-12-02): in a layout only the
/// user maximises a window. An app's own request does nothing, as it opens or later, and a
/// window maximised when Tiling turns on goes to its piece.
#[test]
fn an_apps_own_request_to_be_maximised_does_nothing_in_a_layout() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);

    a.toplevel.set_maximized();
    koemawm.roundtrip(&mut a.client);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(!koemawm.window(&a).is_maximized());
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));

    let mut c = koemawm.open_app_with(300, 200, |_, toplevel| toplevel.set_maximized());
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let window = koemawm.window(&c);
    assert!(window.is_tiled() && !window.is_maximized());
    assert_eq!(koemawm.geometry(&b), LEFT(), "the layout is whole");
}

#[test]
fn a_maximised_window_goes_to_its_piece_when_tiling_turns_on() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.place(&b, 50, 60);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    // a, floating, was asked no size
    settle(&mut koemawm, &mut [&mut b]);
    koemawm.roundtrip(&mut a.client);
    assert!(koemawm.window(&b).is_maximized());

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(!koemawm.window(&b).is_maximized());
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));

    // back in Floating, it floats where it did before it was maximised
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b), rect(50, 60, 300, 200));
}

/// Found by hand, 2026-12-02 (Kate's file dialog over Kate in half the screen): a window
/// bigger than its parent's piece is moved back inside the usable area.
#[test]
fn a_window_centred_over_a_small_parent_stays_on_the_monitor() {
    let mut koemawm = new();
    let (mut a, _b) = two_settled_in_tiling(&mut koemawm);

    open_child(&mut koemawm, &mut a, 900, 500);

    let child = focused(&koemawm).unwrap();
    // over a, on the right half, it would end at 1410
    assert_eq!(
        koemawm.state.space.element_geometry(&child),
        Some(rect(1280 - 900, 360 - 250, 900, 500))
    );
}

/// As a window with a parent, one whose smallest and largest sizes are
/// the same, but centred in the usable area.
#[test]
fn a_window_of_fixed_size_opens_floating_in_front_of_the_layout() {
    let mut koemawm = new();
    let (a, b) = two_settled_in_tiling(&mut koemawm);
    let heard = b.client.events.xdg_configures.len();

    let fixed = koemawm.open_app_with(300, 200, |_, toplevel| {
        toplevel.set_min_size(300, 200);
        toplevel.set_max_size(300, 200);
    });

    let window = koemawm.window(&fixed);
    assert_eq!(fixed.client.events.toplevel_sizes.last(), Some(&(0, 0)));
    assert!(!window.is_tiled());
    assert_eq!(koemawm.stacking().last(), Some(&window));
    assert_eq!(koemawm.geometry(&fixed), rect(640 - 150, 360 - 100, 300, 200));
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));
    assert_eq!(b.client.events.xdg_configures.len(), heard, "b is told nothing");

    // a smallest size alone does not make it float
    let grows = koemawm.open_app_with(300, 200, |_, toplevel| toplevel.set_min_size(300, 200));
    assert!(koemawm.window(&grows).is_tiled());
    assert_eq!(grows.client.events.toplevel_sizes.last(), Some(&(640, 360)));
}

/// The shortcut takes the focused window out of the layout, back where
/// and how big it floated, and the others take its room; again, it goes back in right after
/// the layout's window in front, the one focused last.
#[test]
fn the_floating_shortcut_takes_a_window_out_of_the_layout_and_back_in() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);

    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(at(&koemawm, &b), B_FLOATING);
    assert_eq!(at(&koemawm, &a), WHOLE);
    assert!(!koemawm.window(&b).is_tiled());
    let states = &b.client.events.toplevel_states;
    assert!(!states.contains(&(Told::TiledLeft as u32)), "{states:?}");
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(koemawm.geometry(&a), LEFT());
    assert_eq!(koemawm.geometry(&b), RIGHT(), "after a");
    assert!(koemawm.window(&b).is_tiled());
}

/// A window floating in an Área de Trabalho in Tiling moves and resizes
/// with the mouse as in one in Floating.
#[test]
fn a_floating_window_in_a_tiling_area_moves_and_resizes_with_the_mouse() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    koemawm.modifier_drag(koemawm::BTN_LEFT, (600.0, 400.0), (650.0, 420.0));
    assert_eq!(at(&koemawm, &b), (550, 320, 400, 250));

    koemawm.modifier_drag(koemawm::BTN_RIGHT, (900.0, 520.0), (940.0, 550.0));
    settle(&mut koemawm, &mut [&mut b]);
    assert_eq!(at(&koemawm, &b), (550, 320, 440, 280));
    assert_eq!(at(&koemawm, &a), WHOLE, "the layout is not touched");
}

/// Turning Tiling off and on again keeps out of the layout the window the
/// shortcut took out.
#[test]
fn a_window_floated_by_the_shortcut_stays_floating_across_turning_tiling_off_and_on() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(mode(&koemawm), WindowMode::Tiling);
    assert!(!koemawm.window(&b).is_tiled());
    assert_eq!(at(&koemawm, &b), B_FLOATING);
    assert_eq!(at(&koemawm, &a), WHOLE);
}

/// The windows floating in an Área de Trabalho in Tiling stay in front of
/// those of the layout, whichever of these gets the focus: by a click, by a shortcut, or new.
#[test]
fn focusing_a_window_of_the_layout_never_covers_a_floating_one() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    open_child(&mut koemawm, &mut a, 200, 100);
    let dialog = focused(&koemawm).unwrap();
    // b floats too, behind the dialog
    koemawm.click(600.0, 600.0);
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let floating = [koemawm.window(&b), dialog];
    assert_eq!(koemawm.stacking()[1..], floating);

    koemawm.click(1200.0, 700.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(koemawm.stacking()[1..], floating);

    let c = koemawm.open_app(640, 720);
    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    assert_eq!(koemawm.stacking()[2..], floating);

    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(koemawm.stacking()[2..], floating);
}

const BLUE: [u8; 4] = [255, 0, 0, 255];
const RED: [u8; 4] = [0, 0, 255, 255];

/// The app hears what it was asked and draws `width` x `height`, all of it `colour` ([B, G, R,
/// A]), or the size asked.
fn draw(koemawm: &mut Headless, app: &mut App, size: Option<(i32, i32)>, colour: [u8; 4]) {
    koemawm.roundtrip(&mut app.client);
    let serial = *app.client.events.xdg_configures.last().unwrap();
    let (width, height) = size.unwrap_or(*app.client.events.toplevel_sizes.last().unwrap());
    app.xdg_surface.ack_configure(serial);
    let buffer = app
        .client
        .painted_buffer(&app.shm, width, height, Some(move |_, _| colour));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koemawm.roundtrip(&mut app.client);
}

/// b, then a whose app asks for `limits` before its first commit, turned to Tiling: a, in
/// front, is the main one; each draws what it is asked, a blue and b red.
fn limited_in_tiling(koemawm: &mut Headless, limits: impl FnOnce(&xdg_toplevel::XdgToplevel)) -> (App, App) {
    let mut b = koemawm.open_app(300, 200);
    let mut a = koemawm.open_app_with(300, 200, |_, toplevel| limits(toplevel));
    koemawm.chord(&TOGGLE_TILING);
    draw(koemawm, &mut a, None, BLUE);
    draw(koemawm, &mut b, None, RED);
    (a, b)
}

/// An app whose smallest size is bigger than its rectangle is asked that
/// size, stays at the rectangle's top left corner, and what passes its edge is neither drawn
/// nor clicked: the neighbour there is.
#[test]
fn a_window_bigger_than_its_rectangle_is_cut_at_its_edge_in_the_picture_and_for_clicks() {
    let mut koemawm = new();
    let (a, b) = limited_in_tiling(&mut koemawm, |toplevel| toplevel.set_min_size(800, 300));

    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&(800, 720)));
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 800, 720));
    assert_eq!(koemawm.geometry(&b), RIGHT(), "its neighbour stays");
    assert_eq!(
        koemawm.stacking().last(),
        Some(&koemawm.window(&a)),
        "a is in front"
    );

    let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    assert_eq!(red_at(&image, 600, 360), 0, "a, blue, up to its edge");
    assert_eq!(red_at(&image, 700, 360), 255, "b past it");

    koemawm.click(700.0, 360.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
}

/// An app whose largest size is smaller than its rectangle is asked that
/// size and centred in the rectangle.
#[test]
fn a_window_smaller_than_its_rectangle_is_centred_in_it() {
    let mut koemawm = new();
    let (a, b) = limited_in_tiling(&mut koemawm, |toplevel| toplevel.set_max_size(400, 300));

    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&(400, 300)));
    assert_eq!(koemawm.geometry(&a), rect(120, 210, 400, 300));
    assert_eq!(koemawm.geometry(&b), RIGHT());
}

/// The app draws width x height, with no configure to answer.
fn draw_unasked(koemawm: &mut Headless, app: &mut App, width: i32, height: i32) {
    let buffer = app.client.shm_buffer(&app.shm, width, height);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koemawm.roundtrip(&mut app.client);
}

/// An app that draws another size than asked, as a terminal rounding to
/// whole cells, is centred or cut the same, and so again each time it draws.
#[test]
fn a_window_drawing_another_size_than_asked_is_centred_or_cut_the_same() {
    let mut koemawm = new();
    let (a, mut b) = two_settled_in_tiling(&mut koemawm);

    draw_unasked(&mut koemawm, &mut b, 630, 707);
    assert_eq!(koemawm.geometry(&b), rect(5, 6, 630, 707));
    assert_eq!(koemawm.window(&b).tile_clip(), None);

    draw_unasked(&mut koemawm, &mut b, 650, 730);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 650, 730));
    assert_eq!(koemawm.window(&b).tile_clip(), Some(LEFT()));
    assert_eq!(koemawm.geometry(&a), RIGHT(), "its neighbour stays");
}

/// Found by hand with Kate in half the screen (2026-12-02): the
/// title bar of a window wider than its piece is as wide as the piece, so its buttons are in
/// sight and take the click.
#[test]
fn the_title_bar_of_a_window_cut_to_its_piece_ends_at_the_pieces_edge() {
    let mut koemawm = Headless::new();
    let (_a, mut b) = two_framed_in_tiling(&mut koemawm);
    assert_eq!(at(&koemawm, &b), MAIN_OF_TWO);
    let (_, height) = *b.client.events.toplevel_sizes.last().unwrap();
    draw_unasked(&mut koemawm, &mut b, 900, height);
    let window = koemawm.window(&b);
    assert!(window.tile_clip().is_some());

    // the middle of the minimise button, the third from the piece's right edge
    let x = MAIN_OF_TWO.0 + MAIN_OF_TWO.2 - 2 * koemawm::frame::BUTTON_WIDTH - 10;
    koemawm.click(f64::from(x), f64::from(MAIN_OF_TWO.1 + TITLE_BAR_HEIGHT / 2));
    assert!(koemawm.state.space.elements().all(|w| *w != window), "minimised");
}

/// The popups of a window cut at the edge of its rectangle are not cut,
/// in the picture nor for the pointer.
#[test]
fn the_popups_of_a_window_cut_to_its_rectangle_are_not_cut() {
    use wayland_client::protocol::wl_compositor;
    use wayland_protocols::xdg::shell::client::xdg_positioner;

    let mut koemawm = new();
    let (mut a, _b) = limited_in_tiling(&mut koemawm, |toplevel| toplevel.set_min_size(800, 300));
    let c = &a.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let positioner = wm_base.create_positioner(&c.qh, ());
    positioner.set_size(100, 50);
    positioner.set_anchor_rect(600, 100, 1, 1);
    positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
    positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let _popup = xdg_surface.get_popup(Some(&a.xdg_surface), &positioner, &c.qh, ());
    surface.commit();
    koemawm.roundtrip(&mut a.client);
    xdg_surface.ack_configure(*a.client.events.xdg_configures.last().unwrap());
    let green = |_, _| [0, 255, 0, 255];
    surface.attach(Some(&a.client.painted_buffer(&a.shm, 100, 50, Some(green))), 0, 0);
    surface.commit();
    koemawm.roundtrip(&mut a.client);

    let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    let pixel = |x: i32, y: i32| &image[((y * OUTPUT_SIZE.0 + x) * 4) as usize..][..4];
    assert_eq!(pixel(680, 120), [0, 255, 0, 255], "the popup past the edge");
    assert_eq!(red_at(&image, 680, 200), 255, "the neighbour below it");

    koemawm.motion(680.0, 120.0);
    koemawm.roundtrip(&mut a.client);
    assert_eq!(a.client.events.pointer_focus, Some(surface));
}

const MONOCLE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_F];

/// a, b and then c, whose app takes 400x300 at most, in Tiling: c, in front, is the main one
/// and has the focus, b and a are on the right; a and b draw red, c blue.
fn three_with_a_small_main(koemawm: &mut Headless) -> (App, App, App) {
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    let mut c = koemawm.open_app_with(300, 200, |_, toplevel| toplevel.set_max_size(400, 300));
    koemawm.chord(&TOGGLE_TILING);
    draw(koemawm, &mut a, None, RED);
    draw(koemawm, &mut b, None, RED);
    draw(koemawm, &mut c, None, BLUE);
    assert_eq!(koemawm.geometry(&c), rect(120, 210, 400, 300));
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    (a, b, c)
}

/// In monóculo the focused window takes the whole usable area, held on
/// its four sides, and the others of the layout are neither drawn nor clicked; leaving it
/// gives each its rectangle back.
#[test]
fn the_monocle_shows_the_focused_window_alone_and_leaving_it_gives_each_its_place_back() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_with_a_small_main(&mut koemawm);

    koemawm.chord(&MONOCLE);
    draw(&mut koemawm, &mut c, None, BLUE);

    assert_eq!(koemawm.window(&c).tile(), Some(rect(0, 0, 1280, 720)));
    assert_eq!(c.client.events.toplevel_bounds, Some((1280, 720)));
    let states = &c.client.events.toplevel_states;
    assert!(states.contains(&(Told::TiledLeft as u32)), "{states:?}");
    assert_eq!(
        koemawm.geometry(&c),
        rect(440, 210, 400, 300),
        "centred in the area"
    );
    assert_eq!(
        koemawm.window(&b).tile(),
        Some(TOP_RIGHT()),
        "b keeps its rectangle"
    );
    let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    assert_ne!(red_at(&image, 1000, 200), 255, "b is not drawn");
    assert_ne!(red_at(&image, 1000, 600), 255, "nor a");
    koemawm.motion(1000.0, 200.0);
    koemawm.roundtrip(&mut b.client);
    assert_eq!(b.client.events.pointer_focus, None, "nor b under the pointer");
    koemawm.click(1000.0, 600.0);
    assert_ne!(focused(&koemawm), Some(koemawm.window(&a)), "nor a clicked");

    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(120, 210, 400, 300));
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    assert_eq!(red_at(&image, 1000, 200), 255, "b is drawn again");
}

/// The focus shortcuts in monóculo go to the neighbour in the layout,
/// which takes the monóculo; the one that had it goes back to its rectangle, unseen.
#[test]
fn in_monocle_the_focus_goes_to_the_neighbour_which_takes_the_monocle() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 1280, 720));

    koemawm.chord(&FOCUS_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    assert!(!koemawm.window(&b).behind_monocle());
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert!(koemawm.window(&c).behind_monocle());
    assert!(koemawm.window(&a).behind_monocle());
}

/// A window that opens into the layout during a monóculo ends it; one
/// that floats alone, as a dialog, does not.
#[test]
fn a_window_opening_into_the_layout_ends_the_monocle_and_a_dialog_does_not() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(koemawm.window(&a).behind_monocle());

    open_child(&mut koemawm, &mut b, 200, 100);
    assert!(koemawm.window(&a).behind_monocle(), "a dialog leaves it on");

    // at the end: the dialog had the focus
    let c = koemawm.open_app(640, 360);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&c), BOTTOM_RIGHT());
    assert!(!koemawm.window(&a).behind_monocle());
}

/// An Área de Trabalho keeps its monóculo while another is shown.
#[test]
fn an_area_keeps_its_monocle_across_areas() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    assert!(koemawm.window(&a).behind_monocle());
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
}

/// Maximising a window of the layout, not the first, and restoring it
/// brings it back to its place in the list, and so does leaving tela cheia.
#[test]
fn maximised_or_in_tela_cheia_a_window_of_the_layout_comes_back_to_its_place_in_the_list() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    assert_eq!((koemawm.geometry(&c), koemawm.geometry(&a)), (LEFT(), RIGHT()));
    koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let places = (koemawm.geometry(&c), koemawm.geometry(&b), koemawm.geometry(&a));
    assert_eq!(places, (LEFT(), TOP_RIGHT(), BOTTOM_RIGHT()));

    // b's request goes out first
    b.toplevel.set_fullscreen(None);
    settle(&mut koemawm, &mut [&mut b, &mut a, &mut c]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    assert!(koemawm.window(&b).is_fullscreen());
    b.toplevel.unset_fullscreen();
    settle(&mut koemawm, &mut [&mut b, &mut a, &mut c]);
    let places = (koemawm.geometry(&c), koemawm.geometry(&b), koemawm.geometry(&a));
    assert_eq!(places, (LEFT(), TOP_RIGHT(), BOTTOM_RIGHT()));
}

/// A floating window put in the layout by the shortcut during a monóculo
/// ends it, as a new window does.
#[test]
fn a_floating_window_put_in_the_layout_ends_the_monocle() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    // b floats; a, alone in the layout, goes in monóculo
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.click(1200.0, 700.0);
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.click(600.0, 400.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert!(!koemawm.window(&b).behind_monocle());
    assert!(!koemawm.window(&a).behind_monocle());
    assert_eq!((koemawm.geometry(&a), koemawm.geometry(&b)), (LEFT(), RIGHT()));
}

/// With the pointer left where it was, over a window that goes behind a
/// monóculo, a click does not reach it.
#[test]
fn a_still_pointer_does_not_click_a_window_hidden_behind_a_monocle() {
    let mut koemawm = new();
    let (_a, mut b, mut c) = three_with_a_small_main(&mut koemawm);
    koemawm.motion(1000.0, 200.0);
    koemawm.roundtrip(&mut b.client);
    assert!(b.client.events.pointer_focus.is_some(), "over b");

    koemawm.chord(&MONOCLE);
    draw(&mut koemawm, &mut c, None, BLUE);
    koemawm.press(koemawm::BTN_LEFT);
    koemawm.release(koemawm::BTN_LEFT);
    koemawm.roundtrip(&mut b.client);

    assert_eq!(b.client.events.button_presses, [], "b, hidden, got no click");
    assert_eq!(b.client.events.pointer_focus, None);
}

/// A still screen with a window cut at the edge of its rectangle,
/// or in monóculo, asks for no redraw and sends no configure.
#[test]
fn a_still_screen_with_a_cut_window_or_a_monocle_asks_for_no_redraw() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_with_a_small_main(&mut koemawm);
    draw_unasked(&mut koemawm, &mut b, 700, 360);
    assert!(koemawm.window(&b).tile_clip().is_some());
    for monocle in [false, true] {
        if monocle {
            koemawm.chord(&MONOCLE);
            draw(&mut koemawm, &mut c, None, BLUE);
        }
        koemawm.state.redraw_queued = false;
        let heard = [&a, &b, &c].map(|app| app.client.events.xdg_configures.len());

        // what runs on every commit of a bar
        koemawm.state.fit_maximized_windows();
        assert!(!koemawm.state.redraw_queued, "monóculo: {monocle}");
        koemawm.sync(&mut [&mut a, &mut b, &mut c]);
        assert_eq!(
            [&a, &b, &c].map(|app| app.client.events.xdg_configures.len()),
            heard,
            "monóculo: {monocle}"
        );
    }
}

/// The colour of the pixel at (`x`, `y`), red, green, blue and alpha.
fn colour_at(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    let at = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    image[at..at + 4].try_into().unwrap()
}

/// The default border colours of `[tiling]`, on screen.
const ACTIVE: [u8; 4] = [0x42, 0xa5, 0xf5, 255];
const UNFOCUSED: [u8; 4] = [0x80, 0x80, 0x80, 255];
const MONOCLE_COLOUR: [u8; 4] = [0xff, 0x33, 0x99, 255];
const FLOATING_COLOUR: [u8; 4] = [0xf5, 0xf5, 0xa5, 255];

/// With the defaults of `[tiling]`: a margin of 8, a gap of 8 and a border of 2, the main
/// window of two in BSP on the left.
const MAIN_OF_TWO: (i32, i32, i32, i32) = (10, 10, 624, 700);
const SECOND_OF_TWO: (i32, i32, i32, i32) = (646, 10, 624, 700);

/// The margin of the file keeps the windows from the edge of the usable
/// area, the gap is between two of them, border to border, and each leaves room for its border.
#[test]
fn the_layout_keeps_the_files_margin_and_gap_and_room_for_the_border() {
    let mut koemawm = Headless::new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    assert_eq!(at(&koemawm, &b), MAIN_OF_TWO);
    assert_eq!(at(&koemawm, &a), SECOND_OF_TWO);
    // b's border ends at 636, a's starts at 644
    assert_eq!(
        koemawm.window(&b).bbox().size,
        (624 + 4, 700 + 4).into(),
        "with its border"
    );

    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &b), (10, 10, 1260, 700), "the margin and the border");
}

/// Three windows in BSP at the defaults of `[tiling]`: the main
/// one on the left as with two, the right half split in two with the gap between them.
#[test]
fn three_windows_in_bsp_at_the_files_defaults() {
    let mut koemawm = Headless::new();
    let (a, b, c) = three_in_tiling(&mut koemawm);
    // the area less the margin is 1264x704 from (8, 8); its halves are split again, each
    // side next to another giving up half the gap, and each window its border all around
    assert_eq!(at(&koemawm, &c), MAIN_OF_TWO);
    assert_eq!(at(&koemawm, &b), (640 + 4 + 2, 10, 632 - 6 - 2, 352 - 2 - 6));
    assert_eq!(at(&koemawm, &a), (646, 360 + 4 + 2, 624, 352 - 6 - 2));
}

/// At the defaults of `[tiling]`, with a gap, a margin and borders,
/// a still screen asks for no redraw and asks nothing of the apps.
#[test]
fn a_still_screen_at_the_files_defaults_asks_for_no_redraw() {
    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.state.redraw_queued = false;
    let heard = [&a, &b, &c].map(|app| app.client.events.xdg_configures.len());

    // what runs on every commit of a bar
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        [&a, &b, &c].map(|app| app.client.events.xdg_configures.len()),
        heard,
        "nothing new asked of the apps"
    );
}

/// The Área de Trabalho `koemawm`'s monitor shows.
fn shown(koemawm: &mut Headless) -> &mut koemawm::workspaces::Workspace {
    let workspaces = koemawm.state.workspaces.get_mut(&koemawm.output).unwrap();
    let visible = workspaces.visible;
    &mut workspaces.list[visible]
}

/// Each Área de Trabalho starts with the gap and the margin of the file and
/// follows it when it changes, unless the Área has its own.
#[test]
fn an_area_follows_the_files_gap_and_margin_unless_it_has_its_own() {
    let mut koemawm = Headless::new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    // as the commands that set the gap will
    shown(&mut koemawm).gap = Some(0);
    shown(&mut koemawm).margin = Some(0);
    koemawm.state.fit_maximized_windows();
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let own = ((2, 2, 636, 716), (642, 2, 636, 716));
    assert_eq!((at(&koemawm, &b), at(&koemawm, &a)), own);

    koemawm.chord(&NEW_WORKSPACE);
    let mut c = koemawm.open_app(300, 200);
    let mut d = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut c, &mut d]);
    assert_eq!((at(&koemawm, &d), at(&koemawm, &c)), (MAIN_OF_TWO, SECOND_OF_TWO));

    koemawm.configure("tiling-room", "[tiling]\nmargin = 40\ngap = 40\n");
    settle(&mut koemawm, &mut [&mut c, &mut d]);
    assert_eq!(
        (at(&koemawm, &d), at(&koemawm, &c)),
        ((42, 42, 576, 636), (662, 42, 576, 636)),
        "the file's, at once"
    );
    // nothing more after it
    koemawm.state.redraw_queued = false;
    let heard = c.client.events.xdg_configures.len();
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);
    koemawm.sync(&mut [&mut c, &mut d]);
    assert_eq!(c.client.events.xdg_configures.len(), heard);

    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!((at(&koemawm, &b), at(&koemawm, &a)), own, "its own");
}

/// Two decorated windows in Tiling, b the main one with the focus, and the screen drawn.
fn two_framed_in_tiling(koemawm: &mut Headless) -> (App, App) {
    let mut a = koemawm.open_decorated_app(300, 200, None);
    koemawm.place(&a, 100, 100);
    let mut b = koemawm.open_decorated_app(300, 200, None);
    koemawm.place(&b, 150, 150);
    koemawm.chord(&TOGGLE_TILING);
    settle(koemawm, &mut [&mut a, &mut b]);
    (a, b)
}

/// The focused window of the layout has the file's border, as wide as the
/// file says and round at its corners as the window is; the other one has the unfocused colour,
/// the one in monóculo its own, and so has a floating window with the focus.
#[test]
fn the_border_has_the_files_width_and_a_colour_for_each_state() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    let mut renderer = software_renderer();
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    let background = colour_at(&image, 5, 360);

    let (left, top, ..) = MAIN_OF_TWO;
    for x in left - 2..left {
        assert_eq!(colour_at(&image, x, 360), ACTIVE, "2 wide, at x {x}");
    }
    assert_eq!(colour_at(&image, left - 3, 360), background);
    // the window's corner is cut round and the border follows it
    assert_eq!(
        colour_at(&image, left + 1, top + 1),
        ACTIVE,
        "inside the square corner"
    );
    assert_eq!(
        colour_at(&image, left - 2, top - 2),
        background,
        "outside the round one"
    );
    assert_eq!(colour_at(&image, SECOND_OF_TWO.0 - 1, 360), UNFOCUSED);
    assert_eq!(colour_at(&image, 640, 360), background, "the gap");

    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, left - 1, 360), MONOCLE_COLOUR);
    assert_eq!(colour_at(&image, 1270, 360), MONOCLE_COLOUR, "on the right");

    // b floats back where it was
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b).loc, (150, 150).into());
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, 150 - 1, 250), FLOATING_COLOUR);
    assert_eq!(
        colour_at(&image, left - 1, 600),
        UNFOCUSED,
        "a, alone in the layout"
    );
}

/// While the arrangement with a new window waits, the
/// window that had the focus keeps its focused border, the keyboard already on the new one;
/// the focus moved elsewhere meanwhile ends that at once.
#[test]
fn the_old_window_keeps_its_focused_border_while_the_new_arrangement_waits() {
    let mut koemawm = Headless::new();
    let (_a, b) = two_framed_in_tiling(&mut koemawm);
    // the wait's 300 ms never pass here, however slow the machine
    koemawm.state.clock = Clock::Fixed(Duration::from_secs(5));
    // c goes after b, which keeps its place: a is asked a new size and does not answer
    let mut c = koemawm.open_decorated_app(300, 200, None);
    koemawm.roundtrip(&mut c.client);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    let (b_border, a_border) = ((MAIN_OF_TWO.0 - 1, 360), (SECOND_OF_TWO.0 - 1, 360));
    let mut renderer = software_renderer();
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, b_border.0, b_border.1), ACTIVE, "b, as before");
    assert_eq!(at(&koemawm, &b), MAIN_OF_TWO);
    // another one opening during the same wait
    let mut d = koemawm.open_decorated_app(300, 200, None);
    koemawm.roundtrip(&mut d.client);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&d)));
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, b_border.0, b_border.1), ACTIVE, "b, still");

    koemawm.click(900.0, 360.0);
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, a_border.0, a_border.1), ACTIVE, "a, clicked");
    assert_eq!(colour_at(&image, b_border.0, b_border.1), UNFOCUSED, "b");
}

/// An app that draws its own frame is asked to take koemaWM's
/// while in the layout, and gets its own back when it leaves; one that cannot be asked keeps
/// its own, with a straight border around it.
#[test]
fn in_the_layout_an_app_with_its_own_frame_takes_koemawms_or_gets_a_straight_border() {
    use wayland_client::WEnum;
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;
    let mut koemawm = Headless::new();
    let mut asked = koemawm.open_decorated_app(300, 200, Some(Mode::ClientSide));
    let mut silent = koemawm.open_app(300, 200);
    assert!(!koemawm.window(&asked).has_frame());

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut asked, &mut silent]);
    assert_eq!(
        asked.client.events.decoration_modes.last(),
        Some(&WEnum::Value(Mode::ServerSide))
    );
    assert!(koemawm.window(&asked).has_frame());
    assert_eq!(
        asked.client.events.toplevel_sizes.last(),
        Some(&(624, 700 - TITLE_BAR_HEIGHT)),
        "the title bar inside its rectangle"
    );
    // it insists again: in the layout it still gets koemaWM's
    asked.decoration.as_ref().unwrap().set_mode(Mode::ClientSide);
    settle(&mut koemawm, &mut [&mut asked]);
    assert_eq!(
        asked.client.events.decoration_modes.last(),
        Some(&WEnum::Value(Mode::ServerSide))
    );

    // silent, focused and the main one, has no frame: a border with straight sides, and its
    // own corners whole
    let silent_window = koemawm.window(&silent);
    assert!(!silent_window.has_frame());
    assert_eq!(at(&koemawm, &silent), MAIN_OF_TWO);
    let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    let (left, top, ..) = MAIN_OF_TWO;
    assert_ne!(colour_at(&image, left, top), ACTIVE, "its own corner");
    assert_eq!(colour_at(&image, left - 1, top - 1), ACTIVE);
    assert_eq!(colour_at(&image, left - 1, 360), ACTIVE);

    // out of the layout, its own frame again
    koemawm.click(900.0, 360.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&asked)));
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut asked, &mut silent]);
    assert_eq!(
        asked.client.events.decoration_modes.last(),
        Some(&WEnum::Value(Mode::ClientSide))
    );
    assert!(!koemawm.window(&asked).has_frame());
    assert_eq!(asked.client.events.toplevel_sizes.last(), Some(&(300, 200)));
}

const MOVE_TO_NEXT_AREA: [Keycode; 4] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_RIGHT];
const TO_RIGHT_MONITOR: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT];
const TO_LEFT_MONITOR: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFT];

/// A window sent to an Área de Trabalho in Tiling goes into its layout right
/// after the window focused there, and leaves the list of the one it left; sent to one in
/// Floating it goes back where and how big it floated.
#[test]
fn a_window_sent_to_an_area_goes_into_its_layout_after_the_focused_one_or_floats_there() {
    let mut koemawm = new();
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&NEW_WORKSPACE);
    let (mut c, mut d) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut c, &mut d]);
    // d, the main one there, has the focus when it is left
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.chord(&MOVE_TO_NEXT_AREA);
    settle(&mut koemawm, &mut [&mut b, &mut c, &mut d]);
    assert_eq!(koemawm.geometry(&d), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT(), "right after d");
    assert_eq!(koemawm.geometry(&c), BOTTOM_RIGHT());
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 1280, 720), "alone in its list");

    // to an Área in Floating
    koemawm.chord(&NEXT_WORKSPACE);
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    koemawm.click(800.0, 100.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    koemawm.chord(&MOVE_TO_NEXT_AREA);
    settle(&mut koemawm, &mut [&mut b]);
    assert_eq!(at(&koemawm, &b), B_FLOATING);
    assert!(!koemawm.window(&b).is_tiled());
    let states = &b.client.events.toplevel_states;
    assert!(!states.contains(&(Told::TiledLeft as u32)), "{states:?}");
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut c, &mut d]);
    assert_eq!((koemawm.geometry(&d), koemawm.geometry(&c)), (LEFT(), RIGHT()));
}

/// Sent there without going along, the window goes into the layout of the
/// Área there all the same, and the one it left closes its place at once.
#[test]
fn a_window_sent_without_going_along_goes_into_that_layout_and_leaves_no_hole() {
    let mut koemawm = Headless::new();
    koemawm.configure(
        "send-tiling",
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n\
         [shortcuts]\nsend_window_to_next_workspace = \"Mod+Ctrl+Shift+Down\"\n",
    );
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&NEW_WORKSPACE);
    let (mut c, mut d) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut c, &mut d]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_DOWN]);
    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 1280, 720));
    koemawm.chord(&NEXT_WORKSPACE);
    settle(&mut koemawm, &mut [&mut b, &mut c, &mut d]);
    assert_eq!(koemawm.geometry(&d), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT(), "right after d");
    assert_eq!(koemawm.geometry(&c), BOTTOM_RIGHT());
}

/// The same between monitors of different scales: into the layout of the
/// other monitor after its window in front, at that monitor's size, or floating where it
/// floated.
#[test]
fn a_window_sent_to_another_monitor_goes_into_its_layout_or_floats_there() {
    let mut koemawm = new();
    let second = koemawm.add_output(OUTPUT_SIZE);
    koemawm.state.set_output_scale(&second, 2.0);
    // 640x360 logical pixels right of the first
    koemawm.motion(1300.0, 100.0);
    let mut c = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut c]);
    assert_eq!(koemawm.geometry(&c), rect(1280, 0, 640, 360));
    koemawm.motion(100.0, 100.0);
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    koemawm.chord(&TO_RIGHT_MONITOR);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(1280, 0, 320, 360));
    assert_eq!(koemawm.geometry(&b), rect(1600, 0, 320, 360), "after c");
    assert_eq!(b.client.events.toplevel_sizes.last(), Some(&(320, 360)));
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 1280, 720));

    // the first monitor's Área floats now
    koemawm.click(100.0, 100.0);
    koemawm.chord(&TOGGLE_TILING);
    koemawm.click(1700.0, 100.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    koemawm.chord(&TO_LEFT_MONITOR);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(at(&koemawm, &b), B_FLOATING);
    assert_eq!(koemawm.geometry(&c), rect(1280, 0, 640, 360));
}

/// The mode, the layout and the adjustments of the Área de Trabalho `output` shows.
fn kept(koemawm: &Headless, output: &smithay::output::Output) -> (WindowMode, Option<TilingLayout>) {
    let workspaces = &koemawm.state.workspaces[output];
    let workspace = &workspaces.list[workspaces.visible];
    (workspace.mode, workspace.layout.clone())
}

/// A monitor unplugged takes its Áreas de Trabalho to the other with their
/// mode, layout, order and adjustments, shown there in its room, and they come back with it.
#[test]
fn a_monitor_unplugged_and_plugged_back_keeps_each_areas_mode_layout_order_and_adjustments() {
    let mut koemawm = new();
    let ext = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.motion(1500.0, 100.0);
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&NEXT_LAYOUT);
    koemawm.chord(&GROW_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let before = places(&koemawm, [&c, &b, &a]);
    assert_eq!(before[0].loc.x, 1280);
    assert!(before[0].size.w > before[2].size.w, "c grown");

    koemawm.state.remove_output(&ext);
    // shown on the first monitor, in its room
    koemawm.motion(100.0, 100.0);
    koemawm.chord(&NEXT_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        kept(&koemawm, &koemawm.output.clone()),
        (WindowMode::Tiling, Some(TilingLayout::Columns))
    );
    let there = places(&koemawm, [&c, &b, &a]);
    assert_eq!(
        there.map(|p| (p.loc.x, p.size.w)),
        before.map(|p| (p.loc.x - 1280, p.size.w))
    );

    let ext = koemawm.add_monitor("ext", OUTPUT_SIZE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        kept(&koemawm, &ext),
        (WindowMode::Tiling, Some(TilingLayout::Columns))
    );
    assert_eq!(places(&koemawm, [&c, &b, &a]), before);
}

/// A new scale or mode of the monitor lays the windows out again in its new
/// usable area.
#[test]
fn a_new_scale_or_mode_lays_the_windows_out_in_the_new_room() {
    let mut koemawm = new();
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    let output = koemawm.output.clone();
    koemawm.state.set_output_scale(&output, 2.0);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        (koemawm.geometry(&b), koemawm.geometry(&a)),
        (rect(0, 0, 320, 360), rect(320, 0, 320, 360))
    );

    // its automatic scale for that resolution is 1
    koemawm.state.resize_output(&output, (1920, 1080).into());
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        (koemawm.geometry(&b), koemawm.geometry(&a)),
        (rect(0, 0, 960, 1080), rect(960, 0, 960, 1080))
    );
}

/// A drag with the left button from `from` to `to`, its press at `millis` ms: presses on a title
/// bar further apart than a double click.
fn drag(koemawm: &mut Headless, from: (f64, f64), to: (f64, f64), millis: u32) {
    use smithay::backend::input::{ButtonState, InputTime};
    let time = InputTime::from_millis(millis);
    koemawm.motion(from.0, from.1);
    koemawm
        .state
        .pointer_button(koemawm::BTN_LEFT, ButtonState::Pressed, time);
    koemawm.motion((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    koemawm.motion(to.0, to.1);
    koemawm
        .state
        .pointer_button(koemawm::BTN_LEFT, ButtonState::Released, time);
}

/// A window of the layout dragged by its title bar follows
/// the pointer, also through a commit and a new arrangement, and dropped on another window of
/// the layout swaps places with it; dropped anywhere else, or not moved, it goes back.
#[test]
fn a_window_dragged_by_its_title_bar_onto_another_swaps_with_it_and_elsewhere_goes_back() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    let title = |(x, y, ..): (i32, i32, i32, i32)| (f64::from(x) + 100.0, f64::from(y) + 16.0);

    // mid-drag
    let from = title(MAIN_OF_TWO);
    koemawm.motion(from.0, from.1);
    koemawm.press(koemawm::BTN_LEFT);
    koemawm.motion(900.0, 400.0);
    let dragged = rect(10 + 790, 10 + 374, 624, 700);
    assert_eq!(koemawm.geometry(&b), dragged, "under the pointer");
    koemawm.state.fit_maximized_windows();
    b.surface.commit();
    koemawm.roundtrip(&mut b.client);
    assert_eq!(koemawm.geometry(&b), dragged, "still");
    koemawm.release(koemawm::BTN_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        (at(&koemawm, &b), at(&koemawm, &a)),
        (SECOND_OF_TWO, MAIN_OF_TWO),
        "swapped"
    );

    // in the margin, away from any window
    drag(&mut koemawm, title(SECOND_OF_TWO), (5.0, 700.0), 1000);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        (at(&koemawm, &b), at(&koemawm, &a)),
        (SECOND_OF_TWO, MAIN_OF_TWO),
        "back"
    );

    let heard = (
        a.client.events.xdg_configures.len(),
        b.client.events.xdg_configures.len(),
    );
    drag(&mut koemawm, title(SECOND_OF_TWO), title(SECOND_OF_TWO), 2000);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert_eq!((at(&koemawm, &b), at(&koemawm, &a)), (SECOND_OF_TWO, MAIN_OF_TWO));
    assert_eq!(
        (
            a.client.events.xdg_configures.len(),
            b.client.events.xdg_configures.len()
        ),
        heard,
        "a press and release ask nothing"
    );

    // with the window modifier, from anywhere on it
    koemawm.modifier_drag(koemawm::BTN_LEFT, (900.0, 400.0), (300.0, 400.0));
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!((at(&koemawm, &b), at(&koemawm, &a)), (MAIN_OF_TWO, SECOND_OF_TWO));
}

/// Presses the left button at (`x`, `y`), on `app`'s content, and gives the serial the app saw.
fn press_on_app(koemawm: &mut Headless, app: &mut App, x: f64, y: f64) -> u32 {
    koemawm.motion(x, y);
    koemawm.press(koemawm::BTN_LEFT);
    koemawm.sync(&mut [app]);
    app.client
        .events
        .button_presses
        .last()
        .expect("the app saw the press")
        .0
}

/// An app's own request to move its window of the layout, as from a title
/// bar it draws, drags it as koemaWM's title bar does: dropped on another window of the layout
/// it swaps with it, anywhere else it goes back.
#[test]
fn an_apps_move_request_drags_a_window_of_the_layout_as_its_title_bar_does() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);

    let serial = press_on_app(&mut koemawm, &mut b, 300.0, 400.0);
    b.toplevel._move(&b.seat, serial);
    koemawm.sync(&mut [&mut b]);
    koemawm.motion(900.0, 400.0);
    koemawm.release(koemawm::BTN_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        (at(&koemawm, &b), at(&koemawm, &a)),
        (SECOND_OF_TWO, MAIN_OF_TWO),
        "swapped"
    );

    let serial = press_on_app(&mut koemawm, &mut b, 900.0, 400.0);
    b.toplevel._move(&b.seat, serial);
    koemawm.sync(&mut [&mut b]);
    koemawm.motion(5.0, 700.0);
    koemawm.release(koemawm::BTN_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        (at(&koemawm, &b), at(&koemawm, &a)),
        (SECOND_OF_TWO, MAIN_OF_TWO),
        "back"
    );
}

/// A window of the layout is not resized floating at its app's request:
/// the divide between two windows is the way to resize them.
#[test]
fn a_window_of_the_layout_is_not_resized_by_its_app() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    let heard = |b: &App| b.client.events.xdg_configures.len();
    let before = heard(&b);

    let serial = press_on_app(&mut koemawm, &mut b, 300.0, 400.0);
    b.toplevel
        .resize(&b.seat, serial, xdg_toplevel::ResizeEdge::BottomRight);
    koemawm.sync(&mut [&mut b]);
    koemawm.motion(400.0, 500.0);
    koemawm.release(koemawm::BTN_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(heard(&b), before, "nothing asked of the app");
    assert_eq!((at(&koemawm, &b), at(&koemawm, &a)), (MAIN_OF_TWO, SECOND_OF_TWO));
}

/// The window modifier and the right button on a
/// window of the layout drag the divide on the pointer's side, its nearest edge with a
/// neighbour, as dragging the divide does; where there is none to drag, in the grid, in
/// monóculo or alone, nothing happens. The app never gets the press.
#[test]
fn the_modifier_and_the_right_button_drag_the_divide_on_the_pointers_side() {
    let mut koemawm = new();
    // c on the left, b top right, a bottom right
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let presses = |apps: [&App; 3]| apps.map(|app| app.client.events.button_presses.len());
    let pressed = presses([&a, &b, &c]);

    // on c, whose only neighbour is right of it
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (100.0, 600.0), (200.0, 650.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 740, 720));
    assert_eq!(koemawm.geometry(&b), rect(740, 0, 540, 360));

    // on b, nearer its bottom edge than its left one: the divide below it
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (1000.0, 300.0), (1000.0, 400.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), rect(740, 0, 540, 460));
    assert_eq!(koemawm.geometry(&a), rect(740, 460, 540, 260));

    // on a, nearer its left edge: the divide left of it, moved left
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (760.0, 700.0), (700.0, 700.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 680, 720));
    assert_eq!(koemawm.geometry(&a), rect(680, 460, 600, 260));
    assert_eq!(presses([&a, &b, &c]), pressed, "no app got a press");

    let placed = places(&koemawm, [&a, &b, &c]);
    let heard = |apps: [&App; 3]| apps.map(|app| app.client.events.xdg_configures.len());
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let asked_in_monocle = heard([&a, &b, &c]);
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (100.0, 600.0), (200.0, 650.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(heard([&a, &b, &c]), asked_in_monocle, "nothing in monóculo");
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(places(&koemawm, [&a, &b, &c]), placed, "nor behind it");

    // the grid, as the layout before BSP
    koemawm.chord(&PREVIOUS_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Grid));
    let in_grid = places(&koemawm, [&a, &b, &c]);
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (100.0, 600.0), (200.0, 650.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(places(&koemawm, [&a, &b, &c]), in_grid, "nothing in the grid");
    assert_eq!(presses([&a, &b, &c]), pressed, "still no press");
}

/// A window alone in its layout has no divide: the
/// window modifier and the right button on it do nothing, and its app gets no press.
#[test]
fn alone_in_the_layout_the_modifier_and_the_right_button_do_nothing() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a]);
    let heard = (
        a.client.events.xdg_configures.len(),
        a.client.events.button_presses.len(),
    );

    koemawm.modifier_drag(koemawm::BTN_RIGHT, (600.0, 400.0), (700.0, 500.0));
    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 1280, 720));
    assert_eq!(
        (
            a.client.events.xdg_configures.len(),
            a.client.events.button_presses.len()
        ),
        heard
    );
}

/// Over the divide between two windows of the layout the
/// pointer takes the shape of moving it, and dragging it moves the adjustment of both, the
/// focus staying, as far as a tenth of the area.
#[test]
fn dragging_the_divide_between_two_windows_resizes_both_down_to_a_tenth() {
    use smithay::input::pointer::{CursorIcon, CursorImageStatus};
    let mut koemawm = Headless::new();
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    let normal = koemawm.state.cursor.current();
    // between b's right border, at 636, and a's left one, at 644
    koemawm.motion(640.0, 360.0);
    assert_eq!(
        koemawm.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::ColResize)
    );
    koemawm.motion(400.0, 360.0);
    assert_eq!(koemawm.state.cursor.current(), normal);

    drag(&mut koemawm, (640.0, 360.0), (740.0, 360.0), 0);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &b), (10, 10, 724, 700));
    assert_eq!(at(&koemawm, &a), (746, 10, 524, 700));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)), "the focus stays");

    // a keeps a tenth of the 1264 the margin leaves: 126, less half the gap and the borders
    drag(&mut koemawm, (740.0, 360.0), (1270.0, 360.0), 0);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &a), (1146 + 6, 10, 126 - 6 - 2, 700));
    assert_eq!(at(&koemawm, &b), (10, 10, 1138 - 2 - 6, 700));
}

/// Found by hand, 2026-12-02: the Koema Shell's wallpaper, a Background layer surface, is under
/// the space between two windows and does not keep the divide from being dragged.
#[test]
fn the_divide_is_dragged_over_the_wallpaper_too() {
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1, zwlr_layer_surface_v1::Anchor,
    };
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let compositor: wl_compositor::WlCompositor = shell.bind(6);
    let shm: wayland_client::protocol::wl_shm::WlShm = shell.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = shell.bind(4);
    let surface = compositor.create_surface(&shell.qh, ());
    let background = zwlr_layer_shell_v1::Layer::Background;
    let layer_surface =
        layer_shell.get_layer_surface(&surface, None, background, "wallpaper".into(), &shell.qh, ());
    layer_surface.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
    surface.commit();
    koemawm.roundtrip(&mut shell);
    let (serial, width, height) = *shell.events.layer_configures.last().expect("layer configure");
    layer_surface.ack_configure(serial);
    let buffer = shell.painted_buffer(
        &shm,
        width as i32,
        height as i32,
        Some(|_: i32, _: i32| [0, 0, 0, 255]),
    );
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    koemawm.roundtrip(&mut shell);

    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    // a, on the right, draws a shadow 20 wide around itself, as Firefox does: it is cut from
    // the drawing, and does not cover the divide either
    let (width, height) = *a.client.events.toplevel_sizes.last().unwrap();
    let with_shadow = a.client.shm_buffer(&a.shm, width + 40, height + 40);
    a.surface.attach(Some(&with_shadow), 0, 0);
    a.xdg_surface.set_window_geometry(20, 20, width, height);
    a.surface.commit();
    koemawm.roundtrip(&mut a.client);

    drag(&mut koemawm, (640.0, 360.0), (740.0, 360.0), 0);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &b), (10, 10, 724, 700));
}

/// The title bar's buttons work on a window of the layout.
#[test]
fn the_title_bar_buttons_work_on_a_window_of_the_layout() {
    let mut koemawm = new();
    let mut a = koemawm.open_decorated_app(300, 200, None);
    let mut b = koemawm.open_decorated_app(300, 200, None);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    // the buttons of b's bar, right to left: close, maximise, minimise
    let button = |right: i32, n: i32| (f64::from(right - 46 * n - 23), 16.0);

    let (x, y) = button(640, 1);
    koemawm.click(x, y);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720), "maximised");
    let (x, y) = button(1280, 1);
    koemawm.click_at_time(x, y, 1000);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        (koemawm.geometry(&b), koemawm.geometry(&a)),
        (LEFT(), RIGHT()),
        "back in place"
    );

    let (x, y) = button(640, 2);
    koemawm.click_at_time(x, y, 2000);
    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 1280, 720), "b minimised");

    let (x, y) = button(1280, 0);
    koemawm.click_at_time(x, y, 3000);
    koemawm.sync(&mut [&mut a]);
    assert!(a.client.events.close_requested);
}

/// The lists of windows and of Áreas de Trabalho the Koema Shell gets follow
/// a window of a layout sent to another Área and to another monitor.
#[test]
fn the_window_and_area_lists_follow_a_window_of_a_layout_sent_away() {
    use common::foreign_toplevel::State as Listed;
    let mut koemawm = new();
    koemawm.add_output(OUTPUT_SIZE);
    let mut windows = koemawm.connect_toplevel_list();
    let (left, right) = (windows.bind_output(0), windows.bind_output(1));
    let (mut areas, _manager) = koemawm.connect_workspace_list();
    let (areas_left, areas_right) = (areas.bind_output(0), areas.bind_output(1));
    let mut a = koemawm.open_app_with(300, 200, |_, toplevel| toplevel.set_title("A".into()));
    let mut b = koemawm.open_app_with(300, 200, |_, toplevel| toplevel.set_title("B".into()));
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);

    koemawm.chord(&MOVE_TO_NEXT_AREA);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.roundtrip(&mut windows);
    koemawm.roundtrip(&mut areas);
    assert_eq!(areas.areas(&areas_left), (2, 1));
    assert_eq!(areas.areas(&areas_right), (1, 0));
    assert!(windows.toplevel("B").is(Listed::Activated));
    assert!(!windows.toplevel("A").is(Listed::Activated));
    assert_eq!(windows.toplevel("A").outputs, [left]);

    koemawm.chord(&TO_RIGHT_MONITOR);
    settle(&mut koemawm, &mut [&mut b]);
    koemawm.roundtrip(&mut windows);
    koemawm.roundtrip(&mut areas);
    assert_eq!(windows.toplevel("B").outputs, [right]);
    assert!(windows.toplevel("B").is(Listed::Activated));
    assert_eq!(areas.areas(&areas_left), (2, 1));
    assert_eq!(areas.areas(&areas_right), (1, 0));
}

/// A window of the layout dragged by its title bar onto another monitor
/// keeps its place in its layout, through a new arrangement during the drag, and dropped there
/// goes back to it; out of the layout by the shortcut, it is out of it.
#[test]
fn a_window_of_the_layout_dragged_onto_another_monitor_goes_back_to_its_place() {
    let mut koemawm = Headless::new();
    koemawm.add_output(OUTPUT_SIZE);
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);

    koemawm.motion(110.0, 26.0);
    koemawm.press(koemawm::BTN_LEFT);
    koemawm.motion(1500.0, 400.0);
    assert!(
        koemawm.geometry(&b).loc.x > 1280 - 312,
        "its centre on the other monitor"
    );
    // an arrangement, as a bar's commit or a window opening asks
    koemawm.state.fit_maximized_windows();
    koemawm.release(koemawm::BTN_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!((at(&koemawm, &b), at(&koemawm, &a)), (MAIN_OF_TWO, SECOND_OF_TWO));

    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(!koemawm.window(&b).is_tiled());
    assert_eq!(at(&koemawm, &a), (10, 10, 1260, 700), "a alone in the layout");
}

/// A window bigger than its rectangle, its centre over another
/// monitor, stays in its layout through a new arrangement and its commits, and its shortcuts
/// act on it: a window is in a layout by its list, not by where its centre is.
#[test]
fn a_window_bigger_than_its_rectangle_with_its_centre_on_another_monitor_stays_in_its_layout() {
    let mut koemawm = new();
    koemawm.add_output(OUTPUT_SIZE);
    let mut a = koemawm.open_app_with(300, 200, |_, toplevel| toplevel.set_min_size(1300, 300));
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        koemawm.geometry(&a),
        rect(640, 0, 1300, 720),
        "past the monitor's edge"
    );

    // an arrangement, as a bar's commit asks, and a commit
    koemawm.state.fit_maximized_windows();
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    draw_unasked(&mut koemawm, &mut a, 1300, 720);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), rect(640, 0, 1300, 720));
    assert_eq!(koemawm.window(&a).tile(), Some(RIGHT()));

    koemawm.click(700.0, 360.0);
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(!koemawm.window(&a).is_tiled());
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    assert_eq!(
        at(&koemawm, &a),
        (0, 0, 300, 200),
        "where it floated, on its monitor"
    );
}

/// A maximised window of an Área de Trabalho in Tiling removed stays
/// maximised in the one in Floating it goes to, and unmaximised floats where it did.
#[test]
fn a_maximised_window_of_an_area_removed_floats_where_it_did_once_unmaximised() {
    let mut koemawm = new();
    koemawm.chord(&NEW_WORKSPACE);
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    koemawm.chord(&REMOVE_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(koemawm.window(&b).is_maximized());
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &b), B_FLOATING);
}

/// `r` moved right by `x`.
fn moved(r: Rectangle<i32, Logical>, x: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((r.loc.x + x, r.loc.y).into(), r.size)
}

/// a and then b, in Tiling on the monitor "ext", right of the first one.
fn two_tiled_on_ext(koemawm: &mut Headless) -> (App, App) {
    koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.motion(1500.0, 100.0);
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        (koemawm.geometry(&b), koemawm.geometry(&a)),
        (moved(LEFT(), 1280), moved(RIGHT(), 1280))
    );
    (a, b)
}

/// The layout of a monitor follows it at once when the one left of it is
/// unplugged, and when a new one is plugged in left of it, also once its windows draw again.
#[test]
fn a_layout_follows_its_monitor_when_one_left_of_it_goes_or_comes() {
    let mut koemawm = new();
    let laptop = koemawm.output.clone();
    let (mut a, mut b) = two_tiled_on_ext(&mut koemawm);

    koemawm.state.remove_output(&laptop);
    draw_unasked(&mut koemawm, &mut a, 640, 720);
    draw_unasked(&mut koemawm, &mut b, 640, 720);
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));

    // a monitor never plugged in before, whose name comes first
    koemawm.add_monitor(".", OUTPUT_SIZE);
    draw_unasked(&mut koemawm, &mut a, 640, 720);
    draw_unasked(&mut koemawm, &mut b, 640, 720);
    assert_eq!(
        (koemawm.geometry(&b), koemawm.geometry(&a)),
        (moved(LEFT(), 1280), moved(RIGHT(), 1280))
    );
}

/// The layout of a monitor follows it at once when a saved arrangement, as
/// the Painel de Configurações writes, swaps it with the other.
#[test]
fn a_layout_follows_its_monitor_moved_by_a_saved_arrangement() {
    let mut koemawm = new();
    let (mut a, mut b) = two_tiled_on_ext(&mut koemawm);
    let monitor = |serial: &str, x: i32| {
        format!(
            "[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"{serial}\"\nx = {x}\ny = 0\n"
        )
    };
    let text = format!(
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n[[arrangement]]\n{}{}",
        monitor("0", 1280),
        monitor("ext", 0)
    );
    koemawm.configure("swapped-monitors", &text);
    assert!(
        koemawm.state.config_errors.is_empty(),
        "{:?}",
        koemawm.state.config_errors
    );

    draw_unasked(&mut koemawm, &mut a, 640, 720);
    draw_unasked(&mut koemawm, &mut b, 640, 720);
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));
}

const REMOVE_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, Keycode::new(17 + 8)];

/// The windows of an Área de Trabalho removed join the layout of the one
/// they go to, after its focused window, the minimised one too, and keep their place there
/// when they draw again.
#[test]
fn the_windows_of_an_area_removed_join_the_layout_of_the_one_they_go_to() {
    let mut koemawm = new();
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&NEW_WORKSPACE);
    let (mut c, mut d) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut c, &mut d]);
    let c_window = koemawm.window(&c);
    koemawm.state.minimize_window(&c_window);
    settle(&mut koemawm, &mut [&mut d]);

    koemawm.chord(&REMOVE_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut d]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&d), TOP_RIGHT(), "right after b, focused there");
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    draw_unasked(&mut koemawm, &mut d, 640, 360);
    assert_eq!(koemawm.geometry(&d), TOP_RIGHT(), "a commit keeps it there");

    koemawm.state.unminimize_window(&c_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert!(c_window.is_tiled());
    assert_eq!(Some(koemawm.geometry(&c)), c_window.tile());
    assert_eq!(koemawm.geometry(&b), LEFT());
}

/// The windows of an Área de Trabalho in Tiling removed float in the one in
/// Floating they go to, where and how big they floated, the minimised one too.
#[test]
fn the_windows_of_an_area_removed_float_where_they_floated_in_the_one_they_go_to() {
    let mut koemawm = new();
    koemawm.chord(&NEW_WORKSPACE);
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let a_window = koemawm.window(&a);
    koemawm.state.minimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut b]);

    koemawm.chord(&REMOVE_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &b), B_FLOATING);
    assert!(!koemawm.window(&b).is_tiled());
    draw_unasked(&mut koemawm, &mut b, 400, 250);
    assert_eq!(at(&koemawm, &b), B_FLOATING, "a commit keeps it there");

    koemawm.state.unminimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &a), A_FLOATING);
    assert!(!a_window.is_tiled());
}

/// A window minimised before Tiling is turned on, one that would go in
/// the layout, joins it at the end and comes back into it; with Tiling off again it floats
/// where it did.
#[test]
fn a_window_minimised_before_tiling_is_turned_on_comes_back_into_the_layout() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.place(&a, 50, 60);
    let mut b = koemawm.open_app(400, 250);
    koemawm.place(&b, 500, 300);
    let a_window = koemawm.window(&a);
    koemawm.state.minimize_window(&a_window);

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut b]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    koemawm.state.unminimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(a_window.is_tiled());
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!((at(&koemawm, &a), at(&koemawm, &b)), (A_FLOATING, B_FLOATING));
}

/// A window floating in an Área de Trabalho in Tiling without koemaWM's
/// frame, as an app that draws its own, has the floating border too: straight, outside it,
/// and in what is drawn for it.
#[test]
fn a_floating_window_without_koemawms_frame_has_the_floating_border_too() {
    let mut koemawm = Headless::new();
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.place(&b, 150, 150);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);

    // b, focused, floats back where it was
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let window = koemawm.window(&b);
    assert!(!window.has_frame());
    assert_eq!(koemawm.geometry(&b), rect(150, 150, 300, 200));
    assert_eq!(window.bbox().size, (300 + 4, 200 + 4).into(), "with its border");
    let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    for x in 150 - 2..150 {
        assert_eq!(colour_at(&image, x, 250), FLOATING_COLOUR, "2 wide, at x {x}");
    }
    assert_eq!(
        colour_at(&image, 150 - 1, 150 - 1),
        FLOATING_COLOUR,
        "square at its corner"
    );
    assert_ne!(colour_at(&image, 150, 250), FLOATING_COLOUR, "its content");
}

/// Turning Tiling off on one monitor leaves a layout change waiting on the
/// other one waiting.
#[test]
fn turning_tiling_off_on_one_monitor_leaves_the_wait_on_another_waiting() {
    let mut koemawm = new();
    koemawm.add_output(OUTPUT_SIZE);
    let mut a = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a]);
    // on the second monitor, d drew its new size and c has not yet
    koemawm.motion(1500.0, 100.0);
    let mut c = koemawm.open_app(300, 200);
    koemawm.place(&c, 1330, 60);
    let mut d = koemawm.open_app(400, 250);
    koemawm.place(&d, 1780, 300);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut d]);
    assert_eq!(at(&koemawm, &d), (1780, 300, 400, 250), "waiting for c");

    koemawm.click(100.0, 100.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(at(&koemawm, &d), (1780, 300, 400, 250), "still waiting for c");
    settle(&mut koemawm, &mut [&mut c]);
    assert_eq!(koemawm.geometry(&d), moved(LEFT(), 1280));
}

/// A rectangle shorter than the title bar, as a huge margin leaves, asks
/// the app for a height of 1, never 0: Wayland reads 0 as the app's own choice and X11
/// refuses it.
#[test]
fn a_rectangle_shorter_than_the_title_bar_asks_for_a_height_of_one() {
    let mut koemawm = Headless::new();
    let mut a = koemawm.open_decorated_app(300, 200, None);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a]);
    // as the commands that set the margin will: 10 pixels high are left, less the border
    shown(&mut koemawm).margin = Some(355);
    koemawm.state.fit_maximized_windows();
    koemawm.roundtrip(&mut a.client);
    let asked = *a.client.events.toplevel_sizes.last().unwrap();
    assert_eq!(asked, (1280 - 2 * 355 - 4, 1));
}

/// A window of a layout on a hidden Área de Trabalho that the Koema Shell
/// brings to the one shown, as a single-instance app launched again, leaves its layout and
/// floats there where it floated, and a commit keeps it there.
#[test]
fn a_window_of_a_layout_brought_by_the_koema_shell_leaves_the_layout() {
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
    let mut koemawm = new();
    let (mut shell, _) = koemawm.connect_shell_with_lists();
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&NEW_WORKSPACE);

    // launched again from the bar, as the shell does: a token with no surface of its own
    let activation: xdg_activation_v1::XdgActivationV1 = shell.bind(1);
    activation.get_activation_token(&shell.qh, ()).commit();
    koemawm.roundtrip(&mut shell);
    let token = shell.events.activation_token.take().expect("a token");
    let activation: xdg_activation_v1::XdgActivationV1 = b.client.bind(1);
    activation.activate(token, &b.surface);
    settle(&mut koemawm, &mut [&mut b]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    assert_eq!(at(&koemawm, &b), B_FLOATING);
    assert!(!koemawm.window(&b).is_tiled());
    draw_unasked(&mut koemawm, &mut b, 400, 250);
    assert_eq!(at(&koemawm, &b), B_FLOATING, "a commit keeps it there");

    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 1280, 720), "alone in its layout");
}

/// A window hidden behind the monóculo closed, and another minimised,
/// leave the monóculo on; the minimised one restored takes it, with the focus.
#[test]
fn a_window_hidden_behind_the_monocle_closes_or_is_minimised_and_the_monocle_stays() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let b_window = koemawm.window(&b);
    assert!(b_window.behind_monocle());

    a.toplevel.destroy();
    a.xdg_surface.destroy();
    a.surface.destroy();
    koemawm.roundtrip(&mut a.client);
    koemawm.state.minimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 1280, 720));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));

    koemawm.state.unminimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720), "in monóculo");
    assert!(koemawm.window(&c).behind_monocle());

    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut b, &mut c]);
    assert_eq!((koemawm.geometry(&c), koemawm.geometry(&b)), (LEFT(), RIGHT()));
}

/// `[tiling]` with no gap, margin nor border, as [`new`] sets it, for a file with rules too.
const NO_ROOM: &str = "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n";

/// Opens a 300x200 window of the app `app_id`, with koemaWM's frame when `framed`.
fn open_with_app_id(koemawm: &mut Headless, app_id: &str, framed: bool) -> App {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
    koemawm.open_app_with(300, 200, |client, toplevel| {
        toplevel.set_app_id(app_id.into());
        if framed {
            let manager: ZxdgDecorationManagerV1 = client.bind(1);
            manager.get_toplevel_decoration(toplevel, &client.qh, ());
        }
    })
}

/// A window a `float` rule matches opens floating in an Área de Trabalho
/// in Tiling, centred as one that floats alone, and the layout is not touched; the floating
/// shortcut puts it in the layout and takes it out again.
#[test]
fn a_window_a_float_rule_matches_opens_floating_and_the_shortcut_puts_it_in_the_layout() {
    let mut koemawm = new();
    koemawm.configure(
        "rules-float",
        &format!("{NO_ROOM}[[tiling.rules]]\napp_id = \"calc\"\naction = \"float\"\n"),
    );
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    let heard = b.client.events.xdg_configures.len();

    let mut calc = open_with_app_id(&mut koemawm, "calc", false);

    let window = koemawm.window(&calc);
    let centred = rect(640 - 150, 360 - 100, 300, 200);
    assert!(!window.is_tiled());
    assert_eq!(
        calc.client.events.toplevel_sizes.last(),
        Some(&(0, 0)),
        "its app picks its size"
    );
    assert_eq!(koemawm.geometry(&calc), centred);
    assert_eq!(koemawm.stacking().last(), Some(&window));
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));
    assert_eq!(b.client.events.xdg_configures.len(), heard, "b is told nothing");
    // a still screen
    koemawm.state.redraw_queued = false;
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);

    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut calc]);
    assert!(window.is_tiled());
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut calc]);
    assert!(!window.is_tiled());
    assert_eq!(koemawm.geometry(&calc), centred);
}

/// A window an `ignore` rule matches opens floating without
/// the Tiling border, framed by koemaWM or not, and the floating shortcut does nothing with
/// it; one a `float` rule matches has the floating border.
#[test]
fn a_window_an_ignore_rule_matches_floats_without_the_border_and_the_shortcut_does_nothing() {
    for (app_id, framed) in [
        ("ignored", true),
        ("ignored", false),
        ("floated", true),
        ("floated", false),
    ] {
        let mut koemawm = Headless::new();
        koemawm.configure(
            "rules-ignore",
            "[[tiling.rules]]\napp_id = \"ignored\"\naction = \"ignore\"\n\n\
             [[tiling.rules]]\napp_id = \"floated\"\naction = \"float\"\n",
        );
        let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
        let mut c = open_with_app_id(&mut koemawm, app_id, framed);
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        let window = koemawm.window(&c);
        assert!(!window.is_tiled(), "{app_id}, framed: {framed}");
        assert_eq!(focused(&koemawm), Some(window.clone()));

        let opened = koemawm.geometry(&c);
        let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
        let left = colour_at(&image, opened.loc.x - 1, opened.loc.y + 100);
        match app_id {
            "ignored" => assert!(
                ![FLOATING_COLOUR, UNFOCUSED].contains(&left),
                "framed: {framed}: {left:?}"
            ),
            _ => assert_eq!(left, FLOATING_COLOUR, "framed: {framed}"),
        }
        if !framed {
            // nothing is drawn around it, so nothing more is damaged
            let size = if app_id == "ignored" {
                (300, 200)
            } else {
                (304, 204)
            };
            assert_eq!(window.bbox().size, size.into(), "{app_id}");
        }
        // a still screen
        koemawm.state.redraw_queued = false;
        koemawm.state.fit_maximized_windows();
        assert!(!koemawm.state.redraw_queued);

        koemawm.chord(&TOGGLE_FLOATING);
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        assert_eq!(window.is_tiled(), app_id == "floated", "framed: {framed}");
        if app_id == "ignored" {
            assert_eq!((at(&koemawm, &b), at(&koemawm, &a)), (MAIN_OF_TWO, SECOND_OF_TWO));
            assert_eq!(koemawm.geometry(&c), opened);
        }
    }
}

/// In an Área de Trabalho in Floating the rules change nothing: each window
/// opens where any new one does. Turning Tiling on, the one an `ignore` rule matches stays
/// floating, as does one a `float` rule matches.
#[test]
fn the_rules_change_nothing_in_floating_and_turning_tiling_on_leaves_their_windows_floating() {
    let mut koemawm = new();
    koemawm.configure(
        "rules-floating-area",
        &format!(
            "{NO_ROOM}[[tiling.rules]]\napp_id = \"floated\"\naction = \"float\"\n\n\
             [[tiling.rules]]\napp_id = \"ignored\"\naction = \"ignore\"\n"
        ),
    );
    let mut a = koemawm.open_app(300, 200);
    let mut floated = open_with_app_id(&mut koemawm, "floated", false);
    let mut ignored = open_with_app_id(&mut koemawm, "ignored", false);
    let anywhere = koemawm.geometry(&a);
    assert_eq!(koemawm.geometry(&floated), anywhere);
    assert_eq!(koemawm.geometry(&ignored), anywhere);

    koemawm.chord(&TOGGLE_TILING);
    // the floating ones draw the size they have
    settle(&mut koemawm, &mut [&mut a]);
    koemawm.sync(&mut [&mut floated, &mut ignored]);
    assert!(koemawm.window(&a).is_tiled());
    assert!(!koemawm.window(&floated).is_tiled());
    assert!(!koemawm.window(&ignored).is_tiled());
    assert_eq!(koemawm.geometry(&ignored), anywhere);

    // ignored is focused, the last one opened
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a]);
    koemawm.sync(&mut [&mut floated, &mut ignored]);
    assert!(!koemawm.window(&ignored).is_tiled());
}

/// Rules changed in the file while koemaWM runs are for the windows that
/// open after; the open ones stay as they are. An invalid rule goes to the Faixa de erros and
/// the others are in force.
#[test]
fn changed_rules_are_for_the_windows_that_open_after() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    let mut before = open_with_app_id(&mut koemawm, "calc", false);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut before]);
    assert!(koemawm.window(&before).is_tiled());

    koemawm.configure(
        "rules-changed",
        &format!(
            "{NO_ROOM}[[tiling.rules]]\napp_id = \"calc\"\naction = \"tile\"\n\n\
             [[tiling.rules]]\napp_id = \"calc\"\naction = \"float\"\n"
        ),
    );
    let errors: Vec<_> = koemawm
        .state
        .config_errors
        .iter()
        .map(|e| e.reason.as_str())
        .collect();
    assert_eq!(
        errors,
        ["rules: regra 1: action: precisa ser \"float\" ou \"ignore\""]
    );
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut before]);
    assert!(koemawm.window(&before).is_tiled(), "the open one stays");
    let mut after = open_with_app_id(&mut koemawm, "calc", false);
    assert!(!koemawm.window(&after).is_tiled());

    // without the rule, the window it floated still floats, also across turning Tiling off and on
    koemawm.configure("rules-changed-again", NO_ROOM);
    for _ in 0..2 {
        koemawm.chord(&TOGGLE_TILING);
        // before and after opened in Tiling: floating, their apps pick their size
        settle(&mut koemawm, &mut [&mut a, &mut b]);
        koemawm.sync(&mut [&mut before, &mut after]);
    }
    assert!(!koemawm.window(&after).is_tiled());
    assert!(koemawm.window(&before).is_tiled());
}

/// A first Área de Trabalho shown and a second one hidden.
fn two_areas(koemawm: &mut Headless) {
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
}

/// A window a `workspace` rule matches opens on that hidden Área de
/// Trabalho: the first frame after it opens is the frame before, the Área shown and the focus
/// stay, and its app is not told it is active. Going there, it is in front, focused, where
/// any new window opens.
#[test]
fn a_window_a_rule_sends_to_a_hidden_area_opens_there_unseen_and_unfocused() {
    let mut koemawm = Headless::new();
    koemawm.configure(
        "rules-workspace",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n",
    );
    two_areas(&mut koemawm);
    let a = koemawm.open_app(300, 200);
    // off the place a new window opens at
    koemawm.place(&a, 600, 400);
    let before = render(&mut koemawm, &mut Default::default(), &mut software_renderer());

    let mail = open_with_app_id(&mut koemawm, "mail", false);

    let first = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    assert!(first == before, "the first frame does not show it");
    assert_eq!(workspaces(&koemawm, &koemawm.output), (2, 0));
    assert_eq!(koemawm.stacking(), [koemawm.window(&a)]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    let states = &mail.client.events.toplevel_states;
    assert!(!states.contains(&(Told::Activated as u32)), "{states:?}");

    koemawm.chord(&NEXT_WORKSPACE);
    let window = koemawm.window(&mail);
    assert_eq!(focused(&koemawm), Some(window));
    assert_eq!(koemawm.geometry(&mail), rect(0, 0, 300, 200));
}

/// On a hidden Área de Trabalho in Tiling, a window a `workspace` rule
/// matches enters its layout after the window focused there, also one that asked to be
/// maximised, and one whose rule also says `float` floats; going there, the first ones have
/// their rectangles and the last is centred.
#[test]
fn on_a_hidden_area_in_tiling_the_window_enters_its_layout_or_floats_centred() {
    let mut koemawm = new();
    koemawm.configure(
        "rules-workspace-tiling",
        &format!(
            "{NO_ROOM}[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n\n\
             [[tiling.rules]]\napp_id = \"calc\"\naction = \"float\"\nworkspace = 2\n"
        ),
    );
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    // at the size of its rectangle
    let mut b = koemawm.open_app(1280, 720);
    assert_eq!(at(&koemawm, &b), WHOLE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    let a = koemawm.open_app(300, 200);

    let mut mail = open_with_app_id(&mut koemawm, "mail", false);
    let mut maximised = koemawm.open_app_with(300, 200, |_, toplevel| {
        toplevel.set_app_id("mail".into());
        toplevel.set_maximized();
    });
    let mut calc = open_with_app_id(&mut koemawm, "calc", false);
    assert_eq!(koemawm.stacking(), [koemawm.window(&a)]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));

    koemawm.chord(&NEXT_WORKSPACE);
    // calc was told no size: it keeps its own
    settle(&mut koemawm, &mut [&mut b, &mut mail, &mut maximised]);
    koemawm.sync(&mut [&mut calc]);
    assert!(koemawm.window(&mail).is_tiled());
    assert!(!koemawm.window(&maximised).is_maximized());
    let places = [&b, &mail, &maximised].map(|app| koemawm.geometry(app));
    assert_eq!(places, [LEFT(), TOP_RIGHT(), BOTTOM_RIGHT()]);
    let window = koemawm.window(&calc);
    assert!(!window.is_tiled());
    assert_eq!(koemawm.geometry(&calc), rect(640 - 150, 360 - 100, 300, 200));
    assert_eq!(focused(&koemawm), Some(window), "the last one sent there");
}

const MOVE_TO_PREVIOUS_AREA: [Keycode; 4] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_LEFT];

/// The rule is for the window as it opens; moved to another
/// Área de Trabalho by the shortcut, it stays there whatever it does then.
#[test]
fn a_window_the_rule_opened_elsewhere_and_the_user_moved_stays_where_it_was_put() {
    let mut koemawm = Headless::new();
    koemawm.configure(
        "rules-workspace-moved",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n",
    );
    two_areas(&mut koemawm);
    let mut mail = open_with_app_id(&mut koemawm, "mail", false);
    koemawm.chord(&NEXT_WORKSPACE);
    let window = koemawm.window(&mail);

    koemawm.chord(&MOVE_TO_PREVIOUS_AREA);
    assert_eq!(workspaces(&koemawm, &koemawm.output), (2, 0));
    // what a rule enforced at every event would act on
    koemawm.sync(&mut [&mut mail]);
    mail.toplevel.set_title("Caixa de entrada".into());
    koemawm.redraw(&mut mail, 300, 200);
    koemawm.chord(&NEXT_WORKSPACE);
    assert_eq!(koemawm.stacking(), []);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(koemawm.stacking(), [window]);
}

/// A `workspace` rule naming the Área de Trabalho shown opens the window
/// there as any other, with the focus.
#[test]
fn a_rule_for_the_area_shown_opens_the_window_there_as_any_other() {
    let mut koemawm = Headless::new();
    koemawm.configure(
        "rules-workspace-shown",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 1\n",
    );
    assert!(koemawm.state.config_errors.is_empty());
    two_areas(&mut koemawm);
    let a = koemawm.open_app(300, 200);
    let mail = open_with_app_id(&mut koemawm, "mail", false);
    let window = koemawm.window(&mail);
    assert_eq!(focused(&koemawm), Some(window.clone()));
    assert_eq!(koemawm.stacking(), [koemawm.window(&a), window]);
}

/// A rule for an Área de Trabalho removed since leaves the window on the
/// one shown, and the log is told once.
#[test]
fn a_rule_for_an_area_removed_since_opens_the_window_on_the_one_shown_and_tells_the_log_once() {
    let mut koemawm = Headless::new();
    koemawm.configure(
        "rules-workspace-removed",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n",
    );
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&REMOVE_WORKSPACE);
    assert_eq!(workspaces(&koemawm, &koemawm.output), (1, 0));

    let first = open_with_app_id(&mut koemawm, "mail", false);
    let second = open_with_app_id(&mut koemawm, "mail", false);

    let shown = [koemawm.window(&first), koemawm.window(&second)];
    assert_eq!(koemawm.stacking(), shown);
    assert_eq!(focused(&koemawm), Some(shown[1].clone()));
    assert_eq!(koemawm.state.missing_workspaces_told, [2]);
}

/// A dialog a `workspace` rule matches stays on screen with its window.
#[test]
fn a_dialog_a_rule_sends_elsewhere_stays_with_its_window() {
    let mut koemawm = Headless::new();
    two_areas(&mut koemawm);
    let mut parent = koemawm.open_app(300, 200);
    // for every window opening from now on
    koemawm.configure(
        "rules-workspace-dialog-after",
        "[[tiling.rules]]\ntitle = { contains = \"\" }\nworkspace = 2\n",
    );

    open_child(&mut koemawm, &mut parent, 200, 100);

    assert_eq!(koemawm.stacking().len(), 2);
}

const KEY_U: Keycode = Keycode::new(22 + 8);
const KEY_S: Keycode = Keycode::new(31 + 8);
const STACK_LEFT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_H];
const STACK_UP: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_K];
const STACK_RIGHT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_L];
const UNSTACK: [Keycode; 2] = [KEY_LEFTALT, KEY_U];
const UNSTACK_ALL: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_U];
const STACK_ALL: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_S];

/// `app`'s window is hidden in its Pilha (or behind a monóculo): neither drawn nor clicked.
fn hidden(koemawm: &Headless, app: &App) -> bool {
    koemawm.window(app).behind_monocle()
}

/// How many configures each app heard.
fn heard(apps: [&App; 3]) -> [usize; 3] {
    apps.map(|app| app.client.events.xdg_configures.len())
}

/// Stacked with its neighbour before it in the list, the focused window
/// goes to the neighbour's place, at the end of its Pilha and shown there; the two take one
/// piece, the list has one place less, and the hidden one is asked the piece's size.
#[test]
fn stacking_with_a_neighbour_before_it_takes_the_focused_window_there() {
    let mut koemawm = new();
    // c on the left, b top right, a bottom right
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&FOCUS_DOWN);
    let a_window = koemawm.window(&a);
    assert_eq!(focused(&koemawm), Some(a_window.clone()));

    koemawm.chord(&STACK_UP);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(
        koemawm.geometry(&a),
        RIGHT(),
        "shown in b's place, the whole right now"
    );
    assert_eq!(focused(&koemawm), Some(a_window.clone()));
    assert!(hidden(&koemawm, &b));
    assert!(!hidden(&koemawm, &a) && !hidden(&koemawm, &c));
    assert_eq!(koemawm.window(&b).tile(), Some(RIGHT()));
    // less the Pilha's tab bar, which a window without koemaWM's frame gets above it
    assert_eq!(
        b.client.events.toplevel_sizes.last(),
        Some(&(640, 720 - TITLE_BAR_HEIGHT))
    );

    // the Pilha is b, then a
    koemawm.chord(&UNSTACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    assert_eq!(focused(&koemawm), Some(a_window));
}

/// Stacked with its neighbour after it in the list, the neighbour comes to
/// the focused window's place, at the end of its Pilha, shown there with the focus; with no
/// neighbour in that direction nothing changes.
#[test]
fn stacking_with_a_neighbour_after_it_brings_the_neighbour_to_its_place() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let before = heard([&a, &b, &c]);

    koemawm.chord(&STACK_LEFT);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        heard([&a, &b, &c]),
        before,
        "no neighbour on the left of the main one"
    );
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());

    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());
    assert!(hidden(&koemawm, &c));
    assert_eq!(koemawm.window(&c).tile(), Some(LEFT()));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    // the Pilha is c, then b
    koemawm.chord(&UNSTACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
}

/// A window alone goes to the Pilha beside it whichever way: the focused
/// Pilha takes its neighbour before it, and a focused window joins the Pilha after it.
#[test]
fn a_window_alone_goes_to_the_pilha_beside_it_whichever_way() {
    let mut koemawm = new();
    // c on the left; b and a in a Pilha on the right, a shown with the focus
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&FOCUS_DOWN);
    koemawm.chord(&STACK_UP);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 1280, 720), "c came to the Pilha");
    assert!(hidden(&koemawm, &a) && hidden(&koemawm, &b));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));

    // out again, the one before it in the Pilha is shown; then c first, alone
    koemawm.chord(&UNSTACK);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&a), LEFT());
    assert!(hidden(&koemawm, &b));
    assert_eq!(koemawm.geometry(&c), RIGHT());
    koemawm.chord(&MOVE_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());

    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 1280, 720), "c joined the Pilha");
    assert!(hidden(&koemawm, &a) && hidden(&koemawm, &b));

    // the Pilha is b, a, then c
    koemawm.chord(&UNSTACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&c), BOTTOM_RIGHT());
}

/// In the grid and the Pilha para ultrawide the focused window goes to its
/// neighbour's place also when the neighbour comes after it in the list.
#[test]
fn in_the_grid_and_the_ultrawide_the_focused_window_goes_to_the_neighbour_after_it_too() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    for _ in 0..6 {
        koemawm.chord(&NEXT_LAYOUT);
    }
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Grid));
    assert_eq!(koemawm.geometry(&c), LEFT());

    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        koemawm.geometry(&c),
        LEFT(),
        "c shown in b's place, now the first"
    );
    assert!(hidden(&koemawm, &b));
    assert_eq!(koemawm.geometry(&a), RIGHT());

    // b, c and a; in the Pilha para ultrawide b in the middle, c on the left, a on the right
    koemawm.chord(&UNSTACK_ALL);
    koemawm.chord(&PREVIOUS_LAYOUT);
    koemawm.chord(&FOCUS_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::UltrawideVerticalStack));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(hidden(&koemawm, &c));
    // two places: the main one, the Pilha, on the right
    assert_eq!(koemawm.geometry(&b), RIGHT());
    assert_eq!(koemawm.geometry(&a), LEFT());
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
}

/// A window hidden in its Pilha is neither drawn nor under the pointer nor
/// clicked, even where the one shown, smaller than the piece, leaves room.
#[test]
fn a_window_hidden_in_its_pilha_is_neither_drawn_nor_clicked() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    let mut c = koemawm.open_app_with(300, 200, |_, toplevel| toplevel.set_max_size(400, 300));
    koemawm.chord(&TOGGLE_TILING);
    koemawm.chord(&MOVE_RIGHT);
    draw(&mut koemawm, &mut a, None, RED);
    draw(&mut koemawm, &mut c, None, BLUE);
    assert_eq!(koemawm.geometry(&a), LEFT());

    koemawm.chord(&STACK_LEFT);
    draw(&mut koemawm, &mut a, None, RED);
    draw(&mut koemawm, &mut c, None, BLUE);

    assert_eq!(
        koemawm.geometry(&c),
        rect(440, 194, 400, 300 + TITLE_BAR_HEIGHT),
        "centred in the piece, with the Pilha's tab bar above it"
    );
    assert_eq!(
        koemawm.geometry(&a),
        rect(0, 0, 1280, 720),
        "the piece's size, unseen"
    );
    // below the tab bar, which goes across the piece
    let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    assert_ne!(red_at(&image, 20, 60), 255, "a is not drawn");
    koemawm.motion(20.0, 60.0);
    koemawm.roundtrip(&mut a.client);
    assert_eq!(a.client.events.pointer_focus, None, "nor under the pointer");
    koemawm.click(20.0, 60.0);
    assert_ne!(focused(&koemawm), Some(koemawm.window(&a)), "nor clicked");
}

/// Unstacking gives the focused window a place of its own right after its
/// Pilha; a window alone stays.
#[test]
fn unstacking_gives_the_focused_window_a_place_right_after_its_pilha() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());

    koemawm.chord(&UNSTACK);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT(), "shown again");
    assert!(!hidden(&koemawm, &c));
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT(), "right after the Pilha");
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    let before = heard([&a, &b, &c]);
    koemawm.chord(&UNSTACK);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(heard([&a, &b, &c]), before, "alone, it stays");

    // out of the middle of c, b and a: the one before it is shown
    koemawm.chord(&STACK_ALL);
    koemawm.chord(&UNSTACK);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert!(hidden(&koemawm, &a));
    assert_eq!(koemawm.geometry(&b), RIGHT());
}

/// Unstacking all gives each window of each Pilha of the Área de Trabalho
/// a place of its own, in the order they were in, the focus staying.
#[test]
fn unstacking_all_gives_each_window_of_each_pilha_its_place_in_order() {
    let mut koemawm = new();
    let mut apps: Vec<App> = (0..4).map(|_| koemawm.open_app(300, 200)).collect();
    koemawm.chord(&TOGGLE_TILING);
    koemawm.chord(&NEXT_LAYOUT);
    // in columns: d, c, b and a, d with the focus
    let [a, b, c, d] = &mut apps[..] else {
        unreachable!()
    };
    settle(&mut koemawm, &mut [a, b, c, d]);
    assert_eq!(koemawm.geometry(d), rect(0, 0, 320, 720));
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&STACK_LEFT);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [a, b, c, d]);
    assert_eq!(koemawm.geometry(c), LEFT());
    assert_eq!(koemawm.geometry(a), RIGHT());
    assert!(hidden(&koemawm, d) && hidden(&koemawm, b));

    koemawm.chord(&UNSTACK_ALL);
    settle(&mut koemawm, &mut [a, b, c, d]);
    for (x, app) in [(0, &*d), (320, c), (640, b), (960, a)] {
        assert_eq!(koemawm.geometry(app), rect(x, 0, 320, 720));
        assert!(!hidden(&koemawm, app));
    }
    assert_eq!(focused(&koemawm), Some(koemawm.window(a)));
}

/// Stacking all puts the windows of the layout in one Pilha, in the order
/// of the list, the focused one shown; a minimised one keeps its own place.
#[test]
fn stacking_all_puts_the_windows_of_the_layout_in_one_pilha_in_order() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    let a_window = koemawm.window(&a);
    koemawm.state.minimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut b, &mut c]);
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.chord(&STACK_ALL);
    settle(&mut koemawm, &mut [&mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    assert!(hidden(&koemawm, &c));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.state.unminimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT(), "in its own place");

    koemawm.chord(&FOCUS_LEFT);
    koemawm.chord(&UNSTACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
}

/// The resizes stay with the places of the list: a Pilha takes those of
/// its place, and resizing it resizes the windows hidden in it too.
#[test]
fn the_resizes_stay_with_the_places_of_the_list() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&NEXT_LAYOUT);
    koemawm.chord(&GROW_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), rect(0, 0, 451, 720));

    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        koemawm.geometry(&c),
        rect(0, 0, 665, 720),
        "the first place keeps its resize"
    );
    let piece = koemawm.geometry(&a);
    assert_eq!(piece, rect(665, 0, 615, 720));
    assert_eq!(koemawm.window(&b).tile(), Some(piece));

    koemawm.chord(&SHRINK_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let piece = koemawm.geometry(&a);
    assert_eq!(piece, rect(690, 0, 590, 720));
    assert_eq!(koemawm.window(&b).tile(), Some(piece));
    assert_eq!(
        b.client.events.toplevel_sizes.last(),
        Some(&(590, 720 - TITLE_BAR_HEIGHT)),
        "less the Pilha's tab bar"
    );
}

/// Stacking is a layout change that shows once every window it resized
/// drew its new size: until then the window to hide is still drawn where it was.
#[test]
fn stacking_shows_once_the_windows_drew_their_new_size() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&FOCUS_DOWN);

    koemawm.chord(&STACK_UP);
    settle(&mut koemawm, &mut [&mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT());
    assert!(!hidden(&koemawm, &b), "still drawn");
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());

    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(koemawm.geometry(&a), RIGHT());
    assert!(hidden(&koemawm, &b));
}

/// Turning Tiling off takes the Pilhas apart, each window back where it
/// floated and drawn; turned on again, each has a place of its own.
#[test]
fn turning_tiling_off_takes_the_pilhas_apart() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &a), WHOLE);
    assert!(hidden(&koemawm, &b));

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(at(&koemawm, &a), A_FLOATING);
    assert_eq!(at(&koemawm, &b), B_FLOATING);
    assert!(!hidden(&koemawm, &a) && !hidden(&koemawm, &b));
    assert!(!koemawm.window(&b).is_tiled());

    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(koemawm.geometry(&a), LEFT());
    assert_eq!(koemawm.geometry(&b), RIGHT());
    assert!(!hidden(&koemawm, &b));
}

/// With a Pilha, a still screen asks for no redraw and nothing of the
/// apps, the hidden one's included.
#[test]
fn a_still_screen_with_a_pilha_asks_for_no_redraw() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(hidden(&koemawm, &c));
    koemawm.state.redraw_queued = false;
    let before = heard([&a, &b, &c]);

    // what runs on every commit of a bar
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(heard([&a, &b, &c]), before);
}

/// The monóculo stays on through stacking, on the window
/// shown; a window hidden in a Pilha that gets the focus, as from the Barra de Tarefas, is
/// shown there instead, and takes the monóculo.
#[test]
fn the_monocle_and_the_focus_go_to_the_window_shown_in_the_pilha() {
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
    let mut koemawm = new();
    let (mut shell, _) = koemawm.connect_shell_with_lists();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&MONOCLE);
    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(at(&koemawm, &b), WHOLE, "b in monóculo");
    assert!(hidden(&koemawm, &c) && hidden(&koemawm, &a));

    let activation: xdg_activation_v1::XdgActivationV1 = shell.bind(1);
    activation.get_activation_token(&shell.qh, ()).commit();
    koemawm.roundtrip(&mut shell);
    let token = shell.events.activation_token.take().expect("a token");
    let activation: xdg_activation_v1::XdgActivationV1 = c.client.bind(1);
    activation.activate(token, &c.surface);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    assert!(!hidden(&koemawm, &c));
    assert_eq!(at(&koemawm, &c), WHOLE);
    assert!(hidden(&koemawm, &b));
}

/// A window of a Pilha that closes leaves the others in its place: a hidden
/// one just goes, the shown one leaves the one before it shown, and a Pilha left with one
/// window is a window as any other. The focus never rests on a hidden window: with the Pilha
/// the only place, minimising the shown one shows another of it, with the focus.
#[test]
fn a_window_of_a_pilha_closing_leaves_the_others_in_its_place() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let mut d = koemawm.open_app(300, 200);
    // c, d, b and a in one Pilha, d shown
    koemawm.chord(&STACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), WHOLE);

    let d_window = koemawm.window(&d);
    koemawm.state.minimize_window(&d_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let shown = focused(&koemawm).expect("a window of the Pilha has the focus");
    assert!(!shown.behind_monocle());
    assert_eq!(
        koemawm.state.space.element_geometry(&shown),
        Some(rect(0, 0, 1280, 720))
    );
    koemawm.state.unminimize_window(&d_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), WHOLE);
    assert!(!hidden(&koemawm, &d));

    for app in [&mut a, &mut b] {
        app.toplevel.destroy();
        app.xdg_surface.destroy();
        app.surface.destroy();
        koemawm.roundtrip(&mut app.client);
    }
    settle(&mut koemawm, &mut [&mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), WHOLE);
    assert!(hidden(&koemawm, &c));

    d.toplevel.destroy();
    d.xdg_surface.destroy();
    d.surface.destroy();
    koemawm.roundtrip(&mut d.client);
    settle(&mut koemawm, &mut [&mut c]);
    assert_eq!(at(&koemawm, &c), WHOLE, "c, before d in the Pilha, shown");
    assert!(!hidden(&koemawm, &c));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    let before = c.client.events.xdg_configures.len();
    koemawm.chord(&UNSTACK);
    koemawm.sync(&mut [&mut c]);
    assert_eq!(
        c.client.events.xdg_configures.len(),
        before,
        "a window as any other"
    );
}

const KEY_A: Keycode = Keycode::new(30 + 8);
const KEY_LEFTBRACE: Keycode = Keycode::new(26 + 8);
const KEY_RIGHTBRACE: Keycode = Keycode::new(27 + 8);
const STACK_NEXT: [Keycode; 2] = [KEY_LEFTALT, KEY_RIGHTBRACE];
const STACK_PREVIOUS: [Keycode; 2] = [KEY_LEFTALT, KEY_LEFTBRACE];
const STACK_MOVE_NEXT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHTBRACE];
const STACK_MOVE_PREVIOUS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFTBRACE];
const STACK_NEW_WINDOWS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_A];

/// `window` is the one shown of its Pilha, over the whole usable area, with the focus.
fn shown_whole_with_focus(koemawm: &Headless, window: &WindowElement) -> bool {
    !window.behind_monocle()
        && koemawm.state.space.element_geometry(window) == Some(rect(0, 0, 1280, 720))
        && focused(koemawm).as_ref() == Some(window)
}

/// The three of [`three_in_tiling`], b then in c's Pilha, shown there on the left with the
/// focus, c hidden; a on the right.
fn pilha_and_a(koemawm: &mut Headless) -> (App, App, App) {
    pilha_and_a_on(koemawm, 0)
}

/// As [`pilha_and_a`], on the monitor `x` pixels right of the first.
fn pilha_and_a_on(koemawm: &mut Headless, x: i32) -> (App, App, App) {
    let (mut a, mut b, mut c) = three_in_tiling(koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&STACK_LEFT);
    settle(koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), moved(LEFT(), x));
    assert_eq!(koemawm.geometry(&a), moved(RIGHT(), x));
    assert!(hidden(koemawm, &c) && !hidden(koemawm, &b));
    assert_eq!(focused(koemawm), Some(koemawm.window(&b)));
    (a, b, c)
}

/// Mod+] and Mod+[ show the next and the previous window of the focused
/// Pilha, going round, each with the focus; with a window alone nothing changes.
#[test]
fn the_next_and_the_previous_window_of_the_pilha_are_shown_going_round() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let before = heard([&a, &b, &c]);
    koemawm.chord(&STACK_NEXT);
    koemawm.chord(&STACK_PREVIOUS);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(heard([&a, &b, &c]), before, "c alone");
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));

    // c, b and a in one Pilha, c shown
    koemawm.chord(&STACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let [a, b, c] = [&a, &b, &c].map(|app| koemawm.window(app));
    assert!(shown_whole_with_focus(&koemawm, &c));
    for (chord, window) in [
        (STACK_NEXT, &b),
        (STACK_NEXT, &a),
        (STACK_NEXT, &c),
        (STACK_PREVIOUS, &a),
        (STACK_PREVIOUS, &b),
    ] {
        koemawm.chord(&chord);
        assert!(shown_whole_with_focus(&koemawm, window));
        let others = [&a, &b, &c].into_iter().filter(|w| *w != window);
        assert!(others.into_iter().all(|w| w.behind_monocle()));
    }
}

/// Mod+Shift+] and Mod+Shift+[ swap the shown window with the next or the
/// previous one of its Pilha, and it stays shown with the focus; at either end nothing changes.
#[test]
fn reordering_swaps_the_shown_window_with_its_neighbour_in_the_pilha() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    // c, b and a, c shown
    koemawm.chord(&STACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let c_window = koemawm.window(&c);

    koemawm.chord(&STACK_MOVE_PREVIOUS);
    koemawm.chord(&STACK_MOVE_NEXT);
    assert!(shown_whole_with_focus(&koemawm, &c_window));
    koemawm.chord(&STACK_MOVE_NEXT);
    koemawm.chord(&STACK_MOVE_NEXT);
    assert!(shown_whole_with_focus(&koemawm, &c_window));

    // b, a, c
    koemawm.chord(&UNSTACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&c), BOTTOM_RIGHT());
}

/// With Mod+Ctrl+A an Área's new windows join the focused Pilha, shown there
/// with the focus; another Área has its own mode, off at first, and the Área keeps its own
/// across Áreas; turned off, a new window takes a place of its own again.
#[test]
fn in_the_mode_that_stacks_new_windows_a_new_one_joins_the_focused_pilha() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    koemawm.chord(&STACK_NEW_WINDOWS);
    // at the size it is asked, less the Pilha's tab bar
    let mut c = koemawm.open_app(640, 720 - TITLE_BAR_HEIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT(), "in b's place");
    assert!(hidden(&koemawm, &b) && !hidden(&koemawm, &c));
    assert_eq!(koemawm.geometry(&a), RIGHT());
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));

    koemawm.chord(&NEW_WORKSPACE);
    let (mut d, mut e) = two_settled_in_tiling(&mut koemawm);
    let mut f = koemawm.open_app(640, 360);
    settle(&mut koemawm, &mut [&mut d, &mut e, &mut f]);
    assert_eq!(koemawm.geometry(&f), TOP_RIGHT(), "a place of its own there");
    assert!(!hidden(&koemawm, &e));

    koemawm.chord(&PREVIOUS_WORKSPACE);
    let mut g = koemawm.open_app(640, 720 - TITLE_BAR_HEIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut g]);
    assert_eq!(koemawm.geometry(&g), LEFT(), "the mode kept");
    assert!(hidden(&koemawm, &c) && hidden(&koemawm, &b));

    koemawm.chord(&STACK_NEW_WINDOWS);
    let mut h = koemawm.open_app(640, 360);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut g, &mut h]);
    assert_eq!(koemawm.geometry(&g), LEFT());
    assert_eq!(koemawm.geometry(&h), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
}

/// A new window takes a place of its own right after the focused Pilha,
/// not in it.
#[test]
fn a_new_window_takes_a_place_of_its_own_right_after_the_focused_pilha() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    let mut d = koemawm.open_app(640, 360);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert!(hidden(&koemawm, &c) && !hidden(&koemawm, &b));
    assert_eq!(koemawm.geometry(&d), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
}

/// Closing the shown window of a Pilha shows the one before it there, which
/// gets the focus, rather than the window taking the next place of the list.
#[test]
fn closing_the_shown_window_shows_the_one_before_it_in_the_pilha_with_the_focus() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    b.toplevel.destroy();
    b.xdg_surface.destroy();
    b.surface.destroy();
    koemawm.roundtrip(&mut b.client);
    settle(&mut koemawm, &mut [&mut a, &mut c]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert!(!hidden(&koemawm, &c));
    assert_eq!(koemawm.geometry(&a), RIGHT());
}

/// The focus and move shortcuts take a Pilha for one place: the focus goes
/// to its shown window, and moving takes the whole Pilha.
#[test]
fn focus_and_move_take_the_pilha_for_one_place() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.chord(&MOVE_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&a), LEFT());
    assert_eq!(koemawm.geometry(&b), RIGHT());
    assert!(hidden(&koemawm, &c));
    assert_eq!(koemawm.window(&c).tile(), Some(RIGHT()), "c went along");
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
}

/// A window dragged by its title bar and dropped on another swaps the two
/// places, with their Pilhas whole.
#[test]
fn a_drop_on_another_window_swaps_the_places_with_their_pilhas() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    let mut c = koemawm.open_decorated_app(300, 200, None);
    // c goes to b's Pilha, shown in its place
    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(at(&koemawm, &c), MAIN_OF_TWO);
    assert!(hidden(&koemawm, &b));
    // on c's tab, the second of the Pilha's tab bar: a press on b's would show b
    let title = |(x, y, ..): (i32, i32, i32, i32)| (f64::from(x) + 400.0, f64::from(y) + 16.0);

    drag(&mut koemawm, title(MAIN_OF_TWO), title(SECOND_OF_TWO), 1000);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!((at(&koemawm, &c), at(&koemawm, &a)), (SECOND_OF_TWO, MAIN_OF_TWO));
    assert!(hidden(&koemawm, &b));
    assert_eq!(
        koemawm.window(&b).tile(),
        koemawm.window(&c).tile(),
        "b went along"
    );

    drag(&mut koemawm, title(MAIN_OF_TWO), title(SECOND_OF_TWO), 2000);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!((at(&koemawm, &c), at(&koemawm, &a)), (MAIN_OF_TWO, SECOND_OF_TWO));
    assert_eq!(koemawm.window(&b).tile(), koemawm.window(&c).tile());
}

/// In monóculo, a Pilha takes the whole area, its hidden windows too, and
/// its next and previous windows are shown there in turn.
#[test]
fn in_monocle_the_pilha_takes_the_area_and_goes_round_still() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let [a, b, c] = [&a, &b, &c].map(|app| koemawm.window(app));
    assert!(shown_whole_with_focus(&koemawm, &b));
    assert_eq!(c.tile(), Some(rect(0, 0, 1280, 720)));

    koemawm.chord(&STACK_NEXT);
    assert!(shown_whole_with_focus(&koemawm, &c));
    assert!(b.behind_monocle() && a.behind_monocle());
    koemawm.chord(&STACK_PREVIOUS);
    assert!(shown_whole_with_focus(&koemawm, &b));
    assert!(c.behind_monocle() && a.behind_monocle());
}

/// Maximised or in tela cheia, the shown window of a Pilha
/// leaves its place to the others of the layout, and comes back to its Pilha after.
#[test]
fn the_shown_window_maximised_or_in_tela_cheia_comes_back_to_its_pilha() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    let b_window = koemawm.window(&b);
    for fullscreen in [false, true] {
        match fullscreen {
            false => koemawm.chord(&[KEY_LEFTALT, KEY_UP]),
            true => b.toplevel.set_fullscreen(None),
        }
        // b's request goes out first
        settle(&mut koemawm, &mut [&mut b, &mut a, &mut c]);
        assert_eq!(at(&koemawm, &b), WHOLE);
        assert_eq!(at(&koemawm, &a), WHOLE, "alone in the layout meanwhile");
        assert!(hidden(&koemawm, &c));

        match fullscreen {
            false => koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]),
            true => b.toplevel.unset_fullscreen(),
        }
        // b's request goes out first
        settle(&mut koemawm, &mut [&mut b, &mut a, &mut c]);
        assert_eq!(koemawm.geometry(&b), LEFT());
        assert_eq!(koemawm.geometry(&a), RIGHT());
        assert!(hidden(&koemawm, &c) && !hidden(&koemawm, &b));
        assert_eq!(koemawm.window(&c).tile(), Some(LEFT()));
        assert_eq!(focused(&koemawm), Some(b_window.clone()));
    }
}

/// Minimising the shown window of a Pilha shows the one before it there,
/// with the focus, rather than the next place of the list; while away the minimised one is
/// neither asked a size nor waited for; back, it is in the same Pilha: hidden when it comes
/// back without the focus, shown when with it.
#[test]
fn a_minimised_window_of_a_pilha_leaves_the_one_before_it_shown_and_comes_back_to_it() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    // a joins the Pilha too: c, b and a, a shown; d after it
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let mut d = koemawm.open_app(640, 720);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(koemawm.geometry(&a), LEFT());
    assert_eq!(koemawm.geometry(&d), RIGHT());
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));

    let a_window = koemawm.window(&a);
    koemawm.state.minimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut b, &mut c, &mut d]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c));
    assert_eq!(koemawm.geometry(&d), RIGHT());

    // a change of the Pilha's piece shows without a word from a
    koemawm.roundtrip(&mut a.client);
    let heard = a.client.events.xdg_configures.len();
    koemawm.chord(&GROW_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut b, &mut c, &mut d]);
    assert!(koemawm.geometry(&b).size.w > 640, "shown at once");
    koemawm.roundtrip(&mut a.client);
    assert_eq!(a.client.events.xdg_configures.len(), heard);

    // back at its app's own request, which is not granted the focus
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
    let activation: xdg_activation_v1::XdgActivationV1 = a.client.bind(1);
    activation.get_activation_token(&a.client.qh, ()).commit();
    koemawm.roundtrip(&mut a.client);
    let token = a.client.events.activation_token.take().expect("a token");
    activation.activate(token, &a.surface);
    koemawm.roundtrip(&mut a.client);
    assert!(!koemawm.state.is_minimized(&a_window));
    assert!(hidden(&koemawm, &a), "never drawn over b");
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert!(hidden(&koemawm, &a) && !hidden(&koemawm, &b));
    assert_eq!(a_window.tile(), koemawm.window(&b).tile());
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    koemawm.state.minimize_window(&a_window);
    koemawm.state.unminimize_window(&a_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(focused(&koemawm), Some(a_window.clone()));
    assert_eq!(Some(koemawm.geometry(&a)), koemawm.window(&b).tile());
    assert!(!hidden(&koemawm, &a) && hidden(&koemawm, &b));
}

/// Sent to another Área, the shown window of a Pilha goes alone, to a place
/// of its own there; the one before it in the Pilha is shown and focused when its Área shows
/// again, though another hidden one was in front.
#[test]
fn a_window_of_a_pilha_sent_to_another_area_goes_alone_to_a_place_of_its_own() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&NEW_WORKSPACE);
    let mut e = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut e]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    // c, b and a in one Pilha; going round, c is shown again with a right behind it
    koemawm.chord(&STACK_ALL);
    for _ in 0..3 {
        koemawm.chord(&STACK_NEXT);
    }
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(shown_whole_with_focus(&koemawm, &koemawm.window(&c)));

    koemawm.chord(&MOVE_TO_NEXT_AREA);
    settle(&mut koemawm, &mut [&mut c, &mut e]);
    assert_eq!(koemawm.geometry(&e), LEFT());
    assert_eq!(koemawm.geometry(&c), RIGHT(), "a place of its own");
    assert!(!hidden(&koemawm, &c));

    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    // c was first: the one after it
    assert!(shown_whole_with_focus(&koemawm, &koemawm.window(&b)));
    assert!(hidden(&koemawm, &a));
}

/// Sent to another monitor, the shown window of a Pilha goes alone, into the
/// layout there in a place of its own, and the one before it is shown in the Pilha.
#[test]
fn a_window_of_a_pilha_sent_to_another_monitor_goes_alone() {
    let mut koemawm = new();
    koemawm.add_output(OUTPUT_SIZE);
    koemawm.motion(1500.0, 100.0);
    let mut e = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut e]);
    koemawm.motion(100.0, 100.0);
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);

    koemawm.chord(&TO_RIGHT_MONITOR);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut e]);
    assert_eq!(koemawm.geometry(&e), rect(1280, 0, 640, 720));
    assert_eq!(koemawm.geometry(&b), rect(1920, 0, 640, 720));
    assert!(!hidden(&koemawm, &b) && !hidden(&koemawm, &c));
    assert_eq!(koemawm.geometry(&c), LEFT(), "c, alone now, shown");
    assert_eq!(koemawm.geometry(&a), RIGHT());
}

/// Mod+F takes a window of a Pilha out of it and of the layout, the one
/// before it shown instead; again, the window goes back into the layout in a place of its own.
#[test]
fn toggling_floating_takes_a_window_out_of_its_pilha_and_back_to_a_place_of_its_own() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(!koemawm.window(&b).is_tiled());
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert!(!hidden(&koemawm, &c));
    assert_eq!(koemawm.geometry(&a), RIGHT());

    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert_eq!(koemawm.geometry(&b), TOP_RIGHT(), "after c, in front");
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    assert!(!hidden(&koemawm, &b) && !hidden(&koemawm, &c));
}

/// The Pilhas of an Área de Trabalho removed go whole into the layout of the
/// one its windows go to, as the list is kept.
#[test]
fn the_pilhas_of_an_area_removed_go_whole_to_the_one_its_windows_go_to() {
    let mut koemawm = new();
    let (mut a, mut b) = two_settled_in_tiling(&mut koemawm);
    koemawm.chord(&NEW_WORKSPACE);
    let (mut c, mut d) = two_settled_in_tiling(&mut koemawm);
    // c comes to d's Pilha, shown
    koemawm.chord(&STACK_RIGHT);
    settle(&mut koemawm, &mut [&mut c, &mut d]);
    assert!(shown_whole_with_focus(&koemawm, &koemawm.window(&c)));

    koemawm.chord(&REMOVE_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&c), TOP_RIGHT(), "right after b, focused there");
    assert!(hidden(&koemawm, &d));
    assert_eq!(koemawm.window(&d).tile(), Some(TOP_RIGHT()));
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());

    koemawm.chord(&STACK_NEXT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&d)));
    assert!(!hidden(&koemawm, &d) && hidden(&koemawm, &c));
}

/// A Pilha goes with its Área de Trabalho when its monitor is unplugged, to
/// another monitor or kept with none, and comes back with it whole.
#[test]
fn a_pilha_stays_whole_through_its_monitor_unplugged_and_plugged_back() {
    let mut koemawm = new();
    let ext = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.motion(1500.0, 100.0);
    let (mut a, mut b, mut c) = pilha_and_a_on(&mut koemawm, 1280);

    koemawm.state.remove_output(&ext);
    koemawm.motion(100.0, 100.0);
    koemawm.chord(&NEXT_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert!(hidden(&koemawm, &c) && !hidden(&koemawm, &b));
    assert_eq!(koemawm.window(&c).tile(), Some(LEFT()));
    assert_eq!(koemawm.geometry(&a), RIGHT());

    let ext = koemawm.add_monitor("ext", OUTPUT_SIZE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), moved(LEFT(), 1280));
    assert!(hidden(&koemawm, &c) && !hidden(&koemawm, &b));
    assert_eq!(koemawm.geometry(&a), moved(RIGHT(), 1280));

    // with no monitor at all
    let first = koemawm.output.clone();
    koemawm.state.remove_output(&first);
    koemawm.state.remove_output(&ext);
    koemawm.add_monitor("ext", OUTPUT_SIZE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert!(hidden(&koemawm, &c) && !hidden(&koemawm, &b));
    koemawm.click(100.0, 100.0);
    koemawm.chord(&STACK_NEXT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    assert!(!hidden(&koemawm, &c) && hidden(&koemawm, &b));
}

/// The Barra de Tarefas activating a window hidden in a Pilha shows it there,
/// with the focus.
#[test]
fn the_barra_de_tarefas_activating_a_hidden_window_of_a_pilha_shows_it() {
    use wayland_client::protocol::wl_seat::WlSeat;
    let mut koemawm = new();
    let mut list = koemawm.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    c.toplevel.set_title("C".into());
    c.surface.commit();
    koemawm.roundtrip(&mut c.client);
    koemawm.roundtrip(&mut list);

    list.toplevel("C").handle.activate(&seat);
    koemawm.roundtrip(&mut list);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert!(!hidden(&koemawm, &c) && hidden(&koemawm, &b));
}

/// With every window of a Pilha minimised, the first one back is shown in
/// its place, also without the focus.
#[test]
fn the_first_window_of_a_pilha_all_minimised_to_come_back_is_shown() {
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    let (b_window, c_window) = (koemawm.window(&b), koemawm.window(&c));
    koemawm.state.minimize_window(&b_window);
    koemawm.state.minimize_window(&c_window);
    settle(&mut koemawm, &mut [&mut a]);
    assert_eq!(at(&koemawm, &a), WHOLE);

    // at its app's own request, which is not granted the focus
    let activation: xdg_activation_v1::XdgActivationV1 = b.client.bind(1);
    activation.get_activation_token(&b.client.qh, ()).commit();
    koemawm.roundtrip(&mut b.client);
    let token = b.client.events.activation_token.take().expect("a token");
    activation.activate(token, &b.surface);
    settle(&mut koemawm, &mut [&mut b, &mut a]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert!(!hidden(&koemawm, &b));
    assert_eq!(koemawm.geometry(&a), RIGHT());

    koemawm.state.unminimize_window(&c_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT(), "in the same Pilha");
    assert!(hidden(&koemawm, &b));
}

/// The shown window of a Pilha minimised without the focus, as from the
/// Barra de Tarefas, leaves the one before it shown there all the same.
#[test]
fn a_shown_window_minimised_without_the_focus_leaves_the_one_before_it_shown() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    let b_window = koemawm.window(&b);
    koemawm.state.minimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut a, &mut c]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert!(!hidden(&koemawm, &c));
    assert_eq!(koemawm.geometry(&a), RIGHT());

    koemawm.state.unminimize_window(&b_window);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert!(hidden(&koemawm, &c));
}

/// With the shown window of a Pilha maximised, another of it that gets the
/// focus is shown in the Pilha's place, and the maximised one stays so, drawn, until it comes
/// back to the Pilha.
#[test]
fn a_window_of_a_pilha_focused_while_the_shown_one_is_maximised_takes_the_place() {
    use wayland_client::protocol::wl_seat::WlSeat;
    let mut koemawm = new();
    let mut list = koemawm.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    for (app, title) in [(&mut b, "B"), (&mut c, "C")] {
        app.toplevel.set_title(title.into());
        app.surface.commit();
        koemawm.roundtrip(&mut app.client);
    }
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.roundtrip(&mut list);

    list.toplevel("C").handle.activate(&seat);
    koemawm.roundtrip(&mut list);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());
    assert!(!hidden(&koemawm, &c));
    assert_eq!(at(&koemawm, &b), WHOLE, "maximised still");
    assert!(koemawm.window(&b).is_maximized() && !hidden(&koemawm, &b));
    assert_eq!(koemawm.geometry(&a), RIGHT());

    list.toplevel("B").handle.activate(&seat);
    koemawm.roundtrip(&mut list);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c));
    assert_eq!(koemawm.window(&c).tile(), Some(LEFT()));
}

/// Two framed windows in Tiling at the defaults of `[tiling]` and a third in the main one's
/// Pilha: b then c, c shown on the left with the focus; a on the right.
fn framed_pilha(koemawm: &mut Headless) -> (App, App, App) {
    let (mut a, mut b) = two_framed_in_tiling(koemawm);
    let mut c = koemawm.open_decorated_app(300, 200, None);
    koemawm.chord(&STACK_LEFT);
    settle(koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(at(koemawm, &c), MAIN_OF_TWO);
    assert!(hidden(koemawm, &b));
    (a, b, c)
}

/// The tab bar of [`framed_pilha`] is 624 wide from (10, 10): less its three buttons, its two
/// tabs are 243 wide each. A point on b's tab and one on c's, left of their titles.
const B_TAB: (i32, i32) = (14, 26);
const C_TAB: (i32, i32) = (10 + 243 + 4, 26);
/// The minimise, maximise and close buttons of that bar.
const TAB_BAR_BUTTONS: [(f64, f64); 3] = [(519.0, 26.0), (565.0, 26.0), (611.0, 26.0)];

fn point((x, y): (i32, i32)) -> (f64, f64) {
    (f64::from(x), f64::from(y))
}

/// A Pilha of two windows has a tab bar in the title bar's place, the shown
/// window's tab in the colour of `[tiling]`, inside the border of the layout; it goes away when
/// the Pilha is one window again.
#[test]
fn a_pilha_of_two_has_a_tab_bar_with_the_shown_windows_tab_in_the_files_colour() {
    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    let [a_window, b_window, c_window] = [&a, &b, &c].map(|app| koemawm.window(app));
    assert!(c_window.has_tab_bar() && b_window.has_tab_bar() && !a_window.has_tab_bar());
    let mut renderer = software_renderer();
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);

    assert_eq!(
        colour_at(&image, C_TAB.0, C_TAB.1),
        ACTIVE,
        "tab_active, by default"
    );
    assert_ne!(
        colour_at(&image, B_TAB.0, B_TAB.1),
        ACTIVE,
        "the hidden window's tab"
    );
    // the border goes round the bar and the window together
    for (x, y) in [(9, 26), (9, 360), (300, 9), (634, 26)] {
        assert_eq!(colour_at(&image, x, y), ACTIVE, "the border at ({x}, {y})");
    }
    assert_eq!(at(&koemawm, &c), MAIN_OF_TWO, "the bar as high as the title bar");

    koemawm.configure("tab-colour", "[tiling]\ntab_active = \"#ff0000\"\n");
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    let red = [255, 0, 0, 255];
    assert_eq!(colour_at(&image, C_TAB.0, C_TAB.1), red, "the file's colour");

    koemawm.chord(&UNSTACK);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(
        ![a_window, b_window, c_window]
            .iter()
            .any(WindowElement::has_tab_bar)
    );
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert!(
        (0..OUTPUT_SIZE.0).all(|x| colour_at(&image, x, 26) != red),
        "no tab left on the title bars"
    );
}

/// A click on a tab shows its window, with the focus; a notch of the wheel
/// over the bar shows the next or the previous one, focused or not, and elsewhere the wheel
/// is the app's.
#[test]
fn a_click_on_a_tab_shows_its_window_and_the_wheel_over_the_bar_goes_round_the_pilha() {
    use smithay::{backend::input::Axis, input::pointer::AxisFrame};
    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    let (b_tab, c_tab) = (point(B_TAB), point(C_TAB));

    koemawm.click_at_time(b_tab.0, b_tab.1, 1000);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c));
    assert_eq!(at(&koemawm, &b), MAIN_OF_TWO);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    assert!(!koemawm.window(&b).is_maximized());

    let wheel = |koemawm: &mut Headless, turn: i32| {
        koemawm
            .state
            .pointer_axis(AxisFrame::new(time()).v120(Axis::Vertical, turn));
    };
    koemawm.motion(c_tab.0, c_tab.1);
    wheel(&mut koemawm, 120);
    assert!(!hidden(&koemawm, &c) && hidden(&koemawm, &b), "the next one");
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    wheel(&mut koemawm, -120);
    assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c), "the one before");
    wheel(&mut koemawm, 60);
    assert!(!hidden(&koemawm, &b), "half a notch");
    wheel(&mut koemawm, 60);
    assert!(!hidden(&koemawm, &c), "the other half");

    // with the focus elsewhere
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    wheel(&mut koemawm, 120);
    assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c));
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));

    // over the content, and over a title bar with no tabs
    for (x, y) in [(300.0, 300.0), (900.0, 26.0)] {
        koemawm.motion(x, y);
        wheel(&mut koemawm, 120);
        assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c), "at ({x}, {y})");
    }
}

/// The buttons of the tab bar minimise, maximise and close the shown
/// window; with one window left in the piece, the bar is gone.
#[test]
fn the_buttons_of_the_tab_bar_are_for_the_shown_window() {
    let [minimise, maximise, close] = TAB_BAR_BUTTONS;

    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    let [b_window, c_window] = [&b, &c].map(|app| koemawm.window(app));
    koemawm.click_at_time(minimise.0, minimise.1, 1000);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.state.space.element_location(&c_window), None, "minimised");
    assert!(!hidden(&koemawm, &b));
    assert_eq!(at(&koemawm, &b), MAIN_OF_TWO);
    assert!(!b_window.has_tab_bar(), "alone in its piece");

    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    koemawm.click_at_time(maximise.0, maximise.1, 1000);
    settle(&mut koemawm, &mut [&mut c, &mut a, &mut b]);
    assert!(koemawm.window(&c).is_maximized() && !koemawm.window(&b).is_maximized());
    assert!(!koemawm.window(&c).has_tab_bar());

    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    koemawm.click_at_time(close.0, close.1, 1000);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(c.client.events.close_requested);
    assert!(!a.client.events.close_requested && !b.client.events.close_requested);
}

/// Two quick clicks on a tab maximise its window, shown by the first; a
/// tab dragged takes its window, shown, and the Pilha with it, as a title bar does.
#[test]
fn two_clicks_on_a_tab_maximise_its_window_and_a_drag_takes_the_pilha() {
    let b_tab = point(B_TAB);
    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    koemawm.click_at_time(b_tab.0, b_tab.1, 1000);
    koemawm.click_at_time(b_tab.0, b_tab.1, 1100);
    settle(&mut koemawm, &mut [&mut b, &mut a, &mut c]);
    assert!(koemawm.window(&b).is_maximized() && !koemawm.window(&c).is_maximized());

    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    let on_a = (f64::from(SECOND_OF_TWO.0) + 100.0, 26.0);
    drag(&mut koemawm, b_tab, on_a, 1000);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!((at(&koemawm, &b), at(&koemawm, &a)), (SECOND_OF_TWO, MAIN_OF_TWO));
    assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c));
    assert_eq!(
        koemawm.window(&c).tile(),
        koemawm.window(&b).tile(),
        "c went along"
    );
}

/// A new title of a window of the Pilha, hidden too, draws the bar again
/// and nothing else; the pointer going from tab to tab draws nothing, nor does a still screen.
#[test]
fn a_new_title_draws_the_tab_bar_again_and_nothing_else() {
    use koemawm::render::BackgroundEffects;
    use smithay::backend::{
        allocator::Fourcc,
        renderer::{Bind, Offscreen, damage::OutputDamageTracker, gles::GlesTexture},
    };
    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    let mut renderer = software_renderer();
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(&koemawm.output);
    let mut effects = BackgroundEffects::default();
    let mut drawn = |koemawm: &mut Headless| {
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        effects
            .draw(
                &mut koemawm.state,
                &koemawm.output,
                &mut renderer,
                &mut framebuffer,
                &mut damage_tracker,
                1,
            )
            .unwrap()
    };

    assert!(drawn(&mut koemawm).is_some());
    assert!(drawn(&mut koemawm).is_none(), "a still screen");
    koemawm.state.redraw_queued = false;
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued, "nor is a redraw asked");
    let (b_tab, c_tab) = (point(B_TAB), point(C_TAB));
    koemawm.motion(b_tab.0, b_tab.1);
    koemawm.motion(c_tab.0, c_tab.1);
    assert!(drawn(&mut koemawm).is_none(), "the pointer from tab to tab");
    koemawm.chord(&STACK_MOVE_PREVIOUS);
    assert!(drawn(&mut koemawm).is_some(), "the tabs change places");
    koemawm.chord(&STACK_MOVE_NEXT);
    assert!(drawn(&mut koemawm).is_some());

    b.toplevel.set_title("Outro título".into());
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    let damage = drawn(&mut koemawm).expect("the hidden window's new title");
    assert!(!damage.is_empty());
    for part in damage {
        let (right, bottom) = (part.loc.x + part.size.w, part.loc.y + part.size.h);
        assert!(
            part.loc.x >= 10 && part.loc.y >= 10 && right <= 634 && bottom <= 10 + TITLE_BAR_HEIGHT,
            "{part:?} is not in the bar"
        );
    }
    assert!(drawn(&mut koemawm).is_none());
}

/// A window without koemaWM's frame has the tab bar above it in a Pilha,
/// its height taken from the size it is asked, and gets it back when it is alone again.
#[test]
fn a_window_without_koemawms_frame_has_the_tab_bar_above_it_in_a_pilha() {
    let mut koemawm = new();
    // the Pilha is c then b, b shown on the left
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    let [a_window, b_window, c_window] = [&a, &b, &c].map(|app| koemawm.window(app));
    assert!(b_window.has_tab_bar() && c_window.has_tab_bar() && !a_window.has_tab_bar());
    let below_the_bar = Some(&(640, 720 - TITLE_BAR_HEIGHT));
    assert_eq!(b.client.events.toplevel_sizes.last(), below_the_bar);
    assert_eq!(c.client.events.toplevel_sizes.last(), below_the_bar);
    assert_eq!(a.client.events.toplevel_sizes.last(), Some(&(640, 720)));

    // the bar is 640 wide: two tabs of 251
    let mut renderer = software_renderer();
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, 251 + 4, 16), ACTIVE, "b's tab");
    assert_ne!(colour_at(&image, 4, 16), ACTIVE, "c's tab");
    assert_ne!(
        colour_at(&image, 640 + 4, 16),
        colour_at(&image, 4, 16),
        "a has no bar"
    );

    koemawm.click_at_time(100.0, 16.0, 1000);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(
        !hidden(&koemawm, &c) && hidden(&koemawm, &b),
        "a click on c's tab"
    );
    assert_eq!(koemawm.geometry(&c), LEFT());

    koemawm.chord(&UNSTACK);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    for (app, window) in [(&a, &a_window), (&b, &b_window), (&c, &c_window)] {
        assert!(!window.has_tab_bar());
        let tile = window.tile().unwrap().size;
        assert_eq!(app.client.events.toplevel_sizes.last(), Some(&(tile.w, tile.h)));
        assert_eq!(koemawm.geometry(app).size, tile);
    }
}

/// The documented example: the primary 45 % wide, a column of two, the rest.
const LEITURA: &str = "[[column]]\nkind = \"primary\"\nwidth = 45\n\n[[column]]\nkind = \"secondary\"\nwindows = 2\n\n\
                       [[column]]\nkind = \"rest\"\n";
/// A window, then the primary as wide as each of the others, then the rest.
const MEIO: &str =
    "[[column]]\nkind = \"secondary\"\n\n[[column]]\nkind = \"primary\"\n\n[[column]]\nkind = \"rest\"\n";

/// Configures koemaWM with no gap, margin nor border, `extra` in its `[tiling]`, and only
/// `layouts`, each a file and its text, in `layouts/`.
fn with_layouts(koemawm: &mut Headless, name: &str, extra: &str, layouts: &[(&str, &str)]) {
    let dir = common::config_dir(name);
    let folder = dir.join("layouts");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for (file, text) in layouts {
        std::fs::write(folder.join(file), text).unwrap();
    }
    koemawm.configure(
        name,
        &format!("[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n{extra}"),
    );
}

fn layout_name(koemawm: &Headless) -> Option<String> {
    layout(koemawm).map(|layout| layout.name().to_owned())
}

/// Four windows opened a, b, c, d, in Tiling: d is the main one and has the focus.
fn four_in_tiling(koemawm: &mut Headless) -> [App; 4] {
    let mut apps = [0; 4].map(|_| koemawm.open_app(300, 200));
    koemawm.chord(&TOGGLE_TILING);
    let [a, b, c, d] = &mut apps;
    settle(koemawm, &mut [a, b, c, d]);
    apps
}

/// Where d, c, b and a of [`four_in_tiling`] are in [`LEITURA`]: the primary 45 % of 1280
/// wide, the secondary and the rest sharing what is left.
const IN_LEITURA: [(i32, i32, i32, i32); 4] = [
    (0, 0, 576, 720),
    (576, 0, 352, 360),
    (576, 360, 352, 360),
    (928, 0, 352, 720),
];

/// Each valid file of `layouts/` is one more layout, named after the file,
/// after the seven in the next layout's shortcut, in the order of the names, both ways; the
/// file's name may be `default_layout`. Its windows go to their places once they drew their
/// new size, as in any layout.
#[test]
fn a_layout_of_the_folder_comes_after_the_seven_and_may_be_the_default() {
    let mut koemawm = new();
    let layouts = [("meio.toml", MEIO), ("leitura.toml", LEITURA)];
    with_layouts(
        &mut koemawm,
        "custom-cycle",
        "default_layout = \"leitura\"\n",
        &layouts,
    );
    assert_eq!(koemawm.state.config_errors, vec![]);
    let [mut a, mut b, mut c, mut d] = four_in_tiling(&mut koemawm);
    assert_eq!(layout_name(&koemawm).as_deref(), Some("leitura"));
    assert_eq!([&d, &c, &b, &a].map(|app| at(&koemawm, app)), IN_LEITURA);

    let mut names = vec![];
    for keys in [
        &NEXT_LAYOUT[..],
        &NEXT_LAYOUT,
        &PREVIOUS_LAYOUT,
        &PREVIOUS_LAYOUT,
        &PREVIOUS_LAYOUT,
    ] {
        koemawm.chord(keys);
        names.push(layout_name(&koemawm).unwrap());
    }
    assert_eq!(names, ["meio", "bsp", "meio", "leitura", "grid"]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    let in_grid = at(&koemawm, &d);

    koemawm.chord(&NEXT_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(at(&koemawm, &d), in_grid, "d did not draw its new size yet");
    settle(&mut koemawm, &mut [&mut d]);
    assert_eq!([&d, &c, &b, &a].map(|app| at(&koemawm, app)), IN_LEITURA);
}

/// A file of `layouts/` that is not valid, or named as one of the seven, is
/// no layout and is an error of the Faixa de erros with its file and why; a `default_layout`
/// naming no layout is an error too, and the one in force stays.
#[test]
fn an_invalid_layout_file_and_a_builtins_name_are_errors_with_the_file() {
    let mut koemawm = new();
    let layouts = [
        ("grid.toml", LEITURA),
        ("ruim.toml", "[[column]]\nkind = \"rest\"\n"),
        ("leitura.toml", LEITURA),
    ];
    with_layouts(
        &mut koemawm,
        "custom-invalid",
        "default_layout = \"ruim\"\n",
        &layouts,
    );
    let errors: Vec<_> = (koemawm.state.config_errors.iter())
        .map(|e| {
            let file = e.file.file_name().unwrap().to_str().unwrap().to_owned();
            (file, e.line, e.reason.clone())
        })
        .collect();
    let error = |file: &str, line, reason: &str| (file.to_owned(), line, reason.to_owned());
    assert_eq!(
        errors,
        [
            error(
                "grid.toml",
                None,
                "o nome do arquivo é o de um layout embutido; dê outro nome a ele"
            ),
            error(
                "ruim.toml",
                None,
                "um layout precisa de exatamente uma coluna com kind = \"primary\""
            ),
            error(
                "koemawm.toml",
                Some(5),
                "default_layout: não há layout com este nome na pasta layouts/"
            ),
        ]
    );
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Bsp), "the one in force");
    koemawm.chord(&PREVIOUS_LAYOUT);
    assert_eq!(layout_name(&koemawm).as_deref(), Some("leitura"));
    koemawm.chord(&PREVIOUS_LAYOUT);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Grid), "only the one grid");
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
}

/// A file of `layouts/` changed holds at once; made invalid or taken away,
/// every Área de Trabalho that had its layout, shown or not, takes `default_layout`, and a
/// `default_layout` naming it is an error that keeps the one in force.
#[test]
fn a_layout_file_changed_holds_at_once_and_one_gone_leaves_its_areas_the_default() {
    let mut koemawm = new();
    let name = "custom-reload";
    let columns = "default_layout = \"columns\"\n";
    with_layouts(&mut koemawm, name, columns, &[("leitura.toml", LEITURA)]);
    let [mut a, mut b, mut c, mut d] = four_in_tiling(&mut koemawm);
    koemawm.chord(&PREVIOUS_LAYOUT);
    koemawm.chord(&PREVIOUS_LAYOUT);
    assert_eq!(layout_name(&koemawm).as_deref(), Some("leitura"));

    let quarter = LEITURA.replace("45", "25");
    with_layouts(&mut koemawm, name, columns, &[("leitura.toml", &quarter)]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 320, 720));
    assert_eq!(at(&koemawm, &c), (320, 0, 480, 360));

    // made invalid while another Área shows
    koemawm.chord(&NEW_WORKSPACE);
    let invalid = "[[column]]\nkind = \"primary\"\n";
    with_layouts(&mut koemawm, name, columns, &[("leitura.toml", invalid)]);
    assert_eq!(koemawm.state.config_errors.len(), 1);
    assert!(
        koemawm.state.config_errors[0]
            .file
            .ends_with("layouts/leitura.toml")
    );
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns));
    assert_eq!(at(&koemawm, &c), (320, 0, 320, 720));

    // valid again, and then taken away
    with_layouts(&mut koemawm, name, columns, &[("leitura.toml", LEITURA)]);
    koemawm.chord(&PREVIOUS_LAYOUT);
    koemawm.chord(&PREVIOUS_LAYOUT);
    assert_eq!(layout_name(&koemawm).as_deref(), Some("leitura"));
    with_layouts(&mut koemawm, name, columns, &[]);
    assert_eq!(koemawm.state.config_errors, vec![]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns));

    // the default itself gone
    with_layouts(&mut koemawm, name, "default_layout = \"leitura\"\n", &[]);
    assert_eq!(koemawm.state.config_errors.len(), 1);
    assert!(
        koemawm.state.config_errors[0]
            .reason
            .starts_with("default_layout: ")
    );
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Columns), "the one in force");

    // the default's own file made invalid: an error of the file and one of the key, and the
    // Área on it and a new one take the BSP
    let leitura = "default_layout = \"leitura\"\n";
    with_layouts(&mut koemawm, name, leitura, &[("leitura.toml", LEITURA)]);
    assert_eq!(koemawm.state.config_errors, vec![]);
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(layout_name(&koemawm).as_deref(), Some("leitura"));
    with_layouts(&mut koemawm, name, leitura, &[("leitura.toml", invalid)]);
    let files: Vec<_> = (koemawm.state.config_errors.iter())
        .map(|e| e.file.file_name().unwrap().to_owned())
        .collect();
    assert_eq!(files, ["leitura.toml", "koemawm.toml"]);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Bsp));
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    assert_eq!(layout(&koemawm), Some(TilingLayout::Bsp));
}

/// In a layout of `layouts/` the focus goes across to the first window of
/// the column beside and up and down in the column; the resize across moves the primary
/// column's width from any window (note 01, §2.4), the one up and down nothing; the mouse drags
/// the primary column's divide only; monóculo and floating hold as in any layout.
#[test]
fn in_a_layout_of_the_folder_the_keys_and_the_mouse_move_only_the_primary_columns_width() {
    let mut koemawm = new();
    let leitura = "default_layout = \"leitura\"\n";
    with_layouts(&mut koemawm, "custom-keys", leitura, &[("leitura.toml", LEITURA)]);
    let [mut a, mut b, mut c, mut d] = four_in_tiling(&mut koemawm);
    let window = |koemawm: &Headless, app: &App| Some(koemawm.window(app));

    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), window(&koemawm, &c));
    koemawm.chord(&FOCUS_DOWN);
    assert_eq!(focused(&koemawm), window(&koemawm, &b));
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), window(&koemawm, &a));
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), window(&koemawm, &c), "the first of the column");
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), window(&koemawm, &d));

    koemawm.chord(&GROW_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 601, 720));
    assert_eq!(at(&koemawm, &a), (940, 0, 340, 720));
    // from the rest, as from the primary
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&GROW_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 626, 720));
    koemawm.chord(&SHRINK_HORIZONTALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 601, 720));
    let placed = [&a, &b, &c, &d].map(|app| at(&koemawm, app));
    koemawm.chord(&FOCUS_LEFT);
    koemawm.chord(&GROW_VERTICALLY);
    koemawm.chord(&SHRINK_VERTICALLY);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(
        [&a, &b, &c, &d].map(|app| at(&koemawm, app)),
        placed,
        "nothing up and down"
    );

    // on d, by its right edge: the primary's divide
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (590.0, 400.0), (690.0, 400.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 701, 720));
    assert_eq!(at(&koemawm, &c), (701, 0, 289, 360));
    // on c, nearer its bottom edge, below which nothing moves: the primary's divide, left of it
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (900.0, 350.0), (850.0, 350.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 651, 720));
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (900.0, 350.0), (950.0, 350.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 701, 720));
    // on a, by its left edge: the secondary's and the rest's divide does not move
    let placed = [&a, &b, &c, &d].map(|app| at(&koemawm, app));
    koemawm.modifier_drag(koemawm::BTN_RIGHT, (1000.0, 400.0), (1100.0, 400.0));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!([&a, &b, &c, &d].map(|app| at(&koemawm, app)), placed);

    koemawm.chord(&FOCUS_LEFT);
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), window(&koemawm, &d));
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut d]);
    assert_eq!(koemawm.window(&d).tile(), Some(rect(0, 0, 1280, 720)));
    koemawm.chord(&MONOCLE);
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    // three: the primary and the secondary, the primary as resized
    assert_eq!(at(&koemawm, &c), (0, 0, 701, 720));
    assert_eq!(at(&koemawm, &b), (701, 0, 579, 360));
    assert_eq!(at(&koemawm, &a), (701, 360, 579, 360));
}

/// In a layout of `layouts/` the divide of the primary column, in the gap,
/// takes the pointer's shape and moves with it; the others neither.
#[test]
fn in_a_layout_of_the_folder_only_the_primary_columns_divide_is_dragged_in_the_gap() {
    use smithay::input::pointer::{CursorIcon, CursorImageStatus};
    let mut koemawm = new();
    let leitura = "default_layout = \"leitura\"\n";
    with_layouts(&mut koemawm, "custom-gap", leitura, &[("leitura.toml", LEITURA)]);
    let [mut a, mut b, mut c, mut d] = four_in_tiling(&mut koemawm);
    let gap = "[tiling]\ndefault_layout = \"leitura\"\ngap = 20\nmargin = 0\nborder_width = 0\n";
    koemawm.configure("custom-gap", gap);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 566, 720));
    let normal = koemawm.state.cursor.current();

    // between the secondary and the rest
    koemawm.motion(928.0, 200.0);
    assert_eq!(koemawm.state.cursor.current(), normal);
    let placed = [&a, &b, &c, &d].map(|app| at(&koemawm, app));
    drag(&mut koemawm, (928.0, 200.0), (1028.0, 200.0), 0);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!([&a, &b, &c, &d].map(|app| at(&koemawm, app)), placed);

    // between the primary and the secondary
    koemawm.motion(576.0, 200.0);
    assert_eq!(
        koemawm.state.cursor.current(),
        CursorImageStatus::Named(CursorIcon::ColResize)
    );
    drag(&mut koemawm, (576.0, 200.0), (626.0, 200.0), 0);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert_eq!(at(&koemawm, &d), (0, 0, 616, 720));
    assert_eq!(at(&koemawm, &c), (636, 0, 307, 350));
}

/// A window a `float` rule matches opens floating even in the mode that
/// stacks new windows, the focused Pilha left as it was; put in the layout with Mod+F it takes
/// a place of its own, and is stacked as any other.
#[test]
fn a_window_a_float_rule_matches_joins_no_pilha_as_it_opens_and_is_stacked_once_in_the_layout() {
    let mut koemawm = new();
    koemawm.configure(
        "rules-float-pilha",
        &format!("{NO_ROOM}[[tiling.rules]]\napp_id = \"calc\"\naction = \"float\"\n"),
    );
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    koemawm.chord(&STACK_NEW_WINDOWS);

    let mut calc = open_with_app_id(&mut koemawm, "calc", false);
    let window = koemawm.window(&calc);
    assert!(!window.is_tiled());
    assert_eq!(koemawm.geometry(&calc), rect(640 - 150, 360 - 100, 300, 200));
    assert!(
        !hidden(&koemawm, &b) && hidden(&koemawm, &c),
        "the Pilha as it was"
    );
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));

    // after b, the layout's window in front: a place of its own between it and a
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut calc]);
    assert!(window.is_tiled() && !window.has_tab_bar());
    assert_eq!(koemawm.geometry(&calc), TOP_RIGHT());
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c));

    // with b, its neighbour on the left, it goes to b's Pilha, shown there
    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut calc]);
    assert_eq!(koemawm.geometry(&calc), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());
    assert!(hidden(&koemawm, &b) && hidden(&koemawm, &c) && !hidden(&koemawm, &calc));
    assert_eq!(focused(&koemawm), Some(window.clone()));
    koemawm.chord(&STACK_NEXT);
    assert!(!hidden(&koemawm, &c), "after calc, round to the first");
}

/// A window a `workspace` rule sends to a hidden Área de Trabalho whose
/// focused window is shown in a Pilha takes a place of its own there, right after the Pilha,
/// even in the mode that stacks new windows; the Pilha stays whole with its window shown.
#[test]
fn a_window_a_rule_sends_to_an_area_whose_focused_window_is_in_a_pilha_takes_a_place_of_its_own() {
    let mut koemawm = new();
    koemawm.configure(
        "rules-workspace-pilha",
        &format!("{NO_ROOM}[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n"),
    );
    koemawm.chord(&NEW_WORKSPACE);
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    koemawm.chord(&STACK_NEW_WINDOWS);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    let first = koemawm.open_app(300, 200);

    let mut mail = open_with_app_id(&mut koemawm, "mail", false);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&first)));

    koemawm.chord(&NEXT_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut mail]);
    let window = koemawm.window(&mail);
    assert!(window.is_tiled() && !window.behind_monocle() && !window.has_tab_bar());
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&mail), TOP_RIGHT(), "right after the Pilha");
    assert_eq!(koemawm.geometry(&a), BOTTOM_RIGHT());
    assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c), "the Pilha whole");
    assert!(koemawm.window(&b).has_tab_bar());
    assert_eq!(focused(&koemawm), Some(window));
}

const STACK_DOWN: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_J];

/// In a layout of `layouts/` stacking goes by its neighbours: the first
/// window of the secondary column, stacked left, goes to the primary's Pilha; the Pilha takes
/// the primary column, goes round in its place, and the focus goes from it to the first window
/// of the column beside; stacked down, the window below comes to the focused one's Pilha.
#[test]
fn in_a_layout_of_the_folder_stacking_and_going_round_follow_its_neighbours() {
    let mut koemawm = new();
    let leitura = "default_layout = \"leitura\"\n";
    with_layouts(
        &mut koemawm,
        "custom-pilha",
        leitura,
        &[("leitura.toml", LEITURA)],
    );
    let [mut a, mut b, mut c, mut d] = four_in_tiling(&mut koemawm);
    let [a_window, b_window, c_window, d_window] = [&a, &b, &c, &d].map(|app| koemawm.window(app));
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(c_window.clone()), "the secondary's first");

    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    // three places: the primary with the Pilha, and the secondary with b and a
    let primary = koemawm.geometry(&c);
    assert_eq!(primary.loc, (0, 0).into());
    assert_eq!(primary.size.h, 720);
    assert_eq!(d_window.tile(), Some(primary), "d hidden in the same piece");
    assert!(hidden(&koemawm, &d) && !hidden(&koemawm, &c));
    let (top, bottom) = (koemawm.geometry(&b), koemawm.geometry(&a));
    assert_eq!(
        (top.loc.x, top.loc.y, bottom.loc.x),
        (primary.size.w, 0, primary.size.w)
    );
    assert_eq!(bottom.loc.y, 360);

    koemawm.chord(&STACK_NEXT);
    assert!(!d_window.behind_monocle() && c_window.behind_monocle());
    assert_eq!(koemawm.state.space.element_geometry(&d_window), Some(primary));
    assert_eq!(focused(&koemawm), Some(d_window.clone()));
    koemawm.chord(&STACK_PREVIOUS);
    assert_eq!(focused(&koemawm), Some(c_window.clone()));
    assert!(hidden(&koemawm, &d));

    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(
        focused(&koemawm),
        Some(b_window.clone()),
        "the column beside's first"
    );
    koemawm.chord(&STACK_DOWN);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    // two Pilhas, the second in b's place, a shown there with the focus
    assert!(hidden(&koemawm, &b) && !hidden(&koemawm, &a));
    assert_eq!(focused(&koemawm), Some(a_window.clone()));
    let second = koemawm.geometry(&a);
    assert_eq!(b_window.tile(), Some(second));
    assert_eq!(
        (second.loc.x, second.loc.y, second.size.h),
        (koemawm.geometry(&c).size.w, 0, 720)
    );
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), Some(c_window));

    // from the rest column, the neighbour on the left is the secondary's first, c, where BSP
    // would give b
    let mut koemawm = new();
    with_layouts(
        &mut koemawm,
        "custom-pilha-rest",
        leitura,
        &[("leitura.toml", LEITURA)],
    );
    let [mut a, mut b, mut c, mut d] = four_in_tiling(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    assert!(hidden(&koemawm, &c) && !hidden(&koemawm, &a) && !hidden(&koemawm, &b));
    let piece = koemawm.geometry(&a);
    assert_eq!(koemawm.window(&c).tile(), Some(piece));
    assert_eq!(piece.loc.y, 0, "the secondary's top");
    assert_eq!(koemawm.geometry(&b).loc, (piece.loc.x, 360).into());
}

/// Going through the layouts, the seven and those of `layouts/`, keeps each
/// Pilha whole with the window shown in it, through each layout change's wait.
#[test]
fn changing_the_layout_keeps_the_pilhas_and_the_window_each_shows() {
    let mut koemawm = new();
    with_layouts(&mut koemawm, "custom-pilhas", "", &[("leitura.toml", LEITURA)]);
    let [mut a, mut b, mut c, mut d] = four_in_tiling(&mut koemawm);
    // d, c, b, a: c and d in one Pilha with d shown, b and a in another with b shown
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&STACK_LEFT);
    koemawm.chord(&STACK_NEXT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    koemawm.chord(&FOCUS_RIGHT);
    koemawm.chord(&STACK_DOWN);
    koemawm.chord(&STACK_PREVIOUS);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
    let [a_window, b_window, c_window, d_window] = [&a, &b, &c, &d].map(|app| koemawm.window(app));
    let check = |koemawm: &Headless, name: &str| {
        assert!(
            [&d_window, &b_window]
                .iter()
                .all(|w| !w.behind_monocle() && w.has_tab_bar()),
            "{name}: d and b shown"
        );
        assert!(
            [&c_window, &a_window].iter().all(|w| w.behind_monocle()),
            "{name}: c and a hidden"
        );
        assert_eq!(c_window.tile(), d_window.tile(), "{name}");
        assert_eq!(a_window.tile(), b_window.tile(), "{name}");
        assert_ne!(b_window.tile(), d_window.tile(), "{name}");
        assert_eq!(
            koemawm.state.space.element_geometry(&d_window),
            d_window.tile(),
            "{name}"
        );
    };
    check(&koemawm, "bsp");

    let mut names = vec![];
    for _ in 0..8 {
        koemawm.chord(&NEXT_LAYOUT);
        let name = layout_name(&koemawm).unwrap();
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut d]);
        check(&koemawm, &name);
        names.push(name);
    }
    assert_eq!(names.last().map(String::as_str), Some("bsp"));
    assert!(names.contains(&"leitura".to_owned()));
}

/// c and a in one Pilha, c shown but a in front of it in the stacking order, and f floating
/// with the focus in front of both; from a, b and c of [`three_in_tiling`], b closed while not
/// focused. The window right behind f is a, hidden.
fn hidden_behind_floating(koemawm: &mut Headless, name: &str, extra: &str) -> (App, App, App) {
    koemawm.configure(name, &format!("{NO_ROOM}{extra}"));
    let (mut a, mut b, mut c) = three_in_tiling(koemawm);
    // c, b and a in one Pilha; a, then b shown and focused, so in front
    koemawm.chord(&STACK_ALL);
    koemawm.chord(&STACK_PREVIOUS);
    koemawm.chord(&STACK_PREVIOUS);
    settle(koemawm, &mut [&mut a, &mut b, &mut c]);
    let mut f = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_FLOATING);
    settle(koemawm, &mut [&mut a, &mut b, &mut c]);
    // its app picks its size again
    koemawm.sync(&mut [&mut f]);
    koemawm.redraw(&mut f, 300, 200);
    // c, before b in the Pilha, is shown in its stead
    b.toplevel.destroy();
    b.surface.destroy();
    koemawm.roundtrip(&mut b.client);
    settle(koemawm, &mut [&mut a, &mut c]);
    let [a_window, c_window, f_window] = [&a, &c, &f].map(|app| koemawm.window(app));
    assert!(!c_window.behind_monocle() && a_window.behind_monocle());
    let stacking = koemawm.stacking();
    assert_eq!(
        stacking[stacking.len() - 3..],
        [c_window, a_window, f_window.clone()]
    );
    assert_eq!(focused(koemawm), Some(f_window));
    (a, c, f)
}

/// After f of [`hidden_behind_floating`] left: c, shown in its Pilha, has the focus, and a is
/// still hidden.
fn c_shown_with_the_focus(koemawm: &mut Headless, a: &mut App, c: &mut App) {
    settle(koemawm, &mut [a, c]);
    let [a_window, c_window] = [&*a, &*c].map(|app| koemawm.window(app));
    assert_eq!(focused(koemawm), Some(c_window.clone()));
    assert!(!c_window.behind_monocle() && a_window.behind_monocle());
}

/// The focused window closing with no window taking
/// its place in a layout gives the focus to the front window in sight, never to one hidden in
/// a Pilha.
#[test]
fn a_window_closing_gives_the_focus_to_no_window_hidden_in_a_pilha() {
    let mut koemawm = new();
    let (mut a, mut c, mut f) = hidden_behind_floating(&mut koemawm, "front-closing", "");
    f.toplevel.destroy();
    f.surface.destroy();
    koemawm.roundtrip(&mut f.client);
    c_shown_with_the_focus(&mut koemawm, &mut a, &mut c);
}

/// So does the focused window minimised.
#[test]
fn a_window_minimised_gives_the_focus_to_no_window_hidden_in_a_pilha() {
    let mut koemawm = new();
    let (mut a, mut c, f) = hidden_behind_floating(&mut koemawm, "front-minimising", "");
    let f_window = koemawm.window(&f);
    koemawm.state.minimize_window(&f_window);
    c_shown_with_the_focus(&mut koemawm, &mut a, &mut c);
}

/// So does the focused window sent to another Área de
/// Trabalho without going along.
#[test]
fn a_window_sent_away_gives_the_focus_to_no_window_hidden_in_a_pilha() {
    let mut koemawm = new();
    let send = "[shortcuts]\nsend_window_to_next_workspace = \"Mod+Ctrl+Shift+Down\"\n";
    let (mut a, mut c, f) = hidden_behind_floating(&mut koemawm, "front-sending", send);
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&f)));
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_DOWN]);
    assert_eq!(workspaces(&koemawm, &koemawm.output), (2, 0));
    c_shown_with_the_focus(&mut koemawm, &mut a, &mut c);
}

/// And so does the Área de Trabalho shown again after
/// the window focused there closed while it was hidden.
#[test]
fn an_area_whose_focused_window_closed_while_hidden_focuses_no_window_hidden_in_a_pilha() {
    let mut koemawm = new();
    let (mut a, mut c, mut f) = hidden_behind_floating(&mut koemawm, "front-showing", "");
    koemawm.chord(&NEW_WORKSPACE);
    f.toplevel.destroy();
    f.surface.destroy();
    koemawm.roundtrip(&mut f.client);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    c_shown_with_the_focus(&mut koemawm, &mut a, &mut c);
}

/// A window a `workspace` rule sends to a hidden Área
/// de Trabalho while a Painel has the keyboard leaves the keyboard to the Painel, and the window
/// it gives it back to still looks active; the Painel gone, that window has the keyboard.
#[test]
fn a_window_a_rule_sends_elsewhere_while_a_painel_has_the_keyboard_leaves_it_there() {
    use wayland_client::protocol::wl_seat;
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
    };
    let mut koemawm = Headless::new();
    koemawm.configure(
        "rules-workspace-painel",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n",
    );
    two_areas(&mut koemawm);
    let mut a = koemawm.open_app(300, 200);
    let mut shell = koemawm.connect_shell();
    let seat: wl_seat::WlSeat = shell.bind(9);
    seat.get_keyboard(&shell.qh, ());
    let panel = open_panel(
        &mut koemawm,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));

    let _mail = open_with_app_id(&mut koemawm, "mail", false);
    koemawm.type_key(common::KEY_A);
    koemawm.roundtrip(&mut shell);
    koemawm.sync(&mut [&mut a]);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
    assert_eq!(shell.events.keys, vec![common::KEY_A]);
    assert!(a.client.events.keys.is_empty());
    let states = &a.client.events.toplevel_states;
    assert!(states.contains(&(Told::Activated as u32)), "{states:?}");
    assert_eq!(workspaces(&koemawm, &koemawm.output), (2, 0));

    panel.layer.destroy();
    panel.surface.destroy();
    koemawm.roundtrip(&mut shell);
    koemawm.type_key(KEY_B);
    koemawm.sync(&mut [&mut a]);
    assert_eq!(a.client.events.keyboard_focus.as_ref(), Some(&a.surface));
    assert_eq!(a.client.events.keys, vec![KEY_B]);
}

/// A window a rule put in the layout of a hidden Área
/// de Trabalho, taken out of it with Mod+F there, floats where its piece was at the size its
/// app picks, as one that opened in the layout of the Área shown does.
#[test]
fn a_window_a_rule_put_in_a_hidden_layout_floats_where_its_piece_was() {
    let mut koemawm = new();
    koemawm.configure(
        "rules-workspace-floating",
        &format!("{NO_ROOM}[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n"),
    );
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    let mut b = koemawm.open_app(1280, 720);
    // one opening in the layout of the Área shown, for comparison
    let mut shown = koemawm.open_app(300, 200);
    settle(&mut koemawm, &mut [&mut b]);
    // it drew its own size to the first configure, which asked its piece's
    draw_unasked(&mut koemawm, &mut shown, 640, 720);
    assert_eq!(koemawm.geometry(&shown), RIGHT());
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut b]);
    koemawm.sync(&mut [&mut shown]);
    koemawm.redraw(&mut shown, 300, 200);
    assert_eq!(koemawm.geometry(&shown), rect(640, 0, 300, 200));
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut b, &mut shown]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    koemawm.open_app(300, 200);

    let mut mail = open_with_app_id(&mut koemawm, "mail", false);
    koemawm.chord(&NEXT_WORKSPACE);
    settle(&mut koemawm, &mut [&mut b, &mut shown, &mut mail]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&mail)));
    let piece = koemawm.geometry(&mail);
    assert_eq!(koemawm.window(&mail).tile(), Some(piece));

    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut b, &mut shown]);
    koemawm.sync(&mut [&mut mail]);
    assert_eq!(
        mail.client.events.toplevel_sizes.last(),
        Some(&(0, 0)),
        "its app picks"
    );
    koemawm.redraw(&mut mail, 300, 200);
    assert!(!koemawm.window(&mail).is_tiled());
    assert_eq!(koemawm.geometry(&mail), rect(piece.loc.x, piece.loc.y, 300, 200));
}

/// With the mode that stacks new windows, five windows
/// in the 624 wide piece of [`framed_pilha`] have more tabs than fit: four of 121 are drawn, the
/// first left out while the last, shown, is in sight; a click on the first in sight shows its
/// window, which brings the first one back in sight, and a click there shows that one.
#[test]
fn a_pilha_with_more_tabs_than_fit_draws_those_in_sight_and_a_click_shows_one() {
    let mut koemawm = Headless::new();
    let (mut a, mut b, mut c) = framed_pilha(&mut koemawm);
    koemawm.chord(&STACK_NEW_WINDOWS);
    let mut more: Vec<App> = (0..3)
        .map(|_| koemawm.open_decorated_app(300, 200, None))
        .collect();
    let [d, e, f] = &mut more[..] else { unreachable!() };
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c, d, e, f]);
    // each drew its own size to its first configure, which asked the piece's
    for app in [&mut *d, &mut *e, &mut *f] {
        let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
        draw_unasked(&mut koemawm, app, width, height);
    }
    let windows = [&b, &c, &*d, &*e, &*f].map(|app| koemawm.window(app));
    assert!(windows[..4].iter().all(WindowElement::behind_monocle));
    assert!(!windows[4].behind_monocle() && windows[4].has_tab_bar());
    assert_eq!(at(&koemawm, f), MAIN_OF_TWO);
    // tab k of those in sight from x = 10 + 121 k, a point left of its title
    let tab = |k: i32| (10 + 121 * k + 4, 26);
    let mut renderer = software_renderer();
    let shown_tab = |koemawm: &mut Headless, renderer: &mut _| {
        let image = render(koemawm, &mut Default::default(), renderer);
        (0..4)
            .filter(|&k| colour_at(&image, tab(k).0, tab(k).1) == ACTIVE)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shown_tab(&mut koemawm, &mut renderer),
        [3],
        "f's, the last in sight"
    );

    // c, first in sight
    koemawm.click(f64::from(tab(0).0), f64::from(tab(0).1));
    assert_eq!(focused(&koemawm), Some(windows[1].clone()));
    assert!(!windows[1].behind_monocle() && windows[4].behind_monocle());
    assert_eq!(
        shown_tab(&mut koemawm, &mut renderer),
        [1],
        "b's back in sight before it"
    );

    koemawm.click(f64::from(tab(0).0), f64::from(tab(0).1));
    assert_eq!(focused(&koemawm), Some(windows[0].clone()));
    assert_eq!(shown_tab(&mut koemawm, &mut renderer), [0]);
}

/// At scales 1.25 and 2 the tab bar is drawn in the
/// monitor's pixels: the shown window's tab in the active colour, the other's not, the border
/// round bar and window; a click on a tab shows its window.
#[test]
fn the_tab_bar_is_drawn_and_clicked_at_the_scales_of_the_monitor() {
    for scale in [1.25, 2.0] {
        let mut koemawm = Headless::new();
        let output = koemawm.output.clone();
        koemawm.state.set_output_scale(&output, scale);
        let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
        let mut c = koemawm.open_decorated_app(300, 200, None);
        koemawm.chord(&STACK_LEFT);
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        assert!(hidden(&koemawm, &b) && koemawm.window(&c).has_tab_bar());
        let piece = koemawm.geometry(&c);
        // at 2 the piece is too narrow for two tabs of 100: c's alone is in sight
        let room = piece.size.w - 3 * koemawm::frame::BUTTON_WIDTH;
        let fit = (room / 100).clamp(1, 2);
        let b_tab = (piece.loc.x + 4, piece.loc.y + TITLE_BAR_HEIGHT / 2);
        let c_tab = (b_tab.0 + room / fit * (fit - 1), b_tab.1);
        let border = (piece.loc.x - 1, b_tab.1);
        let physical = |(x, y): (i32, i32)| {
            let at = |v: i32| (f64::from(v) * scale).round() as i32;
            (at(x), at(y))
        };
        let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
        let colour = |point| {
            let (x, y) = physical(point);
            colour_at(&image, x, y)
        };
        assert_eq!(colour(c_tab), ACTIVE, "c's tab at {scale}");
        assert_eq!(colour(border), ACTIVE, "the border at {scale}");
        if fit == 2 {
            assert_ne!(colour(b_tab), ACTIVE, "b's tab at {scale}");
            koemawm.click(f64::from(b_tab.0), f64::from(b_tab.1));
        } else {
            koemawm.chord(&STACK_NEXT);
            let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
            let (x, y) = physical(b_tab);
            assert_eq!(colour_at(&image, x, y), ACTIVE, "b's tab in c's place at {scale}");
        }
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c), "at {scale}");
        assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    }
}

/// The shown window of a Pilha that does not take its piece's size has the tab bar across the top of the piece, as wide as it: smaller, the window is
/// centred below the bar; bigger, it is cut below it. A click on a tab out of the window's own
/// width shows that tab's window.
#[test]
fn a_pilha_whose_shown_window_takes_another_size_keeps_its_tab_bar_across_the_piece() {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
    // what each app accepts, and where its window is then in the piece of [`framed_pilha`]
    let smaller = ((0, 0), (400, 300), rect(10 + 112, 10 + 184, 400, 332));
    let bigger = ((800, 800), (0, 0), rect(10, 10, 800, 832));
    for (min, max, placed) in [smaller, bigger] {
        let mut koemawm = Headless::new();
        let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
        let mut c = koemawm.open_app_with(300, 200, |client, toplevel| {
            let manager: ZxdgDecorationManagerV1 = client.bind(1);
            manager.get_toplevel_decoration(toplevel, &client.qh, ());
            toplevel.set_min_size(min.0, min.1);
            toplevel.set_max_size(max.0, max.1);
        });
        koemawm.chord(&STACK_LEFT);
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        settle(&mut koemawm, &mut [&mut c]);
        assert!(hidden(&koemawm, &b) && koemawm.window(&c).has_tab_bar());
        assert_eq!(koemawm.geometry(&c), placed, "{max:?}");

        let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
        assert_eq!(colour_at(&image, C_TAB.0, C_TAB.1), ACTIVE, "c's tab, {max:?}");
        assert_ne!(colour_at(&image, B_TAB.0, B_TAB.1), ACTIVE, "b's tab, {max:?}");
        // the bar's buttons end at the piece's edge, and the border goes round bar and window
        let close = TAB_BAR_BUTTONS[2];
        assert_ne!(
            colour_at(&image, close.0 as i32, close.1 as i32),
            [0; 4],
            "{max:?}"
        );
        for (x, y) in [(9, 26), (634, 26)] {
            assert_eq!(
                colour_at(&image, x, y),
                ACTIVE,
                "the border at ({x}, {y}), {max:?}"
            );
        }

        koemawm.click_at_time(f64::from(B_TAB.0), f64::from(B_TAB.1), 1000);
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        assert!(!hidden(&koemawm, &b) && hidden(&koemawm, &c), "{max:?}");
        assert_eq!(at(&koemawm, &b), MAIN_OF_TWO);
    }
}

/// A hidden Área de Trabalho removed after
/// the shown window of its Pilha closed there gives the other window of that Pilha to the Área
/// it goes to, in its layout and drawn, as with any Pilha.
#[test]
fn a_hidden_area_removed_after_its_pilhas_shown_window_closed_keeps_the_other_one() {
    let mut koemawm = new();
    koemawm.chord(&TOGGLE_TILING);
    let mut x = koemawm.open_app(300, 200);
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&TOGGLE_TILING);
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    // b goes to a's Pilha, shown
    koemawm.chord(&STACK_LEFT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(hidden(&koemawm, &a) && !hidden(&koemawm, &b));
    let a_window = koemawm.window(&a);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    b.toplevel.destroy();
    b.surface.destroy();
    koemawm.roundtrip(&mut b.client);

    let (mut list, manager) = koemawm.connect_workspace_list();
    let first = list.bind_output(0);
    koemawm.roundtrip(&mut list);
    list.area_handle(&first, 1).remove();
    manager.commit();
    koemawm.roundtrip(&mut list);
    settle(&mut koemawm, &mut [&mut x, &mut a]);

    assert_eq!(workspaces(&koemawm, &koemawm.output), (1, 0));
    assert!(koemawm.state.space.elements().any(|w| *w == a_window));
    assert!(a_window.is_tiled() && !a_window.behind_monocle() && !a_window.has_tab_bar());
    assert_eq!(a_window.tile(), Some(RIGHT()), "after x, its place in the layout");
    assert_eq!(koemawm.geometry(&x), LEFT());
}

/// Going round a Pilha passes over a
/// window of it maximised, as over a minimised one: with the other one shown alone in the
/// piece, Mod+] and Mod+[ change nothing.
#[test]
fn going_round_a_pilha_passes_over_its_maximised_window() {
    use wayland_client::protocol::wl_seat::WlSeat;
    let mut koemawm = new();
    let mut list = koemawm.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    c.toplevel.set_title("C".into());
    c.surface.commit();
    koemawm.roundtrip(&mut c.client);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.roundtrip(&mut list);
    list.toplevel("C").handle.activate(&seat);
    koemawm.roundtrip(&mut list);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&c), LEFT());

    for chord in [STACK_NEXT, STACK_PREVIOUS] {
        koemawm.chord(&chord);
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
        assert_eq!(koemawm.window(&c).tile(), Some(LEFT()));
        assert!(koemawm.window(&b).is_maximized() && !hidden(&koemawm, &c));
        assert_eq!(koemawm.geometry(&a), RIGHT());
    }
}

/// The shown window of a Pilha closing
/// leaves in its place, with the focus, the one before it that takes the piece, passing over a
/// maximised one as over a minimised one.
#[test]
fn a_shown_window_closing_leaves_its_place_to_no_maximised_window_of_its_pilha() {
    use wayland_client::protocol::wl_seat::WlSeat;
    let mut koemawm = new();
    let mut list = koemawm.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    a.toplevel.set_title("A".into());
    a.surface.commit();
    koemawm.roundtrip(&mut a.client);
    // c, b and a, c shown; then b, maximised, and a shown in the piece
    koemawm.chord(&STACK_ALL);
    koemawm.chord(&STACK_NEXT);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.roundtrip(&mut list);
    list.toplevel("A").handle.activate(&seat);
    koemawm.roundtrip(&mut list);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let [a_window, b_window, c_window] = [&a, &b, &c].map(|app| koemawm.window(app));
    assert!(b_window.is_maximized());
    assert!(!a_window.behind_monocle() && c_window.behind_monocle());
    assert_eq!(focused(&koemawm), Some(a_window));

    a.toplevel.destroy();
    a.surface.destroy();
    koemawm.roundtrip(&mut a.client);
    settle(&mut koemawm, &mut [&mut b, &mut c]);
    assert!(!c_window.behind_monocle(), "c shown in the piece");
    assert_eq!(focused(&koemawm), Some(c_window));
    assert!(b_window.is_maximized());
}

/// With the shown window of a Pilha
/// minimised while the other one is maximised, that one, restored, comes back to the piece.
#[test]
fn a_maximised_window_restored_after_the_shown_one_of_its_pilha_is_minimised_takes_the_piece() {
    use wayland_client::protocol::wl_seat::WlSeat;
    let mut koemawm = new();
    let mut list = koemawm.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    for (app, title) in [(&mut b, "B"), (&mut c, "C")] {
        app.toplevel.set_title(title.into());
        app.surface.commit();
        koemawm.roundtrip(&mut app.client);
    }
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.roundtrip(&mut list);
    list.toplevel("C").handle.activate(&seat);
    koemawm.roundtrip(&mut list);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let [b_window, c_window] = [&b, &c].map(|app| koemawm.window(app));
    assert_eq!(koemawm.geometry(&c), LEFT());

    koemawm.state.minimize_window(&c_window);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    list.toplevel("B").handle.activate(&seat);
    koemawm.roundtrip(&mut list);
    assert_eq!(focused(&koemawm), Some(b_window.clone()));
    koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert!(!b_window.is_maximized() && !b_window.behind_monocle());
    assert_eq!(koemawm.geometry(&b), LEFT());
    assert_eq!(koemawm.geometry(&a), RIGHT());
}

/// The pointer moved by the user's hand, as a mouse does: [`Headless::motion`] is how koemaWM
/// itself says again where a still pointer is.
fn mouse(koemawm: &mut Headless, x: f64, y: f64) {
    koemawm.state.pointer_moved_by_user((x, y).into(), time());
}

/// `focus_follows_mouse` on, and two windows in Tiling with `room` pixels of gap and of margin
/// around them and no border: b on the left with the focus, a on the right; the pointer in b.
fn following_the_mouse(koemawm: &mut Headless, name: &str, room: u32) -> (App, App) {
    let file =
        format!("[tiling]\nfocus_follows_mouse = true\ngap = {room}\nmargin = {room}\nborder_width = 0\n");
    koemawm.configure(name, &file);
    let errors = &koemawm.state.config_errors;
    assert!(errors.is_empty(), "{errors:?}");
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(koemawm, &mut [&mut a, &mut b]);
    mouse(koemawm, 100.0, 300.0);
    assert_eq!(focused(koemawm), Some(koemawm.window(&b)));
    (a, b)
}

/// With `focus_follows_mouse`, the pointer moved into another window of the
/// layout gives it the keyboard focus, and no window changes its place in front of or behind
/// the others; a move inside the window the pointer is in gives nothing, nor does koemaWM
/// saying again where the pointer is; and the screen is then drawn once and no more.
#[test]
fn with_the_option_the_pointer_moved_into_another_window_gives_it_the_focus() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = following_the_mouse(&mut koemawm, "follow", 0);
    let [a_window, b_window] = [&a, &b].map(|app| koemawm.window(app));
    let order = koemawm.stacking();

    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(a_window.clone()));
    assert_eq!(koemawm.stacking(), order, "not raised");
    koemawm.sync(&mut [&mut a, &mut b]);
    assert_eq!(a.client.events.keyboard_focus.as_ref(), Some(&a.surface));
    // drawn for it, and, once the apps drew what they heard, no more
    assert!(koemawm.state.redraw_queued);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    // and it alone looks active: the border and the title bar follow
    assert!(a_window.is_activated() && !b_window.is_activated());
    koemawm.state.redraw_queued = false;
    let heard = a.client.events.xdg_configures.len();
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);
    koemawm.sync(&mut [&mut a, &mut b]);
    assert_eq!(a.client.events.xdg_configures.len(), heard);

    // the focus taken elsewhere by the keyboard stays there while the pointer moves inside a
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), Some(b_window.clone()));
    mouse(&mut koemawm, 910.0, 310.0);
    assert_eq!(focused(&koemawm), Some(b_window.clone()));
    // out of it and in again is going into it
    mouse(&mut koemawm, 100.0, 300.0);
    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(a_window.clone()));

    // koemaWM's own word of where the pointer is is not the user's hand
    koemawm.motion(100.0, 300.0);
    assert_eq!(focused(&koemawm), Some(a_window));
    assert_eq!(koemawm.stacking(), order);
}

/// Without the option, which is how the file starts, and in an Área de
/// Trabalho that is not in Tiling, the pointer gives the focus to no window.
#[test]
fn without_the_option_or_out_of_tiling_the_pointer_gives_no_focus() {
    let mut koemawm = new();
    assert!(!koema_config::koemawm::Tiling::default().focus_follows_mouse);
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let b_window = koemawm.window(&b);
    mouse(&mut koemawm, 100.0, 300.0);
    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(b_window.clone()));

    // the option on, the Área back to floating: each window where it was, a at 0, 0 and b over it
    koemawm.configure("follow-floating", "[tiling]\nfocus_follows_mouse = true\n");
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(mode(&koemawm), WindowMode::Floating);
    koemawm.place(&a, 0, 0);
    koemawm.place(&b, 600, 300);
    mouse(&mut koemawm, 700.0, 400.0);
    mouse(&mut koemawm, 100.0, 100.0);
    assert_eq!(
        koemawm
            .state
            .space
            .element_under((100.0, 100.0))
            .map(|(w, _)| w.clone()),
        Some(koemawm.window(&a))
    );
    assert_eq!(focused(&koemawm), Some(b_window));
}

/// A window that opens, moves or comes back under the still pointer does
/// not get the focus from it, nor once the pointer moves inside it: a new window, another
/// layout, another Área de Trabalho and back, and a minimised window brought back.
#[test]
fn a_window_that_comes_under_the_still_pointer_gets_no_focus_from_it() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = following_the_mouse(&mut koemawm, "follow-still", 0);
    let [a_window, b_window] = [&a, &b].map(|app| koemawm.window(app));
    let under = |koemawm: &Headless, x: f64, y: f64| {
        let under = koemawm.state.space.element_under((x, y));
        under.map(|(window, _)| window.clone())
    };
    // the pointer moved inside the window it is in, wherever koemaWM last said it was
    let nudge = |koemawm: &mut Headless, x: f64| {
        mouse(koemawm, x, 301.0);
        mouse(koemawm, x, 300.0);
    };
    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(a_window.clone()));

    // a new window, with the focus as any new one, below a: a stays under the pointer
    let mut c = koemawm.open_app(300, 200);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let c_window = koemawm.window(&c);
    assert_eq!(focused(&koemawm), Some(c_window.clone()));
    assert_eq!(under(&koemawm, 900.0, 300.0), Some(a_window.clone()));
    nudge(&mut koemawm, 900.0);
    assert_eq!(
        focused(&koemawm),
        Some(c_window.clone()),
        "a was under the pointer already"
    );

    // another layout puts c under the pointer, with the focus on b
    koemawm.chord(&FOCUS_UP);
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), Some(b_window.clone()));
    koemawm.chord(&NEXT_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(under(&koemawm, 900.0, 300.0), Some(c_window.clone()));
    nudge(&mut koemawm, 900.0);
    assert_eq!(focused(&koemawm), Some(b_window.clone()), "c came to the pointer");

    // another Área de Trabalho and back
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(b_window.clone()));
    assert_eq!(under(&koemawm, 900.0, 300.0), Some(c_window.clone()));
    nudge(&mut koemawm, 900.0);
    assert_eq!(
        focused(&koemawm),
        Some(b_window.clone()),
        "the Área came to the pointer"
    );

    // c minimised: a comes under the pointer; and c back: a, the last of the columns, again
    koemawm.state.minimize_window(&c_window);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(under(&koemawm, 900.0, 300.0), Some(a_window.clone()));
    nudge(&mut koemawm, 900.0);
    assert_eq!(focused(&koemawm), Some(b_window.clone()), "a came to the pointer");
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, Keycode::new(50 + 8)]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        focused(&koemawm),
        Some(c_window.clone()),
        "brought back with the focus"
    );
    // under the pointer again; the focus taken elsewhere by the keyboard stays there
    assert_eq!(under(&koemawm, 900.0, 300.0), Some(c_window));
    koemawm.chord(&FOCUS_LEFT);
    let left = focused(&koemawm);
    assert_eq!(left, Some(a_window));
    nudge(&mut koemawm, 900.0);
    assert_eq!(focused(&koemawm), left, "c came back to the pointer");
}

/// Nothing follows the pointer while a button is held, a window or a
/// divide is dragged, the window in focus has a menu open, or the keyboard is in a Painel of
/// the Koema Shell; and the pointer over the Barra de Tarefas, the margin or the room between
/// the windows takes the focus from no one.
#[test]
fn the_pointer_gives_no_focus_in_a_drag_with_a_menu_open_or_over_what_is_not_a_window() {
    use koemawm::{BTN_LEFT, BTN_RIGHT};
    use smithay::backend::input::KeyState;
    use wayland_protocols::xdg::shell::client::xdg_positioner;
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
    };

    // a button held from b into a, then the divide dragged with the modifier
    let mut koemawm = Headless::new();
    let (a, b) = following_the_mouse(&mut koemawm, "follow-drag", 0);
    let [a_window, b_window] = [&a, &b].map(|app| koemawm.window(app));
    koemawm.press(BTN_LEFT);
    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(b_window.clone()), "a button held");
    koemawm.release(BTN_LEFT);
    mouse(&mut koemawm, 100.0, 300.0);
    koemawm.state.key(KEY_LEFTALT, KeyState::Pressed, time());
    koemawm.press(BTN_RIGHT);
    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(b_window.clone()), "the divide dragged");
    koemawm.release(BTN_RIGHT);
    koemawm.state.key(KEY_LEFTALT, KeyState::Released, time());
    drop((a, b, a_window));

    // a menu of the window in focus, b: the pointer leaves for a and the keyboard stays
    let mut koemawm = Headless::new();
    let (a, mut b) = following_the_mouse(&mut koemawm, "follow-menu", 0);
    let b_window = koemawm.window(&b);
    let c = &b.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let positioner = wm_base.create_positioner(&c.qh, ());
    positioner.set_size(100, 50);
    positioner.set_anchor_rect(600, 100, 1, 1);
    positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
    positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let popup = xdg_surface.get_popup(Some(&b.xdg_surface), &positioner, &c.qh, ());
    surface.commit();
    koemawm.roundtrip(&mut b.client);
    xdg_surface.ack_configure(*b.client.events.xdg_configures.last().unwrap());
    let green = |_, _| [0, 255, 0, 255];
    surface.attach(Some(&b.client.painted_buffer(&b.shm, 100, 50, Some(green))), 0, 0);
    surface.commit();
    koemawm.roundtrip(&mut b.client);
    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(b_window.clone()), "its menu is open");
    // the menu closed, the pointer goes into another window again
    popup.destroy();
    xdg_surface.destroy();
    surface.destroy();
    koemawm.roundtrip(&mut b.client);
    mouse(&mut koemawm, 100.0, 300.0);
    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    drop((a, b));

    // the room: a margin and a gap of 40, where the pointer is over no window
    let mut koemawm = Headless::new();
    let (a, b) = following_the_mouse(&mut koemawm, "follow-room", 40);
    let b_window = koemawm.window(&b);
    for (x, y) in [(5.0, 5.0), (640.0, 300.0)] {
        mouse(&mut koemawm, x, y);
        assert_eq!(
            focused(&koemawm),
            Some(b_window.clone()),
            "over no window at {x}, {y}"
        );
    }
    // the Barra de Tarefas, along the bottom
    let mut shell = koemawm.connect_shell();
    let _bar = open_bar(&mut koemawm, &mut shell);
    mouse(&mut koemawm, 900.0, 715.0);
    assert_eq!(focused(&koemawm), Some(b_window.clone()), "over the bar");
    // a Painel that takes no keyboard, as the Ilha, over b: the pointer on it is not in b
    let quiet = open_panel(&mut koemawm, &mut shell, Layer::Top, KeyboardInteractivity::None);
    mouse(&mut koemawm, 900.0, 300.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(
        koemawm
            .state
            .space
            .element_under((100.0, 500.0))
            .map(|(w, _)| w.clone()),
        Some(b_window.clone()),
        "b is under the Painel"
    );
    mouse(&mut koemawm, 100.0, 500.0);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)), "over the Painel");
    quiet.layer.destroy();
    quiet.surface.destroy();
    koemawm.roundtrip(&mut shell);
    // a Painel with the keyboard, as the Menu Iniciar: the pointer over a window changes nothing
    let seat: wayland_client::protocol::wl_seat::WlSeat = shell.bind(9);
    seat.get_keyboard(&shell.qh, ());
    let panel = open_panel(
        &mut koemawm,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koemawm.click(100.0, 500.0);
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
    mouse(&mut koemawm, 900.0, 300.0);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.keyboard_focus.as_ref(),
        Some(&panel.surface),
        "the keyboard still in the Painel"
    );
    drop(a);
}

/// A floating window over the layout gets the focus from the pointer as the
/// others do, and stays where it is in front of them; so does the window of the layout the
/// pointer goes back to, behind it.
#[test]
fn the_pointer_gives_the_focus_to_a_floating_window_over_the_layout_and_raises_nothing() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = following_the_mouse(&mut koemawm, "follow-float", 0);
    let mut c = koemawm.open_app(300, 200);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&TOGGLE_FLOATING);
    // c, born in the layout, floats at the size it chooses
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.sync(&mut [&mut c]);
    koemawm.redraw(&mut c, 300, 200);
    let [a_window, c_window] = [&a, &c].map(|app| koemawm.window(app));
    assert!(!c_window.is_tiled());
    let over = koemawm.geometry(&c);
    let inside = (f64::from(over.loc.x + 10), f64::from(over.loc.y + 10));
    // b on the left, a on the right, c over them, in front
    koemawm.chord(&FOCUS_LEFT);
    let order = koemawm.stacking();
    assert_eq!(order.last(), Some(&c_window));

    mouse(&mut koemawm, 1270.0, 700.0);
    assert_eq!(focused(&koemawm), Some(a_window.clone()));
    assert_eq!(koemawm.stacking(), order, "a not raised over c");
    mouse(&mut koemawm, inside.0, inside.1);
    assert_eq!(focused(&koemawm), Some(c_window));
    assert_eq!(koemawm.stacking(), order);
    mouse(&mut koemawm, 1270.0, 700.0);
    assert_eq!(focused(&koemawm), Some(a_window));
    assert_eq!(koemawm.stacking(), order, "c not lowered");
}

/// Where the pointer is.
fn pointer(koemawm: &Headless) -> (i32, i32) {
    let at = koemawm.state.seat.get_pointer().unwrap().current_location();
    (at.x.round() as i32, at.y.round() as i32)
}

/// `mouse_follows_focus` on, `more` of `[tiling]` with it, and two windows in Tiling with no
/// room around them: b on the left with the focus, a on the right; the pointer in b.
fn pointer_following(koemawm: &mut Headless, name: &str, more: &str) -> (App, App) {
    let room = "gap = 0\nmargin = 0\nborder_width = 0\n";
    koemawm.configure(
        name,
        &format!("[tiling]\nmouse_follows_focus = true\n{room}{more}"),
    );
    let errors = &koemawm.state.config_errors;
    assert!(errors.is_empty(), "{errors:?}");
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(koemawm, &mut [&mut a, &mut b]);
    koemawm.motion(100.0, 300.0);
    assert_eq!(focused(koemawm), Some(koemawm.window(&b)));
    (a, b)
}

/// With `mouse_follows_focus`, a shortcut or a command of the socket that
/// passes the focus to another window, or moves the window in focus, leaves the pointer in the
/// middle of it; a pointer already in it stays where it is; and the screen is then drawn once
/// and no more. A click and a window that opens never take the pointer.
#[test]
fn with_the_option_the_pointer_goes_to_the_middle_of_the_window_the_keyboard_focused_or_moved() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = pointer_following(&mut koemawm, "pointer", "");
    let [a_window, b_window] = [&a, &b].map(|app| koemawm.window(app));
    let (left, right) = ((320, 360), (960, 360));

    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(a_window.clone()));
    assert_eq!(pointer(&koemawm), right);
    // drawn for it, and, once the apps drew what they heard, no more
    assert!(koemawm.state.redraw_queued);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.state.redraw_queued = false;
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);
    // and the app under it has the pointer
    koemawm.sync(&mut [&mut a]);
    assert_eq!(a.client.events.pointer_focus.as_ref(), Some(&a.surface));

    // by the socket, as koemactl asks
    let reply = koemawm::query::answer(&mut koemawm.state, br#"{"command":"focus-left"}"#);
    assert!(String::from_utf8(reply).unwrap().contains("\"ok\""));
    assert_eq!(focused(&koemawm), Some(b_window.clone()));
    assert_eq!(pointer(&koemawm), left);

    // the window in focus moved to the right: the pointer goes with it
    koemawm.chord(&MOVE_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(focused(&koemawm), Some(b_window.clone()));
    assert_eq!(koemawm.geometry(&b), RIGHT());
    assert_eq!(pointer(&koemawm), right);

    // already in the window the focus goes to, it stays where it is
    koemawm.motion(100.0, 50.0);
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(focused(&koemawm), Some(a_window.clone()));
    assert_eq!(pointer(&koemawm), (100, 50));
    // and with nowhere for the focus to go, too
    koemawm.motion(900.0, 50.0);
    koemawm.chord(&FOCUS_LEFT);
    assert_eq!(pointer(&koemawm), (900, 50));

    // a click focuses where it is; a window that opens takes the focus and not the pointer
    koemawm.click(1000.0, 100.0);
    assert_eq!(focused(&koemawm), Some(b_window));
    assert_eq!(pointer(&koemawm), (1000, 100));
    koemawm.motion(100.0, 300.0);
    koemawm.click(100.0, 300.0);
    let mut c = koemawm.open_app(300, 200);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    assert!(!koemawm.geometry(&c).contains((100, 300)));
    assert_eq!(pointer(&koemawm), (100, 300));
}

/// Without the option, which is how the file starts, and in the window
/// mode, where the pointer is the host's, the pointer stays where it is; in an Área de Trabalho
/// that floats it follows the focus as in Tiling; and a window sent to another monitor takes it
/// there.
#[test]
fn the_pointer_follows_the_focus_only_by_the_option_out_of_the_window_mode_and_across_monitors() {
    // off
    let mut koemawm = new();
    assert!(!koema_config::koemawm::Tiling::default().mouse_follows_focus);
    let mut a = koemawm.open_app(300, 200);
    let mut b = koemawm.open_app(300, 200);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.motion(100.0, 300.0);
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(pointer(&koemawm), (100, 300));
    drop((a, b));

    // on, as a window of the Plasma
    let mut koemawm = Headless::new();
    koemawm.state.window_mode = true;
    let (a, _b) = pointer_following(&mut koemawm, "pointer-window-mode", "");
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(pointer(&koemawm), (100, 300));
    drop(a);

    // on, with a second monitor to the right, the window in focus sent there
    let mut koemawm = Headless::new();
    let second = koemawm.add_output((640, 720));
    let (mut a, mut b) = pointer_following(&mut koemawm, "pointer-monitors", "");
    let b_window = koemawm.window(&b);
    koemawm.chord(&TO_RIGHT_MONITOR);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(focused(&koemawm), Some(b_window));
    // where its tile is there, which its app has not drawn yet
    let there = koemawm.window(&b).tile().unwrap_or(koemawm.geometry(&b));
    assert_eq!(koemawm.state.output_of(&koemawm.window(&b)), Some(second.clone()));
    let at = pointer(&koemawm);
    assert!(there.contains(at), "{at:?} in {there:?}");
    let under = koemawm
        .state
        .space
        .output_under((f64::from(at.0), f64::from(at.1)))
        .next()
        .cloned();
    assert_eq!(under, Some(second));
    // and the first monitor's Área, floating now, where the focus goes by the socket
    koemawm.click(100.0, 100.0);
    koemawm.chord(&TOGGLE_TILING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    let number = koemawm.window(&b).number();
    let request = format!(r#"{{"command":"focus-window","window":{number}}}"#);
    let reply = koemawm::query::answer(&mut koemawm.state, request.as_bytes());
    assert!(String::from_utf8(reply).unwrap().contains("\"ok\""));
    let at = pointer(&koemawm);
    assert!(koemawm.geometry(&b).contains(at), "{at:?}");
}

/// The pointer is not taken during a drag, with a menu of the window that
/// had the focus open, nor with the keyboard in a Painel of the Koema Shell.
#[test]
fn the_pointer_is_not_taken_in_a_drag_with_a_menu_open_or_with_the_keyboard_in_a_painel() {
    use koemawm::BTN_LEFT;
    use wayland_protocols::xdg::shell::client::xdg_positioner;
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
    };

    // a button held
    let mut koemawm = Headless::new();
    let (a, _b) = pointer_following(&mut koemawm, "pointer-drag", "");
    koemawm.press(BTN_LEFT);
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(pointer(&koemawm), (100, 300), "a button held");
    koemawm.release(BTN_LEFT);
    drop(a);

    // a menu of b, which has the focus
    let mut koemawm = Headless::new();
    let (a, mut b) = pointer_following(&mut koemawm, "pointer-menu", "");
    let c = &b.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let positioner = wm_base.create_positioner(&c.qh, ());
    positioner.set_size(100, 50);
    positioner.set_anchor_rect(100, 100, 1, 1);
    positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
    positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let _popup = xdg_surface.get_popup(Some(&b.xdg_surface), &positioner, &c.qh, ());
    surface.commit();
    koemawm.roundtrip(&mut b.client);
    xdg_surface.ack_configure(*b.client.events.xdg_configures.last().unwrap());
    let green = |_, _| [0, 255, 0, 255];
    surface.attach(Some(&b.client.painted_buffer(&b.shm, 100, 50, Some(green))), 0, 0);
    surface.commit();
    koemawm.roundtrip(&mut b.client);
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    assert_eq!(pointer(&koemawm), (100, 300), "its menu is open");
    drop((a, b));

    // the keyboard in a Painel, as the Menu Iniciar
    let mut koemawm = Headless::new();
    let (_a, _b) = pointer_following(&mut koemawm, "pointer-painel", "");
    let mut shell = koemawm.connect_shell();
    let _panel = open_panel(
        &mut koemawm,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koemawm.click(100.0, 500.0);
    assert!(focused(&koemawm).is_none(), "the keyboard is in the Painel");
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(pointer(&koemawm), (100, 500));
}

/// With both options, the pointer taken to the window in
/// focus does not give the focus back to another, at a focus to the side and at another
/// layout; and once it is there, the user's hand moving it inside the window changes nothing.
#[test]
fn with_both_options_the_pointer_taken_to_the_focus_gives_the_focus_to_no_other_window() {
    let mut koemawm = Headless::new();
    let (mut a, mut b) = pointer_following(&mut koemawm, "pointer-both", "focus_follows_mouse = true\n");
    let mut c = koemawm.open_app(300, 200);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let [a_window, b_window, c_window] = [&a, &b, &c].map(|app| koemawm.window(app));
    // b on the left, c above a on the right, c with the focus; the pointer still in b
    assert_eq!(focused(&koemawm), Some(c_window.clone()));
    assert_eq!(pointer(&koemawm), (100, 300));
    let under = |koemawm: &Headless| {
        let at = koemawm.state.seat.get_pointer().unwrap().current_location();
        koemawm
            .state
            .space
            .element_under(at)
            .map(|(window, _)| window.clone())
    };
    let nudge = |koemawm: &mut Headless| {
        koemawm.state.pointer_motion_relative((1.0, 0.0).into(), time());
        koemawm.state.pointer_motion_relative((-1.0, 0.0).into(), time());
    };

    for (keys, to) in [
        (&FOCUS_DOWN, &a_window),
        (&FOCUS_LEFT, &b_window),
        (&FOCUS_RIGHT, &c_window),
    ] {
        koemawm.chord(keys);
        assert_eq!(focused(&koemawm).as_ref(), Some(to));
        assert_eq!(under(&koemawm).as_ref(), Some(to), "the pointer in it");
        nudge(&mut koemawm);
        assert_eq!(focused(&koemawm).as_ref(), Some(to), "and the focus still");
    }

    // another layout: c, with the focus, in the middle column, and the pointer with it
    koemawm.motion(100.0, 300.0);
    koemawm.chord(&NEXT_LAYOUT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(c_window.clone()));
    assert_eq!(under(&koemawm), Some(c_window.clone()));
    nudge(&mut koemawm);
    assert_eq!(focused(&koemawm), Some(c_window));
}

/// What `over` drawn at `opacity` per cent shows on `under`, each [R, G, B, A].
fn blended(over: [u8; 4], under: [u8; 4], opacity: u32) -> [u8; 4] {
    std::array::from_fn(|i| {
        ((u32::from(over[i]) * opacity + u32::from(under[i]) * (100 - opacity) + 50) / 100) as u8
    })
}

/// Each channel within 2 of `want`: the blend is rounded once per element drawn.
#[track_caller]
fn assert_near(got: [u8; 4], want: [u8; 4], what: &str) {
    let near = got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2);
    assert!(near, "{what}: {got:?}, not {want:?}");
}

const BLUE_ON_SCREEN: [u8; 4] = [0, 0, 255, 255];
const RED_ON_SCREEN: [u8; 4] = [255, 0, 0, 255];

use wayland_client::protocol::wl_shm::Format;

/// The app, which already drew the size it was asked, draws it again all of `colour` ([B, G,
/// R, A]) in a buffer of `format`.
fn paint(koemawm: &mut Headless, app: &mut App, format: Format, colour: [u8; 4]) {
    let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
    let buffer = app
        .client
        .painted_buffer_in(&app.shm, format, width, height, Some(move |_, _| colour));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koemawm.roundtrip(&mut app.client);
}

/// `[tiling]` with the windows without the focus at `opacity` per cent.
fn see_through(koemawm: &mut Headless, opacity: u32) {
    koemawm.configure(
        &format!("see-through-{opacity}"),
        &format!("[tiling]\ntransparent_unfocused = true\nunfocused_opacity = {opacity}\n"),
    );
    let errors = &koemawm.state.config_errors;
    assert!(errors.is_empty(), "{errors:?}");
}

/// With `transparent_unfocused`, a window of the layout without the focus
/// is drawn at `unfocused_opacity`, its title bar with it and a buffer with no alpha channel as
/// any other, over what is behind it; its border, the focused window and the gap as without the
/// option. At 100 per cent the picture is the one without the option, byte for byte.
#[test]
fn with_the_option_a_window_of_the_layout_without_the_focus_shows_what_is_behind_it() {
    let mut koemawm = Headless::new();
    let mut renderer = software_renderer();
    let empty = render(&mut koemawm, &mut Default::default(), &mut renderer);
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    paint(&mut koemawm, &mut b, Format::Argb8888, BLUE);
    // a's buffer has no alpha channel; the X byte of XRGB8888 is padding, left at 0
    paint(&mut koemawm, &mut a, Format::Xrgb8888, [0, 0, 255, 0]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
    let off = render(&mut koemawm, &mut Default::default(), &mut renderer);

    let (a_left, a_top, ..) = SECOND_OF_TWO;
    let (in_a, a_bar) = ((900, 400), (900, a_top + TITLE_BAR_HEIGHT / 2));
    let same = [(300, 400), (300, 20), (a_left - 1, 360), (640, 360), (5, 5)];
    assert_eq!(colour_at(&off, in_a.0, in_a.1), RED_ON_SCREEN);
    assert_eq!(colour_at(&off, 300, 400), BLUE_ON_SCREEN);
    assert_ne!(
        colour_at(&off, a_bar.0, a_bar.1),
        colour_at(&empty, a_bar.0, a_bar.1)
    );

    for opacity in [90, 60] {
        koemawm.state.redraw_queued = false;
        see_through(&mut koemawm, opacity);
        assert!(koemawm.state.redraw_queued, "{opacity}: the file's, at once");
        let on = render(&mut koemawm, &mut Default::default(), &mut renderer);
        for (x, y) in [in_a, a_bar] {
            let want = blended(colour_at(&off, x, y), colour_at(&empty, x, y), opacity);
            assert_near(colour_at(&on, x, y), want, &format!("{opacity}% at {x}, {y}"));
        }
        for (x, y) in same {
            assert_eq!(
                colour_at(&on, x, y),
                colour_at(&off, x, y),
                "{opacity}% at {x}, {y}"
            );
        }
    }
    assert_eq!(colour_at(&off, a_left - 1, 360), UNFOCUSED, "the border, whole");

    // the focus on a: b shows through, a does not
    koemawm.chord(&FOCUS_RIGHT);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)));
    let on = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&on, in_a.0, in_a.1), RED_ON_SCREEN);
    assert_near(
        colour_at(&on, 300, 400),
        blended(BLUE_ON_SCREEN, colour_at(&empty, 300, 400), 60),
        "b, without the focus",
    );

    see_through(&mut koemawm, 100);
    let whole = render(&mut koemawm, &mut Default::default(), &mut renderer);
    koemawm.configure("see-through-off", "[tiling]\nunfocused_opacity = 60\n");
    let without = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert!(whole == without, "at 100 per cent, as without the option");
    assert_eq!(
        colour_at(&without, 300, 400),
        BLUE_ON_SCREEN,
        "off: the opacity alone does nothing"
    );
}

/// Only the windows of the layout show through. One that floats in an Área
/// de Trabalho in Tiling, the one in monóculo and a maximised one are whole without the focus.
#[test]
fn a_floating_window_the_one_in_monocle_and_a_maximised_one_are_whole_without_the_focus() {
    let mut koemawm = Headless::new();
    see_through(&mut koemawm, 60);
    let mut renderer = software_renderer();
    let (mut a, mut b) = two_framed_in_tiling(&mut koemawm);
    let (wa, wb) = (koemawm.window(&a), koemawm.window(&b));
    let focus = |koemawm: &mut Headless, window: &WindowElement| {
        command(
            koemawm,
            "focus-window",
            &format!(r#","window":{}"#, window.number()),
        );
        assert_eq!(focused(koemawm).as_ref(), Some(window));
    };
    // b floats back at (150, 150), 300 wide; a is alone in the layout
    koemawm.chord(&TOGGLE_FLOATING);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    paint(&mut koemawm, &mut a, Format::Argb8888, RED);
    paint(&mut koemawm, &mut b, Format::Argb8888, BLUE);
    let (in_a, in_b) = ((1000, 600), (200, 300));
    assert_eq!(koemawm.geometry(&b).loc, (150, 150).into());

    focus(&mut koemawm, &wa);
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, in_b.0, in_b.1), BLUE_ON_SCREEN, "floating");
    focus(&mut koemawm, &wb);
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_ne!(
        colour_at(&image, in_a.0, in_a.1),
        RED_ON_SCREEN,
        "a, in the layout"
    );

    focus(&mut koemawm, &wa);
    koemawm.chord(&MONOCLE);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    paint(&mut koemawm, &mut a, Format::Argb8888, RED);
    focus(&mut koemawm, &wb);
    assert_eq!(asked(&mut koemawm, "workspaces")[0]["monocle"], wa.number());
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, in_a.0, in_a.1), RED_ON_SCREEN, "in monóculo");

    focus(&mut koemawm, &wa);
    koemawm.chord(&MONOCLE);
    koemawm.chord(&[KEY_LEFTALT, KEY_UP]);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    paint(&mut koemawm, &mut a, Format::Argb8888, RED);
    assert!(wa.is_maximized());
    focus(&mut koemawm, &wb);
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, in_a.0, in_a.1), RED_ON_SCREEN, "maximised");

    focus(&mut koemawm, &wa);
    koemawm.chord(&[KEY_LEFTALT, KEY_DOWN]);
    a.toplevel.set_fullscreen(None);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    paint(&mut koemawm, &mut a, Format::Argb8888, RED);
    assert!(wa.is_fullscreen() && !wa.is_maximized());
    focus(&mut koemawm, &wb);
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    assert_eq!(colour_at(&image, in_a.0, in_a.1), RED_ON_SCREEN, "in tela cheia");
}

/// While the arrangement with a new window waits, the window that had the
/// focus keeps its focused look whole, as it keeps its border.
#[test]
fn the_old_window_stays_whole_while_the_new_arrangement_waits() {
    let mut koemawm = Headless::new();
    see_through(&mut koemawm, 60);
    let (_a, mut b) = two_framed_in_tiling(&mut koemawm);
    paint(&mut koemawm, &mut b, Format::Argb8888, BLUE);
    // c goes after b, which keeps its place: a is asked a new size and does not answer
    let mut c = koemawm.open_decorated_app(300, 200, None);
    koemawm.roundtrip(&mut c.client);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));
    assert_eq!(at(&koemawm, &b), MAIN_OF_TWO);
    let image = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
    assert_eq!(colour_at(&image, 300, 400), BLUE_ON_SCREEN);
    assert_eq!(colour_at(&image, MAIN_OF_TWO.0 - 1, 360), ACTIVE);
}

/// With `transparent_unfocused`, the focus passed to another window draws
/// again what it does without the option, the two windows that changed look and nothing of the
/// rest of a third; what is drawn where only the damage is drawn again is the scene drawn from
/// scratch, and nothing is drawn on the still screen after it.
#[test]
fn a_change_of_focus_draws_again_only_the_two_windows_that_changed_look() {
    use koemawm::render::BackgroundEffects;
    use smithay::backend::{
        allocator::Fourcc,
        renderer::{Bind, Offscreen, damage::OutputDamageTracker, gles::GlesTexture},
    };

    let damaged = |option: bool| {
        let mut koemawm = Headless::new();
        if option {
            see_through(&mut koemawm, 90);
        }
        let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
        paint(&mut koemawm, &mut a, Format::Argb8888, RED);
        paint(&mut koemawm, &mut b, Format::Argb8888, BLUE);
        paint(&mut koemawm, &mut c, Format::Argb8888, [0, 255, 0, 255]);
        assert_eq!(focused(&koemawm), Some(koemawm.window(&c)));

        let mut renderer = software_renderer();
        let mut texture: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
            .unwrap();
        let mut damage_tracker = OutputDamageTracker::from_output(&koemawm.output);
        let mut effects = BackgroundEffects::default();
        let mut frame = |koemawm: &mut Headless, age| {
            let mut framebuffer = renderer.bind(&mut texture).unwrap();
            let damage = effects
                .draw(
                    &mut koemawm.state,
                    &koemawm.output,
                    &mut renderer,
                    &mut framebuffer,
                    &mut damage_tracker,
                    age,
                )
                .unwrap();
            (damage, pixels(&mut renderer, &framebuffer))
        };
        frame(&mut koemawm, 0);

        koemawm.chord(&FOCUS_RIGHT);
        assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
        assert!(koemawm.state.redraw_queued);
        let (damage, drawn) = frame(&mut koemawm, 1);
        let fresh = render(&mut koemawm, &mut Default::default(), &mut software_renderer());
        assert!(drawn == fresh, "as drawn from scratch, option: {option}");
        let (cx, cy, ..) = at(&koemawm, &c);
        assert_eq!(
            colour_at(&fresh, cx + 100, cy + 100) != [0, 255, 0, 255],
            option,
            "c shows through with the option"
        );

        // the apps draw again, told which has the focus
        settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
        frame(&mut koemawm, 1);
        let (still, _) = frame(&mut koemawm, 1);
        assert!(
            still.as_ref().is_none_or(|d| d.is_empty()),
            "nothing drawn: {still:?}"
        );
        damage.expect("the two windows")
    };
    let (with, without) = (damaged(true), damaged(false));
    assert_eq!(
        with, without,
        "what the border's change of colour already draws again"
    );
    // a is below b on the right; away from its neighbours' borders nothing of it is drawn
    let rest_of_a = rect(1000, 500, 250, 200).to_physical(1);
    assert!(with.iter().all(|d| !d.overlaps(rest_of_a)), "{with:?}");
}

/// With `transparent_unfocused`, a still screen asks for no redraw and asks
/// nothing of the apps.
#[test]
fn a_still_screen_with_windows_that_show_through_asks_for_no_redraw() {
    let mut koemawm = Headless::new();
    see_through(&mut koemawm, 90);
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    koemawm.chord(&FOCUS_RIGHT);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.state.redraw_queued = false;
    let heard = [&a, &b, &c].map(|app| app.client.events.xdg_configures.len());

    // what runs on every commit of a bar
    koemawm.state.fit_maximized_windows();
    assert!(!koemawm.state.redraw_queued);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        [&a, &b, &c].map(|app| app.client.events.xdg_configures.len()),
        heard
    );
}

/// Accepted here: each surface of a window shows through on its own, so a
/// subsurface lets its parent be seen through it, and the parent what is behind the window.
#[test]
fn a_subsurface_of_a_window_without_the_focus_lets_its_parent_show_through() {
    use wayland_client::protocol::{wl_compositor, wl_subcompositor};

    let mut koemawm = Headless::new();
    koemawm.configure(
        "see-through-subsurface",
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\ntransparent_unfocused = true\nunfocused_opacity = 60\n",
    );
    let mut renderer = software_renderer();
    let empty = render(&mut koemawm, &mut Default::default(), &mut renderer);
    let (mut a, mut b) = two_turned_to_tiling(&mut koemawm);
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    paint(&mut koemawm, &mut a, Format::Argb8888, RED);
    assert_ne!(focused(&koemawm), Some(koemawm.window(&a)));
    let qh = a.client.qh.clone();
    let compositor: wl_compositor::WlCompositor = a.client.bind(6);
    let subcompositor: wl_subcompositor::WlSubcompositor = a.client.bind(1);
    let child = compositor.create_surface(&qh, ());
    let subsurface = subcompositor.get_subsurface(&child, &a.surface, &qh, ());
    subsurface.set_position(100, 100);
    subsurface.set_desync();
    let green = a
        .client
        .painted_buffer(&a.shm, 100, 80, Some(|_, _| [0, 255, 0, 255]));
    child.attach(Some(&green), 0, 0);
    child.commit();
    a.surface.commit();
    koemawm.roundtrip(&mut a.client);

    let (x, y, ..) = at(&koemawm, &a);
    let image = render(&mut koemawm, &mut Default::default(), &mut renderer);
    let parent = blended(RED_ON_SCREEN, colour_at(&empty, x + 150, y + 140), 60);
    assert_near(
        colour_at(&image, x + 50, y + 50),
        blended(RED_ON_SCREEN, colour_at(&empty, x + 50, y + 50), 60),
        "a",
    );
    assert_near(
        colour_at(&image, x + 150, y + 140),
        blended([0, 255, 0, 255], parent, 60),
        "its subsurface, over it",
    );
}

/// The windows' numbers as `,"window":N`, and an Área de Trabalho's as `,"workspace":N`.
fn on_window(window: &WindowElement) -> String {
    format!(r#","window":{}"#, window.number())
}
fn on_workspace(koemawm: &Headless, index: usize) -> String {
    let id = koemawm.state.workspaces[&koemawm.output].list[index].id;
    format!(r#","workspace":{}"#, id.number())
}

/// A command of the Tiling with `window` acts on that window of the layout
/// on screen, replies with it, and the focus stays where it was.
#[test]
fn a_tiling_command_acts_on_the_window_given_on_screen_and_the_focus_stays() {
    use serde_json::json;
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koemawm.window(app));
    let (top, bottom) = (rect(640, 0, 640, 360), rect(640, 360, 640, 360));
    assert_eq!(places(&koemawm, [&a, &b, &c]), [bottom, top, LEFT()]);
    assert_eq!(focused(&koemawm), Some(wc.clone()));

    // moved: a and c swap places
    let reply = replied(&mut koemawm, "move-window-left", &on_window(&wa));
    assert_eq!(reply, json!({"window": wa.number()}));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(places(&koemawm, [&a, &b, &c]), [LEFT(), top, bottom]);
    assert_eq!(focused(&koemawm), Some(wc.clone()));
    replied(&mut koemawm, "move-window-right", &on_window(&wc));
    replied(&mut koemawm, "move-window-left", &on_window(&wc));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(places(&koemawm, [&a, &b, &c]), [bottom, top, LEFT()]);

    // resized: b grows to the left, over c
    let reply = replied(&mut koemawm, "grow-horizontally", &on_window(&wb));
    assert_eq!(reply, json!({"window": wb.number()}));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(koemawm.geometry(&b).loc.x < 640 && koemawm.geometry(&c).size.w < 640);
    replied(&mut koemawm, "shrink-horizontally", &on_window(&wb));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(places(&koemawm, [&a, &b, &c]), [bottom, top, LEFT()]);

    // out of the layout, in front of it, and back
    let reply = replied(&mut koemawm, "toggle-floating", &on_window(&wa));
    assert_eq!(reply, json!({"window": wa.number()}));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(!wa.is_tiled() && wb.is_tiled());
    assert_eq!(koemawm.geometry(&b), RIGHT());
    assert_eq!(koemawm.stacking().last(), Some(&wa));
    assert_eq!(focused(&koemawm), Some(wc.clone()));
    replied(&mut koemawm, "toggle-floating", &on_window(&wa));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(wa.is_tiled());
    assert_eq!(focused(&koemawm), Some(wc.clone()));

    // stacked on its neighbour above, shown there; the focus was on neither
    let before = places(&koemawm, [&a, &b, &c]);
    let (lower, upper) = if before[0].loc.y > before[1].loc.y {
        (&wa, &wb)
    } else {
        (&wb, &wa)
    };
    replied(&mut koemawm, "stack-up", &on_window(lower));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(upper.behind_monocle() && !lower.behind_monocle());
    assert_eq!(lower.tile(), upper.tile());
    assert_eq!(focused(&koemawm), Some(wc.clone()));
    // the next of its Pilha is shown, with no focus
    replied(&mut koemawm, "stack-next", &on_window(lower));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(lower.behind_monocle() && !upper.behind_monocle());
    assert_eq!(focused(&koemawm), Some(wc.clone()));
    // one hidden in its Pilha is shown there first, and then taken out of it
    let reply = replied(&mut koemawm, "unstack", &on_window(lower));
    assert_eq!(reply, json!({"window": lower.number()}));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(!lower.behind_monocle() && !upper.behind_monocle());
    assert_ne!(lower.tile(), upper.tile());
    assert_eq!(focused(&koemawm), Some(wc.clone()));

    // the monóculo takes the focus from a window it hides, and is turned off with no window
    replied(&mut koemawm, "toggle-monocle", &on_window(&wb));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.geometry(&b), rect(0, 0, 1280, 720));
    assert!(wc.behind_monocle());
    assert_eq!(focused(&koemawm), Some(wb.clone()));
    replied(&mut koemawm, "toggle-monocle", &on_window(&wb));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(!wc.behind_monocle());
}

/// A command with `window` or `workspace` acts on a hidden Área de Trabalho
/// there: it stays hidden, nothing is drawn, the focus and the pointer stay, and when it shows
/// its windows are in their new places already.
#[test]
fn a_tiling_command_acts_on_a_hidden_area_which_shows_with_its_windows_in_place() {
    use serde_json::json;
    let mut koemawm = Headless::new();
    let room = "gap = 0\nmargin = 0\nborder_width = 0\n";
    koemawm.configure(
        "hidden-area",
        &format!("[tiling]\nmouse_follows_focus = true\n{room}"),
    );
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koemawm.window(app));
    koemawm.chord(&NEW_WORKSPACE);
    let mut d = koemawm.open_app(300, 200);
    let wd = koemawm.window(&d);
    koemawm.motion(1000.0, 600.0);
    // d floats at the size it chose: it is asked none
    koemawm.sync(&mut [&mut d]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let first = on_workspace(&koemawm, 0);
    let area = |koemawm: &mut Headless| asked(koemawm, "workspaces")[0].clone();
    let untouched = |koemawm: &mut Headless, what: &str| {
        assert!(!koemawm.state.redraw_queued, "{what}: nothing is drawn");
        assert_eq!(focused(koemawm), Some(wd.clone()), "{what}");
        assert_eq!(pointer(koemawm), (1000, 600), "{what}");
        assert_eq!(koemawm.state.workspaces[&koemawm.output].visible, 1, "{what}");
    };
    koemawm.state.redraw_queued = false;

    // the layout: bsp to columns
    assert_eq!(replied(&mut koemawm, "next-tiling-layout", &first), json!(null));
    untouched(&mut koemawm, "next-tiling-layout");
    assert_eq!(area(&mut koemawm)["layout"], "columns");
    assert_eq!(
        [&wc, &wb, &wa].map(|w| w.tile().unwrap()),
        IN_COLUMNS.map(|(x, y, w, h)| rect(x, y, w, h))
    );
    // a window of it: c, the first, changes places with b
    let reply = replied(&mut koemawm, "move-window-right", &on_window(&wc));
    assert_eq!(reply, json!({"window": wc.number()}));
    untouched(&mut koemawm, "move-window-right");
    assert_eq!(
        [&wb, &wc, &wa].map(|w| w.tile().unwrap()),
        IN_COLUMNS.map(|(x, y, w, h)| rect(x, y, w, h))
    );
    // a taken out of the layout and put back, at its end again
    replied(&mut koemawm, "toggle-floating", &on_window(&wa));
    untouched(&mut koemawm, "toggle-floating");
    assert!(!wa.is_tiled());
    assert_eq!(wb.tile(), Some(LEFT()));
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.state.redraw_queued = false;
    replied(&mut koemawm, "toggle-floating", &on_window(&wa));
    untouched(&mut koemawm, "toggle-floating again");
    assert!(wa.is_tiled());

    // shown: each window where its rectangle is, at its size, with nothing to wait for
    // d floats at the size it chose: it is asked none
    koemawm.sync(&mut [&mut d]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    for window in [&wa, &wb, &wc] {
        assert_eq!(koemawm.state.space.element_geometry(window), window.tile());
    }
    assert_eq!(koemawm.state.gliding_windows(), 0);
    let columns: Vec<_> = [&wb, &wc, &wa].map(|w| w.tile().unwrap()).into();
    let mut sorted = columns.clone();
    sorted.sort_by_key(|tile| tile.loc.x);
    assert_eq!(columns, sorted);

    // Pilhas and the mode of a hidden one
    koemawm.chord(&NEXT_WORKSPACE);
    koemawm.motion(1000.0, 600.0);
    // d floats at the size it chose: it is asked none
    koemawm.sync(&mut [&mut d]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.state.redraw_queued = false;
    assert_eq!(replied(&mut koemawm, "stack-all", &first), json!(null));
    untouched(&mut koemawm, "stack-all");
    assert_eq!(area(&mut koemawm)["places"].as_array().unwrap().len(), 1);
    assert_eq!(wa.tile(), Some(rect(0, 0, 1280, 720)));
    assert_eq!(wa.tile(), wb.tile());
    replied(&mut koemawm, "unstack-all", &first);
    untouched(&mut koemawm, "unstack-all");
    assert_eq!(area(&mut koemawm)["places"].as_array().unwrap().len(), 3);
    replied(&mut koemawm, "toggle-stack-new-windows", &first);
    assert_eq!(area(&mut koemawm)["stack_new_windows"], true);
    let layout = format!(r#"{first},"layout":"grid""#);
    assert_eq!(replied(&mut koemawm, "set-tiling-layout", &layout), json!(null));
    assert_eq!(area(&mut koemawm)["layout"], "grid");
    untouched(&mut koemawm, "set-tiling-layout");
    // Tiling off: each back where it floated, when the Área shows
    let off = format!(r#"{first},"on":false"#);
    assert_eq!(replied(&mut koemawm, "set-tiling", &off), json!(null));
    untouched(&mut koemawm, "set-tiling");
    assert_eq!(area(&mut koemawm)["mode"], "floating");
    assert!(![&wa, &wb, &wc].iter().any(|w| w.is_tiled()));
    // d floats at the size it chose: it is asked none
    koemawm.sync(&mut [&mut d]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    for app in [&a, &b, &c] {
        assert_eq!(koemawm.geometry(app).size, (300, 200).into());
    }

    // a new Área after a hidden one: the screen stays
    koemawm.chord(&NEXT_WORKSPACE);
    let second = on_workspace(&koemawm, 1);
    let shown = koemawm.state.workspaces[&koemawm.output].list[1].id;
    assert_eq!(replied(&mut koemawm, "new-workspace", &first), json!(null));
    let workspaces = &koemawm.state.workspaces[&koemawm.output];
    assert_eq!((workspaces.list.len(), workspaces.visible), (3, 2));
    assert_eq!(workspaces.list[2].id, shown);
    assert_eq!(focused(&koemawm), Some(wd.clone()));
    // after the one shown, as the shortcut
    assert_eq!(replied(&mut koemawm, "new-workspace", &second), json!(null));
    let workspaces = &koemawm.state.workspaces[&koemawm.output];
    assert_eq!((workspaces.list.len(), workspaces.visible), (4, 3));
}

/// The commands act on a window hidden with its Área de
/// Trabalho or minimised, where it is: it stays off screen, and comes back as it was left.
#[test]
fn a_hidden_or_minimised_window_is_maximised_restored_and_sent_by_its_number() {
    use serde_json::json;
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.place(&a, 50, 60);
    let mut b = koemawm.open_app(400, 250);
    koemawm.place(&b, 500, 300);
    let (wa, wb) = (koemawm.window(&a), koemawm.window(&b));
    let floating = koemawm.geometry(&a);
    let area = |koemawm: &mut Headless, w: &WindowElement| {
        let windows = asked(koemawm, "windows");
        let mut all = windows.as_array().unwrap().iter();
        all.find(|told| told["id"] == w.number()).unwrap()["workspace"].clone()
    };
    let on_screen = |koemawm: &Headless, w: &WindowElement| koemawm.state.space.elements().any(|s| s == w);
    koemawm.chord(&NEW_WORKSPACE);
    let list = &koemawm.state.workspaces[&koemawm.output].list;
    let (first, second) = (list[0].id.number(), list[1].id.number());
    koemawm.sync(&mut [&mut a, &mut b]);
    koemawm.state.redraw_queued = false;

    // maximised while hidden: over the usable area when its Área shows
    let reply = replied(&mut koemawm, "maximize-window", &on_window(&wa));
    assert_eq!(reply, json!({"window": wa.number()}));
    assert!(wa.is_maximized() && !koemawm.state.redraw_queued);
    assert_eq!(focused(&koemawm), None);
    settle(&mut koemawm, &mut [&mut a]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    let whole = koemawm.state.usable_area(&koemawm.output);
    assert_eq!(koemawm.geometry(&a).loc, whole.loc);
    assert_eq!(koemawm.geometry(&a).size.w, whole.size.w);
    // and restored while hidden: back where it floated
    koemawm.chord(&NEXT_WORKSPACE);
    replied(&mut koemawm, "restore-window", &on_window(&wa));
    settle(&mut koemawm, &mut [&mut a]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(koemawm.geometry(&a), floating);

    // sent from a hidden Área to the one shown: on screen there, with no focus
    koemawm.chord(&NEXT_WORKSPACE);
    let reply = replied(&mut koemawm, "send-window-to-next-workspace", &on_window(&wa));
    assert_eq!(reply, json!({"window": wa.number()}));
    assert!(on_screen(&koemawm, &wa) && !on_screen(&koemawm, &wb));
    assert_eq!(area(&mut koemawm, &wa), second);
    assert_eq!(focused(&koemawm), None);
    assert_eq!(koemawm.geometry(&a), floating);
    // moved from a hidden Área: the screen goes with it, and it has the focus
    let reply = replied(&mut koemawm, "move-window-to-next-workspace", &on_window(&wb));
    assert_eq!(reply, json!({"window": wb.number()}));
    assert!(on_screen(&koemawm, &wb));
    assert_eq!(area(&mut koemawm, &wb), second);
    assert_eq!(focused(&koemawm), Some(wb.clone()));
    assert_eq!(koemawm.state.workspaces[&koemawm.output].visible, 1);

    // a minimised one is sent, maximised and restored, minimised still
    koemawm.state.minimize_window(&wa);
    let reply = replied(&mut koemawm, "send-window-to-previous-workspace", &on_window(&wa));
    assert_eq!(reply, json!({"window": wa.number()}));
    assert!(koemawm.state.is_minimized(&wa));
    assert_eq!(area(&mut koemawm, &wa), first);
    assert_eq!(focused(&koemawm), Some(wb.clone()));
    replied(&mut koemawm, "maximize-window", &on_window(&wa));
    assert!(wa.is_maximized() && koemawm.state.is_minimized(&wa));
    replied(&mut koemawm, "restore-window", &on_window(&wa));
    assert!(!wa.is_maximized() && koemawm.state.is_minimized(&wa));
    assert_eq!(koemawm.state.workspaces[&koemawm.output].visible, 1);

    // to another monitor: one hidden with its Área shows on the Área that monitor shows
    koemawm.state.unminimize_window(&wa);
    koemawm.add_output(OUTPUT_SIZE);
    assert!(!on_screen(&koemawm, &wa));
    let reply = replied(&mut koemawm, "window-to-right-monitor", &on_window(&wa));
    assert_eq!(reply, json!({"window": wa.number()}));
    assert!(on_screen(&koemawm, &wa));
    assert!(koemawm.state.space.element_geometry(&wa).unwrap().loc.x >= 1280);
    assert_eq!(focused(&koemawm), Some(wb));
}

/// A window of the layout of a hidden Área de Trabalho, maximised by its
/// number, leaves its rectangle to the others there, and takes it back when restored.
#[test]
fn a_window_maximised_in_a_hidden_area_in_tiling_leaves_its_rectangle_to_the_others() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koemawm.window(app));
    let tiles = [&wa, &wb, &wc].map(|w| w.tile());
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.state.redraw_queued = false;

    replied(&mut koemawm, "maximize-window", &on_window(&wc));
    assert!(wc.is_maximized() && !koemawm.state.redraw_queued);
    assert_eq!([&wa, &wb].map(|w| w.tile()), [Some(RIGHT()), Some(LEFT())]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(koemawm.geometry(&c).size.w, 1280);
    assert_eq!(places(&koemawm, [&a, &b, &c])[..2], [RIGHT(), LEFT()]);

    koemawm.chord(&NEXT_WORKSPACE);
    replied(&mut koemawm, "restore-window", &on_window(&wc));
    assert_eq!([&wa, &wb, &wc].map(|w| w.tile()), tiles);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    for window in [&wa, &wb, &wc] {
        assert_eq!(koemawm.state.space.element_geometry(window), window.tile());
    }
}

/// On a hidden Área de Trabalho, a command that hides the window that had
/// the focus there leaves the one it shows to have it when the Área shows; and a command on an
/// Área de Trabalho does nothing while a button of the mouse is held, as its shortcut.
#[test]
fn the_focus_of_a_hidden_area_goes_to_the_window_a_command_shows_and_a_drag_holds_the_commands() {
    use koemawm::BTN_LEFT;
    let mut koemawm = new();
    // b shown and focused in a Pilha with c, a beside them
    let (mut a, mut b, mut c) = pilha_and_a(&mut koemawm);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koemawm.window(app));
    assert_eq!(focused(&koemawm), Some(wb.clone()));
    koemawm.chord(&NEW_WORKSPACE);
    let first = on_workspace(&koemawm, 0);

    // the next of the Pilha is shown: it has the focus when the Área shows
    replied(&mut koemawm, "stack-next", &on_window(&wb));
    assert!(wb.behind_monocle() && !wc.behind_monocle());
    assert_eq!(focused(&koemawm), None);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(focused(&koemawm), Some(wc.clone()));
    assert_eq!(koemawm.geometry(&c), LEFT());

    // the monóculo on another window of the layout: that one has the focus when it shows
    koemawm.chord(&NEXT_WORKSPACE);
    replied(&mut koemawm, "toggle-monocle", &on_window(&wa));
    assert_eq!(wa.tile(), Some(rect(0, 0, 1280, 720)));
    assert!(wc.behind_monocle());
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(focused(&koemawm), Some(wa.clone()));
    assert_eq!(koemawm.geometry(&a), rect(0, 0, 1280, 720));
    koemawm.chord(&NEXT_WORKSPACE);
    replied(&mut koemawm, "toggle-monocle", &on_window(&wa));
    assert!(!wc.behind_monocle());

    // a button held: the command of an Área does nothing, given or not
    koemawm.motion(600.0, 700.0);
    koemawm.press(BTN_LEFT);
    let layout = |koemawm: &mut Headless| asked(koemawm, "workspaces")[0]["layout"].clone();
    let before = layout(&mut koemawm);
    assert_eq!(
        replied(&mut koemawm, "next-tiling-layout", &first),
        serde_json::json!(null)
    );
    assert_eq!(layout(&mut koemawm), before);
    koemawm.release(BTN_LEFT);
    replied(&mut koemawm, "next-tiling-layout", &first);
    assert_ne!(layout(&mut koemawm), before);
}

/// With `workspace`, a command acts on the Área de Trabalho another
/// monitor shows, and the focus stays on the first.
#[test]
fn a_command_acts_on_the_area_another_monitor_shows() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let wc = koemawm.window(&c);
    let second = koemawm.add_output(OUTPUT_SIZE);
    let id = koemawm.state.workspaces[&second].list[0].id.number();
    let there = format!(r#","workspace":{id}"#);
    let mut d = koemawm.open_app(300, 200);
    let wd = koemawm.window(&d);
    replied(&mut koemawm, "window-to-right-monitor", &on_window(&wd));
    command(&mut koemawm, "focus-window", &on_window(&wc));
    koemawm.sync(&mut [&mut d]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(koemawm.geometry(&d).loc.x >= 1280 && !wd.is_tiled());

    replied(&mut koemawm, "set-tiling", &format!(r#"{there},"on":true"#));
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    settle(&mut koemawm, &mut [&mut d]);
    assert!(wd.is_tiled());
    assert_eq!(koemawm.geometry(&d), rect(1280, 0, 1280, 720));
    assert_eq!(focused(&koemawm), Some(wc));
    assert_eq!(koemawm.geometry(&c), LEFT());
}

/// In a hidden Área de Trabalho, a window stacked on the one that had the
/// focus there has it when the Área shows; and one sent away leaves its rectangle to the others
/// at once.
#[test]
fn in_a_hidden_area_a_stacked_window_takes_the_focus_and_one_sent_away_leaves_its_rectangle() {
    let mut koemawm = new();
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koemawm.window(app));
    assert_eq!(focused(&koemawm), Some(wc.clone()));
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.state.redraw_queued = false;

    // b, on the right, goes onto c, on the left, which had the focus
    replied(&mut koemawm, "stack-left", &on_window(&wb));
    assert!(wc.behind_monocle() && !wb.behind_monocle());
    assert_eq!([&wb, &wa].map(|w| w.tile()), [Some(LEFT()), Some(RIGHT())]);
    assert!(!koemawm.state.redraw_queued);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(focused(&koemawm), Some(wb.clone()));
    koemawm.chord(&UNSTACK_ALL);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    // sent to the Área shown: the two left share the room, and it floats on screen
    koemawm.chord(&NEXT_WORKSPACE);
    let two: Vec<_> = [&wa, &wb, &wc].into_iter().filter(|w| **w != wb).collect();
    replied(&mut koemawm, "send-window-to-next-workspace", &on_window(&wb));
    assert!(!wb.is_tiled() && koemawm.state.space.elements().any(|w| *w == wb));
    let mut tiles = two.iter().map(|w| w.tile().unwrap()).collect::<Vec<_>>();
    tiles.sort_by_key(|tile| tile.loc.x);
    assert_eq!(tiles, [LEFT(), RIGHT()]);
}

/// `toggle-monocle` with a window that takes no rectangle (floating in a
/// hidden Área de Trabalho, or minimised) does nothing: the monóculo of the Área on screen
/// stays.
#[test]
fn toggle_monocle_on_a_window_out_of_a_layout_leaves_the_monocle_on_screen() {
    use serde_json::json;
    let mut koemawm = new();
    let mut d = koemawm.open_app(300, 200);
    let wd = koemawm.window(&d);
    koemawm.chord(&NEW_WORKSPACE);
    let (mut a, mut b, mut c) = three_in_tiling(&mut koemawm);
    let [wa, wb] = [&a, &b].map(|app| koemawm.window(app));
    koemawm.state.minimize_window(&wa);
    command(&mut koemawm, "toggle-monocle", "");
    koemawm.sync(&mut [&mut d]);
    settle(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let monocle = |koemawm: &mut Headless| asked(koemawm, "workspaces")[1]["monocle"].clone();
    let shown = monocle(&mut koemawm);
    assert!(shown.is_number());
    koemawm.state.redraw_queued = false;

    for window in [&wd, &wa] {
        let reply = replied(&mut koemawm, "toggle-monocle", &on_window(window));
        assert_eq!(reply, json!({"window": window.number()}));
        assert_eq!(monocle(&mut koemawm), shown);
        assert!(!koemawm.state.redraw_queued);
    }
    assert!(wb.behind_monocle() || shown == wb.number());
}

/// Tiling turned on in a hidden Área de Trabalho puts its windows in their
/// rectangles there, and turned off again, each back where and how big it floated.
#[test]
fn tiling_turned_on_and_off_in_a_hidden_area_shows_with_each_window_in_place() {
    let mut koemawm = new();
    let mut a = koemawm.open_app(300, 200);
    koemawm.place(&a, 50, 60);
    let mut b = koemawm.open_app(400, 250);
    koemawm.place(&b, 500, 300);
    let (wa, wb) = (koemawm.window(&a), koemawm.window(&b));
    let floating = (koemawm.geometry(&a), koemawm.geometry(&b));
    koemawm.chord(&NEW_WORKSPACE);
    let first = on_workspace(&koemawm, 0);
    koemawm.sync(&mut [&mut a, &mut b]);
    koemawm.state.redraw_queued = false;

    replied(&mut koemawm, "toggle-tiling", &first);
    assert!(!koemawm.state.redraw_queued);
    // the front window is the main one
    assert_eq!((wb.tile(), wa.tile()), (Some(LEFT()), Some(RIGHT())));
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(mode(&koemawm), WindowMode::Tiling);
    assert_eq!((koemawm.geometry(&b), koemawm.geometry(&a)), (LEFT(), RIGHT()));
    assert_eq!(koemawm.state.gliding_windows(), 0);

    koemawm.chord(&NEXT_WORKSPACE);
    replied(&mut koemawm, "toggle-tiling", &first);
    assert!(!wa.is_tiled() && !wb.is_tiled());
    settle(&mut koemawm, &mut [&mut a, &mut b]);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(mode(&koemawm), WindowMode::Floating);
    assert_eq!((koemawm.geometry(&a), koemawm.geometry(&b)), floating);
}

/// b shown in the Pilha behind c, hidden in it and in front of it; a with the focus, in front.
fn hidden_in_front_of_shown(koemawm: &mut Headless) -> (App, App, App) {
    let (mut a, mut b, mut c) = pilha_and_a(koemawm);
    koemawm.chord(&STACK_NEXT);
    koemawm.chord(&FOCUS_RIGHT);
    let wb = koemawm.window(&b);
    replied(koemawm, "grow-horizontally", &on_window(&wb));
    settle(koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(hidden(koemawm, &c) && !hidden(koemawm, &b));
    assert_eq!(focused(koemawm), Some(koemawm.window(&a)));
    (a, b, c)
}

/// The keyboard a Painel gives back, with the window that had it gone from
/// the screen, goes to the front window in sight, not to one hidden in a Pilha in front of it.
#[test]
fn the_keyboard_a_panel_gives_back_does_not_go_to_a_window_hidden_in_a_pilha() {
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
    };
    let mut koemawm = new();
    let (a, b, _c) = hidden_in_front_of_shown(&mut koemawm);
    let mut shell = koemawm.connect_shell();
    let panel = open_panel(
        &mut koemawm,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    let wa = koemawm.window(&a);
    koemawm.state.minimize_window(&wa); // as from the bar
    panel.layer.destroy();
    panel.surface.destroy();
    koemawm.roundtrip(&mut shell);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&b)));
}

/// A window brought to the user from a hidden Área de Trabalho leaves, as
/// the active one there, the front window in sight, not one hidden in a Pilha in front of it.
#[test]
fn a_window_brought_from_a_hidden_area_does_not_leave_one_hidden_in_a_pilha_active_there() {
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
    let mut koemawm = new();
    let (mut shell, _) = koemawm.connect_shell_with_lists();
    let (mut a, mut b, mut c) = hidden_in_front_of_shown(&mut koemawm);
    let wb = koemawm.window(&b);
    koemawm.chord(&NEW_WORKSPACE);

    let activation: xdg_activation_v1::XdgActivationV1 = shell.bind(1);
    activation.get_activation_token(&shell.qh, ()).commit();
    koemawm.roundtrip(&mut shell);
    let token = shell.events.activation_token.take().expect("a token");
    let activation: xdg_activation_v1::XdgActivationV1 = a.client.bind(1);
    activation.activate(token, &a.surface);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(koemawm.window(&a)), "a came");

    koemawm.chord(&PREVIOUS_WORKSPACE);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(focused(&koemawm), Some(wb));
}
