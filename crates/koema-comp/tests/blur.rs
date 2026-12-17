//! "Imagem renderizada": a fixed scene is rendered offscreen on Mesa's software rasterizer
//! (llvmpipe, through its EGL software device, so no display and no GPU) and read back.
//!
//! The scene is four solid 32x32 quadrants (top-left red, top-right green, bottom-left blue,
//! bottom-right magenta) on a 64x64 output, thin black vertical stripes over them, a Desfoque
//! region with rounded corners spanning all four quadrants, and a white square drawn in front
//! of part of the region.
//!
//! The reference image lives in `tests/images/`; see `common/reference.rs`.

mod common;

use koema_comp::blur::{Blur, BlurElement, BlurParams, BlurPrograms, Refraction, Tone};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ExportMem, Offscreen,
            damage::OutputDamageTracker,
            element::{Id, Kind, solid::SolidColorRenderElement},
            gles::{GlesRenderer, GlesTexture},
            utils::CommitCounter,
        },
    },
    utils::{Physical, Rectangle, Transform},
};

use common::{
    reference::{TOLERANCE, assert_matches_reference, max_channel_diff},
    software_renderer,
};

smithay::backend::renderer::element::render_elements! {
    Scene<=GlesRenderer>;
    Solid=SolidColorRenderElement,
    Blur=BlurElement,
}

const SIZE: i32 = 64;
const HALF: i32 = SIZE / 2;
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const MAGENTA: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const YELLOW: [f32; 4] = [1.0, 1.0, 0.0, 1.0];
const CYAN: [f32; 4] = [0.0, 1.0, 1.0, 1.0];
/// Thin black vertical stripes over the quadrants: sharp outside the region, grey inside,
/// which makes the region and its rounded corners visible.
const STRIPE_PERIOD: i32 = 4;
const STRIPE_WIDTH: i32 = 2;
/// Off-centre on purpose, so a flipped capture or draw lands on the wrong colours.
const REGION: (i32, i32, i32, i32) = (6, 18, 44, 30);
const RADIUS: i32 = 6;
const STRENGTH: u32 = 2;
/// The square in front of the region.
const FRONT: (i32, i32, i32, i32) = (36, 22, 10, 10);
fn rect(r: (i32, i32, i32, i32)) -> Rectangle<i32, Physical> {
    Rectangle::new((r.0, r.1).into(), (r.2, r.3).into())
}

fn params(strength: u32) -> BlurParams {
    let (x, y, w, h) = REGION;
    BlurParams {
        region: Rectangle::new((x, y).into(), (w, h).into()),
        corner_radius: RADIUS,
        strength,
    }
}

/// Elements whose Ids stay the same across frames, as the compositor's do.
struct Fixture {
    renderer: GlesRenderer,
    programs: BlurPrograms,
    quadrant_ids: [Id; 4],
    stripe_ids: [Id; (SIZE / STRIPE_PERIOD) as usize],
    front_id: Id,
    window_id: Id,
}

impl Fixture {
    fn new() -> Self {
        let mut renderer = software_renderer();
        let programs = BlurPrograms::compile(&mut renderer).expect("blur shaders compile");
        Self {
            renderer,
            programs,
            quadrant_ids: std::array::from_fn(|_| Id::new()),
            stripe_ids: std::array::from_fn(|_| Id::new()),
            front_id: Id::new(),
            window_id: Id::new(),
        }
    }

    fn blur(&self, strength: u32) -> Blur {
        Blur::new(params(strength), self.programs.clone())
    }

    /// A Vidro Líquido's Desfoque, which bends what is behind.
    fn glass(&self, strength: u32, refraction: Refraction) -> Blur {
        let mut glass = self.blur(strength);
        glass.set_refraction(refraction);
        glass
    }

