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

use koema_config::koema_comp::Level;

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

/// The luminosity and saturation of the blurred background, set before the surface's own tint is
/// drawn over it: the Desfoque's luminance is pulled toward a target, keeping the hue, and the
/// saturation is changed. Intensities are in thousandths, as the Protocolo Koema's request has
/// them. The default changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tone {
    /// The luminance the background is pulled toward, 0 black to 1000 white.
    pub luminance: u32,
    /// How far it goes there, 0 (not at all) to 1000 (all the way).
    pub strength: u32,
    /// The factor of the saturation: 1000 keeps it, 0 is grey, up to [`Tone::MAX_SATURATION`].
    pub saturation: u32,
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            luminance: 500,
            strength: 0,
            saturation: 1000,
        }
    }
}

impl Tone {
    /// The most the saturation is raised: 2 times.
    pub const MAX_SATURATION: u32 = 2000;

    /// The tone as asked for, held to what the compositor draws.
    pub fn held(self) -> Self {
        Self {
            luminance: self.luminance.min(1000),
            strength: self.strength.min(1000),
            saturation: self.saturation.min(Self::MAX_SATURATION),
        }
    }

    /// Whether the Desfoque is drawn as it is, untouched.
    pub fn is_neutral(self) -> bool {
        self.strength == 0 && self.saturation == 1000
    }

    /// `rgb`, 0 to 1 each, as the shader tones it (`TONE`, the same formulas): the luminance
    /// (Rec. 709 weights on the colour as stored) goes `strength` of the way to the target, the
    /// colour is scaled by the new luminance over the old one (so the hue is kept; near black, a
    /// softened scale and a grey, see [`NEARLY_BLACK`]) and, where that takes a channel past 1, brought back toward its grey just far enough to fit, which
    /// keeps the new luminance where cutting the channel would lower it and bend the hue; then
    /// its distance from its grey is scaled by the saturation and held between 0 and 1. A
    /// neutral tone gives `rgb` back exactly.
    pub fn apply(self, rgb: [f32; 3]) -> [f32; 3] {
        let tone = self.held();
        if tone.is_neutral() {
            return rgb;
        }
        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let (target, strength, saturation) = (
            tone.luminance as f32 / 1000.0,
            tone.strength as f32 / 1000.0,
            tone.saturation as f32 / 1000.0,
        );
        let before = luma(rgb);
        let pulled = before + (target - before) * strength;
        let gain = 1.0 + (pulled - before) / before.max(NEARLY_BLACK);
        let scaled = rgb.map(|c| (c * gain + (pulled - gain * before)).max(0.0));
        let top = scaled[0].max(scaled[1]).max(scaled[2]);
        let fitted = if top > 1.0 {
            let fit = (1.0 - pulled) / (top - pulled);
            scaled.map(|c| pulled + (c - pulled) * fit)
        } else {
            scaled
        };
        let grey = luma(fitted);
        fitted.map(|c| (grey + (c - grey) * saturation).clamp(0.0, 1.0))
    }

    /// The shader's `tone`: target, strength and saturation, each 0 to 1 (the last to 2).
    fn uniform(self) -> (f32, f32, f32, f32) {
        let tone = self.held();
        (
            tone.luminance as f32 / 1000.0,
            tone.strength as f32 / 1000.0,
            tone.saturation as f32 / 1000.0,
            0.0,
        )
    }
}

/// The luminance below which a colour is not scaled by the whole ratio of the new luminance to
/// its own: that ratio is unbounded at black, and with it the noise of a nearly black pixel would
/// be blown up and black would stay black while the next grey went to the target. Below it the
/// gain is softened and what it leaves short of the new luminance is made up by a grey, so the
/// luminance is the new one at every level and the result has no step. At or above it, the
/// gain is the plain ratio and nothing is added.
const NEARLY_BLACK: f32 = 0.1;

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

