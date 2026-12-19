//! What Koema Comp draws on an output: layer surfaces and windows, front to back, each with its
//! Desfoque (asked for through the Protocolo Koema) right behind it.
//!
//! A frame is drawn only when something on the output changed: [`BackgroundEffects::draw`]
//! asks the damage tracker, and a check that finds no damage draws and presents nothing.

use std::{
    collections::HashMap,
    ffi::CStr,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use koema_config::koema_comp::{Level, Quality};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, Frame, Offscreen, Texture,
            damage::{Error as DamageError, OutputDamageTracker},
            element::{
                Element, Id, Kind, RenderElement,
                memory::MemoryRenderBufferRenderElement,
                solid::SolidColorRenderElement,
                surface::{
                    WaylandSurfaceRenderElement, WaylandSurfaceTexture, render_elements_from_surface_tree,
                },
                texture::{TextureRenderBuffer, TextureRenderElement},
                utils::{RelocateRenderElement, RescaleRenderElement},
            },
            gles::{
                GlesError, GlesFrame, GlesRenderer, GlesTarget, GlesTexProgram, GlesTexture, Uniform,
                element::PixelShaderElement, ffi,
            },
            utils::CommitCounter,
        },
    },
    desktop::{PopupManager, WindowSurfaceType, layer_map_for_output},
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform, user_data::UserDataMap},
    wayland::{seat::WaylandFocus, shell::wlr_layer::Layer},
};

use crate::{
    State,
    animation::{Genie, Motion, Picture},
    blur::{self, Blur, BlurElement, BlurParams, BlurPrograms, Light, Refraction, RimLook, ShadowLook, Tone},
    direct::{self, Veto},
    effects::{self, Glass},
    failed,
    frame::{Facts, Rounded},
    window::WindowElement,
};

smithay::backend::renderer::element::render_elements! {
    pub OutputElement<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    Blur=BlurElement,
    RoundedSurface=Rounded<WaylandSurfaceRenderElement<GlesRenderer>>,
    RoundedMemory=Rounded<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Shadow=RelocateRenderElement<PixelShaderElement>,
    // the Vidro Líquido's rim and shadow
    Glass=PixelShaderElement,
    // an animated window, drawn into a texture of its own
    Picture=RescaleRenderElement<TextureRenderElement<GlesTexture>>,
    // a Painel of the Ilha revealed by its shape: a part of its texture, at its own size, with
    // the shape's rounded corners
    Revealed=Rounded<TextureRenderElement<GlesTexture>>,
    // a closed window's surfaces, drawn into its picture
    Frozen=Frozen,
    RoundedFrozen=Rounded<Frozen>,
    // an animated window's picture funnelling into its icon
    Genie=GenieElement,
    // the black behind a lock screen
    Solid=SolidColorRenderElement,
    // the night light, in front of everything
    Tint=TintElement,
}

/// A main surface and its Efeito de Fundo, its render elements and how many of them, first, are
/// its popups; no surface for a closed window's picture.
type StackEntry = (Option<Backdrop>, Vec<OutputElement>, usize);

/// A main surface's Efeito de Fundo on one frame: what it asked for, surface-local, and where the
/// surface is drawn, its top left corner at `at` on the output, `stretch` times its size, at
/// `alpha`.
#[derive(Debug, Clone)]
struct Backdrop {
    surface: WlSurface,
    blur: Option<BlurParams>,
    glass: Option<Glass>,
    tone: Tone,
    at: Point<f64, Logical>,
    stretch: Scale<f64>,
    /// Where the picture of a Painel of the Ilha shows its content: its region is cut to it.
    clip: Option<Rectangle<f64, Logical>>,
    alpha: f64,
}

impl Backdrop {
    /// `surface`'s, as of its last commit, drawn as it is at `origin`.
    fn of(surface: &WlSurface, origin: Point<i32, Logical>) -> Self {
        Self {
            surface: surface.clone(),
            blur: effects::surface_blur(surface),
            glass: effects::surface_glass(surface),
            tone: effects::surface_tone(surface),
            at: origin.to_f64(),
            stretch: 1.0.into(),
            clip: None,
            alpha: 1.0,
        }
    }
}

/// Behind the windows.
pub const CLEAR_COLOR: [f32; 4] = [0.1, 0.1, 0.1, 1.0];

/// Compiles the Desfoque shaders; replaceable so the tests can make it fail.
pub type CompileBlur = fn(&mut GlesRenderer) -> Result<BlurPrograms, GlesError>;

/// The renderer side of the Efeitos de Fundo, kept across frames: one [`Blur`] per surface
/// that has a Desfoque, so its element keeps its identity for damage tracking.
pub struct BackgroundEffects {
    compile: CompileBlur,
    /// Compiled on the first Desfoque, so a session without one compiles no shader.
    programs: Option<BlurPrograms>,
    /// The Desfoque failed to compile or to draw: from then on Koema Comp draws without it.
    failed: bool,
    blurs: HashMap<WlSurface, Blur>,
    /// The Vidro Líquido's rim of each surface that has one, kept as the `blurs` are.
    rims: HashMap<WlSurface, (PixelShaderElement, RimLook)>,
    layers: HashMap<WlSurface, (PixelShaderElement, RimLook)>,
    /// And its shadow.
    shadows: HashMap<WlSurface, (PixelShaderElement, ShadowLook)>,
    /// The texture of each window animating, by its surface, kept as the `blurs` are.
    pictures: HashMap<WlSurface, WindowTexture>,
    /// How each window drawn on the last frame looked, to draw its picture from once it
    /// closes: by then its surfaces may be gone.
    snapshots: Vec<(WindowElement, Snapshot)>,
    /// The picture of each window closing or minimising, drawn once, at its first frame, and
    /// the facts it is placed by.
    closing: Vec<(WindowElement, WindowTexture, Facts, bool)>,
    /// How each Painel that opened from a button looked on the last frame, to draw its picture
    /// from once it is gone. Its picture, while it opens or closes, is in `pictures`.
    panels: HashMap<WlSurface, PanelSnapshot>,
    /// The Gênio's program, compiled on the first Gênio; `None` inside if it failed, and the
    /// windows then shrink.
    genie: Option<Option<GlesTexProgram>>,
    /// The windows animating in the last check, each with what its animation does and the part
    /// of its run done.
    motions: Vec<(WindowElement, Motion, f64)>,
    /// How long the last check took to build what it draws, for `KOEMA_COMP_DEBUG_FRAMES`.
    elements_took: Duration,
    /// How many of the last list's elements, the first ones, are the pointer and what it drags.
    pointer_elements: usize,
    /// How many elements come right after those: the capture bar, the dimming of a choice and
    /// the outline of a recording. Never in a picture or in a video.
    overlay_elements: usize,
    /// The windows' textures the last check stopped drawing, freed on the next: freed on the
    /// frame that stops drawing one, the card's driver took 1.5 to 6 ms over it.
    let_go: Vec<WindowTexture>,
    /// The night light's element, kept as it was so its identity and damage carry over.
    tint: (Id, CommitCounter, [f32; 3]),
    /// For a monitor that mirrors another (see [`draw_mirror`](Self::draw_mirror)): the picture
    /// of the source, kept between frames so that a frame where it did not change draws
    /// nothing, and the black behind it.
    mirrored: Option<WindowTexture>,
    backdrop: Id,
    /// What the last frame's check said of showing the window's own buffer (see
    /// [`crate::direct`]); `Off` without the switch.
    direct: Result<(), Veto>,
}

/// A window drawn whole, Moldura, shadow and popups, into a texture of its own, so its picture
/// can be scaled and faded as one. Drawn again at every frame: the app keeps drawing.
struct WindowTexture {
    /// What `buffer` draws into, which the Gênio reads.
    texture: GlesTexture,
    buffer: TextureRenderBuffer<GlesTexture>,
    damage_tracker: OutputDamageTracker,
    size: Size<i32, Physical>,
    scale: f64,
    /// The Gênio drawn from it, kept between frames: an element whose `Id` changes is one gone
    /// for Smithay, which then captures every Desfoque of the monitor again.
    genie_id: Id,
    genie_commit: CommitCounter,
}

/// A window as it was last drawn on a monitor: its Moldura's facts and its surfaces' textures,
/// popups and subsurfaces included.
struct Snapshot {
    facts: Facts,
    scale: f64,
    popups: Vec<Frozen>,
    content: Vec<Frozen>,
}

/// A Painel as it was last drawn on a monitor: its surfaces' textures, popups first, relative to
/// its top left corner, its place on the screen and its Efeito de Fundo.
struct PanelSnapshot {
    frozen: Vec<Frozen>,
    size: Size<i32, Logical>,
    place: Rectangle<f64, Logical>,
    blur: Option<BlurParams>,
    glass: Option<Glass>,
    tone: Tone,
}

impl Snapshot {
    /// From `elements`, a window's as [`State::window_elements`] made them, `popups` of them
    /// first, with its top left corner at `location` on a monitor at `scale`, and its `facts`.
    fn of(
        facts: Facts,
        elements: &[OutputElement],
        popups: usize,
        location: Point<i32, Logical>,
        scale: f64,
    ) -> Self {
        let origin = location.to_physical_precise_round(scale);
        let frozen = |elements: &[OutputElement]| {
            elements
                .iter()
                .filter_map(|element| match element {
                    OutputElement::Surface(e) => Frozen::of(e, origin, scale),
                    OutputElement::RoundedSurface(e) => Frozen::of(e.inner(), origin, scale),
                    _ => None,
                })
                .collect()
        };
        Self {
            facts,
            scale,
            popups: frozen(&elements[..popups]),
            content: frozen(&elements[popups..]),
        }
    }
}

