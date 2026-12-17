//! "Vidro Líquido e animações": what a frame of a Painel's Vidro Líquido costs on Mesa's software
//! rasterizer (llvmpipe), per Nível de qualidade. A measurement, not a check: it is ignored, and
//!
//!     LIBGL_ALWAYS_SOFTWARE=1 cargo test --release -p koema-comp --test cost -- --ignored --nocapture
//!
//! prints ms per frame. The method is the one that first measured the glass: a Painel with the
//! built-in Temas' Vidro Líquido over a window, a square of 8x8 that moves one pixel per frame
//! behind its region (so the glass is captured again every frame), the buffer kept (age 1), 40
//! frames after 5 of warm-up, each ended by reading 1 pixel back to wait for the drawing, two
//! rounds.

mod common;

use std::time::{Duration, Instant};

use koema_comp::render::BackgroundEffects;
use koema_config::koema_comp::Level;
use koema_protocol::client::koema_effects_manager_v1;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{Bind, ExportMem, Offscreen, damage::OutputDamageTracker, gles::GlesTexture},
    },
    utils::Rectangle,
};
use wayland_client::protocol::wl_shm;
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use common::{reference, *};

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    /// A Painel with nothing asked of it.
    Bare,
    /// The Desfoque alone.
    Blur,
    /// The Vidro Líquido of the built-in Temas: refraction, rim and shadow.
    Glass,
    /// The same, with the tone of the dark built-in Tema over the Desfoque: its luminance
    /// pulled to 0,1 by 0,8 and its saturation to 1,25.
    Toned,
}

/// The Painel's region, its radius and the Desfoque's passes of the built-in Temas.
const PASSES: u32 = 3;

/// Milliseconds per frame, at `level`, of a Painel of `width` x `height` (the whole region)
/// at 40 px from the monitor's left and bottom edges, with the square moving behind it.
fn measure(level: Level, scene: Scene, width: i32, height: i32, radius: u32) -> f64 {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    koema_comp.state.quality = level;
    let mut app = koema_comp.open_app(OUTPUT_SIZE.0, OUTPUT_SIZE.1);
    koema_comp.place(&app, 0, 0);
    let squares = |sx: i32, sy: i32| {
        move |x: i32, y: i32| {
            if (sx..sx + 8).contains(&x) && (sy..sy + 8).contains(&y) {
                [0, 0, 255, 255]
            } else if (x / 16 + y / 16) % 2 == 0 {
                [255; 4]
            } else {
                [0, 0, 0, 255]
            }
        }
    };
    let (out_w, out_h) = OUTPUT_SIZE;
    let buffer = app
        .client
        .painted_buffer(&app.shm, out_w, out_h, Some(squares(-100, -100)));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);

    let mut shell = koema_comp.connect_shell();
    let shm: wl_shm::WlShm = shell.bind(1);
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(3);
    let panel = {
        use zwlr_layer_surface_v1::Anchor;
        let compositor: wayland_client::protocol::wl_compositor::WlCompositor = shell.bind(6);
        let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = shell.bind(4);
        let surface = compositor.create_surface(&shell.qh, ());
        let layer = layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Top,
            "koema-painel".into(),
            &shell.qh,
            (),
        );
        layer.set_anchor(Anchor::Bottom | Anchor::Left);
        layer.set_size(width as u32, height as u32);
        layer.set_margin(0, 0, 40, 40);
        layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        surface.commit();
        koema_comp.roundtrip(&mut shell);
        let (serial, _, _) = *shell.events.layer_configures.last().expect("layer configure");
        layer.ack_configure(serial);
        (surface, layer)
    };
    let effects = manager.get_surface_effects(&panel.0, &shell.qh, ());
    match scene {
        Scene::Bare => {}
        Scene::Blur => effects.set_blur(0, 0, width, height, radius, PASSES),
        // the built-in Temas: refraction 750 over 24 px, a thin rim (0.5 white, 1 px: with its sheen and
        // cool light), shadow 0.42 black of 16 px
        Scene::Glass | Scene::Toned => {
            if scene == Scene::Toned {
                effects.set_backdrop_tone(100, 800, 1250);
            }
            effects.set_liquid_glass(
                0, 0, width, height, radius, PASSES, 750, 24, 500, 1, 0xffffffff, 420, 16, 0x000000ff,
            )
        }
    }
    panel.0.attach(Some(&shell.shm_buffer(&shm, width, height)), 0, 0);
    panel.0.commit();
    koema_comp.roundtrip(&mut shell);

    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
        .unwrap();
    let mut damage_tracker = OutputDamageTracker::from_output(&koema_comp.output);
    let mut effects = BackgroundEffects::default();
    // the region's top left corner on the screen
    let (left, top) = (40, out_h - 40 - height);
    let mut draw = |age: usize,
                    koema_comp: &mut Headless,
                    renderer: &mut smithay::backend::renderer::gles::GlesRenderer| {
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        effects
            .draw(
                &mut koema_comp.state,
                &koema_comp.output,
                renderer,
                &mut framebuffer,
                &mut damage_tracker,
                age,
            )
            .unwrap();
        let mapping = ExportMem::copy_framebuffer(
            renderer,
            &framebuffer,
            Rectangle::new((0, 0).into(), (1, 1).into()),
            Fourcc::Abgr8888,
        )
        .unwrap();
        ExportMem::map_texture(renderer, &mapping).unwrap();
    };
    draw(0, &mut koema_comp, &mut renderer);
    let mut total = Duration::ZERO;
    for frame in 0..45 {
        // the square sits behind the region, one pixel further each frame
        let (sx, sy) = (left + 20 + frame, top + height / 2);
        let buffer = app
            .client
            .painted_buffer(&app.shm, out_w, out_h, Some(squares(sx, sy)));
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.damage_buffer(sx - 1, sy, 10, 8);
        app.surface.commit();
        koema_comp.roundtrip(&mut app.client);
        let started = Instant::now();
        draw(1, &mut koema_comp, &mut renderer);
        if frame >= 5 {
            total += started.elapsed();
        }
    }
    total.as_secs_f64() * 1000.0 / 40.0
}

