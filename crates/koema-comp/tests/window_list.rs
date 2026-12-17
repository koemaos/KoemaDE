//! "Koema Comp sem tela": the list of open windows and their control through
//! `wlr-foreign-toplevel-management`, as a Barra de Tarefas uses it.

mod common;

use smithay::input::keyboard::Keycode;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_protocols::xdg::shell::client::xdg_toplevel;
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1;

use common::{foreign_toplevel::State, x11::XHeadless, *};

const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];

/// Opens a 400x300 window titled `title` from the app `app_id`.
fn open_titled(koema_comp: &mut Headless, title: &str, app_id: &str) -> App {
    koema_comp.open_app_with(400, 300, |_, toplevel| {
        toplevel.set_title(title.into());
        toplevel.set_app_id(app_id.into());
    })
}

fn has_focus(app: &App) -> bool {
    app.client.events.keyboard_focus.as_ref() == Some(&app.surface)
}

const LISTS: [&str; 2] = ["zwlr_foreign_toplevel_manager_v1", "ext_workspace_manager_v1"];

#[test]
fn only_the_koema_shell_sees_the_window_and_area_lists_unless_opened_to_all_apps() {
    let mut koema_comp = Headless::new();
    let shell = koema_comp.connect_shell();
    let app = koema_comp.connect();
    for list in LISTS {
        assert!(shell.global_names().contains(&list), "{list}");
        assert!(!app.global_names().contains(&list), "{list}");
    }

    // `--lists-for-all-apps`
    let mut koema_comp = Headless::new();
    koema_comp
        .state
        .lists_for_all_apps
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let app = koema_comp.connect();
    for list in LISTS {
        assert!(app.global_names().contains(&list), "{list}");
    }
}

#[test]
fn a_window_open_before_the_list_is_bound_is_listed_with_its_title_app_and_monitor() {
    let mut koema_comp = Headless::new();
    let _app = open_titled(&mut koema_comp, "Notas", "org.koema.Notas");

    let mut list = koema_comp.connect_toplevel_list();
    // bound after the window was announced, as a client may
    let output = list.bind_output(0);
    koema_comp.roundtrip(&mut list);

    let notas = list.toplevel("Notas");
    assert_eq!(notas.app_id, "org.koema.Notas");
    assert_eq!(notas.outputs, [output]);
    assert!(notas.is(State::Activated));
}

#[test]
fn windows_are_listed_in_the_order_they_opened_and_a_closed_one_leaves_the_list() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let _first = open_titled(&mut koema_comp, "Primeira", "a");
    let mut second = open_titled(&mut koema_comp, "Segunda", "b");
    let _third = open_titled(&mut koema_comp, "Terceira", "c");
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.listed_titles(), ["Primeira", "Segunda", "Terceira"]);

    second.toplevel.destroy();
    koema_comp.sync(&mut [&mut second]);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.listed_titles(), ["Primeira", "Terceira"]);
    assert!(list.events.toplevels[1].closed);
}

#[test]
fn a_new_title_or_app_id_reaches_the_list_in_one_batch() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let mut app = open_titled(&mut koema_comp, "Antes", "a");
    koema_comp.roundtrip(&mut list);
    let dones = list.toplevel("Antes").dones;

    app.toplevel.set_title("Depois".into());
    app.toplevel.set_app_id("b".into());
    app.surface.commit();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);

    let window = list.toplevel("Depois");
    assert_eq!(window.app_id, "b");
    assert_eq!(window.dones, dones + 1);
}

#[test]
fn the_list_follows_the_active_window() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let _first = open_titled(&mut koema_comp, "Primeira", "a");
    let second = open_titled(&mut koema_comp, "Segunda", "b");
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Primeira").is(State::Activated));
    assert!(list.toplevel("Segunda").is(State::Activated));

    // the focus goes back to the first one
    let window = koema_comp.window(&second);
    koema_comp.state.minimize_window(&window);
    koema_comp.roundtrip(&mut list);
    assert!(list.toplevel("Primeira").is(State::Activated));
    assert!(!list.toplevel("Segunda").is(State::Activated));
}

#[test]
fn maximised_minimised_and_tela_cheia_reach_the_list_and_so_does_their_end() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    list.bind_output(0);
    let mut app = open_titled(&mut koema_comp, "Notas", "a");
    let window = koema_comp.window(&app);
    koema_comp.roundtrip(&mut list);
    let output = list.toplevel("Notas").outputs.clone();

    app.toplevel.set_maximized();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);
    assert!(list.toplevel("Notas").is(State::Maximized));
    app.toplevel.unset_maximized();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Notas").is(State::Maximized));

    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);
    assert!(list.toplevel("Notas").is(State::Fullscreen));
    app.toplevel.unset_fullscreen();
    koema_comp.sync(&mut [&mut app]);
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Notas").is(State::Fullscreen));

    koema_comp.state.minimize_window(&window);
    koema_comp.roundtrip(&mut list);
    let notas = list.toplevel("Notas");
    assert!(notas.is(State::Minimized));
    assert!(!notas.is(State::Activated));
    assert_eq!(notas.outputs, output, "a minimised window keeps its monitor");
    koema_comp.state.unminimize_window(&window);
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Notas").is(State::Minimized));
}

#[test]
fn a_window_on_a_hidden_area_stays_listed_on_its_monitor() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    list.bind_output(0);
    let _app = open_titled(&mut koema_comp, "Notas", "a");
    koema_comp.roundtrip(&mut list);
    let output = list.toplevel("Notas").outputs.clone();

    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.roundtrip(&mut list);
    let notas = list.toplevel("Notas");
    assert_eq!(notas.outputs, output);
    assert!(!notas.is(State::Activated));
}

