//! The volume, microphone, brightness and media keys: Koema Comp takes them as shortcuts and tells
//! the Shell, which changes the same volume, brightness and players as the Ajustes rápidos and
//! the media Widget, and shows what changed in an indicator ([`koema_shell::osd`]) at the bottom
//! of the monitor the user is on. The indicator is its own layer surface, above everything, that
//! takes no input and goes by itself; it is no Notificação, so the Histórico never hears of it.

use std::{cell::RefCell, rc::Rc, time::Duration};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use koema_protocol::client::koema_shell_v1::MediaKey;
use koema_shell::{
    exclusive::{Exclusive, Step},
    media::Button,
    osd::{self, Indicator},
};

use crate::{
    bar::{brightness::Brightnesses, media::Media, volume::Volumes},
    koema_comp::KoemaComp,
};

/// The Tema's name for the indicator, its bar and its words.
const CLASS: &str = "key-indicator";
/// How long the indicator stays after the last key.
const STAYS: Duration = Duration::from_millis(1500);
/// The milliseconds a test gives the indicator to hold it on the screen longer than it stays: what
/// it reads from the screen is then still there when a loaded machine reads it, late.
const STAYS_ENV: &str = "KOEMA_KEY_INDICATOR_MS";

/// [`STAYS`], or what [`STAYS_ENV`] says.
fn stays() -> Duration {
    let wanted = std::env::var(STAYS_ENV)
        .ok()
        .and_then(|millis| millis.parse().ok());
    wanted.map_or(STAYS, Duration::from_millis)
}
/// Between the indicator and the monitor's bottom edge.
const MARGIN: i32 = 96;

thread_local! {
    /// Under every Tema: a Tema written before the indicator existed still leaves it legible.
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(
            ".key-indicator { padding: 14px 18px; border-radius: 14px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); }",
        );
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_FALLBACK);
        }
        provider
    };
}

/// The indicator on screen, if it is.
#[derive(Default)]
struct Shown {
    on: Option<gdk::Monitor>,
    window: Option<gtk::Window>,
    icon: Option<gtk::Image>,
    bar: Option<gtk::ProgressBar>,
    label: Option<gtk::Label>,
    timer: Option<glib::SourceId>,
}

/// Does what Koema Comp tells of the keys, now and from now on.
pub fn follow(
    koema_comp: &Rc<KoemaComp>,
    volumes: Volumes,
    brightnesses: Brightnesses,
    media: Media,
    exclusive: Option<Exclusive>,
) {
    let shown: Rc<RefCell<Shown>> = Rc::default();
    let weak = Rc::downgrade(koema_comp);
    koema_comp.on_dispatch(move |_| {
        let Some(koema_comp) = weak.upgrade() else {
            return;
        };
        let keys = std::mem::take(&mut koema_comp.received.borrow_mut().media_keys);
        for key in keys {
            let indicator = match key {
                MediaKey::VolumeUp => volume_key(&exclusive, &volumes, true, &shown, &monitor_of(&koema_comp)),
                MediaKey::VolumeDown => volume_key(&exclusive, &volumes, false, &shown, &monitor_of(&koema_comp)),
                MediaKey::VolumeMute => Some(volumes.key_mute()),
                MediaKey::MicrophoneMute => Some(volumes.key_microphone()),
                MediaKey::BrightnessUp => brightnesses.key(true),
                MediaKey::BrightnessDown => brightnesses.key(false),
                MediaKey::PlayPause => press(&media, Button::PlayPause),
                MediaKey::Next => press(&media, Button::Next),
                MediaKey::Previous => press(&media, Button::Previous),
                MediaKey::Stop => press(&media, Button::Stop),
                _ => None,
            };
            if let Some(indicator) = indicator {
                show(&shown, &monitor_of(&koema_comp), &indicator);
            }
        }
    });
}

/// A volume key: the device a player holds in the exclusive mode takes the step; with no such
/// player, or one that does not answer in time, it is the system volume's. The first is shown when
/// the player has answered, so nothing is returned for it.
fn volume_key(
    exclusive: &Option<Exclusive>,
    volumes: &Volumes,
    up: bool,
    shown: &Rc<RefCell<Shown>>,
    monitor: &Option<gdk::Monitor>,
) -> Option<Indicator> {
    let Some(exclusive) = exclusive.as_ref().filter(|exclusive| exclusive.held().is_some()) else {
        return Some(volumes.key(up));
    };
    let (volumes, shown, monitor) = (volumes.clone(), shown.clone(), monitor.clone());
    exclusive.step(up, move |step| {
        let indicator = match step {
            Step::Moved(held) | Step::NoControl(held) => {
                let indicator = osd::device_volume(&held);
                koema_shell::accessibility::say(&indicator.text);
                indicator
            }
            Step::NotHeld => volumes.key(up),
        };
        show(&shown, &monitor, &indicator);
    });
    None
}