    /// Front to back: the white square, the Desfoque (if any), the stripes, the quadrants.
    fn scene(&self, blur: Option<&Blur>, background: &Background) -> Vec<Scene> {
        let solid = |id: &Id, r, color, commit| -> Scene {
            SolidColorRenderElement::new(id.clone(), rect(r), commit, color, Kind::Unspecified).into()
        };
        let mut elements = vec![solid(&self.front_id, FRONT, WHITE, CommitCounter::default())];
        elements.extend(
            blur.and_then(|blur| blur.render_element((SIZE, SIZE).into(), 1.0, 1.0))
                .map(Scene::from),
        );
        elements.extend(
            background
                .window
                .map(|(x, y)| solid(&self.window_id, (x, y, 8, 8), YELLOW, CommitCounter::default())),
        );
        elements.extend(self.stripe_ids.iter().enumerate().map(|(i, id)| {
            let x = i as i32 * STRIPE_PERIOD;
            solid(id, (x, 0, STRIPE_WIDTH, SIZE), BLACK, CommitCounter::default())
        }));
        let quadrants = [
            (0, 0, RED, CommitCounter::default()),
            (HALF, 0, GREEN, CommitCounter::default()),
            (0, HALF, background.bottom_left, background.bottom_left_commit),
            (HALF, HALF, MAGENTA, CommitCounter::default()),
        ];
        elements.extend(
            quadrants
                .into_iter()
                .zip(&self.quadrant_ids)
                .map(|((x, y, color, commit), id)| solid(id, (x, y, HALF, HALF), color, commit)),
        );
        elements
    }
}

/// What lies behind the region; tests change it between frames.
#[derive(Clone)]
struct Background {
    bottom_left: [f32; 4],
    bottom_left_commit: CommitCounter,
    /// Top-left corner of a small yellow "window" behind the region, if any.
    window: Option<(i32, i32)>,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            bottom_left: BLUE,
            bottom_left_commit: CommitCounter::default(),
            window: None,
        }
    }
}

/// An offscreen output that keeps its buffer between frames (buffer age 1).
struct Output {
    texture: GlesTexture,
    tracker: OutputDamageTracker,
    transform: Transform,
    rendered: bool,
}

impl Output {
    fn new(renderer: &mut GlesRenderer, transform: Transform) -> Self {
        Self {
            texture: renderer
                .create_buffer(Fourcc::Abgr8888, (SIZE, SIZE).into())
                .unwrap(),
            tracker: OutputDamageTracker::new((SIZE, SIZE), 1.0, transform),
            transform,
            rendered: false,
        }
    }

    /// Renders a frame and returns its damage, `None` when nothing was redrawn.
    fn render(
        &mut self,
        renderer: &mut GlesRenderer,
        elements: &[Scene],
    ) -> Option<Vec<Rectangle<i32, Physical>>> {
        let age = if self.rendered { 1 } else { 0 };
        self.rendered = true;
        let mut framebuffer = renderer.bind(&mut self.texture).unwrap();
        let result = self
            .tracker
            .render_output(renderer, &mut framebuffer, age, elements, [0.0, 0.0, 0.0, 1.0])
            .expect("render_output");
        result.damage.cloned()
    }

    /// RGBA pixels, row 0 at the top of the scene whatever the output transform.
    fn pixels(&mut self, renderer: &mut GlesRenderer) -> Vec<u8> {
        let framebuffer = renderer.bind(&mut self.texture).unwrap();
        let mapping = renderer
            .copy_framebuffer(
                &framebuffer,
                Rectangle::from_size((SIZE, SIZE).into()),
                Fourcc::Abgr8888,
            )
            .unwrap();
        let framebuffer = renderer.map_texture(&mapping).unwrap();
        // each pixel of the scene from where the output transform put it in the framebuffer
        let size = (SIZE, SIZE).into();
        (0..SIZE)
            .flat_map(|y| (0..SIZE).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let at = self
                    .transform
                    .invert()
                    .transform_rect_in(
                        Rectangle::<i32, Physical>::new((x, y).into(), (1, 1).into()),
                        &size,
                    )
                    .loc;
                let i = ((at.y * SIZE + at.x) * 4) as usize;
                framebuffer[i..i + 4].to_vec()
            })
            .collect()
    }
}

/// Renders the scene from scratch into a fresh buffer.
fn render_fresh(
    fixture: &mut Fixture,
    blur: Option<&Blur>,
    background: &Background,
    transform: Transform,
) -> Vec<u8> {
    let elements = fixture.scene(blur, background);
    let mut output = Output::new(&mut fixture.renderer, transform);
    output.render(&mut fixture.renderer, &elements);
    output.pixels(&mut fixture.renderer)
}