/// The machine's load over the last minute, from `/proc/loadavg`.
fn load() -> String {
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    load.split(' ').next().unwrap_or("?").to_string()
}

#[test]
#[ignore = "a measurement: run it by hand, in release"]
fn what_a_frame_of_the_glass_costs_per_level() {
    let cases = [
        ("Painel 300x400", 300, 400, 12),
        ("Painel 600x400", 600, 400, 12),
        ("Ilha 420x40", 420, 40, 12),
    ];
    for (name, w, h, r) in cases {
        println!("{name}");
        for (label, level, scene) in [
            ("bare", Level::High, Scene::Bare),
            ("blur, 3 passes", Level::High, Scene::Blur),
            ("high: the whole glass", Level::High, Scene::Glass),
            ("low: the glass", Level::Low, Scene::Glass),
        ] {
            let rounds: Vec<f64> = (0..2).map(|_| measure(level, scene, w, h, r)).collect();
            println!("  {label:<24} {:.2} / {:.2} ms", rounds[0], rounds[1]);
        }
        // the tone's extra, the two drawn alternately in one run so the machine's noise is shared;
        // the machine's load (one minute) before and after, and the spread of each one's rounds,
        // say how clean the number is
        for (label, level) in [
            ("high", Level::High),
            ("medium", Level::Medium),
            ("low", Level::Low),
        ] {
            let load_before = load();
            let (mut plain, mut toned) = (Vec::new(), Vec::new());
            for _ in 0..4 {
                plain.push(measure(level, Scene::Glass, w, h, r));
                toned.push(measure(level, Scene::Toned, w, h, r));
            }
            let stats = |v: &[f64]| {
                let least = v.iter().cloned().fold(f64::MAX, f64::min);
                let most = v.iter().cloned().fold(f64::MIN, f64::max);
                (v.iter().sum::<f64>() / v.len() as f64, least, most - least)
            };
            let (plain, toned) = (stats(&plain), stats(&toned));
            println!(
                "  {label}: glass {:.2} (least {:.2}, spread {:.2}), glass + tone {:.2} (least {:.2}, spread {:.2}): the tone adds {:+.2} ms on average, {:+.2} least to least; load {load_before} -> {}",
                plain.0,
                plain.1,
                plain.2,
                toned.0,
                toned.1,
                toned.2,
                toned.0 - plain.0,
                toned.1 - plain.1,
                load()
            );
        }
    }
}

