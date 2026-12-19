//! "Koema Comp sem tela": a modal dialog (a Wayland child that says so through `xdg_dialog_v1`)
//! keeps the keyboard when its parent is clicked, listed or asked for.

mod common;

use koema_comp::{render::BackgroundEffects, window::WindowElement};
use smithay::{backend::input::KeyState, input::keyboard::Keycode};
use wayland_client::protocol::{wl_compositor, wl_seat::WlSeat};
use wayland_protocols::xdg::{
    activation::v1::client::xdg_activation_v1,
    dialog::v1::client::{xdg_dialog_v1::XdgDialogV1, xdg_wm_dialog_v1::XdgWmDialogV1},
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

use common::{foreign_toplevel::State, lock::LockScreen, *};

const KEY_TAB: Keycode = Keycode::new(15 + 8);
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);

/// A child window of an app, as the app holds it.
struct Child {
    window: WindowElement,
    hint: Option<XdgDialogV1>,
    surface: wayland_client::protocol::wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

impl Child {
    fn close(&self, koema_comp: &mut Headless, app: &mut App) {
        if let Some(hint) = &self.hint {
            hint.destroy();
        }
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        self.surface.destroy();
        koema_comp.roundtrip(&mut app.client);
    }
}

/// How a child says what it is.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// No `xdg_dialog_v1` at all.
    Plain,
    /// `xdg_dialog_v1`, not modal.
    Dialog,
    Modal,
}

/// A window of `app` whose parent is `parent` (a toplevel of `app`), mapped at width x height;
/// it has the focus.
fn open_child(
    koema_comp: &mut Headless,
    app: &mut App,
    parent: &xdg_toplevel::XdgToplevel,
    title: &str,
    (width, height): (i32, i32),
    kind: Kind,
) -> Child {
    let c = &app.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_parent(Some(parent));
    toplevel.set_title(title.into());
    let hint = (kind != Kind::Plain).then(|| {
        let manager: XdgWmDialogV1 = c.bind(1);
        let hint = manager.get_xdg_dialog(&toplevel, &c.qh, ());
        if kind == Kind::Modal {
            hint.set_modal();
        }
        hint
    });
    surface.commit();
    koema_comp.roundtrip(&mut app.client);
    xdg_surface.ack_configure(*app.client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&app.client.shm_buffer(&app.shm, width, height)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let window = koema_comp.state.focused_window().expect("the child has the focus");
    Child { window, hint, surface, xdg_surface, toplevel }
}

fn index(koema_comp: &Headless, window: &WindowElement) -> usize {
    koema_comp.stacking().iter().position(|w| w == window).expect("on screen")
}

/// A parent titled "Pai" at 100,100, a child of kind `kind` of it, and another window in front
/// of both, far from them.
fn setup(koema_comp: &mut Headless, kind: Kind) -> (App, Child, App) {
    let mut parent = koema_comp.open_app_with(400, 300, |_, t| t.set_title("Pai".into()));
    koema_comp.place(&parent, 100, 100);
    let toplevel = parent.toplevel.clone();
    let child = open_child(koema_comp, &mut parent, &toplevel, "Filha", (100, 80), kind);
    let mut other = koema_comp.open_app_with(200, 150, |_, t| t.set_title("Outra".into()));
    koema_comp.place(&other, 800, 400);
    koema_comp.sync(&mut [&mut parent, &mut other]);
    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&other)));
    (parent, child, other)
}

/// A point of `parent` that `child` does not cover.
fn parent_only_point(koema_comp: &Headless, parent: &App, child: &WindowElement) -> (f64, f64) {
    let area = koema_comp.geometry(parent);
    let covered = koema_comp.state.space.element_geometry(child).unwrap();
    let point = (area.loc.x + 10, area.loc.y + 10);
    assert!(!covered.contains(point), "the point is on the parent only");
    (point.0 as f64, point.1 as f64)
}

fn assert_child_in_front_of_parent(koema_comp: &Headless, parent: &App, child: &WindowElement) {
    assert!(
        index(koema_comp, child) > index(koema_comp, &koema_comp.window(parent)),
        "the child is in front of its parent"
    );
}

