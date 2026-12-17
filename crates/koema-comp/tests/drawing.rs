//! "Koema Comp sem tela" with "imagem renderizada": the compositor's own element list drawn by
//! Mesa's software EGL device, like tests/blur.rs; redraw only on change and frame callbacks.

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use koema_comp::{
    BTN_LEFT, BTN_RIGHT, State,
    blur::BlurPrograms,
    frame::TITLE_BAR_HEIGHT,
    render::{BackgroundEffects, CompileBlur},
};
use koema_config::koema_comp::Level;
use koema_protocol::client::{koema_effects_manager_v1, koema_surface_effects_v1};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ImportDma, Offscreen,
            damage::OutputDamageTracker,
            gles::{GlesError, GlesRenderer, GlesTexture},
        },
    },
    output::Output,
    reexports::calloop::EventLoop,
    utils::{Physical, Point, Rectangle, Size},
};
use wayland_client::protocol::{wl_compositor, wl_shm, wl_surface};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1;
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use common::{
    reference::{assert_matches_reference, max_channel_diff},
    *,
};

#[test]
fn the_bars_blur_is_drawn_behind_it_and_not_over_it_and_goes_away_with_it() {
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    let mut koema_comp = Headless::new();
    // a window covering the monitor, with 2-pixel black and white vertical stripes
    let mut app = koema_comp.open_app(1280, 720);
    koema_comp.place(&app, 0, 0);
    let stripes = |x: i32, _| if x % 4 < 2 { [255; 4] } else { [0, 0, 0, 255] };
    app.surface.attach(
        Some(&app.client.painted_buffer(&app.shm, 1280, 720, Some(stripes))),
        0,
        0,
    );
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    // the bar: transparent but for an opaque square at x 600..680, striped the other way
    let mut shell = koema_comp.connect_shell();
    let (bar, bar_effects) = open_bar_with_effects(&mut koema_comp, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    let square = |x: i32, _| match x {
        600..680 if x % 4 >= 2 => [255; 4],
        600..680 => [0, 0, 0, 255],
        _ => [0; 4],
    };
    bar.surface
        .attach(Some(&shell.painted_buffer(&shm, 1280, 48, Some(square))), 0, 0);
    bar_effects.set_blur(0, 0, 1280, 48, 0, 3);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);

    let blurred = render(&mut koema_comp, &mut effects, &mut renderer);
    bar_effects.unset_blur();
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    let sharp = render(&mut koema_comp, &mut effects, &mut renderer);

    let (white, black) = (100, 102); // x of a white and a black stripe, under the bar
    let in_bar = 700;
    assert_eq!(
        (red_at(&sharp, white, in_bar), red_at(&sharp, black, in_bar)),
        (255, 0)
    );
    for x in [white, black] {
        let grey = red_at(&blurred, x, in_bar);
        assert!(
            (96..=160).contains(&grey),
            "behind the bar, x {x}: {grey} is not blurred"
        );
    }
    assert_eq!(
        (red_at(&blurred, 640, in_bar), red_at(&blurred, 642, in_bar)),
        (0, 255),
        "the bar's own content, in front of the blur, is not blurred"
    );
    for x in [white, black] {
        assert_eq!(
            red_at(&blurred, x, 300),
            red_at(&sharp, x, 300),
            "above the bar the window stays sharp"
        );
    }

    bar_effects.set_blur(0, 0, 1280, 48, 0, 3);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    assert_eq!(render(&mut koema_comp, &mut effects, &mut renderer), blurred);
    bar_effects.set_blur(0, 0, 640, 48, 0, 3);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    let left_half = render(&mut koema_comp, &mut effects, &mut renderer);
    assert!((96..=160).contains(&red_at(&left_half, white, in_bar)));
    assert_eq!(
        (red_at(&left_half, 1000, in_bar), red_at(&left_half, 1002, in_bar)),
        (255, 0),
        "a changed region is drawn from the next frame on"
    );
    bar.layer.destroy();
    bar.surface.destroy();
    koema_comp.roundtrip(&mut shell);
    let gone = render(&mut koema_comp, &mut effects, &mut renderer);
    assert_eq!(
        (red_at(&gone, white, in_bar), red_at(&gone, black, in_bar)),
        (255, 0),
        "the blur goes away with the bar"
    );
}

// Redraw only on change: the redraw check Koema Comp's winit loop runs, on the compositor's own
// element list. Needs Mesa's software EGL device, like the tests above.

/// The monitor as the winit loop draws it: a swap chain of buffers kept across frames, with
/// buffer ages as EGL reports them, its damage tracker and the Efeitos de Fundo. With one
/// buffer its content is always the previous frame (age 1); with more, the next one to draw
/// holds an older frame and the tracker must also redraw what changed since then.
struct Screen {
    renderer: GlesRenderer,
    buffers: Vec<GlesTexture>,
    /// The number of the frame each buffer holds, counting presented frames from 1.
    holds: Vec<Option<usize>>,
    presented: usize,
    back: usize,
    damage_tracker: OutputDamageTracker,
    effects: BackgroundEffects,
    output: Output,
    /// What the last frame drawn redrew; a check that draws nothing leaves it.
    damage: Vec<Rectangle<i32, Physical>>,
}

impl Screen {
    fn new(koema_comp: &Headless, effects: BackgroundEffects) -> Self {
        Self::with_buffers(koema_comp, effects, 1)
    }

    fn with_buffers(koema_comp: &Headless, effects: BackgroundEffects, count: usize) -> Self {
        let mut renderer = software_renderer();
        let buffers = (0..count)
            .map(|_| {
                renderer
                    .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
                    .unwrap()
            })
            .collect();
        Self {
            renderer,
            buffers,
            holds: vec![None; count],
            presented: 0,
            back: 0,
            damage_tracker: OutputDamageTracker::from_output(&koema_comp.output),
            effects,
            output: koema_comp.output.clone(),
            damage: Vec::new(),
        }
    }

    /// Another monitor of `OUTPUT_SIZE`, with its own buffer, damage tracker and Efeitos de
    /// Fundo, as the winit loop keeps one of each per monitor.
    fn on(koema_comp: &Headless, output: &Output) -> Self {
        Self {
            damage_tracker: OutputDamageTracker::from_output(output),
            output: output.clone(),
            ..Self::new(koema_comp, BackgroundEffects::default())
        }
    }

    /// One redraw check, as on a winit redraw; true when a frame was drawn and presented. A
    /// change drawn although no redraw was queued would be one the winit loop never asks for:
    /// a stale image on the real screen.
    fn redraw(&mut self, koema_comp: &mut Headless) -> bool {
        let queued = koema_comp.state.redraw_queued_on(&self.output);
        let on_screen = (!queued && self.presented > 0).then(|| self.pixels());
        let age = self.holds[self.back].map_or(0, |frame| self.presented - frame + 1);
        let mut framebuffer = self.renderer.bind(&mut self.buffers[self.back]).unwrap();
        let damage = self
            .effects
            .draw(
                &mut koema_comp.state,
                &self.output,
                &mut self.renderer,
                &mut framebuffer,
                &mut self.damage_tracker,
                age,
            )
            .unwrap();
        drop(framebuffer);
        let drawn = damage.is_some();
        if let Some(damage) = damage {
            self.damage = damage;
        }
        assert!(!koema_comp.state.redraw_queued_on(&self.output));
        if drawn {
            self.presented += 1;
            self.holds[self.back] = Some(self.presented);
            self.back = (self.back + 1) % self.buffers.len();
            // with more buffers, a check may only bring an older one up to date
            if let Some(on_screen) = on_screen {
                assert!(
                    self.pixels() == on_screen,
                    "a change was drawn with no redraw queued"
                );
            }
        }
        drawn
    }

    /// What is on screen: the buffer presented last.
    fn pixels(&mut self) -> Vec<u8> {
        let front = (self.back + self.buffers.len() - 1) % self.buffers.len();
        let framebuffer = self.renderer.bind(&mut self.buffers[front]).unwrap();
        pixels(&mut self.renderer, &framebuffer)
    }
}

