//! "Koema Comp sem tela": the keyboard on superfícies ancoradas that ask for it (Painéis), and
//! menus opened from superfícies ancoradas.

mod common;

use koema_comp::render::BackgroundEffects;
use wayland_client::protocol::{wl_seat, wl_shm};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer,
    zwlr_layer_surface_v1::{Anchor, KeyboardInteractivity},
};

use common::*;

/// The Koema Shell, connected with a keyboard and a pointer.
fn connect_shell(koema_comp: &mut Headless) -> (TestClient, wl_seat::WlSeat) {
    let shell = koema_comp.connect_shell();
    let seat: wl_seat::WlSeat = shell.bind(9);
    seat.get_keyboard(&shell.qh, ());
    seat.get_pointer(&shell.qh, ());
    (shell, seat)
}

/// The app asks for tela cheia and draws in blue at the size it is told.
fn go_fullscreen(koema_comp: &mut Headless, app: &mut App) {
    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [app]);
    let serial = *app.client.events.xdg_configures.last().unwrap();
    app.xdg_surface.ack_configure(serial);
    let blue = |_, _| [255, 0, 0, 255];
    let buffer = app
        .client
        .painted_buffer(&app.shm, OUTPUT_SIZE.0, OUTPUT_SIZE.1, Some(blue));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

fn green_at(image: &[u8], x: i32, y: i32) -> u8 {
    image[((y * OUTPUT_SIZE.0 + x) * 4 + 1) as usize]
}

const IN_THE_PANEL: (i32, i32) = (100, 500);

/// A window under where the bar's menu goes, the bar, and a press on its button at the right
/// end, whose serial the menu grabs with.
fn bar_and_window_under_its_menu(koema_comp: &mut Headless) -> (App, TestClient, wl_seat::WlSeat, Bar, u32) {
    let app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 900, 300);
    let (mut shell, seat) = connect_shell(koema_comp);
    let bar = open_bar(koema_comp, &mut shell);
    koema_comp.click(1250.0, 700.0);
    koema_comp.roundtrip(&mut shell);
    let (serial, _) = *shell.events.button_presses.last().expect("the press on the bar");
    (app, shell, seat, bar, serial)
}

/// The bar's button at its right end, and the menu it opens.
const BUTTON: (i32, i32, i32, i32) = (1230, 0, 40, 48);
const MENU_SIZE: (i32, i32) = (200, 150);
/// On both the menu and the window under it.
const IN_THE_MENU: (f64, f64) = (1150.0, 560.0);

#[test]
fn a_menu_of_the_bar_opens_where_asked_on_the_monitor_and_takes_the_pointer_in_front_of_windows() {
    let mut koema_comp = Headless::new();
    let (_app, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);

    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );
    koema_comp.motion(IN_THE_MENU.0, IN_THE_MENU.1);
    koema_comp.roundtrip(&mut shell);

    assert_eq!(
        shell.events.popup_geometry,
        Some((1280 - 200, -150, 200, 150)),
        "above the button, slid left to stay on the monitor"
    );
    assert_eq!(
        koema_comp.state.surface_under(IN_THE_MENU.into()).map(|(s, _)| s),
        Some(koema_comp.server_surface(&shell, &menu.surface))
    );
    assert_eq!(shell.events.pointer_focus.as_ref(), Some(&menu.surface));
}

#[test]
fn a_menu_of_the_bar_takes_the_keyboard_and_gives_it_back_to_the_window_when_it_closes() {
    let mut koema_comp = Headless::new();
    let (mut app, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);
    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&menu.surface));
    assert_eq!(shell.events.keys, vec![KEY_A]);
    assert_eq!(app.client.events.keyboard_focus, None);
    assert!(app.client.events.keys.is_empty());

    menu.destroy(); // as GTK does on Esc or a choice
    koema_comp.roundtrip(&mut shell);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_B]);
    assert_eq!(
        shell.events.keyboard_entered,
        vec![menu.surface],
        "never the bar, which does not ask for the keyboard"
    );
}

#[test]
fn a_click_outside_a_menu_of_the_bar_closes_only_it_and_the_window_gets_the_keyboard_back() {
    let mut koema_comp = Headless::new();
    let (mut app, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);
    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );
    let presses = app.client.events.button_presses.len();

    koema_comp.click(1000.0, 400.0); // on the window, away from the menu
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(shell.events.popups_done, 1, "the menu is told to close");
    assert_eq!(
        app.client.events.button_presses.len(),
        presses + 1,
        "the press reached the window"
    );

    menu.destroy(); // as GTK does when told
    koema_comp.roundtrip(&mut shell);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_A]);
    assert_eq!(shell.events.keyboard_entered, vec![menu.surface]);
}

