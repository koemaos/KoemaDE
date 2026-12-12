//! "koemaWM sem tela": which activation requests (xdg-activation) koemaWM grants. An app may
//! bring a window to the user only with a token the Koema Shell asked for, as for an app it
//! launches, or one asked for with the last click or key press the asking app got; otherwise only a
//! minimised window comes back, in its own Área de Trabalho.

mod common;

use koemawm::window::WindowElement;
use smithay::input::keyboard::Keycode;
use wayland_client::protocol::wl_seat;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;

use common::*;

const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
/// Creates an Área de Trabalho after the last and shows it, in the window mode.
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];

/// The token `c` gets from koemaWM, asked with the serial of an input on `seat`, if any.
fn token(koemawm: &mut Headless, c: &mut TestClient, input: Option<(u32, &wl_seat::WlSeat)>) -> String {
    let activation: xdg_activation_v1::XdgActivationV1 = c.bind(1);
    let token = activation.get_activation_token(&c.qh, ());
    if let Some((serial, seat)) = input {
        token.set_serial(serial, seat);
    }
    token.commit();
    koemawm.roundtrip(c);
    c.events.activation_token.take().expect("a token")
}

/// `app` asks for its window to be brought to the user with `token`.
fn activate(koemawm: &mut Headless, app: &mut App, token: String) {
    let activation: xdg_activation_v1::XdgActivationV1 = app.client.bind(1);
    activation.activate(token, &app.surface);
    koemawm.roundtrip(&mut app.client);
}

/// A window left behind on the first Área de Trabalho, with the second one shown.
fn window_on_a_hidden_area(koemawm: &mut Headless) -> (App, WindowElement) {
    let app = koemawm.open_app(300, 200);
    let window = koemawm.window(&app);
    koemawm.chord(&NEW_WORKSPACE);
    assert_eq!(workspaces(koemawm, &koemawm.output.clone()), (2, 1));
    (app, window)
}

#[test]
fn an_app_on_a_hidden_area_cannot_bring_the_user_there_with_its_own_token() {
    let mut koemawm = Headless::new();
    let (mut app, window) = window_on_a_hidden_area(&mut koemawm);

    let own = token(&mut koemawm, &mut app.client, None);
    activate(&mut koemawm, &mut app, own);
    // nor with a serial of its own that is not an input it got: its configure
    let serial = *app.client.events.xdg_configures.last().unwrap();
    let seat = app.seat.clone();
    let configure = token(&mut koemawm, &mut app.client, Some((serial, &seat)));
    activate(&mut koemawm, &mut app, configure);

    assert_eq!(workspaces(&koemawm, &koemawm.output.clone()), (2, 1));
    assert_ne!(koemawm.state.focused_window(), Some(window));
}

#[test]
fn a_token_the_koema_shell_asked_for_brings_the_window_to_the_area_the_user_is_on() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let (mut shell, _) = koemawm.connect_shell_with_lists();
    let wl_output = shell.bind_output(0);
    // a single-instance app with its only window on the first Área, one minimised there too
    let mut app = koemawm.open_app_with(300, 200, |_, t| t.set_title("Editor".into()));
    let window = koemawm.window(&app);
    let mut other = koemawm.open_app_with(300, 200, |_, t| t.set_title("Notas".into()));
    let minimised = koemawm.window(&other);
    koemawm.state.minimize_window(&minimised);
    koemawm.chord(&NEW_WORKSPACE);
    assert_eq!(workspaces(&koemawm, &output), (2, 1));

    // launched again from the bar, as the shell does: a token with no surface of its own
    let launched = token(&mut koemawm, &mut shell, None);
    activate(&mut koemawm, &mut app, launched);

    assert_eq!(
        workspaces(&koemawm, &output),
        (2, 1),
        "the user stays where they are"
    );
    assert!(koemawm.stacking().contains(&window));
    assert_eq!(koemawm.state.focused_window(), Some(window.clone()));
    koemawm.roundtrip(&mut shell);
    let second = Some(shell.area_handle(&wl_output, 1));
    assert_eq!(
        shell.area_of_window("Editor"),
        second,
        "the lists are told the move"
    );
    assert!(shell.toplevel("Editor").is(foreign_toplevel::State::Activated));

    // a minimised one comes back restored
    let launched = token(&mut koemawm, &mut shell, None);
    activate(&mut koemawm, &mut other, launched);
    assert_eq!(workspaces(&koemawm, &output), (2, 1));
    assert!(!koemawm.state.is_minimized(&minimised));
    assert_eq!(koemawm.state.focused_window(), Some(minimised));
    koemawm.roundtrip(&mut shell);
    assert_eq!(shell.area_of_window("Notas"), second);
}

