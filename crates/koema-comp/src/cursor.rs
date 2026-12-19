// Portions derived from Smithay's anvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! The pointer Koema Comp draws as part of the frame, for the real session where nothing else
//! draws one. In window mode the host draws its own, told the image in force (`winit.rs`), and
//! this one is off.

use std::collections::HashMap;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                Kind, memory::MemoryRenderBuffer, memory::MemoryRenderBufferRenderElement,
                surface::render_elements_from_surface_tree,
            },
            gles::GlesRenderer,
        },
    },
    input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Logical, Point, Transform},
    wayland::compositor::{SurfaceAttributes, with_states},
};
use xcursor::{
    CursorTheme,
    parser::{Image, parse_xcursor},
};

use crate::{State, render::OutputElement};

/// The arrow drawn when the cursor theme is missing or lacks the shape: 64x64 pixels, in
/// memory order [B, G, R, A] (DRM Argb8888), from Smithay's anvil.
static FALLBACK: &[u8] = include_bytes!("../resources/cursor.rgba");

/// The pointer image: what the app under the pointer asked for, unless Koema Comp imposes a shape.
pub struct Cursor {
    /// The app's request, through wl_pointer.set_cursor or the cursor-shape protocol.
    status: CursorImageStatus,
    /// A shape Koema Comp imposes over the app's, such as a resize shape over a window's edge.
    imposed: Option<CursorIcon>,
    /// Where named shapes come from; `None` while Koema Comp does not draw the pointer.
    images: Option<Images>,
    /// The image of a pointer drag under way and where it is from the pointer, which
    /// wl_surface.offset moves; drawn even where the host draws the pointer.
    drag_icon: Option<(WlSurface, Point<i32, Logical>)>,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            status: CursorImageStatus::default_named(),
            imposed: None,
            images: None,
            drag_icon: None,
        }
    }
}

impl Cursor {
    /// The image in force: the imposed shape, else the app's request; the default when the
    /// app destroyed the surface it gave.
    pub fn current(&self) -> CursorImageStatus {
        match (&self.imposed, &self.status) {
            (Some(icon), _) => CursorImageStatus::Named(*icon),
            (None, CursorImageStatus::Surface(surface)) if !surface.alive() => {
                CursorImageStatus::default_named()
            }
            (None, status) => status.clone(),
        }
    }

    /// From now on Koema Comp draws the pointer, its shapes from the cursor theme `theme` at the
    /// nominal size `size`; from the built-in arrow without a theme or where it lacks a shape.
    pub fn draw(&mut self, theme: Option<&str>, size: u32) {
        self.images = Some(Images {
            theme: theme.map(CursorTheme::load),
            size,
            loaded: HashMap::new(),
        });
    }

    /// [`draw`](Self::draw) with the system's cursor theme and size (`XCURSOR_THEME`,
    /// `XCURSOR_SIZE`), as X11 and toolkit apps also read them.
    pub fn draw_system_theme(&mut self) {
        let theme = std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into());
        let size = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(24);
        self.draw(Some(&theme), size);
    }

    pub(crate) fn set_status(&mut self, status: CursorImageStatus) {
        self.status = status;
    }

    /// The pointer's render elements with its hotspot at `location` in an output of `scale`;
    /// none while Koema Comp does not draw the pointer.
    pub(crate) fn render_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        location: Point<f64, Logical>,
        scale: f64,
    ) -> Vec<OutputElement> {
        let current = self.current();
        let Some(images) = &mut self.images else {
            return Vec::new();
        };
        // Kind::Unspecified: the pointer is part of the frame, never on a cursor plane (spec)
        match current {
            CursorImageStatus::Hidden => Vec::new(),
            CursorImageStatus::Named(icon) => {
                let buffer_scale = scale.ceil() as i32;
                let (hotspot, buffer) = images.get(icon, buffer_scale);
                MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    (location - *hotspot).to_physical(scale),
                    buffer,
                    None,
                    None,
                    None,
                    Kind::Unspecified,
                )
                .map(OutputElement::Memory)
                .into_iter()
                .collect()
            }
            CursorImageStatus::Surface(surface) => {
                let hotspot = with_states(&surface, |states| {
                    states
                        .data_map
                        .get::<CursorImageSurfaceData>()
                        .map(|data| data.lock().unwrap().hotspot)
                })
                .unwrap_or_default();
                render_elements_from_surface_tree(
                    renderer,
                    &surface,
                    (location - hotspot.to_f64()).to_physical_precise_round(scale),
                    scale,
                    1.0,
                    Kind::Unspecified,
                )
            }
        }
    }

    pub(crate) fn set_drag_icon(&mut self, icon: Option<WlSurface>) {
        self.drag_icon = icon.map(|surface| (surface, Point::default()));
    }

    /// The image of the drag under way, while the app keeps it.
    pub(crate) fn drag_icon(&self) -> Option<&WlSurface> {
        self.drag_icon
            .as_ref()
            .map(|(surface, _)| surface)
            .filter(|s| s.alive())
    }

    /// The drag image's render elements, the pointer at `location` in an output of `scale`.
    pub(crate) fn drag_icon_elements(
        &self,
        renderer: &mut GlesRenderer,
        location: Point<f64, Logical>,
        scale: f64,
    ) -> Vec<OutputElement> {
        let Some((surface, offset)) = self.drag_icon.as_ref().filter(|(s, _)| s.alive()) else {
            return Vec::new();
        };
        // shortcut: never told the monitor's scale, the image is blurry on HiDPI; send it when seen
        render_elements_from_surface_tree(
            renderer,
            surface,
            (location + offset.to_f64()).to_physical_precise_round(scale),
            scale,
            1.0,
            Kind::Unspecified,
        )
    }

    /// A commit on the app's pointer surface may move the hotspot by the buffer offset
    /// (wl_surface.offset), and one on the drag image moves the image.
    pub(crate) fn handle_commit(&mut self, surface: &WlSurface) {
        if let Some((icon, offset)) = &mut self.drag_icon
            && icon == surface
        {
            let delta = with_states(surface, |states| {
                let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                attributes.current().buffer_delta.take()
            });
            *offset += delta.unwrap_or_default();
        }
        if !matches!(&self.status, CursorImageStatus::Surface(s) if s == surface) {
            return;
        }
        with_states(surface, |states| {
            let Some(data) = states.data_map.get::<CursorImageSurfaceData>() else {
                return;
            };
            let delta = states
                .cached_state
                .get::<SurfaceAttributes>()
                .current()
                .buffer_delta
                .take();
            if let Some(delta) = delta {
                data.lock().unwrap().hotspot -= delta;
            }
        });
    }
}

