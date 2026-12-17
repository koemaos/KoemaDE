//! "Koema Comp sem tela": "mostrar a área de trabalho".

mod common;

use koema_comp::window::WindowElement;
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use serde_json::Value;

use common::*;

fn answer(koema_comp: &mut Headless, request: &str) -> Value {
    let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    serde_json::from_slice(&reply).unwrap()
}

/// The `show-desktop` command, done.
fn show_desktop(koema_comp: &mut Headless, apps: &mut [&mut App]) {
    let reply = answer(koema_comp, r#"{"command":"show-desktop"}"#);
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(reply.get("error").is_none(), "{reply}");
    koema_comp.sync(apps);
}

fn command(koema_comp: &mut Headless, apps: &mut [&mut App], name: &str) {
    let reply = answer(koema_comp, &format!(r#"{{"command":"{name}"}}"#));
    assert!(reply.get("error").is_none(), "{name}: {reply}");
    koema_comp.sync(apps);
}

/// Each app that was asked something hears it and draws the size asked, as apps do.
fn settle(koema_comp: &mut Headless, apps: &mut [&mut App]) {
    for app in apps {
        let heard = app.client.events.xdg_configures.len();
        koema_comp.roundtrip(&mut app.client);
        if app.client.events.xdg_configures.len() > heard {
            koema_comp.redraw_at_configured_size(app);
        }
    }
}

fn minimized(koema_comp: &Headless, windows: &[&WindowElement]) -> Vec<bool> {
    windows.iter().map(|w| koema_comp.state.is_minimized(w)).collect()
}

/// Three floating windows, the last one in front and with the keyboard.
fn three(koema_comp: &mut Headless) -> [App; 3] {
    let apps = [(300, 200, 50, 60), (400, 250, 200, 150), (350, 220, 400, 100)];
    apps.map(|(width, height, x, y)| {
        let app = koema_comp.open_app(width, height);
        koema_comp.place(&app, x, y);
        app
    })
}

#[test]
fn it_minimises_every_window_in_sight_and_asked_again_brings_them_back_as_they_were() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut []);
    assert!(
        !koema_comp.state.desktop_is_shown(&output),
        "nothing to minimise, nothing to bring back"
    );

    let [mut a, mut b, mut c] = three(&mut koema_comp);
    // the middle one gets the keyboard, and so the front
    let wb = koema_comp.window(&b);
    koema_comp.click(210.0, 390.0);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    let before = koema_comp.stacking();
    let places: Vec<_> = [&a, &b, &c].map(|app| koema_comp.geometry(app)).into();
    assert_eq!(before.last(), Some(&wb));

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert!(koema_comp.stacking().is_empty(), "none in sight");
    assert_eq!(
        minimized(&koema_comp, &before.iter().collect::<Vec<_>>()),
        [true; 3]
    );
    assert_eq!(koema_comp.state.focused_window(), None);
    assert!(koema_comp.state.desktop_is_shown(&output));

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koema_comp.stacking(), before, "the same order");
    assert_eq!(
        koema_comp.state.focused_window(),
        Some(wb),
        "the keyboard where it was"
    );
    assert_eq!(
        Vec::from([&a, &b, &c].map(|app| koema_comp.geometry(app))),
        places
    );
    assert!(!koema_comp.state.desktop_is_shown(&output));

    // and once more, from the start
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert!(koema_comp.stacking().is_empty());
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koema_comp.stacking(), before);
}

#[test]
fn a_window_closed_meanwhile_undoes_the_memory() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, mut b, c] = three(&mut koema_comp);
    let (wa, wb) = (koema_comp.window(&a), koema_comp.window(&b));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b]);

    c.toplevel.destroy();
    c.surface.destroy();
    let mut c = c.client;
    koema_comp.roundtrip(&mut c);
    assert!(!koema_comp.state.desktop_is_shown(&output));

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b]);
    assert_eq!(
        minimized(&koema_comp, &[&wa, &wb]),
        [true, true],
        "the others stay minimised"
    );
    assert!(koema_comp.stacking().is_empty());
}

#[test]
fn a_window_opened_meanwhile_is_minimised_and_is_the_one_brought_back() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, mut b, mut c] = three(&mut koema_comp);
    let old = [&a, &b, &c].map(|app| koema_comp.window(app));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);

    let mut new = koema_comp.open_app(200, 200);
    let wn = koema_comp.window(&new);
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c, &mut new]);
    assert!(koema_comp.state.is_minimized(&wn));
    assert!(koema_comp.stacking().is_empty());

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c, &mut new]);
    assert_eq!(koema_comp.stacking(), [wn], "only the ones of the last time");
    assert_eq!(minimized(&koema_comp, &old.iter().collect::<Vec<_>>()), [true; 3]);
}

