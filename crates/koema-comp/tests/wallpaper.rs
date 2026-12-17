//! "Koema Comp sem tela" with "imagem renderizada": the Koema Shell's papel de parede, a Background
//! layer surface over the whole monitor, drawn behind everything and blurred by the bar's
//! Desfoque.

mod common;

use koema_comp::render::BackgroundEffects;
use smithay::{desktop::layer_map_for_output, utils::Rectangle};
use wayland_client::protocol::{wl_compositor, wl_shm, wl_surface};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use common::*;

/// A layer surface on `layer`, anchored to `anchor`, of `size` (0: the monitor's), painted with
/// `pixel`.
fn open_layer(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    layer: zwlr_layer_shell_v1::Layer,
    anchor: zwlr_layer_surface_v1::Anchor,
    size: (u32, u32),
    exclusive_zone: i32,
    pixel: impl Fn(i32, i32) -> [u8; 4],
) -> (wl_surface::WlSurface, zwlr_layer_surface_v1::ZwlrLayerSurfaceV1) {
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wl_shm::WlShm = c.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let layer_surface = layer_shell.get_layer_surface(&surface, None, layer, "test".into(), &c.qh, ());
    layer_surface.set_anchor(anchor);
    layer_surface.set_size(size.0, size.1);
    layer_surface.set_exclusive_zone(exclusive_zone);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, width, height) = *c.events.layer_configures.last().expect("layer configure");
    layer_surface.ack_configure(serial);
    let buffer = c.painted_buffer(&shm, width as i32, height as i32, Some(pixel));
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    (surface, layer_surface)
}

#[test]
fn the_wallpaper_is_drawn_behind_windows_and_bottom_surfaces_and_blurred_by_the_bar() {
    use zwlr_layer_shell_v1::Layer;
    use zwlr_layer_surface_v1::Anchor;
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    let mut koema_comp = Headless::new();
    let mut shell = koema_comp.connect_shell();
    let usable = koema_comp.usable_area();

    // a desktop widget of another program, on the Bottom layer, mapped before the wallpaper
    // (as when the shell restarts): green, 200 square in the top left corner
    open_layer(
        &mut koema_comp,
        &mut shell,
        Layer::Bottom,
        Anchor::Top | Anchor::Left,
        (200, 200),
        0,
        |_, _| [0, 255, 0, 255],
    );
    // the wallpaper: 2-pixel black and white vertical stripes over the whole monitor
    let (wallpaper, _layer) = open_layer(
        &mut koema_comp,
        &mut shell,
        Layer::Background,
        Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
        (0, 0),
        -1,
        |x, _| if x % 4 < 2 { [255; 4] } else { [0, 0, 0, 255] },
    );
    let map = layer_map_for_output(&koema_comp.output);
    let layer = map.layer_for_surface(
        &koema_comp.server_surface(&shell, &wallpaper),
        smithay::desktop::WindowSurfaceType::TOPLEVEL,
    );
    assert_eq!(
        layer.and_then(|layer| map.layer_geometry(layer)),
        Some(Rectangle::from_size(OUTPUT_SIZE.into())),
        "the whole monitor"
    );
    drop(map);
    assert_eq!(koema_comp.usable_area(), usable, "it reserves nothing");

    // the bar, transparent, with the Desfoque over all of it; it reserves its strip, and the
    // wallpaper still goes behind it
    let (bar, bar_effects) = open_bar_with_effects(&mut koema_comp, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    bar.surface.attach(
        Some(&shell.painted_buffer(&shm, 1280, 48, Some(|_, _| [0; 4]))),
        0,
        0,
    );
    bar_effects.set_blur(0, 0, 1280, 48, 0, 3);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    // a window, white, in the middle
    let mut app = koema_comp.open_app(200, 200);
    koema_comp.place(&app, 600, 300);
    app.surface.attach(
        Some(
            &app.client
                .painted_buffer(&app.shm, 200, 200, Some(|_, _| [255; 4])),
        ),
        0,
        0,
    );
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);

    let image = render(&mut koema_comp, &mut effects, &mut renderer);
    let rgb = |x, y| {
        let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
        [image[i], image[i + 1], image[i + 2]]
    };
    assert_eq!(
        (rgb(500, 100), rgb(502, 100)),
        ([255; 3], [0; 3]),
        "the wallpaper over the free desktop"
    );
    assert_eq!(rgb(100, 100), [0, 255, 0], "the Bottom surface in front of it");
    assert_eq!(rgb(700, 400), [255; 3], "the window in front of it");
    assert_eq!(rgb(702, 400), [255; 3]);
    for x in [100, 102] {
        let grey = red_at(&image, x, 700);
        assert!(
            (96..=160).contains(&grey),
            "behind the bar, x {x}: {grey} is the wallpaper blurred, not Koema Comp's grey"
        );
    }
}
