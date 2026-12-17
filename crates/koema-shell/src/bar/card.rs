//! The small card the Shell says a change with, as the Tiling's and the Caps Lock's: an icon and
//! a few words in a layer surface of its own, at the bottom of a monitor or under the Ilha, that
//! takes no input, fades in and out by the Regra de movimento and goes by itself. It is no
//! Notificação: the Histórico never hears of it.
use crate::koema_comp::KoemaComp;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// How long the card stays after the change: the fade in and out are in this.
const STAYS: Duration = Duration::from_millis(1300);
/// The milliseconds a test gives the card to hold it on the screen longer than it stays: what it
/// reads from the screen is then still there when a loaded machine reads it, late.
const STAYS_ENV: &str = "KOEMA_TILING_CARD_MS";
/// How long it takes to go: the Regra de movimento's normal time.
const FADE: Duration = koema_config::movement::NORMAL;
/// Between the card and the monitor's bottom edge, as the indicator of the keys has it.
const MARGIN_BOTTOM: i32 = 96;
/// Between the card and the Ilha, whose bars reserve their room.
const MARGIN_TOP: i32 = 8;

/// The card on screen, if it is.
#[derive(Default)]
struct Shown {
    on: Option<(Option<gdk::Monitor>, bool)>,
    window: Option<gtk::Window>,
    content: Option<gtk::Box>,
    icon: Option<gtk::Widget>,
    label: Option<gtk::Label>,
    timer: Option<glib::SourceId>,
}

pub struct Card {
    /// The Tema's name for the card; it is a `.key-indicator` too.
    class: &'static str,
    title: String,
    icon: fn() -> gtk::Widget,
    shown: Rc<RefCell<Shown>>,
}

/// [`STAYS`], or what [`STAYS_ENV`] says.
fn stays() -> Duration {
    let wanted = std::env::var(STAYS_ENV)
        .ok()
        .and_then(|millis| millis.parse().ok());
    wanted.map_or(STAYS, Duration::from_millis)
}

impl Card {
    /// A card the Tema styles as `class`, with the window title `title` and the icon `icon` makes.
    /// Under every Tema: a Tema written before the card existed still leaves it legible.
    pub fn new(class: &'static str, title: String, icon: fn() -> gtk::Widget) -> Self {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(&format!(
            ".{class} {{ padding: 14px 18px; border-radius: 14px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); }}"
        ));
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_FALLBACK,
            );
        }
        Self {
            class,
            title,
            icon,
            shown: Rc::default(),
        }
    }

    /// Says `text` on `monitor`, in the card of the last change if it is there, and to a screen
    /// reader; `set_icon` draws the icon. Under the Ilha, born from the widget given and told to
    /// `koema-comp`, when `ilha` is; else at the bottom.
    pub fn show(
        &self,
        monitor: Option<gdk::Monitor>,
        ilha: Option<(&KoemaComp, gtk::Widget)>,
        text: &str,
        set_icon: impl FnOnce(&gtk::Widget),
    ) {
        let mut now = self.shown.borrow_mut();
        let place = (monitor, ilha.is_some());
        if now.window.is_none() || now.on.as_ref() != Some(&place) {
            if let Some(window) = now.window.take() {
                window.destroy();
            }
            *now = Shown::default();
            let (window, content, icon, label) = self.build(&place);
            now.on = Some(place);
            (now.window, now.content, now.icon, now.label) =
                (Some(window), Some(content), Some(icon), Some(label));
        }
        let (Some(window), Some(content), Some(icon), Some(label)) = (
            now.window.clone(),
            now.content.clone(),
            now.icon.clone(),
            now.label.clone(),
        ) else {
            return;
        };
        set_icon(&icon);
        label.set_label(text);
        // said aloud
        label.announce(text, gtk::AccessibleAnnouncementPriority::Medium);
        // told, before it has its layer surface, what it is born from and goes back into, as an
        // Aviso is
        if let Some((koema_comp, origin)) = ilha {
            gtk::prelude::WidgetExt::realize(&window);
            let surface = window.surface().and_then(|surface| {
                use gdk4_wayland::prelude::WaylandSurfaceExtManual;
                surface
                    .downcast_ref::<gdk4_wayland::WaylandSurface>()?
                    .wl_surface()
            });
            if let Some(surface) = surface {
                koema_comp.set_panel_origin(&surface, &origin);
            }
        }
        window.present();
        if let Some(timer) = now.timer.take() {
            timer.remove();
        }
        // after it is on the screen, so that the fade in has something to start from; with "Menos
        // movimento" GTK takes the transitions out and the card is simply there
        let weak = content.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(content) = weak.upgrade() {
                content.add_css_class("shown");
            }
        });
        let (weak, state) = (window.downgrade(), Rc::downgrade(&self.shown));
        now.timer = Some(glib::timeout_add_local_once(
            stays().saturating_sub(FADE),
            move || {
                let (Some(window), Some(state)) = (weak.upgrade(), state.upgrade()) else {
                    return;
                };
                if let Some(content) = state.borrow().content.clone() {
                    content.remove_css_class("shown");
                }
                let animated =
                    gtk::Settings::default().is_some_and(|settings| settings.is_gtk_enable_animations());
                let wait = if animated { FADE } else { Duration::ZERO };
                let weak = Rc::downgrade(&state);
                let timer = glib::timeout_add_local_once(wait, move || {
                    // hidden, not destroyed: the window is kept for the next change, on the same monitor
                    window.set_visible(false);
                    if let Some(state) = weak.upgrade() {
                        state.borrow_mut().timer = None;
                    }
                });
                state.borrow_mut().timer = Some(timer);
            },
        ));
    }

    fn build(
        &self,
        (monitor, under_the_ilha): &(Option<gdk::Monitor>, bool),
    ) -> (gtk::Window, gtk::Box, gtk::Widget, gtk::Label) {
        let window = gtk::Window::new();
        window.set_title(Some(&self.title));
        window.init_layer_shell(); // before the window is realised
        window.set_monitor(monitor.as_ref());
        window.set_layer(Layer::Overlay);
        window.set_namespace(Some("koema-osd"));
        // hung from the top edge, which is how Koema Comp knows it is born from the Ilha
        if *under_the_ilha {
            window.set_anchor(Edge::Top, true);
            window.set_margin(Edge::Top, MARGIN_TOP);
        } else {
            window.set_anchor(Edge::Bottom, true);
            window.set_margin(Edge::Bottom, MARGIN_BOTTOM);
        }
        window.set_default_size(0, 0);
        // the card draws everything, as the bar does
        window.remove_css_class("background");
        // nothing under it is covered: a click goes through to what is below
        window.connect_map(|window| {
            if let Some(surface) = window.surface() {
                surface.set_input_region(Some(&gtk::cairo::Region::create()));
            }
        });
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        content.add_css_class("key-indicator");
        content.add_css_class(self.class);
        let icon = (self.icon)();
        let label = gtk::Label::new(None);
        label.add_css_class("key-indicator-label");
        label.set_xalign(0.0);
        content.append(&icon);
        content.append(&label);
        window.set_child(Some(&content));
        (window, content, icon, label)
    }
}
