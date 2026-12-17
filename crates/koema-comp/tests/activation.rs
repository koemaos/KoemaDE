//! "Koema Comp sem tela": which activation requests (xdg-activation) Koema Comp grants. An app may
//! bring a window to the user only with a token the Koema Shell asked for, as for an app it
//! launches, or one asked for with the last click or key press the asking app got; otherwise only a
//! minimised window comes back, in its own Área de Trabalho.

mod common;

use koema_comp::window::WindowElement;
use smithay::input::keyboard::Keycode;
use wayland_client::protocol::wl_seat;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;

use common::*;

const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
/// Creates an Área de Trabalho after the last and shows it, in the window mode.
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];

/// The token `c` gets from Koema Comp, asked with the serial of an input on `seat`, if any.
fn token(koema_comp: &mut Headless, c: &mut TestClient, input: Option<(u32, &wl_seat::WlSeat)>) -> String {
    let activation: xdg_activation_v1::XdgActivationV1 = c.bind(1);
    let token = activation.get_activation_token(&c.qh, ());
    if let Some((serial, seat)) = input {
        token.set_serial(serial, seat);
    }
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

/// A window left behind on the first Área de Trabalho, with the second one shown.
fn window_on_a_hidden_area(koema_comp: &mut Headless) -> (App, WindowElement) {
    let app = koema_comp.open_app(300, 200);
    let window = koema_comp.window(&app);
    koema_comp.chord(&NEW_WORKSPACE);
    assert_eq!(workspaces(koema_comp, &koema_comp.output.clone()), (2, 1));
    (app, window)
}

#[test]
fn an_app_on_a_hidden_area_cannot_bring_the_user_there_with_its_own_token() {
    let mut koema_comp = Headless::new();
    let (mut app, window) = window_on_a_hidden_area(&mut koema_comp);

    let own = token(&mut koema_comp, &mut app.client, None);
    activate(&mut koema_comp, &mut app, own);
    // nor with a serial of its own that is not an input it got: its configure
    let serial = *app.client.events.xdg_configures.last().unwrap();
    let seat = app.seat.clone();
    let configure = token(&mut koema_comp, &mut app.client, Some((serial, &seat)));
    activate(&mut koema_comp, &mut app, configure);

    assert_eq!(workspaces(&koema_comp, &koema_comp.output.clone()), (2, 1));
    assert_ne!(koema_comp.state.focused_window(), Some(window));
}

#[test]
fn a_token_the_koema_shell_asked_for_brings_the_window_to_the_area_the_user_is_on() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let wl_output = shell.bind_output(0);
    // a single-instance app with its only window on the first Área, one minimised there too
    let mut app = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Editor".into()));
    let window = koema_comp.window(&app);
    let mut other = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Notas".into()));
    let minimised = koema_comp.window(&other);
    koema_comp.state.minimize_window(&minimised);
    koema_comp.chord(&NEW_WORKSPACE);
    assert_eq!(workspaces(&koema_comp, &output), (2, 1));

    // launched again from the bar, as the shell does: a token with no surface of its own
    let launched = token(&mut koema_comp, &mut shell, None);
    activate(&mut koema_comp, &mut app, launched);

    assert_eq!(
        workspaces(&koema_comp, &output),
        (2, 1),
        "the user stays where they are"
    );
    assert!(koema_comp.stacking().contains(&window));
    assert_eq!(koema_comp.state.focused_window(), Some(window.clone()));
    koema_comp.roundtrip(&mut shell);
    let second = Some(shell.area_handle(&wl_output, 1));
    assert_eq!(
        shell.area_of_window("Editor"),
        second,
        "the lists are told the move"
    );
    assert!(shell.toplevel("Editor").is(foreign_toplevel::State::Activated));

    // a minimised one comes back restored
    let launched = token(&mut koema_comp, &mut shell, None);
    activate(&mut koema_comp, &mut other, launched);
    assert_eq!(workspaces(&koema_comp, &output), (2, 1));
    assert!(!koema_comp.state.is_minimized(&minimised));
    assert_eq!(koema_comp.state.focused_window(), Some(minimised));
    koema_comp.roundtrip(&mut shell);
    assert_eq!(shell.area_of_window("Notas"), second);
}

#[test]
fn a_token_the_koema_shell_asked_for_only_focuses_a_window_shown_on_another_monitor() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(300, 200);
    let window = koema_comp.window(&app);
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.motion(1500.0, 100.0);
    let _there = koema_comp.open_app(300, 200);
    assert_ne!(koema_comp.state.focused_window(), Some(window.clone()));

    let mut shell = koema_comp.connect_shell();
    let launched = token(&mut koema_comp, &mut shell, None);
    activate(&mut koema_comp, &mut app, launched);

    assert_eq!(koema_comp.state.focused_window(), Some(window.clone()));
    assert_ne!(koema_comp.state.output_of(&window), Some(external), "not moved");
}