#[test]
fn a_token_the_koema_shell_asked_for_only_focuses_a_window_shown_on_another_monitor() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(300, 200);
    let window = koemawm.window(&app);
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.motion(1500.0, 100.0);
    let _there = koemawm.open_app(300, 200);
    assert_ne!(koemawm.state.focused_window(), Some(window.clone()));

    let mut shell = koemawm.connect_shell();
    let launched = token(&mut koemawm, &mut shell, None);
    activate(&mut koemawm, &mut app, launched);

    assert_eq!(koemawm.state.focused_window(), Some(window.clone()));
    assert_ne!(koemawm.state.output_of(&window), Some(external), "not moved");
}

#[test]
fn a_token_the_koema_shell_asked_for_brings_the_window_to_the_monitor_launched_from() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut app = koemawm.open_app(300, 200);
    let window = koemawm.window(&app);
    let behind = koemawm.open_app(300, 200);
    let left_behind = koemawm.window(&behind);
    koemawm.chord(&NEW_WORKSPACE);
    // the active window on the other monitor, the pointer back on this one's bar
    let external = koemawm.add_monitor("ext", OUTPUT_SIZE);
    koemawm.motion(1500.0, 100.0);
    let _there = koemawm.open_app(300, 200);
    let shown_there = workspaces(&koemawm, &external);
    koemawm.motion(100.0, 100.0);

    let mut shell = koemawm.connect_shell();
    let launched = token(&mut koemawm, &mut shell, None);
    activate(&mut koemawm, &mut app, launched);

    assert_eq!(koemawm.state.output_of(&window), Some(output.clone()));
    assert_eq!(workspaces(&koemawm, &output), (2, 1));
    assert_eq!(workspaces(&koemawm, &external), shown_there);
    assert_eq!(koemawm.state.focused_window(), Some(window));

    // the Área it left keeps the window left in front of it as its active one
    koemawm.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(koemawm.state.focused_window(), Some(left_behind));
}

#[test]
fn a_token_asked_with_a_click_the_app_just_got_brings_another_apps_window() {
    let mut koemawm = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koemawm);
    // as a link clicked in one app opens in another one already open
    let mut clicked = koemawm.open_app(300, 200);
    koemawm.place(&clicked, 100, 100);
    koemawm.click(200.0, 200.0);
    koemawm.roundtrip(&mut clicked.client);
    let (serial, _) = *clicked.client.events.button_presses.last().expect("the click");
    let seat = clicked.seat.clone();

    let link = token(&mut koemawm, &mut clicked.client, Some((serial, &seat)));
    activate(&mut koemawm, &mut other, link);

    assert_eq!(workspaces(&koemawm, &koemawm.output.clone()), (2, 0));
    assert_eq!(koemawm.state.focused_window(), Some(window));
}

#[test]
fn a_token_asked_with_the_pointer_resting_on_the_app_or_a_made_up_serial_brings_nothing() {
    let mut koemawm = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koemawm);
    let mut resting = koemawm.open_app(300, 200);
    koemawm.place(&resting, 100, 100);
    koemawm.motion(200.0, 200.0);
    koemawm.roundtrip(&mut resting.client);
    let enter = resting.client.events.pointer_enter_serial;
    let seat = resting.seat.clone();

    for serial in [enter, enter + 1, enter + 100] {
        let made_up = token(&mut koemawm, &mut resting.client, Some((serial, &seat)));
        activate(&mut koemawm, &mut other, made_up);
    }

    assert_eq!(workspaces(&koemawm, &koemawm.output.clone()), (2, 1));
    assert_ne!(koemawm.state.focused_window(), Some(window));
}

#[test]
fn a_token_asked_with_a_key_the_app_just_got_brings_another_apps_window() {
    let mut koemawm = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koemawm);
    let mut typed = koemawm.open_app(300, 200);
    koemawm.type_key(28); // Enter on a link
    koemawm.roundtrip(&mut typed.client);
    let serial = typed.client.events.key_press_serial;
    assert_ne!(serial, 0, "the key press");
    let seat = typed.seat.clone();

    let link = token(&mut koemawm, &mut typed.client, Some((serial, &seat)));
    activate(&mut koemawm, &mut other, link);

    assert_eq!(workspaces(&koemawm, &koemawm.output.clone()), (2, 0));
    assert_eq!(koemawm.state.focused_window(), Some(window));
}

/// Firefox, at a click on its notification, asks first with a token of its
/// own, made with the last key it got before the user went elsewhere.
#[test]
fn a_token_asked_with_a_key_older_than_a_press_elsewhere_brings_nothing() {
    let mut koemawm = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koemawm);
    let mut typed = koemawm.open_app(300, 200);
    koemawm.place(&typed, 100, 100);
    koemawm.type_key(28);
    koemawm.roundtrip(&mut typed.client);
    let serial = typed.client.events.key_press_serial;
    assert_ne!(serial, 0, "the key press");
    let seat = typed.seat.clone();
    // the user clicks elsewhere meanwhile, as on an Aviso
    koemawm.click(900.0, 600.0);

    let stale = token(&mut koemawm, &mut typed.client, Some((serial, &seat)));
    activate(&mut koemawm, &mut other, stale);

    assert_eq!(workspaces(&koemawm, &koemawm.output.clone()), (2, 1));
    assert_ne!(koemawm.state.focused_window(), Some(window));
}

