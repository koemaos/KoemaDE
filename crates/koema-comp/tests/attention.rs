//! "Koema Comp sem tela": a window that asks for the user's attention without getting the focus (an
//! app whose activation request Koema Comp did not grant, an X11 window with its urgency hint) is told
//! to the Koema Shell, from `koema_shell_v1` version 18, until it gets the focus.
mod common;

use common::{x11::*, *};
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::input::keyboard::Keycode;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1;
use x11rb::{
    connection::Connection,
    properties::WmHints,
    protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask},
};

const KEY_TAB: Keycode = Keycode::new(15 + 8);

/// The chord of the file: Alt+Tab, in a session whose `Mod` is Alt, as the real session's default is.
const ALT_TAB: &str = "[shortcuts]\nswitch_windows = \"Alt+Tab\"\n";

/// The token `c` gets from Koema Comp, with the serial of no input.
fn token(koema_comp: &mut Headless, c: &mut TestClient) -> String {
    let activation: xdg_activation_v1::XdgActivationV1 = c.bind(1);
    let token = activation.get_activation_token(&c.qh, ());
    token.commit();
    koema_comp.roundtrip(c);
    c.events.activation_token.take().expect("a token")
}

/// `app` asks for its window to be brought to the user with `token`.
fn activate(koema_comp: &mut Headless, app: &mut App, token: String) {
    let activation: xdg_activation_v1::XdgActivationV1 = app.client.bind(1);
    activation.activate(token, &app.surface);
    koema_comp.roundtrip(&mut app.client);
}

/// What the shell was told of windows asking for attention, as (window's title, 1 or 0).
fn told(shell: &TestClient) -> Vec<(String, u32)> {
    let titles = |handle: &ZwlrForeignToplevelHandleV1| {
        let toplevels = &shell.events.toplevels;
        toplevels
            .iter()
            .find(|t| &t.handle == handle)
            .map(|t| t.title.clone())
            .unwrap()
    };
    let told = shell.events.toplevel_attentions.iter();
    told.map(|(handle, attention)| (titles(handle), *attention))
        .collect()
}

/// Two windows, "Editor" behind "Notas" which has the focus, and a Koema Shell bound at `version`
/// that has both in its list.
fn editor_behind_notas(koema_comp: &mut Headless, version: u32) -> (App, App, TestClient, KoemaShellV1) {
    let editor = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Editor".into()));
    let notas = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Notas".into()));
    let (mut shell, object) = koema_comp.connect_shell_with_lists_at(version, false);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&notas)));
    (editor, notas, shell, object)
}

/// A click on the window of `app` where the other window, a cascade step down and to the right of
/// it, does not cover it: its title bar when it is the first, its last corner when it is the second.
fn click_on(koema_comp: &mut Headless, app: &App, first: bool) {
    let geometry = koema_comp
        .state
        .space
        .element_geometry(&koema_comp.window(app))
        .unwrap();
    let (x, y) = match first {
        true => (geometry.loc.x + 60, geometry.loc.y + 14),
        false => (
            geometry.loc.x + geometry.size.w - 20,
            geometry.loc.y + geometry.size.h - 20,
        ),
    };
    koema_comp.click(f64::from(x), f64::from(y));
}

#[test]
fn a_window_whose_activation_request_is_not_granted_asks_for_attention_until_it_gets_the_focus() {
    let mut koema_comp = Headless::new();
    let (mut editor, mut notas, mut shell, _object) = editor_behind_notas(&mut koema_comp, 18);
    assert_eq!(told(&shell), [], "nothing asks");
    // the Editor asks with a token of its own, which is not an input: not granted
    let own = token(&mut koema_comp, &mut editor.client);
    activate(&mut koema_comp, &mut editor, own);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(koema_comp.window(&notas)),
        "no focus given"
    );
    assert_eq!(told(&shell), [("Editor".into(), 1)]);
    // asking again changes nothing
    let again = token(&mut koema_comp, &mut editor.client);
    activate(&mut koema_comp, &mut editor, again);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(told(&shell), [("Editor".into(), 1)], "told once");
    // the active window asking for itself is not asking: it has what it asks for
    let own = token(&mut koema_comp, &mut notas.client);
    activate(&mut koema_comp, &mut notas, own);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        told(&shell),
        [("Editor".into(), 1)],
        "the active window does not ask"
    );
    // a click on the Editor gives it the focus, which ends the request
    click_on(&mut koema_comp, &editor, true);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(koema_comp.window(&editor))
    );
    assert_eq!(told(&shell), [("Editor".into(), 1), ("Editor".into(), 0)]);
    // and when it loses the focus again it does not ask again
    click_on(&mut koema_comp, &notas, false);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        told(&shell),
        [("Editor".into(), 1), ("Editor".into(), 0)],
        "told once"
    );
}