/// The Painel at 40 px from the monitor's edges over a busy background, tinted as the built-in
/// Temas tint it (`rgba(26, 31, 39, 0.72)`), with the glass at `level`, its shadow as asked; the
/// region and 30 px around it, as RGBA.
fn picture(level: Level, shadow: bool, width: i32, height: i32, radius: u32) -> (Vec<u8>, (u32, u32)) {
    use zwlr_layer_surface_v1::Anchor;
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    koema_comp.state.quality = level;
    let mut app = koema_comp.open_app(OUTPUT_SIZE.0, OUTPUT_SIZE.1);
    koema_comp.place(&app, 0, 0);
    // a bright wallpaper: diagonal bands and rings, so the bending and the shadow both show
    let wallpaper = |x: i32, y: i32| {
        let band = ((x + y) / 24) % 2 == 0;
        let ring = f64::from((x - 300).pow(2) + (y - 560).pow(2)).sqrt();
        let ring = (ring / 18.0) as i32 % 2 == 0;
        match (band, ring) {
            (true, true) => [120, 190, 230, 255],
            (true, false) => [230, 150, 90, 255],
            (false, true) => [235, 245, 250, 255],
            (false, false) => [110, 120, 240, 255],
        }
    };
    let buffer = app
        .client
        .painted_buffer(&app.shm, OUTPUT_SIZE.0, OUTPUT_SIZE.1, Some(wallpaper));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);

    let mut shell = koema_comp.connect_shell();
    let shm: wl_shm::WlShm = shell.bind(1);
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(2);
    let compositor: wayland_client::protocol::wl_compositor::WlCompositor = shell.bind(6);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = shell.bind(4);
    let surface = compositor.create_surface(&shell.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        None,
        zwlr_layer_shell_v1::Layer::Top,
        "koema-painel".into(),
        &shell.qh,
        (),
    );
    layer.set_anchor(Anchor::Bottom | Anchor::Left);
    layer.set_size(width as u32, height as u32);
    layer.set_margin(0, 0, 40, 40);
    layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
    surface.commit();
    koema_comp.roundtrip(&mut shell);
    let (serial, _, _) = *shell.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    let effects = manager.get_surface_effects(&surface, &shell.qh, ());
    let (shadow, size) = if shadow { (350, 16) } else { (0, 0) };
    effects.set_liquid_glass(
        0, 0, width, height, radius, PASSES, 750, 24, 600, 3, 0xffffffff, shadow, size, 0x000000ff,
    );
    // premultiplied, in memory order [B, G, R, A]; inside the rounded region only
    let r = radius as i32;
    let tint = move |x: i32, y: i32| {
        let (cx, cy) = (x.clamp(r, width - 1 - r), y.clamp(r, height - 1 - r));
        if (x - cx).pow(2) + (y - cy).pow(2) <= r * r {
            [28, 22, 19, 184]
        } else {
            [0; 4]
        }
    };
    surface.attach(Some(&shell.painted_buffer(&shm, width, height, Some(tint))), 0, 0);
    surface.commit();
    koema_comp.roundtrip(&mut shell);

    let pixels = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    let (out_w, out_h) = OUTPUT_SIZE;
    let (left, top) = (40 - 30, out_h - 40 - height - 30);
    let (w, h) = (width + 60, height + 60);
    let crop = (top..top + h)
        .flat_map(|y| {
            let at = ((y * out_w + left) * 4) as usize;
            pixels[at..at + w as usize * 4].to_vec()
        })
        .collect();
    (crop, (w as u32, h as u32))
}