fn px(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    image[i..i + 4].try_into().unwrap()
}

#[test]
fn blurred_region_matches_reference_image() {
    let mut fixture = Fixture::new();
    let blur = fixture.blur(STRENGTH);
    let image = render_fresh(
        &mut fixture,
        Some(&blur),
        &Background::default(),
        Transform::Normal,
    );
    assert_matches_reference("blur-region", (SIZE as u32, SIZE as u32), &image);
}

fn inside_rounded_region(x: i32, y: i32) -> bool {
    let (rx, ry, rw, rh) = REGION;
    // Pixel centres strictly inside the rounded rectangle, one pixel in from the antialiased edge.
    let (cx, cy) = (x as f64 + 0.5, y as f64 + 0.5);
    let r = RADIUS as f64;
    let nx = cx.clamp(rx as f64 + r, (rx + rw) as f64 - r);
    let ny = cy.clamp(ry as f64 + r, (ry + rh) as f64 - r);
    let inside_box = cx > rx as f64 + 1.0
        && cx < (rx + rw) as f64 - 1.0
        && cy > ry as f64 + 1.0
        && cy < (ry + rh) as f64 - 1.0;
    inside_box && ((cx - nx).powi(2) + (cy - ny).powi(2)).sqrt() < r - 1.0
}

