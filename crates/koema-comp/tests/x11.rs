//! Common X11 windows, with test apps connected to the XWayland of a headless Koema Comp.

mod common;

use common::{x11::*, *};
use koema_comp::{BTN_LEFT, BTN_RIGHT, frame::TITLE_BAR_HEIGHT, render::BackgroundEffects};
use std::os::fd::AsRawFd;

use rustix::process::{Signal, pidfd_send_signal};
use smithay::{
    reexports::wayland_server::Resource,
    utils::{Point, Rectangle},
    wayland::seat::WaylandFocus,
    xwayland::XWaylandClientData,
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{ClientMessageEvent, ConnectionExt, EventMask},
    },
};

/// The title bar Koema Comp draws above the X11 test apps' content.
const BAR: i16 = TITLE_BAR_HEIGHT as i16;

/// An X11 window is in the `windows` query, its class as the `app_id`.
#[test]
fn an_x11_window_is_told_by_the_windows_query_with_its_number_and_class() {
    let mut koema_comp = XHeadless::new();
    let app = koema_comp.open_x11_app("Janela X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    let reply = koema_comp::query::answer(&mut koema_comp.state, br#"{"query":"windows"}"#);
    let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
    let told = &reply["ok"][0];
    assert_eq!(told["id"], window.number());
    assert_eq!(told["app_id"], "KoemaX11Test");
    assert_eq!(told["title"], "Janela X11");
    assert_eq!(told["focused"], true);
    assert_eq!(reply["ok"].as_array().unwrap().len(), 1);
}

/// A sandbox with the network reaches every abstract socket of the machine, and through the X11 one
/// the keys and the windows of the X11 apps: the only socket is the file.
#[test]
fn xwayland_has_a_socket_file_and_no_abstract_one() {
    let mut koema_comp = XHeadless::new();
    let _app = koema_comp.open_x11_app("X11", false);
    let file = format!("/tmp/.X11-unix/X{}", &koema_comp.display()[1..]);
    let open = std::fs::read_to_string("/proc/net/unix").unwrap();
    let names: Vec<&str> = open.lines().filter_map(|line| line.split(' ').next_back()).collect();
    assert!(names.contains(&file.as_str()), "{file}");
    assert!(!names.contains(&format!("@{file}").as_str()), "@{file}");
}

#[test]
fn an_x11_app_opens_as_a_window_with_its_title_and_class_and_gets_the_focus() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("Janela X11", false);

    let window = koema_comp.x11_window(&app).unwrap();
    assert_eq!(window.title(), "Janela X11");
    assert_eq!(window.class(), "KoemaX11Test");
    let focus = koema_comp.state.focused_window();
    assert_eq!(focus, Some(window));
    koema_comp.wait_for_event(&mut app, "the app to get the X11 focus", |e| {
        matches!(e, Event::FocusIn(_))
    });
}

#[test]
fn an_x11_window_is_drawn_like_the_others() {
    let mut koema_comp = XHeadless::new();
    let _app = koema_comp.open_x11_app("X11", false);
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();

    let image = render(&mut koema_comp, &mut effects, &mut renderer);
    assert_eq!(red_at(&image, 150, 100), 255, "the app's red background");
    assert_ne!(red_at(&image, 400, 300), 255, "nothing past the window's edge");
}

#[test]
fn clicking_an_x11_window_focuses_and_raises_it_and_it_gets_the_buttons_and_keys() {
    let mut koema_comp = XHeadless::new();
    let mut x11 = koema_comp.open_x11_app("X11", false);
    // a Wayland window in front, covering the X11 window's right part
    let wayland = koema_comp.open_app(300, 200);
    koema_comp.place(&wayland, 200, 0);
    assert_eq!(koema_comp.stacking().last(), Some(&koema_comp.window(&wayland)));

    koema_comp.click(50.0, 50.0);
    let window = koema_comp.x11_window(&x11).unwrap();
    assert_eq!(koema_comp.stacking().last(), Some(&window));
    let focus = koema_comp.state.focused_window();
    assert_eq!(focus, Some(window));
    koema_comp.wait_for_event(
        &mut x11,
        "the app to get the left button",
        |e| matches!(e, Event::ButtonPress(press) if press.detail == 1),
    );

    koema_comp.type_key(KEY_A);
    koema_comp.wait_for_event(&mut x11, "the app to get the A key", |e| {
        // X11 keycodes are evdev codes + 8
        matches!(e, Event::KeyPress(key) if key.detail as u32 == KEY_A + 8)
    });
}

#[test]
fn an_x11_window_moves_and_resizes_with_the_modifier_drag_and_the_app_is_told() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();

    koema_comp.modifier_drag(BTN_LEFT, (50.0, 50.0), (150.0, 130.0));
    assert_eq!(
        koema_comp.state.space.element_location(&window),
        Some((100, 80).into())
    );
    // X11 apps place their menus from it
    koema_comp.wait_for_event(&mut app, "the app to be told its new place", |e| {
        told(e, (100, 80 + BAR, 300, 200))
    });

    // from the bottom right corner
    koema_comp.modifier_drag(BTN_RIGHT, (350.0, 230.0), (400.0, 270.0));
    koema_comp.wait_for_event(&mut app, "the app to be told its new size", |e| {
        told(e, (100, 80 + BAR, 350, 240))
    });
    koema_comp.pump_until("the window to be drawn at its new size", |k| {
        k.state.space.element_geometry(&window)
            == Some(Rectangle::new((100, 80).into(), (350, 240 + BAR as i32).into()))
    });

    // from the top left corner the window grows up and left
    koema_comp.modifier_drag(BTN_RIGHT, (110.0, 90.0), (90.0, 70.0));
    koema_comp.wait_for_event(&mut app, "the app to be told its new size and place", |e| {
        told(e, (80, 60 + BAR, 370, 260))
    });
    assert_eq!(
        koema_comp.state.space.element_location(&window),
        Some((80, 60).into())
    );
}