/// The keyboard is with `window`, which looks active and nothing else does.
fn assert_active(koema_comp: &Headless, window: &WindowElement) {
    assert_eq!(koema_comp.state.focused_window().as_ref(), Some(window), "the keyboard");
    for other in koema_comp.stacking() {
        assert_eq!(other.is_activated(), &other == window, "who looks active");
    }
}

/// A token the Koema Shell asked for, and `app` asking with it for its window to be brought.
fn shell_brings(koema_comp: &mut Headless, shell: &mut TestClient, app: &mut App) {
    let activation: xdg_activation_v1::XdgActivationV1 = shell.bind(1);
    let token = activation.get_activation_token(&shell.qh, ());
    token.commit();
    koema_comp.roundtrip(shell);
    let token = shell.events.activation_token.take().expect("a token");
    let activation: xdg_activation_v1::XdgActivationV1 = app.client.bind(1);
    activation.activate(token, &app.surface);
    koema_comp.roundtrip(&mut app.client);
}

#[test]
fn a_click_on_the_parent_leaves_the_keyboard_with_its_modal_child_in_front() {
    let mut koema_comp = Headless::new();
    let (parent, child, _other) = setup(&mut koema_comp, Kind::Modal);
    let (x, y) = parent_only_point(&koema_comp, &parent, &child.window);

    koema_comp.click(x, y);

    assert_active(&koema_comp, &child.window);
    assert_child_in_front_of_parent(&koema_comp, &parent, &child.window);
    assert_eq!(koema_comp.stacking().last(), Some(&child.window), "the family is in front");
}

#[test]
fn the_window_list_activating_the_parent_leaves_the_keyboard_with_its_modal_child() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let (parent, child, _other) = setup(&mut koema_comp, Kind::Modal);
    koema_comp.roundtrip(&mut list);

    list.toplevel("Pai").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);

    assert_active(&koema_comp, &child.window);
    assert_child_in_front_of_parent(&koema_comp, &parent, &child.window);
    // the window list says the same
    koema_comp.roundtrip(&mut list);
    assert!(list.toplevel("Filha").is(State::Activated));
    assert!(!list.toplevel("Pai").is(State::Activated));
}

#[test]
fn the_window_switcher_bringing_the_parent_leaves_the_keyboard_with_its_modal_child() {
    let mut koema_comp = Headless::new();
    koema_comp.configure("modal-switcher", "[shortcuts]\nswitch_windows = \"Alt+Tab\"\n");
    let (parent, child, other) = setup(&mut koema_comp, Kind::Modal);
    let switch = |koema_comp: &mut Headless| {
        koema_comp.state.key(KEY_LEFTALT, KeyState::Pressed, time());
        koema_comp.state.key(KEY_TAB, KeyState::Pressed, time());
        koema_comp.state.key(KEY_TAB, KeyState::Released, time());
        koema_comp.state.key(KEY_LEFTALT, KeyState::Released, time());
    };

    switch(&mut koema_comp);
    assert_active(&koema_comp, &child.window);
    assert_child_in_front_of_parent(&koema_comp, &parent, &child.window);

    // what the switcher keeps as the window most recently used is the family: the next switch
    // goes to the other window, and the one after it comes back to the family
    switch(&mut koema_comp);
    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&other)));
    switch(&mut koema_comp);
    assert_active(&koema_comp, &child.window);
}

#[test]
fn the_programs_own_request_for_the_parent_leaves_the_keyboard_with_its_modal_child() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let (mut parent, child, _other) = setup(&mut koema_comp, Kind::Modal);

    shell_brings(&mut koema_comp, &mut shell, &mut parent);

    assert_active(&koema_comp, &child.window);
    assert_child_in_front_of_parent(&koema_comp, &parent, &child.window);
}