/// A striped window at (100, 100) with Koema Comp's frame, its corners, border and shadow partly
/// behind the shell's bar, which blurs what is behind it.
struct Scene {
    app: App,
    /// Windows opened later, kept open.
    others: Vec<App>,
    shell: TestClient,
    shell_shm: wl_shm::WlShm,
    bar: Bar,
    bar_effects: koema_surface_effects_v1::KoemaSurfaceEffectsV1,
}

fn stripes(x: i32, _: i32) -> [u8; 4] {
    if x % 4 < 2 { [255; 4] } else { [0, 0, 0, 255] }
}

fn blurred_scene(koema_comp: &mut Headless) -> Scene {
    scene_with(koema_comp, false)
}

/// [`blurred_scene`] with a Vidro Líquido on part of the bar instead of the Desfoque, its left
/// end over the window's left edge, which the glass bends sideways, a rim and a shadow, cut by
/// the monitor's bottom edge.
fn glass_scene(koema_comp: &mut Headless) -> Scene {
    scene_with(koema_comp, true)
}

fn scene_with(koema_comp: &mut Headless, glass: bool) -> Scene {
    let mut app = koema_comp.open_decorated_app(400, 700, None);
    koema_comp.place(&app, 100, 100);
    app.surface.attach(
        Some(&app.client.painted_buffer(&app.shm, 400, 700, Some(stripes))),
        0,
        0,
    );
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let mut shell = koema_comp.connect_shell();
    let (bar, bar_effects) = open_bar_with_effects(koema_comp, &mut shell);
    if glass {
        bar_effects.set_liquid_glass(
            90, 0, 1100, 48, 12, 1, 1000, 12, 750, 3, 0xffffffff, 600, 24, 0xff,
        );
    } else {
        bar_effects.set_blur(0, 0, 1280, 48, 12, 3);
    }
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    let shell_shm = shell.bind(1);
    Scene {
        app,
        others: Vec::new(),
        shell,
        shell_shm,
        bar,
        bar_effects,
    }
}

/// The part of `image` (OUTPUT_SIZE wide) inside a `width` x `height` monitor.
fn crop(image: &[u8], width: i32, height: i32) -> Vec<u8> {
    let row = OUTPUT_SIZE.0 as usize * 4;
    image
        .chunks(row)
        .take(height as usize)
        .flat_map(|line| &line[..width as usize * 4])
        .copied()
        .collect()
}

#[test]
fn a_static_screen_is_drawn_once_and_then_not_again_nor_its_blur_recaptured() {
    a_static_screen_is_drawn_once(blurred_scene);
}

#[test]
fn a_static_screen_with_a_glass_is_drawn_once_and_then_not_again() {
    a_static_screen_is_drawn_once(glass_scene);
}

fn a_static_screen_is_drawn_once(scene: fn(&mut Headless) -> Scene) {
    let mut koema_comp = Headless::new();
    let mut scene = scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());

    assert!(screen.redraw(&mut koema_comp), "the first frame is drawn");
    for _ in 0..3 {
        assert!(
            !screen.redraw(&mut koema_comp),
            "nothing changed, nothing is drawn"
        );
    }
    // clients talking to Koema Comp without changing anything queue a check, and draw nothing
    koema_comp.roundtrip(&mut scene.app.client);
    koema_comp.roundtrip(&mut scene.shell);
    assert!(koema_comp.state.redraw_queued);
    assert!(!screen.redraw(&mut koema_comp));
    let mut fresh = BackgroundEffects::default();
    let from_scratch = render(&mut koema_comp, &mut fresh, &mut screen.renderer);
    assert!(
        screen.pixels() == from_scratch,
        "the screen shows the current scene"
    );
}

/// Redraw checks until one draws nothing; returns the frames drawn. The checks after the
/// first are queued by a dispatch of client requests, as anything (a pointer motion, say)
/// may queue one.
fn redraw_until_still(screen: &mut Screen, koema_comp: &mut Headless) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    while screen.redraw(koema_comp) {
        frames.push(screen.pixels());
        assert!(frames.len() <= screen.buffers.len(), "Koema Comp keeps drawing");
        koema_comp.dispatch();
    }
    frames
}

#[test]
fn each_change_on_screen_draws_exactly_one_frame_and_leaves_no_stale_image() {
    check_each_change(1, blurred_scene);
}

#[test]
fn each_change_behind_or_on_a_glass_draws_exactly_one_frame_and_leaves_no_stale_image() {
    check_each_change(1, glass_scene);
}

/// A real swap chain hands back buffers holding older frames: then a change takes up to one
/// frame per buffer to reach them all, and none of those frames may show anything stale.
#[test]
fn with_two_or_three_buffers_a_change_is_drawn_into_each_once_and_nothing_stale_is_shown() {
    check_each_change(2, blurred_scene);
    check_each_change(3, blurred_scene);
}

fn check_each_change(buffers: usize, scene: fn(&mut Headless) -> Scene) {
    let mut koema_comp = Headless::new();
    let mut scene = scene(&mut koema_comp);
    let mut screen = Screen::with_buffers(&koema_comp, BackgroundEffects::default(), buffers);
    assert!(!redraw_until_still(&mut screen, &mut koema_comp).is_empty());
    let mut size = OUTPUT_SIZE;

    type Change = fn(&mut Headless, &mut Scene, &mut (i32, i32));
    let changes: [(&str, Change); 9] = [
        ("window commit", |koema_comp, scene, _| {
            let inverted = |x, y| stripes(x + 2, y);
            let buffer = scene
                .app
                .client
                .painted_buffer(&scene.app.shm, 400, 700, Some(inverted));
            scene.app.surface.attach(Some(&buffer), 0, 0);
            scene.app.surface.damage_buffer(0, 0, 400, 700);
            scene.app.surface.commit();
            koema_comp.roundtrip(&mut scene.app.client);
        }),
        ("layer-surface commit", |koema_comp, scene, _| {
            let square = |x: i32, _| if (600..680).contains(&x) { [255; 4] } else { [0; 4] };
            let buffer = scene
                .shell
                .painted_buffer(&scene.shell_shm, 1280, 48, Some(square));
            scene.bar.surface.attach(Some(&buffer), 0, 0);
            scene.bar.surface.damage_buffer(0, 0, 1280, 48);
            scene.bar.surface.commit();
            koema_comp.roundtrip(&mut scene.shell);
        }),
        ("Desfoque strength", |koema_comp, scene, _| {
            scene.bar_effects.set_blur(0, 0, 1280, 48, 12, 5);
            scene.bar.surface.commit();
            koema_comp.roundtrip(&mut scene.shell);
        }),
        ("Vidro Líquido", |koema_comp, scene, _| {
            scene
                .bar_effects
                .set_liquid_glass(90, 0, 1100, 48, 12, 2, 500, 12, 500, 2, 0xffffffff, 0, 0, 0);
            scene.bar.surface.commit();
            koema_comp.roundtrip(&mut scene.shell);
        }),
        ("window moved with the modifier", |koema_comp, _, _| {
            koema_comp.modifier_drag(BTN_LEFT, (200.0, 200.0), (330.0, 150.0));
        }),
        ("window resized with the modifier", |koema_comp, scene, _| {
            koema_comp.modifier_drag(BTN_RIGHT, (600.0, 600.0), (700.0, 650.0));
            koema_comp.sync(&mut [&mut scene.app]);
            let app = &mut scene.app;
            let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
            app.xdg_surface
                .ack_configure(*app.client.events.xdg_configures.last().unwrap());
            let buffer = app.client.painted_buffer(&app.shm, width, height, Some(stripes));
            app.surface.attach(Some(&buffer), 0, 0);
            app.surface.damage_buffer(0, 0, width, height);
            app.surface.commit();
            koema_comp.roundtrip(&mut app.client);
        }),
        ("monitor resized", |koema_comp, _, size| {
            *size = (1024, 600);
            let output = koema_comp.output.clone();
            koema_comp.state.resize_output(&output, (*size).into());
        }),
        ("focus moved to another window", |koema_comp, scene, _| {
            // the scene's window turns inactive: its border and buttons change
            scene.others.push(koema_comp.open_app(50, 50));
        }),
        ("window closed", |koema_comp, scene, _| {
            scene.app.decoration.as_ref().unwrap().destroy();
            scene.app.toplevel.destroy();
            scene.app.surface.destroy();
            koema_comp.roundtrip(&mut scene.app.client);
        }),
    ];
    for (change, apply) in changes {
        let before = screen.pixels();
        apply(&mut koema_comp, &mut scene, &mut size);
        assert!(koema_comp.state.redraw_queued, "{change}: a redraw is queued");
        let frames = redraw_until_still(&mut screen, &mut koema_comp);
        assert!(!frames.is_empty(), "{change}: a frame is drawn");
        if buffers == 1 {
            assert_eq!(frames.len(), 1, "{change}: and only one");
        }
        assert!(frames[0] != before, "{change}: the screen changed");
        let mut fresh = BackgroundEffects::default();
        let from_scratch = render(&mut koema_comp, &mut fresh, &mut screen.renderer);
        for (i, frame) in frames.iter().enumerate() {
            assert!(
                crop(frame, size.0, size.1) == crop(&from_scratch, size.0, size.1),
                "{change}, {buffers} buffers, frame {i}: the same as the scene drawn from scratch"
            );
        }
    }
}

