//! "Koema Comp sem tela": where and how big a new window opens. A floating one opens centred in the
//! usable area of the monitor the pointer is on, a later one cascades instead of piling on it,
//! and none opens bigger than the usable area, the frame included.

mod common;

use smithay::{
    input::keyboard::Keycode,
    utils::{Logical, Rectangle},
};
use wayland_client::protocol::{wl_compositor, wl_output, wl_shm};
use wayland_protocols::xdg::shell::client::xdg_wm_base;
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1::Anchor};

use koema_comp::workspaces::WindowMode;

use common::*;

const KEY_T: Keycode = Keycode::new(20 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const TOGGLE_TILING: [Keycode; 2] = [KEY_LEFTALT, KEY_T];
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
const NEXT_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT];
/// How far each window of a cascade is from the one before: the title bar's height.
const STEP: i32 = 32;
const FRAME: i32 = 32;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

#[derive(Clone, Copy)]
enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// What the Barra de Tarefas and the Ilha's strip are to Koema Comp: a surface of the Top layer
/// across `edge` of `output` (the monitor Koema Comp picks without one), `thickness` thick, which
/// keeps that much of the monitor for itself.
fn reserve(
    koema_comp: &mut Headless,
    shell: &mut TestClient,
    output: Option<&wl_output::WlOutput>,
    edge: Edge,
    thickness: i32,
) -> Bar {
    let transparent = None::<fn(i32, i32, i32, i32) -> [u8; 4]>;
    reserve_painted(koema_comp, shell, output, edge, thickness, transparent)
}

/// [`reserve`] with the pixel (x, y) of the strip, `width` x `height`, `pixel(x, y, width,
/// height)`, for a picture.
fn reserve_painted(
    koema_comp: &mut Headless,
    shell: &mut TestClient,
    output: Option<&wl_output::WlOutput>,
    edge: Edge,
    thickness: i32,
    pixel: Option<impl Fn(i32, i32, i32, i32) -> [u8; 4]>,
) -> Bar {
    let compositor: wl_compositor::WlCompositor = shell.bind(6);
    let shm: wl_shm::WlShm = shell.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = shell.bind(4);
    let surface = compositor.create_surface(&shell.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        output,
        zwlr_layer_shell_v1::Layer::Top,
        "koema-taskbar".into(),
        &shell.qh,
        (),
    );
    let (anchor, width, height) = match edge {
        Edge::Top => (Anchor::Top | Anchor::Left | Anchor::Right, 0, thickness as u32),
        Edge::Bottom => (Anchor::Bottom | Anchor::Left | Anchor::Right, 0, thickness as u32),
        Edge::Left => (Anchor::Left | Anchor::Top | Anchor::Bottom, thickness as u32, 0),
        Edge::Right => (Anchor::Right | Anchor::Top | Anchor::Bottom, thickness as u32, 0),
    };
    layer.set_anchor(anchor);
    layer.set_size(width, height);
    layer.set_exclusive_zone(thickness);
    surface.commit();
    koema_comp.roundtrip(shell);
    let (serial, width, height) = *shell.events.layer_configures.last().expect("layer configure");
    let (width, height) = (width as i32, height as i32);
    layer.ack_configure(serial);
    let pixel = pixel.map(|pixel| move |x, y| pixel(x, y, width, height));
    surface.attach(Some(&shell.painted_buffer(&shm, width, height, pixel)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(shell);
    Bar { surface, layer }
}

/// The monitor, 1280x720, with a bar of `thickness` across its bottom.
fn with_a_bar(thickness: i32) -> (Headless, TestClient) {
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    reserve(&mut koema_comp, &mut shell, None, Edge::Bottom, thickness);
    (koema_comp, shell)
}

/// Settles `app` at the size its last configure told it, if it was told one.
fn settle(koema_comp: &mut Headless, app: &mut App) {
    let heard = app.client.events.xdg_configures.len();
    koema_comp.roundtrip(&mut app.client);
    if app.client.events.xdg_configures.len() > heard {
        koema_comp.redraw_at_configured_size(app);
    }
}

fn in_tiling(koema_comp: &Headless) -> bool {
    let workspaces = &koema_comp.state.workspaces[&koema_comp.output];
    workspaces.list[workspaces.visible].mode == WindowMode::Tiling
}

fn open_with_app_id(koema_comp: &mut Headless, app_id: &str, width: i32, height: i32) -> App {
    koema_comp.open_app_with(width, height, |_, toplevel| toplevel.set_app_id(app_id.into()))
}

/// A window of `parent`'s app whose parent it is, mapped at width x height, as a dialog.
fn open_child(koema_comp: &mut Headless, parent: &mut App, width: i32, height: i32) {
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
}

/// Where a `width` x `height` window goes to be centred in `area`.
fn centred(area: Rectangle<i32, Logical>, width: i32, height: i32) -> Rectangle<i32, Logical> {
    rect(
        area.loc.x + (area.size.w - width) / 2,
        area.loc.y + (area.size.h - height) / 2,
        width,
        height,
    )
}

#[test]
fn a_new_window_opens_centred_in_the_usable_area() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    assert_eq!(koema_comp.usable_area(), rect(0, 0, 1280, 672));

    let app = koema_comp.open_app(400, 300);

    assert_eq!(koema_comp.geometry(&app), rect(440, 186, 400, 300));
}

/// The frame counts: the window with its title bar is what is centred.
#[test]
fn a_window_with_koema_comps_frame_is_centred_with_the_frame() {
    let (mut koema_comp, _shell) = with_a_bar(48);

    let app = koema_comp.open_decorated_app(400, 300, None);

    assert!(koema_comp.window(&app).has_frame());
    assert_eq!(koema_comp.geometry(&app), rect(440, 170, 400, 300 + FRAME));
}

/// On the monitor the pointer is on, whatever the Barra de Tarefas keeps from it and wherever
/// it is: left, right, above or below, thin or thick, with the Ilha's strip above it.
#[test]
fn it_is_centred_whatever_the_bar_keeps_from_the_monitor_and_wherever_it_is() {
    let cases = [
        (vec![(Edge::Bottom, 48)], rect(0, 0, 1280, 672)),
        (vec![(Edge::Bottom, 96)], rect(0, 0, 1280, 624)),
        (vec![(Edge::Top, 48)], rect(0, 48, 1280, 672)),
        (vec![(Edge::Top, 32)], rect(0, 32, 1280, 688)),
        (vec![(Edge::Left, 64)], rect(64, 0, 1216, 720)),
        (vec![(Edge::Right, 120)], rect(0, 0, 1160, 720)),
        // the Ilha's strip above the bar
        (vec![(Edge::Top, 48), (Edge::Bottom, 48)], rect(0, 48, 1280, 624)),
        (vec![(Edge::Top, 60), (Edge::Left, 56)], rect(56, 60, 1224, 660)),
    ];
    for (reserved, area) in cases {
        let mut koema_comp = Headless::new();
        let mut shell = koema_comp.connect_shell();
        let bars: Vec<_> = reserved
            .iter()
            .map(|(edge, thickness)| reserve(&mut koema_comp, &mut shell, None, *edge, *thickness))
            .collect();
        assert_eq!(koema_comp.usable_area(), area, "the monitor left");

        let app = koema_comp.open_app(500, 300);

        assert_eq!(koema_comp.geometry(&app), centred(area, 500, 300), "in {area:?}");
        drop(bars);
    }
}

#[test]
fn the_next_windows_cascade_and_begin_a_new_round_at_the_centre_when_there_is_no_room() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    let first = centred(koema_comp.usable_area(), 600, 400);
    assert_eq!(first, rect(340, 136, 600, 400));

    let mut apps = Vec::new();
    // each one STEP right and down of the one before, while the whole window stays in the area:
    // the fifth is the last, 4 STEP = 128 px down of the 136 px that are left under the first
    for index in 0..5 {
        apps.push(koema_comp.open_app(600, 400));
        let moved = index * STEP;
        assert_eq!(
            koema_comp.geometry(apps.last().unwrap()),
            rect(first.loc.x + moved, first.loc.y + moved, 600, 400),
            "window {index}"
        );
    }
    // no room for a sixth: the centre again, half a step off it, which would cover the first
    // whole; and the one after that cascades from it
    let half = STEP / 2;
    apps.push(koema_comp.open_app(600, 400));
    assert_eq!(
        koema_comp.geometry(apps.last().unwrap()),
        rect(first.loc.x + half, first.loc.y + half, 600, 400)
    );
    apps.push(koema_comp.open_app(600, 400));
    assert_eq!(
        koema_comp.geometry(apps.last().unwrap()),
        rect(first.loc.x + half + STEP, first.loc.y + half + STEP, 600, 400)
    );
}