#[test]
fn a_parent_behind_another_window_comes_in_front_of_it_with_the_modal_child_over_it_and_the_keyboard() {
    let mut koema_comp = Headless::new();
    let (mut parent, child, mut other) = setup(&mut koema_comp, Kind::Modal);
    // the other window covers a corner of the parent, in front of both of them
    koema_comp.place(&other, 350, 250);
    koema_comp.sync(&mut [&mut parent, &mut other]);
    let other_window = koema_comp.window(&other);
    assert!(index(&koema_comp, &other_window) > index(&koema_comp, &child.window));
    let (x, y) = parent_only_point(&koema_comp, &parent, &child.window);
    let covered = koema_comp.state.space.element_geometry(&other_window).unwrap();
    assert!(!covered.contains((x as i32, y as i32)), "the point shows the parent");

    koema_comp.click(x, y);

    let parent_window = koema_comp.window(&parent);
    assert_active(&koema_comp, &child.window);
    assert!(index(&koema_comp, &parent_window) > index(&koema_comp, &other_window));
    assert!(index(&koema_comp, &child.window) > index(&koema_comp, &parent_window));
}

#[test]
fn the_keyboard_goes_to_the_last_of_modal_children_of_modal_children() {
    let mut koema_comp = Headless::new();
    let (mut parent, child, _other) = setup(&mut koema_comp, Kind::Modal);
    let grandchild = open_child(&mut koema_comp, &mut parent, &child.toplevel, "Neta", (60, 40), Kind::Modal);
    let (x, y) = parent_only_point(&koema_comp, &parent, &child.window);

    koema_comp.click(x, y);

    assert_active(&koema_comp, &grandchild.window);
    assert_child_in_front_of_parent(&koema_comp, &parent, &child.window);
    assert!(index(&koema_comp, &grandchild.window) > index(&koema_comp, &child.window));
}

#[test]
fn a_child_that_is_not_modal_leaves_the_keyboard_with_the_parent() {
    for kind in [Kind::Dialog, Kind::Plain] {
        let mut koema_comp = Headless::new();
        let (parent, child, _other) = setup(&mut koema_comp, kind);
        let (x, y) = parent_only_point(&koema_comp, &parent, &child.window);

        koema_comp.click(x, y);

        assert_active(&koema_comp, &koema_comp.window(&parent));
        assert_child_in_front_of_parent(&koema_comp, &parent, &child.window);
    }
}

#[test]
fn a_hint_taken_back_gives_the_parent_the_keyboard_on_the_next_click_and_a_hint_set_later_takes_it() {
    let mut koema_comp = Headless::new();
    let (mut parent, child, _other) = setup(&mut koema_comp, Kind::Modal);
    let (x, y) = parent_only_point(&koema_comp, &parent, &child.window);
    koema_comp.click(x, y);
    assert_active(&koema_comp, &child.window);

    child.hint.as_ref().unwrap().unset_modal();
    koema_comp.roundtrip(&mut parent.client);
    koema_comp.click(x, y);
    assert_active(&koema_comp, &koema_comp.window(&parent));

    child.hint.as_ref().unwrap().set_modal();
    koema_comp.roundtrip(&mut parent.client);
    koema_comp.click(x, y);
    assert_active(&koema_comp, &child.window);
}

#[test]
fn the_modal_child_closing_gives_the_keyboard_back_to_its_parent() {
    let mut koema_comp = Headless::new();
    let (mut parent, child, _other) = setup(&mut koema_comp, Kind::Modal);
    let (x, y) = parent_only_point(&koema_comp, &parent, &child.window);
    koema_comp.click(x, y);
    assert_active(&koema_comp, &child.window);

    child.close(&mut koema_comp, &mut parent);

    assert_active(&koema_comp, &koema_comp.window(&parent));
}

#[test]
fn a_minimised_modal_child_does_not_take_the_keyboard() {
    let mut koema_comp = Headless::new();
    let (parent, child, _other) = setup(&mut koema_comp, Kind::Modal);
    let (x, y) = parent_only_point(&koema_comp, &parent, &child.window);
    koema_comp.state.minimize_window(&child.window);

    koema_comp.click(x, y);

    assert_active(&koema_comp, &koema_comp.window(&parent));
    assert!(koema_comp.state.is_minimized(&child.window), "it stays minimised");
}

