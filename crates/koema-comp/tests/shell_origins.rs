//! "Koema Comp sem tela": the places that have no window which the Koema Shell tells through
//! `koema_shell_v1` version 5, kept for the animations: the button a Painel opens from, until
//! the Painel goes, and what was clicked to launch an app, by its activation token, for a short
//! time only.

mod common;

use std::time::Duration;

use koema_comp::animation::{Clock, monotonic_now};
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::utils::{Logical, Rectangle};
use wayland_client::{Proxy, backend::WaylandError};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use common::*;

/// On the bar at the bottom of the first monitor, which is 48 high.
const ON_BAR: (i32, i32, i32, i32) = (10, 4, 48, 40);

fn on_screen() -> Rectangle<i32, Logical> {
    Rectangle::new((10, OUTPUT_SIZE.1 - 48 + 4).into(), (48, 40).into())
}

/// The Koema Shell with `koema_shell_v1` at `version` and its bar.
fn shell_with_bar(koema_comp: &mut Headless, version: u32) -> (TestClient, KoemaShellV1, Bar) {
    let (mut c, shell) = koema_comp.connect_shell_at(version);
    let bar = open_bar(koema_comp, &mut c);
    (c, shell, bar)
}

fn launched(koema_comp: &mut Headless, c: &mut TestClient, shell: &KoemaShellV1, bar: &Bar, token: &str) {
    let (x, y, w, h) = ON_BAR;
    shell.set_launch_origin(token.into(), &bar.surface, x, y, w, h);
    koema_comp.roundtrip(c);
}

#[test]
fn a_launch_origin_is_kept_ten_seconds_on_the_tests_clock_and_then_forgotten() {
    let mut koema_comp = Headless::new();
    let start = Duration::from_secs(1000);
    koema_comp.state.clock = Clock::Fixed(start);
    let (mut c, shell, bar) = shell_with_bar(&mut koema_comp, 5);
    launched(&mut koema_comp, &mut c, &shell, &bar, "a token");
    assert_eq!(koema_comp.state.launch_origin("a token"), Some(on_screen()));
    assert_eq!(koema_comp.state.launch_origin("another"), None);

    koema_comp.state.clock = Clock::Fixed(start + Duration::from_millis(9999));
    koema_comp.roundtrip(&mut c);
    assert_eq!(koema_comp.state.launch_origin("a token"), Some(on_screen()));
    // the accessor does not look at the time: None is the token's origin gone from the store
    koema_comp.state.clock = Clock::Fixed(start + Duration::from_secs(10));
    koema_comp.roundtrip(&mut c);
    assert_eq!(
        koema_comp.state.launch_origin("a token"),
        None,
        "never used, forgotten"
    );
}

#[test]
fn a_launch_origin_is_forgotten_once_taken_and_told_again_replaces_it() {
    let mut koema_comp = Headless::new();
    let (mut c, shell, bar) = shell_with_bar(&mut koema_comp, 5);
    launched(&mut koema_comp, &mut c, &shell, &bar, "a token");
    shell.set_launch_origin("a token".into(), &bar.surface, 100, 0, 48, 48);
    koema_comp.roundtrip(&mut c);
    let moved = Rectangle::new((100, OUTPUT_SIZE.1 - 48).into(), (48, 48).into());
    assert_eq!(koema_comp.state.take_launch_origin("a token"), Some(moved));
    assert_eq!(koema_comp.state.take_launch_origin("a token"), None);
    assert_eq!(koema_comp.state.launch_origin("a token"), None);
}

#[test]
fn a_launch_origin_kept_with_the_animations_off_expires_on_the_monotonic_clock() {
    let mut koema_comp = Headless::new();
    assert_eq!(koema_comp.state.clock, Clock::Off);
    let (mut c, shell, bar) = shell_with_bar(&mut koema_comp, 5);
    launched(&mut koema_comp, &mut c, &shell, &bar, "a token");
    assert_eq!(koema_comp.state.launch_origin("a token"), Some(on_screen()));
    koema_comp.state.clock = Clock::Fixed(monotonic_now() + Duration::from_secs(10));
    koema_comp.roundtrip(&mut c);
    assert_eq!(koema_comp.state.launch_origin("a token"), None);
}