#[test]
fn a_window_minimised_while_a_menu_of_the_bar_is_open_leaves_the_keyboard_to_the_one_behind_it() {
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_app(400, 300);
    let (front, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);
    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );

    let window = koema_comp.window(&front);
    koema_comp.state.minimize_window(&window);
    menu.destroy();
    koema_comp.roundtrip(&mut shell);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut behind]);

    assert_eq!(
        behind.client.events.keyboard_focus.as_ref(),
        Some(&behind.surface)
    );
    assert_eq!(behind.client.events.keys, vec![KEY_A]);
}

#[test]
fn a_window_closed_while_a_menu_of_the_bar_is_open_leaves_the_keyboard_to_the_one_behind_it() {
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_app(400, 300);
    let (mut front, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);
    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );

    front.toplevel.destroy();
    front.surface.destroy();
    koema_comp.roundtrip(&mut front.client);
    menu.destroy();
    koema_comp.roundtrip(&mut shell);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut behind]);

    assert_eq!(
        behind.client.events.keyboard_focus.as_ref(),
        Some(&behind.surface)
    );
    assert_eq!(behind.client.events.keys, vec![KEY_A]);
}

#[test]
fn the_window_a_menu_of_the_bar_will_give_the_keyboard_back_to_stays_active_in_the_window_list() {
    use common::foreign_toplevel::State;
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let _app = koema_comp.open_app_with(400, 300, |_, toplevel| toplevel.set_title("Notas".into()));
    let (mut shell, seat) = connect_shell(&mut koema_comp);
    let bar = open_bar(&mut koema_comp, &mut shell);
    koema_comp.click(1250.0, 700.0);
    koema_comp.roundtrip(&mut shell);
    let (serial, _) = *shell.events.button_presses.last().unwrap();

    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );
    koema_comp.roundtrip(&mut list);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&menu.surface));
    assert!(
        list.toplevel("Notas").is(State::Activated),
        "while the menu is open"
    );
}

#[test]
fn koema_comp_shortcuts_still_work_while_a_menu_of_the_bar_is_open() {
    let mut koema_comp = Headless::new();
    let (_app, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);
    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    koema_comp.roundtrip(&mut shell);

    assert!(koema_comp.state.quit_requested);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&menu.surface));
    // evdev codes of the modifiers, which do reach it
    assert_eq!(shell.events.keys, [56, 42], "E did not reach the menu");
}

#[test]
fn a_monitor_plugged_or_unplugged_while_a_menu_of_the_bar_is_open_leaves_the_keyboard_to_it_or_the_window() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    let (mut app, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);
    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );

    // a monitor plugged in: the menu, still shown, keeps the keyboard
    koema_comp.add_monitor("externo", OUTPUT_SIZE);
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&menu.surface));
    assert_eq!(shell.events.keys, vec![KEY_A]);

    // the bar's monitor unplugged: the window, moved to the other one, gets the keyboard
    koema_comp.place(&app, OUTPUT_SIZE.0 + 100, 100);
    koema_comp.state.remove_output(&laptop);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_B]);
}

#[test]
fn a_menu_of_the_bar_gone_with_the_shell_gives_the_keyboard_back_to_the_window() {
    let mut koema_comp = Headless::new();
    let (mut app, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);
    let _menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );

    drop(shell); // the shell process ends: its socket closes, in no particular order
    koema_comp.dispatch();
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_A]);
}

#[test]
fn a_menu_of_a_panel_takes_the_keyboard_and_gives_it_back_to_the_panel_when_it_closes() {
    let mut koema_comp = Headless::new();
    let (_app, mut shell, seat, _bar, _) = bar_and_window_under_its_menu(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koema_comp.click(100.0, 500.0);
    koema_comp.roundtrip(&mut shell);
    let (serial, _) = *shell.events.button_presses.last().unwrap();

    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &panel,
        &seat,
        serial,
        (50, 100, 40, 20),
        (100, 80),
    );
    assert_eq!(
        shell.events.keyboard_focus.as_ref(),
        Some(&menu.surface),
        "the keyboard is in the menu"
    );

    koema_comp.click(1000.0, 400.0); // on the window
    koema_comp.roundtrip(&mut shell);

    assert_eq!(shell.events.popups_done, 1);
    assert_eq!(
        shell.events.keyboard_focus.as_ref(),
        Some(&panel.surface),
        "the Painel has the keyboard again: the click closed only its menu"
    );
}

#[test]
fn a_panel_closed_with_its_menu_open_gives_the_keyboard_back_to_the_window() {
    let mut koema_comp = Headless::new();
    let (mut app, mut shell, seat, _bar, _) = bar_and_window_under_its_menu(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koema_comp.click(100.0, 500.0);
    koema_comp.roundtrip(&mut shell);
    let (serial, _) = *shell.events.button_presses.last().unwrap();
    let menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &panel,
        &seat,
        serial,
        (50, 100, 40, 20),
        (100, 80),
    );

    menu.destroy();
    panel.layer.destroy();
    panel.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_A]);
}