/// The criterion of the cascade: a window opened after another never covers it whole. With
/// windows of one size in an area with room for four steps, as in a 1280x800 monitor with a bar
/// and the Ilha's strip, none of the first eleven covers an earlier one, the second round
/// beginning just off the places of the first, the third off those.
#[test]
fn no_window_opened_after_another_covers_it_whole_through_the_rounds_of_the_cascade() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.resize_output(&output, (1280, 800).into());
    let mut shell = koema_comp.connect_shell();
    reserve(&mut koema_comp, &mut shell, None, Edge::Top, 48);
    reserve(&mut koema_comp, &mut shell, None, Edge::Bottom, 48);
    assert_eq!(koema_comp.usable_area(), rect(0, 48, 1280, 704));

    let mut apps = Vec::new();
    let mut opened: Vec<Rectangle<i32, Logical>> = Vec::new();
    for index in 0..11 {
        apps.push(koema_comp.open_app(760, 502));
        let now = koema_comp.geometry(apps.last().unwrap());
        // the whole window is in the area
        assert!(
            koema_comp.usable_area().contains_rect(now),
            "window {index}: {now:?}"
        );
        for (before, earlier) in opened.iter().enumerate() {
            assert!(
                !now.contains_rect(*earlier),
                "window {index} covers window {before}: {opened:?}"
            );
        }
        opened.push(now);
    }
    // the first round, then the second and the third, each off the one before
    let from_centre: Vec<_> = opened.iter().map(|at| at.loc.x - opened[0].loc.x).collect();
    assert_eq!(from_centre, [0, 32, 64, 96, 16, 48, 80, 8, 40, 72, 24]);
}

/// A window of another size, if it would cover where the one in front begins, is a step down
/// and right of that one's corner, as one the same size is; one well smaller is centred on it.
#[test]
fn a_window_of_another_size_does_not_hide_the_one_in_front_either() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    let first = koema_comp.open_app(600, 400);
    assert_eq!(koema_comp.geometry(&first), rect(340, 136, 600, 400));

    // 10 px smaller each way: its border would show only 5 px of the first
    let second = koema_comp.open_app(590, 390);
    assert_eq!(koema_comp.geometry(&second), rect(372, 168, 590, 390));

    // a small one, as a window of a tool is: centred, on top of what is there
    let small = koema_comp.open_app(200, 100);
    assert_eq!(koema_comp.geometry(&small), rect(540, 286, 200, 100));
}