/// A surface as it was last drawn, relative to its window's top left corner: a clone of the
/// texture it was drawn from, not the app's buffer, which the app gets back as usual.
#[derive(Debug, Clone)]
pub struct Frozen {
    id: Id,
    texture: GlesTexture,
    geometry: Rectangle<i32, Physical>,
    src: Rectangle<f64, Buffer>,
    transform: Transform,
    alpha: f32,
}

impl Frozen {
    /// `element` as drawn at `scale`, placed relative to `origin`.
    // shortcut: a single-colour surface (single-pixel-buffer) is left out of the picture;
    // keep its colour when an app closes with one showing
    fn of(
        element: &WaylandSurfaceRenderElement<GlesRenderer>,
        origin: Point<i32, Physical>,
        scale: f64,
    ) -> Option<Self> {
        let WaylandSurfaceTexture::Texture(texture) = element.texture() else {
            return None;
        };
        let geometry = element.geometry(scale.into());
        Some(Self {
            id: Id::new(),
            texture: texture.clone(),
            geometry: Rectangle::new(geometry.loc - origin, geometry.size),
            src: element.src(),
            transform: element.transform(),
            alpha: element.alpha(),
        })
    }

    /// Placed relative to `origin` instead.
    fn at(&self, origin: Point<i32, Physical>) -> Self {
        Self {
            geometry: Rectangle::new(self.geometry.loc + origin, self.geometry.size),
            ..self.clone()
        }
    }
}

impl Element for Frozen {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.src
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn transform(&self) -> Transform {
        self.transform
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for Frozen {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        Frame::render_texture_from_to(
            frame,
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            self.transform,
            self.alpha,
        )
    }
}

/// The night light: the whole output multiplied by `factor`, per channel.
#[derive(Debug, Clone)]
pub struct TintElement {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    factor: [f32; 3],
}

impl Element for TintElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((1.0, 1.0).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for TintElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        // what is there times the colour; the frame's own blending is put back
        frame.with_context(|gl| unsafe { gl.BlendFunc(ffi::DST_COLOR, ffi::ZERO) })?;
        let [r, g, b] = self.factor;
        let drawn = frame.draw_solid(dst, damage, Color32F::new(r, g, b, 1.0));
        frame.with_context(|gl| unsafe { gl.BlendFunc(ffi::ONE, ffi::ONE_MINUS_SRC_ALPHA) })?;
        drawn
    }
}

/// A window's picture funnelling into its icon, over the box of its shape at one instant: see
/// [`Genie`].
#[derive(Debug, Clone)]
pub struct GenieElement {
    id: Id,
    commit: CommitCounter,
    texture: GlesTexture,
    program: GlesTexProgram,
    geometry: Rectangle<i32, Physical>,
    genie: Genie<Physical>,
    alpha: f32,
}

impl GenieElement {
    /// `genie` on the output, drawn from `texture`, the picture of its whole `window`.
    fn new(texture: &mut WindowTexture, program: GlesTexProgram, genie: Genie<Physical>, alpha: f64) -> Self {
        let bounds = genie.bounds();
        let (left, top) = (bounds.loc.x.floor(), bounds.loc.y.floor());
        let (right, bottom) = (
            (bounds.loc.x + bounds.size.w).ceil(),
            (bounds.loc.y + bounds.size.h).ceil(),
        );
        // the shape changes at every frame, so all of it is new: a new commit damages the
        // whole box, and a box that moved has the old one damaged too
        texture.genie_commit.increment();
        Self {
            id: texture.genie_id.clone(),
            commit: texture.genie_commit,
            texture: texture.texture.clone(),
            program,
            geometry: Rectangle::new(
                (left as i32, top as i32).into(),
                ((right - left) as i32, (bottom - top) as i32).into(),
            ),
            genie,
            alpha: alpha as f32,
        }
    }
}

impl Element for GenieElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(self.texture.size().to_f64())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for GenieElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        // in the box's pixels: an offscreen texture is never y-inverted, so `v_coords` run
        // over the box as it is seen
        let origin = dst.loc.to_f64();
        let edges = |r: Rectangle<f64, Physical>| {
            let (x, y) = (r.loc.x - origin.x, r.loc.y - origin.y);
            (x as f32, y as f32, (x + r.size.w) as f32, (y + r.size.h) as f32)
        };
        let texture = self.texture.size().to_f64();
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            &[],
            Transform::Normal,
            self.alpha,
            Some(&self.program),
            &[
                Uniform::new("size", (dst.size.w as f32, dst.size.h as f32)),
                Uniform::new("window", edges(self.genie.window)),
                Uniform::new("icon", edges(self.genie.icon)),
                Uniform::new("bend", self.genie.bend() as f32),
                Uniform::new("slide", self.genie.slide() as f32),
                Uniform::new("half_texel", ((0.5 / texture.w) as f32, (0.5 / texture.h) as f32)),
            ],
        )
    }
}

impl Default for BackgroundEffects {
    fn default() -> Self {
        Self::with_compiler(BlurPrograms::compile)
    }
}

impl BackgroundEffects {
    pub fn with_compiler(compile: CompileBlur) -> Self {
        Self {
            compile,
            programs: None,
            failed: false,
            blurs: HashMap::new(),
            rims: HashMap::new(),
            layers: HashMap::new(),
            shadows: HashMap::new(),
            pictures: HashMap::new(),
            snapshots: Vec::new(),
            closing: Vec::new(),
            panels: HashMap::new(),
            genie: None,
            motions: Vec::new(),
            elements_took: Duration::ZERO,
            pointer_elements: 0,
            overlay_elements: 0,
            let_go: Vec::new(),
            tint: (Id::new(), CommitCounter::default(), [1.0; 3]),
            mirrored: None,
            backdrop: Id::new(),
            direct: Err(Veto::Off),
        }
    }

    /// Whether the last frame drawn could be shown as the window's own buffer, or the first
    /// thing that forbade it.
    pub fn direct_verdict(&self) -> Result<(), Veto> {
        self.direct
    }

    /// The Gênio's program, compiled on the first call.
    fn genie_program(&mut self, renderer: &mut GlesRenderer) -> Option<GlesTexProgram> {
        self.genie
            .get_or_insert_with(|| {
                blur::compile_genie(renderer)
                    .inspect_err(|err| {
                        let text = gettext(
                            "Koema Comp: o Gênio não compilou; as janelas encolhem ao minimizar ({error})",
                        );
                        eprintln!("{}", failed(text, err));
                    })
                    .ok()
            })
            .clone()
    }

    /// How many windows are kept drawn whole, opening or closing.
    pub fn kept_pictures(&self) -> usize {
        self.pictures.len() + self.closing.len()
    }

    /// How many windows' textures the last check stopped drawing: freed on the next check.
    pub fn textures_let_go(&self) -> usize {
        self.let_go.len()
    }

    /// The windows animating on the last check of the monitor, each with what its animation does
    /// and the part of its run done then: what a [`crate::animation::Pace`] follows.
    pub fn motions(&self) -> &[(WindowElement, Motion, f64)] {
        &self.motions
    }

    /// How long the last check took to build what it draws, the clients' buffers brought in
    /// among it.
    pub fn elements_took(&self) -> Duration {
        self.elements_took
    }

    /// How many windows are kept as they were last drawn: those on the last frame.
    pub fn kept_snapshots(&self) -> usize {
        self.snapshots.len()
    }

    /// Draws what changed on `output` since the frame that is `age` frames old in
    /// `framebuffer` (0: unknown, draw everything) and returns the damage. `None` means nothing
    /// changed: nothing was drawn and the buffer must not be presented. Clears the redraw
    /// queued for `output` (see [`State::redraw_queued_on`]).
    ///
    /// Keep one per monitor, next to its damage tracker: the Desfoque of each surface is kept
    /// across frames only for the monitor last drawn with it.
    ///
    /// A Desfoque that fails to draw is turned off for good, the reason printed once, and the
    /// frame drawn again without it: an Efeito de Fundo never takes Koema Comp down.
    pub fn draw(
        &mut self,
        state: &mut State,
        output: &Output,
        renderer: &mut GlesRenderer,
        framebuffer: &mut GlesTarget<'_>,
        damage_tracker: &mut OutputDamageTracker,
        age: usize,
    ) -> Result<Option<Vec<Rectangle<i32, Physical>>>, DamageError<GlesError>> {
        self.draw_with(
            state,
            output,
            renderer,
            |renderer, elements, from_scratch, _direct| {
                let age = if from_scratch { 0 } else { age };
                damage_tracker
                    .render_output(renderer, framebuffer, age, elements, CLEAR_COLOR)
                    .map(|r| r.damage.cloned())
            },
            |err| match err {
                DamageError::Rendering(err) => Some(err),
                _ => None,
            },
        )
    }