#[test]
fn a_token_the_koema_shell_asked_for_brings_the_window_to_the_monitor_launched_from() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    let mut app = koema_comp.open_app(300, 200);
    let window = koema_comp.window(&app);
    let behind = koema_comp.open_app(300, 200);
    let left_behind = koema_comp.window(&behind);
    koema_comp.chord(&NEW_WORKSPACE);
    // the active window on the other monitor, the pointer back on this one's bar
    let external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.motion(1500.0, 100.0);
    let _there = koema_comp.open_app(300, 200);
    let shown_there = workspaces(&koema_comp, &external);
    koema_comp.motion(100.0, 100.0);

    let mut shell = koema_comp.connect_shell();
    let launched = token(&mut koema_comp, &mut shell, None);
    activate(&mut koema_comp, &mut app, launched);

    assert_eq!(koema_comp.state.output_of(&window), Some(output.clone()));
    assert_eq!(workspaces(&koema_comp, &output), (2, 1));
    assert_eq!(workspaces(&koema_comp, &external), shown_there);
    assert_eq!(koema_comp.state.focused_window(), Some(window));

    // the Área it left keeps the window left in front of it as its active one
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(koema_comp.state.focused_window(), Some(left_behind));
}

#[test]
fn a_token_asked_with_a_click_the_app_just_got_brings_another_apps_window() {
    let mut koema_comp = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koema_comp);
    // as a link clicked in one app opens in another one already open
    let mut clicked = koema_comp.open_app(300, 200);
    koema_comp.place(&clicked, 100, 100);
    koema_comp.click(200.0, 200.0);
    koema_comp.roundtrip(&mut clicked.client);
    let (serial, _) = *clicked.client.events.button_presses.last().expect("the click");
    let seat = clicked.seat.clone();

    let link = token(&mut koema_comp, &mut clicked.client, Some((serial, &seat)));
    activate(&mut koema_comp, &mut other, link);

    assert_eq!(workspaces(&koema_comp, &koema_comp.output.clone()), (2, 0));
    assert_eq!(koema_comp.state.focused_window(), Some(window));
}

#[test]
fn a_token_asked_with_the_pointer_resting_on_the_app_or_a_made_up_serial_brings_nothing() {
    let mut koema_comp = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koema_comp);
    let mut resting = koema_comp.open_app(300, 200);
    koema_comp.place(&resting, 100, 100);
    koema_comp.motion(200.0, 200.0);
    koema_comp.roundtrip(&mut resting.client);
    let enter = resting.client.events.pointer_enter_serial;
    let seat = resting.seat.clone();

    for serial in [enter, enter + 1, enter + 100] {
        let made_up = token(&mut koema_comp, &mut resting.client, Some((serial, &seat)));
        activate(&mut koema_comp, &mut other, made_up);
    }

    assert_eq!(workspaces(&koema_comp, &koema_comp.output.clone()), (2, 1));
    assert_ne!(koema_comp.state.focused_window(), Some(window));
}

#[test]
fn a_token_asked_with_a_key_the_app_just_got_brings_another_apps_window() {
    let mut koema_comp = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koema_comp);
    let mut typed = koema_comp.open_app(300, 200);
    koema_comp.type_key(28); // Enter on a link
    koema_comp.roundtrip(&mut typed.client);
    let serial = typed.client.events.key_press_serial;
    assert_ne!(serial, 0, "the key press");
    let seat = typed.seat.clone();

    let link = token(&mut koema_comp, &mut typed.client, Some((serial, &seat)));
    activate(&mut koema_comp, &mut other, link);

    assert_eq!(workspaces(&koema_comp, &koema_comp.output.clone()), (2, 0));
    assert_eq!(koema_comp.state.focused_window(), Some(window));
}

/// Firefox, at a click on its notification, asks first with a token of its
/// own, made with the last key it got before the user went elsewhere.
#[test]
fn a_token_asked_with_a_key_older_than_a_press_elsewhere_brings_nothing() {
    let mut koema_comp = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koema_comp);
    let mut typed = koema_comp.open_app(300, 200);
    koema_comp.place(&typed, 100, 100);
    koema_comp.type_key(28);
    koema_comp.roundtrip(&mut typed.client);
    let serial = typed.client.events.key_press_serial;
    assert_ne!(serial, 0, "the key press");
    let seat = typed.seat.clone();
    // the user clicks elsewhere meanwhile, as on an Aviso
    koema_comp.click(900.0, 600.0);

    let stale = token(&mut koema_comp, &mut typed.client, Some((serial, &seat)));
    activate(&mut koema_comp, &mut other, stale);

    assert_eq!(workspaces(&koema_comp, &koema_comp.output.clone()), (2, 1));
    assert_ne!(koema_comp.state.focused_window(), Some(window));
}

