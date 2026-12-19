//! Pictures of a headless Koema Comp's monitor, for a person to look at: the monitor
//! drawn as Koema Comp draws it, by `BackgroundEffects::draw`, on Mesa's software EGL device (as
//! `crates/koema-comp/tests/common/mod.rs` does), saved as a PNG in the folder `KOEMA_PICTURES`
//! names. Nothing is compared: the picture tests that use it are `#[ignore]`d. A [`Screen`]
//! draws a monitor frame after frame, as Koema Comp's loop does, for the tests that compare.

use std::path::PathBuf;

use koema_comp::{State, render::BackgroundEffects};
use smithay::{
    backend::{
        allocator::Fourcc,
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{
            Bind, ExportMem, Offscreen, Renderer,
            damage::OutputDamageTracker,
            gles::{GlesRenderer, GlesTexture},
        },
    },
    output::Output,
    utils::Rectangle,
};

/// A renderer on Mesa's software EGL device, as Koema Comp's tests draw with.
pub fn software_renderer() -> GlesRenderer {
    // The renderers of the process share the one EGLDisplay of the software device, which runs
    // eglTerminate when its last handle drops: the process keeps one for good, and opens one
    // context at a time.
    static DISPLAY: std::sync::Mutex<Option<EGLDisplay>> = std::sync::Mutex::new(None);
    let mut kept = DISPLAY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let display = kept.get_or_insert_with(|| {
        let device = EGLDevice::enumerate()
            .unwrap()
            .find(|device| device.is_software())
            .expect("no Mesa software EGL device (EGL_MESA_device_software); install mesa");
        unsafe { EGLDisplay::new(device) }.unwrap()
    });
    unsafe { GlesRenderer::new(EGLContext::new(display).unwrap()) }.unwrap()
}

/// `output`'s pixels in `framebuffer`, RGBA, row by row.
fn pixels(
    renderer: &mut GlesRenderer,
    framebuffer: &smithay::backend::renderer::gles::GlesTarget<'_>,
    output: &Output,
) -> Vec<u8> {
    let size = output.current_mode().unwrap().size;
    let rect = Rectangle::from_size((size.w, size.h).into());
    let mapping = renderer
        .copy_framebuffer(framebuffer, rect, Fourcc::Abgr8888)
        .unwrap();
    let pixels = renderer.map_texture(&mapping).unwrap().to_vec();
    drop(mapping);
    // the buffer of a reading is deleted when the renderer next finishes a frame: a screen that has
    // not changed draws none, and a test reading it over and over (a film, a ring watched for 9 s)
    // would keep one buffer of the whole monitor for each reading
    renderer.cleanup_texture_cache().unwrap();
    pixels
}

/// Saves `rgba`, of `size`, as a PNG at `path`.
pub fn save(path: &std::path::Path, (w, h): (i32, i32), rgba: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(rgba).unwrap();
}

/// A monitor drawn frame after frame as Koema Comp's loop draws it: one buffer kept across frames
/// (age 1), its damage tracker and its Efeitos de Fundo, which keep what a closing picture is
/// drawn from.
pub struct Screen {
    renderer: GlesRenderer,
    buffer: GlesTexture,
    damage: OutputDamageTracker,
    effects: BackgroundEffects,
    output: Output,
    drawn: bool,
}

impl Screen {
    pub fn new(output: &Output) -> Self {
        let mut renderer = software_renderer();
        let size = output.current_mode().unwrap().size;
        let buffer = renderer
            .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
            .unwrap();
        Self {
            renderer,
            buffer,
            damage: OutputDamageTracker::from_output(output),
            effects: BackgroundEffects::default(),
            output: output.clone(),
            drawn: false,
        }
    }

    /// Draws what changed since the last frame, or all of it `from_scratch`, at the time
    /// `state.clock` says, and gives the monitor's pixels.
    pub fn frame(&mut self, state: &mut State, from_scratch: bool) -> Vec<u8> {
        let age = usize::from(self.drawn && !from_scratch);
        let mut framebuffer = self.renderer.bind(&mut self.buffer).unwrap();
        self.effects
            .draw(
                state,
                &self.output,
                &mut self.renderer,
                &mut framebuffer,
                &mut self.damage,
                age,
            )
            .unwrap();
        self.drawn = true;
        pixels(&mut self.renderer, &framebuffer, &self.output)
    }

    /// The same instant drawn without any Efeito de Fundo, from scratch, by another renderer.
    pub fn without_effects(&self, state: &mut State) -> Vec<u8> {
        let mut renderer = software_renderer();
        let size = self.output.current_mode().unwrap().size;
        let mut texture: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
            .unwrap();
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        let mut damage = OutputDamageTracker::from_output(&self.output);
        let no_effects: koema_comp::render::CompileBlur =
            |_| Err(smithay::backend::renderer::gles::GlesError::ShaderCompileError);
        BackgroundEffects::with_compiler(no_effects)
            .draw(
                state,
                &self.output,
                &mut renderer,
                &mut framebuffer,
                &mut damage,
                0,
            )
            .unwrap();
        pixels(&mut renderer, &framebuffer, &self.output)
    }
}

/// Takes the pictures, into the folder `KOEMA_PICTURES` names.
pub struct Camera {
    renderer: GlesRenderer,
    dir: PathBuf,
}

impl Camera {
    /// `None` when `KOEMA_PICTURES` is not set: no picture is wanted.
    pub fn new() -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("KOEMA_PICTURES")?);
        std::fs::create_dir_all(&dir).unwrap();
        Some(Self {
            renderer: software_renderer(),
            dir,
        })
    }

    /// Pictures into `dir` whatever `KOEMA_PICTURES` says: for the tests of a crate that keeps its
    /// pictures in a folder of its own.
    pub fn in_dir(dir: PathBuf) -> Self {
        std::fs::create_dir_all(&dir).unwrap();
        Self {
            renderer: software_renderer(),
            dir,
        }
    }

    /// Draws `output` from scratch, saves it as `name`.png and gives its pixels, RGBA, row by row.
    pub fn take(&mut self, state: &mut State, output: &Output, name: &str) -> Vec<u8> {
        let size = output.current_mode().unwrap().size;
        let (w, h) = (size.w, size.h);
        let renderer = &mut self.renderer;
        let mut texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, (w, h).into()).unwrap();
        let mut framebuffer = renderer.bind(&mut texture).unwrap();
        let mut damage = OutputDamageTracker::from_output(output);
        (BackgroundEffects::default())
            .draw(state, output, renderer, &mut framebuffer, &mut damage, 0)
            .unwrap();
        let rect = Rectangle::from_size((w, h).into());
        let mapping = renderer
            .copy_framebuffer(&framebuffer, rect, Fourcc::Abgr8888)
            .unwrap();
        let rgba = renderer.map_texture(&mapping).unwrap().to_vec();
        let path = self.dir.join(format!("{name}.png"));
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
        eprintln!("picture: {}", path.display());
        rgba
    }
}
