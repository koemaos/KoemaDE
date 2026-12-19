//! "Koema Comp sem tela": "Manter por cima", by the shortcut and by the tag of Onda's small window.

mod common;

use koema_comp::{render::BackgroundEffects, window::WindowElement};
use smithay::input::keyboard::Keycode;
use wayland_client::protocol::{wl_compositor, wl_surface};
use wayland_protocols::xdg::{
    activation::v1::client::xdg_activation_v1,
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
    toplevel_tag::v1::client::xdg_toplevel_tag_manager_v1::XdgToplevelTagManagerV1,
};

use common::{lock::LockScreen, *};

const KEY_P: Keycode = Keycode::new(25 + 8);

/// A window at x, y that the pointer can click at `(x + 10, y + 10)`.
fn open_at(koema_comp: &mut Headless, x: i32, y: i32) -> App {
    let app = koema_comp.open_app(200, 150);
    koema_comp.place(&app, x, y);
    app
}

fn click_on(koema_comp: &mut Headless, x: i32, y: i32) {
    koema_comp.click(f64::from(x + 10), f64::from(y + 10));
}

fn keep_on_top(koema_comp: &mut Headless) {
    koema_comp.chord(&[KEY_LEFTALT, KEY_P]);
}

fn index(koema_comp: &Headless, window: &WindowElement) -> usize {
    koema_comp.stacking().iter().position(|w| w == window).expect("on screen")
}

fn in_front_of(koema_comp: &Headless, front: &WindowElement, behind: &WindowElement) -> bool {
    index(koema_comp, front) > index(koema_comp, behind)
}

/// A window with an app id and, if `tag` is `Some`, that tag, set before the first commit.
fn open_tagged(koema_comp: &mut Headless, app_id: &str, tag: Option<&str>) -> App {
    let mut manager = None;
    let app = koema_comp.open_app_with(200, 150, |client, toplevel| {
        toplevel.set_app_id(app_id.into());
        if let Some(tag) = tag {
            let tagger: XdgToplevelTagManagerV1 = client.bind(1);
            tagger.set_toplevel_tag(toplevel, tag.into());
            manager = Some(tagger);
        }
    });
    koema_comp.place(&app, 600, 100);
    app
}

#[test]
fn the_shortcut_turns_keeping_on_top_on_and_off_for_the_focused_window() {
    let mut koema_comp = Headless::new();
    let a = open_at(&mut koema_comp, 100, 100);
    let b = open_at(&mut koema_comp, 400, 100);
    let (wa, wb) = (koema_comp.window(&a), koema_comp.window(&b));
    assert!(!wa.is_kept_on_top() && !wb.is_kept_on_top());

    click_on(&mut koema_comp, 100, 100);
    keep_on_top(&mut koema_comp);
    assert!(wa.is_kept_on_top() && !wb.is_kept_on_top(), "only the focused one");
    keep_on_top(&mut koema_comp);
    assert!(!wa.is_kept_on_top(), "turned off with the same shortcut");
}

#[test]
fn a_window_kept_on_top_stays_in_front_when_another_gets_the_focus_or_opens() {
    let mut koema_comp = Headless::new();
    let a = open_at(&mut koema_comp, 100, 100);
    let b = open_at(&mut koema_comp, 400, 100);
    let (wa, wb) = (koema_comp.window(&a), koema_comp.window(&b));
    click_on(&mut koema_comp, 100, 100);
    keep_on_top(&mut koema_comp);

    click_on(&mut koema_comp, 400, 100);
    assert_eq!(koema_comp.state.focused_window(), Some(wb.clone()), "the click gives the focus");
    assert!(in_front_of(&koema_comp, &wa, &wb), "the kept window stays in front of the focused one");

    // (not placed: placing a window raises it)
    let c = koema_comp.open_app(200, 150);
    let wc = koema_comp.window(&c);
    assert_eq!(koema_comp.state.focused_window(), Some(wc.clone()), "a new window has the focus");
    assert!(in_front_of(&koema_comp, &wa, &wc) && in_front_of(&koema_comp, &wa, &wb));

    click_on(&mut koema_comp, 100, 100);
    keep_on_top(&mut koema_comp);
    click_on(&mut koema_comp, 400, 100);
    assert!(in_front_of(&koema_comp, &wb, &wa), "turned off, it is an ordinary window again");
}