// "Imagem renderizada": needs Mesa's software EGL device, like tests/blur.rs.
#[test]
fn a_menu_of_the_bar_is_drawn_in_front_of_the_window_under_it() {
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    let mut koema_comp = Headless::new();
    let (_app, mut shell, seat, bar, serial) = bar_and_window_under_its_menu(&mut koema_comp);

    let _menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &bar,
        &seat,
        serial,
        BUTTON,
        MENU_SIZE,
    );
    let image = render(&mut koema_comp, &mut effects, &mut renderer);

    let (x, y) = (IN_THE_MENU.0 as i32, IN_THE_MENU.1 as i32);
    assert_eq!(red_at(&image, x, y), 255, "the menu");
}

#[test]
fn a_panel_with_the_keyboard_takes_the_pointer_in_front_of_a_fullscreen_window() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    go_fullscreen(&mut koema_comp, &mut app);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);

    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    let at = (IN_THE_PANEL.0 as f64, IN_THE_PANEL.1 as f64).into();

    assert_eq!(
        koema_comp.state.surface_under(at).map(|(s, _)| s),
        Some(koema_comp.server_surface(&shell, &panel.surface))
    );
}

#[test]
fn a_top_surface_without_the_keyboard_stays_behind_a_fullscreen_window() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    go_fullscreen(&mut koema_comp, &mut app);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);

    let _panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::None,
    );
    let at = (IN_THE_PANEL.0 as f64, IN_THE_PANEL.1 as f64).into();

    assert_eq!(
        koema_comp.state.surface_under(at).map(|(s, _)| s),
        Some(koema_comp.server_surface(&app.client, &app.surface))
    );
}

// "Imagem renderizada": needs Mesa's software EGL device, like tests/blur.rs.
#[test]
fn a_panel_with_the_keyboard_is_drawn_in_front_of_a_fullscreen_window() {
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    go_fullscreen(&mut koema_comp, &mut app);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);

    let _panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    let in_front = render(&mut koema_comp, &mut effects, &mut renderer);
    koema_comp.click(800.0, 200.0); // on the fullscreen window: the Painel loses the keyboard
    let behind = render(&mut koema_comp, &mut effects, &mut renderer);

    assert_eq!(
        green_at(&in_front, IN_THE_PANEL.0, IN_THE_PANEL.1),
        255,
        "the Painel"
    );
    assert_eq!(
        green_at(&behind, IN_THE_PANEL.0, IN_THE_PANEL.1),
        0,
        "the window again"
    );
}

#[test]
fn a_panel_that_asks_for_the_keyboard_gets_it_and_gives_it_back_to_the_window_when_it_goes() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);

    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koema_comp.sync(&mut [&mut app]);
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
    assert_eq!(shell.events.keys, vec![KEY_A]);
    assert_eq!(app.client.events.keyboard_focus, None);
    assert!(app.client.events.keys.is_empty());

    panel.layer.destroy();
    panel.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_B]);
}

#[test]
fn a_panel_hidden_without_being_destroyed_gives_the_keyboard_back_and_takes_it_again_when_shown() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );

    panel.surface.attach(None, 0, 0);
    panel.surface.commit();
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(shell.events.keyboard_focus, None);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));

    // unmapped, it is back to its state before the first commit, and maps the same way
    panel.layer.set_anchor(Anchor::Bottom | Anchor::Left);
    panel.layer.set_size(PANEL_SIZE.0, PANEL_SIZE.1);
    panel
        .layer
        .set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
    panel.surface.commit();
    koema_comp.roundtrip(&mut shell);
    let (serial, _, _) = *shell.events.layer_configures.last().unwrap();
    panel.layer.ack_configure(serial);
    let shm: wl_shm::WlShm = shell.bind(1);
    let buffer = shell.shm_buffer(&shm, PANEL_SIZE.0 as i32, PANEL_SIZE.1 as i32);
    panel.surface.attach(Some(&buffer), 0, 0);
    panel.surface.commit();
    koema_comp.roundtrip(&mut shell);

    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
}

#[test]
fn a_click_on_a_window_takes_the_keyboard_from_the_panel_and_reaches_the_window() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 600, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));

    koema_comp.click(800.0, 250.0);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(
        shell.events.keyboard_focus, None,
        "the Painel is told it lost the keyboard"
    );
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(
        app.client.events.button_presses.len(),
        1,
        "the press reached the window"
    );
}