#[test]
fn xwayland_starts_again_when_it_crashes_and_koema_comp_goes_on() {
    let mut koema_comp = XHeadless::new();
    let wayland = koema_comp.open_app(100, 100);
    let app = koema_comp.open_x11_app("X11", false);

    let surface = koema_comp
        .x11_window(&app)
        .unwrap()
        .wl_surface()
        .unwrap()
        .into_owned();
    let xwayland = koema_comp.state.display_handle.get_client(surface.id()).unwrap();
    let pidfd = xwayland
        .get_data::<XWaylandClientData>()
        .unwrap()
        .pidfd()
        .unwrap();
    pidfd_send_signal(pidfd, Signal::KILL).unwrap();

    koema_comp.pump_until("Koema Comp to see XWayland gone", |k| k.state.xwm.is_none());
    assert!(
        koema_comp.x11_window(&app).is_none(),
        "the X11 apps that were open are lost"
    );
    assert_eq!(koema_comp.stacking(), vec![koema_comp.window(&wayland)]);
    koema_comp.pump_until("XWayland to start again", |k| k.state.xwm.is_some());
    let _app = koema_comp.open_x11_app("De novo", false);
}

#[test]
fn xwayland_starts_with_none_of_the_signals_koema_comp_blocks_blocked() {
    let signals = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];
    let blocked_here = |signal| unsafe {
        let mut mask = std::mem::zeroed();
        libc::pthread_sigmask(libc::SIG_BLOCK, std::ptr::null(), &mut mask);
        libc::sigismember(&mask, signal) == 1
    };
    // as Koema Comp's main thread does, where XWayland starts; a test runs on its own thread
    unsafe {
        let mut mask = std::mem::zeroed();
        libc::sigemptyset(&mut mask);
        for signal in signals {
            libc::sigaddset(&mut mask, signal);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &mask, std::ptr::null_mut());
    }
    let mut koema_comp = XHeadless::new();
    let app = koema_comp.open_x11_app("X11", false);

    let surface = koema_comp
        .x11_window(&app)
        .unwrap()
        .wl_surface()
        .unwrap()
        .into_owned();
    let xwayland = koema_comp.state.display_handle.get_client(surface.id()).unwrap();
    let pidfd = xwayland
        .get_data::<XWaylandClientData>()
        .unwrap()
        .pidfd()
        .unwrap()
        .as_raw_fd();
    // its socket's credentials are Koema Comp's own: the pid comes from its pidfd
    let field = |file: String, name: &str| {
        let text = std::fs::read_to_string(file).unwrap();
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap()
            .trim()
            .to_owned()
    };
    let pid = field(format!("/proc/self/fdinfo/{pidfd}"), "Pid:");
    let blocked = field(format!("/proc/{pid}/status"), "SigBlk:");
    let blocked = u64::from_str_radix(&blocked, 16).unwrap();
    for signal in signals {
        assert_eq!(
            blocked & 1 << (signal - 1),
            0,
            "signal {signal} is blocked in XWayland"
        );
        assert!(blocked_here(signal), "Koema Comp blocks signal {signal} again");
    }
}

#[test]
fn an_x11_window_sent_to_the_next_monitor_is_told_its_new_place() {
    let mut koema_comp = XHeadless::new();
    koema_comp.add_output((1920, 1080));
    let mut app = koema_comp.open_x11_app("X11", false);

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT]);
    // its centre keeps its place relative to the monitor: (150, 116) of 1280x720, title bar
    // included, is (225, 174) of 1920x1080, on the monitor at x 1280
    let window = koema_comp.x11_window(&app).unwrap();
    assert_eq!(
        koema_comp.state.space.element_location(&window),
        Some((1355, 58).into())
    );
    koema_comp.wait_for_event(&mut app, "the app to be told its new place", |e| {
        told(e, (1355, 58 + BAR, 300, 200))
    });
}

/// The app asks to be maximised, or restored, with a `_NET_WM_STATE` message to the root.
fn ask_maximized(koema_comp: &mut XHeadless, app: &X11App, maximized: bool) {
    let states = ["_NET_WM_STATE_MAXIMIZED_VERT", "_NET_WM_STATE_MAXIMIZED_HORZ"];
    ask_state(koema_comp, app, maximized, states);
}

/// The app asks for tela cheia, or to leave it.
fn ask_fullscreen(koema_comp: &mut XHeadless, app: &X11App, fullscreen: bool) {
    ask_state(koema_comp, app, fullscreen, ["_NET_WM_STATE_FULLSCREEN", ""]);
}

/// Adds or removes one or two `_NET_WM_STATE`s ("" for none).
fn ask_state(koema_comp: &mut XHeadless, app: &X11App, add: bool, states: [&'static str; 2]) {
    let (conn, window) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        let state = intern(&conn, "_NET_WM_STATE");
        let [first, second] = states.map(|name| if name.is_empty() { 0 } else { intern(&conn, name) });
        let root = conn.setup().roots[0].root;
        // 1 adds the state, 0 removes it
        let message = ClientMessageEvent::new(32, window, state, [add as u32, first, second, 1, 0]);
        let to_wm = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        conn.send_event(false, root, to_wm, message).unwrap();
        conn.flush().unwrap();
    });
}

#[test]
fn an_x11_window_maximises_and_restores_by_shortcut_and_by_its_own_request() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    koema_comp.modifier_drag(BTN_LEFT, (50.0, 50.0), (150.0, 130.0));
    let (width, height) = OUTPUT_SIZE;

    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    assert!(window.is_maximized());
    koema_comp.wait_for_event(&mut app, "the app to fill the monitor", |e| {
        told(e, (0, BAR, width as u16, height as u16 - BAR as u16))
    });
    assert_eq!(koema_comp.state.space.element_location(&window), Some((0, 0).into()));
    // events come in order: none left from before the maximise
    app.events.clear();

    // it gets its place and size back, as a restored Wayland window does
    koema_comp.chord(&[KEY_LEFTALT, KEY_DOWN]);
    assert!(!window.is_maximized());
    koema_comp.wait_for_event(&mut app, "the app to get its place and size back", |e| {
        told(e, (100, 80 + BAR, 300, 200))
    });
    app.events.clear();
    // moved before the app draws its restored size, it keeps that size
    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_DOWN]);
    koema_comp.modifier_drag(BTN_LEFT, (150.0, 130.0), (50.0, 50.0));
    koema_comp.wait_for_event(&mut app, "the app to be moved at its restored size", |e| {
        told(e, (0, BAR, 300, 200))
    });
    app.events.clear();

    ask_maximized(&mut koema_comp, &app, true);
    koema_comp.wait_for_event(&mut app, "the app to fill the monitor on its request", |e| {
        told(e, (0, BAR, width as u16, height as u16 - BAR as u16))
    });
    assert!(window.is_maximized());
    app.events.clear();
    ask_maximized(&mut koema_comp, &app, false);
    koema_comp.wait_for_event(&mut app, "the app to be restored on its request", |e| {
        told(e, (0, BAR, 300, 200))
    });
    assert!(!window.is_maximized());
}

