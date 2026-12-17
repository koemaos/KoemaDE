//! Protocolo Koema, server side: the Efeitos de Fundo a client asks for behind its surfaces.
//!
//! The protocol is defined in `crates/koema-protocol`. For now only the Koema Shell sees the
//! global (see [`ClientState::is_koema_shell`]); nothing else in here depends on that.
//!
//! The state is double-buffered with Smithay's cached surface state: requests write the
//! pending state and `wl_surface.commit` makes it current, together with the buffer.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use koema_protocol::server::{
    koema_effects_manager_v1::{self, KoemaEffectsManagerV1},
    koema_surface_effects_v1::{self, KoemaSurfaceEffectsV1},
};
use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    reexports::wayland_server::{
        Client, DataInit, DisplayHandle, New, Resource, Weak, backend::GlobalId,
        protocol::wl_surface::WlSurface,
    },
    utils::Rectangle,
    wayland::{
        Dispatch2, GlobalDispatch2,
        compositor::{Cacheable, with_states},
    },
};

use crate::{
    ClientState, State,
    blur::{BlurParams, Refraction, Tone},
};

/// The `koema_effects_manager_v1` global.
pub struct EffectsGlobal;

pub fn create_global(dh: &DisplayHandle) -> GlobalId {
    dh.create_global::<State, KoemaEffectsManagerV1, _>(3, EffectsGlobal)
}

impl GlobalDispatch2<KoemaEffectsManagerV1, State> for EffectsGlobal {
    fn bind(
        &self,
        _state: &mut State,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<KoemaEffectsManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager = data_init.init(resource, EffectsManager);
        manager.supported_effect(koema_effects_manager_v1::Effect::Blur);
        if manager.version() >= 2 {
            manager.supported_effect(koema_effects_manager_v1::Effect::LiquidGlass);
        }
        if manager.version() >= 3 {
            manager.supported_effect(koema_effects_manager_v1::Effect::BackdropTone);
        }
    }

    /// Other clients are not told the global exists; binding it anyway is a protocol error.
    fn can_view(&self, client: &Client) -> bool {
        client
            .get_data::<ClientState>()
            .is_some_and(|data| data.is_koema_shell)
    }
}

/// What a Vidro Líquido adds to the Desfoque under it, as the client asked: intensities in
/// thousandths, colours `0xRRGGBBAA` not premultiplied, lengths surface-local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glass {
    pub refraction: Refraction,
    pub rim: u32,
    pub rim_width: i32,
    pub rim_color: u32,
    pub shadow: u32,
    pub shadow_size: i32,
    pub shadow_color: u32,
}

/// The Efeitos de Fundo of a surface, double-buffered. The region is surface-local. One effect
/// at a time: a Vidro Líquido is `blur` with `glass` beside it, and a Desfoque has no `glass`.
/// The `tone` of what they show is a state of its own: it stays through a change of effect.
#[derive(Debug, Clone, Default)]
struct EffectsCachedState {
    blur: Option<BlurParams>,
    glass: Option<Glass>,
    tone: Tone,
}

impl Cacheable for EffectsCachedState {
    fn commit(&mut self, _dh: &DisplayHandle) -> Self {
        self.clone()
    }

    fn merge_into(self, into: &mut Self, _dh: &DisplayHandle) {
        *into = self;
    }
}

/// Set while the surface has a `koema_surface_effects_v1` object.
#[derive(Default)]
struct HasEffectsObject(AtomicBool);

pub struct EffectsManager;

impl Dispatch2<KoemaEffectsManagerV1, State> for EffectsManager {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        manager: &KoemaEffectsManagerV1,
        request: koema_effects_manager_v1::Request,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        if let koema_effects_manager_v1::Request::GetSurfaceEffects { id, surface } = request {
            let taken = with_states(&surface, |states| {
                states
                    .data_map
                    .get_or_insert_threadsafe(HasEffectsObject::default)
                    .0
                    .swap(true, Ordering::AcqRel)
            });
            if taken {
                manager.post_error(
                    koema_effects_manager_v1::Error::EffectsExist,
                    "the wl_surface already has a koema_surface_effects_v1",
                );
            } else {
                data_init.init(id, SurfaceEffects(Mutex::new(surface.downgrade())));
            }
        }
    }
}

pub struct SurfaceEffects(Mutex<Weak<WlSurface>>);

