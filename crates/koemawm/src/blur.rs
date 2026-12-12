//! Desfoque: the Efeito de Fundo that blurs what is drawn behind a rounded-rectangle region.
//! The Vidro Líquido's refraction is its last pass drawn by another shader: see [`Refraction`].
//! Its rim is an element of its own, drawn in front of the surface: see [`rim_element`]. So is
//! its shadow, between the surface and the glass: see [`shadow_element`].
//!
//! A dual-Kawase blur (the "dual filter" of M. Bjørge, ARM, SIGGRAPH 2015) run as a Smithay
//! framebuffer-effect render element. The damage tracker calls `capture_framebuffer` only when
//! something behind the region changed, so a static screen is neither redrawn nor re-captured.
//! Whatever is drawn in front of the element (earlier in the element list) is not blurred.
//!
//! Keep one [`Blur`] per region for as long as the region exists: its element `Id` and commit
//! counter must stay stable across frames for damage tracking to work.

use std::cell::RefCell;

use koema_config::koemawm::Level;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, BlitFrame, Frame, FrameContext, Offscreen, Renderer, Texture, TextureFilter,
            element::{Element, Id, Kind, RenderElement},
            gles::{
                GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, GlesTexture, Uniform,
                UniformName, UniformType, element::PixelShaderElement,
            },
            utils::CommitCounter,
        },
    },
    utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform, user_data::UserDataMap},
};

use crate::effects::Glass;

/// Strengths above this blur no further: each step halves the region once more.
pub const MAX_STRENGTH: u32 = 8;

/// The most passes the Desfoque gets at `level`, at least 1 so it is never turned off. The
/// built-in Temas ask for 3, so medium is one pass less than high for them. Measured on the
/// software renderer (measured by hand):
/// each pass works on a quarter of the one before, so dropping passes saves less than it seems.
pub fn max_passes(level: Level) -> u32 {
    match level {
        Level::High => MAX_STRENGTH,
        Level::Medium => 2,
        Level::Low => 1,
    }
}

/// What a Desfoque covers and how strongly it blurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlurParams {
    /// The region, in output-local logical coordinates (surface-local in the Protocolo Koema's
    /// surface state).
    pub region: Rectangle<i32, Logical>,
    /// Radius of the region's corners, in logical pixels.
    pub corner_radius: i32,
    /// 0 is no effect at all; each step doubles the blur radius, up to [`MAX_STRENGTH`].
    pub strength: u32,
}

/// The Vidro Líquido's bend of what is behind the region, near its edge: drawn in place of the
/// Desfoque's last pass, sampling the blurred capture inward along the edge's normal, so the
/// capture, the element and its damage stay those of the Desfoque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Refraction {
    /// Width of the band along the edge, in logical pixels. Drawn no wider than a corner radius
    /// above 0: past the corner's arc the edge's normal turns at once, a crease on the diagonal.
    /// Straight corners (radius 0) are all crease, a mitre, and take the band up to half the
    /// region's shorter side.
    pub width: i32,
    /// How far what is behind moves at the very edge, in thousandths of the band drawn; above
    /// 1000 counts as 1000. 0 bends nothing.
    pub intensity: u32,
}

/// The start of a texture shader: the variants Smithay compiles and `fetch`, which reads the
/// texture whatever its kind. The frame's corner clip uses it too.
pub(crate) const HEADER: &str = r#"//_DEFINES_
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
vec4 fetch(vec2 uv) {
    vec4 color = texture2D(tex, uv);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    return color;
}
"#;

const KAWASE_HEADER: &str = r#"
uniform vec2 half_pixel;
uniform float offset;
// Offscreen textures repeat at the edges; clamp so the region edge does not pull in the opposite side.
vec4 tap(vec2 uv) {
    return fetch(clamp(uv, half_pixel, vec2(1.0) - half_pixel));
}
"#;

const DOWN: &str = r#"
void main() {
    vec2 uv = v_coords;
    vec4 sum = tap(uv) * 4.0;
    sum += tap(uv - half_pixel * offset);
    sum += tap(uv + half_pixel * offset);
    sum += tap(uv + vec2(half_pixel.x, -half_pixel.y) * offset);
    sum += tap(uv - vec2(half_pixel.x, -half_pixel.y) * offset);
    gl_FragColor = (sum / 8.0) * alpha;
}
"#;