#[test]
fn the_focus_by_any_way_ends_the_request_the_bars_activation_and_the_switcher_too() {
    let mut koema_comp = Headless::new();
    koema_comp.configure("attention-switcher", ALT_TAB);
    let (mut editor, notas, mut shell, _object) = editor_behind_notas(&mut koema_comp, 18);
    let seat = shell.bind::<wayland_client::protocol::wl_seat::WlSeat>(9);
    let ask = |koema_comp: &mut Headless, editor: &mut App| {
        let own = token(koema_comp, &mut editor.client);
        activate(koema_comp, editor, own);
    };
    ask(&mut koema_comp, &mut editor);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(told(&shell), [("Editor".into(), 1)]);
    // a click on its icon in the bar: the window list's `activate`
    shell.toplevel("Editor").handle.activate(&seat);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(told(&shell), [("Editor".into(), 1), ("Editor".into(), 0)]);
    // asks again, while the Notas has the focus
    click_on(&mut koema_comp, &notas, false);
    ask(&mut koema_comp, &mut editor);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(told(&shell).last(), Some(&("Editor".into(), 1)));
    // the user brings it by Alt+Tab, which is the compositor's own switch
    koema_comp.chord(&[KEY_LEFTALT, KEY_TAB]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(told(&shell).last(), Some(&("Editor".into(), 0)));
}

#[test]
fn a_shell_that_binds_after_the_request_is_told_it() {
    let mut koema_comp = Headless::new();
    let editor = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Editor".into()));
    let mut editor = editor;
    let _notas = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Notas".into()));
    let own = token(&mut koema_comp, &mut editor.client);
    activate(&mut koema_comp, &mut editor, own);
    let (mut shell, _object) = koema_comp.connect_shell_with_lists_at(18, false);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(told(&shell), [("Editor".into(), 1)]);
}

#[test]
fn a_shell_of_version_17_hears_nothing_of_it_and_the_connection_stays_up() {
    let mut koema_comp = Headless::new();
    let (mut editor, _notas, mut shell, _object) = editor_behind_notas(&mut koema_comp, 17);
    let own = token(&mut koema_comp, &mut editor.client);
    activate(&mut koema_comp, &mut editor, own);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(told(&shell), [], "the event is of version 18");
    // the rest of what it is told goes on: a window opened later reaches its list
    let _later = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Depois".into()));
    koema_comp.roundtrip(&mut shell);
    assert!(shell.listed_titles().contains(&"Depois"));
}

#[test]
fn an_x11_window_with_its_urgency_hint_or_its_demand_asks_for_attention_until_it_gets_the_focus() {
    let mut koema_comp = XHeadless::new();
    let hinted = koema_comp.open_x11_app("Urgente", false);
    let demanding = koema_comp.open_x11_app("Pedindo", false);
    let front = koema_comp.open_x11_app("Na frente", false);
    let (mut shell, _object) = koema_comp.connect_shell_with_lists_at(18, false);
    // the window list names the windows
    koema_comp.pump_until("the shell to list the windows", |k| {
        k.roundtrip(&mut shell);
        shell.listed_titles().len() == 3
    });
    assert_eq!(koema_comp.state.focused_window(), koema_comp.x11_window(&front));
    assert_eq!(told(&shell), []);
    // the app sets WM_HINTS with the urgency flag
    let (conn, window) = (hinted.conn.clone(), hinted.window);
    koema_comp.run(move || {
        let hints = WmHints {
            urgent: true,
            ..WmHints::default()
        };
        hints.set(&*conn, window).unwrap().check().unwrap();
        conn.flush().unwrap();
    });
    // and the other one asks by `_NET_WM_STATE_DEMANDS_ATTENTION`
    let (conn, window) = (demanding.conn.clone(), demanding.window);
    koema_comp.run(move || {
        let state = intern(&conn, "_NET_WM_STATE");
        let demands = intern(&conn, "_NET_WM_STATE_DEMANDS_ATTENTION");
        let root = conn.setup().roots[0].root;
        let message = ClientMessageEvent::new(32, window, state, [1, demands, 0, 1, 0]);
        let to_wm = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        conn.send_event(false, root, to_wm, message).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("both windows to ask", |k| {
        k.roundtrip(&mut shell);
        told(&shell).len() == 2
    });
    let mut asked = told(&shell);
    asked.sort();
    assert_eq!(asked, [("Pedindo".into(), 1), ("Urgente".into(), 1)]);
    // the app takes its urgency hint off: the request ends
    let (conn, window) = (hinted.conn.clone(), hinted.window);
    koema_comp.run(move || {
        WmHints::default().set(&*conn, window).unwrap().check().unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("the request to end", |k| {
        k.roundtrip(&mut shell);
        told(&shell).contains(&("Urgente".into(), 0))
    });
    // the other gets the focus
    let (conn, window) = (demanding.conn.clone(), demanding.window);
    koema_comp.run(move || {
        let kind = intern(&conn, "_NET_ACTIVE_WINDOW");
        let root = conn.setup().roots[0].root;
        let message = ClientMessageEvent::new(32, window, kind, [1, 0, 0, 0, 0]);
        let to_wm = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        conn.send_event(false, root, to_wm, message).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("the request to end by the focus", |k| {
        k.roundtrip(&mut shell);
        told(&shell).contains(&("Pedindo".into(), 0))
    });
}