#[test]
fn an_x11_window_goes_fullscreen_on_its_request_and_comes_back_to_its_place() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    koema_comp.modifier_drag(BTN_LEFT, (50.0, 50.0), (150.0, 130.0));
    koema_comp.wait_for_event(&mut app, "the app to be moved", |e| {
        told(e, (100, 80 + BAR, 300, 200))
    });
    app.events.clear();
    let (width, height) = OUTPUT_SIZE;

    ask_fullscreen(&mut koema_comp, &app, true);
    koema_comp.wait_for_event(&mut app, "the app to cover the monitor", |e| {
        told(e, (0, 0, width as u16, height as u16))
    });
    assert!(window.is_fullscreen());
    let output = koema_comp.output.clone();
    assert_eq!(koema_comp.state.fullscreen_on(&output), Some(window.clone()));
    app.events.clear();

    ask_fullscreen(&mut koema_comp, &app, false);
    koema_comp.wait_for_event(&mut app, "the app to be back at its place and size", |e| {
        told(e, (100, 80 + BAR, 300, 200))
    });
    assert!(!window.is_fullscreen());
}

#[test]
fn closing_asks_an_x11_app_that_accepts_it_and_destroys_the_window_of_one_that_does_not() {
    let mut koema_comp = XHeadless::new();
    let behind = koema_comp.open_x11_app("Atrás", false);
    let mut polite = koema_comp.open_x11_app("Aceita fechar", true);

    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    let window = polite.window;
    koema_comp.wait_for_event(
        &mut polite,
        "the app to be asked to close",
        |e| matches!(e, Event::ClientMessage(m) if m.window == window),
    );
    assert!(
        koema_comp.x11_window(&polite).is_some(),
        "the app decides when to close"
    );

    // the app closes its window: the focus goes to the window behind it
    let conn = polite.conn.clone();
    koema_comp.run(move || {
        conn.destroy_window(window).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("the closed window to leave", |k| k.x11_window(&polite).is_none());
    let focus = koema_comp.state.focused_window();
    assert_eq!(focus, koema_comp.x11_window(&behind));

    // without WM_DELETE_WINDOW it is destroyed
    koema_comp.chord(&[KEY_LEFTALT, KEY_F4]);
    koema_comp.pump_until("the window to be destroyed", |k| k.x11_window(&behind).is_none());
}

/// Sends the window manager the client message `kind` about `app`'s window, as an X11 app does.
fn tell_wm(koema_comp: &mut XHeadless, app: &X11App, kind: &'static str, data: [u32; 5]) {
    let (conn, window) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        let kind = intern(&conn, kind);
        let root = conn.setup().roots[0].root;
        let message = ClientMessageEvent::new(32, window, kind, data);
        let to_wm = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        conn.send_event(false, root, to_wm, message).unwrap();
        conn.flush().unwrap();
    });
}

/// The `WM_STATE` of `app`'s window: 1 shown, 3 minimised (iconic).
fn wm_state(koema_comp: &mut XHeadless, app: &X11App) -> u32 {
    let (conn, window) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        let wm_state = intern(&conn, "WM_STATE");
        let reply = conn
            .get_property(false, window, wm_state, wm_state, 0, 2)
            .unwrap();
        reply.reply().unwrap().value32().unwrap().next().unwrap()
    })
}

#[test]
fn an_x11_app_minimises_its_window_and_its_activation_request_brings_it_back() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();

    // WM_CHANGE_STATE to IconicState, as an app's own minimise does
    tell_wm(&mut koema_comp, &app, "WM_CHANGE_STATE", [3, 0, 0, 0, 0]);
    koema_comp.pump_until("the window to be minimised", |k| k.state.is_minimized(&window));
    assert!(koema_comp.x11_window(&app).is_none(), "off screen");
    assert_eq!(wm_state(&mut koema_comp, &app), 3, "the app is told");
    app.poll();
    app.events.clear();

    // source 1: an app's own request
    tell_wm(&mut koema_comp, &app, "_NET_ACTIVE_WINDOW", [1, 0, 0, 0, 0]);
    koema_comp.pump_until("the window to come back", |k| !k.state.is_minimized(&window));
    assert_eq!(koema_comp.x11_window(&app), Some(window.clone()));
    let focus = koema_comp.state.focused_window();
    assert_eq!(focus, Some(window));
    assert_eq!(wm_state(&mut koema_comp, &app), 1);
    koema_comp.wait_for_event(&mut app, "the app to get the X11 focus", |e| {
        matches!(e, Event::FocusIn(_))
    });
}

#[test]
fn an_x11_window_unmapped_by_its_app_while_minimised_is_no_longer_kept() {
    let mut koema_comp = XHeadless::new();
    let app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    koema_comp.state.minimize_window(&window);

    let (conn, id) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        conn.unmap_window(id).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("Koema Comp to forget the window", |k| !k.state.is_minimized(&window));

    // mapped again, as an app back from the tray: a new, shown window
    let (conn, id) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        conn.map_window(id).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("the window to be shown again", |k| k.x11_window(&app).is_some());
    assert_eq!(wm_state(&mut koema_comp, &app), 1);
}

const KEY_Q: u32 = 16;

/// The layout (0 the first) that `app`'s next press of Q is typed in: bits 13 and 14 of the
/// state of an X11 key event.
fn layout_of_a_key(koema_comp: &mut XHeadless, app: &mut X11App) -> u16 {
    app.poll();
    app.events.clear();
    koema_comp.type_key(KEY_Q);
    koema_comp.wait_for_event(app, "the app to get the Q key", |e| {
        matches!(e, Event::KeyPress(_))
    });
    let state = app.events.iter().find_map(|e| match e {
        Event::KeyPress(key) => Some(u16::from(key.state)),
        _ => None,
    });
    (state.unwrap() >> 13) & 3
}

