//! The Ilha's privacy Widget as a view: a button with an icon for each thing in use, always in the
//! order microphone, camera, screen, and gone from the Ilha while nothing is. Every name given
//! with `add_css_class` here is a Tema's name for that element, documented in
//! `themes/koema-escuro.css`. The Painel de Configurações' preview of the Ilha builds the same
//! view from a made-up [`Uses`].

use gettextrs::gettext;
use gtk4::{self as gtk, gio, prelude::*};

use super::{Kind, Uses, Who};

/// The Tema's name for the Widget.
const CLASS: &str = "island-privacy";

/// The name of the Widget, which a screen reader reads before what it holds.
pub fn name() -> String {
    gettext("Privacidade")
}

/// A view showing `uses`: [`show_privacy`] changes it.
pub fn island_privacy(uses: &Uses) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    for kind in Kind::ALL {
        let icon = gtk::Image::from_gicon(&gio::ThemedIcon::from_names(kind.icons()));
        icon.add_css_class("island-privacy-icon");
        icon.add_css_class(&format!("island-privacy-{}", kind.class()));
        content.append(&icon);
    }
    let button = gtk::Button::builder().child(&content).build();
    button.add_css_class("flat");
    button.add_css_class(CLASS);
    button.update_property(&[gtk::accessible::Property::Label(&name())]);
    show_privacy(&button, uses);
    button
}

/// What the Widget shows in the Painel de Configurações' preview of the Ilha, standing still: the
/// microphone and the camera in use.
pub fn sample() -> Uses {
    let who = |name: &str| Who {
        name: name.to_owned(),
        icon: crate::volume::FALLBACK_ICON.to_owned(),
    };
    Uses {
        microphone: Some(vec![who("Firefox")]),
        camera: Some(vec![who("Firefox")]),
        screen: Some(false),
    }
}

/// Shows `uses` on a view made by [`island_privacy`]: the icon of each thing in use and no other,
/// the whole Widget gone while nothing is, its tooltip and its description for a screen reader.
pub fn show_privacy(button: &gtk::Button, uses: &Uses) {
    let content = button.child().expect("the box of icons");
    let icons = std::iter::successors(content.first_child(), |icon| icon.next_sibling());
    for (icon, kind) in icons.zip(Kind::ALL) {
        icon.set_visible(uses.is_in_use(kind));
    }
    button.set_visible(uses.any());
    let tooltip = uses.tooltip();
    button.set_tooltip_text(Some(tooltip.as_str()).filter(|tip| !tip.is_empty()));
    button.update_property(&[gtk::accessible::Property::Description(&uses.spoken())]);
}