const UP: &str = r#"
void main() {
    vec2 uv = v_coords;
    vec4 sum = tap(uv + vec2(-half_pixel.x * 2.0, 0.0) * offset);
    sum += tap(uv + vec2(-half_pixel.x, half_pixel.y) * offset) * 2.0;
    sum += tap(uv + vec2(0.0, half_pixel.y * 2.0) * offset);
    sum += tap(uv + vec2(half_pixel.x, half_pixel.y) * offset) * 2.0;
    sum += tap(uv + vec2(half_pixel.x * 2.0, 0.0) * offset);
    sum += tap(uv + vec2(half_pixel.x, -half_pixel.y) * offset) * 2.0;
    sum += tap(uv + vec2(0.0, -half_pixel.y * 2.0) * offset);
    sum += tap(uv + vec2(-half_pixel.x, -half_pixel.y) * offset) * 2.0;
    gl_FragColor = (sum / 12.0) * alpha;
}
"#;

/// Draws the blurred texture clipped to a rounded rectangle, antialiased over one pixel.
const CLIP: &str = r#"
uniform vec2 region_size;
uniform float radius;
void main() {
    vec2 half_size = region_size * 0.5;
    vec2 q = abs(v_coords * region_size - half_size) - (half_size - vec2(radius));
    float dist = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
    float coverage = clamp(0.5 - dist, 0.0, 1.0);
    gl_FragColor = fetch(v_coords) * (alpha * coverage);
}
"#;

/// [`CLIP`] with the Vidro Líquido's refraction: in `band` pixels from the edge, what is behind
/// is read up to `refraction` pixels further in, along the edge's outward normal. Inward, so
/// every read stays inside the capture.
const GLASS: &str = r#"
uniform vec2 region_size;
uniform float radius;
uniform float band;
uniform float refraction;
void main() {
    // snapped to the texel's centre: the interpolated v_coords differ in the last bits with
    // how the damage cuts the element, and a part drawn again must match the rest
    vec2 texel = floor(v_coords * region_size) + 0.5;
    vec2 at = texel / region_size;
    vec2 half_size = region_size * 0.5;
    // whole and half pixels, exact in a float: a corner's diagonal ties the same way every time
    vec2 p = texel - half_size;
    vec2 q = abs(p) - (half_size - vec2(radius));
    float dist = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
    float coverage = clamp(0.5 - dist, 0.0, 1.0);
    // the distance's analytic gradient: GLSL ES 1.00 has no dFdx without an extension
    vec2 g = max(q.x, q.y) > 0.0 ? max(q, 0.0) : (q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0));
    vec2 normal = normalize(g) * sign(p);
    // 1 at the edge, 0 at `band` inside; a circular profile, steep at the edge as a convex rim
    float x = 1.0 - clamp(-dist / band, 0.0, 1.0);
    float bend = 1.0 - sqrt(1.0 - x * x);
    vec2 half_texel = 0.5 / region_size;
    vec2 uv = clamp(at - normal * (refraction * bend) / region_size, half_texel, vec2(1.0) - half_texel);
    gl_FragColor = fetch(uv) * (alpha * coverage);
}
"#;

/// The Vidro Líquido's rim, in front of the surface: `rim` (premultiplied) fading in over
/// `rim_width` from the edge, as much as the edge faces `light`. Laid out in logical pixels
/// (`size`) and antialiased in the monitor's, as the frame's shadow. A pixel shader's
/// `v_coords` follow the element as the monitor is seen, so the light needs no turning.
const RIM: &str = r#"
precision highp float;
varying vec2 v_coords;
uniform vec2 size;
uniform float alpha;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform float radius;
uniform float rim_width;
uniform float scale;
uniform vec4 rim;
uniform vec2 light;
uniform vec4 pushed;
float rounded_box(vec2 p, vec2 half_size) {
    vec2 q = abs(p) - (half_size - vec2(radius));
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}
void main() {
    vec2 half_size = size * 0.5;
    // snapped to the pixel's centre, as the shadow: a rim that moves is drawn again in parts
    vec2 p = (floor(v_coords * size * scale) + 0.5) / scale - half_size;
    float coverage = clamp(0.5 - rounded_box(p, half_size) * scale, 0.0, 1.0);
    // lit as if the sides on the monitor's edge went on past it: no rim along them, and the
    // other sides' rim runs on to the edge
    p += (pushed.xy - pushed.zw) * 0.5;
    half_size += (pushed.xy + pushed.zw) * 0.5;
    vec2 q = abs(p) - (half_size - vec2(radius));
    float dist = rounded_box(p, half_size);
    vec2 g = max(q.x, q.y) > 0.0 ? max(q, 0.0) : (q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0));
    vec2 normal = normalize(g) * sign(p);
    float lit = clamp(1.0 + dist / rim_width, 0.0, 1.0) * max(dot(normal, light), 0.0);
    gl_FragColor = rim * (lit * alpha * coverage);
}
"#;