/// Trocar o layout do teclado nos aplicativos: an X11 app types in the layout
/// in force, also one that did not have the keyboard when the layout was switched.
#[test]
fn an_x11_app_types_in_the_layout_in_force_also_when_it_was_switched_in_another_window() {
    let mut koema_comp = XHeadless::new();
    koema_comp.configure(
        "x11-layouts",
        "[keyboard]\nlayouts = [{ layout = \"us\" }, { layout = \"fr\" }]\n",
    );
    // an app that speaks XKB, as the toolkits do: one that does not is told no layout in its keys
    let mut x11 = koema_comp.open_x11_app_with("X11", false, |conn, _| {
        use x11rb::protocol::xkb::ConnectionExt;
        conn.xkb_use_extension(1, 0).unwrap().reply().unwrap();
    });
    // beside the X11 window, never over it
    let wayland = koema_comp.open_app(300, 200);
    koema_comp.place(&wayland, 400, 0);
    koema_comp.click(50.0, 50.0);
    assert_eq!(koema_comp.state.focused_window(), koema_comp.x11_window(&x11));

    // XWayland has both layouts: the Q key is q in the first and a in the second (AZERTY)
    let conn = x11.conn.clone();
    koema_comp.pump_until("XWayland to have the two layouts", move |k| {
        let conn = conn.clone();
        let q = k.run(move || {
            conn.get_keyboard_mapping(KEY_Q as u8 + 8, 1)
                .unwrap()
                .reply()
                .unwrap()
        });
        q.keysyms.contains(&u32::from(b'q')) && q.keysyms.contains(&u32::from(b'a'))
    });
    assert_eq!(layout_of_a_key(&mut koema_comp, &mut x11), 0);

    // switched with the X11 window active
    koema_comp.state.switch_layout();
    assert_eq!(layout_of_a_key(&mut koema_comp, &mut x11), 1);

    // switched back with another window active: the X11 app is told when it gets the keyboard
    koema_comp.click(450.0, 50.0);
    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&wayland)));
    koema_comp.state.switch_layout();
    koema_comp.click(50.0, 50.0);
    assert_eq!(layout_of_a_key(&mut koema_comp, &mut x11), 0);

    // and the other way round
    koema_comp.click(450.0, 50.0);
    koema_comp.state.switch_layout();
    koema_comp.click(50.0, 50.0);
    assert_eq!(layout_of_a_key(&mut koema_comp, &mut x11), 1);
}

/// X11 windows go into a layout as the others do, and the app is told its
/// rectangle; out of it, each is told where it floated.
#[test]
fn x11_windows_are_tiled_like_the_others_and_told_their_rectangles() {
    const KEY_T: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(20 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let mut a = koema_comp.open_x11_app("A", false);
    let mut b = koema_comp.open_x11_app("B", false);
    let (width, height) = (OUTPUT_SIZE.0 as u16, OUTPUT_SIZE.1 as u16);
    let half = (width / 2, height - BAR as u16);

    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    // the front one is the main one
    koema_comp.wait_for_event(&mut b, "B to take the left half", |e| {
        told(e, (0, BAR, half.0, half.1))
    });
    koema_comp.wait_for_event(&mut a, "A to take the right half", |e| {
        told(e, (half.0 as i16, BAR, half.0, half.1))
    });
    assert!(koema_comp.x11_window(&a).unwrap().is_tiled());
    a.events.clear();
    b.events.clear();

    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    koema_comp.wait_for_event(&mut a, "A to float again", |e| told(e, (0, BAR, 300, 200)));
    koema_comp.wait_for_event(&mut b, "B to float again", |e| told(e, (0, BAR, 300, 200)));
    assert!(!koema_comp.x11_window(&a).unwrap().is_tiled());
}

/// X11 windows go in a Pilha as the others do: the hidden one is told the
/// piece's size too and is neither drawn nor focused, and the next one is shown with the focus.
#[test]
fn x11_windows_go_in_a_pilha_and_are_shown_in_turn() {
    use smithay::input::keyboard::Keycode;
    const KEY_T: Keycode = Keycode::new(20 + 8);
    const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
    const KEY_L: Keycode = Keycode::new(38 + 8);
    const KEY_RIGHTBRACE: Keycode = Keycode::new(27 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let mut a = koema_comp.open_x11_app("A", false);
    let mut b = koema_comp.open_x11_app("B", false);
    let (width, height) = (OUTPUT_SIZE.0 as u16, OUTPUT_SIZE.1 as u16);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    koema_comp.wait_for_event(&mut a, "A to take the right half", |e| {
        told(e, ((width / 2) as i16, BAR, width / 2, height - BAR as u16))
    });
    a.events.clear();
    b.events.clear();

    // B, the main one, focused: A comes to its Pilha, shown
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_L]);
    let whole = (0, BAR, width, height - BAR as u16);
    koema_comp.wait_for_event(&mut a, "A to take the whole area", |e| told(e, whole));
    koema_comp.wait_for_event(&mut b, "B, hidden, to take it too", |e| told(e, whole));
    let (a_window, b_window) = (koema_comp.x11_window(&a).unwrap(), koema_comp.x11_window(&b).unwrap());
    assert!(b_window.behind_monocle() && !a_window.behind_monocle());
    assert_eq!(koema_comp.state.focused_window(), Some(a_window.clone()));

    koema_comp.chord(&[KEY_LEFTALT, KEY_RIGHTBRACE]);
    assert!(!b_window.behind_monocle() && a_window.behind_monocle());
    assert_eq!(koema_comp.state.focused_window(), Some(b_window));
}