/// Side by side: high, low as it was (no shadow), low with the light shadow. With
/// `KOEMA_PICTURES=<folder>`: the three of each shape and the strip that joins them.
#[test]
#[ignore = "pictures for a human to look at: run it by hand"]
fn the_glass_per_level_side_by_side() {
    let Ok(folder) = std::env::var("KOEMA_PICTURES") else {
        panic!("KOEMA_PICTURES=<folder> says where the pictures go");
    };
    let folder = std::path::Path::new(&folder);
    std::fs::create_dir_all(folder).unwrap();
    for (name, w, h, r) in [("painel", 300, 400, 12), ("ilha", 420, 40, 12)] {
        let looks = [
            ("alto", Level::High, true),
            ("baixo-de-hoje", Level::Low, false),
            ("baixo-novo", Level::Low, true),
        ];
        let pictures: Vec<_> = looks
            .iter()
            .map(|(_, level, shadow)| picture(*level, *shadow, w, h, r))
            .collect();
        let (pw, ph) = pictures[0].1;
        for ((label, ..), (pixels, size)) in looks.iter().zip(&pictures) {
            reference::write_png(&folder.join(format!("{name}-{label}.png")), *size, pixels);
        }
        // a 10 px white gutter between them
        let strip_w = 3 * pw + 2 * 10;
        let mut strip = vec![255u8; (strip_w * ph * 4) as usize];
        for (i, (pixels, _)) in pictures.iter().enumerate() {
            for y in 0..ph {
                let from = (y * pw * 4) as usize;
                let to = ((y * strip_w + i as u32 * (pw + 10)) * 4) as usize;
                strip[to..to + pw as usize * 4].copy_from_slice(&pixels[from..from + pw as usize * 4]);
            }
        }
        reference::write_png(
            &folder.join(format!("{name}-lado-a-lado.png")),
            (strip_w, ph),
            &strip,
        );
    }
}

/// A built-in Tema's look on the glass, as its CSS gives it: the tint over the Desfoque
/// (premultiplied, memory order [B, G, R, A]), the tone (luminance, strength and saturation, in
/// thousandths) and the rim.
struct Look {
    name: &'static str,
    tint: [u8; 4],
    tone: (u32, u32, u32),
    rim: u32,
}

const LOOKS: [Look; 2] = [
    Look {
        name: "escuro",
        tint: [28, 22, 19, 184],
        tone: (100, 800, 1250),
        rim: 400,
    },
    Look {
        name: "claro",
        tint: [193, 191, 190, 199],
        tone: (940, 800, 1000),
        rim: 800,
    },
];

/// A wallpaper of 3840x2160 shrunk to the monitor by averaging 3x3 pixels, as [B, G, R, A].
fn wallpaper(name: &str) -> Vec<[u8; 4]> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../koema-shell/wallpapers")
        .join(name);
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut image = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut image).unwrap();
    let channels = info.color_type.samples();
    let (out_w, out_h) = (OUTPUT_SIZE.0 as usize, OUTPUT_SIZE.1 as usize);
    let step = info.width as usize / out_w;
    (0..out_w * out_h)
        .map(|i| {
            let (x, y) = ((i % out_w) * step, (i / out_w) * step);
            let mut sum = [0u32; 3];
            for (dx, dy) in (0..step).flat_map(|dx| (0..step).map(move |dy| (dx, dy))) {
                let at = ((y + dy) * info.width as usize + x + dx) * channels;
                (0..3).for_each(|c| sum[c] += u32::from(image[at + c]));
            }
            let n = (step * step) as u32;
            [(sum[2] / n) as u8, (sum[1] / n) as u8, (sum[0] / n) as u8, 255]
        })
        .collect()
}