/// The Vidro Líquido's shadow, in front of the glass and behind the surface: the region
/// `grow` smaller than the element on each side, thrown `offset` away from the light, fading
/// out over `spread` (as the frame's shadow), and nothing inside the region, so the glass shows
/// as it is, nor inside `cut` (left, top, right, bottom). In front of the glass, it is not
/// captured into it.
const SHADOW: &str = r#"
precision highp float;
varying vec2 v_coords;
uniform vec2 size;
uniform float alpha;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform float radius;
uniform float grow;
uniform float spread;
uniform vec2 offset;
uniform float scale;
uniform vec4 shadow;
uniform vec4 cut;
float rounded_box(vec2 p, vec2 half_size) {
    vec2 q = abs(p) - (half_size - vec2(radius));
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}
void main() {
    vec2 half_size = size * 0.5 - vec2(grow);
    // snapped to the pixel's centre, as the glass: a part drawn again must match the rest
    vec2 p = (floor(v_coords * size * scale) + 0.5) / scale - size * 0.5;
    float outside = clamp(0.5 + rounded_box(p, half_size) * scale, 0.0, 1.0);
    float fade = 1.0 - clamp(rounded_box(p - offset, half_size) / spread, 0.0, 1.0);
    vec2 at = p + size * 0.5;
    float uncut = any(lessThan(at, cut.xy)) || any(greaterThan(at, cut.zw)) ? 1.0 : 0.0;
    gl_FragColor = shadow * (fade * fade * outside * uncut * alpha);
}
"#;

/// The Gênio (`animation::Genie`, the same formulas): drawn over the shape's box, each pixel
/// finds the row of the window's picture shown on its row and the point of that row under it.
/// `window` and `icon` are (left, top, right, bottom) in the box's pixels. Each pixel is the mean
/// of sixteen points in it, each mapped back on its own: the outline the picture's own edges make
/// once bent (the Moldura's line), not only the box's, is smoothed, and a squeezed row is averaged
/// over the texels it covers.
const GENIE: &str = r#"
uniform vec2 size;
uniform vec4 window;
uniform vec4 icon;
uniform float bend;
uniform float slide;
uniform vec2 half_texel;
vec2 shown_at(vec2 p) {
    float top = mix(window.y, icon.y, slide);
    float bottom = mix(window.w, icon.w, bend);
    float s = clamp((p.y - window.y) / (icon.y - window.y), 0.0, 1.0);
    float k = s * s * (3.0 - 2.0 * s) * bend;
    float left = mix(window.x, icon.x, k);
    float right = mix(window.z, icon.z, k);
    return vec2((p.x - left) / (right - left), (p.y - top) / (bottom - top));
}
void main() {
    // snapped to the pixel's centre, as the glass: a part drawn again must match the rest
    vec2 p = floor(v_coords * size) + 0.5;
    vec2 texels = 0.5 / half_texel;
    vec4 sum = vec4(0.0);
    for (int i = 0; i < 16; i++) {
        // each point on a column and a row of its own, none on the pixel's edges
        vec2 at = p + (vec2(float(i), mod(float(i) * 7.0, 16.0)) + 0.5) / 16.0 - 0.5;
        vec2 uv = shown_at(at);
        float inside = float(all(greaterThanEqual(uv, vec2(0.0))) && all(lessThan(uv, vec2(1.0))));
        // the whole texel under it: at rest, all of them read the pixel's own, as drawn plainly
        vec2 texel = (floor(clamp(uv, 0.0, 1.0) * texels) + 0.5) / texels;
        sum += fetch(min(texel, vec2(1.0) - half_texel)) * inside;
    }
    gl_FragColor = sum * (alpha / 16.0);
}
"#;

