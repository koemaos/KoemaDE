//! "koemaWM sem tela": "mostrar a área de trabalho".

mod common;

use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use koemawm::window::WindowElement;
use serde_json::Value;

use common::*;

fn answer(koemawm: &mut Headless, request: &str) -> Value {
    let reply = koemawm::query::answer(&mut koemawm.state, request.as_bytes());
    serde_json::from_slice(&reply).unwrap()
}

/// The `show-desktop` command, done.
fn show_desktop(koemawm: &mut Headless, apps: &mut [&mut App]) {
    let reply = answer(koemawm, r#"{"command":"show-desktop"}"#);
    assert_eq!(reply["ok"], Value::Null, "{reply}");
    assert!(reply.get("error").is_none(), "{reply}");
    koemawm.sync(apps);
}

fn command(koemawm: &mut Headless, apps: &mut [&mut App], name: &str) {
    let reply = answer(koemawm, &format!(r#"{{"command":"{name}"}}"#));
    assert!(reply.get("error").is_none(), "{name}: {reply}");
    koemawm.sync(apps);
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

fn minimized(koemawm: &Headless, windows: &[&WindowElement]) -> Vec<bool> {
    windows.iter().map(|w| koemawm.state.is_minimized(w)).collect()
}

/// Three floating windows, the last one in front and with the keyboard.
fn three(koemawm: &mut Headless) -> [App; 3] {
    let apps = [(300, 200, 50, 60), (400, 250, 200, 150), (350, 220, 400, 100)];
    apps.map(|(width, height, x, y)| {
        let app = koemawm.open_app(width, height);
        koemawm.place(&app, x, y);
        app
    })
}

#[test]
fn it_minimises_every_window_in_sight_and_asked_again_brings_them_back_as_they_were() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    assert!(!koemawm.state.desktop_is_shown(&output));
    show_desktop(&mut koemawm, &mut []);
    assert!(
        !koemawm.state.desktop_is_shown(&output),
        "nothing to minimise, nothing to bring back"
    );

    let [mut a, mut b, mut c] = three(&mut koemawm);
    // the middle one gets the keyboard, and so the front
    let wb = koemawm.window(&b);
    koemawm.click(210.0, 390.0);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    let before = koemawm.stacking();
    let places: Vec<_> = [&a, &b, &c].map(|app| koemawm.geometry(app)).into();
    assert_eq!(before.last(), Some(&wb));

    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(koemawm.stacking().is_empty(), "none in sight");
    assert_eq!(minimized(&koemawm, &before.iter().collect::<Vec<_>>()), [true; 3]);
    assert_eq!(koemawm.state.focused_window(), None);
    assert!(koemawm.state.desktop_is_shown(&output));

    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.stacking(), before, "the same order");
    assert_eq!(
        koemawm.state.focused_window(),
        Some(wb),
        "the keyboard where it was"
    );
    assert_eq!(Vec::from([&a, &b, &c].map(|app| koemawm.geometry(app))), places);
    assert!(!koemawm.state.desktop_is_shown(&output));

    // and once more, from the start
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(koemawm.stacking().is_empty());
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.stacking(), before);
}

#[test]
fn a_window_closed_meanwhile_undoes_the_memory() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let [mut a, mut b, c] = three(&mut koemawm);
    let (wa, wb) = (koemawm.window(&a), koemawm.window(&b));
    show_desktop(&mut koemawm, &mut [&mut a, &mut b]);

    c.toplevel.destroy();
    c.surface.destroy();
    let mut c = c.client;
    koemawm.roundtrip(&mut c);
    assert!(!koemawm.state.desktop_is_shown(&output));

    show_desktop(&mut koemawm, &mut [&mut a, &mut b]);
    assert_eq!(
        minimized(&koemawm, &[&wa, &wb]),
        [true, true],
        "the others stay minimised"
    );
    assert!(koemawm.stacking().is_empty());
}

#[test]
fn a_window_opened_meanwhile_is_minimised_and_is_the_one_brought_back() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let [mut a, mut b, mut c] = three(&mut koemawm);
    let old = [&a, &b, &c].map(|app| koemawm.window(app));
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    let mut new = koemawm.open_app(200, 200);
    let wn = koemawm.window(&new);
    assert!(!koemawm.state.desktop_is_shown(&output));
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut new]);
    assert!(koemawm.state.is_minimized(&wn));
    assert!(koemawm.stacking().is_empty());

    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c, &mut new]);
    assert_eq!(koemawm.stacking(), [wn], "only the ones of the last time");
    assert_eq!(minimized(&koemawm, &old.iter().collect::<Vec<_>>()), [true; 3]);
}