/// The whole monitor at `level`: the wallpaper, and over it the Barra (the bottom edge, 48 px,
/// no corners), the Ilha (a pill at the top, 420x40) and a Painel (300x400) over the middle of the
/// Plumagem, where its petals give the glass something to bend, each
/// as `look` says: tinted, with the glass and the tone. The surfaces have no text or icons.
fn monitor(level: Level, look: &Look, behind: &[[u8; 4]]) -> Vec<u8> {
    use zwlr_layer_surface_v1::Anchor;
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    koema_comp.state.quality = level;
    let (out_w, out_h) = OUTPUT_SIZE;
    let mut app = koema_comp.open_app(out_w, out_h);
    koema_comp.place(&app, 0, 0);
    let paint = |x: i32, y: i32| behind[(y * out_w + x) as usize];
    let buffer = app.client.painted_buffer(&app.shm, out_w, out_h, Some(paint));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);

    let mut shell = koema_comp.connect_shell();
    let shm: wl_shm::WlShm = shell.bind(1);
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(3);
    let compositor: wayland_client::protocol::wl_compositor::WlCompositor = shell.bind(6);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = shell.bind(4);
    let (bar_h, tint) = (48, look.tint);
    // (x, y, width, height, radius, shadow)
    let surfaces = [
        (0, out_h - bar_h, out_w, bar_h, 0, 0),
        (430, 8, 420, 40, 12, 350),
        (500, 140, 300, 400, 12, 350),
    ];
    let mut keep = Vec::new();
    for (x, y, width, height, radius, shadow) in surfaces {
        let surface = compositor.create_surface(&shell.qh, ());
        let layer = layer_shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Top,
            "koema-painel".into(),
            &shell.qh,
            (),
        );
        layer.set_anchor(Anchor::Top | Anchor::Left);
        layer.set_size(width as u32, height as u32);
        layer.set_margin(y, 0, 0, x);
        layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        surface.commit();
        koema_comp.roundtrip(&mut shell);
        let (serial, _, _) = *shell.events.layer_configures.last().expect("layer configure");
        layer.ack_configure(serial);
        let effects = manager.get_surface_effects(&surface, &shell.qh, ());
        effects.set_backdrop_tone(look.tone.0, look.tone.1, look.tone.2);
        effects.set_liquid_glass(
            0, 0, width, height, radius, PASSES, 1000, 24, look.rim, 1, 0xffffffff, shadow, 16, 0x000000ff,
        );
        let r = radius as i32;
        let tinted = move |px: i32, py: i32| {
            let (cx, cy) = (px.clamp(r, width - 1 - r), py.clamp(r, height - 1 - r));
            if (px - cx).pow(2) + (py - cy).pow(2) <= r * r {
                tint
            } else {
                [0; 4]
            }
        };
        surface.attach(
            Some(&shell.painted_buffer(&shm, width, height, Some(tinted))),
            0,
            0,
        );
        surface.commit();
        koema_comp.roundtrip(&mut shell);
        keep.push((surface, layer, effects));
    }
    render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer)
}

/// The Barra, the Ilha and a Painel in each built-in Tema over the two Plumagens at each Nível de
/// qualidade, as `<nivel>-<tema>-<papel>.png` in `KOEMA_PICTURES=<folder>`. Surfaces with the
/// Temas' tint, tone and glass, but no text or icons: the real Shell's own pictures are the ones in
/// its tests.
#[test]
#[ignore = "pictures for a human to look at: run it by hand"]
fn the_bar_the_ilha_and_a_painel_at_each_level_in_both_temas() {
    let Ok(folder) = std::env::var("KOEMA_PICTURES") else {
        panic!("KOEMA_PICTURES=<folder> says where the pictures go");
    };
    let folder = std::path::Path::new(&folder);
    std::fs::create_dir_all(folder).unwrap();
    for (papel, file) in [
        ("plumagem-clara", "koema-plumagem-claro-3840x2160.png"),
        ("plumagem-escura", "koema-plumagem-escuro-3840x2160.png"),
    ] {
        let behind = wallpaper(file);
        for look in &LOOKS {
            for (label, level) in [
                ("alto", Level::High),
                ("medio", Level::Medium),
                ("baixo", Level::Low),
            ] {
                let pixels = monitor(level, look, &behind);
                let name = format!("{label}-{}-{papel}.png", look.name);
                reference::write_png(
                    &folder.join(name),
                    (OUTPUT_SIZE.0 as u32, OUTPUT_SIZE.1 as u32),
                    &pixels,
                );
            }
        }
    }
}
