//! "Koema Comp sem tela": the Área de Trabalho of each window, told through `koema_shell_v1` by
//! the handles of the window list and of the Áreas de Trabalho list.

mod common;

use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::input::keyboard::Keycode;
use wayland_protocols::ext::workspace::v1::client::ext_workspace_manager_v1::ExtWorkspaceManagerV1;
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1;

use common::{x11::XHeadless, *};

// xkb keycodes are evdev codes + 8
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const KEY_W: Keycode = Keycode::new(17 + 8);

const NEW: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
const MOVE_TO_NEXT: [Keycode; 4] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_RIGHT];
// in the window mode; the real session's is Super + Ctrl + F4
const REMOVE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_W];

/// Opens a 400x300 window titled `title`.
fn open_titled(koema_comp: &mut Headless, title: &str) -> App {
    koema_comp.open_app_with(400, 300, |_, toplevel| toplevel.set_title(title.into()))
}

#[test]
fn each_window_is_told_its_area_by_the_handles_of_both_lists() {
    let mut koema_comp = Headless::new();
    let _notas = open_titled(&mut koema_comp, "Notas");

    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let output = shell.bind_output(0);
    koema_comp.roundtrip(&mut shell);

    assert_eq!(shell.area_of_window("Notas"), Some(shell.area_handle(&output, 0)));
}

#[test]
fn a_dialog_of_a_minimised_window_is_told_the_area_it_shows_on() {
    use wayland_client::protocol::wl_compositor;
    use wayland_protocols::xdg::shell::client::xdg_wm_base;

    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let output = shell.bind_output(0);
    let mut parent = open_titled(&mut koema_comp, "Pai");
    let window = koema_comp.window(&parent);
    koema_comp.state.minimize_window(&window);

    let c = &parent.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_parent(Some(&parent.toplevel));
    toplevel.set_title("Diálogo".into());
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    xdg_surface.ack_configure(*parent.client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&parent.client.shm_buffer(&parent.shm, 200, 100)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    koema_comp.roundtrip(&mut shell);

    let area = Some(shell.area_handle(&output, 0));
    assert_eq!(shell.area_of_window("Diálogo"), area);
    assert_eq!(shell.area_of_window("Pai"), area);
}

#[test]
fn a_window_on_a_hidden_area_keeps_it_and_one_moved_to_another_area_is_told_once() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let output = shell.bind_output(0);
    let _notas = open_titled(&mut koema_comp, "Notas");
    let _mapa = open_titled(&mut koema_comp, "Mapa");
    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut shell);
    let (first, second) = (shell.area_handle(&output, 0), shell.area_handle(&output, 1));
    assert_eq!(shell.area_of_window("Notas"), Some(first.clone()));
    let told = shell.events.toplevel_workspaces.len();

    koema_comp.chord(&PREVIOUS);
    koema_comp.chord(&MOVE_TO_NEXT);
    koema_comp.roundtrip(&mut shell);

    // Mapa had the keyboard; Notas stays where it was and is not told again
    assert_eq!(shell.area_of_window("Mapa"), Some(second));
    assert_eq!(shell.area_of_window("Notas"), Some(first));
    assert_eq!(shell.events.toplevel_workspaces.len(), told + 1);
}

#[test]
fn a_window_moved_to_another_monitor_is_told_that_monitors_area() {
    let mut koema_comp = Headless::new();
    koema_comp.add_monitor("ext", OUTPUT_SIZE);
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let (first, external) = (shell.bind_output(0), shell.bind_output(1));
    let notas = open_titled(&mut koema_comp, "Notas");
    koema_comp.place(&notas, 100, 100);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.area_of_window("Notas"), Some(shell.area_handle(&first, 0)));

    koema_comp.place(&notas, OUTPUT_SIZE.0 + 100, 100);
    koema_comp.roundtrip(&mut shell);

    assert_eq!(
        shell.area_of_window("Notas"),
        Some(shell.area_handle(&external, 0))
    );
}

#[test]
fn the_windows_of_a_removed_area_are_told_the_area_they_went_to() {
    let mut koema_comp = Headless::new();
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let output = shell.bind_output(0);
    koema_comp.chord(&NEW);
    let _notas = open_titled(&mut koema_comp, "Notas");
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.area_of_window("Notas"), Some(shell.area_handle(&output, 1)));

    koema_comp.chord(&REMOVE);
    koema_comp.roundtrip(&mut shell);

    assert_eq!(shell.areas(&output), (1, 0));
    assert_eq!(shell.area_of_window("Notas"), Some(shell.area_handle(&output, 0)));
}