#[test]
fn a_window_minimised_or_brought_back_by_hand_undoes_the_memory() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let [mut a, mut b, mut c] = three(&mut koemawm);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koemawm.window(app));
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    // brought back by hand: in sight, so the next one minimises it
    koemawm.state.unminimize_window(&wa);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(!koemawm.state.desktop_is_shown(&output));
    // and minimised by hand again: nothing in sight, but not as it was left
    koemawm.state.minimize_window(&wa);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    assert!(!koemawm.state.desktop_is_shown(&output));
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        minimized(&koemawm, &[&wa, &wb, &wc]),
        [true; 3],
        "nothing comes back"
    );

    // another one minimised by hand after it
    koemawm.state.unminimize_window(&wa);
    koemawm.state.unminimize_window(&wb);
    koemawm.sync(&mut [&mut a, &mut b, &mut c]);
    koemawm.state.minimize_window(&wb);
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert!(koemawm.state.desktop_is_shown(&output));
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        minimized(&koemawm, &[&wa, &wb, &wc]),
        [false, true, true],
        "only the one it minimised"
    );
}

#[test]
fn another_area_shown_in_between_keeps_the_memory_and_a_window_sent_away_undoes_it() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let [mut a, mut b, mut c] = three(&mut koemawm);
    let [wa, wb, wc] = [&a, &b, &c].map(|app| koemawm.window(app));
    let before = koemawm.stacking();
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);

    command(&mut koemawm, &mut [&mut a, &mut b, &mut c], "new-workspace");
    assert!(
        !koemawm.state.desktop_is_shown(&output),
        "the new one has nothing to bring back"
    );
    command(&mut koemawm, &mut [&mut a, &mut b, &mut c], "previous-workspace");
    assert!(koemawm.state.desktop_is_shown(&output));
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(koemawm.stacking(), before);

    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    let request = format!(
        r#"{{"command":"send-window-to-next-workspace","window":{}}}"#,
        wc.number()
    );
    assert!(answer(&mut koemawm, &request).get("error").is_none());
    assert!(!koemawm.state.desktop_is_shown(&output));
    show_desktop(&mut koemawm, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(minimized(&koemawm, &[&wa, &wb]), [true, true]);
}