/// One redraw check after `apply` draws one frame, a change, the same as the scene drawn from
/// scratch.
fn assert_one_fresh_frame(koema_comp: &mut Headless, screen: &mut Screen, change: &str) {
    let before = screen.pixels();
    assert!(koema_comp.state.redraw_queued, "{change}: a redraw is queued");
    let frames = redraw_until_still(screen, koema_comp);
    assert_eq!(frames.len(), 1, "{change}: one frame");
    assert!(frames[0] != before, "{change}: the screen changed");
    let from_scratch = render(
        koema_comp,
        &mut BackgroundEffects::default(),
        &mut screen.renderer,
    );
    assert!(
        frames[0] == from_scratch,
        "{change}: the same as the scene drawn from scratch"
    );
}

#[test]
fn the_rim_follows_its_surface_resized_in_the_same_frame_and_the_light_saved_in_the_file() {
    let mut koema_comp = Headless::new();
    let mut scene = glass_scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    assert!(!redraw_until_still(&mut screen, &mut koema_comp).is_empty());

    // the bar grows, and asks for the glass over its new height in the same commit
    scene.bar.layer.set_size(0, 60);
    scene.bar.surface.commit();
    koema_comp.roundtrip(&mut scene.shell);
    let (serial, width, height) = *scene.shell.events.layer_configures.last().unwrap();
    assert_eq!(height, 60);
    scene.bar.layer.ack_configure(serial);
    let buffer = scene.shell.shm_buffer(&scene.shell_shm, width as i32, 60);
    scene.bar.surface.attach(Some(&buffer), 0, 0);
    scene
        .bar_effects
        .set_liquid_glass(90, 0, 1100, 60, 12, 1, 1000, 12, 750, 3, 0xffffffff, 0, 0, 0);
    scene.bar.surface.commit();
    koema_comp.roundtrip(&mut scene.shell);
    assert_one_fresh_frame(&mut koema_comp, &mut screen, "bar resized");
    let lit_row = |image: &[u8], y: i32| red_at(image, 640, y);
    let (top, old_top) = (OUTPUT_SIZE.1 - 60, OUTPUT_SIZE.1 - 48);
    let mut unlit = BackgroundEffects::default();
    scene
        .bar_effects
        .set_liquid_glass(90, 0, 1100, 60, 12, 1, 1000, 12, 0, 0, 0, 0, 0, 0);
    scene.bar.surface.commit();
    koema_comp.roundtrip(&mut scene.shell);
    let without_rim = render(&mut koema_comp, &mut unlit, &mut screen.renderer);
    let shown = screen.pixels();
    assert!(
        lit_row(&shown, top) > lit_row(&without_rim, top),
        "the rim runs along the new top edge"
    );
    assert_eq!(
        lit_row(&shown, old_top),
        lit_row(&without_rim, old_top),
        "and no longer along the old one"
    );
    // back as the screen shows it
    scene
        .bar_effects
        .set_liquid_glass(90, 0, 1100, 60, 12, 1, 1000, 12, 750, 3, 0xffffffff, 0, 0, 0);
    scene.bar.surface.commit();
    koema_comp.roundtrip(&mut scene.shell);
    assert!(!screen.redraw(&mut koema_comp));

    koema_comp.configure("rim-light", "[effects]\nlight = \"bottom_right\"\n");
    assert_one_fresh_frame(&mut koema_comp, &mut screen, "light saved");
    koema_comp.configure("rim-light", "[effects]\nlight = \"bottom_right\"\n");
    assert!(
        !screen.redraw(&mut koema_comp),
        "saved again unchanged: nothing is drawn"
    );
}

/// The glass of [`glass_scene`]'s bar on the monitor.
fn bar_glass() -> Rectangle<i32, Physical> {
    Rectangle::new((90, OUTPUT_SIZE.1 - 48).into(), (1100, 48).into())
}