    /// Takes the capture bar, the dimming and the outline out of `elements`, which follow the
    /// pointer's: what is left is what the monitor shows, for a picture.
    fn take_overlay(&self, elements: &mut Vec<OutputElement>) -> Vec<OutputElement> {
        let from = self.pointer_elements.min(elements.len());
        let to = (from + self.overlay_elements).min(elements.len());
        elements.drain(from..to).collect()
    }

    /// The picture asked for, if one was, of `output` as it would be drawn now, with nothing
    /// drawn on the monitor: for monitors turned off, which a frame would turn on.
    pub fn picture_without_a_frame(
        &mut self,
        state: &mut State,
        output: &Output,
        renderer: &mut GlesRenderer,
    ) {
        if state.picture_asked.is_some()
            || state.capture_asked(output)
            || state.ext_capture_asked(output)
            || state.screenshot_asked_of(output)
        {
            let mut elements = self.output_elements(state, output, renderer);
            // what a picture never has
            self.take_overlay(&mut elements);
            save_picture_asked(state, renderer, &elements, output);
            crate::screencopy::serve(state, renderer, &elements, self.pointer_elements, output);
            crate::ext_capture::serve(state, renderer, &elements, self.pointer_elements, output);
            crate::screenshot::serve(state, renderer, &elements, self.pointer_elements, output);
        }
        crate::ext_capture::serve_windows(state, renderer);
        crate::thumbnail::serve(state, renderer);
    }

    /// [`draw`](Self::draw) for a target that tracks its own damage, as the real session's
    /// monitor buffers do: `render` draws the elements of `output` on `CLEAR_COLOR`, everything
    /// when its flag is set, and returns what the glue needs. `rendering` picks out the
    /// renderer's error, the one a failing Desfoque causes, from `render`'s errors.
    pub fn draw_with<T, E>(
        &mut self,
        state: &mut State,
        output: &Output,
        renderer: &mut GlesRenderer,
        mut render: impl FnMut(&mut GlesRenderer, &[OutputElement], bool, bool) -> Result<T, E>,
        rendering: impl Fn(&E) -> Option<&GlesError>,
    ) -> Result<T, E> {
        state.start_redraw_check(output);
        // before the pictures asked for are served: serving empties the lists this reads
        let captured = state.direct_scanout && state.capturing(output);
        if state.direct_scanout {
            state.sync_scanout_feedback(output);
        }
        let started = Instant::now();
        let mut elements = self.output_elements(state, output, renderer);
        self.elements_took = started.elapsed();
        // the capture bar, the dimming and the outline are never in a picture or a video
        let overlay = self.take_overlay(&mut elements);
        let with_blur = elements
            .iter()
            .any(|e| matches!(e, OutputElement::Blur(_) | OutputElement::Glass(_)));
        save_picture_asked(state, renderer, &elements, output);
        crate::screencopy::serve(state, renderer, &elements, self.pointer_elements, output);
        crate::ext_capture::serve(state, renderer, &elements, self.pointer_elements, output);
        crate::screenshot::serve(state, renderer, &elements, self.pointer_elements, output);
        crate::recording::capture(state, renderer, &elements, output);
        crate::ext_capture::serve_windows(state, renderer);
        crate::thumbnail::serve(state, renderer);
        // back in front of the rest, where the monitor shows them
        elements.splice(self.pointer_elements..self.pointer_elements, overlay);
        // after the pictures above: they never have the tint
        self.tint_in_front(state, output, &mut elements);
        // `render` is told whether the elements may go to the monitor as they are: the verdict is
        // of this list, so what forbids it comes back to the common drawing in this very frame
        self.direct = if state.direct_scanout {
            direct::verdict(&direct::Facts::of(state, output, &elements, captured))
        } else {
            Err(Veto::Off)
        };
        let result = render(renderer, &elements, false, self.direct.is_ok());
        if result.is_ok() {
            state.locked_frame_checked(output);
        }
        let Some(err) = result.as_ref().err().filter(|_| with_blur).and_then(&rendering) else {
            return result;
        };
        self.fail(err);
        // the failed attempt may have left anything in the buffer: draw all of it again
        let mut elements = self.output_elements(state, output, renderer);
        self.tint_in_front(state, output, &mut elements);
        // a frame that failed once is drawn the common way
        self.direct = Err(Veto::Off);
        render(renderer, &elements, true, false)
    }

    /// [`draw_with`](Self::draw_with) for the monitor `mirror`, which shows what `source` shows:
    /// the source's elements are drawn apart into a texture of its size, which goes on the
    /// mirror's frame as large as it fits with its shape kept, centred, on black. The night
    /// light is the mirror's own, as is its rotation; the pointer, when Koema Comp draws it, is
    /// in the source's picture. Nothing is served here that `source`'s own frame serves
    /// (screenshots, screencopy), and no frame callback goes out: those are the source's.
    pub fn draw_mirror<T, E>(
        &mut self,
        state: &mut State,
        mirror: &Output,
        source: &Output,
        renderer: &mut GlesRenderer,
        mut render: impl FnMut(&mut GlesRenderer, &[OutputElement], bool) -> Result<T, E>,
    ) -> Result<T, E> {
        state.start_redraw_check(mirror);
        self.direct = Err(Veto::Mirrored);
        let (from, to) = (upright_size(source), upright_size(mirror));
        let scale = source.current_scale().fractional_scale();
        // a Desfoque that fails is turned off and the picture drawn again, as for any frame
        for _ in 0..2 {
            let elements = self.output_elements(state, source, renderer);
            let kept = self.mirrored.take();
            match texture_of(kept, renderer, &elements, from, scale, CLEAR_COLOR) {
                Ok(texture) => self.mirrored = Some(texture),
                Err(err) if !self.failed => {
                    self.fail(&err);
                    continue;
                }
                Err(_) => {}
            }
            break;
        }
        let mut elements = Vec::new();
        if let Some(texture) = self
            .mirrored
            .as_ref()
            .filter(|_| !from.is_empty() && !to.is_empty())
        {
            let fit = (f64::from(to.w) / f64::from(from.w)).min(f64::from(to.h) / f64::from(from.h));
            let size: Size<i32, Logical> = (
                ((f64::from(from.w) * fit).round() as i32).clamp(1, to.w),
                ((f64::from(from.h) * fit).round() as i32).clamp(1, to.h),
            )
                .into();
            let at = Point::<f64, Physical>::from((
                f64::from(to.w - size.w) / 2.0,
                f64::from(to.h - size.h) / 2.0,
            ));
            elements.push(OutputElement::Picture(RescaleRenderElement::from_element(
                TextureRenderElement::from_texture_render_buffer(
                    at,
                    &texture.buffer,
                    None,
                    Some(Rectangle::from_size(
                        (f64::from(from.w), f64::from(from.h)).into(),
                    )),
                    Some(size),
                    Kind::Unspecified,
                ),
                at.to_i32_round(),
                1.0,
            )));
        }
        // the bars around the picture, and all of it while the source has nothing to show
        elements.push(OutputElement::Solid(SolidColorRenderElement::new(
            self.backdrop.clone(),
            Rectangle::from_size(to),
            CommitCounter::default(),
            [0.0, 0.0, 0.0, 1.0],
            Kind::Unspecified,
        )));
        self.tint_in_front(state, mirror, &mut elements);
        render(renderer, &elements, false)
    }

    /// Puts the night light on top of `elements`, when it is on. With it off nothing is added.
    fn tint_in_front(&mut self, state: &mut State, output: &Output, elements: &mut Vec<OutputElement>) {
        let Some((factor, fading)) = state.tint() else {
            return;
        };
        if fading {
            state.set_animating(output, true);
        }
        let (id, commit, last) = &mut self.tint;
        if *last != factor {
            *last = factor;
            commit.increment();
        }
        let size = upright_size(output);
        elements.insert(
            0,
            OutputElement::Tint(TintElement {
                id: id.clone(),
                commit: *commit,
                geometry: Rectangle::from_size(size),
                factor,
            }),
        );
    }

    fn fail(&mut self, err: &GlesError) {
        eprintln!(
            "{}",
            failed(
                gettext("Koema Comp: o Desfoque falhou e fica desligado; a tela segue sem ele ({error})"),
                err
            )
        );
        self.failed = true;
        self.blurs.clear();
        self.rims.clear();
        self.layers.clear();
        self.shadows.clear();
    }