/// In an Área de Trabalho in Tiling, the X11 window `setup` makes float
/// alone, given the window of the app there, opens out of the layout and in front of it,
/// centred over that window, which fills the usable area.
fn opens_floating_in_tiling(
    setup: impl FnOnce(&x11rb::rust_connection::RustConnection, u32, u32) + Send + 'static,
) {
    const KEY_T: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(20 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let a = koema_comp.open_x11_app("A", false);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    let tiled = koema_comp.x11_window(&a).unwrap();
    let whole = Rectangle::new((0, 0).into(), OUTPUT_SIZE.into());
    koema_comp.pump_until("A to fill the layout", |k| {
        k.state.space.element_geometry(&tiled) == Some(whole)
    });

    let parent = a.window;
    let b = koema_comp
        .open_x11_app_where_koema_comp_puts_it("B", false, move |conn, window| setup(conn, window, parent));

    let floating = koema_comp.x11_window(&b).unwrap();
    assert!(!floating.is_tiled());
    assert!(tiled.is_tiled());
    assert_eq!(koema_comp.stacking().last(), Some(&floating));
    assert_eq!(koema_comp.state.space.element_geometry(&tiled), Some(whole));
    let opened = koema_comp.state.space.element_geometry(&floating).unwrap();
    assert_eq!(
        opened.loc + opened.size.downscale(2),
        (640, 360).into(),
        "centred"
    );
}

/// A rule matches an X11 window by its class, as `app_id`, and its title
/// as it is mapped: one with both opens floating, centred, out of the layout; one with the
/// class alone goes into the layout.
#[test]
fn an_x11_window_a_float_rule_matches_opens_floating_in_tiling() {
    const KEY_T: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(20 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.configure(
        "x11-rules",
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n\
         [[tiling.rules]]\napp_id = \"KoemaX11Test\"\ntitle = \"B\"\naction = \"float\"\n",
    );
    let a = koema_comp.open_x11_app("A", false);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    let tiled = koema_comp.x11_window(&a).unwrap();
    let whole = Rectangle::new((0, 0).into(), OUTPUT_SIZE.into());
    koema_comp.pump_until("A to fill the layout", |k| {
        k.state.space.element_geometry(&tiled) == Some(whole)
    });

    let b = koema_comp.open_x11_app_where_koema_comp_puts_it("B", false, |_, _| {});

    let floating = koema_comp.x11_window(&b).unwrap();
    assert!(!floating.is_tiled());
    assert!(tiled.is_tiled());
    assert_eq!(koema_comp.stacking().last(), Some(&floating));
    assert_eq!(koema_comp.state.space.element_geometry(&tiled), Some(whole));
    let opened = koema_comp.state.space.element_geometry(&floating).unwrap();
    assert_eq!(
        opened.loc + opened.size.downscale(2),
        (640, 360).into(),
        "centred"
    );
}

/// Gives `window` the `_NET_WM_WINDOW_TYPE_<kind>` type.
fn typed(conn: &x11rb::rust_connection::RustConnection, window: u32, kind: &str) {
    use x11rb::{protocol::xproto::*, wrapper::ConnectionExt as _};
    let property = intern(conn, "_NET_WM_WINDOW_TYPE");
    let kind = intern(conn, &format!("_NET_WM_WINDOW_TYPE_{kind}"));
    conn.change_property32(PropMode::REPLACE, window, property, AtomEnum::ATOM, &[kind])
        .unwrap();
}

#[test]
fn an_x11_dialog_opens_floating_in_tiling() {
    opens_floating_in_tiling(|conn, window, _| typed(conn, window, "DIALOG"));
}

#[test]
fn an_x11_utility_window_opens_floating_in_tiling() {
    opens_floating_in_tiling(|conn, window, _| typed(conn, window, "UTILITY"));
}

#[test]
fn an_x11_toolbar_opens_floating_in_tiling() {
    opens_floating_in_tiling(|conn, window, _| typed(conn, window, "TOOLBAR"));
}

#[test]
fn an_x11_splash_screen_opens_floating_in_tiling() {
    opens_floating_in_tiling(|conn, window, _| typed(conn, window, "SPLASH"));
}

#[test]
fn an_x11_modal_window_opens_floating_in_tiling() {
    opens_floating_in_tiling(|conn, window, _| {
        use x11rb::{protocol::xproto::*, wrapper::ConnectionExt as _};
        let state = intern(conn, "_NET_WM_STATE");
        let modal = intern(conn, "_NET_WM_STATE_MODAL");
        conn.change_property32(PropMode::REPLACE, window, state, AtomEnum::ATOM, &[modal])
            .unwrap();
    });
}

#[test]
fn an_x11_window_transient_for_another_opens_floating_in_tiling() {
    opens_floating_in_tiling(|conn, window, parent| {
        use x11rb::{protocol::xproto::*, wrapper::ConnectionExt as _};
        conn.change_property32(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_TRANSIENT_FOR,
            AtomEnum::WINDOW,
            &[parent],
        )
        .unwrap();
    });
}

#[test]
fn an_x11_window_of_fixed_size_opens_floating_in_tiling() {
    opens_floating_in_tiling(|conn, window, _| {
        let hints = x11rb::properties::WmSizeHints {
            min_size: Some(X11_APP_SIZE),
            max_size: Some(X11_APP_SIZE),
            ..Default::default()
        };
        hints.set_normal_hints(conn, window).unwrap();
    });
}

/// Opens an X11 app whose `WM_NORMAL_HINTS` give its smallest and largest size (0 for none).
fn open_limited(koema_comp: &mut XHeadless, title: &'static str, min: (i32, i32), max: (i32, i32)) -> X11App {
    koema_comp.open_x11_app_with(title, false, move |conn, window| {
        let hints = x11rb::properties::WmSizeHints {
            min_size: Some(min).filter(|&size| size != (0, 0)),
            max_size: Some(max).filter(|&size| size != (0, 0)),
            ..Default::default()
        };
        hints.set_normal_hints(conn, window).unwrap();
    })
}

/// An X11 window is asked a size within its `WM_NORMAL_HINTS`: one
/// smaller than its rectangle is centred in it, one bigger is cut at its edge.
#[test]
fn an_x11_window_that_does_not_take_its_rectangle_is_centred_or_cut_in_it() {
    const KEY_T: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(20 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let mut small_app = open_limited(&mut koema_comp, "small", (0, 0), (400, 300));
    let big_app = open_limited(&mut koema_comp, "big", (800, 300), (0, 0));

    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);

    // big, in front, is the main one
    let small = koema_comp.x11_window(&small_app).unwrap();
    let big = koema_comp.x11_window(&big_app).unwrap();
    let bar = TITLE_BAR_HEIGHT;
    let centred = Rectangle::new((640 + 120, (720 - 300 - bar) / 2).into(), (400, 300 + bar).into());
    let cut = Rectangle::new((0, 0).into(), (800, 720).into());
    koema_comp.pump_until("the windows in their rectangles", |k| {
        let geometry = |w| k.state.space.element_geometry(w);
        (geometry(&small), geometry(&big)) == (Some(centred), Some(cut))
    });
    assert_eq!(
        big.tile_clip(),
        Some(Rectangle::new((0, 0).into(), (640, 720).into()))
    );
    assert_eq!(small.tile_clip(), None);
    let place = (centred.loc.x as i16, (centred.loc.y + bar) as i16, 400, 300);
    koema_comp.wait_for_event(&mut small_app, "small to be told its place", |e| told(e, place));
}

const KEY_T: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(20 + 8);

/// An X11 window of the layout unmapped by its app, as one going to the
/// tray, leaves the layout; mapped again it is a new window there.
#[test]
fn an_x11_window_of_the_layout_unmapped_by_its_app_leaves_the_layout() {
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let app = koema_comp.open_x11_app("A", false);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    let old = koema_comp.x11_window(&app).unwrap();
    assert!(old.is_tiled());

    let (conn, id) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        conn.unmap_window(id).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("Koema Comp to take the window away", |k| {
        k.x11_window(&app).is_none()
    });
    assert!(!old.is_tiled(), "out of its layout");

    let (conn, id) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        conn.map_window(id).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("the window to be shown again", |k| k.x11_window(&app).is_some());
    let new = koema_comp.x11_window(&app).unwrap();
    assert!(new.is_tiled());
    let whole = Rectangle::new((0, 0).into(), OUTPUT_SIZE.into());
    koema_comp.pump_until("it alone in the layout", |k| {
        k.state.space.element_geometry(&new) == Some(whole)
    });
}

/// An X11 window, with no serial to wait for, takes its rectangle at once
/// and keeps it as it draws its new size, while a layout change waits for a Wayland one beside
/// it.
#[test]
fn an_x11_window_takes_its_rectangle_at_once_while_a_wayland_one_is_waited_for() {
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let mut x11 = koema_comp.open_x11_app("A", false);
    let wayland = koema_comp.open_app(300, 200);
    koema_comp.place(&wayland, 500, 300);
    let floating = koema_comp.geometry(&wayland);
    // the wait ends only when the Wayland window answers
    koema_comp.state.clock = koema_comp::animation::Clock::Fixed(std::time::Duration::from_secs(1));

    // the Wayland window, in front, is the main one, and does not answer
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    let told_right = (640, BAR, 640, OUTPUT_SIZE.1 as u16 - BAR as u16);
    koema_comp.wait_for_event(&mut x11, "A to be told its rectangle", |e| told(e, told_right));
    let window = koema_comp.x11_window(&x11).unwrap();
    let right = Rectangle::new((640, 0).into(), (640, OUTPUT_SIZE.1).into());
    koema_comp.pump_until("A to draw its new size in its rectangle", |k| {
        k.state.space.element_geometry(&window) == Some(right)
    });
    assert_eq!(koema_comp.geometry(&wayland), floating, "still waited for");
}

/// An X11 window of the layout takes the monóculo and swaps places
/// with its neighbour by the keyboard, the app told each new rectangle.
#[test]
fn an_x11_window_takes_the_monocle_and_swaps_places_by_the_keyboard() {
    use smithay::input::keyboard::Keycode;
    const KEY_F: Keycode = Keycode::new(33 + 8);
    const KEY_L: Keycode = Keycode::new(38 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let mut a = koema_comp.open_x11_app("A", false);
    let mut b = koema_comp.open_x11_app("B", false);
    let (width, height) = (OUTPUT_SIZE.0 as u16, OUTPUT_SIZE.1 as u16 - BAR as u16);
    let left = (0, BAR, width / 2, height);
    let right = ((width / 2) as i16, BAR, width / 2, height);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    koema_comp.wait_for_event(&mut b, "B to take the left half", |e| told(e, left));
    koema_comp.wait_for_event(&mut a, "A to take the right half", |e| told(e, right));

    b.events.clear();
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_F]);
    koema_comp.wait_for_event(&mut b, "B to fill the area", |e| told(e, (0, BAR, width, height)));
    assert!(koema_comp.x11_window(&a).unwrap().behind_monocle());
    b.events.clear();
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_F]);
    koema_comp.wait_for_event(&mut b, "B back on the left", |e| told(e, left));
    assert!(!koema_comp.x11_window(&a).unwrap().behind_monocle());

    a.events.clear();
    b.events.clear();
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_L]);
    koema_comp.wait_for_event(&mut b, "B to go right", |e| told(e, right));
    koema_comp.wait_for_event(&mut a, "A to go left", |e| told(e, left));
    assert_eq!(
        koema_comp.state.focused_window(),
        koema_comp.x11_window(&b),
        "the focus goes with it"
    );
}