/// The Gênio's program: a texture shader with the uniforms `size` and `half_texel` (2f),
/// `window` and `icon` (4f), and `bend` and `slide` (1f).
pub fn compile_genie(renderer: &mut GlesRenderer) -> Result<GlesTexProgram, GlesError> {
    let uniforms = [
        UniformName::new("size", UniformType::_2f),
        UniformName::new("window", UniformType::_4f),
        UniformName::new("icon", UniformType::_4f),
        UniformName::new("bend", UniformType::_1f),
        UniformName::new("slide", UniformType::_1f),
        UniformName::new("half_texel", UniformType::_2f),
    ];
    renderer.compile_custom_texture_shader(format!("{HEADER}{GENIE}"), &uniforms)
}

/// The Desfoque shaders, and the Vidro Líquido's rim and shadow, compiled once per renderer.
#[derive(Debug, Clone)]
pub struct BlurPrograms {
    down: GlesTexProgram,
    up: GlesTexProgram,
    clip: GlesTexProgram,
    glass: GlesTexProgram,
    rim: GlesPixelProgram,
    shadow: GlesPixelProgram,
    spare: Spare,
}

impl BlurPrograms {
    /// Programs compiled elsewhere: the downsampling and upsampling passes get the uniforms
    /// `half_pixel` (2f) and `offset` (1f), the clip `region_size` (2f) and `radius` (1f), and
    /// the glass those of the clip and `band` (1f) and `refraction` (1f), the rim
    /// `radius`, `rim_width` and `scale` (1f), `rim` (4f) and `light` (2f), and the shadow
    /// `radius`, `grow`, `spread` and `scale` (1f), `offset` (2f) and `shadow` (4f).
    pub fn new(
        down: GlesTexProgram,
        up: GlesTexProgram,
        clip: GlesTexProgram,
        glass: GlesTexProgram,
        rim: GlesPixelProgram,
        shadow: GlesPixelProgram,
    ) -> Self {
        Self {
            down,
            up,
            clip,
            glass,
            rim,
            shadow,
            spare: Spare::default(),
        }
    }

    pub fn compile(renderer: &mut GlesRenderer) -> Result<Self, GlesError> {
        let kawase = [
            UniformName::new("half_pixel", UniformType::_2f),
            UniformName::new("offset", UniformType::_1f),
        ];
        let clip = [
            UniformName::new("region_size", UniformType::_2f),
            UniformName::new("radius", UniformType::_1f),
        ];
        let glass = [
            UniformName::new("region_size", UniformType::_2f),
            UniformName::new("radius", UniformType::_1f),
            UniformName::new("band", UniformType::_1f),
            UniformName::new("refraction", UniformType::_1f),
        ];
        let rim = [
            UniformName::new("radius", UniformType::_1f),
            UniformName::new("rim_width", UniformType::_1f),
            UniformName::new("scale", UniformType::_1f),
            UniformName::new("rim", UniformType::_4f),
            UniformName::new("light", UniformType::_2f),
            UniformName::new("pushed", UniformType::_4f),
        ];
        let shadow = [
            UniformName::new("radius", UniformType::_1f),
            UniformName::new("grow", UniformType::_1f),
            UniformName::new("spread", UniformType::_1f),
            UniformName::new("offset", UniformType::_2f),
            UniformName::new("scale", UniformType::_1f),
            UniformName::new("shadow", UniformType::_4f),
            UniformName::new("cut", UniformType::_4f),
        ];
        Ok(Self {
            down: renderer
                .compile_custom_texture_shader(format!("{HEADER}{KAWASE_HEADER}{DOWN}"), &kawase)?,
            up: renderer.compile_custom_texture_shader(format!("{HEADER}{KAWASE_HEADER}{UP}"), &kawase)?,
            clip: renderer.compile_custom_texture_shader(format!("{HEADER}{CLIP}"), &clip)?,
            glass: renderer.compile_custom_texture_shader(format!("{HEADER}{GLASS}"), &glass)?,
            rim: renderer.compile_custom_pixel_shader(RIM, &rim)?,
            shadow: renderer.compile_custom_pixel_shader(SHADOW, &shadow)?,
            spare: Spare::default(),
        })
    }
}

