//! "Koema Comp sem tela": a Wayland dialog (a toplevel with a parent) stays in front of its
//! parent when the parent is raised, however it was.

mod common;

use koema_comp::window::WindowElement;
use smithay::{backend::input::KeyState, input::keyboard::Keycode};
use wayland_client::protocol::{wl_compositor, wl_seat::WlSeat};
use wayland_protocols::xdg::shell::client::xdg_wm_base;

use common::*;

const KEY_TAB: Keycode = Keycode::new(15 + 8);

/// A window of `parent`'s app whose parent it is, mapped at width x height; it has the focus.
fn open_dialog(koema_comp: &mut Headless, parent: &mut App, width: i32, height: i32) -> WindowElement {
    let c = &parent.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_parent(Some(&parent.toplevel));
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    xdg_surface.ack_configure(*parent.client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&parent.client.shm_buffer(&parent.shm, width, height)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    koema_comp.state.focused_window().expect("the dialog has the focus")
}

fn index(koema_comp: &Headless, window: &WindowElement) -> usize {
    koema_comp.stacking().iter().position(|w| w == window).expect("in the stack")
}

/// A parent titled "Pai", a dialog of it, and another window in front of both.
fn setup(koema_comp: &mut Headless) -> (App, WindowElement, App) {
    let mut parent = koema_comp.open_app_with(400, 300, |_, t| t.set_title("Pai".into()));
    koema_comp.place(&parent, 100, 100);
    let dialog = open_dialog(koema_comp, &mut parent, 100, 80);
    let mut other = koema_comp.open_app_with(200, 150, |_, t| t.set_title("Outra".into()));
    koema_comp.place(&other, 800, 400);
    koema_comp.sync(&mut [&mut parent, &mut other]);
    (parent, dialog, other)
}

fn assert_dialog_in_front_of_parent(koema_comp: &Headless, parent: &App, dialog: &WindowElement) {
    let parent = koema_comp.window(parent);
    assert!(
        index(koema_comp, dialog) > index(koema_comp, &parent),
        "the dialog is in front of its parent: {:?}",
        koema_comp.stacking().iter().map(|w| w == dialog).collect::<Vec<_>>()
    );
}

#[test]
fn a_click_on_the_parent_leaves_its_dialog_in_front_of_it() {
    let mut koema_comp = Headless::new();
    let (parent, dialog, _other) = setup(&mut koema_comp);
    let area = koema_comp.geometry(&parent);
    let covered = koema_comp.state.space.element_geometry(&dialog).unwrap();
    // a corner of the parent the dialog does not cover
    let (x, y) = (area.loc.x + 10, area.loc.y + 10);
    assert!(!covered.contains((x, y)), "the point is on the parent only");

    koema_comp.click(x as f64, y as f64);

    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&parent)));
    assert_dialog_in_front_of_parent(&koema_comp, &parent, &dialog);
}

#[test]
fn activating_the_parent_from_the_window_list_leaves_its_dialog_in_front_of_it() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let seat: WlSeat = list.bind(9);
    let (mut parent, dialog, mut other) = setup(&mut koema_comp);
    koema_comp.roundtrip(&mut list);

    list.toplevel("Pai").handle.activate(&seat);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut parent, &mut other]);

    assert_dialog_in_front_of_parent(&koema_comp, &parent, &dialog);
    let front = koema_comp.stacking();
    assert_eq!(front.last(), Some(&dialog), "the family is in front of the other window");
}

#[test]
fn the_window_switcher_bringing_the_parent_leaves_its_dialog_in_front_of_it() {
    let mut koema_comp = Headless::new();
    koema_comp.configure("dialogs-switcher", "[shortcuts]\nswitch_windows = \"Alt+Tab\"\n");
    let (parent, dialog, _other) = setup(&mut koema_comp);

    // the switcher lists the other window, then the parent (dialogs go with theirs)
    koema_comp.state.key(KEY_LEFTALT, KeyState::Pressed, time());
    for _ in 0..1 {
        koema_comp.state.key(KEY_TAB, KeyState::Pressed, time());
        koema_comp.state.key(KEY_TAB, KeyState::Released, time());
    }
    koema_comp.state.key(KEY_LEFTALT, KeyState::Released, time());

    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&parent)));
    assert_dialog_in_front_of_parent(&koema_comp, &parent, &dialog);
}