/// The Desfoque's tone, for [`Tone::apply`]'s formulas: `tone` is the target luminance, the
/// strength and the saturation. A neutral tone gives the colour back untouched, so the drawing
/// is the one without a tone.
const TONE: &str = r#"
uniform vec4 tone;
vec4 toned(vec4 color) {
    if (tone.y <= 0.0 && tone.z == 1.0) {
        return color;
    }
    // the picture behind is opaque; premultiplied all the same
    vec3 rgb = color.rgb / max(color.a, 0.0001);
    float luma = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    float pulled = mix(luma, tone.x, tone.y);
    // the plain ratio of the new luminance to the old one; softened near black, and the
    // luminance it leaves short made up by a grey (see NEARLY_BLACK in Rust): no step at black
    float gain = 1.0 + (pulled - luma) / max(luma, 0.1);
    rgb = max(rgb * gain + vec3(pulled - gain * luma), 0.0);
    float top = max(rgb.r, max(rgb.g, rgb.b));
    if (top > 1.0) {
        // a channel past 1: back toward the grey of the new luminance, just far enough to fit
        rgb = vec3(pulled) + (rgb - vec3(pulled)) * ((1.0 - pulled) / (top - pulled));
    }
    float grey = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    rgb = clamp(mix(vec3(grey), rgb, tone.z), 0.0, 1.0);
    return vec4(rgb * color.a, color.a);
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
    gl_FragColor = toned(fetch(v_coords)) * (alpha * coverage);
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
    gl_FragColor = toned(fetch(uv)) * (alpha * coverage);
}
"#;

/// The Vidro Líquido's light, in front of the surface: a ring of light `rim_width` wide at the
/// edge, stronger the more the edge faces `light`; and, for a thin ring, two more thin layers: a
/// sheen from the lit side that fades out by two fifths of the shape's extent along the light,
/// and a faint cool light on the far side. `rim` and `sheen` are premultiplied. Laid out in
/// logical pixels (`size`) and antialiased in the monitor's, as the frame's shadow. A pixel
/// shader's `v_coords` follow the element as the monitor is seen, so the light needs no turning.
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
uniform vec4 sheen;
uniform vec4 under;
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
    // how far from the lit side, 0 there and 1 on the far one, along the light
    float extent = abs(light.x) * half_size.x + abs(light.y) * half_size.y;
    float along = clamp((extent - dot(p, light)) / (2.0 * extent), 0.0, 1.0);
    float top = clamp(1.0 - along / 0.4, 0.0, 1.0);
    float bottom = clamp((along - 0.7) / 0.3, 0.0, 1.0);
    // lit as if the sides on the monitor's edge went on past it: no rim along them, and the
    // other sides' rim runs on to the edge
    p += (pushed.xy - pushed.zw) * 0.5;
    half_size += (pushed.xy + pushed.zw) * 0.5;
    vec2 q = abs(p) - (half_size - vec2(radius));
    float dist = rounded_box(p, half_size);
    vec2 g = max(q.x, q.y) > 0.0 ? max(q, 0.0) : (q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0));
    vec2 normal = normalize(g) * sign(p);
    float band = clamp(1.0 + dist / rim_width, 0.0, 1.0);
    float ring = band * max(dot(normal, light), 0.0);
    // the sheen and the cool light come in from the edge over two pixels, not on the ring
    float inner = clamp(-dist / 2.0, 0.0, 1.0);
    vec4 layers = rim * ring + (sheen * (top * top) + under * (bottom * bottom)) * inner;
    gl_FragColor = layers * (alpha * coverage);
}
"#;

/// The Vidro Líquido's shadow, in front of the glass and behind the surface: three layers of the
/// region `grow` smaller than the element on each side, each thrown a part of `offset` away
/// from the light and fading out over a part of `spread` (the nearest, the narrowest and
/// strongest), and nothing inside the region, so the glass shows as it is, nor inside `cut`
/// (left, top, right, bottom). In front of the glass, it is not captured into it.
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
    float l1 = 1.0 - clamp(rounded_box(p - offset * 0.4, half_size) / (spread * 0.35), 0.0, 1.0);
    float l2 = 1.0 - clamp(rounded_box(p - offset * 0.7, half_size) / (spread * 0.65), 0.0, 1.0);
    float l3 = 1.0 - clamp(rounded_box(p - offset, half_size) / spread, 0.0, 1.0);
    float fade = 0.45 * l1 * l1 + 0.33 * l2 * l2 + 0.22 * l3 * l3;
    vec2 at = p + size * 0.5;
    float uncut = any(lessThan(at, cut.xy)) || any(greaterThan(at, cut.zw)) ? 1.0 : 0.0;
    gl_FragColor = shadow * (fade * outside * uncut * alpha);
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
    /// `half_pixel` (2f) and `offset` (1f), the clip `region_size` (2f), `radius` (1f) and
    /// `tone` (4f), and the glass those of the clip and `band` (1f) and `refraction` (1f), the rim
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
            UniformName::new("tone", UniformType::_4f),
        ];
        let glass = [
            UniformName::new("region_size", UniformType::_2f),
            UniformName::new("radius", UniformType::_1f),
            UniformName::new("band", UniformType::_1f),
            UniformName::new("refraction", UniformType::_1f),
            UniformName::new("tone", UniformType::_4f),
        ];
        let rim = [
            UniformName::new("radius", UniformType::_1f),
            UniformName::new("rim_width", UniformType::_1f),
            UniformName::new("scale", UniformType::_1f),
            UniformName::new("rim", UniformType::_4f),
            UniformName::new("sheen", UniformType::_4f),
            UniformName::new("under", UniformType::_4f),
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
            clip: renderer.compile_custom_texture_shader(format!("{HEADER}{TONE}{CLIP}"), &clip)?,
            glass: renderer.compile_custom_texture_shader(format!("{HEADER}{TONE}{GLASS}"), &glass)?,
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
    tone: Tone,
    programs: BlurPrograms,
}