#[test]
fn a_window_minimised_or_brought_back_by_hand_undoes_the_memory() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, mut b, mut c] = three(&mut koema_comp);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koema_comp.window(app));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);

    // brought back by hand: in sight, so the next one minimises it
    koema_comp.state.unminimize_window(&wa);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(!koema_comp.state.desktop_is_shown(&output));
    // and minimised by hand again: nothing in sight, but not as it was left
    koema_comp.state.minimize_window(&wa);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        minimized(&koema_comp, &[&wa, &wb, &wc]),
        [true; 3],
        "nothing comes back"
    );

    // another one minimised by hand after it
    koema_comp.state.unminimize_window(&wa);
    koema_comp.state.unminimize_window(&wb);
    koema_comp.sync(&mut [&mut a, &mut b, &mut c]);
    koema_comp.state.minimize_window(&wb);
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert!(koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        minimized(&koema_comp, &[&wa, &wb, &wc]),
        [false, true, true],
        "only the one it minimised"
    );
}

#[test]
fn another_area_shown_in_between_keeps_the_memory_and_a_window_sent_away_undoes_it() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let [mut a, mut b, mut c] = three(&mut koema_comp);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koema_comp.window(app));
    let before = koema_comp.stacking();
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);

    command(&mut koema_comp, &mut [&mut a, &mut b, &mut c], "new-workspace");
    assert!(
        !koema_comp.state.desktop_is_shown(&output),
        "the new one has nothing to bring back"
    );
    command(
        &mut koema_comp,
        &mut [&mut a, &mut b, &mut c],
        "previous-workspace",
    );
    assert!(koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koema_comp.stacking(), before);

    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    let request = format!(
        r#"{{"command":"send-window-to-next-workspace","window":{}}}"#,
        wc.number()
    );
    assert!(answer(&mut koema_comp, &request).get("error").is_none());
    assert!(!koema_comp.state.desktop_is_shown(&output));
    show_desktop(&mut koema_comp, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(minimized(&koema_comp, &[&wa, &wb]), [true, true]);
}

fn workspace(koema_comp: &mut Headless) -> Value {
    answer(koema_comp, r#"{"query":"workspaces"}"#)["ok"][0].take()
}

#[test]
fn in_tiling_the_windows_come_back_to_their_places_and_each_pilha_shows_the_one_it_showed() {
    let mut koema_comp = Headless::new();
    koema_comp.without_tiling_room();
    let [mut a, mut b, mut c] = three(&mut koema_comp);
    let mut d = koema_comp.open_app(300, 300);
    macro_rules! apps {
        () => {
            &mut [&mut a, &mut b, &mut c, &mut d]
        };
    }
    command(&mut koema_comp, apps!(), "toggle-tiling");
    settle(&mut koema_comp, apps!());
    // a Pilha beside other windows, showing the one that is not its first
    for direction in ["stack-left", "stack-up", "stack-right", "stack-down"] {
        command(&mut koema_comp, apps!(), direction);
        settle(&mut koema_comp, apps!());
        if workspace(&mut koema_comp)["places"].as_array().unwrap().len() < 4 {
            break;
        }
    }
    command(&mut koema_comp, apps!(), "stack-previous");
    settle(&mut koema_comp, apps!());
    let before = workspace(&mut koema_comp);
    let places = before["places"].as_array().unwrap();
    assert!(
        places.iter().any(|place| place.as_array().unwrap().len() == 2),
        "{before}"
    );
    let rectangles = [&a, &b, &c, &d].map(|app| koema_comp.geometry(app));
    let (stacking, focus) = (koema_comp.stacking(), koema_comp.state.focused_window());

    show_desktop(&mut koema_comp, apps!());
    assert!(
        koema_comp.stacking().is_empty(),
        "no window of a Pilha shown in place of another"
    );
    show_desktop(&mut koema_comp, apps!());
    settle(&mut koema_comp, apps!());
    assert_eq!(workspace(&mut koema_comp), before);
    assert_eq!([&a, &b, &c, &d].map(|app| koema_comp.geometry(app)), rectangles);
    assert_eq!(koema_comp.state.focused_window(), focus);
    let mut now = koema_comp.stacking();
    let mut then = stacking;
    now.sort_by_key(|w| w.number());
    then.sort_by_key(|w| w.number());
    assert_eq!(now, then, "the same windows in the space");

    // and in monóculo
    command(&mut koema_comp, apps!(), "toggle-monocle");
    settle(&mut koema_comp, apps!());
    let before = workspace(&mut koema_comp);
    assert!(!before["monocle"].is_null());
    let rectangles = [&a, &b, &c, &d].map(|app| koema_comp.geometry(app));
    show_desktop(&mut koema_comp, apps!());
    assert!(koema_comp.stacking().is_empty());
    show_desktop(&mut koema_comp, apps!());
    settle(&mut koema_comp, apps!());
    assert_eq!(workspace(&mut koema_comp), before);
    assert_eq!([&a, &b, &c, &d].map(|app| koema_comp.geometry(app)), rectangles);
}

#[test]
fn each_monitor_has_its_own_and_the_koema_shell_asks_for_one_and_is_told() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let (mut old, _) = koema_comp.connect_shell_at(9);
    let old_outputs = [old.bind_output(0), old.bind_output(1)];
    let mut shell = koema_comp.connect_shell();
    let koema_shell: KoemaShellV1 = shell.bind(10);
    let outputs = [shell.bind_output(0), shell.bind_output(1)];
    let origin = koema_comp.state.space.output_geometry(&second).unwrap().loc;
    let mut there = koema_comp.open_app(300, 200);
    koema_comp.place(&there, origin.x + 100, origin.y + 100);
    let mut here = koema_comp.open_app(300, 200);
    koema_comp.place(&here, 100, 100);
    let (wh, wt) = (koema_comp.window(&here), koema_comp.window(&there));
    koema_comp.roundtrip(&mut shell);
    let told = |shell: &mut TestClient| std::mem::take(&mut shell.events.desktops_shown);
    let mut first_told = told(&mut shell);
    first_told.sort_by_key(|(output, _)| *output != outputs[0]);
    assert_eq!(
        first_told,
        [(outputs[0].clone(), 0), (outputs[1].clone(), 0)],
        "once each is bound"
    );

    koema_shell.show_desktop(&outputs[1]);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut here, &mut there]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [false, true],
        "only that monitor's"
    );
    assert!(koema_comp.state.desktop_is_shown(&second) && !koema_comp.state.desktop_is_shown(&first));
    assert_eq!(told(&mut shell), [(outputs[1].clone(), 1)]);

    koema_shell.show_desktop(&outputs[1]);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut here, &mut there]);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(minimized(&koema_comp, &[&wh, &wt]), [false, false]);
    assert_eq!(told(&mut shell), [(outputs[1].clone(), 0)]);

    koema_comp.roundtrip(&mut old);
    assert!(
        old.events.desktops_shown.is_empty(),
        "an older Koema Shell is not told"
    );
    drop(old_outputs);
}