#[test]
fn a_window_moved_to_another_monitor_is_listed_on_that_one() {
    let mut koema_comp = Headless::new();
    koema_comp.add_output(OUTPUT_SIZE);
    let mut list = koema_comp.connect_toplevel_list();
    let (left, right) = (list.bind_output(0), list.bind_output(1));
    let app = open_titled(&mut koema_comp, "Notas", "a");
    koema_comp.place(&app, 100, 100);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.toplevel("Notas").outputs, [left]);

    koema_comp.place(&app, OUTPUT_SIZE.0 + 100, 100);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.toplevel("Notas").outputs, [right]);
}

#[test]
fn closing_maximising_and_minimising_from_the_list_work_and_can_be_undone() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let mut app = open_titled(&mut koema_comp, "Notas", "a");
    let window = koema_comp.window(&app);
    koema_comp.roundtrip(&mut list);
    let handle = list.toplevel("Notas").handle.clone();

    handle.set_maximized();
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut app]);
    assert!(
        app.client
            .events
            .toplevel_states
            .contains(&(xdg_toplevel::State::Maximized as u32))
    );
    handle.unset_maximized();
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut app]);
    assert!(
        !app.client
            .events
            .toplevel_states
            .contains(&(xdg_toplevel::State::Maximized as u32))
    );

    handle.set_minimized();
    koema_comp.roundtrip(&mut list);
    assert!(koema_comp.state.is_minimized(&window));
    handle.unset_minimized();
    koema_comp.roundtrip(&mut list);
    assert!(!koema_comp.state.is_minimized(&window));
    assert!(koema_comp.stacking().contains(&window));

    handle.close();
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut app]);
    assert!(app.client.events.close_requested);
}

#[test]
fn activating_from_the_list_focuses_a_window_and_restores_a_minimised_one() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let mut first = open_titled(&mut koema_comp, "Primeira", "a");
    let mut second = open_titled(&mut koema_comp, "Segunda", "b");
    koema_comp.roundtrip(&mut list);

    list.toplevel("Primeira").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(has_focus(&first));

    let window = koema_comp.window(&second);
    koema_comp.state.minimize_window(&window);
    list.toplevel("Segunda").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut first, &mut second]);
    assert!(!koema_comp.state.is_minimized(&window));
    assert!(has_focus(&second));
}

#[test]
fn activating_a_window_of_a_hidden_area_shows_that_area() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let mut shown = open_titled(&mut koema_comp, "Visível", "a");
    let mut minimised = open_titled(&mut koema_comp, "Minimizada", "b");
    let minimised_window = koema_comp.window(&minimised);
    koema_comp.state.minimize_window(&minimised_window);
    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.roundtrip(&mut list);

    list.toplevel("Visível").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut shown]);
    assert_eq!(koema_comp.state.workspaces[&koema_comp.output].visible, 0);
    assert!(has_focus(&shown));

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT]);
    list.toplevel("Minimizada").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut minimised]);
    assert_eq!(koema_comp.state.workspaces[&koema_comp.output].visible, 0);
    assert!(koema_comp.stacking().contains(&minimised_window));
    assert!(has_focus(&minimised));
}

#[test]
fn two_lists_get_the_same_and_one_that_goes_away_harms_nothing() {
    let mut koema_comp = Headless::new();
    let mut first = koema_comp.connect_toplevel_list();
    let mut second = koema_comp.connect_toplevel_list();
    // one that goes away in the middle of the changes, unread
    let leaving = koema_comp.connect_toplevel_list();
    // one that binds and dies before Koema Comp even answers
    let crashed = koema_comp.connect_shell();
    let _: ZwlrForeignToplevelManagerV1 = crashed.bind(3);
    crashed.conn.flush().unwrap();
    drop(crashed);
    // one that asks to stop
    let mut stopped = koema_comp.connect_shell();
    let manager: ZwlrForeignToplevelManagerV1 = stopped.bind(3);
    koema_comp.roundtrip(&mut stopped);

    let mut app = open_titled(&mut koema_comp, "Notas", "a");
    manager.stop();
    koema_comp.roundtrip(&mut stopped);
    let _later = open_titled(&mut koema_comp, "Depois", "b");
    app.toplevel.set_title("Notas 2".into());
    app.surface.commit();
    koema_comp.sync(&mut [&mut app]);
    drop(leaving);
    koema_comp.roundtrip(&mut first);
    koema_comp.roundtrip(&mut second);
    koema_comp.roundtrip(&mut stopped);

    assert_eq!(first.listed_titles(), ["Notas 2", "Depois"]);
    let seen = |c: &TestClient| -> Vec<_> {
        let windows = c.events.toplevels.iter();
        windows
            .map(|t| (t.title.clone(), t.app_id.clone(), t.states.clone(), t.dones))
            .collect()
    };
    assert_eq!(seen(&first), seen(&second));
    assert_eq!(stopped.listed_titles(), ["Notas 2"], "nothing new after stop");
    let fresh = koema_comp.connect_toplevel_list();
    assert_eq!(fresh.listed_titles(), ["Notas 2", "Depois"]);
}

#[test]
fn an_x11_window_is_listed_with_its_class_as_app_id() {
    let mut koema_comp = XHeadless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let _app = koema_comp.open_x11_app("Janela X11", false);
    koema_comp.pump_until("the list to show the X11 window", |k| {
        k.roundtrip(&mut list);
        list.listed_titles().contains(&"Janela X11")
    });
    assert_eq!(list.toplevel("Janela X11").app_id, "KoemaX11Test");
}