impl Blur {
    pub fn new(params: BlurParams, programs: BlurPrograms) -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            params,
            refraction: Refraction::default(),
            tone: Tone::default(),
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

    /// Changes the luminosity and saturation of what the Desfoque shows, or puts them back to
    /// neutral with the default; the next frame redraws the region.
    pub fn set_tone(&mut self, tone: Tone) {
        let tone = tone.held();
        if tone != self.tone {
            self.tone = tone;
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
            tone: self.tone,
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
    tone: Tone,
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
            Uniform::new("tone", self.tone.uniform()),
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

/// The sheen's strength as a share of the rim's, the cool light's, and the least a small shape
/// gets of either (as a share of what a large one does).
const SHEEN: f32 = 0.3;
const COOL_LIGHT: f32 = 0.2;
const SHEEN_MIN: f32 = 0.4;
/// The widest ring, in px, that goes with the sheen and the cool light.
const FINE_RIM: i32 = 2;
/// The colour of the cool light on the far side.
const COOL: (f32, f32, f32) = (0.6, 0.75, 1.0);

/// The size from which a shape gets all the Tema's glass, and the least a small one gets: a
/// panel is lit and shadowed as the Tema says, the Ilha by a third.
const FULL_SIZE: f32 = 120.0;
const SMALLEST: f32 = 0.3;

/// How much of the Tema's rim and shadow a shape of this size gets, from `SMALLEST` to 1: by
/// its shorter side.
pub fn proportion(size: Size<i32, Logical>) -> f32 {
    (size.w.min(size.h) as f32 / FULL_SIZE).clamp(SMALLEST, 1.0)
}

/// What a rim is drawn with, kept beside its element so it is drawn again only on a change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RimLook {
    pub corner_radius: i32,
    pub rim: u32,
    pub rim_width: i32,
    pub rim_color: u32,
    /// Towards the light, as the monitor is seen (`koema_config::koema_comp::Light::towards`).
    pub light: (f32, f32),
    pub scale: f64,
    /// Which sides, left, top, right and bottom, are on the monitor's edge: no rim there.
    pub on_edge: [bool; 4],
    /// How much of the Tema's glass the shape gets, by its size ([`proportion`]).
    pub proportion: f32,
    /// Which light this draws.
    pub part: Light,
}

/// The two elements of a glass's light: the ring goes in front of the surface; the sheen and the
/// cool light go behind it, over the glass and under the surface's own tint, so the surface's
/// text and icons are not lightened by them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    Ring,
    Layers,
}

impl RimLook {
    pub fn new(
        glass: &Glass,
        corner_radius: i32,
        light: (f32, f32),
        scale: f64,
        on_edge: [bool; 4],
        proportion: f32,
        part: Light,
    ) -> Self {
        Self {
            corner_radius,
            rim: glass.rim,
            rim_width: glass.rim_width,
            rim_color: glass.rim_color,
            light,
            scale,
            on_edge,
            proportion,
            part,
        }
    }

    /// Whether there is anything to draw.
    pub fn shows(&self) -> bool {
        let lit = self.rim > 0 && self.rim_width > 0 && self.rim_color & 0xff > 0;
        lit && (self.part == Light::Ring || self.layers(1.0).0 > 0.0)
    }

    /// The strength of the sheen and of the cool light, for a ring of strength `k`: a share of
    /// the ring's own, less on a small shape, and none when the rim is wider than a thin ring
    /// (that is the bevel, the ring alone).
    fn layers(&self, k: f32) -> (f32, f32) {
        if self.rim_width > FINE_RIM {
            return (0.0, 0.0);
        }
        let share = SHEEN_MIN + (1.0 - SHEEN_MIN) * self.proportion;
        (k * SHEEN * share, k * COOL_LIGHT * share)
    }