/// One bigger than the one in front, which at the centre would cover it whole, goes a step from
/// its corner, so that its left and its top show; and from there on, the cascade goes on from
/// the new one, whatever the sizes; back to the centre when that does not fit.
#[test]
fn a_window_bigger_than_the_one_in_front_does_not_cover_it_whole() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    let small = koema_comp.open_app(400, 300);
    assert_eq!(koema_comp.geometry(&small), rect(440, 186, 400, 300));

    let big = koema_comp.open_app(600, 400);
    let (small_at, big_at) = (koema_comp.geometry(&small), koema_comp.geometry(&big));
    assert_eq!(big_at, rect(472, 218, 600, 400));
    assert!(!big_at.contains_rect(small_at), "{big_at:?} covers {small_at:?}");

    // the cascade goes on from the big one, whose corner it is on
    let third = koema_comp.open_app(500, 300);
    assert_eq!(koema_comp.geometry(&third), rect(504, 250, 500, 300));
    // one that would not fit there is back in the middle
    let wide = koema_comp.open_app(900, 500);
    assert_eq!(koema_comp.geometry(&wide), rect(190, 86, 900, 500));
}

/// The one in front is the one the cascade goes on from, not the first or the last opened.
#[test]
fn the_cascade_goes_on_from_the_window_in_front_and_not_from_one_that_was_moved_away() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    let first = koema_comp.open_app(600, 400);
    koema_comp.place(&first, 20, 30);

    // the first is no longer where a new window would go: the centre is free
    let second = koema_comp.open_app(600, 400);
    assert_eq!(koema_comp.geometry(&second), rect(340, 136, 600, 400));
    // and the second is the one in front now
    let third = koema_comp.open_app(600, 400);
    assert_eq!(koema_comp.geometry(&third), rect(372, 168, 600, 400));
}

/// One closed gives its place back: with none left the next one is in the centre again.
#[test]
fn with_every_window_closed_the_next_opens_in_the_centre_again() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    let first = koema_comp.open_app(600, 400);
    let second = koema_comp.open_app(600, 400);
    assert_eq!(koema_comp.geometry(&second), rect(372, 168, 600, 400));

    for app in [first, second] {
        app.toplevel.destroy();
        let mut client = app.client;
        koema_comp.roundtrip(&mut client);
    }
    let third = koema_comp.open_app(600, 400);

    assert_eq!(koema_comp.geometry(&third), rect(340, 136, 600, 400));
}

/// What the app asks for beyond the usable area is cut to it, in the width and in the height:
/// the area is 1280x672 with the bar.
#[test]
fn a_window_asking_for_more_than_the_area_is_cut_to_the_area() {
    let (mut koema_comp, _shell) = with_a_bar(48);

    let mut both = koema_comp.open_app(1500, 900);
    assert_eq!(both.client.events.toplevel_sizes.last(), Some(&(1280, 672)));
    koema_comp.redraw_at_configured_size(&mut both);
    assert_eq!(koema_comp.geometry(&both), rect(0, 0, 1280, 672));

    // only too tall: it keeps its width, centred across, and fills the height
    let mut tall = koema_comp.open_app(1000, 900);
    assert_eq!(tall.client.events.toplevel_sizes.last(), Some(&(1000, 672)));
    koema_comp.redraw_at_configured_size(&mut tall);
    assert_eq!(koema_comp.geometry(&tall), rect(140, 0, 1000, 672));

    // only too wide
    let mut wide = koema_comp.open_app(1400, 300);
    assert_eq!(wide.client.events.toplevel_sizes.last(), Some(&(1280, 300)));
    koema_comp.redraw_at_configured_size(&mut wide);
    assert_eq!(koema_comp.geometry(&wide), rect(0, 186, 1280, 300));
}

/// The title bar counts in the height the window has: its content is cut by that much more.
#[test]
fn a_window_with_koema_comps_frame_is_cut_with_its_frame_counted() {
    let (mut koema_comp, _shell) = with_a_bar(48);

    let mut app = koema_comp.open_decorated_app(1500, 900, None);

    assert_eq!(
        app.client.events.toplevel_sizes.last(),
        Some(&(1280, 672 - FRAME))
    );
    koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(koema_comp.geometry(&app), rect(0, 0, 1280, 672));
}

/// What already fits is not asked anything: no configure besides the first.
#[test]
fn a_window_that_fits_is_asked_nothing() {
    let (mut koema_comp, _shell) = with_a_bar(48);

    let app = koema_comp.open_app(1280, 672);

    assert_eq!(app.client.events.xdg_configures.len(), 1);
    assert_eq!(koema_comp.geometry(&app), rect(0, 0, 1280, 672));
}

/// An app that cannot be made smaller is not: it keeps its size, with its top left corner in
/// the area.
#[test]
fn a_window_that_cannot_shrink_keeps_its_size_and_its_top_left_corner_in_the_area() {
    let (mut koema_comp, _shell) = with_a_bar(48);

    let mut app = koema_comp.open_app_with(1500, 900, |_, toplevel| toplevel.set_min_size(1500, 900));
    settle(&mut koema_comp, &mut app);

    assert_eq!(koema_comp.geometry(&app), rect(0, 0, 1500, 900));
}

/// It is told the most it can have as it opens, so an app that sizes itself by that does not
/// draw big first: the area, less the title bar when Koema Comp draws one.
#[test]
fn the_app_is_told_the_most_it_may_have_before_it_draws() {
    let (mut koema_comp, _shell) = with_a_bar(48);

    let plain = koema_comp.open_app(400, 300);
    assert_eq!(plain.client.events.toplevel_bounds, Some((1280, 672)));
    let framed = koema_comp.open_decorated_app(400, 300, None);
    assert_eq!(framed.client.events.toplevel_bounds, Some((1280, 672 - FRAME)));
}

