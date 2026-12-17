//! The papel de parede on each monitor: a layer surface on the Background layer, over the whole
//! monitor, showing the image in force ([`koema_shell::wallpaper`]) in its mode, on the colour.

use std::cell::RefCell;

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use koema_config::FileError;
use koema_config::appearance::Mode;
use koema_shell::{
    theme::Themes,
    wallpaper::{InForce, Source, plumagem},
};

thread_local! {
    /// The image and the mode in force, and every monitor's picture.
    static SHOWN: RefCell<(InForce<gdk::Texture>, Mode, Vec<glib::WeakRef<gtk::Picture>>)> =
        RefCell::new((InForce::default(), Mode::Fill, Vec::new()));
    /// The colour, over the background a Tema or GTK's theme gives a window.
    static COLOR: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                crate::TEMA_PRIORITY + 1,
            );
        }
        provider
    };
}

/// Shows `themes`' papel de parede on every monitor, now and from now on. An image that does not
/// open leaves the one shown, and is its error.
pub fn follow(themes: &Themes) -> Result<(), FileError> {
    let wallpaper = themes.wallpaper();
    let [r, g, b] = wallpaper.color;
    COLOR.with(|provider| {
        provider.load_from_string(&format!(
            "window.koema-wallpaper {{ background: #{r:02x}{g:02x}{b:02x}; }}"
        ))
    });
    SHOWN.with_borrow_mut(|(in_force, mode, pictures)| {
        // shortcut: decodes the whole image on GTK's thread, so the bar stops for a big one;
        // decode it scaled on another thread (gdk-pixbuf) if that shows
        let decode = |source: &Source| match source {
            Source::File(file) => gdk::Texture::from_filename(file),
            Source::Plumagem(scheme) => {
                gdk::Texture::from_bytes(&glib::Bytes::from_static(plumagem(*scheme)))
            }
        };
        let result = in_force.follow(&koema_config::dir(), wallpaper, themes.color_scheme(), |source| {
            decode(source).map_err(|error| error.to_string())
        });
        *mode = wallpaper.mode;
        pictures.retain(|picture| {
            picture
                .upgrade()
                .inspect(|picture| show(picture, in_force, *mode))
                .is_some()
        });
        result
    })
}

fn show(picture: &gtk::Picture, in_force: &InForce<gdk::Texture>, mode: Mode) {
    picture.set_paintable(in_force.image());
    picture.set_content_fit(match mode {
        Mode::Fill => gtk::ContentFit::Cover,
        Mode::Fit => gtk::ContentFit::Contain,
        // shortcut: an image bigger than the monitor is shrunk instead of cropped, and one pixel
        // of it is one logical pixel, two device pixels at scale 2; draw it in a widget of our
        // own if that matters
        Mode::Center => gtk::ContentFit::ScaleDown,
    });
}

/// The papel de parede on `monitor`, which goes away with it.
pub fn build(app: &gtk::Application, monitor: &gdk::Monitor) {
    let window = gtk::ApplicationWindow::new(app);
    window.set_title(Some(&crate::on_monitor(&gettext("Papel de parede"), monitor)));
    window.init_layer_shell(); // before the window is realised
    window.set_monitor(Some(monitor));
    // as the bar does: never moved to another monitor
    monitor.connect_invalidate(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    window.set_respect_close(true);
    window.set_layer(Layer::Background);
    window.set_namespace(Some("koema-wallpaper"));
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    // the whole monitor, behind the bar's strip too, which its Desfoque blurs
    window.set_exclusive_zone(-1);
    // the size Koema Comp gives, never the image's
    window.set_default_size(0, 0);
    window.add_css_class("koema-wallpaper");
    let picture = gtk::Picture::new();
    SHOWN.with_borrow_mut(|(in_force, mode, pictures)| {
        show(&picture, in_force, *mode);
        pictures.push(picture.downgrade());
    });
    window.set_child(Some(&picture));
    window.present();
}