    fn uniforms(&self) -> Vec<Uniform<'static>> {
        let [r, g, b, a] = self.rim_color.to_be_bytes().map(|c| c as f32 / 255.0);
        let k = a * self.rim.min(1000) as f32 / 1000.0;
        let (sheen, cool) = self.layers(k);
        // each part draws its own light only
        let (k, sheen, cool) = match self.part {
            Light::Ring => (k, 0.0, 0.0),
            Light::Layers => (0.0, sheen, cool),
        };
        // pushed past its rim and its corner, a side and its corners light nothing on the monitor
        let push = (self.rim_width + self.corner_radius.max(0)) as f32;
        let [left, top, right, bottom] = self.on_edge.map(|on| if on { push } else { 0.0 });
        vec![
            Uniform::new("radius", self.corner_radius.max(0) as f32),
            Uniform::new("rim_width", self.rim_width as f32),
            Uniform::new("scale", self.scale as f32),
            Uniform::new("rim", (r * k, g * k, b * k, k)),
            Uniform::new("sheen", (r * sheen, g * sheen, b * sheen, sheen)),
            Uniform::new("under", (COOL.0 * cool, COOL.1 * cool, COOL.2 * cool, cool)),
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
    use super::{Glass, Light, RimLook, SPARE, Tone, keep_spare, proportion, take_spare};
    use smithay::utils::Size;

    /// A spread of colours: black, white, greys, the primaries, a pale and a dark blue-grey.
    const COLOURS: [[f32; 3]; 9] = [
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.5, 0.5, 0.5],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.9, 0.92, 0.96],
        [0.1, 0.12, 0.15],
        [0.8, 0.45, 0.2],
    ];