/// With two monitors, each with its own bar: on the one the pointer is on, in the area of that
/// one, and a window wider than the first does not end up on the second.
#[test]
fn with_two_monitors_it_opens_on_the_one_the_pointer_is_on_in_its_own_area() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output((1920, 1080));
    let mut shell = koema_comp.connect_shell();
    let wl_first = shell.bind_output(0);
    let wl_second = shell.bind_output(1);
    let _bottom = reserve(&mut koema_comp, &mut shell, Some(&wl_first), Edge::Bottom, 48);
    let _top = reserve(&mut koema_comp, &mut shell, Some(&wl_second), Edge::Top, 60);
    let first_area = koema_comp.usable_area();
    let second_area = koema_comp.state.usable_area(&second);
    assert_eq!(first_area, rect(0, 0, 1280, 672));
    assert_eq!(second_area, rect(1280, 60, 1920, 1020));

    koema_comp.motion(1500.0, 500.0);
    let there = koema_comp.open_app(400, 300);
    assert_eq!(koema_comp.geometry(&there), centred(second_area, 400, 300));
    // bigger than the area of that monitor: cut to it
    let mut big = koema_comp.open_app(2500, 1500);
    assert_eq!(big.client.events.toplevel_sizes.last(), Some(&(1920, 1020)));
    koema_comp.redraw_at_configured_size(&mut big);
    assert_eq!(koema_comp.geometry(&big), second_area);

    koema_comp.motion(100.0, 100.0);
    let here = koema_comp.open_app(400, 300);
    assert_eq!(koema_comp.geometry(&here), centred(first_area, 400, 300));
    // wider than this monitor, which ends where the other begins: it does not go over
    let mut wide = koema_comp.open_app(1500, 300);
    assert_eq!(wide.client.events.toplevel_sizes.last(), Some(&(1280, 300)));
    koema_comp.redraw_at_configured_size(&mut wide);
    assert_eq!(koema_comp.geometry(&wide), rect(0, 186, 1280, 300));
}

/// Sizes and places are logical: at scale 2 the 1280x720 monitor is 640x360 for its windows.
#[test]
fn at_a_scale_other_than_one_the_area_is_the_logical_one() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 2.0);
    let mut shell = koema_comp.connect_shell();
    let _bar = reserve(&mut koema_comp, &mut shell, None, Edge::Bottom, 24);
    let area = koema_comp.usable_area();
    assert_eq!(area, rect(0, 0, 640, 336));

    let small = koema_comp.open_app(400, 200);
    assert_eq!(koema_comp.geometry(&small), centred(area, 400, 200));
    let mut big = koema_comp.open_app(1000, 500);
    assert_eq!(big.client.events.toplevel_sizes.last(), Some(&(640, 336)));
    koema_comp.redraw_at_configured_size(&mut big);
    assert_eq!(koema_comp.geometry(&big), area);
}

/// A window the Koema Shell launched, from the Menu Iniciar or the Barra de Tarefas, opens as any
/// other, on the monitor the pointer is on, though its app asks to be activated with the shell's
/// token between mapping and drawing, as GTK and Qt apps do.
#[test]
fn a_window_launched_by_the_koema_shell_opens_in_the_middle_of_the_pointers_monitor() {
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output((1920, 1080));
    let mut shell = koema_comp.connect_shell();
    let (wl_first, wl_second) = (shell.bind_output(0), shell.bind_output(1));
    let _first_bar = reserve(&mut koema_comp, &mut shell, Some(&wl_first), Edge::Bottom, 48);
    let _second_bar = reserve(&mut koema_comp, &mut shell, Some(&wl_second), Edge::Bottom, 64);
    let area = koema_comp.state.usable_area(&second);
    assert_eq!(area, rect(1280, 0, 1920, 1016));
    // the pointer on the second monitor's bar, as at a click on an icon of it
    koema_comp.motion(1500.0, 1060.0);
    let activation: xdg_activation_v1::XdgActivationV1 = shell.bind(1);
    activation.get_activation_token(&shell.qh, ()).commit();
    koema_comp.roundtrip(&mut shell);
    let token = shell.events.activation_token.take().expect("a token");

    let mut client = koema_comp.connect();
    let compositor: wl_compositor::WlCompositor = client.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = client.bind(6);
    let shm: wl_shm::WlShm = client.bind(1);
    let activation: xdg_activation_v1::XdgActivationV1 = client.bind(1);
    let surface = compositor.create_surface(&client.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &client.qh, ());
    let _toplevel = xdg_surface.get_toplevel(&client.qh, ());
    surface.commit();
    koema_comp.roundtrip(&mut client);
    activation.activate(token, &surface);
    koema_comp.roundtrip(&mut client);
    xdg_surface.ack_configure(*client.events.xdg_configures.last().unwrap());
    surface.attach(Some(&client.shm_buffer(&shm, 400, 300)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut client);

    let server = koema_comp.server_surface(&client, &surface);
    assert_eq!(
        window_geometry(&koema_comp, &server),
        Some(centred(area, 400, 300))
    );
}

/// One that asks to be maximised, or in tela cheia, as it opens is not centred or cut: it fills
/// what that gives it.
#[test]
fn a_window_opened_maximised_or_fullscreen_stays_so() {
    let (mut koema_comp, _shell) = with_a_bar(48);

    let mut client = koema_comp.connect();
    let surface = open_maximized_window(&mut koema_comp, &mut client);
    let server = koema_comp.server_surface(&client, &surface);
    assert_eq!(window_geometry(&koema_comp, &server), Some(rect(0, 0, 1280, 672)));

    let mut client = koema_comp.connect();
    let compositor: wl_compositor::WlCompositor = client.bind(6);
    let wm_base: xdg_wm_base::XdgWmBase = client.bind(6);
    let shm: wl_shm::WlShm = client.bind(1);
    let surface = compositor.create_surface(&client.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &client.qh, ());
    let toplevel = xdg_surface.get_toplevel(&client.qh, ());
    toplevel.set_fullscreen(None);
    surface.commit();
    koema_comp.roundtrip(&mut client);
    xdg_surface.ack_configure(*client.events.xdg_configures.last().unwrap());
    let (width, height) = *client.events.toplevel_sizes.last().unwrap();
    surface.attach(Some(&client.shm_buffer(&shm, width, height)), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut client);
    let server = koema_comp.server_surface(&client, &surface);
    assert_eq!(window_geometry(&koema_comp, &server), Some(rect(0, 0, 1280, 720)));
}

/// A window of a rule that sends it to another Área de Trabalho opens there, not on this one,
/// and when that one shows it is where the new windows go.
#[test]
fn a_rule_that_names_an_area_still_sends_the_window_there_and_it_is_centred_when_shown() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    koema_comp.configure(
        "opening-rule-workspace",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n",
    );
    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    let plain = koema_comp.open_app(400, 300);

    let mail = open_with_app_id(&mut koema_comp, "mail", 400, 300);
    assert_eq!(
        koema_comp.stacking(),
        [koema_comp.window(&plain)],
        "not on this Área"
    );
    koema_comp.chord(&NEXT_WORKSPACE);

    assert_eq!(koema_comp.stacking(), [koema_comp.window(&mail)]);
    assert_eq!(koema_comp.geometry(&mail), rect(440, 186, 400, 300));
}