    /// The render elements of `output`, front to back, in the order Smithay's `render_output`
    /// uses: the pointer (when Koema Comp draws it), a drag's image, Overlay and Top layers, windows, Bottom and
    /// Background layers; but X11 menus before the Top layers, and a fullscreen window in front
    /// before them too, and right before them a window on its way to or from its icon.
    fn output_elements(
        &mut self,
        state: &mut State,
        output: &Output,
        renderer: &mut GlesRenderer,
    ) -> Vec<OutputElement> {
        self.overlay_elements = 0;
        let Some(output_geo) = state.space.output_geometry(output) else {
            return Vec::new();
        };
        // locked, nothing of the session is drawn
        if state.is_locked() {
            state.set_animating(output, false);
            return state.lock_elements(output, renderer);
        }
        state.refresh_title_bar_hover();
        let scale = output.current_scale().fractional_scale();
        // from the mode: the logical size is rounded up, so scaling it back can overshoot
        let output_size = upright_size(output);

        // every animation drawn on this frame is at the same instant
        let now = state.clock.now();
        // what the check before let go: the card is done with it by now
        self.let_go.clear();
        let mut animating = false;
        let mut pictures = HashMap::new();
        let mut snapshots = Vec::new();
        let mut closing = Vec::new();
        // the pictures of the windows closed or minimising, each with the window it stays behind
        let mut closed: Vec<(Option<WindowElement>, StackEntry)> = Vec::new();
        // the windows on their way to or from their icons, front to back
        let mut flying: Vec<StackEntry> = Vec::new();
        let mut motions = Vec::new();
        for (gone, above) in now.map_or_else(Vec::new, |_| state.frozen_windows()) {
            // a window's picture from before its glide is not the one it closes or minimises with
            let glides = state.glides_resized(&gone);
            let kept = match (self.closing.iter()).position(|(w, .., glide)| *w == gone && *glide == glides) {
                Some(index) => Some(self.closing.swap_remove(index)),
                // on the first frame after it left: as it was drawn on the last
                None => self
                    .snapshots
                    .iter()
                    .find(|(w, _)| *w == gone)
                    .and_then(|(window, snapshot)| {
                        let texture = closed_texture(state, renderer, window, snapshot)?;
                        Some((window.clone(), texture, snapshot.facts.clone(), glides))
                    }),
            };
            let Some((window, mut texture, facts, _)) = kept else {
                continue;
            };
            // over: its texture goes away on the next check
            let Some(picture) = now.and_then(|now| state.frozen_picture(&gone, facts.geometry.size, now))
            else {
                self.let_go.push(texture);
                continue;
            };
            animating = true;
            // a glide is told once, by the window drawn as it is
            let motion = now
                .filter(|_| !glides)
                .and_then(|now| state.window_motion(&gone, now));
            motions.extend(motion.map(|(motion, done)| (gone.clone(), motion, done)));
            let moved = Picture {
                rect: Rectangle::new(picture.rect.loc - output_geo.loc.to_f64(), picture.rect.size),
                ..picture
            };
            let genie = now
                .and_then(|now| state.window_genie(&gone, whole(facts.bbox, facts.geometry), now))
                .and_then(|genie| Some((genie, self.genie_program(renderer)?)));
            let element = match genie {
                Some((genie, program)) => {
                    let genie = on_output(genie, output_geo.loc, scale);
                    OutputElement::Genie(GenieElement::new(&mut texture, program, genie, moved.alpha))
                }
                None => texture_element(&texture, facts.bbox, facts.geometry, moved, scale),
            };
            if state.to_or_from_icon(&gone) {
                flying.push((None, vec![element], 0));
            } else {
                closed.push((above, (None, vec![element], 0)));
            }
            closing.push((window, texture, facts, glides));
        }
        let mut sliding = now.and_then(|now| state.sliding(output, now));
        animating |= sliding.is_some();
        let fullscreen = state.fullscreen_on(output);
        let focused = state.focused_layer();
        let mut stack: Vec<StackEntry> = Vec::new();
        let layers = layer_map_for_output(output);
        // the capture bar of the Koema Shell goes in front of everything, the dimming of the
        // choice behind it; one of any other client is a layer surface like the rest
        let (bar, rest): (Vec<_>, Vec<_>) = layers.layers().rev().partition(|l| {
            l.namespace() == crate::screenshot::CAPTURE_BAR
                && smithay::reexports::wayland_server::Resource::client(l.wl_surface())
                    .is_some_and(|client| crate::koema_shell::is_koema_shell(&client))
        });
        let (mut lower, upper): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|l| matches!(l.layer(), Layer::Background | Layer::Bottom));
        // the layers come in mapping order: a wallpaper mapped after a Bottom surface still
        // goes behind it
        lower.sort_by_key(|l| l.layer() == Layer::Background);
        let (mut overlay, top): (Vec<_>, Vec<_>) =
            upper.into_iter().partition(|l| l.layer() == Layer::Overlay);
        // the Top one with the keyboard, such as a Painel, goes in front with the Overlay ones
        let (focused, mut top): (Vec<_>, Vec<_>) =
            top.into_iter().partition(|l| Some(*l) == focused.as_ref());
        overlay.extend(focused);
        let push_layers = |stack: &mut Vec<_>, renderer: &mut GlesRenderer, list: Vec<_>| {
            for layer in list {
                let Some(origin) = layers.layer_geometry(layer).map(|g| g.loc) else {
                    continue;
                };
                // as Smithay's `LayerSurface::render_elements`, with the popups counted
                let location = origin.to_physical_precise_round(scale);
                let surface = layer.wl_surface();
                let mut elements: Vec<OutputElement> = PopupManager::popups_for_surface(surface)
                    .flat_map(|(popup, offset)| {
                        let offset = (offset - popup.geometry().loc)
                            .to_f64()
                            .to_physical(scale)
                            .to_i32_round();
                        render_elements_from_surface_tree(
                            renderer,
                            popup.wl_surface(),
                            location + offset,
                            scale,
                            1.0,
                            Kind::Unspecified,
                        )
                    })
                    .collect();
                let popups = elements.len();
                elements.extend(render_elements_from_surface_tree(
                    renderer,
                    surface,
                    location,
                    scale,
                    1.0,
                    Kind::Unspecified,
                ));
                stack.push((Some(Backdrop::of(surface, origin)), elements, popups));
            }
        };
        push_layers(&mut stack, renderer, bar);
        let bars = stack.len();
        push_layers(&mut stack, renderer, overlay);
        // a Painel closing goes where it was, the one with the keyboard, in front of the Top ones
        let overlays = stack.len();
        // each window where it is drawn: while the Áreas slide, the shown one's moved along
        // and the others in sight drawn live from where they are kept
        let (hidden_fullscreen, hidden) = sliding.as_mut().map_or_else(Default::default, |s| {
            (std::mem::take(&mut s.fullscreen), std::mem::take(&mut s.others))
        });
        let shift = |window: &WindowElement| match &sliding {
            Some(sliding) if state.output_of(&state.root_of(window)).as_ref() == Some(output) => {
                sliding.shift_of(window)
            }
            _ => Point::default(),
        };
        let placed = |window: &WindowElement| {
            if window.behind_monocle() {
                return None;
            }
            let location = state.space.element_location(window)?;
            // the login screen is the same on every monitor, at the corner of each
            // shortcut: it keeps the size the app drew for its own monitor, so a monitor of
            // another size shows it cut or with a gap; give each monitor its own picture if that matters
            let location = if state.login_mode {
                output_geo.loc
            } else {
                location
            };
            // one gliding to its place in its layout without changing size is drawn live
            let glide = now.and_then(|now| state.glide_shift(window, now));
            Some((
                window.clone(),
                location + shift(window) + glide.unwrap_or_default(),
            ))
        };
        // X11 menus go right behind the Overlay layers, in front of the Top ones, which go
        // behind them or else behind a fullscreen window in front
        let (menus, others): (Vec<_>, Vec<_>) = state
            .space
            .elements()
            .rev()
            .filter(|w| Some(*w) != fullscreen.as_ref())
            .filter_map(placed)
            .partition(|(w, _)| w.is_override_redirect());
        let fullscreen: Vec<_> = fullscreen
            .iter()
            .filter_map(placed)
            .chain(hidden_fullscreen)
            .collect();
        let top_after = menus.len() + fullscreen.len();
        let windows: Vec<_> = menus
            .into_iter()
            .chain(fullscreen)
            .chain(others)
            .chain(hidden.into_iter().filter(|(w, _)| !w.behind_monocle()))
            .collect();
        // in front of the windows a closed one stays behind of, when that one is gone
        let (in_front, mut closed): (Vec<_>, Vec<_>) = closed.into_iter().partition(|(above, _)| {
            above
                .as_ref()
                .is_none_or(|a| !windows.iter().any(|(w, _)| w == a))
        });
        let mut in_front = Some(in_front.into_iter().map(|(_, entry)| entry));
        let mut top_at = None;
        for (index, (window, location)) in windows.iter().enumerate() {
            if index == top_after {
                top_at = Some(stack.len());
                push_layers(&mut stack, renderer, std::mem::take(&mut top));
                stack.extend(in_front.take().into_iter().flatten());
            }
            let location = *location;
            'window: {
                let Some(surface) = window.wl_surface() else {
                    break 'window;
                };
                let bbox = window.bbox();
                let bbox = Rectangle::new(location - window.geometry().loc + bbox.loc, bbox.size);
                let picture = now.and_then(|now| state.window_picture(window, now));
                let shown = |p: &Picture| output_geo.to_f64().overlaps(p.rect);
                if !output_geo.overlaps(bbox) && !picture.as_ref().is_some_and(shown) {
                    break 'window;
                }
                let origin = location - window.geometry().loc - output_geo.loc;
                let backdrop = Backdrop::of(&surface, origin);
                let surface = surface.into_owned();
                let gliding = now.is_some_and(|now| state.glide_shift(window, now).is_some());
                animating |= picture.is_some() || gliding;
                let motion = (picture.is_some() || gliding)
                    .then_some(now)
                    .flatten()
                    .and_then(|now| state.window_motion(window, now));
                motions.extend(motion.map(|(motion, done)| (window.clone(), motion, done)));
                // shortcut: an animated window's own Desfoque, if it asked for one, stays at its
                // live place; draw it into the picture when a window with one animates
                // coming back, the live window goes through the Gênio as drawn into its texture
                // at this frame, as an opening window is
                let genie = picture
                    .and(now)
                    .and_then(|now| state.window_genie(window, whole(window.bbox(), window.geometry()), now))
                    .and_then(|genie| {
                        Some((
                            on_output(genie, output_geo.loc, scale),
                            self.genie_program(renderer)?,
                        ))
                    });
                let drawn = picture.and_then(|picture| {
                    let kept = self.pictures.remove(&surface);
                    let corner = picture.rect.loc - (output_geo.loc - shift(window)).to_f64();
                    let moved = Picture {
                        rect: Rectangle::new(corner, picture.rect.size),
                        ..picture
                    };
                    let (element, texture, snapshot) =
                        picture_element(kept, state, renderer, window, moved, genie, scale)?;
                    pictures.insert(surface.clone(), texture);
                    snapshots.push((window.clone(), snapshot));
                    Some((vec![element], 0))
                });
                let flies = drawn.is_some() && state.to_or_from_icon(window);
                let (elements, popups) = drawn.unwrap_or_else(|| {
                    let at = location - output_geo.loc;
                    let (elements, popups) = state.window_elements(renderer, window, at, scale);
                    if !window.is_override_redirect() {
                        let snapshot = Snapshot::of(state.facts(window), &elements, popups, at, scale);
                        snapshots.push((window.clone(), snapshot));
                    }
                    (elements, popups)
                });
                let entry = (Some(backdrop), elements, popups);
                if flies {
                    flying.push(entry);
                } else {
                    stack.push(entry);
                }
            }
            let (behind, others): (Vec<_>, Vec<_>) = closed
                .into_iter()
                .partition(|(above, _)| above.as_ref() == Some(window));
            stack.extend(behind.into_iter().map(|(_, entry)| entry));
            closed = others;
        }
        // empty by now, unless no window came after them
        let top_at = top_at.unwrap_or(stack.len());
        push_layers(&mut stack, renderer, top);
        stack.extend(in_front.take().into_iter().flatten());
        push_layers(&mut stack, renderer, lower);
        // so the way to an icon on the bar is seen to its end
        stack.splice(top_at..top_at, flying);

        // each Painel that opened from a button is kept as drawn, for when it goes, and drawn as
        // its picture while it grows from the button or closes back into it
        let mut panels = HashMap::new();
        for (backdrop, elements, popups) in &mut stack {
            let Some(backdrop) = backdrop.as_mut() else {
                continue;
            };
            let surface = backdrop.surface.clone();
            let layer = layers.layer_for_surface(&surface, WindowSurfaceType::TOPLEVEL);
            let Some(size) = layer
                .and_then(|layer| layers.layer_geometry(layer))
                .map(|g| g.size)
                // one with no buffer has no size and nothing to draw
                .filter(|size| !size.is_empty() && state.panel_origin(&surface).is_some())
            else {
                continue;
            };
            let corner = backdrop.at.to_i32_round::<i32>().to_physical_precise_round(scale);
            let place = Rectangle::new(backdrop.at + output_geo.loc.to_f64(), size.to_f64());
            let snapshot = PanelSnapshot {
                frozen: elements
                    .iter()
                    .filter_map(|element| match element {
                        OutputElement::Surface(e) => Frozen::of(e, corner, scale),
                        _ => None,
                    })
                    .collect(),
                size,
                place,
                blur: backdrop.blur,
                glass: backdrop.glass,
                tone: backdrop.tone,
            };
            let drawn = now
                .and_then(|now| state.panel_picture(&surface, place, now))
                .and_then(|(picture, island)| {
                    let kept = self.pictures.remove(&surface);
                    panel_element(
                        kept,
                        renderer,
                        &snapshot,
                        (picture, island),
                        output_geo.loc,
                        scale,
                        backdrop,
                    )
                });
            if let Some((element, texture)) = drawn {
                animating = true;
                *elements = vec![element];
                *popups = 0;
                pictures.insert(surface.clone(), texture);
            }
            panels.insert(surface, snapshot);
        }
        for surface in now.map_or_else(Vec::new, |_| state.closed_panels()) {
            // over, or kept by another monitor: its picture goes away here
            let Some(snapshot) = self.panels.remove(&surface) else {
                continue;
            };
            let mut backdrop = Backdrop {
                surface: surface.clone(),
                blur: snapshot.blur,
                glass: snapshot.glass,
                tone: snapshot.tone,
                at: Point::default(),
                stretch: 1.0.into(),
                clip: None,
                alpha: 1.0,
            };
            let drawn = now
                .and_then(|now| state.panel_picture(&surface, snapshot.place, now))
                .and_then(|(picture, island)| {
                    let kept = self.pictures.remove(&surface);
                    panel_element(
                        kept,
                        renderer,
                        &snapshot,
                        (picture, island),
                        output_geo.loc,
                        scale,
                        &mut backdrop,
                    )
                });
            let Some((element, texture)) = drawn else {
                continue;
            };
            animating = true;
            stack.insert(overlays, (Some(backdrop), vec![element], 0));
            pictures.insert(surface.clone(), texture);
            panels.insert(surface, snapshot);
        }
        drop(layers);
        // a finished animation's texture goes away here, and so does what was kept of a window
        // or a Painel no longer drawn
        let pictures = std::mem::replace(&mut self.pictures, pictures);
        let closing = std::mem::replace(&mut self.closing, closing);
        self.let_go.extend(
            pictures
                .into_values()
                .chain(closing.into_iter().map(|(_, texture, ..)| texture)),
        );
        self.snapshots = snapshots;
        self.panels = panels;
        self.motions = motions;
        state.set_animating(output, animating);

        // first, at z-index 0: an element put in front of it would shift its index and damage it
        let pointer = state.pointer_location() - output_geo.loc.to_f64();
        let mut elements = state.cursor.render_elements(renderer, pointer, scale);
        // shifts the index of all behind it only when a drag starts and ends: one full redraw
        elements.extend(state.cursor.drag_icon_elements(renderer, pointer, scale));
        self.pointer_elements = elements.len();
        // the dimming of a choice and the outline of a recording come right behind the capture
        // bar, in front of everything else but the pointer
        let mut blurs = HashMap::new();
        let mut rims = HashMap::new();
        let mut layers = HashMap::new();
        let mut shadows = HashMap::new();
        let regions: Vec<_> = stack
            .iter()
            .filter_map(|(backdrop, ..)| backdrop.as_ref().and_then(|b| Some(b.region(&b.blur?))))
            .collect();
        let mut overlaid = false;
        for (at, (backdrop, mut surface_elements, popups)) in stack.into_iter().enumerate() {
            if at == bars {
                overlaid = true;
                elements.extend(state.choosing_elements(output));
                elements.extend(state.recording_outline(output));
                self.overlay_elements = elements.len() - self.pointer_elements;
            }
            let surface_tree = surface_elements.split_off(popups);
            elements.extend(surface_elements);
            // shortcut: only a main surface's effect is drawn and subsurfaces' requests are
            // ignored; walk the subsurface tree when a client needs an effect on a subsurface

            // the protocol state stays recorded while the Desfoque is off
            let Some((backdrop, blur)) = backdrop
                .and_then(|backdrop| Some((backdrop.clone(), backdrop.blur?)))
                .filter(|_| !self.failed)
            else {
                elements.extend(surface_tree);
                continue;
            };
            let region = backdrop.region(&blur);
            let corner_radius = backdrop.corner_radius(&blur, region);
            let Backdrop {
                surface,
                glass,
                tone,
                alpha,
                ..
            } = backdrop;
            let params = BlurParams {
                region,
                corner_radius,
                strength: blur.strength.min(blur::max_passes(state.quality)),
            };
            let programs = match &self.programs {
                Some(programs) => programs.clone(),
                None => match (self.compile)(renderer) {
                    Ok(programs) => self.programs.insert(programs).clone(),
                    Err(err) => {
                        self.fail(&err);
                        elements.extend(surface_tree);
                        continue;
                    }
                },
            };
            let proportion = blur::proportion(params.region.size);
            let glass = glass.map(|glass| proportioned(faded(glass, alpha), proportion));
            let light = state.config.effects.light.towards();
            // past the edge too: a window may be partly off this monitor
            let (r, monitor) = (params.region, output_geo.size);
            let on_edge = [
                r.loc.x <= 0,
                r.loc.y <= 0,
                r.loc.x + r.size.w >= monitor.w,
                r.loc.y + r.size.h >= monitor.h,
            ];
            let rim = glass
                .map(|glass| {
                    RimLook::new(
                        &glass,
                        params.corner_radius,
                        light,
                        scale,
                        on_edge,
                        proportion,
                        Light::Ring,
                    )
                })
                .filter(RimLook::shows);
            if let Some(look) = rim {
                let rim = blur::rim_element(self.rims.remove(&surface), &programs, params.region, look);
                elements.push(OutputElement::Glass(rim.0.clone()));
                rims.insert(surface.clone(), rim);
            }
            elements.extend(surface_tree);
            // behind the surface: its text and icons are not lightened by the sheen
            let sheen = rim
                .map(|look| RimLook {
                    part: Light::Layers,
                    ..look
                })
                .filter(RimLook::shows);
            if let Some(look) = sheen {
                let sheen = blur::rim_element(self.layers.remove(&surface), &programs, params.region, look);
                elements.push(OutputElement::Glass(sheen.0.clone()));
                layers.insert(surface.clone(), sheen);
            }
            // not over another Efeito de Fundo: it would darken what that surface shows
            // shortcut: cut by the one other region it overlaps most, as a rectangle (its rounded
            // corners too); cut by each, with its corners, when two such regions meet under one
            // shadow or a rounded one shows the gap
            let cut = |size: i32| {
                let area = Rectangle::new(
                    r.loc - Point::from((size, size)),
                    r.size + Size::from((2 * size, 2 * size)),
                );
                let cut = regions
                    .iter()
                    .filter(|other| **other != r)
                    .filter_map(|other| other.intersection(area))
                    .max_by_key(|cut| cut.size.w * cut.size.h)?;
                Some(Rectangle::new(cut.loc - r.loc, cut.size))
            };
            // at every level: the shadow is one cheap element, kept at the low one
            let shadow = glass
                .map(|glass| {
                    ShadowLook::new(&glass, params.corner_radius, light, scale, cut(glass.shadow_size))
                })
                .filter(ShadowLook::shows);
            if let Some(look) = shadow {
                let kept = self.shadows.remove(&surface);
                let shadow = blur::shadow_element(kept, &programs, params.region, look);
                elements.push(OutputElement::Glass(shadow.0.clone()));
                shadows.insert(surface.clone(), shadow);
            }
            let mut blur = self
                .blurs
                .remove(&surface)
                .unwrap_or_else(|| Blur::new(params, programs));
            blur.set_params(params);
            let refraction = glass
                .filter(|_| state.quality != Level::Low)
                .map_or_else(Refraction::default, |glass| glass.refraction);
            blur.set_refraction(refraction);
            blur.set_tone(tone);
            // the picture fades, not what is seen through its glass: blurred from the first
            // frame it shows to the last, and not at all while it does not show
            let element = (alpha > 0.0)
                .then(|| blur.render_element(output_size, scale, 1.0))
                .flatten();
            elements.extend(element.map(OutputElement::Blur));
            blurs.insert(surface, blur);
        }
        if !overlaid {
            elements.extend(state.choosing_elements(output));
            elements.extend(state.recording_outline(output));
            self.overlay_elements = elements.len() - self.pointer_elements;
        }
        // the Blur, rim and shadow of a surface that is gone or dropped its effect go away here
        self.blurs = blurs;
        self.rims = rims;
        self.layers = layers;
        self.shadows = shadows;
        elements
    }
}