/// One Desfoque region that lives across frames.
#[derive(Debug)]
pub struct Blur {
    id: Id,
    commit: CommitCounter,
    params: BlurParams,
    refraction: Refraction,
    programs: BlurPrograms,
}

impl Blur {
    pub fn new(params: BlurParams, programs: BlurPrograms) -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            params,
            refraction: Refraction::default(),
            programs,
        }
    }

    pub fn params(&self) -> BlurParams {
        self.params
    }

    /// Changes region, radius or strength; the next frame re-captures and redraws the region.
    pub fn set_params(&mut self, params: BlurParams) {
        if params != self.params {
            self.params = params;
            self.commit.increment();
        }
    }

    /// Makes the Desfoque a Vidro Líquido's, or a plain one again with the default; the next
    /// frame redraws the region.
    pub fn set_refraction(&mut self, refraction: Refraction) {
        if refraction != self.refraction {
            self.refraction = refraction;
            self.commit.increment();
        }
    }

    /// The element to put in the render list, right in front of what it blurs, drawn at
    /// `alpha`: that of the picture of its surface. `None` when it neither blurs nor bends, or
    /// the region is outside the output: then nothing is drawn or captured.
    pub fn render_element(
        &self,
        output_size: Size<i32, Physical>,
        scale: f64,
        alpha: f64,
    ) -> Option<BlurElement> {
        let radius = self.params.corner_radius.max(0);
        let size = self.params.region.size;
        // with straight corners, no wider than half the region, where the two sides' bands meet
        let widest = if radius == 0 {
            size.w.min(size.h) / 2
        } else {
            radius
        };
        let band = self.refraction.width.clamp(0, widest) as f64 * scale;
        let refraction = band * self.refraction.intensity.min(1000) as f64 / 1000.0;
        if self.params.strength == 0 && refraction == 0.0 {
            return None;
        }
        let geometry = self
            .params
            .region
            .to_f64()
            .to_physical(scale)
            .to_i32_round()
            .intersection(Rectangle::from_size(output_size))?;
        Some(BlurElement {
            id: self.id.clone(),
            commit: self.commit,
            geometry,
            corner_radius: (self.params.corner_radius as f64 * scale) as f32,
            band: band as f32,
            refraction: refraction as f32,
            passes: self.params.strength.min(MAX_STRENGTH),
            offset: scale as f32,
            alpha: alpha as f32,
            programs: self.programs.clone(),
        })
    }
}

/// The render element of a [`Blur`] for one frame.
#[derive(Debug, Clone)]
pub struct BlurElement {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    corner_radius: f32,
    /// The [`Refraction`]'s band and how far it moves what is behind, in pixels; 0 draws the
    /// plain Desfoque.
    band: f32,
    refraction: f32,
    passes: u32,
    /// How far each pass samples, in pixels: the output's scale, so the Desfoque reaches as far
    /// in logical pixels on every monitor.
    offset: f32,
    alpha: f32,
    programs: BlurPrograms,
}

/// Per-element textures kept by the damage tracker between frames.
struct BlurCache {
    /// The region's size in the framebuffer, where it is turned by the output transform.
    size: Size<i32, Physical>,
    /// `levels[0]` holds the captured background, then the result; `levels[i]` is `size / 2^i`.
    levels: Vec<GlesTexture>,
    spare: Spare,
}

/// The textures of regions that changed size or went away, kept for the next region of their
/// size: on the NVIDIA driver, making and freeing them took 2.4 to 4.3 ms of a frame, each time
/// the bar's regions changed with a window opening, closing or restored.
type Spare = std::rc::Rc<RefCell<Vec<Vec<GlesTexture>>>>;

/// How many regions' textures are kept spare; the oldest go first.
const SPARE: usize = 8;

/// `levels` kept in `spare`, the oldest dropped when over [`SPARE`].
fn keep_spare<T>(spare: &mut Vec<T>, levels: T) {
    spare.push(levels);
    if spare.len() > SPARE {
        spare.remove(0);
    }
}