/// In an Área de Trabalho in Tiling a rule that floats a window keeps it out of the layout, and
/// the window is centred and cut as any other; one the layout takes goes to its piece.
#[test]
fn in_tiling_a_rule_still_floats_a_window_and_the_layout_still_takes_the_others() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    koema_comp.configure(
        "opening-rule-float",
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n\n\
         [[tiling.rules]]\napp_id = \"calc\"\naction = \"float\"\n",
    );
    let area = koema_comp.usable_area();
    let mut tiled = koema_comp.open_app(300, 200);
    koema_comp.chord(&TOGGLE_TILING);
    settle(&mut koema_comp, &mut tiled);
    assert!(in_tiling(&koema_comp));
    assert!(koema_comp.window(&tiled).is_tiled());
    assert_eq!(
        koema_comp.geometry(&tiled),
        area,
        "the layout's piece, the whole area"
    );

    let mut calc = open_with_app_id(&mut koema_comp, "calc", 300, 200);
    settle(&mut koema_comp, &mut calc);
    assert!(!koema_comp.window(&calc).is_tiled());
    assert_eq!(koema_comp.geometry(&calc), centred(area, 300, 200));
    assert_eq!(koema_comp.geometry(&tiled), area, "the layout is not touched");

    let other = koema_comp.open_app(640, 672);
    settle(&mut koema_comp, &mut tiled);
    assert!(koema_comp.window(&other).is_tiled());
    assert_eq!(koema_comp.geometry(&other).size.w, area.size.w / 2);
}

/// In an Área de Trabalho in Tiling a window the layout takes is in its piece, not centred or
/// cut by this.
#[test]
fn a_window_in_a_layout_is_in_its_piece() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    koema_comp.configure(
        "opening-tiling",
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n",
    );
    let area = koema_comp.usable_area();
    let mut first = koema_comp.open_app(300, 200);
    koema_comp.chord(&TOGGLE_TILING);
    settle(&mut koema_comp, &mut first);
    assert!(in_tiling(&koema_comp));

    // it draws the size its piece is, as an app does that is told it
    let second = koema_comp.open_app(640, 672);
    settle(&mut koema_comp, &mut first);

    let (a, b) = (koema_comp.geometry(&first), koema_comp.geometry(&second));
    assert!(koema_comp.window(&first).is_tiled() && koema_comp.window(&second).is_tiled());
    assert_eq!((a.size.h, b.size.h), (area.size.h, area.size.h));
    assert_eq!(a.size.w + b.size.w, area.size.w);
    assert_eq!((a.loc.y, b.loc.y), (area.loc.y, area.loc.y));
}

/// A dialog, and any window with a parent, is centred over its parent in an Área de Trabalho in
/// Tiling, as before; in a Floating one too, and a window with a parent is not a step of the
/// cascade.
#[test]
fn a_window_with_a_parent_is_centred_over_it_in_tiling_and_in_floating() {
    for tiling in [false, true] {
        let (mut koema_comp, _shell) = with_a_bar(48);
        koema_comp.configure(
            "opening-parent",
            "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n",
        );
        let mut parent = koema_comp.open_app(600, 400);
        if tiling {
            koema_comp.chord(&TOGGLE_TILING);
            assert!(in_tiling(&koema_comp));
        }
        settle(&mut koema_comp, &mut parent);
        let parent_at = koema_comp.geometry(&parent);

        open_child(&mut koema_comp, &mut parent, 200, 100);

        let child = koema_comp.state.focused_window().unwrap();
        assert_eq!(
            koema_comp.state.space.element_geometry(&child),
            Some(centred(parent_at, 200, 100)),
            "tiling: {tiling}"
        );
    }
}