#[test]
fn locked_nothing_is_minimised() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let koema_shell: KoemaShellV1 = shell.bind(10);
    let output = shell.bind_output(0);
    let mut app = koema_comp.open_app(300, 200);
    let window = koema_comp.window(&app);
    koema_comp.roundtrip(&mut shell);
    let _lock = koema_comp.lock_session();

    koema_shell.show_desktop(&output);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);
    assert!(!koema_comp.state.is_minimized(&window));
    let reply = answer(&mut koema_comp, r#"{"command":"show-desktop"}"#);
    assert_eq!(reply["error"], koema_comp::query::LOCKED);
    assert!(!koema_comp.state.is_minimized(&window));
}

#[test]
fn the_command_takes_neither_a_window_nor_an_area() {
    let mut koema_comp = Headless::new();
    let reply = answer(&mut koema_comp, r#"{"command":"show-desktop","workspace":1}"#);
    assert_eq!(reply["error"], "show-desktop does not take \"workspace\"");
}

/// With two monitors, the shortcut and the command act on the monitor of the
/// active window and, with none, as after the desktop is shown, on the pointer's: each monitor
/// shows and gives back its own, wherever the pointer went in between.
#[test]
fn asked_again_with_the_pointer_on_another_monitor_it_acts_on_that_one() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let origin = koema_comp.state.space.output_geometry(&second).unwrap().loc;
    let mut there = koema_comp.open_app(300, 200);
    koema_comp.place(&there, origin.x + 100, origin.y + 100);
    let mut here = koema_comp.open_app(300, 200);
    koema_comp.place(&here, 100, 100);
    let (wh, wt) = (koema_comp.window(&here), koema_comp.window(&there));
    koema_comp.motion(200.0, 150.0);
    let shown = |k: &Headless| {
        (
            k.state.desktop_is_shown(&first),
            k.state.desktop_is_shown(&second),
        )
    };

    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [true, false],
        "the active window's monitor"
    );
    assert_eq!(koema_comp.state.focused_window(), None);

    // no window is active now: the pointer says which monitor
    koema_comp.motion(f64::from(origin.x) + 50.0, 50.0);
    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [true, true],
        "the other shows its own"
    );
    assert_eq!(shown(&koema_comp), (true, true));

    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [true, false],
        "and gives its own back"
    );
    assert_eq!(shown(&koema_comp), (true, false), "the first one's is kept");

    // a window is active again, on the second monitor: the pointer no longer says
    koema_comp.motion(200.0, 150.0);
    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(minimized(&koema_comp, &[&wh, &wt]), [true, true]);
    show_desktop(&mut koema_comp, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koema_comp, &[&wh, &wt]),
        [false, true],
        "the first gives back, by the pointer"
    );
}