impl Dispatch2<KoemaSurfaceEffectsV1, State> for SurfaceEffects {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        effects: &KoemaSurfaceEffectsV1,
        request: koema_surface_effects_v1::Request,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        // inert once the surface is gone
        let Ok(surface) = self.0.lock().unwrap().upgrade() else {
            return;
        };
        let blur = |x, y, width: i32, height: i32, corner_radius, strength| {
            if width <= 0 || height <= 0 {
                effects.post_error(
                    koema_surface_effects_v1::Error::InvalidRegion,
                    format!("effect region {width}x{height}: width and height must be positive"),
                );
                return None;
            }
            Some(BlurParams {
                region: Rectangle::new((x, y).into(), (width, height).into()),
                corner_radius: length(corner_radius),
                strength,
            })
        };
        let pending = |change: &dyn Fn(&mut EffectsCachedState)| {
            with_states(&surface, |states| {
                change(states.cached_state.get::<EffectsCachedState>().pending())
            })
        };
        match request {
            koema_surface_effects_v1::Request::SetBlur {
                x,
                y,
                width,
                height,
                corner_radius,
                strength,
            } => {
                let Some(blur) = blur(x, y, width, height, corner_radius, strength) else {
                    return;
                };
                pending(&|state| {
                    *state = EffectsCachedState {
                        blur: Some(blur),
                        glass: None,
                        tone: state.tone,
                    }
                });
            }
            koema_surface_effects_v1::Request::SetLiquidGlass {
                x,
                y,
                width,
                height,
                corner_radius,
                blur_strength,
                refraction,
                refraction_width,
                rim,
                rim_width,
                rim_color,
                shadow,
                shadow_size,
                shadow_color,
            } => {
                let Some(blur) = blur(x, y, width, height, corner_radius, blur_strength) else {
                    return;
                };
                let glass = Glass {
                    refraction: Refraction {
                        width: length(refraction_width),
                        intensity: refraction,
                    },
                    rim,
                    rim_width: length(rim_width),
                    rim_color,
                    shadow,
                    shadow_size: length(shadow_size),
                    shadow_color,
                };
                pending(&|state| {
                    *state = EffectsCachedState {
                        blur: Some(blur),
                        glass: Some(glass),
                        tone: state.tone,
                    }
                });
            }
            koema_surface_effects_v1::Request::UnsetBlur => pending(&|state| {
                if state.glass.is_none() {
                    state.blur = None;
                }
            }),
            koema_surface_effects_v1::Request::UnsetLiquidGlass => pending(&|state| {
                if state.glass.is_some() {
                    (state.blur, state.glass) = (None, None);
                }
            }),
            koema_surface_effects_v1::Request::SetBackdropTone {
                luminance,
                strength,
                saturation,
            } => pending(&|state| {
                state.tone = Tone {
                    luminance,
                    strength,
                    saturation,
                }
                .held();
            }),
            koema_surface_effects_v1::Request::Destroy => {
                with_states(&surface, |states| {
                    if let Some(flag) = states.data_map.get::<HasEffectsObject>() {
                        flag.0.store(false, Ordering::Release);
                    }
                });
                pending(&|state| *state = EffectsCachedState::default());
            }
            _ => {}
        }
    }
}

fn length(units: u32) -> i32 {
    units.min(i32::MAX as u32) as i32
}

/// The Desfoque to draw behind `surface`, as of its last commit: surface-local, and cut to the
/// surface's current size, so it never reaches beyond the surface. `None` without a buffer.
/// A Vidro Líquido has one too, under the glass: see [`surface_glass`].
pub fn surface_blur(surface: &WlSurface) -> Option<BlurParams> {
    let size = with_renderer_surface_state(surface, |state| state.surface_size()).flatten()?;
    let blur = with_states(surface, |states| {
        states.cached_state.get::<EffectsCachedState>().current().blur
    })?;
    Some(BlurParams {
        region: blur.region.intersection(Rectangle::from_size(size))?,
        ..blur
    })
}

/// What the Vidro Líquido of `surface` adds to its [`surface_blur`], as of its last commit:
/// `None` for a Desfoque or no effect. The rim and the shadow are kept for when they are drawn.
pub fn surface_glass(surface: &WlSurface) -> Option<Glass> {
    surface_blur(surface)?;
    with_states(surface, |states| {
        states.cached_state.get::<EffectsCachedState>().current().glass
    })
}

/// The tone of what the Desfoque or Vidro Líquido of `surface` shows, as of its last commit:
/// neutral unless the client asked for one (a client of the Protocolo Koema before version 3
/// cannot).
pub fn surface_tone(surface: &WlSurface) -> Tone {
    with_states(surface, |states| {
        states.cached_state.get::<EffectsCachedState>().current().tone
    })
}