#[test]
fn a_modal_child_on_another_area_does_not_take_the_keyboard() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let mut shell = koema_comp.connect_shell();
    let (mut parent, child, _other) = setup(&mut koema_comp, Kind::Modal);
    // the user goes to a new Área de Trabalho; the shell brings the parent there, alone
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    assert_eq!(workspaces(&koema_comp, &output), (2, 1));
    shell_brings(&mut koema_comp, &mut shell, &mut parent);
    let parent_window = koema_comp.window(&parent);
    assert!(
        !koema_comp.stacking().contains(&child.window),
        "the child was left on the Área it was on"
    );

    assert_active(&koema_comp, &parent_window);
}

#[test]
fn locked_a_click_and_the_programs_request_leave_the_keyboard_with_the_lock_screen_and_the_unlock_follows_the_rule() {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let (mut parent, child, mut other) = setup(&mut koema_comp, Kind::Modal);
    let (x, y) = parent_only_point(&koema_comp, &parent, &child.window);
    let mut screen: LockScreen = koema_comp.lock_session();
    let on_lock_screen = |koema_comp: &Headless, screen: &LockScreen| {
        let surface = koema_comp.server_surface(&screen.client, screen.surface.as_ref().unwrap());
        let focus = koema_comp.state.seat.get_keyboard().unwrap().current_focus();
        use smithay::wayland::seat::WaylandFocus;
        focus.and_then(|f| f.wl_surface().map(|s| s.into_owned())) == Some(surface)
    };
    assert!(on_lock_screen(&koema_comp, &screen));

    koema_comp.click(x, y);
    assert!(on_lock_screen(&koema_comp, &screen), "a click cannot reach the session");
    shell_brings(&mut koema_comp, &mut shell, &mut parent);
    assert!(on_lock_screen(&koema_comp, &screen), "nor the program's request");
    koema_comp.type_key(30);
    koema_comp.sync(&mut [&mut parent, &mut other]);
    assert!(parent.client.events.keys.is_empty(), "no key reached the parent or its child");

    // a locked frame, so that the lock is confirmed, then the unlock
    render(&mut koema_comp, &mut BackgroundEffects::default(), &mut software_renderer());
    koema_comp.roundtrip(&mut screen.client);
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
    assert_active(&koema_comp, &child.window);
}

#[test]
fn no_protocol_lets_a_window_of_one_program_be_the_parent_of_another_programs() {
    let mut koema_comp = Headless::new();
    let client = koema_comp.connect();
    let names = client.global_names();
    assert!(names.contains(&"xdg_wm_dialog_v1"), "the dialog hint is announced: {names:?}");
    assert!(
        !names.iter().any(|n| n.contains("exporter") || n.contains("importer")),
        "no xdg-foreign: {names:?}"
    );
}

#[test]
fn of_two_modal_children_the_one_in_front_keeps_the_keyboard_and_its_place_each_time_the_parent_is_raised() {
    let mut koema_comp = Headless::new();
    let (mut parent, first, mut other) = setup(&mut koema_comp, Kind::Modal);
    let toplevel = parent.toplevel.clone();
    let second = open_child(&mut koema_comp, &mut parent, &toplevel, "Segunda", (60, 40), Kind::Modal);
    koema_comp.sync(&mut [&mut parent, &mut other]);
    let (x, y) = parent_only_point(&koema_comp, &parent, &first.window);
    let covered = koema_comp.state.space.element_geometry(&second.window).unwrap();
    assert!(!covered.contains((x as i32, y as i32)), "the point is on the parent only");

    for click in 1..=3 {
        koema_comp.click(x, y);
        assert_active(&koema_comp, &second.window);
        assert_eq!(
            koema_comp.stacking().last(),
            Some(&second.window),
            "click {click}: the one in front stays in front"
        );
        assert!(index(&koema_comp, &second.window) > index(&koema_comp, &first.window));
    }
}