#[test]
fn a_minimised_window_on_a_hidden_area_comes_back_there_with_its_own_token() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(300, 200);
    let window = koema_comp.window(&app);
    koema_comp.state.minimize_window(&window);
    koema_comp.chord(&NEW_WORKSPACE);
    assert!(koema_comp.state.is_minimized(&window));

    let own = token(&mut koema_comp, &mut app.client, None);
    activate(&mut koema_comp, &mut app, own);

    assert!(!koema_comp.state.is_minimized(&window));
    assert_eq!(
        workspaces(&koema_comp, &koema_comp.output.clone()),
        (2, 1),
        "the user stays where they are"
    );
    assert!(!koema_comp.stacking().contains(&window), "its Área is not shown");
}

#[test]
fn a_token_asked_with_a_click_in_the_apps_own_menu_brings_another_apps_window() {
    use wayland_client::protocol::{wl_compositor, wl_shm};
    use wayland_protocols::xdg::shell::client::{xdg_positioner, xdg_wm_base};

    let mut koema_comp = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koema_comp);
    let mut app = koema_comp.open_app(300, 200);
    koema_comp.place(&app, 100, 100);
    koema_comp.click(250.0, 250.0);
    koema_comp.roundtrip(&mut app.client);
    let (opened_with, _) = *app.client.events.button_presses.last().expect("the click");

    // a context menu, grabbing the pointer as GTK's and Qt's do
    let c = &app.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let shm: wl_shm::WlShm = c.bind(1);
    let positioner = wm_base.create_positioner(&c.qh, ());
    positioner.set_size(100, 100);
    positioner.set_anchor_rect(10, 10, 1, 1);
    positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
    positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
    let surface = compositor.create_surface(&c.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let popup = xdg_surface.get_popup(Some(&app.xdg_surface), &positioner, &c.qh, ());
    popup.grab(&app.seat, opened_with);
    surface.commit();
    koema_comp.roundtrip(&mut app.client);
    xdg_surface.ack_configure(*app.client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&app.client.shm_buffer(&shm, 100, 100)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut app.client);

    // "open link" in the menu
    koema_comp.click(150.0, 150.0);
    koema_comp.roundtrip(&mut app.client);
    let (serial, _) = *app.client.events.button_presses.last().unwrap();
    assert_ne!(serial, opened_with, "the click reached the menu");
    let seat = app.seat.clone();
    let link = token(&mut koema_comp, &mut app.client, Some((serial, &seat)));
    activate(&mut koema_comp, &mut other, link);

    assert_eq!(workspaces(&koema_comp, &koema_comp.output.clone()), (2, 0));
    assert_eq!(koema_comp.state.focused_window(), Some(window));
}

/// A window a rule sends to a hidden Área de Trabalho stays there, unseen
/// and unfocused, when its app activates it with the token it was launched with, as Qt apps
/// do as they open; a token asked for after it opened brings it as any other.
#[test]
fn a_window_a_rule_sent_to_another_area_is_not_brought_by_the_token_it_was_launched_with() {
    let mut koema_comp = Headless::new();
    koema_comp.configure(
        "rule-launch-token",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n",
    );
    let output = koema_comp.output.clone();
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    let mut terminal = koema_comp.open_app(300, 200);
    let focused = koema_comp.state.focused_window();
    assert_eq!(focused, Some(koema_comp.window(&terminal)));

    // launched from the bar
    let launched = token(&mut koema_comp, &mut shell, None);
    let mut mail = koema_comp.open_app_with(300, 200, |_, t| t.set_app_id("mail".into()));
    activate(&mut koema_comp, &mut mail, launched);
    assert_eq!(workspaces(&koema_comp, &output), (2, 0), "the user stays");
    assert_eq!(koema_comp.stacking().len(), 1, "and so does the window");
    assert_eq!(koema_comp.state.focused_window(), focused);

    // launched by a terminal, with the key it just got
    koema_comp.type_key(28);
    koema_comp.roundtrip(&mut terminal.client);
    let serial = terminal.client.events.key_press_serial;
    let seat = terminal.seat.clone();
    let typed = token(&mut koema_comp, &mut terminal.client, Some((serial, &seat)));
    let mut second = koema_comp.open_app_with(300, 200, |_, t| t.set_app_id("mail".into()));
    activate(&mut koema_comp, &mut second, typed);
    assert_eq!(workspaces(&koema_comp, &output), (2, 0));
    assert_eq!(koema_comp.stacking().len(), 1);
    assert_eq!(koema_comp.state.focused_window(), focused);

    // launched again later from the bar, it comes
    let again = token(&mut koema_comp, &mut shell, None);
    activate(&mut koema_comp, &mut mail, again);
    assert_eq!(workspaces(&koema_comp, &output), (2, 0));
    assert_eq!(koema_comp.stacking().len(), 2);
    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&mail)));
}