/// The scene's window repainted only in the 8x8 square at `at`, window-local, with that
/// square damaged.
fn repaint_square(koema_comp: &mut Headless, scene: &mut Scene, at: (i32, i32)) {
    let (sx, sy) = at;
    let square = move |x: i32, y: i32| {
        if (sx..sx + 8).contains(&x) && (sy..sy + 8).contains(&y) {
            [0, 0, 255, 255]
        } else {
            stripes(x, y)
        }
    };
    let app = &mut scene.app;
    let buffer = app.client.painted_buffer(&app.shm, 400, 700, Some(square));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(sx, sy, 8, 8);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

#[test]
fn a_change_under_the_glass_shadow_only_redraws_there_and_does_not_recapture_the_glass() {
    let mut koema_comp = Headless::new();
    let mut scene = glass_scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    assert!(!redraw_until_still(&mut screen, &mut koema_comp).is_empty());
    let glass = bar_glass();
    // the window's content, below its title bar
    let content = koema_comp.geometry(&scene.app).loc.y + TITLE_BAR_HEIGHT;
    // 12 px above the bar, under the shadow's top edge
    let above = (200, glass.loc.y - 12 - content);
    repaint_square(&mut koema_comp, &mut scene, above);
    assert_one_fresh_frame(&mut koema_comp, &mut screen, "under the shadow");
    let shadow = Rectangle::new(
        glass.loc - Point::from((24, 24)),
        glass.size + Size::from((48, 48)),
    );
    assert!(
        screen
            .damage
            .iter()
            .all(|d| shadow.contains_rect(*d) && !d.overlaps(glass)),
        "only under the shadow, the glass not captured again: {:?}",
        screen.damage
    );

    let under = (200, glass.loc.y + 12 - content);
    repaint_square(&mut koema_comp, &mut scene, under);
    assert_one_fresh_frame(&mut koema_comp, &mut screen, "under the glass");
    assert!(
        screen.damage.iter().any(|d| d.contains_rect(glass)),
        "the glass is captured again: {:?}",
        screen.damage
    );
}

#[test]
fn a_glass_shadow_past_the_monitors_edge_is_cut_there_and_keeps_its_shape() {
    let mut koema_comp = Headless::new();
    let mut scene = glass_scene(&mut koema_comp);
    let mut renderer = software_renderer();
    let shadowed = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    scene
        .bar_effects
        .set_liquid_glass(90, 0, 1100, 48, 12, 1, 1000, 12, 750, 3, 0xffffffff, 0, 0, 0);
    scene.bar.surface.commit();
    koema_comp.roundtrip(&mut scene.shell);
    let plain = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    if let Some(dir) = std::env::var_os("KOEMA_PICTURES") {
        let rows = OUTPUT_SIZE.0 as usize * 4 * 120;
        for (name, image) in [("bar-shadow", &shadowed), ("bar-shadow-without", &plain)] {
            let path = std::path::Path::new(&dir).join(format!("{name}.png"));
            common::reference::write_png(&path, (OUTPUT_SIZE.0 as u32, 120), &image[image.len() - rows..]);
        }
    }
    // right of the bar, from below its corner down to the monitor's last row: the shadow goes
    // on as if the monitor went on, its far corner only starting to round off at the edge;
    // one laid out anew on the monitor alone would fade out to nothing on the last row
    let glass = bar_glass();
    let right = glass.loc.x + glass.size.w;
    for x in [right + 2, right + 5] {
        let dark = |y| red_at(&plain, x, y) as i32 - red_at(&shadowed, x, y) as i32;
        let rows: Vec<i32> = (glass.loc.y + 20..OUTPUT_SIZE.1).map(dark).collect();
        assert!(rows[0] > 2, "x {x}: the shadow is there: {rows:?}");
        assert!(
            rows[..20].iter().all(|r| *r == rows[0]),
            "x {x}: straight along the bar: {rows:?}"
        );
        let last = rows[rows.len() - 1];
        assert!(
            last * 4 >= rows[0],
            "x {x}: and still there on the last row: {rows:?}"
        );
    }
}

/// Asks for a bar's Vidro Líquido over `x..x + width`: straight corners, no shadow, and a white
/// rim 3 px wide, or none.
fn set_bar_glass(
    koema_comp: &mut Headless,
    shell: &mut TestClient,
    bar: &Bar,
    effects: &BarEffects,
    x: i32,
    width: i32,
    rim: bool,
) {
    let (rim, rim_width) = if rim { (750, 3) } else { (0, 0) };
    effects.set_liquid_glass(
        x, 0, width, 48, 0, 1, 1000, 12, rim, rim_width, 0xffffffff, 0, 0, 0,
    );
    bar.surface.commit();
    koema_comp.roundtrip(shell);
}

type BarEffects = koema_surface_effects_v1::KoemaSurfaceEffectsV1;

/// The largest channel difference between `a` and `b` over `xs` and `ys`.
fn diff_in(a: &[u8], b: &[u8], xs: std::ops::Range<i32>, ys: std::ops::Range<i32>) -> u8 {
    let at = |x: i32, y: i32| ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
        .map(|(x, y)| max_channel_diff(&a[at(x, y)..at(x, y) + 4], &b[at(x, y)..at(x, y) + 4]))
        .max()
        .unwrap_or(0)
}

#[test]
fn a_glass_side_on_the_monitors_edge_has_no_rim_and_gets_it_back_away_from_the_edge() {
    let mut koema_comp = Headless::new();
    koema_comp.state.quality = Level::High;
    let mut scene = glass_scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    let (shell, bar, effects) = (&mut scene.shell, &scene.bar, &scene.bar_effects);
    set_bar_glass(&mut koema_comp, shell, bar, effects, 0, 1280, false);
    let unlit = render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut screen.renderer,
    );
    set_bar_glass(&mut koema_comp, shell, bar, effects, 0, 1280, true);
    assert!(!redraw_until_still(&mut screen, &mut koema_comp).is_empty());
    let lit = screen.pixels();
    // left of the scene's window, over Koema Comp's grey; the light is the default, top left
    let top = OUTPUT_SIZE.1 - 48;
    assert_eq!(
        diff_in(&lit, &unlit, 0..8, top + 3..OUTPUT_SIZE.1),
        0,
        "no rim down the side on the monitor's left edge"
    );
    for x in 0..90 {
        assert!(
            red_at(&lit, x, top) > red_at(&unlit, x, top) + 20,
            "the top rim runs on to the monitor's edge, x {x}"
        );
    }
    let corner: Vec<u8> = (top - 16..OUTPUT_SIZE.1)
        .flat_map(|y| {
            let i = (y * OUTPUT_SIZE.0 * 4) as usize;
            lit[i..i + 64 * 4].to_vec()
        })
        .collect();
    save_picture("rim-at-the-monitors-edge", (64, 64), &corner);
    assert_matches_reference("glass-rim-at-the-monitors-edge", (64, 64), &corner);

    set_bar_glass(&mut koema_comp, shell, bar, effects, 40, 1200, true);
    assert_one_fresh_frame(&mut koema_comp, &mut screen, "glass moved off the edge");
    let lit = screen.pixels();
    set_bar_glass(&mut koema_comp, shell, bar, effects, 40, 1200, false);
    let unlit = render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut screen.renderer,
    );
    for y in top + 3..OUTPUT_SIZE.1 {
        assert!(
            red_at(&lit, 40, y) > red_at(&unlit, 40, y) + 20,
            "off the edge the left side is lit again, y {y}"
        );
    }
}

#[test]
fn on_two_monitors_side_by_side_a_glass_side_on_the_divide_has_no_rim() {
    let mut koema_comp = Headless::new();
    koema_comp.state.quality = Level::High;
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let mut shell = koema_comp.connect_shell();
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(2);
    let bars = [0, 1].map(|n| {
        let output = shell.bind_output(n);
        let bar = open_bar_on(&mut koema_comp, &mut shell, Some(&output));
        let effects = manager.get_surface_effects(&bar.surface, &shell.qh, ());
        (bar, effects)
    });
    let mut left = Screen::new(&koema_comp, BackgroundEffects::default());
    let mut right = Screen::on(&koema_comp, &second);
    let mut draw = |koema_comp: &mut Headless, shell: &mut TestClient, rim: bool| {
        for (bar, effects) in &bars {
            set_bar_glass(koema_comp, shell, bar, effects, 0, 1280, rim);
        }
        redraw_until_still(&mut left, koema_comp);
        redraw_until_still(&mut right, koema_comp);
        [left.pixels(), right.pixels()]
    };
    let top = OUTPUT_SIZE.1 - 48;
    let mut sides = |koema_comp: &mut Headless, light: &str| {
        koema_comp.configure(
            &format!("divide-{light}"),
            &format!("[effects]\nlight = \"{light}\"\n"),
        );
        let [left_unlit, right_unlit] = draw(koema_comp, &mut shell, false);
        let [left_lit, right_lit] = draw(koema_comp, &mut shell, true);
        let end = OUTPUT_SIZE.0;
        (
            diff_in(&left_lit, &left_unlit, end - 8..end, top + 3..OUTPUT_SIZE.1),
            diff_in(&right_lit, &right_unlit, 0..8, top + 3..OUTPUT_SIZE.1),
            diff_in(&left_lit, &left_unlit, 0..end, top..top + 1),
        )
    };
    let (_, right_monitors_left_side, top_rim) = sides(&mut koema_comp, "top_left");
    assert_eq!(
        right_monitors_left_side, 0,
        "the right monitor's bar is unlit on the divide"
    );
    assert!(top_rim > 20, "the top stays lit");
    let (left_monitors_right_side, _, top_rim) = sides(&mut koema_comp, "top_right");
    assert_eq!(
        left_monitors_right_side, 0,
        "the left monitor's bar is unlit on the divide"
    );
    assert!(top_rim > 20, "the top stays lit");
}