/// The monitor Koema Comp says the user is on; the first one if it says none.
pub(super) fn monitor_of(koema_comp: &KoemaComp) -> Option<gdk::Monitor> {
    let monitors = gdk::Display::default()?.monitors();
    let active = koema_comp.received.borrow().active_output.clone();
    let found = active.and_then(|output| {
        monitors.iter::<gdk::Monitor>().flatten().find(|monitor| {
            monitor
                .downcast_ref::<gdk4_wayland::WaylandMonitor>()
                .and_then(|monitor| monitor.wl_output())
                .as_ref()
                == Some(&output)
        })
    });
    found.or_else(|| monitors.item(0).and_downcast())
}

/// Asks the player shown; a media key has nothing to show, the media Widget does.
fn press(media: &Media, button: Button) -> Option<Indicator> {
    media.press(button);
    None
}

/// Shows `indicator` on `monitor`, in the window of the last key if it is there, and goes
/// [`STAYS`] after this one.
fn show(shown: &Rc<RefCell<Shown>>, monitor: &Option<gdk::Monitor>, indicator: &Indicator) {
    let mut now = shown.borrow_mut();
    let stale = now.window.is_none() || now.on != *monitor;
    if stale {
        if let Some(window) = now.window.take() {
            window.destroy();
        }
        *now = Shown::default();
        let (window, icon, bar, label) = build(monitor.as_ref());
        now.on = monitor.clone();
        (now.window, now.icon, now.bar, now.label) = (Some(window), Some(icon), Some(bar), Some(label));
    }
    let (Some(window), Some(icon), Some(bar), Some(label)) = (
        now.window.clone(),
        now.icon.clone(),
        now.bar.clone(),
        now.label.clone(),
    ) else {
        return;
    };
    icon.set_icon_name(Some(indicator.icon));
    label.set_label(&indicator.text);
    bar.set_visible(indicator.level.is_some());
    bar.set_fraction(indicator.level.unwrap_or(0.0));
    window.present();
    if let Some(timer) = now.timer.take() {
        timer.remove();
    }
    let (weak, state) = (window.downgrade(), Rc::downgrade(shown));
    now.timer = Some(glib::timeout_add_local_once(stays(), move || {
        // hidden, not destroyed: the window is kept for the next key, on the same monitor
        if let Some(window) = weak.upgrade() {
            window.set_visible(false);
        }
        if let Some(state) = state.upgrade() {
            state.borrow_mut().timer = None;
        }
    }));
}

fn build(monitor: Option<&gdk::Monitor>) -> (gtk::Window, gtk::Image, gtk::ProgressBar, gtk::Label) {
    FALLBACK.with(|_| ());
    let window = gtk::Window::new();
    window.set_title(Some(&gettext("Indicador de teclas")));
    window.init_layer_shell(); // before the window is realised
    window.set_monitor(monitor);
    window.set_layer(Layer::Overlay);
    window.set_namespace(Some("koema-osd"));
    window.set_anchor(Edge::Bottom, true);
    window.set_margin(Edge::Bottom, MARGIN);
    window.set_default_size(0, 0);
    // the indicator draws everything, as the bar does
    window.remove_css_class("background");
    // nothing under it is covered: a click goes through to what is below
    // (at map, after GTK has set its own, and each time the window is shown again)
    window.connect_map(|window| {
        if let Some(surface) = window.surface() {
            surface.set_input_region(Some(&gtk::cairo::Region::create()));
        }
    });

    let content = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    content.add_css_class(CLASS);
    let icon = gtk::Image::new();
    icon.set_pixel_size(32);
    icon.add_css_class("key-indicator-icon");
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.set_valign(gtk::Align::Center);
    let label = gtk::Label::new(None);
    label.add_css_class("key-indicator-label");
    label.set_xalign(0.0);
    // a device name as long as some cards give is cut, not allowed to widen the indicator off the screen
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    label.set_max_width_chars(40);
    let bar = gtk::ProgressBar::new();
    bar.add_css_class("key-indicator-bar");
    bar.set_size_request(220, -1);
    column.append(&label);
    column.append(&bar);
    content.append(&icon);
    content.append(&column);
    window.set_child(Some(&content));
    (window, icon, bar, label)
}