impl Backdrop {
    /// Its region on the output, scaled with the picture of its surface: the region and the
    /// corners follow it at every frame; cut to the shape that reveals a Painel of the Ilha.
    fn region(&self, blur: &BlurParams) -> Rectangle<i32, Logical> {
        let region = Rectangle::new(
            self.at + blur.region.loc.to_f64().upscale(self.stretch),
            blur.region.size.to_f64().upscale(self.stretch),
        );
        match self.clip {
            Some(clip) => region.intersection(clip).unwrap_or_default(),
            None => region,
        }
        .to_i32_round()
    }

    /// The radius of the corners of `blur`'s region once drawn as `region`: scaled with the
    /// picture, and, where a shape reveals the picture at its own size, never past half the
    /// shape's shorter side, so a small shape is as round as it can be.
    fn corner_radius(&self, blur: &BlurParams, region: Rectangle<i32, Logical>) -> i32 {
        let radius = (f64::from(blur.corner_radius) * self.stretch.x.min(self.stretch.y)).round() as i32;
        match self.clip {
            Some(_) => radius.min(region.size.w.min(region.size.h) / 2),
            None => radius,
        }
    }
}

/// `glass` as much as a shape of that `proportion` ([`blur::proportion`]) gets of it: its shadow
/// shorter and weaker, its ring of light weaker.
fn proportioned(glass: Glass, proportion: f32) -> Glass {
    let by = |k: u32, least: f32| (k as f32 * (least + (1.0 - least) * proportion)).round() as u32;
    Glass {
        rim: by(glass.rim, 0.7),
        shadow: by(glass.shadow, 0.6),
        shadow_size: by(glass.shadow_size as u32, 0.35)
            .max(1)
            .min(glass.shadow_size as u32) as i32,
        ..glass
    }
}