#[test]
fn a_glass_shadow_is_not_drawn_over_another_glass_and_follows_it_when_it_changes() {
    let mut koema_comp = Headless::new();
    koema_comp.state.quality = Level::High;
    let mut shell = koema_comp.connect_shell();
    let (bar, bar_effects) = open_bar_with_effects(&mut koema_comp, &mut shell);
    set_bar_glass(&mut koema_comp, &mut shell, &bar, &bar_effects, 0, 1280, false);
    // a Painel right above the bar, 100 px from the monitor's left edge, its shadow falling on it
    let panel = open_panel(
        &mut koema_comp,
        &mut shell,
        zwlr_layer_shell_v1::Layer::Top,
        zwlr_layer_surface_v1::KeyboardInteractivity::None,
    );
    panel.layer.set_margin(0, 0, 0, 100);
    panel.surface.commit();
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(2);
    let panel_effects = manager.get_surface_effects(&panel.surface, &shell.qh, ());
    let (width, height) = (PANEL_SIZE.0 as i32, PANEL_SIZE.1 as i32);
    let shadow = |koema_comp: &mut Headless, shell: &mut TestClient, size: u32| {
        panel_effects.set_liquid_glass(0, 0, width, height, 12, 1, 0, 12, 0, 0, 0, 600, size, 0xff);
        panel.surface.commit();
        koema_comp.roundtrip(shell);
    };
    let mut renderer = software_renderer();
    shadow(&mut koema_comp, &mut shell, 0);
    let plain = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    shadow(&mut koema_comp, &mut shell, 24);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    assert!(!redraw_until_still(&mut screen, &mut koema_comp).is_empty());
    let shadowed = screen.pixels();

    let top = OUTPUT_SIZE.1 - 48;
    assert_eq!(
        diff_in(&shadowed, &plain, 0..OUTPUT_SIZE.0, top..OUTPUT_SIZE.1),
        0,
        "the bar's glass shows the same as without the Painel's shadow"
    );
    let dark =
        |plain: &[u8], shadowed: &[u8], x, y| red_at(plain, x, y) as i32 - red_at(shadowed, x, y) as i32;
    let right = 100 + width;
    assert!(
        dark(&plain, &shadowed, right + 4, top - 40) > 2,
        "right of the Painel the shadow is there"
    );
    assert!(dark(&plain, &shadowed, right + 4, top - 1) > 2, "down to the bar");

    // the bar's glass gives way under the Painel's left part: the shadow falls on the bar there
    set_bar_glass(&mut koema_comp, &mut shell, &bar, &bar_effects, 300, 980, false);
    assert_one_fresh_frame(&mut koema_comp, &mut screen, "the other glass changed");
    let shadowed = screen.pixels();
    shadow(&mut koema_comp, &mut shell, 0);
    let plain = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    assert!(
        dark(&plain, &shadowed, 200, top + 4) > 2,
        "on the bar where it has no glass, the shadow is there"
    );
    assert_eq!(
        diff_in(&shadowed, &plain, 300..OUTPUT_SIZE.0, top..OUTPUT_SIZE.1),
        0,
        "and not on its glass"
    );
}

/// Writes `image` as `<name>.png` into the folder `KOEMA_PICTURES` names, if it names one.
fn save_picture(name: &str, (width, height): (u32, u32), image: &[u8]) {
    if let Some(dir) = std::env::var_os("KOEMA_PICTURES") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        common::reference::write_png(&path, (width, height), image);
    }
}

/// Buffers da placa de vídeo: the scene's window draws into dmabufs instead, imported as the
/// winit glue imports them; the bar stays on shared memory.
#[test]
fn a_window_drawn_by_the_video_card_is_shown_blurred_behind_the_bar_and_redrawn_only_on_change() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    let mut importer = software_renderer();
    koema_comp
        .state
        .create_dmabuf_global(&screen.renderer, move |dmabuf| {
            importer.import_dmabuf(dmabuf, None).is_ok()
        });
    let mut scene = blurred_scene(&mut koema_comp);
    let app = &mut scene.app;
    let dmabuf: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 = app.client.bind(3);
    // inverted, so it differs from the shm stripes the scene's window showed before
    let inverted = app
        .client
        .dmabuf_buffer(&dmabuf, 400, 700, |x, y| stripes(x + 2, y));
    app.surface.attach(Some(&inverted), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 700);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);

    assert!(screen.redraw(&mut koema_comp));
    assert!(
        !screen.redraw(&mut koema_comp),
        "a static dmabuf is not drawn again"
    );
    let image = screen.pixels();
    let (white, black) = (200, 202); // x of a white and a black stripe of the scene's window
    assert_eq!(
        (red_at(&image, white, 300), red_at(&image, black, 300)),
        (0, 255),
        "the window shows its dmabuf, sharp above the bar"
    );
    for x in [white, black] {
        let grey = red_at(&image, x, 700);
        assert!(
            (96..=160).contains(&grey),
            "behind the bar, x {x}: {grey} is not blurred"
        );
    }

    let app = &mut scene.app;
    let buffer = app.client.dmabuf_buffer(&dmabuf, 400, 700, stripes);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 700);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let frames = redraw_until_still(&mut screen, &mut koema_comp);
    assert_eq!(frames.len(), 1, "a new dmabuf draws one frame");
    assert_eq!(
        (red_at(&frames[0], white, 300), red_at(&frames[0], black, 300)),
        (255, 0)
    );
    let from_scratch = render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut screen.renderer,
    );
    assert!(
        frames[0] == from_scratch,
        "the same as the scene drawn from scratch"
    );
}

/// Apps mark their content opaque, which lets the damage tracker skip what is behind it: the
/// rounded corners must still show what is behind them, here the bar's Desfoque.
#[test]
fn an_opaque_window_with_a_rounded_corner_behind_the_blurred_bar_leaves_nothing_stale() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    let mut shell = koema_comp.connect_shell();
    let (bar, bar_effects) = open_bar_with_effects(&mut koema_comp, &mut shell);
    bar_effects.set_blur(0, 0, 1280, 48, 12, 3);
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    // the window's bottom corners fall inside the bar, at y 700
    let (width, height) = (400, 700 - 400 - 32);
    let mut app = koema_comp.open_decorated_app(width, height, None);
    koema_comp.place(&app, 100, 400);
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let opaque = compositor.create_region(&app.client.qh, ());
    opaque.add(0, 0, width, height);
    app.surface.set_opaque_region(Some(&opaque));
    let mut paint = |koema_comp: &mut Headless, shift| {
        let buffer = app
            .client
            .painted_buffer(&app.shm, width, height, Some(|x, y| stripes(x + shift, y)));
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.damage_buffer(0, 0, width, height);
        app.surface.commit();
        koema_comp.roundtrip(&mut app.client);
    };
    paint(&mut koema_comp, 0);
    redraw_until_still(&mut screen, &mut koema_comp);

    for change in 0..2 {
        if change == 0 {
            paint(&mut koema_comp, 2);
        } else {
            koema_comp.modifier_drag(BTN_LEFT, (200.0, 500.0), (210.0, 497.0));
        }
        let frames = redraw_until_still(&mut screen, &mut koema_comp);
        assert_eq!(frames.len(), 1, "change {change}");
        let from_scratch = render(
            &mut koema_comp,
            &mut BackgroundEffects::default(),
            &mut screen.renderer,
        );
        assert!(
            frames[0] == from_scratch,
            "change {change}: the same as the scene drawn from scratch"
        );
    }
}

#[test]
fn pointer_motion_queues_a_check_that_draws_nothing_since_the_host_draws_the_pointer() {
    let mut koema_comp = Headless::new();
    let _scene = blurred_scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    assert!(screen.redraw(&mut koema_comp));

    koema_comp.motion(300.0, 300.0);
    assert!(koema_comp.state.redraw_queued);
    assert!(
        !screen.redraw(&mut koema_comp),
        "Koema Comp draws no pointer of its own"
    );
}

fn frame_callback(surface: &wl_surface::WlSurface, c: &TestClient) -> Arc<AtomicBool> {
    let done = Arc::new(AtomicBool::new(false));
    surface.frame(&c.qh, done.clone());
    done
}

#[test]
fn an_animating_app_gets_a_frame_callback_after_each_frame_it_draws() {
    let mut koema_comp = Headless::new();
    let mut scene = blurred_scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    assert!(screen.redraw(&mut koema_comp));
    let start = Instant::now();
    let output = koema_comp.output.clone();

    for frame in 0..5 {
        let done = frame_callback(&scene.app.surface, &scene.app.client);
        let pattern = move |x, y| stripes(x + frame, y);
        let buffer = scene
            .app
            .client
            .painted_buffer(&scene.app.shm, 400, 700, Some(pattern));
        scene.app.surface.attach(Some(&buffer), 0, 0);
        scene.app.surface.damage_buffer(0, 0, 400, 700);
        scene.app.surface.commit();
        koema_comp.roundtrip(&mut scene.app.client);
        assert!(
            !done.load(Ordering::SeqCst),
            "frame {frame}: not before it is drawn"
        );

        assert!(screen.redraw(&mut koema_comp), "frame {frame} is drawn");
        let now = start + Duration::from_millis(17 * frame as u64);
        assert_eq!(koema_comp.state.send_frame_callbacks(&output, true, now), None);
        koema_comp.roundtrip(&mut scene.app.client);
        assert!(
            done.load(Ordering::SeqCst),
            "frame {frame}: callback right after the frame"
        );
    }
}