/// A point of `parent` its dialog does not cover.
fn parent_only_point(koema_comp: &Headless, parent: &App, dialog: &WindowElement) -> (f64, f64) {
    let area = koema_comp.geometry(parent);
    let covered = koema_comp.state.space.element_geometry(dialog).unwrap();
    let point = (area.loc.x + 10, area.loc.y + 10);
    assert!(!covered.contains(point), "the point is on the parent only");
    (point.0 as f64, point.1 as f64)
}

#[test]
fn a_minimised_dialog_stays_minimised_when_the_parent_is_raised() {
    let mut koema_comp = Headless::new();
    let (parent, dialog, _other) = setup(&mut koema_comp);
    let point = parent_only_point(&koema_comp, &parent, &dialog);
    koema_comp.state.minimize_window(&dialog);

    koema_comp.click(point.0, point.1);

    assert!(koema_comp.state.is_minimized(&dialog));
    assert!(!koema_comp.stacking().contains(&dialog), "it did not come back on screen");
}

#[test]
fn a_dialog_goes_on_alone_when_its_parent_closes() {
    let mut koema_comp = Headless::new();
    let (mut parent, dialog, mut other) = setup(&mut koema_comp);

    parent.toplevel.destroy();
    parent.xdg_surface.destroy();
    koema_comp.sync(&mut [&mut parent, &mut other]);

    assert!(koema_comp.stacking().contains(&dialog), "the dialog is still on screen");
    assert_eq!(koema_comp.stacking().len(), 2);
}

#[test]
fn a_dialog_is_in_front_of_a_fullscreen_parent_also_after_a_click_on_it() {
    let mut koema_comp = Headless::new();
    let mut parent = koema_comp.open_app(400, 300);
    parent.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut parent]);
    koema_comp.redraw_at_configured_size(&mut parent);
    let dialog = open_dialog(&mut koema_comp, &mut parent, 100, 80);
    assert_dialog_in_front_of_parent(&koema_comp, &parent, &dialog);

    koema_comp.click(5.0, 5.0);
    assert_dialog_in_front_of_parent(&koema_comp, &parent, &dialog);
}

#[test]
fn a_floating_dialog_stays_in_front_of_its_tiled_parent_after_a_click_on_it() {
    let mut koema_comp = Headless::new();
    let (mut parent, dialog, mut other) = setup(&mut koema_comp);
    // Alt+T: Tiling in this Área de Trabalho
    koema_comp.chord(&[KEY_LEFTALT, Keycode::new(20 + 8)]);
    koema_comp.sync(&mut [&mut parent, &mut other]);
    koema_comp.redraw_at_configured_size(&mut parent);
    koema_comp.redraw_at_configured_size(&mut other);
    assert!(koema_comp.window(&parent).is_tiled());
    assert!(!dialog.is_tiled(), "the dialog floats");
    let point = parent_only_point(&koema_comp, &parent, &dialog);

    koema_comp.click(point.0, point.1);

    assert_dialog_in_front_of_parent(&koema_comp, &parent, &dialog);
}

#[test]
fn two_dialogs_of_one_parent_keep_their_order_each_time_the_parent_is_raised() {
    let mut koema_comp = Headless::new();
    let (mut parent, first, mut other) = setup(&mut koema_comp);
    let second = open_dialog(&mut koema_comp, &mut parent, 60, 40);
    koema_comp.sync(&mut [&mut parent, &mut other]);
    assert!(index(&koema_comp, &second) > index(&koema_comp, &first), "the second opened in front of the first");
    let point = parent_only_point(&koema_comp, &parent, &first);
    let covered = koema_comp.state.space.element_geometry(&second).unwrap();
    assert!(!covered.contains((point.0 as i32, point.1 as i32)), "the point is on the parent only");

    for click in 1..=3 {
        koema_comp.click(point.0, point.1);
        assert!(
            index(&koema_comp, &second) > index(&koema_comp, &first),
            "click {click}: the two dialogs keep their order"
        );
        assert_dialog_in_front_of_parent(&koema_comp, &parent, &first);
    }
}