/// An X11 window a `workspace` rule matches opens on that hidden Área de
/// Trabalho, without the focus, which stays where it was; going there, it is shown and focused.
#[test]
fn an_x11_window_a_rule_sends_to_a_hidden_area_opens_there_without_the_focus() {
    use smithay::input::keyboard::Keycode;
    const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
    const KEY_D: Keycode = Keycode::new(32 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.configure(
        "x11-rules-workspace",
        "[[tiling.rules]]\napp_id = \"KoemaX11Test\"\ntitle = \"B\"\nworkspace = 2\n",
    );
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT]);
    let a = koema_comp.open_x11_app("A", false);
    let shown = koema_comp.x11_window(&a).unwrap();

    let mut b = koema_comp.map_x11_app_with("B", false, |_, _| {});
    // Koema Comp maps it as it handles the request
    koema_comp.wait_for_event(&mut b, "B to be mapped", |e| matches!(e, Event::MapNotify(_)));

    assert_eq!(koema_comp.x11_window(&b), None, "not on the Área shown");
    assert_eq!(workspaces(&koema_comp, &koema_comp.output), (2, 0));
    assert_eq!(koema_comp.state.focused_window(), Some(shown));

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT]);
    let window = koema_comp.x11_window(&b).expect("on its Área");
    assert_eq!(koema_comp.state.focused_window(), Some(window));
}

