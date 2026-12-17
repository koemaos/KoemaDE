//! The Desfoque or Vidro Líquido the Tema in force declares for a named element, asked for from
//! Koema Comp through the Protocolo Koema's Efeitos de Fundo, bound once for the shell by
//! [`crate::koema_comp`], and asked for again when another Tema comes into force.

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
use koema_shell::theme::{Blur, Glass, Themes};
use wayland_client::{QueueHandle, protocol::wl_surface::WlSurface};

use crate::koema_comp::{KoemaComp, Received};

/// The Tema in force and the surfaces that follow it. GTK runs on this one thread.
#[derive(Default)]
struct Following {
    themes: Option<Themes>,
    surfaces: Vec<Weak<RefCell<SurfaceBlur>>>,
    /// The shell's Efeitos de Fundo, if Koema Comp offers the Desfoque.
    effects: Option<(KoemaEffectsManagerV1, QueueHandle<Received>)>,
    /// They offer the Vidro Líquido too.
    glass: bool,
    /// And the tone of what the Desfoque shows.
    tone: bool,
}

thread_local! {
    static FOLLOWING: RefCell<Following> = RefCell::default();
}

/// Asks `koema-comp`'s Efeitos de Fundo for every Desfoque from now on.
pub fn start(koema_comp: Option<&KoemaComp>) {
    let effects = koema_comp.and_then(|koema_comp| koema_comp.effects.clone());
    let glass = koema_comp.is_some_and(|koema_comp| koema_comp.glass);
    let tone = koema_comp.is_some_and(|koema_comp| koema_comp.tone);
    FOLLOWING.with_borrow_mut(|following| {
        (following.effects, following.glass, following.tone) = (effects, glass, tone)
    });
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
    /// Whether Koema Comp offers the Vidro Líquido: without it, the glass goes as its Desfoque.
    glass_offered: bool,
    /// Whether Koema Comp offers the tone: without it, a Tema's luminosity and saturation are left
    /// out.
    tone_offered: bool,
    /// Whether the window's content is drawn: a bar of the Ilha with nothing to show is there,
    /// transparent, and has no Desfoque.
    drawn: bool,
}

/// One request of the Protocolo Koema's Efeitos de Fundo for a surface.
#[derive(Debug, PartialEq)]
enum Ask {
    /// The tone of what the Desfoque shows: luminance, strength and saturation, in thousandths.
    Tone(u32, u32, u32),
    Glass(Blur, Glass),
    Blur(Blur),
    UnsetBlur,
    UnsetGlass,
}

/// What to ask of Koema Comp for a surface of `size` with `blur`, drawn or not, given what Koema Comp
/// offers: the Vidro Líquido (`glass_offered`) and the tone (`tone_offered`). The tone goes
/// before the effect it is for, and only to a Koema Comp that offers it; one that does not is asked
/// as it always was.
fn asks(
    blur: Option<Blur>,
    (width, height): (i32, i32),
    drawn: bool,
    glass_offered: bool,
    tone_offered: bool,
) -> Vec<Ask> {
    match blur.and_then(|blur| blur.as_offered(glass_offered)) {
        Some(blur) if width > 0 && height > 0 && drawn => {
            let (luminance, strength, saturation) = blur.tone.thousandths();
            (tone_offered.then_some(Ask::Tone(luminance, strength, saturation)))
                .into_iter()
                .chain([match blur.glass {
                    Some(glass) => Ask::Glass(blur, glass),
                    None => Ask::Blur(blur),
                }])
                .collect()
        }
        // each takes away only its own kind of effect
        _ if glass_offered => vec![Ask::UnsetBlur, Ask::UnsetGlass],
        _ => vec![Ask::UnsetBlur],
    }
}