#[test]
fn a_frame_that_changes_nothing_on_screen_gets_its_callback_one_refresh_later() {
    let mut koema_comp = Headless::new();
    let mut scene = blurred_scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    let output = koema_comp.output.clone();
    let start = Instant::now();
    assert!(screen.redraw(&mut koema_comp));
    assert_eq!(koema_comp.state.send_frame_callbacks(&output, true, start), None);

    // an app that asks for a frame callback without new content, as an occluded app or an
    // idle frame clock does
    let done = frame_callback(&scene.app.surface, &scene.app.client);
    scene.app.surface.commit();
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(!screen.redraw(&mut koema_comp), "nothing to draw");

    let refresh = Duration::from_nanos(16_666_666);
    let at = |ms| start + Duration::from_millis(ms);
    let due = koema_comp.state.send_frame_callbacks(&output, false, at(1));
    assert_eq!(
        due,
        Some(start + refresh),
        "held back until one refresh after the last ones"
    );
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(
        !done.load(Ordering::SeqCst),
        "no callback yet: client and Koema Comp must not spin"
    );
    assert_eq!(
        koema_comp.state.send_frame_callbacks(&output, false, at(5)),
        None,
        "a timer is already waiting for it"
    );
    assert_eq!(
        koema_comp
            .state
            .send_frame_callbacks(&output, false, start + refresh),
        None
    );
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(
        done.load(Ordering::SeqCst),
        "the callback arrives at the next refresh"
    );
}

#[test]
fn after_a_check_that_drew_nothing_the_event_loop_sends_the_held_back_callbacks() {
    let mut event_loop: EventLoop<State> = EventLoop::try_new().unwrap();
    let mut koema_comp = Headless::new();
    let mut scene = blurred_scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    let output = koema_comp.output.clone();
    // both checks happen at this instant, however late this thread runs
    let now = Instant::now();
    let done = frame_callback(&scene.app.surface, &scene.app.client);
    scene.app.surface.commit();
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(screen.redraw(&mut koema_comp));
    koema_comp
        .state
        .after_redraw_check(&event_loop.handle(), &output, true, now);
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(done.load(Ordering::SeqCst), "right after a drawn frame");

    let done = frame_callback(&scene.app.surface, &scene.app.client);
    scene.app.surface.commit();
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(!screen.redraw(&mut koema_comp), "nothing to draw");
    koema_comp
        .state
        .after_redraw_check(&event_loop.handle(), &output, false, now);
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(!done.load(Ordering::SeqCst), "held back");

    // once the next refresh is due, one turn of the loop that waits for nothing sends them
    std::thread::sleep(Duration::from_micros(16_666));
    event_loop
        .dispatch(Some(Duration::ZERO), &mut koema_comp.state)
        .unwrap();
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(
        done.load(Ordering::SeqCst),
        "sent by the loop's timer at the next refresh"
    );
}

/// A striped window and a bar with a Desfoque over it on each of two monitors.
fn two_blurred_monitors(koema_comp: &mut Headless) -> (Output, [App; 2], TestClient) {
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let mut shell = koema_comp.connect_shell();
    let apps = [0, 1].map(|n| {
        koema_comp.motion(1280.0 * n as f64 + 10.0, 10.0);
        let mut app = koema_comp.open_app(400, 700);
        let buffer = app.client.painted_buffer(&app.shm, 400, 700, Some(stripes));
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.commit();
        koema_comp.roundtrip(&mut app.client);

        let output = shell.bind_output(n);
        let bar = open_bar_on(koema_comp, &mut shell, Some(&output));
        let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(1);
        let effects = manager.get_surface_effects(&bar.surface, &shell.qh, ());
        effects.set_blur(0, 0, 1280, 48, 12, 3);
        bar.surface.commit();
        koema_comp.roundtrip(&mut shell);
        app
    });
    (second, apps, shell)
}

#[test]
fn each_monitor_is_drawn_on_its_own_and_a_change_on_one_does_not_redraw_the_other() {
    let mut koema_comp = Headless::new();
    let (second, [mut left, _right], _shell) = two_blurred_monitors(&mut koema_comp);
    let mut first_screen = Screen::new(&koema_comp, BackgroundEffects::default());
    let mut second_screen = Screen::on(&koema_comp, &second);

    assert!(first_screen.redraw(&mut koema_comp));
    assert!(
        koema_comp.state.redraw_queued_on(&second),
        "drawing one monitor leaves the other's check queued"
    );
    assert!(second_screen.redraw(&mut koema_comp));
    koema_comp.dispatch();
    assert!(
        !first_screen.redraw(&mut koema_comp),
        "a still screen draws nothing"
    );
    assert!(
        !second_screen.redraw(&mut koema_comp),
        "nor is its Desfoque recaptured"
    );

    let inverted = |x, y| stripes(x + 2, y);
    let buffer = left.client.painted_buffer(&left.shm, 400, 700, Some(inverted));
    left.surface.attach(Some(&buffer), 0, 0);
    left.surface.damage_buffer(0, 0, 400, 700);
    left.surface.commit();
    koema_comp.roundtrip(&mut left.client);
    assert!(first_screen.redraw(&mut koema_comp), "the change is drawn");
    assert!(
        !second_screen.redraw(&mut koema_comp),
        "the other monitor draws nothing"
    );
}

#[test]
fn each_monitor_sends_frame_callbacks_to_its_own_windows_at_its_own_pace() {
    let mut koema_comp = Headless::new();
    let first = koema_comp.output.clone();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let mut apps = [0, 1].map(|n| {
        koema_comp.motion(1280.0 * n as f64 + 10.0, 10.0);
        koema_comp.open_app(400, 300)
    });
    let [left_done, right_done] = apps.each_ref().map(|app| {
        let done = frame_callback(&app.surface, &app.client);
        app.surface.commit();
        done
    });
    let [left, right] = &mut apps;
    koema_comp.sync(&mut [left, right]);
    let start = Instant::now();

    assert_eq!(koema_comp.state.send_frame_callbacks(&first, true, start), None);
    koema_comp.sync(&mut [left, right]);
    assert!(left_done.load(Ordering::SeqCst));
    assert!(
        !right_done.load(Ordering::SeqCst),
        "the window on the other monitor waits for that monitor's frame"
    );

    let soon = start + Duration::from_millis(1);
    assert_eq!(
        koema_comp.state.send_frame_callbacks(&second, false, soon),
        None,
        "not held back by the other monitor's callbacks"
    );
    koema_comp.sync(&mut [left, right]);
    assert!(right_done.load(Ordering::SeqCst));
}

/// Behind the bar the window's stripes are still sharp: no Desfoque was drawn.
fn assert_sharp_behind_bar(image: &[u8]) {
    let in_bar = 700;
    let (a, b) = (red_at(image, 200, in_bar), red_at(image, 202, in_bar));
    assert_eq!(a.abs_diff(b), 255, "black and white stripes: {a} and {b}");
}

/// Runs a Koema Comp session whose Desfoque fails, with one buffer and again with three.
fn assert_screen_survives_failing_blur(compile: CompileBlur) {
    for buffers in [1, 3] {
        let mut koema_comp = Headless::new();
        let mut scene = blurred_scene(&mut koema_comp);
        let effects = BackgroundEffects::with_compiler(compile);
        let mut screen = Screen::with_buffers(&koema_comp, effects, buffers);
        let mut never_blurs = BackgroundEffects::with_compiler(never_compiles);
        let mut without_blur = |koema_comp: &mut Headless, screen: &mut Screen| {
            render(koema_comp, &mut never_blurs, &mut screen.renderer)
        };

        assert!(
            screen.redraw(&mut koema_comp),
            "the frame is drawn, without the Desfoque"
        );
        assert_sharp_behind_bar(&screen.pixels());
        assert!(
            screen.pixels() == without_blur(&mut koema_comp, &mut screen),
            "the failed frame is the scene without any Desfoque"
        );
        assert_eq!(
            blur_of(&koema_comp, &scene.shell, &scene.bar.surface),
            blur(0, 0, 1280, 48, 12, 3),
            "the protocol state stays recorded"
        );
        let expected = without_blur(&mut koema_comp, &mut screen);
        koema_comp.dispatch();
        for frame in redraw_until_still(&mut screen, &mut koema_comp) {
            assert!(
                frame == expected,
                "{buffers} buffers: older buffers brought up to date"
            );
        }

        // the Desfoque stays off, and everything else keeps working
        scene.bar_effects.set_blur(0, 0, 1280, 48, 12, 5);
        scene.bar.surface.commit();
        koema_comp.roundtrip(&mut scene.shell);
        koema_comp.modifier_drag(BTN_LEFT, (200.0, 200.0), (230.0, 200.0));
        let frames = redraw_until_still(&mut screen, &mut koema_comp);
        assert!(!frames.is_empty());
        let expected = without_blur(&mut koema_comp, &mut screen);
        for frame in frames {
            assert_sharp_behind_bar(&frame);
            assert!(frame == expected, "{buffers} buffers: nothing stale");
        }
        assert_eq!(
            blur_of(&koema_comp, &scene.shell, &scene.bar.surface),
            blur(0, 0, 1280, 48, 12, 5)
        );
    }
}