/// An X11 window a rule sent to a hidden Área de
/// Trabalho in Tiling and unmapped there by its app, as one going to the tray, leaves that
/// Área and its layout: going there, it is not shown, and the other window there is focused.
#[test]
fn an_x11_window_unmapped_on_a_hidden_area_leaves_it() {
    use smithay::input::keyboard::Keycode;
    const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
    const KEY_D: Keycode = Keycode::new(32 + 8);
    let next = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT];
    let previous = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
    let mut koema_comp = XHeadless::new();
    koema_comp.configure(
        "x11-rules-unmapped",
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n\n\
         [[tiling.rules]]\napp_id = \"KoemaX11Test\"\ntitle = \"B\"\nworkspace = 2\n",
    );
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    let other = koema_comp.open_app(300, 200);
    let other = koema_comp.window(&other);
    koema_comp.chord(&previous);
    let mut b = koema_comp.map_x11_app_with("B", false, |_, _| {});
    koema_comp.wait_for_event(&mut b, "B to be mapped", |e| matches!(e, Event::MapNotify(_)));
    // seen once, to hold its window, and left focused there
    koema_comp.chord(&next);
    let window = koema_comp.x11_window(&b).expect("on its Área");
    assert!(window.is_tiled());
    koema_comp.chord(&previous);

    let (conn, id) = (b.conn.clone(), b.window);
    koema_comp.run(move || {
        conn.unmap_window(id).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("Koema Comp to take it out of the layout", |_| !window.is_tiled());

    koema_comp.chord(&next);
    assert_eq!(koema_comp.x11_window(&b), None);
    assert!(koema_comp.state.space.elements().all(|w| *w != window));
    assert_eq!(koema_comp.state.focused_window(), Some(other));
}

/// Two X11 windows in a Pilha have its tab bar in the
/// picture, in the title bar's place: the shown one's tab in `tab_active`'s colour, the other's
/// not; showing the other one moves the colour to its tab.
#[test]
fn x11_windows_in_a_pilha_are_drawn_with_its_tab_bar() {
    use smithay::input::keyboard::Keycode;
    const ACTIVE: [u8; 4] = [0x42, 0xa5, 0xf5, 255];
    const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
    const KEY_L: Keycode = Keycode::new(38 + 8);
    const KEY_RIGHTBRACE: Keycode = Keycode::new(27 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let mut a = koema_comp.open_x11_app("A", false);
    let b = koema_comp.open_x11_app("B", false);
    let (width, height) = (OUTPUT_SIZE.0 as u16, OUTPUT_SIZE.1 as u16);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    koema_comp.wait_for_event(&mut a, "A to take the right half", |e| {
        told(e, ((width / 2) as i16, BAR, width / 2, height - BAR as u16))
    });
    a.events.clear();
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_L]);
    let whole = (0, BAR, width, height - BAR as u16);
    koema_comp.wait_for_event(&mut a, "A to take the whole area", |e| told(e, whole));
    let (a_window, b_window) = (koema_comp.x11_window(&a).unwrap(), koema_comp.x11_window(&b).unwrap());
    assert!(a_window.has_tab_bar() && b_window.behind_monocle());
    let area = smithay::utils::Rectangle::new((0, 0).into(), OUTPUT_SIZE.into());
    koema_comp.pump_until("A to draw its new size", |k| {
        k.state.space.element_geometry(&a_window) == Some(area)
    });

    // two tabs of (1280 - 3 * 46) / 2 = 571: B's, then A's, shown
    let pixel = |image: &[u8], x: i32| {
        let at = ((16 * OUTPUT_SIZE.0 + x) * 4) as usize;
        <[u8; 4]>::try_from(&image[at..at + 4]).unwrap()
    };
    let (b_tab, a_tab) = (4, 571 + 4);
    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
    assert_eq!(pixel(&image, a_tab), ACTIVE);
    assert_ne!(pixel(&image, b_tab), ACTIVE);

    koema_comp.chord(&[KEY_LEFTALT, KEY_RIGHTBRACE]);
    assert!(!b_window.behind_monocle() && b_window.has_tab_bar());
    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
    assert_eq!(pixel(&image, b_tab), ACTIVE);
    assert_ne!(pixel(&image, a_tab), ACTIVE);
}

/// The shown X11 window of a Pilha that
/// asks for tela cheia is told the whole monitor, not less its tab bar, which it no longer has.
#[test]
fn an_x11_window_shown_in_a_pilha_goes_fullscreen_over_the_whole_monitor() {
    use smithay::input::keyboard::Keycode;
    const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
    const KEY_L: Keycode = Keycode::new(38 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let mut a = koema_comp.open_x11_app("A", false);
    let _b = koema_comp.open_x11_app("B", false);
    let (width, height) = (OUTPUT_SIZE.0 as u16, OUTPUT_SIZE.1 as u16);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    koema_comp.wait_for_event(&mut a, "A to take the right half", |e| {
        told(e, ((width / 2) as i16, BAR, width / 2, height - BAR as u16))
    });
    a.events.clear();
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_L]);
    let whole = (0, BAR, width, height - BAR as u16);
    koema_comp.wait_for_event(&mut a, "A to take the whole area", |e| told(e, whole));
    let window = koema_comp.x11_window(&a).unwrap();
    assert!(window.has_tab_bar());
    a.events.clear();

    ask_fullscreen(&mut koema_comp, &a, true);
    koema_comp.wait_for_event(&mut a, "A to cover the monitor", |e| {
        told(e, (0, 0, width, height))
    });
    assert!(window.is_fullscreen() && !window.has_tab_bar());
}