#[test]
fn a_launch_origin_on_no_layer_surface_or_empty_leaves_the_token_with_none() {
    let mut koema_comp = Headless::new();
    let (mut c, shell, bar) = shell_with_bar(&mut koema_comp, 5);
    let compositor: wayland_client::protocol::wl_compositor::WlCompositor = c.bind(6);
    let plain = compositor.create_surface(&c.qh, ());
    shell.set_launch_origin("plain".into(), &plain, 0, 0, 48, 48);
    shell.set_launch_origin("empty".into(), &bar.surface, 10, 4, 0, 40);
    koema_comp.roundtrip(&mut c);
    assert_eq!(koema_comp.state.launch_origin("plain"), None);
    assert_eq!(koema_comp.state.launch_origin("empty"), None);
    // as the protocol says: one told before is dropped too
    launched(&mut koema_comp, &mut c, &shell, &bar, "told");
    shell.set_launch_origin("told".into(), &plain, 0, 0, 48, 48);
    koema_comp.roundtrip(&mut c);
    assert_eq!(koema_comp.state.launch_origin("told"), None);
}

#[test]
fn a_panels_origin_lasts_until_its_surface_is_gone() {
    let mut koema_comp = Headless::new();
    let (mut c, shell, bar) = shell_with_bar(&mut koema_comp, 5);
    let panel = open_panel(
        &mut koema_comp,
        &mut c,
        zwlr_layer_shell_v1::Layer::Top,
        zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand,
    );
    let server_surface = |koema_comp: &Headless| {
        let output = koema_comp.state.space.outputs().next().unwrap().clone();
        let map = smithay::desktop::layer_map_for_output(&output);
        let layer = map.layers().find(|l| l.namespace() == "koema-painel");
        layer.map(|l| l.wl_surface().clone())
    };
    let surface = server_surface(&koema_comp).expect("the Painel");
    assert_eq!(koema_comp.state.panel_origin(&surface), None, "none told");

    let (x, y, w, h) = ON_BAR;
    shell.set_panel_origin(&panel.surface, &bar.surface, x, y, w, h);
    koema_comp.roundtrip(&mut c);
    assert_eq!(koema_comp.state.panel_origin(&surface), Some(on_screen()));
    // the clock does not end it
    koema_comp.state.clock = Clock::Fixed(monotonic_now() + Duration::from_secs(60));
    koema_comp.roundtrip(&mut c);
    assert_eq!(koema_comp.state.panel_origin(&surface), Some(on_screen()));

    panel.layer.destroy();
    panel.surface.destroy();
    koema_comp.roundtrip(&mut c);
    assert!(server_surface(&koema_comp).is_none());
    assert_eq!(
        koema_comp.state.panel_origin(&surface),
        None,
        "the Painel is gone"
    );
}

#[test]
fn a_shell_of_version_4_cannot_tell_them_and_still_works() {
    let mut koema_comp = Headless::new();
    let (c, old, bar) = shell_with_bar(&mut koema_comp, 4);
    assert!(
        !c.events.keyboard_layout_lists.is_empty(),
        "told the layouts as before"
    );
    // the client library sends what it is asked to; the compositor's checks the version
    old.set_launch_origin("a token".into(), &bar.surface, 0, 0, 48, 48);
    c.conn.flush().unwrap();
    koema_comp.dispatch();
    let read = c.queue.prepare_read().map(|guard| guard.read());
    // libwayland turns wl_display's invalid_method into EINVAL, not into an object's error
    assert!(
        matches!(&read, Some(Err(WaylandError::Io(e))) if e.kind() == std::io::ErrorKind::InvalidInput),
        "disconnected for an invalid method: {read:?}"
    );
    assert_eq!(koema_comp.state.launch_origin("a token"), None);
}

/// `quit`, of `koema_shell_v1` version 8, does what the shortcut that quits
/// does; a shell bound at an older version has no such request to send.
#[test]
fn the_koema_shell_asks_koema_comp_to_quit() {
    let mut koema_comp = Headless::new();
    let (mut old, older) = koema_comp.connect_shell_at(7);
    assert_eq!(older.version(), 7);
    koema_comp.roundtrip(&mut old);
    assert!(!koema_comp.state.quit_requested);

    let (mut client, shell) = koema_comp.connect_shell_at(12);
    assert_eq!(shell.version(), 12, "Koema Comp offers version 12");
    koema_comp.roundtrip(&mut client);
    assert!(!koema_comp.state.quit_requested, "not before it is asked");
    shell.quit();
    koema_comp.roundtrip(&mut client);
    assert!(koema_comp.state.quit_requested);
}
