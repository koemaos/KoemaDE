//! "Vidro Líquido e animações": the Vidro Líquido asked for through
//! the Protocolo Koema and drawn by Koema Comp: near the edge of the region what is behind bends, in
//! the centre it is the Desfoque's, a rim lights the edge on the side the light comes from, and
//! a shadow falls outside the region on the other side.
//!
//! The reference images live in `tests/images/`; see `common/reference.rs`. With
//! `KOEMA_PICTURES=<folder>` the rim's tests also write there the pictures no reference keeps.

mod common;

use std::ops::Range;

use koema_comp::render::BackgroundEffects;
use koema_config::koema_comp::Level;
use koema_protocol::client::koema_effects_manager_v1;
use smithay::utils::{Physical, Rectangle, Size, Transform};
use wayland_client::protocol::{wl_seat, wl_shm};
use wayland_protocols::wp::viewporter::client::wp_viewporter;
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use common::{
    reference::{TOLERANCE, assert_matches_reference, max_channel_diff, write_png},
    *,
};

/// The region in the Painel, its corner radius, the band and the Desfoque under the glass, in
/// logical pixels. A light Desfoque, so the squares behind still show where they bend.
const REGION: (i32, i32, i32, i32) = (20, 20, 260, 360);
const RADIUS: i32 = 32;
const BAND: u32 = 24;
const STRENGTH: u32 = 1;

#[derive(Clone, Copy, PartialEq)]
enum Effect {
    Glass,
    Desfoque,
}

/// The rim the rim's tests ask for: three quarters of white, 3 px wide.
const RIM: (u32, i32, u32) = (750, 3, 0xffffffff);

/// One picture of the Painel over the squares.
#[derive(Clone, Copy)]
struct Look {
    scale: f64,
    level: Level,
    transform: Transform,
    effect: Effect,
    radius: i32,
    /// The glass's rim, as `RIM`.
    rim: bool,
    /// The Painel paints the built-in Temas' background, `rgba(26,31,39,0.72)`, over the region.
    tinted: bool,
    /// `[effects] light`, as saved in `koema-comp.toml`.
    light: Option<&'static str>,
    /// The Painel opens a menu crossing the region's top edge.
    menu: bool,
    /// The glass's shadow, as `SHADOW`.
    shadow: bool,
    /// How far the Painel stands from the monitor's left and bottom edges; the picture takes
    /// that much around the Painel on every side.
    margin: i32,
    /// How far the glass bends what is behind, in thousandths.
    refraction: u32,
    /// The passes of the Desfoque the Painel asks for, before the level cuts them.
    strength: u32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            scale: 1.0,
            level: Level::High,
            transform: Transform::Normal,
            effect: Effect::Glass,
            radius: RADIUS,
            rim: false,
            tinted: false,
            light: None,
            menu: false,
            shadow: false,
            margin: 0,
            refraction: 750,
            strength: STRENGTH,
        }
    }
}

/// The shadow the shadow's tests ask for: 60% of black, reaching 40 px beyond the region, more
/// than the Painel's margin around it.
const SHADOW: (u32, i32, u32) = (600, 40, 0x000000ff);

/// Where the menu goes in the Painel: right above its anchor, across the region's top edge.
const MENU_ANCHOR: (i32, i32, i32, i32) = (60, 30, 100, 1);
const MENU_SIZE: (i32, i32) = (100, 20);

fn panel_over_squares(scale: f64, level: Level, transform: Transform, effect: Effect) -> Vec<u8> {
    panel(Look {
        scale,
        level,
        transform,
        effect,
        ..Look::default()
    })
}