/// `glass` with its rim and shadow at `alpha`, that of the picture of its surface.
fn faded(glass: Glass, alpha: f64) -> Glass {
    let fade = |k: u32| (f64::from(k.min(1000)) * alpha).round() as u32;
    Glass {
        rim: fade(glass.rim),
        shadow: fade(glass.shadow),
        ..glass
    }
}

/// A Painel as `snapshot` keeps it, drawn into `kept` or a new texture, as an element filling
/// `picture`'s rectangle (on the screen) on the output at `origin` and `scale`, snapped to its
/// pixels, and the texture; `backdrop`, its Efeito de Fundo, put on that same rectangle.
///
/// A Painel of the Ilha (`island`) is not stretched into its picture: the picture is the shape
/// that grows from its Widget, and shows the part of the Painel's content under it, at the
/// content's own size ([`animation::revealed`]), with the shape's rounded corners.
fn panel_element(
    kept: Option<WindowTexture>,
    renderer: &mut GlesRenderer,
    snapshot: &PanelSnapshot,
    (picture, island): (Picture, bool),
    origin: Point<i32, Logical>,
    scale: f64,
    backdrop: &mut Backdrop,
) -> Option<(OutputElement, WindowTexture)> {
    let elements: Vec<OutputElement> = snapshot
        .frozen
        .iter()
        .cloned()
        .map(OutputElement::Frozen)
        .collect();
    let texture = window_texture(kept, renderer, &elements, snapshot.size, scale)?;
    // the picture and its glass on the same pixels, so the rim and the corners line up
    let rect = Rectangle::new(picture.rect.loc - origin.to_f64(), picture.rect.size);
    let snapped = rect
        .to_physical(scale)
        .to_i32_round::<i32>()
        .to_f64()
        .to_logical(scale);
    let picture = Picture {
        rect: snapped,
        ..picture
    };
    let size = snapshot.size.to_f64();
    if island && let Some(revealed) = revealed_element(renderer, &texture, snapshot, picture, scale, backdrop)
    {
        return Some((revealed, texture));
    }
    let whole = Rectangle::from_size(snapshot.size);
    let element = texture_element(&texture, whole, whole, picture, scale);
    backdrop.at = snapped.loc;
    backdrop.stretch = (snapped.size.w / size.w, snapped.size.h / size.h).into();
    backdrop.clip = None;
    backdrop.alpha = picture.alpha;
    Some((element, texture))
}

/// The element of a Painel of the Ilha whose shape is `picture.rect` (on the output, on whole
/// pixels): the part of `texture` under the shape, at the content's own size and cut to the
/// shape's rounded corners, and the Efeito de Fundo of `backdrop` put on the shape. `None` when
/// the shader that rounds the corners is not there.
fn revealed_element(
    renderer: &mut GlesRenderer,
    texture: &WindowTexture,
    snapshot: &PanelSnapshot,
    picture: Picture,
    scale: f64,
    backdrop: &mut Backdrop,
) -> Option<OutputElement> {
    let shape = picture.rect.to_physical(scale).to_i32_round::<i32>();
    // the content: its own size in pixels, or the shape's where it is past that (the bounce),
    // hanging from the shape's top edge and centre
    let content =
        Size::<i32, Physical>::from((shape.size.w.max(texture.size.w), shape.size.h.max(texture.size.h)));
    let left = (f64::from(shape.loc.x) + f64::from(shape.size.w - content.w) / 2.0).floor() as i32;
    let content_at = Point::<i32, Physical>::from((left, shape.loc.y));
    // what of the texture is under the shape: the whole texture where it is at its own size
    let k = (
        f64::from(texture.size.w) / f64::from(content.w),
        f64::from(texture.size.h) / f64::from(content.h),
    );
    let src = Rectangle::<f64, Logical>::new(
        (
            f64::from(shape.loc.x - content_at.x) * k.0,
            f64::from(shape.loc.y - content_at.y) * k.1,
        )
            .into(),
        (f64::from(shape.size.w) * k.0, f64::from(shape.size.h) * k.1).into(),
    );
    let element = TextureRenderElement::from_texture_render_buffer(
        shape.loc.to_f64(),
        &texture.buffer,
        Some(picture.alpha as f32),
        Some(src),
        Some(picture.rect.size.to_i32_round()),
        Kind::Unspecified,
    );
    // the region of the Efeito de Fundo follows the content, cut to the shape
    backdrop.at = content_at.to_f64().to_logical(scale);
    backdrop.stretch = (
        f64::from(content.w) / f64::from(texture.size.w),
        f64::from(content.h) / f64::from(texture.size.h),
    )
        .into();
    backdrop.clip = Some(picture.rect);
    backdrop.alpha = picture.alpha;
    let radius = snapshot.blur.map_or(0, |blur| {
        let region = backdrop.region(&blur);
        backdrop.corner_radius(&blur, region)
    });
    let window = element.geometry(scale.into());
    Rounded::around(renderer, element, window, f64::from(radius) * scale).map(OutputElement::Revealed)
}

