//! The Desfoque or Vidro Líquido the Tema in force declares for a named element, asked for from
//! koemaWM through the Protocolo Koema's Efeitos de Fundo, bound once for the shell by
//! [`crate::koemawm`], and asked for again when another Tema comes into force.

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use gdk4_wayland::prelude::WaylandSurfaceExtManual;
use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_protocol::client::{
    koema_effects_manager_v1::KoemaEffectsManagerV1, koema_surface_effects_v1::KoemaSurfaceEffectsV1,
};
use koema_shell::theme::{Blur, Themes};
use wayland_client::{QueueHandle, protocol::wl_surface::WlSurface};

use crate::koemawm::{Koemawm, Received};

/// The Tema in force and the surfaces that follow it. GTK runs on this one thread.
#[derive(Default)]
struct Following {
    themes: Option<Themes>,
    surfaces: Vec<Weak<RefCell<SurfaceBlur>>>,
    /// The shell's Efeitos de Fundo, if koemaWM offers the Desfoque.
    effects: Option<(KoemaEffectsManagerV1, QueueHandle<Received>)>,
    /// They offer the Vidro Líquido too.
    glass: bool,
}

thread_local! {
    static FOLLOWING: RefCell<Following> = RefCell::default();
}

/// Asks `koemawm`'s Efeitos de Fundo for every Desfoque from now on.
pub fn start(koemawm: Option<&Koemawm>) {
    let effects = koemawm.and_then(|koemawm| koemawm.effects.clone());
    let glass = koemawm.is_some_and(|koemawm| koemawm.glass);
    FOLLOWING.with_borrow_mut(|following| (following.effects, following.glass) = (effects, glass));
}

/// Puts `themes`' Desfoque on every surface that asked for one, and on those that ask later.
pub fn follow(themes: &Themes) {
    FOLLOWING.with_borrow_mut(|following| {
        following.surfaces.retain(|surface| {
            let Some(surface) = surface.upgrade() else {
                return false;
            };
            let mut surface = surface.borrow_mut();
            let (blur, drawn) = (themes.blur(surface.element), surface.drawn);
            surface.set(blur, drawn);
            true
        });
        following.themes = Some(themes.clone());
    });
}

fn declared(element: &str) -> Option<Blur> {
    FOLLOWING.with_borrow(|following| following.themes.as_ref()?.blur(element))
}

struct SurfaceBlur {
    /// The class of [`koema_shell::theme::ELEMENTS`] the surface draws.
    element: &'static str,
    /// `None` once GTK is about to destroy the surface.
    effects: Option<KoemaSurfaceEffectsV1>,
    /// GTK's.
    surface: WlSurface,
    /// The surface size: the region is the whole surface.
    size: (i32, i32),
    blur: Option<Blur>,
    /// Whether koemaWM offers the Vidro Líquido: without it, the glass goes as its Desfoque.
    glass_offered: bool,
    /// Whether the window's content is drawn: a bar of the Ilha with nothing to show is there,
    /// transparent, and has no Desfoque.
    drawn: bool,
}

impl SurfaceBlur {
    /// Takes effect with GTK's next commit of the surface.
    fn send(&self) {
        let Some(effects) = &self.effects else { return };
        let (width, height) = self.size;
        let thousandths = |fraction: f64| (fraction * 1000.0).round() as u32;
        match self.blur.and_then(|blur| blur.as_offered(self.glass_offered)) {
            Some(blur) if width > 0 && height > 0 && self.drawn => match blur.glass {
                Some(glass) => effects.set_liquid_glass(
                    0,
                    0,
                    width,
                    height,
                    blur.corner_radius,
                    blur.steps(),
                    thousandths(glass.refraction),
                    glass.refraction_width,
                    thousandths(glass.rim),
                    glass.rim_width,
                    glass.rim_color,
                    thousandths(glass.shadow),
                    glass.shadow_size,
                    glass.shadow_color,
                ),
                None => effects.set_blur(0, 0, width, height, blur.corner_radius, blur.steps()),
            },
            _ => {
                // each takes away only its own kind of effect
                effects.unset_blur();
                if self.glass_offered {
                    effects.unset_liquid_glass();
                }
            }
        }
    }

    fn set(&mut self, blur: Option<Blur>, drawn: bool) {
        if (blur, drawn) == (self.blur, self.drawn) || self.effects.is_none() {
            return;
        }
        (self.blur, self.drawn) = (blur, drawn);
        self.send();
        // a commit applies it; GTK makes none for a frame that looks the same (seen once
        // koemaWM offered wp_viewporter), so commit here, between GTK's frames, where GTK has
        // nothing pending on the surface
        self.surface.commit();
    }
}

/// Asks for the Desfoque the Tema in force declares for `element` over the whole window, from
/// when it is mapped, and keeps the request in sync with the window's size and the Tema. Does
/// nothing when koemaWM does not offer the Protocolo Koema to this connection (a shell started
/// by hand).
pub fn request(window: &gtk::ApplicationWindow, element: &'static str) {
    request_while_drawn(window, element, None);
}

/// As [`request`], with no Desfoque while `content` is drawn transparent, as a bar of the Ilha
/// with nothing to show is.
pub fn request_while_drawn(
    window: &gtk::ApplicationWindow,
    element: &'static str,
    content: Option<&gtk::Widget>,
) {
    let drawn = content.is_none_or(|content| content.opacity() > 0.0);
    let Some(blur) = bind(window, element, drawn) else {
        eprintln!("{}", gettext("Koema Shell: o koemaWM não ofereceu o Desfoque"));
        return;
    };
    let blur = Rc::new(RefCell::new(blur));
    blur.borrow().send();
    window.queue_draw();
    FOLLOWING.with_borrow_mut(|following| following.surfaces.push(Rc::downgrade(&blur)));

    // GTK commits a frame at the new size right after `layout`, carrying the new region.
    let surface = window.surface().expect("a mapped window has a surface");
    surface.connect_layout(glib::clone!(
        #[strong]
        blur,
        move |_, width, height| {
            let mut blur = blur.borrow_mut();
            blur.size = (width, height);
            blur.send();
        }
    ));
    if let Some(content) = content {
        content.connect_opacity_notify(glib::clone!(
            #[strong]
            blur,
            move |content| {
                let mut blur = blur.borrow_mut();
                let declared = blur.blur;
                blur.set(declared, content.opacity() > 0.0);
            }
        ));
    }

    // a bar closed with its monitor: before GTK destroys its wl_surface, which a new Tema must
    // no longer commit
    window.connect_unrealize(move |_| {
        let mut blur = blur.borrow_mut();
        // the shell's manager stays, for the other surfaces
        if let Some(effects) = blur.effects.take() {
            effects.destroy();
        }
    });
}

fn bind(window: &gtk::ApplicationWindow, element: &'static str, drawn: bool) -> Option<SurfaceBlur> {
    let ((manager, qh), glass_offered) =
        FOLLOWING.with_borrow(|following| Some((following.effects.clone()?, following.glass)))?;
    let surface = window.surface()?;
    let wl_surface = surface
        .downcast_ref::<gdk4_wayland::WaylandSurface>()?
        .wl_surface()?;
    Some(SurfaceBlur {
        element,
        effects: Some(manager.get_surface_effects(&wl_surface, &qh, ())),
        surface: wl_surface,
        size: (surface.width(), surface.height()),
        blur: declared(element),
        glass_offered,
        drawn,
    })
}