/// The shown X11 window of a Pilha
/// without Koema Comp's frame, maximised, is told the whole usable area, not less the tab bar it
/// no longer has.
#[test]
fn an_x11_window_without_frame_shown_in_a_pilha_is_maximised_over_the_whole_area() {
    use smithay::input::keyboard::Keycode;
    const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
    const KEY_L: Keycode = Keycode::new(38 + 8);
    let mut koema_comp = XHeadless::new();
    koema_comp.without_tiling_room();
    let mut a = koema_comp.open_x11_app_without_frame("A");
    let _b = koema_comp.open_x11_app_without_frame("B");
    let (width, height) = (OUTPUT_SIZE.0 as u16, OUTPUT_SIZE.1 as u16);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    koema_comp.wait_for_event(&mut a, "A to take the right half", |e| {
        told(e, ((width / 2) as i16, 0, width / 2, height))
    });
    a.events.clear();
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_L]);
    koema_comp.wait_for_event(&mut a, "A to take the whole area below the tab bar", |e| {
        told(e, (0, BAR, width, height - BAR as u16))
    });
    let window = koema_comp.x11_window(&a).unwrap();
    assert!(window.has_tab_bar());
    a.events.clear();

    koema_comp.chord(&[KEY_LEFTALT, KEY_UP]);
    koema_comp.wait_for_event(&mut a, "A to fill the area", |e| told(e, (0, 0, width, height)));
    assert!(window.is_maximized() && !window.has_tab_bar());
}

/// An X11 window of a layout, whose buffer has no alpha channel, shows
/// through without the focus as the others do, its title bar with it.
#[test]
fn an_x11_window_of_a_layout_without_the_focus_shows_what_is_behind_it() {
    const KEY_T: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(20 + 8);
    let room = "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n";
    let mut koema_comp = XHeadless::new();
    koema_comp.configure("x11-see-through-off", room);
    let mut renderer = software_renderer();
    let empty = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    let a = koema_comp.open_x11_app("A", false);
    let _b = koema_comp.open_x11_app("B", false);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    koema_comp.pump_until("A to be drawn in the right half", |k| {
        let window = k.x11_window(&a).unwrap();
        let place = k.state.space.element_geometry(&window);
        place.is_some_and(|g| g.loc.x == OUTPUT_SIZE.0 / 2 && g.size.w == OUTPUT_SIZE.0 / 2)
    });
    assert!(!koema_comp.x11_window(&a).unwrap().is_activated());
    let off = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    koema_comp.configure(
        "x11-see-through",
        &format!("{room}transparent_unfocused = true\nunfocused_opacity = 60\n"),
    );
    let on = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);

    let at = |image: &[u8], (x, y): (i32, i32)| -> [u8; 4] {
        let at = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
        image[at..at + 4].try_into().unwrap()
    };
    for point in [(960, 400), (960, TITLE_BAR_HEIGHT / 2)] {
        let (was, behind, now) = (at(&off, point), at(&empty, point), at(&on, point));
        assert_ne!(was, behind, "{point:?}: the window, whole");
        for i in 0..4 {
            let want = (u32::from(was[i]) * 60 + u32::from(behind[i]) * 40 + 50) / 100;
            assert!(
                u32::from(now[i]).abs_diff(want) <= 2,
                "{point:?}: {now:?} from {was:?} over {behind:?}"
            );
        }
    }
    // B, with the focus, is as it was
    assert_eq!(at(&on, (300, 400)), at(&off, (300, 400)));
}

/// X11 windows, which a layout puts in their rectangles at once, glide
/// there too when the animations run.
#[test]
fn x11_windows_glide_to_their_rectangles_too() {
    use koema_comp::animation::Clock;
    use std::time::Duration;
    const KEY_T: smithay::input::keyboard::Keycode = smithay::input::keyboard::Keycode::new(20 + 8);
    let mut koema_comp = XHeadless::new();
    let a = koema_comp.open_x11_app("A", false);
    let _b = koema_comp.open_x11_app("B", false);
    koema_comp.state.clock = Clock::Fixed(Duration::from_secs(5));
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    assert_eq!(koema_comp.state.gliding_windows(), 2);
    let window = koema_comp.x11_window(&a).unwrap();
    assert!(window.is_tiled());
    // on the next frame's clock, after the 200 ms, both are at rest
    koema_comp.state.clock = Clock::Fixed(Duration::from_millis(5200));
    koema_comp.pump_until("the glides to be over", |k| k.state.gliding_windows() == 0);
}

/// An X11 window that maps bigger than the usable area is cut to it, its frame counted, as a
/// Wayland one is.
#[test]
fn an_x11_window_bigger_than_the_area_is_cut_to_it() {
    use x11rb::protocol::xproto::ConfigureWindowAux;
    let mut koema_comp = XHeadless::new();
    let app = koema_comp.open_x11_app_where_koema_comp_puts_it("Grande", false, |conn, window| {
        let size = ConfigureWindowAux::new().width(1500).height(900);
        conn.configure_window(window, &size).unwrap();
    });

    let window = koema_comp.x11_window(&app).unwrap();
    let whole = Rectangle::new((0, 0).into(), (1280, 720).into());
    koema_comp.pump_until("the window to be cut to the monitor", |k| {
        k.state.space.element_geometry(&window) == Some(whole)
    });
}

/// Where Koema Comp puts a new X11 window is where it puts a Wayland one: the middle of the usable
/// area of the monitor under the pointer, with its frame counted, and the next one a step further.
#[test]
fn an_x11_window_opens_in_the_middle_and_the_next_one_a_step_further() {
    let mut koema_comp = XHeadless::new();
    let first = koema_comp.open_x11_app_where_koema_comp_puts_it("A", false, |_, _| {});
    let second = koema_comp.open_x11_app_where_koema_comp_puts_it("B", false, |_, _| {});

    // 300x200 with the 32 px title bar above it: 300x232 in the middle of 1280x720
    let (width, height) = (X11_APP_SIZE.0, X11_APP_SIZE.1 + BAR as i32);
    let middle = Point::from(((1280 - width) / 2, (720 - height) / 2));
    let first = koema_comp
        .state
        .space
        .element_geometry(&koema_comp.x11_window(&first).unwrap());
    assert_eq!(first, Some(Rectangle::new(middle, (width, height).into())));
    let second = koema_comp
        .state
        .space
        .element_geometry(&koema_comp.x11_window(&second).unwrap());
    assert_eq!(
        second,
        Some(Rectangle::new(
            middle + Point::from((32, 32)),
            (width, height).into()
        ))
    );
}