/// `window` drawn whole into `kept`, or into a new texture if it no longer fits, and that texture
/// as an element: its title bar and content filling `picture.rect` (logical, on the output at
/// `scale`), at `picture.alpha`, or funnelling as `genie` says; and what was drawn, kept for
/// when it closes. `None` if it cannot be drawn: the window is then drawn as it is.
fn picture_element(
    kept: Option<WindowTexture>,
    state: &State,
    renderer: &mut GlesRenderer,
    window: &WindowElement,
    picture: Picture,
    genie: Option<(Genie<Physical>, GlesTexProgram)>,
    scale: f64,
) -> Option<(OutputElement, WindowTexture, Snapshot)> {
    let _timed = crate::animation::Timed::new(crate::animation::Part::Pictures);
    let (bbox, geometry) = (window.bbox(), window.geometry());
    if geometry.size.is_empty() {
        return None;
    }
    // where the title bar's top left corner is in the texture
    let inner = geometry.loc - bbox.loc;
    let (elements, popups) = state.window_elements(renderer, window, inner, scale);
    let mut texture = window_texture(kept, renderer, &elements, bbox.size, scale)?;
    let snapshot = Snapshot::of(state.facts(window), &elements, popups, inner, scale);
    let element = match genie {
        Some((genie, program)) => {
            OutputElement::Genie(GenieElement::new(&mut texture, program, genie, picture.alpha))
        }
        None => texture_element(&texture, bbox, geometry, picture, scale),
    };
    Some((element, texture, snapshot))
}

/// A window's whole picture, `bbox`, relative to its title bar's top left corner.
fn whole(bbox: Rectangle<i32, Logical>, geometry: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    Rectangle::new(bbox.loc - geometry.loc, bbox.size)
}

/// `genie`, in the space, on the output at `origin` and `scale`.
fn on_output(genie: Genie<Logical>, origin: Point<i32, Logical>, scale: f64) -> Genie<Physical> {
    let place =
        |r: Rectangle<f64, Logical>| Rectangle::new(r.loc - origin.to_f64(), r.size).to_physical(scale);
    Genie {
        window: place(genie.window),
        icon: place(genie.icon),
        way: genie.way,
    }
}

/// The window of `snapshot` drawn whole into a new texture, as it was when last drawn.
fn closed_texture(
    state: &State,
    renderer: &mut GlesRenderer,
    window: &WindowElement,
    snapshot: &Snapshot,
) -> Option<WindowTexture> {
    let Snapshot { facts, scale, .. } = snapshot;
    if facts.geometry.size.is_empty() {
        return None;
    }
    let inner = facts.geometry.loc - facts.bbox.loc;
    let origin = inner.to_physical_precise_round(*scale);
    let popups = snapshot.popups.iter().map(|f| f.at(origin).into()).collect();
    let content: Vec<Frozen> = snapshot.content.iter().map(|f| f.at(origin)).collect();
    let (elements, _) = state.decorated(renderer, window, facts, inner, *scale, false, (popups, content));
    window_texture(None, renderer, &elements, facts.bbox.size, *scale)
}

/// `elements`, a window's with its bbox at (0, 0), drawn into `kept`, or into a new texture if
/// it no longer fits a bbox of `size` at `scale`.
fn window_texture(
    kept: Option<WindowTexture>,
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    size: Size<i32, Logical>,
    scale: f64,
) -> Option<WindowTexture> {
    let size = size.to_f64().to_physical(scale).to_i32_ceil();
    texture_of(kept, renderer, elements, size, scale, [0.0; 4]).ok()
}

/// `elements` drawn on `clear` into `kept`, or into a new texture of `size` if `kept` is not of
/// that size and `scale`: only what changed since the last time is drawn and told to its buffer.
fn texture_of(
    kept: Option<WindowTexture>,
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    size: Size<i32, Physical>,
    scale: f64,
    clear: [f32; 4],
) -> Result<WindowTexture, GlesError> {
    if size.w <= 0 || size.h <= 0 {
        return Err(GlesError::UnknownSize);
    }
    let mut _new = None;
    let (mut texture, age) = match kept.filter(|kept| (kept.size, kept.scale) == (size, scale)) {
        Some(kept) => (kept, 1),
        None => {
            _new = Some(crate::animation::Timed::new(crate::animation::Part::PictureNew));
            let buffer: GlesTexture =
                renderer.create_buffer(Fourcc::Abgr8888, Size::<i32, Buffer>::from((size.w, size.h)))?;
            let texture = WindowTexture {
                texture: buffer.clone(),
                buffer: TextureRenderBuffer::from_texture(renderer, buffer, 1, Transform::Normal, None),
                damage_tracker: OutputDamageTracker::new(size, scale, Transform::Normal),
                size,
                scale,
                genie_id: Id::new(),
                genie_commit: CommitCounter::default(),
            };
            (texture, 0)
        }
    };
    let tracker = &mut texture.damage_tracker;
    texture.buffer.render().draw(|buffer| {
        let mut framebuffer = renderer.bind(buffer)?;
        let damage = match tracker.render_output(renderer, &mut framebuffer, age, elements, clear) {
            Ok(result) => result.damage.cloned().unwrap_or_default(),
            Err(DamageError::Rendering(err)) => return Err(err),
            Err(DamageError::OutputNoMode(_)) => return Err(GlesError::UnknownSize),
        };
        Ok(damage
            .into_iter()
            .map(|rect| Rectangle::new((rect.loc.x, rect.loc.y).into(), (rect.size.w, rect.size.h).into()))
            .collect())
    })?;
    Ok(texture)
}

/// Answers the picture query, if one waits, with what `elements` draw on `output`.
fn save_picture_asked(
    state: &mut State,
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    output: &Output,
) {
    if let Some(path) = state.picture_asked.take()
        && let Err(err) = save_picture(renderer, elements, output, &path)
    {
        eprintln!("Koema Comp: picture {}: {err}", path.display());
    }
}

/// A picture read back: its size and its bytes, four a pixel.
pub(crate) type Picture8 = (Size<i32, Physical>, Vec<u8>);

/// The size of `output` in pixels as the user sees it: its mode's, with width and height
/// swapped when the monitor is turned a quarter. The elements are laid out in it; the frame
/// turns them into the mode's size.
pub(crate) fn upright_size(output: &Output) -> Size<i32, Physical> {
    output.current_mode().map_or_else(Default::default, |mode| {
        output.current_transform().transform_size(mode.size)
    })
}

/// What `elements` draw on `output`, drawn apart from the frame shown into a picture turned by
/// `transform` from the one the user sees (`Transform::Normal`: as the user sees it; the
/// monitor's own: as its buffer is, of its mode's size): its size and its bytes, red, green,
/// blue and alpha, the first row on top.
pub(crate) fn read_output(
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    output: &Output,
    transform: Transform,
) -> Result<Picture8, Box<dyn std::error::Error>> {
    output.current_mode().ok_or("the monitor has no mode")?;
    let size = transform.transform_size(upright_size(output));
    let scale = output.current_scale().fractional_scale();
    read_elements(renderer, elements, size, scale, transform, CLEAR_COLOR)
}

/// What `elements` draw on a picture of `size` pixels at `scale`, on `clear`, turned by
/// `transform`: its size and its bytes, as [`read_output`] gives them.
fn read_elements(
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    size: Size<i32, Physical>,
    scale: f64,
    transform: Transform,
    clear: [f32; 4],
) -> Result<Picture8, Box<dyn std::error::Error>> {
    use smithay::backend::renderer::ExportMem;
    let mut texture: GlesTexture =
        renderer.create_buffer(Fourcc::Abgr8888, Size::<i32, Buffer>::from((size.w, size.h)))?;
    let mut framebuffer = renderer.bind(&mut texture)?;
    OutputDamageTracker::new(size, scale, transform)
        .render_output(renderer, &mut framebuffer, 0, elements, clear)
        .map_err(|err| format!("{err:?}"))?;
    let whole = Rectangle::from_size(Size::<i32, Buffer>::from((size.w, size.h)));
    let mapping = renderer.copy_framebuffer(&framebuffer, whole, Fourcc::Abgr8888)?;
    Ok((size, renderer.map_texture(&mapping)?.to_vec()))
}

/// What the portal gets of a shared window: `elements`, the window's (and the pointer's, in
/// front) with its top left corner at (0, 0), drawn at its `size` in pixels at `scale`. Square
/// corners are the caller's to ask of [`State::window_elements_as`]: a video has no transparency.
pub(crate) fn read_window(
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    size: Size<i32, Physical>,
    scale: f64,
) -> Result<Picture8, Box<dyn std::error::Error>> {
    read_elements(renderer, elements, size, scale, Transform::Normal, [0.0; 4])
}

/// The scale `window` is pictured at: its monitor's, or the first's while it has none: one its
/// title bar is already drawn at, each new one being one more kept with the window.
pub(crate) fn window_scale(state: &State, window: &WindowElement) -> f64 {
    let output = state.output_of(&state.root_of(window));
    let output = output.or_else(|| state.space.outputs().next().cloned());
    output.map_or(1.0, |output| output.current_scale().fractional_scale())
}