fn workspace(koemawm: &mut Headless) -> Value {
    answer(koemawm, r#"{"query":"workspaces"}"#)["ok"][0].take()
}

#[test]
fn in_tiling_the_windows_come_back_to_their_places_and_each_pilha_shows_the_one_it_showed() {
    let mut koemawm = Headless::new();
    koemawm.without_tiling_room();
    let [mut a, mut b, mut c] = three(&mut koemawm);
    let mut d = koemawm.open_app(300, 300);
    macro_rules! apps {
        () => {
            &mut [&mut a, &mut b, &mut c, &mut d]
        };
    }
    command(&mut koemawm, apps!(), "toggle-tiling");
    settle(&mut koemawm, apps!());
    // a Pilha beside other windows, showing the one that is not its first
    for direction in ["stack-left", "stack-up", "stack-right", "stack-down"] {
        command(&mut koemawm, apps!(), direction);
        settle(&mut koemawm, apps!());
        if workspace(&mut koemawm)["places"].as_array().unwrap().len() < 4 {
            break;
        }
    }
    command(&mut koemawm, apps!(), "stack-previous");
    settle(&mut koemawm, apps!());
    let before = workspace(&mut koemawm);
    let places = before["places"].as_array().unwrap();
    assert!(
        places.iter().any(|place| place.as_array().unwrap().len() == 2),
        "{before}"
    );
    let rectangles = [&a, &b, &c, &d].map(|app| koemawm.geometry(app));
    let (stacking, focus) = (koemawm.stacking(), koemawm.state.focused_window());

    show_desktop(&mut koemawm, apps!());
    assert!(
        koemawm.stacking().is_empty(),
        "no window of a Pilha shown in place of another"
    );
    show_desktop(&mut koemawm, apps!());
    settle(&mut koemawm, apps!());
    assert_eq!(workspace(&mut koemawm), before);
    assert_eq!([&a, &b, &c, &d].map(|app| koemawm.geometry(app)), rectangles);
    assert_eq!(koemawm.state.focused_window(), focus);
    let mut now = koemawm.stacking();
    let mut then = stacking;
    now.sort_by_key(|w| w.number());
    then.sort_by_key(|w| w.number());
    assert_eq!(now, then, "the same windows in the space");

    // and in monóculo
    command(&mut koemawm, apps!(), "toggle-monocle");
    settle(&mut koemawm, apps!());
    let before = workspace(&mut koemawm);
    assert!(!before["monocle"].is_null());
    let rectangles = [&a, &b, &c, &d].map(|app| koemawm.geometry(app));
    show_desktop(&mut koemawm, apps!());
    assert!(koemawm.stacking().is_empty());
    show_desktop(&mut koemawm, apps!());
    settle(&mut koemawm, apps!());
    assert_eq!(workspace(&mut koemawm), before);
    assert_eq!([&a, &b, &c, &d].map(|app| koemawm.geometry(app)), rectangles);
}

#[test]
fn each_monitor_has_its_own_and_the_koema_shell_asks_for_one_and_is_told() {
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    let second = koemawm.add_output(OUTPUT_SIZE);
    let (mut old, _) = koemawm.connect_shell_at(9);
    let old_outputs = [old.bind_output(0), old.bind_output(1)];
    let mut shell = koemawm.connect_shell();
    let koema_shell: KoemaShellV1 = shell.bind(10);
    let outputs = [shell.bind_output(0), shell.bind_output(1)];
    let origin = koemawm.state.space.output_geometry(&second).unwrap().loc;
    let mut there = koemawm.open_app(300, 200);
    koemawm.place(&there, origin.x + 100, origin.y + 100);
    let mut here = koemawm.open_app(300, 200);
    koemawm.place(&here, 100, 100);
    let (wh, wt) = (koemawm.window(&here), koemawm.window(&there));
    koemawm.roundtrip(&mut shell);
    let told = |shell: &mut TestClient| std::mem::take(&mut shell.events.desktops_shown);
    let mut first_told = told(&mut shell);
    first_told.sort_by_key(|(output, _)| *output != outputs[0]);
    assert_eq!(
        first_told,
        [(outputs[0].clone(), 0), (outputs[1].clone(), 0)],
        "once each is bound"
    );

    koema_shell.show_desktop(&outputs[1]);
    koemawm.roundtrip(&mut shell);
    koemawm.sync(&mut [&mut here, &mut there]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        minimized(&koemawm, &[&wh, &wt]),
        [false, true],
        "only that monitor's"
    );
    assert!(koemawm.state.desktop_is_shown(&second) && !koemawm.state.desktop_is_shown(&first));
    assert_eq!(told(&mut shell), [(outputs[1].clone(), 1)]);

    koema_shell.show_desktop(&outputs[1]);
    koemawm.roundtrip(&mut shell);
    koemawm.sync(&mut [&mut here, &mut there]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(minimized(&koemawm, &[&wh, &wt]), [false, false]);
    assert_eq!(told(&mut shell), [(outputs[1].clone(), 0)]);

    koemawm.roundtrip(&mut old);
    assert!(
        old.events.desktops_shown.is_empty(),
        "an older Koema Shell is not told"
    );
    drop(old_outputs);
}

#[test]
fn locked_nothing_is_minimised() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let koema_shell: KoemaShellV1 = shell.bind(10);
    let output = shell.bind_output(0);
    let mut app = koemawm.open_app(300, 200);
    let window = koemawm.window(&app);
    koemawm.roundtrip(&mut shell);
    let _lock = koemawm.lock_session();

    koema_shell.show_desktop(&output);
    koemawm.roundtrip(&mut shell);
    koemawm.sync(&mut [&mut app]);
    assert!(!koemawm.state.is_minimized(&window));
    let reply = answer(&mut koemawm, r#"{"command":"show-desktop"}"#);
    assert_eq!(reply["error"], koemawm::query::LOCKED);
    assert!(!koemawm.state.is_minimized(&window));
}

#[test]
fn the_command_takes_neither_a_window_nor_an_area() {
    let mut koemawm = Headless::new();
    let reply = answer(&mut koemawm, r#"{"command":"show-desktop","workspace":1}"#);
    assert_eq!(reply["error"], "show-desktop does not take \"workspace\"");
}

/// With two monitors, the shortcut and the command act on the monitor of the
/// active window and, with none, as after the desktop is shown, on the pointer's: each monitor
/// shows and gives back its own, wherever the pointer went in between.
#[test]
fn asked_again_with_the_pointer_on_another_monitor_it_acts_on_that_one() {
    let mut koemawm = Headless::new();
    let first = koemawm.output.clone();
    let second = koemawm.add_output(OUTPUT_SIZE);
    let origin = koemawm.state.space.output_geometry(&second).unwrap().loc;
    let mut there = koemawm.open_app(300, 200);
    koemawm.place(&there, origin.x + 100, origin.y + 100);
    let mut here = koemawm.open_app(300, 200);
    koemawm.place(&here, 100, 100);
    let (wh, wt) = (koemawm.window(&here), koemawm.window(&there));
    koemawm.motion(200.0, 150.0);
    let shown = |k: &Headless| {
        (
            k.state.desktop_is_shown(&first),
            k.state.desktop_is_shown(&second),
        )
    };

    show_desktop(&mut koemawm, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koemawm, &[&wh, &wt]),
        [true, false],
        "the active window's monitor"
    );
    assert_eq!(koemawm.state.focused_window(), None);

    // no window is active now: the pointer says which monitor
    koemawm.motion(f64::from(origin.x) + 50.0, 50.0);
    show_desktop(&mut koemawm, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koemawm, &[&wh, &wt]),
        [true, true],
        "the other shows its own"
    );
    assert_eq!(shown(&koemawm), (true, true));

    show_desktop(&mut koemawm, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koemawm, &[&wh, &wt]),
        [true, false],
        "and gives its own back"
    );
    assert_eq!(shown(&koemawm), (true, false), "the first one's is kept");

    // a window is active again, on the second monitor: the pointer no longer says
    koemawm.motion(200.0, 150.0);
    show_desktop(&mut koemawm, &mut [&mut here, &mut there]);
    assert_eq!(minimized(&koemawm, &[&wh, &wt]), [true, true]);
    show_desktop(&mut koemawm, &mut [&mut here, &mut there]);
    assert_eq!(
        minimized(&koemawm, &[&wh, &wt]),
        [false, true],
        "the first gives back, by the pointer"
    );
}