/// The newest of `spare` that `fits`, taken from it.
fn take_spare<T>(spare: &mut Vec<T>, fits: impl Fn(&T) -> bool) -> Option<T> {
    let index = spare.iter().rposition(fits)?;
    Some(spare.remove(index))
}

impl Drop for BlurCache {
    fn drop(&mut self) {
        keep_spare(&mut self.spare.borrow_mut(), std::mem::take(&mut self.levels));
    }
}

fn buffer_size(size: Size<i32, Physical>) -> Size<i32, Buffer> {
    (size.w, size.h).into()
}

impl Element for BlurElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(buffer_size(self.geometry.size).to_f64())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn is_framebuffer_effect(&self) -> bool {
        true
    }
}

impl RenderElement<GlesRenderer> for BlurElement {
    fn capture_framebuffer(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        let _timed = crate::animation::Timed::new(crate::animation::Part::BlurCapture);
        // The textures are in the framebuffer's orientation, so the copy below is pixel for
        // pixel under any output transform; `draw` turns them back.
        let source = frame
            .transformation()
            .transform_rect_in(dst, &frame.output_size());
        cache.insert_if_missing(|| RefCell::new(None::<BlurCache>));
        let mut slot = cache.get::<RefCell<Option<BlurCache>>>().unwrap().borrow_mut();
        let levels_needed = self.passes as usize + 1;
        let mut _new = None;
        if slot
            .as_ref()
            .is_none_or(|c| c.size != source.size || c.levels.len() != levels_needed)
        {
            // the old ones go to the spare ones first
            *slot = None;
            let spare = take_spare(
                &mut self.programs.spare.borrow_mut(),
                |levels: &Vec<GlesTexture>| {
                    levels.len() == levels_needed && levels[0].size() == buffer_size(source.size)
                },
            );
            let levels = match spare {
                Some(levels) => levels,
                None => {
                    _new = Some(crate::animation::Timed::new(crate::animation::Part::BlurNew));
                    let mut guard = frame.renderer();
                    let renderer: &mut GlesRenderer = guard.as_mut();
                    (0..levels_needed)
                        .map(|i| {
                            let size = Size::<i32, Physical>::from((
                                (source.size.w >> i).max(1),
                                (source.size.h >> i).max(1),
                            ));
                            Offscreen::<GlesTexture>::create_buffer(
                                renderer,
                                Fourcc::Abgr8888,
                                buffer_size(size),
                            )
                        })
                        .collect::<Result<_, _>>()?
                }
            };
            *slot = Some(BlurCache {
                size: source.size,
                levels,
                spare: self.programs.spare.clone(),
            });
        }
        let cache = slot.as_mut().unwrap();

        // 1. Copy what is already drawn behind the region.
        {
            let mut guard = frame.renderer();
            let mut target = guard.as_mut().bind(&mut cache.levels[0])?;
            drop(guard);
            let _ = frame.blit_to(
                &mut target,
                source,
                Rectangle::from_size(source.size),
                TextureFilter::Linear,
            )?;
        }

        // 2. Downsample down the pyramid, then upsample back to levels[0].
        let mut guard = frame.renderer();
        let renderer: &mut GlesRenderer = guard.as_mut();
        let mut pass = |renderer: &mut GlesRenderer, from: usize, to: usize, program: &GlesTexProgram| {
            let source = cache.levels[from].clone();
            let source_size = source.size();
            let target_size: Size<i32, Physical> =
                (cache.levels[to].size().w, cache.levels[to].size().h).into();
            let mut framebuffer = renderer.bind(&mut cache.levels[to])?;
            let mut pass_frame = renderer.render(&mut framebuffer, target_size, Transform::Normal)?;
            let target_rect = Rectangle::from_size(target_size);
            let half_pixel = (0.5 / source_size.w as f32, 0.5 / source_size.h as f32);
            pass_frame.render_texture_from_to(
                &source,
                Rectangle::from_size(source_size.to_f64()),
                target_rect,
                &[target_rect],
                &[],
                Transform::Normal,
                1.0,
                Some(program),
                &[
                    Uniform::new("half_pixel", half_pixel),
                    Uniform::new("offset", self.offset),
                ],
            )?;
            pass_frame.finish().map(|_| ())
        };
        for i in 0..self.passes as usize {
            pass(renderer, i, i + 1, &self.programs.down)?;
        }
        for i in (0..self.passes as usize).rev() {
            pass(renderer, i + 1, i, &self.programs.up)?;
        }
        Ok(())
    }

    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let _timed = crate::animation::Timed::new(crate::animation::Part::Blur);
        let Some(slot) = cache.and_then(|cache| cache.get::<RefCell<Option<BlurCache>>>()) else {
            return Ok(());
        };
        let slot = slot.borrow();
        let Some(cache) = slot.as_ref() else {
            return Ok(());
        };
        // the texture is in the framebuffer's orientation: undo the transform the frame applies
        let transform = frame.transformation().invert();
        let size = cache.size;
        let mut uniforms = vec![
            Uniform::new("region_size", (size.w as f32, size.h as f32)),
            Uniform::new("radius", self.corner_radius),
        ];
        let program = if self.refraction > 0.0 {
            uniforms.push(Uniform::new("band", self.band));
            uniforms.push(Uniform::new("refraction", self.refraction));
            &self.programs.glass
        } else {
            &self.programs.clip
        };
        frame.render_texture_from_to(
            &cache.levels[0],
            Rectangle::from_size(buffer_size(size).to_f64()),
            dst,
            damage,
            &[],
            transform,
            self.alpha,
            Some(program),
            &uniforms,
        )
    }
}