fn never_compiles(_: &mut GlesRenderer) -> Result<BlurPrograms, GlesError> {
    Err(GlesError::ShaderCompileError)
}

#[test]
fn a_blur_whose_shaders_do_not_compile_is_left_out_and_koema_comp_goes_on() {
    static TRIES: AtomicUsize = AtomicUsize::new(0);
    assert_screen_survives_failing_blur(|renderer| {
        TRIES.fetch_add(1, Ordering::SeqCst);
        renderer
            .compile_custom_texture_shader("this is not GLSL", &[])
            .map(|_| unreachable!("the shader compiled"))
    });
    assert_eq!(
        TRIES.load(Ordering::SeqCst),
        2,
        "tried, and the failure reported, once in each of the two sessions"
    );
}

#[test]
fn a_blur_that_fails_while_drawing_is_left_out_and_the_frame_drawn_without_it() {
    // valid shaders that declare none of the uniforms the Desfoque passes
    const PLAIN: &str = r#"//_DEFINES
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
void main() {
    gl_FragColor = texture2D(tex, v_coords) * alpha;
}
"#;
    static TRIES: AtomicUsize = AtomicUsize::new(0);
    assert_screen_survives_failing_blur(|renderer| {
        TRIES.fetch_add(1, Ordering::SeqCst);
        let rim = renderer.compile_custom_pixel_shader(
            "precision highp float;\nuniform float alpha;\nvoid main() { gl_FragColor = vec4(alpha); }",
            &[],
        )?;
        let mut plain = || renderer.compile_custom_texture_shader(PLAIN, &[]);
        Ok(BlurPrograms::new(
            plain()?,
            plain()?,
            plain()?,
            plain()?,
            rim.clone(),
            rim,
        ))
    });
    assert_eq!(
        TRIES.load(Ordering::SeqCst),
        2,
        "not tried again after it failed to draw, in each of the two sessions"
    );
}

// These pin Smithay's damage tracker (`damage_output_internal`'s
// `force_effect_redraw`, at the commit in Cargo.lock) and may flip on a Smithay update. Once an
// opaque area of the last frame is no longer covered, or an element of it is gone, all damage
// counts as behind every Desfoque, even what is drawn in front of it.

/// The scene's bar clear but for an 8x8 blue square at (`x`, 20), marked opaque if `opaque`,
/// with the old square at `old_x` and the new one damaged.
fn paint_square_on_bar(koema_comp: &mut Headless, scene: &mut Scene, old_x: i32, x: i32, opaque: bool) {
    let square = move |px: i32, py: i32| match (x..x + 8).contains(&px) && (20..28).contains(&py) {
        true => [255, 0, 0, 255],
        false => [0; 4],
    };
    let buffer = scene
        .shell
        .painted_buffer(&scene.shell_shm, 1280, 48, Some(square));
    let surface = &scene.bar.surface;
    if opaque {
        let compositor: wl_compositor::WlCompositor = scene.shell.bind(6);
        let region = compositor.create_region(&scene.shell.qh, ());
        region.add(x, 20, 8, 8);
        surface.set_opaque_region(Some(&region));
    }
    surface.attach(Some(&buffer), 0, 0);
    surface.damage_buffer(old_x, 20, 8, 8);
    surface.damage_buffer(x, 20, 8, 8);
    surface.commit();
    koema_comp.roundtrip(&mut scene.shell);
}

/// The bar's whole Desfoque region, which a frame that re-captures it redraws.
fn bar_region() -> Rectangle<i32, Physical> {
    Rectangle::new((0, OUTPUT_SIZE.1 - 48).into(), (1280, 48).into())
}

/// For each of six 10 px moves of a square on the blurred bar, whether its Desfoque was
/// captured again.
fn recaptures_as_a_square_moves_on_the_bar(opaque: bool) -> Vec<bool> {
    let mut koema_comp = Headless::new();
    let mut scene = blurred_scene(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    paint_square_on_bar(&mut koema_comp, &mut scene, 100, 100, opaque);
    assert!(!redraw_until_still(&mut screen, &mut koema_comp).is_empty());
    (1..=6)
        .map(|step| {
            let x = 100 + 10 * step;
            paint_square_on_bar(&mut koema_comp, &mut scene, x - 10, x, opaque);
            assert_one_fresh_frame(&mut koema_comp, &mut screen, &format!("move {step}"));
            screen.damage.iter().any(|d| d.contains_rect(bar_region()))
        })
        .collect()
}

#[test]
fn an_opaque_square_moving_in_front_of_the_desfoque_recaptures_it_every_other_frame() {
    assert_eq!(
        recaptures_as_a_square_moves_on_the_bar(false),
        [false; 6],
        "translucent: never"
    );
    // a re-capture drops the opaque areas in front of the Desfoque, so the next move uncovers
    // none; the first move follows the first frame, a re-capture
    assert_eq!(
        recaptures_as_a_square_moves_on_the_bar(true),
        [false, true, false, true, false, true]
    );
}

/// An opaque wallpaper on the whole monitor, on the Background layer.
fn open_opaque_wallpaper(koema_comp: &mut Headless, scene: &mut Scene) {
    use zwlr_layer_surface_v1::Anchor;
    let c = &mut scene.shell;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let background = zwlr_layer_shell_v1::Layer::Background;
    let layer = layer_shell.get_layer_surface(&surface, None, background, "wallpaper".into(), &c.qh, ());
    layer.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, width, height) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    let (width, height) = (width as i32, height as i32);
    let region = compositor.create_region(&c.qh, ());
    region.add(0, 0, width, height);
    surface.set_opaque_region(Some(&region));
    let grey = |_, _| [90, 90, 90, 255];
    let buffer = c.painted_buffer(&scene.shell_shm, width, height, Some(grey));
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
}

/// For each of four frames where a window far above the bar, marked opaque if `opaque`, is
/// dragged 10 px, and if `bar_changes` a translucent square on the bar moves too, whether the
/// bar's Desfoque was captured again; with an opaque wallpaper behind everything if `wallpaper`.
fn recaptures_as_a_window_far_from_the_bar_moves(
    opaque: bool,
    wallpaper: bool,
    bar_changes: bool,
) -> Vec<bool> {
    let mut koema_comp = Headless::new();
    let mut scene = blurred_scene(&mut koema_comp);
    if wallpaper {
        open_opaque_wallpaper(&mut koema_comp, &mut scene);
    }
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
    let mut app = koema_comp.open_app(200, 100);
    koema_comp.place(&app, 700, 100);
    if opaque {
        let compositor: wl_compositor::WlCompositor = app.client.bind(6);
        let region = compositor.create_region(&app.client.qh, ());
        region.add(0, 0, 200, 100);
        app.surface.set_opaque_region(Some(&region));
    }
    let buffer = app.client.painted_buffer(&app.shm, 200, 100, Some(stripes));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    scene.others.push(app);
    paint_square_on_bar(&mut koema_comp, &mut scene, 100, 100, false);
    assert!(!redraw_until_still(&mut screen, &mut koema_comp).is_empty());
    (1..=4)
        .map(|step| {
            let from = (750.0 + 10.0 * f64::from(step - 1), 150.0);
            koema_comp.modifier_drag(BTN_LEFT, from, (from.0 + 10.0, 150.0));
            if bar_changes {
                let x = 100 + 10 * step;
                paint_square_on_bar(&mut koema_comp, &mut scene, x - 10, x, false);
            }
            assert_one_fresh_frame(&mut koema_comp, &mut screen, &format!("move {step}"));
            screen.damage.iter().any(|d| d.contains_rect(bar_region()))
        })
        .collect()
}