/// A monitor at the look's scale, level and transform, a window of 16-pixel black and white
/// squares over it, whose straight edges show where they bend, and a transparent Painel in the
/// bottom left corner with the look's effect over `REGION`. Returns the Painel's part of the
/// monitor, upright.
fn panel(look: Look) -> Vec<u8> {
    let Look {
        scale,
        level,
        transform,
        effect,
        radius,
        ..
    } = look;
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    if let Some(light) = look.light {
        // a folder per thread: a test running beside it may be writing the same light's file
        koema_comp.configure(
            &format!("light-{light}-{:?}", std::thread::current().id()),
            &format!("[effects]\nlight = \"{light}\"\n"),
        );
    }
    let output = koema_comp.output.clone();
    output.change_current_state(None, Some(transform), None, None);
    koema_comp.state.resize_output(&output, OUTPUT_SIZE.into());
    koema_comp.state.set_output_scale(&output, scale);
    koema_comp.state.quality = level;
    let size = koema_comp.usable_area().size;
    let mut app = koema_comp.open_app(size.w, size.h);
    koema_comp.place(&app, 0, 0);
    let pixels = size.to_f64().to_physical(scale).to_i32_round::<i32>();
    assert_eq!(
        pixels,
        transform.transform_size(OUTPUT_SIZE.into()),
        "the window covers the monitor"
    );
    let viewporter: wp_viewporter::WpViewporter = app.client.bind(1);
    let viewport = viewporter.get_viewport(&app.surface, &app.client.qh, ());
    viewport.set_destination(size.w, size.h);
    // counted from the bottom, so the Painel has the same squares behind it on any monitor
    let squares = |x: i32, y: i32| {
        let y = y + 64 * 32 - pixels.h;
        if (x / 16 + y / 16) % 2 == 0 {
            [255; 4]
        } else {
            [0, 0, 0, 255]
        }
    };
    let buffer = app
        .client
        .painted_buffer(&app.shm, pixels.w, pixels.h, Some(squares));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);

    let mut shell = koema_comp.connect_shell();
    let seat: wl_seat::WlSeat = shell.bind(9);
    seat.get_pointer(&shell.qh, ());
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        zwlr_layer_shell_v1::Layer::Top,
        zwlr_layer_surface_v1::KeyboardInteractivity::None,
    );
    let shm: wl_shm::WlShm = shell.bind(1);
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(2);
    let effects = manager.get_surface_effects(&panel.surface, &shell.qh, ());
    let (x, y, width, height) = REGION;
    let (rim, rim_width, rim_color) = if look.rim { RIM } else { (0, 0, 0) };
    let (shadow, shadow_size, shadow_color) = if look.shadow { SHADOW } else { (0, 0, 0) };
    match effect {
        Effect::Glass => effects.set_liquid_glass(
            x,
            y,
            width,
            height,
            radius as u32,
            look.strength,
            look.refraction,
            BAND,
            rim,
            rim_width as u32,
            rim_color,
            shadow,
            shadow_size as u32,
            shadow_color,
        ),
        Effect::Desfoque => effects.set_blur(x, y, width, height, radius as u32, look.strength),
    }
    let (pw, ph) = (PANEL_SIZE.0 as i32, PANEL_SIZE.1 as i32);
    // premultiplied, in memory order [B, G, R, A]
    let tint = |px: i32, py: i32| {
        let inside = distance_to_edge_of(1.0, radius, px, py) < 0.0;
        if inside { [28, 22, 19, 184] } else { [0; 4] }
    };
    let buffer = if look.tinted {
        shell.painted_buffer(&shm, pw, ph, Some(tint))
    } else {
        shell.shm_buffer(&shm, pw, ph)
    };
    panel.layer.set_margin(0, 0, look.margin, look.margin);
    panel.surface.attach(Some(&buffer), 0, 0);
    panel.surface.commit();
    koema_comp.roundtrip(&mut shell);
    if look.menu {
        let (_, panel_height) = PANEL_SIZE;
        koema_comp.click(150.0, (OUTPUT_SIZE.1 as u32 - panel_height / 2) as f64);
        koema_comp.roundtrip(&mut shell);
        let (serial, _) = *shell
            .events
            .button_presses
            .last()
            .expect("the press on the Painel");
        open_menu(
            &mut koema_comp,
            &mut shell,
            &panel,
            &seat,
            serial,
            MENU_ANCHOR,
            MENU_SIZE,
        );
    }
    let framebuffer = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);

    // the framebuffer is the monitor turned by `transform`: read each pixel where it went
    let upright: Size<i32, Physical> = transform.transform_size(OUTPUT_SIZE.into());
    let (width, height) = picture_size(look);
    (upright.h - height..upright.h)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let at = transform
                .invert()
                .transform_rect_in(Rectangle::new((x, y).into(), (1, 1).into()), &upright)
                .loc;
            let i = ((at.y * OUTPUT_SIZE.0 + at.x) * 4) as usize;
            framebuffer[i..i + 4].to_vec()
        })
        .collect()
}