#[test]
fn a_click_on_the_background_takes_the_keyboard_from_the_panel() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 600, 100);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );

    koema_comp.click(1000.0, 600.0);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(
        shell.events.keyboard_focus, None,
        "the Painel is told it lost the keyboard"
    );
    assert_eq!(
        app.client.events.keyboard_focus, None,
        "the background takes no keyboard"
    );
}

#[test]
fn a_click_inside_the_panel_keeps_the_keyboard_there() {
    let mut koema_comp = Headless::new();
    let _app = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );

    koema_comp.click(100.0, 500.0);
    koema_comp.roundtrip(&mut shell);

    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
    assert_eq!(shell.events.button_presses.len(), 1);
}

#[test]
fn the_bar_which_does_not_ask_for_the_keyboard_does_not_take_it() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);

    let _bar = open_bar(&mut koema_comp, &mut shell);
    let _panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::None,
    );
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut shell);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(shell.events.keyboard_focus, None);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_A]);
}

#[test]
fn koema_comp_shortcuts_still_work_while_a_panel_has_the_keyboard() {
    let mut koema_comp = Headless::new();
    let _app = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let _panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );

    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_E]);
    koema_comp.roundtrip(&mut shell);

    assert!(koema_comp.state.quit_requested);
    // evdev codes of the modifiers, which do reach it
    assert_eq!(shell.events.keys, [56, 42], "E did not reach the Painel");
}

#[test]
fn a_window_minimised_while_a_panel_is_open_leaves_the_keyboard_to_the_one_behind_it() {
    let mut koema_comp = Headless::new();
    let mut behind = koema_comp.open_app(400, 300);
    let front = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );

    let window = koema_comp.window(&front);
    koema_comp.state.minimize_window(&window); // as from the bar
    panel.layer.destroy();
    panel.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut behind]);

    assert_eq!(
        behind.client.events.keyboard_focus.as_ref(),
        Some(&behind.surface)
    );
    assert_eq!(behind.client.events.keys, vec![KEY_A]);
}

#[test]
fn a_panel_and_its_menu_gone_with_the_shell_give_the_keyboard_back_to_the_window() {
    let mut koema_comp = Headless::new();
    let (mut app, mut shell, seat, _bar, _) = bar_and_window_under_its_menu(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koema_comp.click(100.0, 500.0);
    koema_comp.roundtrip(&mut shell);
    let (serial, _) = *shell.events.button_presses.last().unwrap();
    let _menu = open_menu(
        &mut koema_comp,
        &mut shell,
        &panel,
        &seat,
        serial,
        (50, 100, 40, 20),
        (100, 80),
    );

    drop(shell); // the shell process ends: its socket closes, in no particular order
    koema_comp.dispatch();
    koema_comp.type_key(KEY_A);
    koema_comp.sync(&mut [&mut app]);

    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_A]);
}

#[test]
fn the_window_a_panel_will_give_the_keyboard_back_to_stays_active_in_the_window_list() {
    use common::foreign_toplevel::State;
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let _app = koema_comp.open_app_with(400, 300, |_, toplevel| toplevel.set_title("Notas".into()));
    let (mut shell, _seat) = connect_shell(&mut koema_comp);

    let _panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );
    koema_comp.roundtrip(&mut list);
    assert!(
        list.toplevel("Notas").is(State::Activated),
        "while the Painel is open"
    );

    koema_comp.click(1000.0, 600.0); // on the background
    koema_comp.roundtrip(&mut list);
    assert!(!list.toplevel("Notas").is(State::Activated));
}

#[test]
fn a_monitor_plugged_or_unplugged_while_a_panel_is_open_leaves_the_keyboard_to_it_or_its_window() {
    let mut koema_comp = Headless::new();
    let laptop = koema_comp.output.clone();
    koema_comp.add_monitor("externo", OUTPUT_SIZE);
    // the window on the second monitor, the Painel on the first
    koema_comp.motion(1500.0, 100.0);
    let mut app = koema_comp.open_app(400, 300);
    let (mut shell, _seat) = connect_shell(&mut koema_comp);
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        Layer::Top,
        KeyboardInteractivity::OnDemand,
    );

    // a monitor plugged in: the Painel, still shown, keeps the keyboard
    koema_comp.add_monitor("terceiro", OUTPUT_SIZE);
    koema_comp.type_key(KEY_A);
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.events.keyboard_focus.as_ref(), Some(&panel.surface));
    assert_eq!(shell.events.keys, vec![KEY_A]);

    // its monitor unplugged: the window it would have given the keyboard back to gets it
    koema_comp.state.remove_output(&laptop);
    koema_comp.type_key(KEY_B);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert_eq!(app.client.events.keys, vec![KEY_B]);
}