#[test]
fn among_windows_kept_on_top_the_usual_order_holds() {
    let mut koema_comp = Headless::new();
    let a = open_at(&mut koema_comp, 100, 100);
    let b = open_at(&mut koema_comp, 400, 100);
    let c = open_at(&mut koema_comp, 700, 100);
    let (wa, wb, wc) = (koema_comp.window(&a), koema_comp.window(&b), koema_comp.window(&c));
    for (x, window) in [(100, &wa), (400, &wb)] {
        click_on(&mut koema_comp, x, 100);
        keep_on_top(&mut koema_comp);
        assert!(window.is_kept_on_top());
    }
    assert!(in_front_of(&koema_comp, &wb, &wa), "the last one kept is the front one");
    click_on(&mut koema_comp, 100, 100);
    assert!(in_front_of(&koema_comp, &wa, &wb), "clicked, a kept window comes in front of the other");
    assert!(in_front_of(&koema_comp, &wb, &wc));
    click_on(&mut koema_comp, 700, 100);
    assert!(in_front_of(&koema_comp, &wa, &wb) && in_front_of(&koema_comp, &wb, &wc), "and stays so");
}

#[test]
fn a_dialog_of_a_window_kept_on_top_comes_in_front_of_it() {
    let mut koema_comp = Headless::new();
    let mut parent = open_at(&mut koema_comp, 100, 100);
    let other = open_at(&mut koema_comp, 400, 100);
    let (wp, wo) = (koema_comp.window(&parent), koema_comp.window(&other));
    click_on(&mut koema_comp, 100, 100);
    keep_on_top(&mut koema_comp);

    let c = &parent.client;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = c.bind(6);
    let surface: wl_surface::WlSurface = compositor.create_surface(&c.qh, ());
    let xdg_surface: xdg_surface::XdgSurface = wm_base.get_xdg_surface(&surface, &c.qh, ());
    let toplevel: xdg_toplevel::XdgToplevel = xdg_surface.get_toplevel(&c.qh, ());
    toplevel.set_parent(Some(&parent.toplevel));
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    xdg_surface.ack_configure(*parent.client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&parent.client.shm_buffer(&parent.shm, 50, 50)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut parent.client);
    let dialog = koema_comp.state.focused_window().expect("the dialog has the focus");
    assert_ne!(dialog, wp);

    click_on(&mut koema_comp, 400, 100);
    assert!(in_front_of(&koema_comp, &wp, &wo), "the parent stays in front");
    assert!(in_front_of(&koema_comp, &dialog, &wp), "and its dialog in front of it");
}

#[test]
fn a_focused_fullscreen_window_is_in_front_of_the_ones_kept_on_top_and_they_come_back_when_it_loses_the_focus() {
    let mut koema_comp = Headless::new();
    let mut video = open_at(&mut koema_comp, 400, 100);
    let mut small = open_at(&mut koema_comp, 100, 100);
    let (wv, ws) = (koema_comp.window(&video), koema_comp.window(&small));
    keep_on_top(&mut koema_comp); // the small one has the focus
    assert!(ws.is_kept_on_top());

    click_on(&mut koema_comp, 400, 100);
    video.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut video]);
    koema_comp.redraw_at_configured_size(&mut video);
    assert!(wv.is_fullscreen());
    assert!(in_front_of(&koema_comp, &wv, &ws), "a video is never covered");
    assert_eq!(koema_comp.state.fullscreen_on(&koema_comp.state.space.outputs().next().unwrap().clone()), Some(wv.clone()));

    // the person goes to the kept window, which the fullscreen one hides: it is in front again
    let mut shell = koema_comp.connect_shell();
    let activation: xdg_activation_v1::XdgActivationV1 = shell.bind(1);
    let token = activation.get_activation_token(&shell.qh, ());
    token.commit();
    koema_comp.roundtrip(&mut shell);
    let token = shell.events.activation_token.take().expect("a token");
    let activation: xdg_activation_v1::XdgActivationV1 = small.client.bind(1);
    activation.activate(token, &small.surface);
    koema_comp.roundtrip(&mut small.client);
    assert!(in_front_of(&koema_comp, &ws, &wv), "the kept window comes back in front of it");
}