/// Where a window opens is where it opened only: minimised and restored it is where it was
/// left, wherever the user had moved it to, and so it is when it comes back from another Área
/// de Trabalho.
#[test]
fn a_window_restored_or_brought_from_another_area_is_where_it_was() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    // the second of a cascade, where it opened: minimised and restored, it is not put in the
    // cascade again, which now has another window in front
    let first = koema_comp.open_app(400, 300);
    let second = koema_comp.open_app(400, 300);
    let opened = rect(472, 218, 400, 300);
    assert_eq!(koema_comp.geometry(&second), opened);
    let window = koema_comp.window(&second);
    koema_comp.state.minimize_window(&window);
    koema_comp.state.unminimize_window(&window);
    assert_eq!(koema_comp.geometry(&second), opened, "restored where it opened");
    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    koema_comp.chord(&NEXT_WORKSPACE);
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(
        koema_comp.geometry(&second),
        opened,
        "from another Área, where it opened"
    );
    assert_eq!(koema_comp.geometry(&first), rect(440, 186, 400, 300));

    // one the user moved
    let app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 70, 90);
    let window = koema_comp.window(&app);

    koema_comp.state.minimize_window(&window);
    koema_comp.state.unminimize_window(&window);
    assert_eq!(koema_comp.geometry(&app), rect(70, 90, 400, 300), "restored");

    koema_comp.chord(&NEW_WORKSPACE);
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    koema_comp.chord(&NEXT_WORKSPACE);
    koema_comp.chord(&PREVIOUS_WORKSPACE);
    assert_eq!(
        koema_comp.geometry(&app),
        rect(70, 90, 400, 300),
        "from another Área"
    );
}

/// Tiling turned on in an Área de Trabalho whose windows opened in a cascade takes all of them
/// into the layout, and turned off again gives each back the place and the size it opened with.
#[test]
fn tiling_turned_on_takes_the_windows_a_cascade_opened_and_gives_them_back() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    koema_comp.configure(
        "opening-tiling-on",
        "[tiling]\ngap = 0\nmargin = 0\nborder_width = 0\n",
    );
    let area = koema_comp.usable_area();
    let mut apps: Vec<App> = (0..3).map(|_| koema_comp.open_app(400, 300)).collect();
    let opened: Vec<_> = apps.iter().map(|app| koema_comp.geometry(app)).collect();
    assert_eq!(opened[2], rect(504, 250, 400, 300), "the third of a cascade");

    koema_comp.chord(&TOGGLE_TILING);
    for app in &mut apps {
        settle(&mut koema_comp, app);
    }
    assert!(in_tiling(&koema_comp));
    assert!(apps.iter().all(|app| koema_comp.window(app).is_tiled()));
    let pieces: Vec<_> = apps.iter().map(|app| koema_comp.geometry(app)).collect();
    let covered: i32 = pieces.iter().map(|piece| piece.size.w * piece.size.h).sum();
    assert_eq!(covered, area.size.w * area.size.h, "{pieces:?} fill the area");
    assert!(pieces.iter().all(|piece| area.contains_rect(*piece)));

    koema_comp.chord(&TOGGLE_TILING);
    for app in &mut apps {
        settle(&mut koema_comp, app);
    }
    let back: Vec<_> = apps.iter().map(|app| koema_comp.geometry(app)).collect();
    assert_eq!(back, opened);
}

/// What the user drags is not put back: a window moved and given a new size stays there.
#[test]
fn a_window_that_draws_another_size_later_is_not_centred_again() {
    let (mut koema_comp, _shell) = with_a_bar(48);
    let mut app = koema_comp.open_app(400, 300);
    assert_eq!(koema_comp.geometry(&app), rect(440, 186, 400, 300));

    // its own choice of size, as a terminal does when its font changes: no configure to answer
    let buffer = app.client.shm_buffer(&app.shm, 500, 350);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);

    assert_eq!(koema_comp.geometry(&app), rect(440, 186, 500, 350));
}

// Pictures, for a person to look at: `KOEMA_PICTURES=<folder> cargo test -p koema-comp --test
// window_opening -- --ignored`. Nothing is compared.

const TITLES: [&str; 8] = [
    "Terminal",
    "Navegador",
    "Arquivos",
    "Editor",
    "Mensagens",
    "Planilha",
    "Calculadora",
    "Notas",
];
/// The windows' colours, B, G, R.
const COLOURS: [[u8; 3]; 8] = [
    [96, 84, 70],
    [120, 100, 60],
    [80, 110, 90],
    [100, 80, 120],
    [70, 100, 130],
    [110, 110, 70],
    [90, 70, 100],
    [60, 90, 110],
];

fn folder() -> std::path::PathBuf {
    let Some(folder) = std::env::var_os("KOEMA_PICTURES") else {
        panic!("KOEMA_PICTURES=<folder> says where the pictures go");
    };
    std::fs::create_dir_all(&folder).unwrap();
    folder.into()
}

/// What draws the pictures: Mesa's software renderer.
struct Camera {
    renderer: smithay::backend::renderer::gles::GlesRenderer,
}

impl Camera {
    fn new() -> Self {
        Self {
            renderer: software_renderer(),
        }
    }

    /// `output`, as Koema Comp draws it, saved as `<name>.png`.
    fn take(&mut self, koema_comp: &mut Headless, output: &smithay::output::Output, name: &str) {
        let mut effects = koema_comp::render::BackgroundEffects::default();
        let (size, rgba) = render_output(koema_comp, output, &mut effects, &mut self.renderer);
        let path = folder().join(format!("{name}.png"));
        common::reference::write_png(&path, (size.0 as u32, size.1 as u32), &rgba);
    }
}

/// The Barra de Tarefas: a dark strip with five squares for the icons in the middle of it.
fn bar_look(x: i32, y: i32, width: i32, height: i32) -> [u8; 4] {
    let (along, across, length) = if width > height {
        (x, y, width)
    } else {
        (y, x, height)
    };
    let thickness = width.min(height);
    let icon = (0..5).any(|n| {
        let from = length / 2 - 110 + n * 44;
        (from..from + 32).contains(&along) && (thickness / 2 - 16..thickness / 2 + 16).contains(&across)
    });
    if icon {
        [150, 130, 110, 255]
    } else {
        [52, 38, 30, 255]
    }
}