/// What a rim is drawn with, kept beside its element so it is drawn again only on a change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RimLook {
    pub corner_radius: i32,
    pub rim: u32,
    pub rim_width: i32,
    pub rim_color: u32,
    /// Towards the light, as the monitor is seen (`koema_config::koemawm::Light::towards`).
    pub light: (f32, f32),
    pub scale: f64,
    /// Which sides, left, top, right and bottom, are on the monitor's edge: no rim there.
    pub on_edge: [bool; 4],
}

impl RimLook {
    pub fn new(glass: &Glass, corner_radius: i32, light: (f32, f32), scale: f64, on_edge: [bool; 4]) -> Self {
        Self {
            corner_radius,
            rim: glass.rim,
            rim_width: glass.rim_width,
            rim_color: glass.rim_color,
            light,
            scale,
            on_edge,
        }
    }

    /// Whether there is anything to draw.
    pub fn shows(&self) -> bool {
        self.rim > 0 && self.rim_width > 0 && self.rim_color & 0xff > 0
    }

    fn uniforms(&self) -> Vec<Uniform<'static>> {
        let [r, g, b, a] = self.rim_color.to_be_bytes().map(|c| c as f32 / 255.0);
        let k = a * self.rim.min(1000) as f32 / 1000.0;
        // pushed past its rim and its corner, a side and its corners light nothing on the monitor
        let push = (self.rim_width + self.corner_radius.max(0)) as f32;
        let [left, top, right, bottom] = self.on_edge.map(|on| if on { push } else { 0.0 });
        vec![
            Uniform::new("radius", self.corner_radius.max(0) as f32),
            Uniform::new("rim_width", self.rim_width as f32),
            Uniform::new("scale", self.scale as f32),
            Uniform::new("rim", (r * k, g * k, b * k, k)),
            Uniform::new("light", self.light),
            Uniform::new("pushed", (left, top, right, bottom)),
        ]
    }
}

/// The rim of a Vidro Líquido over `region`, output-local, to go right in front of the surface
/// and behind its popups. `kept` is the one drawn last for this surface: it keeps its id and is
/// drawn again only when the region or the look changes.
pub fn rim_element(
    kept: Option<(PixelShaderElement, RimLook)>,
    programs: &BlurPrograms,
    region: Rectangle<i32, Logical>,
    look: RimLook,
) -> (PixelShaderElement, RimLook) {
    keep(kept, &programs.rim, region, look, RimLook::uniforms)
}

/// What a shadow is drawn with, kept beside its element as the [`RimLook`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowLook {
    pub corner_radius: i32,
    pub shadow: u32,
    pub shadow_size: i32,
    pub shadow_color: u32,
    /// Towards the light, as the monitor is seen; the shadow falls the other way.
    pub light: (f32, f32),
    pub scale: f64,
    /// Where the shadow is not drawn, from the region's top left corner.
    pub cut: Option<Rectangle<i32, Logical>>,
}