impl SurfaceBlur {
    /// Takes effect with GTK's next commit of the surface.
    fn send(&self) {
        let Some(effects) = &self.effects else { return };
        let (width, height) = self.size;
        let thousandths = |fraction: f64| (fraction * 1000.0).round() as u32;
        let asks = asks(
            self.blur,
            self.size,
            self.drawn,
            self.glass_offered,
            self.tone_offered,
        );
        for ask in asks {
            match ask {
                Ask::Tone(luminance, strength, saturation) => {
                    effects.set_backdrop_tone(luminance, strength, saturation)
                }
                Ask::Glass(blur, glass) => effects.set_liquid_glass(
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
                Ask::Blur(blur) => effects.set_blur(0, 0, width, height, blur.corner_radius, blur.steps()),
                Ask::UnsetBlur => effects.unset_blur(),
                Ask::UnsetGlass => effects.unset_liquid_glass(),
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
        // Koema Comp offered wp_viewporter), so commit here, between GTK's frames, where GTK has
        // nothing pending on the surface
        self.surface.commit();
    }
}

/// Asks for the Desfoque the Tema in force declares for `element` over the whole window, from
/// when it is mapped, and keeps the request in sync with the window's size and the Tema. Does
/// nothing when Koema Comp does not offer the Protocolo Koema to this connection (a shell started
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
        eprintln!("{}", gettext("Koema Shell: o Koema Comp não ofereceu o Desfoque"));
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
    let ((manager, qh), glass_offered, tone_offered) = FOLLOWING
        .with_borrow(|following| Some((following.effects.clone()?, following.glass, following.tone)))?;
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
        tone_offered,
        drawn,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use koema_shell::theme::Tone;

    fn dark() -> Blur {
        Blur {
            strength: 0.375,
            corner_radius: 12,
            glass: Some(Glass::default()),
            tone: Tone {
                luminance: 0.12,
                strength: 0.75,
                saturation: 1.25,
            },
        }
    }

    #[test]
    fn the_tone_goes_before_its_effect_to_a_koema_comp_that_offers_it() {
        let size = (300, 400);
        assert_eq!(
            asks(Some(dark()), size, true, true, true),
            vec![Ask::Tone(120, 750, 1250), Ask::Glass(dark(), Glass::default())]
        );
        let blur = Blur {
            glass: None,
            ..dark()
        };
        assert_eq!(
            asks(Some(blur), size, true, false, true),
            vec![Ask::Tone(120, 750, 1250), Ask::Blur(blur)],
            "a Desfoque alone has its tone too"
        );
        // a Tema with none asks for the neutral one, so a tone of the Tema before does not stay
        let plain = Blur {
            tone: Tone::default(),
            ..dark()
        };
        assert_eq!(
            asks(Some(plain), size, true, true, true)[0],
            Ask::Tone(500, 0, 1000)
        );
    }

    #[test]
    fn a_koema_comp_before_the_tone_is_asked_as_it_always_was() {
        let size = (300, 400);
        // the Vidro Líquido at version 2, none of the tone at version 3
        assert_eq!(
            asks(Some(dark()), size, true, true, false),
            vec![Ask::Glass(dark(), Glass::default())]
        );
        // and at version 1 the glass is its Desfoque
        let blur = Blur {
            glass: None,
            ..dark()
        };
        assert_eq!(
            asks(Some(dark()), size, true, false, false),
            vec![Ask::Blur(blur)]
        );
    }

    #[test]
    fn with_nothing_to_draw_it_takes_the_effects_away_and_asks_for_no_tone() {
        let size = (300, 400);
        assert_eq!(
            asks(Some(dark()), size, false, true, true),
            vec![Ask::UnsetBlur, Ask::UnsetGlass]
        );
        assert_eq!(
            asks(None, size, true, true, true),
            vec![Ask::UnsetBlur, Ask::UnsetGlass]
        );
        assert_eq!(asks(None, size, true, false, false), vec![Ask::UnsetBlur]);
        assert_eq!(
            asks(Some(dark()), (0, 0), true, true, true),
            vec![Ask::UnsetBlur, Ask::UnsetGlass]
        );
    }
}