#[test]
fn the_windows_of_a_monitor_that_goes_away_stay_on_their_area_now_on_the_other_monitor() {
    let mut koema_comp = Headless::new();
    let ext = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let (first, external) = (shell.bind_output(0), shell.bind_output(1));
    let notas = open_titled(&mut koema_comp, "Notas");
    koema_comp.place(&notas, OUTPUT_SIZE.0 + 100, 100);
    koema_comp.roundtrip(&mut shell);
    let area = shell.area_handle(&external, 0);
    assert_eq!(shell.area_of_window("Notas"), Some(area.clone()));

    koema_comp.state.remove_output(&ext);
    koema_comp.roundtrip(&mut shell);

    // the Área moved whole, with the same handle, into the first monitor's group
    assert_eq!(shell.area_of_window("Notas"), Some(area.clone()));
    assert!(shell.group_on(&first).workspaces.contains(&area));
    // a shell bound now is told the window is on that Área, hidden after the first's
    let (mut late, _) = koema_comp.connect_shell_with_lists();
    let first = late.bind_output(0);
    koema_comp.roundtrip(&mut late);
    assert_eq!(late.areas(&first), (2, 0));
    assert_eq!(late.area_of_window("Notas"), Some(late.area_handle(&first, 1)));
}

#[test]
fn minimised_and_x11_windows_are_told_their_area_too() {
    let mut koema_comp = XHeadless::new();
    let _notas = open_titled(&mut koema_comp, "Notas");
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.minimize_window(&window);
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let output = shell.bind_output(0);
    let _app = koema_comp.open_x11_app("Janela X11", false);
    koema_comp.pump_until("the X11 window to be told its Área", |k| {
        k.roundtrip(&mut shell);
        shell.listed_titles().contains(&"Janela X11") && shell.area_of_window("Janela X11").is_some()
    });

    let area = Some(shell.area_handle(&output, 0));
    assert_eq!(shell.area_of_window("Janela X11"), area);
    assert_eq!(shell.area_of_window("Notas"), area);
}

#[test]
fn the_lists_may_be_bound_after_the_koema_global() {
    let mut koema_comp = Headless::new();
    let _notas = open_titled(&mut koema_comp, "Notas");
    let mut shell = koema_comp.connect_shell();
    let _: KoemaShellV1 = shell.bind(1);
    koema_comp.roundtrip(&mut shell);
    let _: ZwlrForeignToplevelManagerV1 = shell.bind(3);
    koema_comp.roundtrip(&mut shell);
    assert!(shell.events.toplevel_workspaces.is_empty());

    let _: ExtWorkspaceManagerV1 = shell.bind(1);
    let output = shell.bind_output(0);
    koema_comp.roundtrip(&mut shell);

    assert_eq!(shell.area_of_window("Notas"), Some(shell.area_handle(&output, 0)));
}

#[test]
fn only_the_koema_shell_is_offered_the_global() {
    let mut koema_comp = Headless::new();
    let shell = koema_comp.connect_shell();
    let app = koema_comp.connect();

    assert!(shell.global_names().contains(&"koema_shell_v1"));
    assert!(!app.global_names().contains(&"koema_shell_v1"));
}

/// A window a `workspace` rule opens on a hidden Área de Trabalho is told
/// that Área, by the handles of both lists.
#[test]
fn a_window_a_rule_opens_on_a_hidden_area_is_told_that_area() {
    let mut koema_comp = Headless::new();
    koema_comp.configure(
        "window-areas-rule",
        "[[tiling.rules]]\ntitle = \"Correio\"\nworkspace = 2\n",
    );
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let output = shell.bind_output(0);
    koema_comp.chord(&NEW);
    koema_comp.chord(&PREVIOUS);
    let _notas = open_titled(&mut koema_comp, "Notas");
    let _correio = open_titled(&mut koema_comp, "Correio");
    koema_comp.roundtrip(&mut shell);

    assert_eq!(shell.area_of_window("Notas"), Some(shell.area_handle(&output, 0)));
    assert_eq!(
        shell.area_of_window("Correio"),
        Some(shell.area_handle(&output, 1))
    );
}