#[test]
fn with_the_session_locked_a_kept_window_gets_no_keyboard_and_the_shortcut_does_nothing() {
    let mut koema_comp = Headless::new();
    let mut a = open_at(&mut koema_comp, 100, 100);
    let mut b = open_at(&mut koema_comp, 400, 100);
    click_on(&mut koema_comp, 100, 100);
    keep_on_top(&mut koema_comp);
    let wa = koema_comp.window(&a);

    let mut screen: LockScreen = koema_comp.lock_session();
    koema_comp.sync(&mut [&mut a, &mut b]);
    a.client.events.keys.clear();
    b.client.events.keys.clear();
    let on_lock_screen = |koema_comp: &Headless, screen: &LockScreen| {
        use smithay::wayland::seat::WaylandFocus;
        let surface = koema_comp.server_surface(&screen.client, screen.surface.as_ref().unwrap());
        let focus = koema_comp.state.seat.get_keyboard().unwrap().current_focus();
        focus.and_then(|f| f.wl_surface().map(|s| s.into_owned())) == Some(surface)
    };
    assert!(on_lock_screen(&koema_comp, &screen));

    // a click on either window changes nothing of who has the keyboard

    click_on(&mut koema_comp, 100, 100);
    click_on(&mut koema_comp, 400, 100);
    koema_comp.type_key(30);
    koema_comp.sync(&mut [&mut a, &mut b]);
    assert!(on_lock_screen(&koema_comp, &screen), "the keyboard stays with the lock screen");
    assert!(a.client.events.keys.is_empty() && b.client.events.keys.is_empty(), "no key reached a window");

    // a locked frame, so that the lock is confirmed (it draws the lock screen only), then the unlock
    render(&mut koema_comp, &mut BackgroundEffects::default(), &mut software_renderer());
    koema_comp.roundtrip(&mut screen.client);
    assert!(koema_comp.state.is_locked());
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    assert!(!koema_comp.state.is_locked());
    assert!(wa.is_kept_on_top(), "the shortcut did nothing while locked");
}

#[test]
fn onda_with_the_mini_player_tag_starts_kept_on_top_and_the_person_can_turn_it_off() {
    let mut koema_comp = Headless::new();
    let other = open_at(&mut koema_comp, 100, 100);
    let mini = open_tagged(&mut koema_comp, "org.koema.Onda", Some("mini-player"));
    let (wo, wm) = (koema_comp.window(&other), koema_comp.window(&mini));
    assert!(wm.is_kept_on_top());

    click_on(&mut koema_comp, 100, 100);
    assert!(in_front_of(&koema_comp, &wm, &wo), "in front although the other one has the focus");

    keep_on_top(&mut koema_comp);
    click_on(&mut koema_comp, 600, 100);
    keep_on_top(&mut koema_comp);
    assert!(!wm.is_kept_on_top(), "the shortcut turns it off");
}

#[test]
fn onda_small_window_by_its_own_app_id_starts_kept_on_top_with_no_tag() {
    let mut koema_comp = Headless::new();
    let other = open_at(&mut koema_comp, 100, 100);
    let mini = open_tagged(&mut koema_comp, "org.koema.Onda.MiniPlayer", None);
    let (wo, wm) = (koema_comp.window(&other), koema_comp.window(&mini));
    assert!(wm.is_kept_on_top());
    click_on(&mut koema_comp, 100, 100);
    assert!(in_front_of(&koema_comp, &wm, &wo), "in front although the other one has the focus");
}

#[test]
fn another_tag_or_another_program_with_the_tag_gets_nothing() {
    let mut koema_comp = Headless::new();
    for (app_id, tag) in [
        ("org.koema.Onda", Some("main")),
        ("org.koema.Onda", None),
        ("org.example.Player", Some("mini-player")),
        ("", Some("mini-player")),
        ("org.koema.Onda.MiniPlayerX", None),
        ("org.koema.onda.miniplayer", None),
    ] {
        let app = open_tagged(&mut koema_comp, app_id, tag);
        assert!(!koema_comp.window(&app).is_kept_on_top(), "{app_id} {tag:?}");
    }
}

#[test]
fn the_tag_and_the_app_id_in_either_order_start_it_once() {
    let mut koema_comp = Headless::new();
    // the tag first, the app id after
    let mut app = koema_comp.open_app_with(200, 150, |client, toplevel| {
        let tagger: XdgToplevelTagManagerV1 = client.bind(1);
        tagger.set_toplevel_tag(toplevel, "mini-player".into());
        toplevel.set_app_id("org.koema.Onda".into());
    });
    assert!(koema_comp.window(&app).is_kept_on_top());
    // turned off, a tag set again does not turn it on again
    keep_on_top(&mut koema_comp);
    assert!(!koema_comp.window(&app).is_kept_on_top());
    let tagger: XdgToplevelTagManagerV1 = app.client.bind(1);
    tagger.set_toplevel_tag(&app.toplevel, "mini-player".into());
    koema_comp.sync(&mut [&mut app]);
    assert!(!koema_comp.window(&app).is_kept_on_top());
}