fn inside(r: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

#[test]
fn only_what_is_behind_the_region_is_blurred() {
    let mut fixture = Fixture::new();
    let blur = fixture.blur(STRENGTH);
    let sharp = render_fresh(&mut fixture, None, &Background::default(), Transform::Normal);
    let blurred = render_fresh(
        &mut fixture,
        Some(&blur),
        &Background::default(),
        Transform::Normal,
    );
    for y in 0..SIZE {
        for x in 0..SIZE {
            // Outside the region, the rounded-off corners and the square in front stay sharp.
            if !inside(REGION, x, y) || inside(FRONT, x, y) || (x, y) == (REGION.0, REGION.1) {
                assert_eq!(
                    px(&blurred, x, y),
                    px(&sharp, x, y),
                    "({x},{y}) should be untouched"
                );
            }
        }
    }
    let (rx, ry, rw, rh) = REGION;
    // The quadrant boundaries inside the region are mixed...
    let boundary = px(&blurred, HALF, ry + 4);
    assert!(
        boundary[0] > 30 && boundary[1] > 30,
        "x boundary not blurred: {boundary:?}"
    );
    let boundary = px(&blurred, rx + 4, HALF);
    assert!(
        boundary[0] > 30 && boundary[2] > 30,
        "y boundary not blurred: {boundary:?}"
    );
    // ...while each corner of the region keeps the colour behind it, half darkened by the
    // stripes, so the capture is neither flipped nor shifted.
    let corners = [
        (rx + 8, ry + 3, [128, 0, 0]),
        (rx + rw - 3, ry + rh - 3, [128, 0, 128]),
        (rx + 3, ry + rh - 8, [0, 0, 128]),
    ];
    for (x, y, expected) in corners {
        assert!(inside_rounded_region(x, y));
        let got = px(&blurred, x, y);
        let diff = (0..3).map(|c| got[c].abs_diff(expected[c])).max().unwrap();
        assert!(diff < 64, "({x},{y}) should stay close to {expected:?}: {got:?}");
    }
    assert!(
        (0..SIZE).any(|y| (0..SIZE).any(|x| inside_rounded_region(x, y) && px(&blurred, x, y) != px(&sharp, x, y))),
        "nothing was blurred"
    );
}

#[test]
fn zero_strength_draws_exactly_the_scene_without_effect() {
    let mut fixture = Fixture::new();
    let blur = fixture.blur(0);
    let without = render_fresh(&mut fixture, None, &Background::default(), Transform::Normal);
    let zero = render_fresh(
        &mut fixture,
        Some(&blur),
        &Background::default(),
        Transform::Normal,
    );
    assert!(without == zero, "strength 0 changed the image");
}

#[test]
fn flipped_output_blurs_the_same_as_a_normal_one() {
    // The winit backend renders with Transform::Flipped180.
    let mut fixture = Fixture::new();
    let blur = fixture.blur(STRENGTH);
    let normal = render_fresh(
        &mut fixture,
        Some(&blur),
        &Background::default(),
        Transform::Normal,
    );
    let flipped = render_fresh(
        &mut fixture,
        Some(&blur),
        &Background::default(),
        Transform::Flipped180,
    );
    let diff = max_channel_diff(&normal, &flipped);
    assert!(diff <= TOLERANCE, "max channel difference {diff}");
}

/// The capture is copied in the framebuffer's orientation and the region is not square, so a
/// turned output that stretched or turned it would land the wrong colours in the region, and
/// the glass's band on the wrong edges.
#[test]
fn an_output_rotated_90_degrees_blurs_and_bends_the_same_as_a_normal_one() {
    let mut fixture = Fixture::new();
    let blur = fixture.blur(STRENGTH);
    let glass = fixture.glass(
        1,
        Refraction {
            width: RADIUS,
            intensity: 1000,
        },
    );
    let sharp = render_fresh(&mut fixture, None, &Background::default(), Transform::Normal);
    for (name, effect) in [("desfoque", &blur), ("vidro", &glass)] {
        let normal = render_fresh(
            &mut fixture,
            Some(effect),
            &Background::default(),
            Transform::Normal,
        );
        for transform in [Transform::_90, Transform::_270] {
            let upright = render_fresh(&mut fixture, None, &Background::default(), transform);
            assert!(upright == sharp, "{transform:?}: the scene is read back upright");
            let rotated = render_fresh(&mut fixture, Some(effect), &Background::default(), transform);
            let diff = max_channel_diff(&normal, &rotated);
            assert!(
                diff <= TOLERANCE,
                "{name}, {transform:?}: max channel difference {diff}"
            );
        }
    }
    let plain = fixture.blur(1);
    let blurred = render_fresh(
        &mut fixture,
        Some(&plain),
        &Background::default(),
        Transform::Normal,
    );
    let bent = render_fresh(
        &mut fixture,
        Some(&glass),
        &Background::default(),
        Transform::Normal,
    );
    assert!(
        max_channel_diff(&blurred, &bent) > 16,
        "the glass bends what is behind"
    );
}

#[test]
fn a_band_wider_than_the_corner_radius_is_drawn_as_wide_as_the_radius() {
    let mut fixture = Fixture::new();
    let [narrower, radius, wider] = [RADIUS - 2, RADIUS, 3 * RADIUS].map(|width| {
        let glass = fixture.glass(
            1,
            Refraction {
                width,
                intensity: 1000,
            },
        );
        render_fresh(
            &mut fixture,
            Some(&glass),
            &Background::default(),
            Transform::Normal,
        )
    });
    assert!(wider == radius, "cut to the radius");
    assert!(
        narrower != radius,
        "a band narrower than the radius is drawn as it is"
    );
}

#[test]
fn with_straight_corners_a_band_is_drawn_up_to_half_the_shorter_side() {
    let mut fixture = Fixture::new();
    let half = REGION.3 / 2;
    let [narrower, at_half, wider] = [half - 2, half, 3 * half].map(|width| {
        let mut glass = fixture.glass(
            1,
            Refraction {
                width,
                intensity: 1000,
            },
        );
        glass.set_params(BlurParams {
            corner_radius: 0,
            ..params(1)
        });
        render_fresh(
            &mut fixture,
            Some(&glass),
            &Background::default(),
            Transform::Normal,
        )
    });
    assert!(wider == at_half, "cut where the two sides' bands meet");
    assert!(narrower != at_half, "a narrower band is drawn as it is");
}

#[test]
fn static_scene_is_not_redrawn() {
    let mut fixture = Fixture::new();
    let blur = fixture.blur(STRENGTH);
    let mut output = Output::new(&mut fixture.renderer, Transform::Normal);
    let background = Background::default();
    let elements = fixture.scene(Some(&blur), &background);
    assert!(output.render(&mut fixture.renderer, &elements).is_some());
    for _ in 0..3 {
        let elements = fixture.scene(Some(&blur), &background);
        assert_eq!(output.render(&mut fixture.renderer, &elements), None);
    }
}

/// Renders `frames` one after the other into the same buffer, as a compositor does, and checks
/// the last one against the same scene rendered from scratch: any trail left by an earlier
/// frame shows up as a difference.
fn assert_incremental_matches_fresh(fixture: &mut Fixture, frames: &[(&Blur, Background)]) {
    let mut output = Output::new(&mut fixture.renderer, Transform::Normal);
    for (i, (blur, background)) in frames.iter().enumerate() {
        let elements = fixture.scene(Some(blur), background);
        let damage = output.render(&mut fixture.renderer, &elements);
        assert!(damage.is_some(), "frame {i} changed but was not redrawn");
    }
    let incremental = output.pixels(&mut fixture.renderer);
    let (blur, background) = frames.last().unwrap();
    let fresh = render_fresh(fixture, Some(blur), background, Transform::Normal);
    let diff = max_channel_diff(&incremental, &fresh);
    assert!(diff <= TOLERANCE, "max channel difference {diff}");
}

/// The Desfoque, and a Vidro Líquido whose bend shows (see the rotated output's test).
fn blur_and_glass(fixture: &Fixture) -> [Blur; 2] {
    let refraction = Refraction {
        width: RADIUS,
        intensity: 1000,
    };
    [fixture.blur(STRENGTH), fixture.glass(1, refraction)]
}

#[test]
fn moving_a_window_behind_the_region_updates_the_blur_without_trails() {
    let mut fixture = Fixture::new();
    let at = |x, y| Background {
        window: Some((x, y)),
        ..Background::default()
    };
    for blur in blur_and_glass(&fixture) {
        assert_incremental_matches_fresh(
            &mut fixture,
            &[
                (&blur, at(2, 14)),
                (&blur, at(10, 20)),
                (&blur, at(20, 30)),
                (&blur, at(52, 40)),
            ],
        );
    }
}

#[test]
fn updating_what_is_behind_the_region_updates_the_blur() {
    let mut fixture = Fixture::new();
    let mut commit = CommitCounter::default();
    commit.increment();
    let recoloured = Background {
        bottom_left: CYAN,
        bottom_left_commit: commit,
        ..Background::default()
    };
    for blur in blur_and_glass(&fixture) {
        assert_incremental_matches_fresh(
            &mut fixture,
            &[(&blur, Background::default()), (&blur, recoloured.clone())],
        );
    }
}

#[test]
fn a_glass_without_blur_bends_what_is_behind_and_leaves_the_centre_sharp() {
    let mut fixture = Fixture::new();
    let glass = fixture.glass(
        0,
        Refraction {
            width: RADIUS,
            intensity: 1000,
        },
    );
    let sharp = render_fresh(&mut fixture, None, &Background::default(), Transform::Normal);
    let bent = render_fresh(
        &mut fixture,
        Some(&glass),
        &Background::default(),
        Transform::Normal,
    );
    let (rx, ry, rw, rh) = REGION;
    let centre = (
        rx + RADIUS + 2,
        ry + RADIUS + 2,
        rw - 2 * RADIUS - 4,
        rh - 2 * RADIUS - 4,
    );
    let left_band = (rx + 1, ry + RADIUS, RADIUS - 2, rh - 2 * RADIUS);
    let pixels =
        |r: (i32, i32, i32, i32)| (r.1..r.1 + r.3).flat_map(move |y| (r.0..r.0 + r.2).map(move |x| (x, y)));
    for (x, y) in pixels(centre).filter(|&(x, y)| !inside(FRONT, x, y)) {
        assert_eq!(px(&bent, x, y), px(&sharp, x, y), "({x},{y}) is sharp");
    }
    assert!(
        pixels(left_band).any(|(x, y)| px(&bent, x, y) != px(&sharp, x, y)),
        "the band bends"
    );
}

#[test]
fn changing_the_strength_redraws_the_region() {
    let mut fixture = Fixture::new();
    let mut output = Output::new(&mut fixture.renderer, Transform::Normal);
    let mut blur = fixture.blur(STRENGTH);
    let elements = fixture.scene(Some(&blur), &Background::default());
    output.render(&mut fixture.renderer, &elements);
    blur.set_params(BlurParams {
        strength: STRENGTH + 2,
        ..blur.params()
    });
    let elements = fixture.scene(Some(&blur), &Background::default());
    assert!(output.render(&mut fixture.renderer, &elements).is_some());
    let incremental = output.pixels(&mut fixture.renderer);

    let stronger = fixture.blur(STRENGTH + 2);
    let fresh = render_fresh(
        &mut fixture,
        Some(&stronger),
        &Background::default(),
        Transform::Normal,
    );
    let weaker = fixture.blur(STRENGTH);
    let before = render_fresh(
        &mut fixture,
        Some(&weaker),
        &Background::default(),
        Transform::Normal,
    );
    assert!(max_channel_diff(&incremental, &fresh) <= TOLERANCE);
    assert!(
        max_channel_diff(&incremental, &before) > 16,
        "the new strength had no visible effect"
    );
}

#[test]
fn bending_what_is_behind_redraws_the_region_and_unbending_it_too() {
    let mut fixture = Fixture::new();
    let mut output = Output::new(&mut fixture.renderer, Transform::Normal);
    let mut blur = fixture.blur(1);
    let refraction = Refraction {
        width: RADIUS,
        intensity: 1000,
    };
    let plain = render_fresh(
        &mut fixture,
        Some(&blur),
        &Background::default(),
        Transform::Normal,
    );
    let glass = fixture.glass(1, refraction);
    let bent = render_fresh(
        &mut fixture,
        Some(&glass),
        &Background::default(),
        Transform::Normal,
    );
    let elements = fixture.scene(Some(&blur), &Background::default());
    output.render(&mut fixture.renderer, &elements);
    for (refraction, expected) in [(refraction, &bent), (Refraction::default(), &plain)] {
        blur.set_refraction(refraction);
        let elements = fixture.scene(Some(&blur), &Background::default());
        assert!(output.render(&mut fixture.renderer, &elements).is_some());
        let diff = max_channel_diff(&output.pixels(&mut fixture.renderer), expected);
        assert!(diff <= TOLERANCE, "{refraction:?}: max channel difference {diff}");
    }
}

/// A Desfoque of `strength` with `tone` over its background.
fn toned(fixture: &Fixture, strength: u32, refraction: Refraction, tone: Tone) -> Blur {
    let mut blur = fixture.glass(strength, refraction);
    blur.set_tone(tone);
    blur
}

/// The pixels of the region that are all Desfoque, away from its rounded corners and the white
/// square in front, plus a stretch of the band that bends along its left edge.
fn region_pixels() -> Vec<(i32, i32)> {
    let (rx, ry, rw, rh) = REGION;
    let centre = (
        rx + RADIUS + 2,
        ry + RADIUS + 2,
        rw - 2 * RADIUS - 4,
        rh - 2 * RADIUS - 4,
    );
    let left_band = (rx + 1, ry + RADIUS, RADIUS - 2, rh - 2 * RADIUS);
    [centre, left_band]
        .into_iter()
        .flat_map(|r| (r.1..r.1 + r.3).flat_map(move |y| (r.0..r.0 + r.2).map(move |x| (x, y))))
        .filter(|&(x, y)| !inside(FRONT, x, y))
        .collect()
}

/// `image` where the Desfoque is drawn with `tone` against `plain`, the same without it: every
/// pixel is the plain one put through [`Tone::apply`], to the rounding of 8 bits. Returns how many
/// pixels were looked at and how many are not the plain ones.
fn assert_toned(image: &[u8], plain: &[u8], tone: Tone) -> (usize, usize) {
    let (mut looked, mut changed) = (0, 0);
    for (x, y) in region_pixels() {
        let (before, after) = (px(plain, x, y), px(image, x, y));
        let want = tone.apply([0, 1, 2].map(|c| f32::from(before[c]) / 255.0));
        for c in 0..3 {
            assert!(
                (f32::from(after[c]) - want[c] * 255.0).abs() <= 2.0,
                "({x},{y}) channel {c}: {before:?} went to {after:?}, {tone:?} says {:?}",
                want.map(|v| v * 255.0)
            );
        }
        looked += 1;
        changed += usize::from(after[..3] != before[..3]);
    }
    (looked, changed)
}

#[test]
fn a_tone_pulls_the_blurred_background_toward_its_target_and_a_neutral_one_changes_no_pixel() {
    let mut fixture = Fixture::new();
    let background = Background::default();
    let alone = fixture.blur(STRENGTH);
    let plain = render_fresh(&mut fixture, Some(&alone), &background, Transform::Normal);

    // no strength and the saturation kept: the very same bytes, whatever the target
    for luminance in [0, 123, 1000] {
        let neutral = Tone {
            luminance,
            strength: 0,
            saturation: 1000,
        };
        let blur = toned(&fixture, STRENGTH, Refraction::default(), neutral);
        let image = render_fresh(&mut fixture, Some(&blur), &background, Transform::Normal);
        assert!(
            image == plain,
            "target {luminance}: bit for bit the Desfoque alone"
        );
    }

    let tone = Tone {
        luminance: 120,
        strength: 750,
        saturation: 1250,
    };
    let blur = toned(&fixture, STRENGTH, Refraction::default(), tone);
    let image = render_fresh(&mut fixture, Some(&blur), &background, Transform::Normal);
    let (looked, changed) = assert_toned(&image, &plain, tone);
    assert!(changed * 10 > looked * 9, "{changed} of {looked} pixels changed");
    // outside the region nothing is touched
    let (rx, ry, ..) = REGION;
    assert_eq!(px(&image, 1, 1), px(&plain, 1, 1));
    assert_eq!(px(&image, rx - 3, ry), px(&plain, rx - 3, ry));
}

#[test]
fn the_tone_is_applied_to_the_glass_that_bends_what_is_behind_too() {
    let mut fixture = Fixture::new();
    let background = Background::default();
    let refraction = Refraction {
        width: RADIUS,
        intensity: 1000,
    };
    let bent = fixture.glass(1, refraction);
    let plain = render_fresh(&mut fixture, Some(&bent), &background, Transform::Normal);
    let tone = Tone {
        luminance: 920,
        strength: 600,
        saturation: 1100,
    };
    let blur = toned(&fixture, 1, refraction, tone);
    let image = render_fresh(&mut fixture, Some(&blur), &background, Transform::Normal);
    let (looked, changed) = assert_toned(&image, &plain, tone);
    assert!(changed * 10 > looked * 9, "{changed} of {looked} pixels changed");
}

#[test]
fn changing_the_tone_redraws_the_region_and_putting_it_back_does_too() {
    let mut fixture = Fixture::new();
    let mut output = Output::new(&mut fixture.renderer, Transform::Normal);
    let mut blur = fixture.blur(STRENGTH);
    let plain = render_fresh(
        &mut fixture,
        Some(&blur),
        &Background::default(),
        Transform::Normal,
    );
    let elements = fixture.scene(Some(&blur), &Background::default());
    output.render(&mut fixture.renderer, &elements);
    let tone = Tone {
        luminance: 120,
        strength: 750,
        saturation: 1250,
    };
    for (tone, expected) in [(tone, None), (Tone::default(), Some(&plain))] {
        blur.set_tone(tone);
        let elements = fixture.scene(Some(&blur), &Background::default());
        assert!(
            output.render(&mut fixture.renderer, &elements).is_some(),
            "{tone:?}: redrawn"
        );
        let image = output.pixels(&mut fixture.renderer);
        match expected {
            Some(expected) => assert!(&image == expected, "back to the plain Desfoque"),
            None => {
                let (looked, changed) = assert_toned(&image, &plain, tone);
                assert!(changed * 10 > looked * 9);
            }
        }
    }
    // the same tone again changes nothing, so nothing is drawn
    blur.set_tone(Tone::default());
    let elements = fixture.scene(Some(&blur), &Background::default());
    assert!(output.render(&mut fixture.renderer, &elements).is_none());
}