/// The size in pixels of the picture [`thumbnail`] makes of `window` when it is not shrunk; none
/// for a window with no size.
pub(crate) fn window_picture_size(state: &State, window: &WindowElement) -> Option<Size<i32, Physical>> {
    let geometry = window.geometry();
    if geometry.size.is_empty() {
        return None;
    }
    let whole = geometry.size.to_f64().to_physical(window_scale(state, window));
    Some(((whole.w.round() as i32).max(1), (whole.h.round() as i32).max(1)).into())
}

/// `window` as Koema Comp draws it, with its Moldura and without its shadow, shrunk to fit in `max`
/// pixels with its shape kept (never grown): the picture's size and its bytes, red, green, blue
/// and alpha, premultiplied, the first row on top. Drawn apart from any monitor's frame, from
/// the window's last buffer: one minimised or on an Área de Trabalho not shown is pictured as
/// it last was. `None` for a window with nothing to draw yet.
pub fn thumbnail(
    state: &State,
    renderer: &mut GlesRenderer,
    window: &WindowElement,
    max: (i32, i32),
) -> Option<Picture8> {
    use smithay::backend::renderer::ExportMem;
    let (bbox, geometry) = (window.bbox(), window.geometry());
    if geometry.size.is_empty() || max.0 <= 0 || max.1 <= 0 {
        return None;
    }
    let scale = window_scale(state, window);
    let inner = geometry.loc - bbox.loc;
    let (elements, _) = state.window_elements(renderer, window, inner, scale);
    let texture = window_texture(None, renderer, &elements, bbox.size, scale)?;
    let whole = geometry.size.to_f64().to_physical(scale);
    let shrink = (f64::from(max.0) / whole.w)
        .min(f64::from(max.1) / whole.h)
        .min(1.0);
    let size: Size<i32, Physical> = (
        ((whole.w * shrink).round() as i32).max(1),
        ((whole.h * shrink).round() as i32).max(1),
    )
        .into();
    // shrunk by less than half, then by half as many times as it takes: each pixel is then the
    // mean of the four it stands for, where one step would skip most of them and leave fine
    // lines and text jagged
    let mut halvings = 0;
    while f64::from(size.w << (halvings + 1)) <= whole.w && f64::from(size.h << (halvings + 1)) <= whole.h {
        halvings += 1;
    }
    let mut at: Size<i32, Physical> = (size.w << halvings, size.h << halvings).into();
    let rect = Rectangle::from_size((f64::from(at.w), f64::from(at.h)).into());
    let element = texture_element(&texture, bbox, geometry, Picture { rect, alpha: 1.0 }, 1.0);
    let mut small = drawn_apart(renderer, &[element], at)?;
    for _ in 0..halvings {
        at = (at.w / 2, at.h / 2).into();
        let buffer = smithay::backend::renderer::element::texture::TextureBuffer::from_texture(
            renderer,
            small,
            1,
            Transform::Normal,
            None,
        );
        let half = TextureRenderElement::from_texture_buffer(
            Point::<f64, Physical>::from((0.0, 0.0)),
            &buffer,
            None,
            // the whole of it, which with no source given is drawn at its own size
            Some(Rectangle::from_size(
                (f64::from(at.w * 2), f64::from(at.h * 2)).into(),
            )),
            Some(Size::<i32, Logical>::from((at.w, at.h))),
            Kind::Unspecified,
        );
        small = drawn_apart(renderer, &[half], at)?;
    }
    let framebuffer = renderer.bind(&mut small).ok()?;
    let all = Rectangle::from_size(Size::<i32, Buffer>::from((size.w, size.h)));
    let mapping = renderer
        .copy_framebuffer(&framebuffer, all, Fourcc::Abgr8888)
        .ok()?;
    Some((size, renderer.map_texture(&mapping).ok()?.to_vec()))
}

/// `elements` drawn on nothing into a new texture of `size`, at one pixel a unit.
fn drawn_apart<E: RenderElement<GlesRenderer>>(
    renderer: &mut GlesRenderer,
    elements: &[E],
    size: Size<i32, Physical>,
) -> Option<GlesTexture> {
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, Size::<i32, Buffer>::from((size.w, size.h)))
        .ok()?;
    {
        let mut framebuffer = renderer.bind(&mut texture).ok()?;
        OutputDamageTracker::new(size, 1.0, Transform::Normal)
            .render_output(renderer, &mut framebuffer, 0, elements, [0.0; 4])
            .ok()?;
    }
    Some(texture)
}

/// Saves what `elements` draw on `output` as a picture at `path`.
// shortcut: a PPM, which needs no encoder in Koema Comp
fn save_picture(
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    output: &Output,
    path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write;
    let (size, rgba) = read_output(renderer, elements, output, Transform::Normal)?;
    let rgb: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(file, "P6\n{} {}\n255\n", size.w, size.h)?;
    file.write_all(&rgb)?;
    Ok(())
}

/// `texture`, of a window whose bbox is `bbox` and title bar and content `geometry`, as an
/// element: the title bar and content filling `picture.rect` (logical, on the output at `scale`),
/// at `picture.alpha`.
fn texture_element(
    texture: &WindowTexture,
    bbox: Rectangle<i32, Logical>,
    geometry: Rectangle<i32, Logical>,
    picture: Picture,
    scale: f64,
) -> OutputElement {
    let (size, inner) = (texture.size, geometry.loc - bbox.loc);
    let stretch = Scale::from((
        picture.rect.size.w / f64::from(geometry.size.w),
        picture.rect.size.h / f64::from(geometry.size.h),
    ));
    // the texture's top left corner, where the picture puts it
    let corner = (picture.rect.loc - inner.to_f64().upscale(stretch)).to_physical(scale);
    let element = TextureRenderElement::from_texture_render_buffer(
        corner,
        &texture.buffer,
        Some(picture.alpha as f32),
        Some(Rectangle::from_size(
            (f64::from(size.w), f64::from(size.h)).into(),
        )),
        Some(bbox.size),
        Kind::Unspecified,
    );
    let element = RescaleRenderElement::from_element(element, corner.to_i32_round(), stretch);
    OutputElement::Picture(element)
}

/// The level `[effects] quality = "auto"` gives on the renderer named `renderer`: low on Mesa's
/// software renderers, high on anything else. A software renderer announces the same GLES
/// version and extensions as a video card; only its name tells them apart.
pub fn automatic_level(renderer: &str) -> Level {
    let software = ["llvmpipe", "softpipe", "Software Rasterizer"];
    if software.iter().any(|name| renderer.contains(name)) {
        Level::Low
    } else {
        Level::High
    }
}

impl State {
    /// Tells Koema Comp the renderer its mode's glue made, which `auto` picks the level by.
    pub fn set_renderer(&mut self, renderer: &mut GlesRenderer) {
        let name = renderer.with_context(|gl| {
            let name = unsafe { gl.GetString(ffi::RENDERER) };
            (!name.is_null()).then(|| {
                unsafe { CStr::from_ptr(name.cast()) }
                    .to_string_lossy()
                    .into_owned()
            })
        });
        self.renderer = name.ok().flatten();
        self.decide_quality();
        // for whoever reads the log by hand: no test reaches the real card
        eprintln!(
            "{}",
            gettext("Koema Comp: desenho por {renderer}; nível de qualidade em vigor: {level}")
                .replace("{renderer}", self.renderer.as_deref().unwrap_or("?"))
                .replace("{level}", self.quality.name())
        );
    }

    /// Puts in force the level `[effects] quality` asks: decided once for `auto`, when the
    /// renderer is told and when the key changes, so it never wavers between frames.
    pub(crate) fn decide_quality(&mut self) {
        let level = match self.config.effects.quality {
            // before a renderer is told the level is the one drawn before levels existed
            Quality::Auto => self.renderer.as_deref().map_or(Level::High, automatic_level),
            Quality::Fixed(level) => level,
        };
        if level != self.quality {
            self.quality = level;
            self.redraw_queued = true;
        }
    }
}

/// `KOEMA_COMP_DEBUG_FRAMES=1` prints, at most once a second and only when a frame is drawn, how
/// many frames were drawn and how many redraw checks found nothing to draw since the last
/// print. A static screen prints nothing.
pub struct FrameCounter {
    enabled: bool,
    since: Instant,
    drawn: u32,
    skipped: u32,
}

impl FrameCounter {
    pub fn from_env() -> Self {
        Self {
            enabled: std::env::var_os("KOEMA_COMP_DEBUG_FRAMES").is_some(),
            since: Instant::now(),
            drawn: 0,
            skipped: 0,
        }
    }

    pub fn count(&mut self, drawn: bool) {
        if !self.enabled {
            return;
        }
        if !drawn {
            self.skipped += 1;
            return;
        }
        self.drawn += 1;
        let elapsed = self.since.elapsed();
        if elapsed >= Duration::from_secs(1) {
            eprintln!(
                "{}",
                gettext(
                    "Koema Comp: {drawn} quadros desenhados e {skipped} verificações sem mudança \
                     em {seconds} s"
                )
                .replace("{drawn}", &self.drawn.to_string())
                .replace("{skipped}", &self.skipped.to_string())
                .replace("{seconds}", &format!("{:.1}", elapsed.as_secs_f32()))
            );
            *self = Self {
                since: Instant::now(),
                drawn: 0,
                skipped: 0,
                ..*self
            };
        }
    }
}