/// The Painel's size on a monitor at `scale`, in pixels.
fn panel_size(scale: f64) -> (i32, i32) {
    let px = |v: u32| (v as f64 * scale).round() as i32;
    (px(PANEL_SIZE.0), px(PANEL_SIZE.1))
}

/// The size of [`panel`]'s picture: the Painel and its margin on every side.
fn picture_size(look: Look) -> (i32, i32) {
    let (width, height) = panel_size(look.scale);
    let margin = (look.margin as f64 * look.scale).round() as i32;
    (width + 2 * margin, height + 2 * margin)
}

/// How far the centre of pixel (x, y) of the Painel is outside the rounded region, in pixels
/// (negative inside).
fn distance_to_edge(scale: f64, x: i32, y: i32) -> f64 {
    distance_to_edge_of(scale, RADIUS, x, y)
}

fn distance_to_edge_of(scale: f64, radius: i32, x: i32, y: i32) -> f64 {
    let (rx, ry, rw, rh) = REGION;
    let (half_w, half_h) = (rw as f64 * scale / 2.0, rh as f64 * scale / 2.0);
    let (cx, cy) = (rx as f64 * scale + half_w, ry as f64 * scale + half_h);
    let r = radius as f64 * scale;
    let qx = (x as f64 + 0.5 - cx).abs() - (half_w - r);
    let qy = (y as f64 + 0.5 - cy).abs() - (half_h - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// The largest channel difference between the Painels `a` and `b` in the pixels whose distance
/// to the edge `within` accepts.
fn diff_where(scale: f64, a: &[u8], b: &[u8], within: impl Fn(f64) -> bool) -> u8 {
    let (width, height) = panel_size(scale);
    let mut most = 0;
    for y in 0..height {
        for x in 0..width {
            if within(distance_to_edge(scale, x, y)) {
                let i = ((y * width + x) * 4) as usize;
                most = most.max(max_channel_diff(&a[i..i + 4], &b[i..i + 4]));
            }
        }
    }
    most
}

/// At `scale` and the high level: the band bends, the centre and the outside are the Desfoque's.
fn assert_bends_only_in_the_band(scale: f64, glass: &[u8]) {
    let blurred = panel_over_squares(scale, Level::High, Transform::Normal, Effect::Desfoque);
    let band = BAND as f64 * scale;
    assert_eq!(
        diff_where(scale, glass, &blurred, |d| d < -band - 2.0),
        0,
        "the centre is the Desfoque's"
    );
    assert_eq!(
        diff_where(scale, glass, &blurred, |d| d > 1.0),
        0,
        "nothing changes outside the region"
    );
    let bent = diff_where(scale, glass, &blurred, |d| d < -1.0 && d > -band);
    assert!(bent > 64, "what is behind bends in the band: {bent}");
}

fn assert_matches(name: &str, scale: f64, panel: &[u8]) {
    let (width, height) = panel_size(scale);
    assert_matches_reference(name, (width as u32, height as u32), panel);
}

#[test]
fn near_the_edge_the_glass_bends_what_is_behind_and_its_centre_is_the_desfoque() {
    let glass = panel_over_squares(1.0, Level::High, Transform::Normal, Effect::Glass);
    assert_bends_only_in_the_band(1.0, &glass);
    assert_matches("glass-refraction", 1.0, &glass);
}

#[test]
fn at_the_low_level_the_glass_is_drawn_as_its_desfoque() {
    let glass = panel_over_squares(1.0, Level::Low, Transform::Normal, Effect::Glass);
    let blurred = panel_over_squares(1.0, Level::Low, Transform::Normal, Effect::Desfoque);
    assert!(glass == blurred, "no refraction at low");
}

/// What each Nível de qualidade changes, for the Desfoque the built-in Temas ask for (3 passes):
/// one pass less at each step down (3, 2, 1), and the bend of what is behind at the edge only
/// above low. The rim, the shadow and the tone are the same at every level. Over squares, whose
/// straight edges show both.
#[test]
fn each_level_draws_the_glass_of_the_built_in_temas_with_one_pass_less_and_low_without_the_bend() {
    let look = |level, effect| Look {
        level,
        effect,
        strength: 3,
        ..Look::default()
    };
    let glass = [Level::High, Level::Medium, Level::Low].map(|level| panel(look(level, Effect::Glass)));
    let [high, medium, low] = &glass;
    let band = BAND as f64;
    let centre = |a: &[u8], b: &[u8]| diff_where(1.0, a, b, |d| d < -band - 2.0);
    let edge = |a: &[u8], b: &[u8]| diff_where(1.0, a, b, |d| d < -1.0 && d > -band);
    eprintln!(
        "centre: high-medium {} medium-low {} high-low {}; edge: high-medium {} medium-low {} high-low {}",
        centre(high, medium),
        centre(medium, low),
        centre(high, low),
        edge(high, medium),
        edge(medium, low),
        edge(high, low),
    );
    // the passes: each step down blurs the squares less, in the centre where only they count
    assert!(centre(high, medium) > 16, "3 passes against 2");
    assert!(centre(medium, low) > 16, "2 passes against 1");
    // the bend: medium has it and low does not, which is the Desfoque of one pass and nothing else
    let medium_without = panel(look(Level::Medium, Effect::Desfoque));
    assert!(edge(medium, &medium_without) > 64, "medium bends the edge");
    let low_without = panel(look(Level::Low, Effect::Desfoque));
    assert!(*low == low_without, "low draws no bend");
}

#[test]
fn at_scale_1_25_the_glass_bends_in_a_band_as_wide_in_logical_pixels() {
    let glass = panel_over_squares(1.25, Level::High, Transform::Normal, Effect::Glass);
    assert_bends_only_in_the_band(1.25, &glass);
    assert_matches("glass-scale-1.25", 1.25, &glass);
}

#[test]
fn on_a_monitor_turned_90_degrees_the_glass_is_drawn_as_on_a_normal_one() {
    let normal = panel_over_squares(1.0, Level::High, Transform::Normal, Effect::Glass);
    for transform in [Transform::_90, Transform::_270] {
        let turned = panel_over_squares(1.0, Level::High, transform, Effect::Glass);
        let diff = max_channel_diff(&normal, &turned);
        assert!(diff <= TOLERANCE, "{transform:?}: max channel difference {diff}");
    }
}

/// Writes `panel` as `<name>.png` into the folder `KOEMA_PICTURES` names, if it names one.
fn save(name: &str, scale: f64, panel: &[u8]) {
    save_sized(name, panel_size(scale), panel);
}

fn save_sized(name: &str, (width, height): (i32, i32), image: &[u8]) {
    if let Some(dir) = std::env::var_os("KOEMA_PICTURES") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        write_png(&path, (width as u32, height as u32), image);
    }
}

const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

/// How much brighter `lit` is than `unlit` on each side's straight part within the rim's
/// width, as the mean of the luma: top, right, bottom, left. And the largest channel difference
/// on each of them.
fn rim_by_side(lit: &[u8], unlit: &[u8]) -> [(f64, u8); 4] {
    let (rx, ry, rw, rh) = REGION;
    let width = RIM.1;
    let (right, bottom) = (rx + rw, ry + rh);
    let strips = [
        (rx + RADIUS..right - RADIUS, ry..ry + width),
        (right - width..right, ry + RADIUS..bottom - RADIUS),
        (rx + RADIUS..right - RADIUS, bottom - width..bottom),
        (rx..rx + width, ry + RADIUS..bottom - RADIUS),
    ];
    strips.map(|(xs, ys)| {
        let (mut sum, mut count, mut most) = (0.0, 0, 0);
        for y in ys {
            for x in xs.clone() {
                let i = ((y * PANEL_SIZE.0 as i32 + x) * 4) as usize;
                sum += luma(&lit[i..i + 4]) - luma(&unlit[i..i + 4]);
                count += 1;
                most = most.max(max_channel_diff(&lit[i..i + 4], &unlit[i..i + 4]));
            }
        }
        (sum / count as f64, most)
    })
}

fn luma(p: &[u8]) -> f64 {
    0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64
}

/// The sides `lit` are clearly brighter than `unlit`, the others exactly the same, and so is
/// everything deeper in the region than the rim and outside it.
fn assert_lights(lit: &[u8], unlit: &[u8], sides: &[usize], what: &str) {
    let by_side = rim_by_side(lit, unlit);
    for (side, (brighter, most)) in by_side.iter().enumerate() {
        if sides.contains(&side) {
            assert!(*brighter > 20.0, "{what}: side {side} lit: {by_side:?}");
        } else {
            assert_eq!(*most, 0, "{what}: side {side} dark: {by_side:?}");
        }
    }
    let width = RIM.1 as f64;
    assert_eq!(
        diff_where(1.0, lit, unlit, |d| d < -width - 1.0),
        0,
        "{what}: inside"
    );
    assert_eq!(diff_where(1.0, lit, unlit, |d| d > 1.0), 0, "{what}: outside");
}

fn rim(look: Look) -> (Vec<u8>, Vec<u8>) {
    let lit = panel(Look { rim: true, ..look });
    let unlit = panel(Look { rim: false, ..look });
    (lit, unlit)
}

const TINTED: Look = Look {
    scale: 1.0,
    level: Level::High,
    transform: Transform::Normal,
    effect: Effect::Glass,
    radius: RADIUS,
    rim: true,
    tinted: true,
    light: None,
    menu: false,
    shadow: false,
    margin: 0,
    refraction: 750,
    strength: STRENGTH,
};

#[test]
fn under_a_72_percent_background_the_rim_lights_the_top_and_left_edges_and_not_the_others() {
    let (lit, unlit) = rim(TINTED);
    assert_lights(&lit, &unlit, &[TOP, LEFT], "light from the top left");
    save("rim-tinted", 1.0, &lit);
    save("rim-tinted-without", 1.0, &unlit);
    assert_matches("glass-rim", 1.0, &lit);
}

#[test]
fn the_rim_is_drawn_behind_a_menu_of_its_surface() {
    let (lit, unlit) = rim(Look { menu: true, ..TINTED });
    save("rim-under-menu", 1.0, &lit);
    let (x, y, width, _) = MENU_ANCHOR;
    let (menu_width, menu_height) = MENU_SIZE;
    let menu_x = x + width / 2 - menu_width / 2;
    let menu_y = y - menu_height;
    let at = |image: &[u8], px: i32, py: i32| {
        let i = ((py * PANEL_SIZE.0 as i32 + px) * 4) as usize;
        image[i..i + 4].to_vec()
    };
    let (_, ry, _, _) = REGION;
    assert_eq!(
        at(&lit, menu_x + 1, ry),
        [255, 0, 0, 255],
        "the menu crosses the lit edge"
    );
    for py in menu_y..menu_y + menu_height {
        for px in menu_x..menu_x + menu_width {
            assert_eq!(at(&lit, px, py), at(&unlit, px, py), "({px}, {py}) in the menu");
        }
    }
    assert!(
        at(&lit, menu_x + menu_width + 20, ry) != at(&unlit, menu_x + menu_width + 20, ry),
        "past the menu the edge is lit"
    );
}

#[test]
fn the_light_key_moves_the_rim_to_the_side_the_light_comes_from() {
    for (light, sides) in [
        ("top", &[TOP][..]),
        ("top_right", &[TOP, RIGHT]),
        ("right", &[RIGHT]),
        ("bottom_right", &[RIGHT, BOTTOM]),
        ("bottom", &[BOTTOM]),
        ("bottom_left", &[BOTTOM, LEFT]),
        ("left", &[LEFT]),
        ("top_left", &[TOP, LEFT]),
    ] {
        let (lit, unlit) = rim(Look {
            light: Some(light),
            ..TINTED
        });
        assert_lights(&lit, &unlit, sides, light);
    }
}

#[test]
fn at_the_low_level_the_rim_stays() {
    let (lit, unlit) = rim(Look {
        level: Level::Low,
        ..TINTED
    });
    assert_lights(&lit, &unlit, &[TOP, LEFT], "low");
}

#[test]
fn on_a_turned_monitor_the_rim_lights_the_side_the_light_comes_from_as_seen() {
    let normal = panel(TINTED);
    for transform in [
        Transform::_90,
        Transform::_180,
        Transform::_270,
        Transform::Flipped180,
    ] {
        let (lit, unlit) = rim(Look { transform, ..TINTED });
        save(&format!("rim-{transform:?}"), 1.0, &lit);
        assert_lights(&lit, &unlit, &[TOP, LEFT], &format!("{transform:?}"));
        let diff = max_channel_diff(&normal, &lit);
        assert!(diff <= TOLERANCE, "{transform:?}: max channel difference {diff}");
    }
}

#[test]
fn a_region_with_straight_corners_bends_along_its_edges_with_mitred_corners() {
    let straight = Look {
        radius: 0,
        ..Look::default()
    };
    let glass = panel(straight);
    let blurred = panel(Look {
        effect: Effect::Desfoque,
        ..straight
    });
    let distance = |x, y| distance_to_edge_of(1.0, 0, x, y);
    let diff = |within: &dyn Fn(f64) -> bool| {
        let (width, height) = panel_size(1.0);
        let mut most = 0;
        for y in 0..height {
            for x in 0..width {
                if within(distance(x, y)) {
                    let i = ((y * width + x) * 4) as usize;
                    most = most.max(max_channel_diff(&glass[i..i + 4], &blurred[i..i + 4]));
                }
            }
        }
        most
    };
    let band = BAND as f64;
    assert_eq!(diff(&|d| d < -band - 2.0), 0, "the centre is the Desfoque's");
    assert_eq!(diff(&|d| d > 1.0), 0, "nothing changes outside the region");
    let bent = diff(&|d| d < -1.0 && d > -band);
    assert!(bent > 64, "what is behind bends in the band: {bent}");
    save("glass-straight-corners", 1.0, &glass);
    assert_matches("glass-straight-corners", 1.0, &glass);
}

/// A Painel standing 40 px off the monitor's edges, with the glass and its shadow: the whole
/// shadow is on the monitor, and part of it past the Painel's own surface.
const FLOATING: Look = Look {
    scale: 1.0,
    level: Level::High,
    transform: Transform::Normal,
    effect: Effect::Glass,
    radius: RADIUS,
    rim: false,
    tinted: false,
    light: None,
    menu: false,
    shadow: true,
    margin: 40,
    refraction: 750,
    strength: STRENGTH,
};

/// How much darker `shadowed` is than `plain` in the picture of `look`, over `xs` and `ys`,
/// as the mean of the luma.
fn darkening(look: Look, shadowed: &[u8], plain: &[u8], xs: Range<i32>, ys: Range<i32>) -> f64 {
    let (width, _) = picture_size(look);
    let (mut sum, mut count) = (0.0, 0);
    for y in ys {
        for x in xs.clone() {
            let i = ((y * width + x) * 4) as usize;
            sum += luma(&plain[i..i + 4]) - luma(&shadowed[i..i + 4]);
            count += 1;
        }
    }
    sum / count as f64
}

/// [`darkening`] from 2 to 14 px outside each side's straight part: top, right, bottom, left.
fn shadow_by_side(look: Look, shadowed: &[u8], plain: &[u8]) -> [f64; 4] {
    let (rx, ry, rw, rh) = REGION;
    let (left, top) = (rx + look.margin, ry + look.margin);
    let (right, bottom) = (left + rw, top + rh);
    let strips = [
        (left + RADIUS..right - RADIUS, top - 14..top - 2),
        (right + 2..right + 14, top + RADIUS..bottom - RADIUS),
        (left + RADIUS..right - RADIUS, bottom + 2..bottom + 14),
        (left - 14..left - 2, top + RADIUS..bottom - RADIUS),
    ];
    strips.map(|(xs, ys)| darkening(look, shadowed, plain, xs, ys))
}

fn shadow(look: Look) -> (Vec<u8>, Vec<u8>) {
    let shadowed = panel(Look { shadow: true, ..look });
    let plain = panel(Look {
        shadow: false,
        ..look
    });
    (shadowed, plain)
}

#[test]
fn the_shadow_falls_below_and_right_of_a_floating_panel_and_past_its_surface() {
    let (shadowed, plain) = shadow(FLOATING);
    let [top, right, bottom, left] = shadow_by_side(FLOATING, &shadowed, &plain);
    let sides = [top, right, bottom, left];
    assert!(bottom > 20.0 && right > 20.0, "dark below and right: {sides:?}");
    assert!(
        top < bottom / 2.0 && left < right / 2.0,
        "lighter above and left: {sides:?}"
    );
    let (_, ry, _, rh) = REGION;
    let past = FLOATING.margin + PANEL_SIZE.0 as i32;
    let top = FLOATING.margin + ry;
    let beyond = darkening(
        FLOATING,
        &shadowed,
        &plain,
        past..past + 6,
        top + RADIUS..top + rh - RADIUS,
    );
    assert!(
        beyond > 2.0,
        "the shadow goes past the Painel's surface: {beyond}"
    );
    save_sized("shadow", picture_size(FLOATING), &shadowed);
    save_sized("shadow-without", picture_size(FLOATING), &plain);
    let (width, height) = picture_size(FLOATING);
    assert_matches_reference("glass-shadow", (width as u32, height as u32), &shadowed);
}

#[test]
fn the_shadow_does_not_get_into_the_glass() {
    // unbent too: a bent edge reads from deeper in, where a shadow blurred in would not reach
    for refraction in [750, 0] {
        let look = Look {
            refraction,
            ..FLOATING
        };
        let (shadowed, plain) = shadow(look);
        let (width, height) = picture_size(look);
        let mut most = 0;
        for y in 0..height {
            for x in 0..width {
                let margin = look.margin;
                if distance_to_edge_of(1.0, RADIUS, x - margin, y - margin) < -1.0 {
                    let i = ((y * width + x) * 4) as usize;
                    most = most.max(max_channel_diff(&shadowed[i..i + 4], &plain[i..i + 4]));
                }
            }
        }
        assert_eq!(
            most, 0,
            "refraction {refraction}: the region is the same with and without the shadow"
        );
    }
}

#[test]
fn the_light_key_moves_the_shadow_to_the_side_away_from_the_light() {
    // the sides away from the light, and the sides facing it
    for (light, away, facing) in [
        ("top", &[BOTTOM][..], &[TOP][..]),
        ("top_right", &[BOTTOM, LEFT], &[TOP, RIGHT]),
        ("right", &[LEFT], &[RIGHT]),
        ("bottom_right", &[TOP, LEFT], &[BOTTOM, RIGHT]),
        ("bottom", &[TOP], &[BOTTOM]),
        ("bottom_left", &[TOP, RIGHT], &[BOTTOM, LEFT]),
        ("left", &[RIGHT], &[LEFT]),
        ("top_left", &[BOTTOM, RIGHT], &[TOP, LEFT]),
    ] {
        // the whole glass: the rim lights the other sides, inside the region
        let look = Look {
            light: Some(light),
            rim: true,
            ..FLOATING
        };
        let (shadowed, plain) = shadow(look);
        save_sized(&format!("glass-{light}"), picture_size(look), &shadowed);
        let sides = shadow_by_side(look, &shadowed, &plain);
        let others = |of: &'static [usize]| (0..4).filter(move |side| !of.contains(side));
        for &side in away {
            let darkest = others(away).all(|other| sides[other] < sides[side]);
            assert!(
                sides[side] > 20.0 && darkest,
                "{light}: side {side} dark: {sides:?}"
            );
        }
        for &side in facing {
            let lightest = others(facing).all(|other| sides[side] < sides[other] / 2.0);
            assert!(lightest, "{light}: side {side} light: {sides:?}");
        }
    }
}

#[test]
fn at_the_low_level_the_shadow_is_the_same_as_at_the_high_one() {
    // the light shadow: the same shape, drawn by the same cheap element
    let (low, low_plain) = shadow(Look {
        level: Level::Low,
        ..FLOATING
    });
    assert!(low != low_plain, "a shadow falls at the low level too");
    let (high, high_plain) = shadow(FLOATING);
    let low_sides = shadow_by_side(FLOATING, &low, &low_plain);
    let high_sides = shadow_by_side(FLOATING, &high, &high_plain);
    assert_eq!(low_sides, high_sides, "the same shadow, side by side");
}

/// The whole glass of the built-in Temas: tinted, with its rim and its shadow, floating.
const WHOLE_GLASS: Look = Look {
    rim: true,
    tinted: true,
    ..FLOATING
};

/// In the picture of `look`, how much darker `b` is than `a` on each side's straight part, as
/// the mean of the luma, from `from` to `to` px (logical; negative is inside) off the region's
/// edge: top, right, bottom, left.
fn darker_by_side(look: Look, a: &[u8], b: &[u8], from: f64, to: f64) -> [f64; 4] {
    let s = look.scale;
    let (rx, ry, rw, rh) = REGION;
    let px = |v: f64| (v * s).round() as i32;
    let (left, top) = (f64::from(rx + look.margin), f64::from(ry + look.margin));
    let (right, bottom) = (left + f64::from(rw), top + f64::from(rh));
    let r = f64::from(RADIUS);
    let along_x = px(left + r)..px(right - r);
    let along_y = px(top + r)..px(bottom - r);
    let strips = [
        (along_x.clone(), px(top - to)..px(top - from)),
        (px(right + from)..px(right + to), along_y.clone()),
        (along_x, px(bottom + from)..px(bottom + to)),
        (px(left - to)..px(left - from), along_y),
    ];
    strips.map(|(xs, ys)| darkening(look, b, a, xs, ys))
}

/// The most two pictures of `look` differ more than `outside` px out of the region or deeper than
/// `inside` px into it.
fn diff_off_the_edge(look: Look, a: &[u8], b: &[u8], outside: f64, inside: f64) -> u8 {
    let (width, height) = picture_size(look);
    let margin = (f64::from(look.margin) * look.scale).round() as i32;
    let mut most = 0;
    for y in 0..height {
        for x in 0..width {
            let d = distance_to_edge_of(look.scale, RADIUS, x - margin, y - margin);
            if d > outside || d < -inside {
                let i = ((y * width + x) * 4) as usize;
                most = most.max(max_channel_diff(&a[i..i + 4], &b[i..i + 4]));
            }
        }
    }
    most
}

/// At a fractional scale the rim and the shadow
/// are rounded to pixels apart from the glass, and on a turned monitor the shadow had no picture.
#[test]
fn at_scale_1_25_and_on_turned_monitors_the_whole_glass_keeps_its_rim_and_shadow_where_they_go() {
    for look in [
        Look {
            scale: 1.25,
            ..WHOLE_GLASS
        },
        WHOLE_GLASS,
    ] {
        let s = look.scale;
        let whole = panel(look);
        let unlit = panel(Look { rim: false, ..look });
        let plain = panel(Look {
            shadow: false,
            ..look
        });
        save_sized(&format!("glass-whole-scale-{s}"), picture_size(look), &whole);
        let lit = darker_by_side(look, &whole, &unlit, -f64::from(RIM.1), 0.0);
        assert!(
            lit[TOP] > 20.0 && lit[LEFT] > 20.0 && lit[BOTTOM].abs() < 0.5 && lit[RIGHT].abs() < 0.5,
            "{s}: the rim lights the top and left: {lit:?}"
        );
        // the rim stays on the region's edge: off it by more than a pixel, nothing changes
        let rim_width = f64::from(RIM.1) * s;
        let off = diff_off_the_edge(look, &whole, &unlit, 1.5, rim_width + 1.5);
        assert_eq!(off, 0, "{s}: the rim off the region's edge");
        let dark = darker_by_side(look, &plain, &whole, 2.0, 14.0);
        assert!(
            dark[BOTTOM] > 20.0 && dark[RIGHT] > 20.0,
            "{s}: dark below and right: {dark:?}"
        );
        assert!(
            dark[TOP] < dark[BOTTOM] / 2.0 && dark[LEFT] < dark[RIGHT] / 2.0,
            "{s}: lighter above and left: {dark:?}"
        );
        let inside = diff_off_the_edge(look, &whole, &plain, f64::INFINITY, 1.5);
        assert_eq!(inside, 0, "{s}: the shadow does not get into the glass");
    }
    let normal = panel(WHOLE_GLASS);
    for transform in [Transform::_90, Transform::_270, Transform::Flipped180] {
        let turned = panel(Look {
            transform,
            ..WHOLE_GLASS
        });
        save_sized(
            &format!("glass-whole-{transform:?}"),
            picture_size(WHOLE_GLASS),
            &turned,
        );
        let diff = max_channel_diff(&normal, &turned);
        assert!(diff <= TOLERANCE, "{transform:?}: max channel difference {diff}");
    }
}