/// The Ilha: nothing but a pill in the middle of its strip.
fn island_look(x: i32, y: i32, width: i32, height: i32) -> [u8; 4] {
    let (along, across, length) = if width > height {
        (x, y, width)
    } else {
        (y, x, height)
    };
    let thickness = width.min(height);
    let pill = (length / 2 - 150..length / 2 + 150).contains(&along)
        && (thickness / 2 - 16..thickness / 2 + 16).contains(&across);
    if pill { [60, 46, 38, 240] } else { [0, 0, 0, 0] }
}

/// The monitor `output`, with the Ilha's strip across its top and the Barra de Tarefas across
/// the edge `bar` is on; `output` is the index of the monitor in the order they were added.
fn reserve_the_bars(koema_comp: &mut Headless, shell: &mut TestClient, index: usize, bar: Edge, size: i32) {
    let output = shell.bind_output(index);
    let island = Some(island_look as fn(i32, i32, i32, i32) -> [u8; 4]);
    drop(reserve_painted(
        koema_comp,
        shell,
        Some(&output),
        Edge::Top,
        48,
        island,
    ));
    let bar_look = Some(bar_look as fn(i32, i32, i32, i32) -> [u8; 4]);
    drop(reserve_painted(
        koema_comp,
        shell,
        Some(&output),
        bar,
        size,
        bar_look,
    ));
}