#[test]
fn an_opaque_window_moving_anywhere_recaptures_the_desfoque_when_the_bar_changes_in_that_frame() {
    assert_eq!(
        recaptures_as_a_window_far_from_the_bar_moves(true, false, false),
        [false; 4],
        "the bar unchanged: never"
    );
    assert_eq!(
        recaptures_as_a_window_far_from_the_bar_moves(false, false, true),
        [false; 4],
        "a translucent window: never"
    );
    assert_eq!(
        recaptures_as_a_window_far_from_the_bar_moves(true, false, true),
        [true; 4],
        "an opaque one, over nothing opaque: every frame"
    );
    assert_eq!(
        recaptures_as_a_window_far_from_the_bar_moves(true, true, true),
        [false; 4],
        "over an opaque wallpaper, what it uncovers stays covered: never"
    );
}

/// The app of `scene` acks what it was asked last and paints its stripes at that size.
fn repaint_stripes(koema_comp: &mut Headless, scene: &mut Scene) {
    let app = &mut scene.app;
    koema_comp.roundtrip(&mut app.client);
    app.xdg_surface
        .ack_configure(*app.client.events.xdg_configures.last().unwrap());
    let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
    let buffer = app.client.painted_buffer(&app.shm, width, height, Some(stripes));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

/// In an Área de Trabalho in Tiling, a window with the border of `[tiling]`
/// behind the bar's Desfoque is drawn with it and leaves it on, and a still screen draws
/// nothing more.
#[test]
fn a_tiling_border_behind_a_desfoque_leaves_it_on_and_a_still_screen_draws_nothing() {
    use smithay::input::keyboard::Keycode;
    let (key_t, key_f) = (Keycode::new(20 + 8), Keycode::new(33 + 8));
    let mut koema_comp = Headless::new();
    let mut scene = blurred_scene(&mut koema_comp);
    koema_comp.chord(&[KEY_LEFTALT, key_t]);
    repaint_stripes(&mut koema_comp, &mut scene);
    // floating back where it was, behind the bar, with the border of a floating window
    koema_comp.chord(&[KEY_LEFTALT, key_f]);
    repaint_stripes(&mut koema_comp, &mut scene);
    let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());

    assert!(screen.redraw(&mut koema_comp));
    let image = screen.pixels();
    // inside the border left of the window, at 100
    assert_eq!(
        &image[(300 * OUTPUT_SIZE.0 as usize + 99) * 4..][..4],
        [0xf5, 0xf5, 0xa5, 255]
    );
    let in_bar = 700;
    let (a, b) = (red_at(&image, 200, in_bar), red_at(&image, 202, in_bar));
    assert!(a.abs_diff(b) < 255, "the stripes blurred: {a} and {b}");
    for _ in 0..3 {
        assert!(
            !screen.redraw(&mut koema_comp),
            "nothing changed, nothing is drawn"
        );
    }
    koema_comp.roundtrip(&mut scene.app.client);
    assert!(!screen.redraw(&mut koema_comp));
}

/// The `picture` query: the next frame drawn is also saved as a PPM, with the same pixels. It
/// is how a person sees the screen of the real session.
#[test]
fn the_picture_query_saves_the_next_frame_drawn() {
    let mut koema_comp = Headless::new();
    // `--screen-pictures-for-all-apps`
    koema_comp.state.screen_pictures_for_all_apps = true;
    let _app = koema_comp.open_app(300, 200);
    let path = std::env::temp_dir().join(format!("koema-comp-picture-{}.ppm", std::process::id()));
    let request = serde_json::json!({"query": "picture", "path": path}).to_string();
    let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    assert!(String::from_utf8_lossy(&reply).contains("\"ok\""));

    let mut renderer = software_renderer();
    let image = render(&mut koema_comp, &mut Default::default(), &mut renderer);
    let saved = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let header = format!("P6\n{} {}\n255\n", OUTPUT_SIZE.0, OUTPUT_SIZE.1);
    assert!(saved.starts_with(header.as_bytes()));
    let rgb: Vec<u8> = image
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    assert!(saved[header.len()..] == rgb[..], "the same pixels as the frame");
}

/// Any program of the user can open the socket, so a session started without
/// `--screen-pictures-for-all-apps` (every installed one) refuses the `picture` query, says how
/// to turn it on, and writes nothing.
#[test]
fn the_picture_query_is_refused_unless_koema_comp_was_started_with_its_option() {
    let mut koema_comp = Headless::new();
    let _app = koema_comp.open_app(300, 200);
    let path = std::env::temp_dir().join(format!("koema-comp-picture-off-{}.ppm", std::process::id()));
    let request = serde_json::json!({"query": "picture", "path": path}).to_string();
    let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
    assert!(reply.get("ok").is_none(), "{reply}");
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("--screen-pictures-for-all-apps"),
        "{reply}"
    );
    assert!(koema_comp.state.picture_asked.is_none());

    let mut renderer = software_renderer();
    render(&mut koema_comp, &mut Default::default(), &mut renderer);
    assert!(!path.exists(), "nothing is saved");
}

/// Decided here: the windows of a layout end where the bar starts, so none
/// that shows through is behind the bar's Desfoque or Vidro Líquido, and what is seen through
/// one is the wallpaper as it is. With such a bar on screen, the focus passed to another window
/// draws one frame, the scene as drawn from scratch, and then nothing.
#[test]
fn windows_that_show_through_leave_the_bars_blur_and_glass_as_they_are() {
    use smithay::input::keyboard::Keycode;
    let (key_t, key_l) = (Keycode::new(20 + 8), Keycode::new(38 + 8));
    for (name, scene) in [
        ("blur", blurred_scene as fn(&mut Headless) -> Scene),
        ("glass", glass_scene),
    ] {
        let mut koema_comp = Headless::new();
        koema_comp.configure(
            &format!("see-through-under-{name}"),
            "[tiling]\ntransparent_unfocused = true\nunfocused_opacity = 60\n",
        );
        let mut scene = scene(&mut koema_comp);
        let mut other = koema_comp.open_decorated_app(400, 300, None);
        koema_comp.chord(&[KEY_LEFTALT, key_t]);
        for app in [&mut scene.app, &mut other] {
            koema_comp.roundtrip(&mut app.client);
            koema_comp.redraw_at_configured_size(app);
        }
        let bar_top = OUTPUT_SIZE.1 - BAR_HEIGHT as i32;
        for app in [&scene.app, &other] {
            let place = koema_comp.geometry(app);
            assert!(koema_comp.window(app).is_tiled(), "{name}");
            assert!(place.loc.y + place.size.h <= bar_top, "{name}: {place:?}");
        }
        let mut screen = Screen::new(&koema_comp, BackgroundEffects::default());
        assert!(!redraw_until_still(&mut screen, &mut koema_comp).is_empty());
        let before = screen.pixels();

        let had = koema_comp.window(&other);
        assert!(had.is_activated(), "{name}");
        koema_comp.chord(&[KEY_LEFTALT, key_l]);
        assert!(!had.is_activated(), "{name}: the focus on the other");
        assert_eq!(
            redraw_until_still(&mut screen, &mut koema_comp).len(),
            1,
            "{name}"
        );
        let fresh = render(
            &mut koema_comp,
            &mut BackgroundEffects::default(),
            &mut screen.renderer,
        );
        assert!(screen.pixels() == fresh, "{name}: as drawn from scratch");
        assert!(screen.pixels() != before, "{name}: the two windows changed");
        assert!(!screen.redraw(&mut koema_comp), "{name}: still");
    }
}