impl ShadowLook {
    pub fn new(
        glass: &Glass,
        corner_radius: i32,
        light: (f32, f32),
        scale: f64,
        cut: Option<Rectangle<i32, Logical>>,
    ) -> Self {
        Self {
            corner_radius,
            shadow: glass.shadow,
            shadow_size: glass.shadow_size,
            shadow_color: glass.shadow_color,
            light,
            scale,
            cut,
        }
    }

    /// Whether there is anything to draw.
    pub fn shows(&self) -> bool {
        self.shadow > 0 && self.shadow_size > 0 && self.shadow_color & 0xff > 0
    }

    fn uniforms(&self) -> Vec<Uniform<'static>> {
        let [r, g, b, a] = self.shadow_color.to_be_bytes().map(|c| c as f32 / 255.0);
        let k = a * self.shadow.min(1000) as f32 / 1000.0;
        let size = self.shadow_size as f32;
        // a third of the size thrown away from the light, the rest the soft edge: it fades
        // out within the size on the far side, and some of it shows on the lit side
        let throw = size / 3.0;
        let (x, y) = self.light;
        // from the element's corner, which is the region's grown by the size
        let cut = self.cut.map_or((0.0, 0.0, 0.0, 0.0), |cut| {
            let (left, top) = (cut.loc.x as f32 + size, cut.loc.y as f32 + size);
            (left, top, left + cut.size.w as f32, top + cut.size.h as f32)
        });
        vec![
            Uniform::new("radius", self.corner_radius.max(0) as f32),
            Uniform::new("grow", size),
            Uniform::new("spread", size - throw),
            Uniform::new("offset", (-x * throw, -y * throw)),
            Uniform::new("scale", self.scale as f32),
            Uniform::new("shadow", (r * k, g * k, b * k, k)),
            Uniform::new("cut", cut),
        ]
    }
}

/// The shadow of a Vidro Líquido over `region`, output-local, to go right behind the surface
/// and in front of the glass: over the region grown by the shadow's size, past the surface
/// when the region is at its edge. Kept as [`rim_element`]'s.
pub fn shadow_element(
    kept: Option<(PixelShaderElement, ShadowLook)>,
    programs: &BlurPrograms,
    region: Rectangle<i32, Logical>,
    look: ShadowLook,
) -> (PixelShaderElement, ShadowLook) {
    let grow = look.shadow_size;
    let area = Rectangle::new(
        region.loc - Point::from((grow, grow)),
        region.size + Size::from((2 * grow, 2 * grow)),
    );
    keep(kept, &programs.shadow, area, look, ShadowLook::uniforms)
}

/// `kept`, the element drawn last, moved to `area`, or a new one: it keeps its id and is
/// drawn again only when the area or the look changes.
fn keep<L: PartialEq>(
    kept: Option<(PixelShaderElement, L)>,
    program: &GlesPixelProgram,
    area: Rectangle<i32, Logical>,
    look: L,
    uniforms: fn(&L) -> Vec<Uniform<'static>>,
) -> (PixelShaderElement, L) {
    let Some((mut element, drawn)) = kept else {
        let element = PixelShaderElement::new(
            program.clone(),
            area,
            None,
            1.0,
            uniforms(&look),
            Kind::Unspecified,
        );
        return (element, look);
    };
    element.resize(area, None);
    // a new commit, so only on a change
    if drawn != look {
        element.update_uniforms(uniforms(&look));
    }
    (element, look)
}

#[cfg(test)]
mod tests {
    use super::{SPARE, keep_spare, take_spare};

    #[test]
    fn the_spare_textures_are_taken_newest_first_and_the_oldest_go_when_too_many() {
        let mut spare = Vec::new();
        for size in 0..SPARE + 2 {
            keep_spare(&mut spare, (size, "old"));
        }
        assert_eq!(spare.len(), SPARE);
        assert_eq!(
            take_spare(&mut spare, |kept| kept.0 == 1),
            None,
            "the oldest went"
        );
        keep_spare(&mut spare, (5, "new"));
        assert_eq!(take_spare(&mut spare, |kept| kept.0 == 5), Some((5, "new")));
        assert_eq!(take_spare(&mut spare, |kept| kept.0 == 5), Some((5, "old")));
        assert_eq!(take_spare(&mut spare, |kept| kept.0 == 5), None);
    }
}