/// A window of Koema Comp's frame, titled and `wish` big in its own colour, as an app that draws it
/// itself at once, or at what it is told when it is told one.
fn open_window(koema_comp: &mut Headless, index: usize, wish: (i32, i32)) -> App {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
    let mut app = koema_comp.open_app_with(wish.0, wish.1, |client, toplevel| {
        let manager: ZxdgDecorationManagerV1 = client.bind(1);
        manager.get_toplevel_decoration(toplevel, &client.qh, ());
        toplevel.set_title(TITLES[index % 8].into());
        toplevel.set_app_id("janela".into());
    });
    let asked = *app.client.events.toplevel_sizes.last().unwrap();
    let size = if asked.0 > 0 && asked != wish {
        let serial = *app.client.events.xdg_configures.last().unwrap();
        app.xdg_surface.ack_configure(serial);
        asked
    } else {
        wish
    };
    let [b, g, r] = COLOURS[index % 8];
    let look = move |x: i32, y: i32| {
        let edge = x < 2 || y < 2 || x >= size.0 - 2 || y >= size.1 - 2;
        let line = y % 28 == 14 && (24..size.0 / 2 + (y * 7) % 200).contains(&x);
        match (edge, line) {
            (true, _) => [b / 2, g / 2, r / 2, 255],
            (_, true) => [
                b.saturating_add(70),
                g.saturating_add(70),
                r.saturating_add(70),
                255,
            ],
            _ => [b, g, r, 255],
        }
    };
    let buffer = app.client.painted_buffer(&app.shm, size.0, size.1, Some(look));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

/// One, two, three and eight windows opened one after the other, on a 1280x800 and a 1920x1080
/// monitor, each with the Ilha's strip above and the Barra de Tarefas below.
#[test]
#[ignore]
fn pictures_of_windows_opening_in_a_row() {
    let mut camera = Camera::new();
    for (monitor, window) in [((1280, 800), (760, 470)), ((1920, 1080), (1000, 640))] {
        let mut koema_comp = Headless::new();
        let output = koema_comp.output.clone();
        koema_comp.state.resize_output(&output, monitor.into());
        let mut shell = koema_comp.connect_shell();
        reserve_the_bars(&mut koema_comp, &mut shell, 0, Edge::Bottom, 48);
        let mut apps = Vec::new();
        for count in 1..=8 {
            apps.push(open_window(&mut koema_comp, count - 1, window));
            if [1, 2, 3, 8].contains(&count) {
                camera.take(
                    &mut koema_comp,
                    &output,
                    &format!("{}x{}-{count}-janelas", monitor.0, monitor.1),
                );
            }
        }
    }
}

/// An app that asks for more than there is room for, and then another one.
#[test]
#[ignore]
fn pictures_of_a_window_that_asks_for_more_than_fits() {
    let mut camera = Camera::new();
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.resize_output(&output, (1280, 800).into());
    let mut shell = koema_comp.connect_shell();
    reserve_the_bars(&mut koema_comp, &mut shell, 0, Edge::Bottom, 48);
    let big = open_window(&mut koema_comp, 0, (1500, 1000));
    camera.take(&mut koema_comp, &output, "maior-que-a-area-1");
    let tall = open_window(&mut koema_comp, 1, (900, 1000));
    camera.take(&mut koema_comp, &output, "maior-que-a-area-2-alta");
    let small = open_window(&mut koema_comp, 2, (500, 320));
    camera.take(&mut koema_comp, &output, "maior-que-a-area-3-pequena");
    drop((big, tall, small));
}

/// The Painel de Configurações' size on each monitor, as a stand-in painted like it: the
/// sidebar and the page, with its own title bar, in the middle of the usable area. The real
/// Painel's pictures are in `crates/koema-painel/tests/with_koema_comp.rs`, with no bars.
#[test]
#[ignore]
fn pictures_of_the_painels_size_on_each_monitor() {
    let mut camera = Camera::new();
    for (monitor, window) in [
        ((1280, 800), (1094, 633)),
        ((1366, 768), (1171, 604)),
        ((1920, 1080), (1280, 885)),
        ((2560, 1440), (1280, 960)),
    ] {
        let mut koema_comp = Headless::new();
        let output = koema_comp.output.clone();
        koema_comp.state.resize_output(&output, monitor.into());
        let mut shell = koema_comp.connect_shell();
        reserve_the_bars(&mut koema_comp, &mut shell, 0, Edge::Bottom, 48);
        let look = |x: i32, y: i32| {
            let [b, g, r] = if y < 40 {
                [60, 48, 40]
            } else if x < 264 {
                [46, 36, 30]
            } else if (332..1052).contains(&x) && (y % 150) > 40 && (y % 150) < 140 {
                [70, 56, 48]
            } else {
                [56, 44, 36]
            };
            [b, g, r, 255]
        };
        let mut app = koema_comp.open_app(window.0, window.1);
        let buffer = app
            .client
            .painted_buffer(&app.shm, window.0, window.1, Some(look));
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.commit();
        koema_comp.roundtrip(&mut app.client);
        camera.take(
            &mut koema_comp,
            &output,
            &format!("painel-com-barras-{}x{}", monitor.0, monitor.1),
        );
    }
}

/// The Barra de Tarefas at the top, the left and the right, with three windows.
#[test]
#[ignore]
fn pictures_of_windows_with_the_bar_at_each_edge() {
    let mut camera = Camera::new();
    for (name, edge, thickness) in [
        ("barra-no-topo", Edge::Top, 48),
        ("barra-a-esquerda", Edge::Left, 72),
        ("barra-a-direita", Edge::Right, 72),
        ("barra-grossa-embaixo", Edge::Bottom, 96),
    ] {
        let mut koema_comp = Headless::new();
        let output = koema_comp.output.clone();
        koema_comp.state.resize_output(&output, (1280, 800).into());
        let mut shell = koema_comp.connect_shell();
        reserve_the_bars(&mut koema_comp, &mut shell, 0, edge, thickness);
        let apps: Vec<_> = (0..3)
            .map(|n| open_window(&mut koema_comp, n, (720, 440)))
            .collect();
        camera.take(&mut koema_comp, &output, name);
        drop(apps);
    }
}

/// Two monitors with another area each: windows open on the one the pointer is on.
#[test]
#[ignore]
fn pictures_of_windows_on_two_monitors() {
    let mut camera = Camera::new();
    let mut koema_comp = Headless::new();
    let left = koema_comp.output.clone();
    koema_comp.state.resize_output(&left, (1280, 800).into());
    let right = koema_comp.add_output((1920, 1080));
    let mut shell = koema_comp.connect_shell();
    reserve_the_bars(&mut koema_comp, &mut shell, 0, Edge::Bottom, 48);
    reserve_the_bars(&mut koema_comp, &mut shell, 1, Edge::Left, 64);
    let mut apps = Vec::new();
    koema_comp.motion(100.0, 300.0);
    for n in 0..2 {
        apps.push(open_window(&mut koema_comp, n, (700, 420)));
    }
    koema_comp.motion(1500.0, 500.0);
    for n in 2..5 {
        apps.push(open_window(&mut koema_comp, n, (900, 560)));
    }
    camera.take(&mut koema_comp, &left, "dois-monitores-esquerdo");
    camera.take(&mut koema_comp, &right, "dois-monitores-direito");
    // one that asks for more than the left monitor has: it stays on that monitor
    koema_comp.motion(100.0, 300.0);
    apps.push(open_window(&mut koema_comp, 5, (1500, 1000)));
    camera.take(&mut koema_comp, &left, "dois-monitores-esquerdo-com-a-grande");
}

/// A 1920x1080 monitor at scale 2: 960x540 for the windows.
#[test]
#[ignore]
fn pictures_of_windows_at_scale_2() {
    let mut camera = Camera::new();
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.resize_output(&output, (1920, 1080).into());
    koema_comp.state.set_output_scale(&output, 2.0);
    let mut shell = koema_comp.connect_shell();
    reserve_the_bars(&mut koema_comp, &mut shell, 0, Edge::Bottom, 24);
    let apps: Vec<_> = (0..3)
        .map(|n| open_window(&mut koema_comp, n, (500, 300)))
        .collect();
    camera.take(&mut koema_comp, &output, "escala-2-tres-janelas");
    let big = open_window(&mut koema_comp, 3, (1500, 900));
    camera.take(&mut koema_comp, &output, "escala-2-janela-grande");
    drop((apps, big));
}

/// The Ilha comes after a window that opened (a session that starts its apps as the shell comes
/// up): one that Koema Comp placed, and that the strip now covers, is opened again in what is left,
/// as a window opening now would be, so that its title bar is in sight; one that does not reach
/// the strip stays where it is.
#[test]
fn a_window_koema_comp_placed_goes_below_the_ilha_when_the_ilha_comes_after_it() {
    let (mut koema_comp, mut shell) = with_a_bar(48);
    let mut tall = koema_comp.open_app(1000, 672);
    assert_eq!(koema_comp.geometry(&tall), rect(140, 0, 1000, 672));
    let small = koema_comp.open_app(300, 200);
    let small_at = koema_comp.geometry(&small);

    let _ilha = reserve(&mut koema_comp, &mut shell, None, Edge::Top, 48);
    koema_comp.roundtrip(&mut tall.client);

    assert_eq!(koema_comp.usable_area(), rect(0, 48, 1280, 624));
    assert_eq!(tall.client.events.toplevel_sizes.last(), Some(&(1000, 624)));
    koema_comp.redraw_at_configured_size(&mut tall);
    assert_eq!(koema_comp.geometry(&tall), rect(140, 48, 1000, 624));
    assert_eq!(
        koema_comp.geometry(&small),
        small_at,
        "it was not under the strip"
    );
}

/// A window the person moved is never moved by the strip, wherever it is.
#[test]
fn a_window_the_person_moved_stays_under_the_ilha_when_it_comes() {
    let (mut koema_comp, mut shell) = with_a_bar(48);
    let moved = koema_comp.open_app(600, 400);
    koema_comp.place(&moved, 20, 10);

    let _ilha = reserve(&mut koema_comp, &mut shell, None, Edge::Top, 48);

    assert_eq!(koema_comp.geometry(&moved), rect(20, 10, 600, 400));
}