/// The named shapes, each loaded once per buffer scale: a buffer keeps its identity across
/// frames, so moving the pointer damages only where it was and where it is.
struct Images {
    theme: Option<CursorTheme>,
    size: u32,
    /// The hotspot and image of each shape and buffer scale.
    loaded: HashMap<(CursorIcon, i32), (Point<f64, Logical>, MemoryRenderBuffer)>,
}

impl Images {
    fn get(&mut self, icon: CursorIcon, buffer_scale: i32) -> &(Point<f64, Logical>, MemoryRenderBuffer) {
        let (theme, nominal) = (&self.theme, self.size);
        self.loaded.entry((icon, buffer_scale)).or_insert_with(|| {
            let image = theme
                .as_ref()
                .and_then(|theme| load(theme, icon, nominal * buffer_scale as u32))
                .unwrap_or_else(fallback);
            // the nearest the theme has may be another size: scaled by its own, it keeps the
            // pointer's size on screen
            let image_scale = ((f64::from(image.size) / f64::from(nominal)).round() as i32).max(1);
            let hotspot = Point::from((image.xhot as f64, image.yhot as f64)).downscale(image_scale as f64);
            let buffer = MemoryRenderBuffer::from_slice(
                &image.pixels_rgba,
                Fourcc::Argb8888,
                (image.width as i32, image.height as i32),
                image_scale,
                Transform::Normal,
                None,
            );
            (hotspot, buffer)
        })
    }
}

/// The theme's image for `icon`, under any of its names, nearest to `size`; the theme's
/// default pointer when it lacks `icon`.
fn load(theme: &CursorTheme, icon: CursorIcon, size: u32) -> Option<Image> {
    let default = CursorIcon::Default;
    let path = [icon.name()]
        .iter()
        .chain(icon.alt_names())
        .chain(&[default.name()])
        .chain(default.alt_names())
        .find_map(|name| theme.load_icon(name))?;
    // shortcut: an animated shape shows its first frame only; animate it when a busy pointer
    // that stands still is noticed
    parse_xcursor(&std::fs::read(path).ok()?)?
        .into_iter()
        .min_by_key(|image| image.size.abs_diff(size))
}

fn fallback() -> Image {
    Image {
        size: 32,
        width: 64,
        height: 64,
        xhot: 1,
        yhot: 1,
        delay: 0,
        pixels_rgba: FALLBACK.to_vec(),
        pixels_argb: Vec::new(),
    }
}

impl Cursor {
    /// The shape imposed over the app's, if one is.
    pub fn imposed(&self) -> Option<CursorIcon> {
        self.imposed
    }
}

impl State {
    /// Imposes `icon` over the app's pointer image until called again with `None`.
    pub fn impose_cursor(&mut self, icon: Option<CursorIcon>) {
        self.cursor.imposed = icon;
        self.redraw_queued = true;
    }
}