    fn luma([r, g, b]: [f32; 3]) -> f32 {
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    #[test]
    fn a_tone_with_no_strength_and_the_same_saturation_changes_nothing_whatever_its_target() {
        for luminance in [0, 120, 500, 1000] {
            let tone = Tone {
                luminance,
                strength: 0,
                saturation: 1000,
            };
            assert!(tone.is_neutral());
            for colour in COLOURS {
                assert_eq!(tone.apply(colour), colour, "target {luminance}");
            }
        }
        assert_eq!(Tone::default().apply([0.3, 0.4, 0.5]), [0.3, 0.4, 0.5]);
    }

    #[test]
    fn a_tone_pulls_the_luminance_toward_its_target_and_keeps_the_hue() {
        // a pale blue-grey (a light wallpaper, blurred) pulled toward a dark target
        let pale = [0.8, 0.85, 0.95];
        let tone = Tone {
            luminance: 120,
            strength: 750,
            saturation: 1000,
        };
        let dark = tone.apply(pale);
        let expected = luma(pale) + (0.12 - luma(pale)) * 0.75;
        assert!(
            (luma(dark) - expected).abs() < 1e-4,
            "{} vs {expected}",
            luma(dark)
        );
        // the same ratios between the channels: the hue is the pale one's
        assert!((dark[0] / dark[2] - pale[0] / pale[2]).abs() < 1e-4);
        assert!((dark[1] / dark[2] - pale[1] / pale[2]).abs() < 1e-4);
        // all the way, it has the target's luminance; none of the way, its own
        let all = Tone {
            strength: 1000,
            ..tone
        }
        .apply(pale);
        assert!((luma(all) - 0.12).abs() < 1e-4);
        // a deep blue pulled far up would pass 1 in blue: it fits by turning paler, at the
        // luminance it was pulled to, not by losing luminance to a cut channel
        let deep = [0.08, 0.12, 0.21];
        let bright = Tone {
            luminance: 920,
            strength: 800,
            saturation: 1000,
        }
        .apply(deep);
        let wanted = luma(deep) + (0.92 - luma(deep)) * 0.8;
        assert!(
            (luma(bright) - wanted).abs() < 1e-3,
            "{} vs {wanted}",
            luma(bright)
        );
        assert!(bright.iter().all(|c| (0.0..=1.0).contains(c)) && bright[2] > bright[0]);
        // a dark one is pulled up toward a light target
        let up = Tone {
            luminance: 920,
            strength: 600,
            saturation: 1000,
        }
        .apply([0.1, 0.12, 0.15]);
        assert!(luma(up) > 0.5, "{up:?}");
    }

    #[test]
    fn the_saturation_scales_the_distance_from_the_grey_and_the_result_stays_between_0_and_1() {
        let colour = [0.8, 0.45, 0.2];
        let grey = |saturation| {
            Tone {
                saturation,
                ..Tone::default()
            }
            .apply(colour)
        };
        let [r, g, b] = grey(0);
        assert!((r - g).abs() < 1e-5 && (g - b).abs() < 1e-5, "0 is grey");
        assert!((r - luma(colour)).abs() < 1e-5, "of the same luminance");
        let spread = |c: [f32; 3]| c[0] - c[2];
        assert!(spread(grey(1250)) > spread(colour), "above 1000 is more vivid");
        assert!(spread(grey(500)) < spread(colour), "below, less");
        for tone in [
            Tone {
                luminance: 1000,
                strength: 1000,
                saturation: 2000,
            },
            Tone {
                luminance: 0,
                strength: 1000,
                saturation: 2000,
            },
            Tone {
                luminance: 920,
                strength: 600,
                saturation: 1100,
            },
        ] {
            for colour in COLOURS {
                for c in tone.apply(colour) {
                    assert!((0.0..=1.0).contains(&c), "{tone:?} on {colour:?}: {c}");
                }
            }
        }
        // all the way, black and white both go to the target's grey
        let dark = Tone {
            luminance: 300,
            strength: 1000,
            saturation: 1000,
        };
        assert!((dark.apply([0.0; 3])[0] - 0.3).abs() < 1e-5);
        assert!((dark.apply([1.0; 3])[0] - 0.3).abs() < 1e-5);
    }

    #[test]
    fn a_tone_pulls_black_too_and_has_no_step_from_black_to_a_nearly_black() {
        // the light Tema's tone: black behind a light surface must not stay black while the next
        // grey goes to a light one
        let tone = Tone {
            luminance: 940,
            strength: 800,
            saturation: 1000,
        };
        let pulled = |v: f32| v + (0.94 - v) * 0.8;
        let grey = |i: u32| luma(tone.apply([i as f32 / 255.0; 3]));
        for i in 0..=255 {
            let want = pulled(i as f32 / 255.0);
            assert!(
                (grey(i) - want).abs() < 1e-3,
                "grey {i}: {} instead of {want}",
                grey(i)
            );
        }
        for i in 0..255 {
            assert!(
                (grey(i + 1) - grey(i)).abs() < 0.01,
                "a step between grey {i} and {}",
                i + 1
            );
        }
        // a nearly black colour is pulled to the same luminance, without its noise multiplied
        let noisy = tone.apply([0.0, 0.0, 2.0 / 255.0]);
        assert!((luma(noisy) - pulled(luma([0.0, 0.0, 2.0 / 255.0]))).abs() < 1e-3);
        assert!(noisy.iter().all(|c| (0.0..=1.0).contains(c)));
        let spread = noisy[2] - noisy[0];
        assert!(spread < 0.1, "a hue taken from noise is not blown up: {noisy:?}");
    }

    #[test]
    fn what_is_asked_is_held_to_what_is_drawn() {
        let held = Tone {
            luminance: 5000,
            strength: 9000,
            saturation: 9000,
        }
        .held();
        assert_eq!(
            held,
            Tone {
                luminance: 1000,
                strength: 1000,
                saturation: Tone::MAX_SATURATION
            }
        );
    }

    #[test]
    fn a_small_shape_gets_less_of_the_glass_than_a_panel() {
        let island = proportion(Size::from((420, 40)));
        let bar = proportion(Size::from((1280, 48)));
        let panel = proportion(Size::from((300, 400)));
        assert!(island < bar && bar < panel, "{island} {bar} {panel}");
        assert_eq!(panel, 1.0);
        assert!((super::SMALLEST..0.5).contains(&island));
        assert_eq!(proportion(Size::from((8, 8))), super::SMALLEST, "never nothing");
    }

    #[test]
    fn the_sheen_and_the_cool_light_come_with_a_thin_ring_and_less_on_a_small_shape() {
        let look = |width, proportion| {
            let glass = Glass {
                refraction: Default::default(),
                rim: 600,
                rim_width: width,
                rim_color: 0xffffffff,
                shadow: 0,
                shadow_size: 0,
                shadow_color: 0,
            };
            RimLook::new(
                &glass,
                12,
                (0.0, -1.0),
                1.0,
                [false; 4],
                proportion,
                Light::Layers,
            )
            .layers(0.6)
        };
        assert_eq!(
            look(3, 1.0),
            (0.0, 0.0),
            "a wide rim is the bevel: the ring alone"
        );
        let (panel, panel_cool) = look(1, 1.0);
        let (island, island_cool) = look(1, 0.3);
        assert!(panel > 0.0 && panel_cool > 0.0 && panel > panel_cool);
        assert!(island < panel && island_cool < panel_cool, "the Ilha's is weaker");
        assert!(island > 0.0, "but there");
        assert_eq!(
            look(1, 1.0).0 / 0.6,
            super::SHEEN,
            "at most a share of the ring's own light"
        );
    }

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