#[test]
fn a_minimised_window_on_a_hidden_area_comes_back_there_with_its_own_token() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(300, 200);
    let window = koemawm.window(&app);
    koemawm.state.minimize_window(&window);
    koemawm.chord(&NEW_WORKSPACE);
    assert!(koemawm.state.is_minimized(&window));

    let own = token(&mut koemawm, &mut app.client, None);
    activate(&mut koemawm, &mut app, own);

    assert!(!koemawm.state.is_minimized(&window));
    assert_eq!(
        workspaces(&koemawm, &koemawm.output.clone()),
        (2, 1),
        "the user stays where they are"
    );
    assert!(!koemawm.stacking().contains(&window), "its Área is not shown");
}

#[test]
fn a_token_asked_with_a_click_in_the_apps_own_menu_brings_another_apps_window() {
    use wayland_client::protocol::{wl_compositor, wl_shm};
    use wayland_protocols::xdg::shell::client::{xdg_positioner, xdg_wm_base};

    let mut koemawm = Headless::new();
    let (mut other, window) = window_on_a_hidden_area(&mut koemawm);
    let mut app = koemawm.open_app(300, 200);
    koemawm.place(&app, 100, 100);
    koemawm.click(250.0, 250.0);
    koemawm.roundtrip(&mut app.client);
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
    koemawm.roundtrip(&mut app.client);
    xdg_surface.ack_configure(*app.client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&app.client.shm_buffer(&shm, 100, 100)), 0, 0);
    surface.commit();
    koemawm.roundtrip(&mut app.client);

    // "open link" in the menu
    koemawm.click(150.0, 150.0);
    koemawm.roundtrip(&mut app.client);
    let (serial, _) = *app.client.events.button_presses.last().unwrap();
    assert_ne!(serial, opened_with, "the click reached the menu");
    let seat = app.seat.clone();
    let link = token(&mut koemawm, &mut app.client, Some((serial, &seat)));
    activate(&mut koemawm, &mut other, link);

    assert_eq!(workspaces(&koemawm, &koemawm.output.clone()), (2, 0));
    assert_eq!(koemawm.state.focused_window(), Some(window));
}

/// A window a rule sends to a hidden Área de Trabalho stays there, unseen
/// and unfocused, when its app activates it with the token it was launched with, as Qt apps
/// do as they open; a token asked for after it opened brings it as any other.
#[test]
fn a_window_a_rule_sent_to_another_area_is_not_brought_by_the_token_it_was_launched_with() {
    let mut koemawm = Headless::new();
    koemawm.configure(
        "rule-launch-token",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n",
    );
    let output = koemawm.output.clone();
    let (mut shell, _) = koemawm.connect_shell_with_lists();
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.chord(&PREVIOUS_WORKSPACE);
    let mut terminal = koemawm.open_app(300, 200);
    let focused = koemawm.state.focused_window();
    assert_eq!(focused, Some(koemawm.window(&terminal)));

    // launched from the bar
    let launched = token(&mut koemawm, &mut shell, None);
    let mut mail = koemawm.open_app_with(300, 200, |_, t| t.set_app_id("mail".into()));
    activate(&mut koemawm, &mut mail, launched);
    assert_eq!(workspaces(&koemawm, &output), (2, 0), "the user stays");
    assert_eq!(koemawm.stacking().len(), 1, "and so does the window");
    assert_eq!(koemawm.state.focused_window(), focused);

    // launched by a terminal, with the key it just got
    koemawm.type_key(28);
    koemawm.roundtrip(&mut terminal.client);
    let serial = terminal.client.events.key_press_serial;
    let seat = terminal.seat.clone();
    let typed = token(&mut koemawm, &mut terminal.client, Some((serial, &seat)));
    let mut second = koemawm.open_app_with(300, 200, |_, t| t.set_app_id("mail".into()));
    activate(&mut koemawm, &mut second, typed);
    assert_eq!(workspaces(&koemawm, &output), (2, 0));
    assert_eq!(koemawm.stacking().len(), 1);
    assert_eq!(koemawm.state.focused_window(), focused);

    // launched again later from the bar, it comes
    let again = token(&mut koemawm, &mut shell, None);
    activate(&mut koemawm, &mut mail, again);
    assert_eq!(workspaces(&koemawm, &output), (2, 0));
    assert_eq!(koemawm.stacking().len(), 2);
    assert_eq!(koemawm.state.focused_window(), Some(koemawm.window(&mail)));
}
