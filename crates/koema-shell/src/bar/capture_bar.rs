//! The Barra de captura. Koema Comp dims a monitor when the user presses the capture key and tells
//! the Shell to show the bar there (`capture_bar_show`); the Shell draws it as a layer surface named
//! `koema-capture-bar` and tells Koema Comp what the user chooses. Koema Comp takes the picture or
//! starts the recording and takes the bar down (`capture_bar_hide`); Esc is Koema Comp's.
//!
//! The bar opens in the same state every time, whatever it was left in: the target Área, the kind
//! Foto, the computer's sound on and the microphone off. Only Vídeo shows the two sound switches, and
//! with it a window cannot be chosen: a window is not recorded yet.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use wayland_client::protocol::wl_output::WlOutput;

use crate::koema_comp::{CaptureKind, CaptureTarget, KoemaComp};

/// What is left free under the bar, above the edge of the monitor (the Barra de Tarefas is not
/// covered: a layer surface keeps clear of the zones the bars reserve).
const MARGIN_BOTTOM: i32 = 24;

thread_local! {
    /// Under every Tema: a Tema written before the bar existed still leaves it legible.
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(
            ".capture-bar { padding: 10px; border-radius: 12px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); } \
             .capture-bar button:checked { background: rgba(106, 174, 240, 0.45); }",
        );
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_FALLBACK);
        }
        provider
    };
}

/// What the user chose on the bar so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub target: CaptureTarget,
    pub kind: CaptureKind,
    pub computer_sound: bool,
    pub microphone: bool,
    /// The frames per second of a video: 30 or 60.
    pub rate: u32,
}

/// What the bar tells Koema Comp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Options(CaptureKind, bool, bool),
    Rate(u32),
    Target(CaptureTarget),
    Cancel,
}

impl Choice {
    /// How every opening of the bar starts.
    pub const START: Self = Self {
        target: CaptureTarget::Area,
        kind: CaptureKind::Photo,
        computer_sound: true,
        microphone: false,
        rate: 30,
    };

    fn options(&self) -> Ask {
        Ask::Options(self.kind, self.computer_sound, self.microphone)
    }

    /// Whether `target` can be chosen now: a window is not recorded.
    pub fn allows(&self, target: CaptureTarget) -> bool {
        !(target == CaptureTarget::Window && self.kind == CaptureKind::Video)
    }

    /// A target was pressed. The whole screen is no state: it is asked for and the bar goes.
    pub fn press_target(&mut self, target: CaptureTarget) -> Vec<Ask> {
        if !self.allows(target) {
            return Vec::new();
        }
        if target != CaptureTarget::Screen {
            self.target = target;
        }
        vec![Ask::Target(target)]
    }

    /// Foto or Vídeo was pressed. A window chosen before Vídeo goes back to Área.
    pub fn press_kind(&mut self, kind: CaptureKind) -> Vec<Ask> {
        if self.kind == kind {
            return Vec::new();
        }
        self.kind = kind;
        let mut asks = vec![self.options()];
        if !self.allows(self.target) {
            self.target = CaptureTarget::Area;
            asks.push(Ask::Target(CaptureTarget::Area));
        }
        asks
    }

    pub fn press_computer_sound(&mut self) -> Vec<Ask> {
        self.computer_sound = !self.computer_sound;
        vec![self.options()]
    }

    pub fn press_rate(&mut self, rate: u32) -> Vec<Ask> {
        if self.rate == rate {
            return Vec::new();
        }
        self.rate = rate;
        vec![Ask::Rate(rate)]
    }

    pub fn press_microphone(&mut self) -> Vec<Ask> {
        self.microphone = !self.microphone;
        vec![self.options()]
    }
}

/// The bar on a monitor, with what its controls say.
struct Open {
    window: gtk::Window,
    output: WlOutput,
    shows: u32,
}

/// Draws the bar Koema Comp tells of, now and from now on.
pub fn follow(koema_comp: &Rc<KoemaComp>) {
    // before the first dispatch: the Tema's fallback must be under the window
    FALLBACK.with(|_| ());
    let shown: Rc<RefCell<Option<Open>>> = Rc::default();
    let weak = Rc::downgrade(koema_comp);
    let update = {
        let shown = shown.clone();
        move || {
            let Some(koema_comp) = weak.upgrade() else { return };
            let (told, shows) = {
                let received = koema_comp.received.borrow();
                (received.capture_bar.clone(), received.capture_bar_shows)
            };
            let mut shown = shown.borrow_mut();
            // a bar shown again, here or on another monitor, starts over
            let same = matches!((&*shown, &told), (Some(open), Some(output)) if open.shows == shows && open.output == *output);
            if same {
                return;
            }
            if let Some(open) = shown.take() {
                open.window.destroy();
            }
            if let Some(output) = told {
                *shown = build(&koema_comp, output, shows);
            }
        }
    };
    update();
    koema_comp.on_dispatch(move |_| update());
}

/// A button of the bar: an icon and a text, both its name for the screen reader.
fn button(icon: &str, text: &str, class: &str) -> (gtk::ToggleButton, gtk::Image) {
    let image = gtk::Image::from_icon_name(icon);
    image.set_visible(!icon.is_empty());
    let label = gtk::Label::new(Some(text));
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    // in the middle of a button wider than its text (the two of the frames a second)
    content.set_halign(gtk::Align::Center);
    content.append(&image);
    content.append(&label);
    let button = gtk::ToggleButton::new();
    button.set_child(Some(&content));
    button.add_css_class("capture-bar-button");
    button.add_css_class(class);
    button.update_property(&[gtk::accessible::Property::Label(text)]);
    (button, image)
}

fn group(name: &str, buttons: &[&gtk::ToggleButton]) -> gtk::Box {
    let group = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    group.add_css_class("capture-bar-group");
    group.set_accessible_role(gtk::AccessibleRole::Group);
    group.update_property(&[gtk::accessible::Property::Label(name)]);
    for button in buttons {
        group.append(*button);
    }
    group
}

/// The bar for `output`, on screen.
fn build(koema_comp: &Rc<KoemaComp>, output: WlOutput, shows: u32) -> Option<Open> {
    let monitor = gdk::Display::default()?
        .monitors()
        .iter::<gdk::Monitor>()
        .flatten()
        .find(|monitor| {
            let wayland = monitor.downcast_ref::<gdk4_wayland::WaylandMonitor>();
            wayland.and_then(|monitor| monitor.wl_output()).as_ref() == Some(&output)
        });
    let window = gtk::Window::new();
    window.set_title(Some(&gettext("Barra de captura")));
    window.init_layer_shell(); // before the window is realised
    window.set_monitor(monitor.as_ref());
    window.set_layer(Layer::Overlay);
    window.set_namespace(Some("koema-capture-bar"));
    window.set_anchor(Edge::Bottom, true);
    window.set_margin(Edge::Bottom, MARGIN_BOTTOM);
    window.set_keyboard_mode(KeyboardMode::OnDemand);
    window.set_default_size(0, 0);
    // the bar draws everything, as the bars do
    window.remove_css_class("background");

    let (area, _) = button("edit-select-all-symbolic", &gettext("Área"), "capture-bar-target");
    let (screen, _) = button(
        "video-display-symbolic",
        &gettext("Tela inteira"),
        "capture-bar-target",
    );
    let (window_target, _) = button("focus-windows-symbolic", &gettext("Janela"), "capture-bar-target");
    let (photo, _) = button("camera-photo-symbolic", &gettext("Foto"), "capture-bar-kind");
    let (video, _) = button("camera-video-symbolic", &gettext("Vídeo"), "capture-bar-kind");
    let (sound, sound_icon) = button(
        "audio-speakers-symbolic",
        &gettext("Som do computador"),
        "capture-bar-switch",
    );
    let (microphone, microphone_icon) = button(
        "audio-input-microphone-symbolic",
        &gettext("Microfone"),
        "capture-bar-switch",
    );
    let (rate30, _) = button("", "30", "capture-bar-rate");
    let (rate60, _) = button("", "60", "capture-bar-rate");
    for (button, text) in [(&rate30, gettext("30 quadros por segundo")), (&rate60, gettext("60 quadros por segundo"))] {
        button.update_property(&[gtk::accessible::Property::Label(&text)]);
        button.set_tooltip_text(Some(&text));
    }
    let close = gtk::Button::from_icon_name("window-close-symbolic");
    close.add_css_class("capture-bar-close");
    close.set_tooltip_text(Some(&gettext("Fechar a barra de captura")));
    close.update_property(&[gtk::accessible::Property::Label(&gettext(
        "Fechar a barra de captura",
    ))]);

    let separator = || {
        let separator = gtk::Separator::new(gtk::Orientation::Vertical);
        separator.add_css_class("capture-bar-separator");
        separator
    };
    let switches = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    switches.append(&separator());
    switches.append(&group(&gettext("Som da gravação"), &[&sound, &microphone]));
    let switches_here = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideRight)
        .child(&switches)
        .build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.append(&group(
        &gettext("O que capturar"),
        &[&area, &screen, &window_target],
    ));
    row.append(&separator());
    row.append(&group(&gettext("Foto ou vídeo"), &[&photo, &video]));
    row.append(&switches_here);
    row.append(&separator());
    row.append(&close);
    let hint = gtk::Label::new(Some(&gettext("Gravar uma janela ainda não é possível.")));
    hint.add_css_class("capture-bar-hint");
    hint.set_margin_start(24);
    let rate_label = gtk::Label::new(Some(&gettext("Quadros por segundo")));
    rate_label.add_css_class("capture-bar-hint");
    let second = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    second.set_halign(gtk::Align::Center);
    second.append(&rate_label);
    second.append(&group(&gettext("Quadros por segundo"), &[&rate30, &rate60]));
    second.append(&hint);
    let hint_here = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideUp)
        .child(&second)
        .build();
    let bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    bar.add_css_class("capture-bar");
    bar.append(&row);
    bar.append(&hint_here);
    window.set_child(Some(&bar));

    window_target.update_property(&[gtk::accessible::Property::Description(&gettext(
        "Gravar uma janela ainda não é possível.",
    ))]);
    let choice = Rc::new(std::cell::Cell::new(Choice::START));
    // what the controls show of the choice
    let refresh = {
        let (area, screen, window_target) = (area.clone(), screen.clone(), window_target.clone());
        let (rate30, rate60) = (rate30.clone(), rate60.clone());
        let (photo, video, sound, microphone) =
            (photo.clone(), video.clone(), sound.clone(), microphone.clone());
        let choice = choice.clone();
        Rc::new(move || {
            let now = choice.get();
            area.set_active(now.target == CaptureTarget::Area);
            screen.set_active(false);
            window_target.set_active(now.target == CaptureTarget::Window);
            window_target.set_sensitive(now.allows(CaptureTarget::Window));
            window_target.set_tooltip_text(
                (!now.allows(CaptureTarget::Window))
                    .then(|| gettext("Gravar uma janela ainda não é possível."))
                    .as_deref(),
            );
            let video_on = now.kind == CaptureKind::Video;
            photo.set_active(!video_on);
            video.set_active(video_on);
            switches_here.set_reveal_child(video_on);
            hint_here.set_reveal_child(video_on);
            rate30.set_active(now.rate == 30);
            rate60.set_active(now.rate == 60);
            sound.set_active(now.computer_sound);
            microphone.set_active(now.microphone);
            sound_icon.set_icon_name(Some(if now.computer_sound {
                "audio-speakers-symbolic"
            } else {
                "audio-volume-muted-symbolic"
            }));
            microphone_icon.set_icon_name(Some(if now.microphone {
                "audio-input-microphone-symbolic"
            } else {
                "microphone-disabled-symbolic"
            }));
        })
    };
    refresh();
    let press = |button: &gtk::ToggleButton, then: fn(&mut Choice) -> Vec<Ask>| {
        let (weak, choice, refresh) = (Rc::downgrade(koema_comp), choice.clone(), refresh.clone());
        button.connect_clicked(move |_| {
            let mut now = choice.get();
            let asks = then(&mut now);
            choice.set(now);
            refresh();
            if let Some(koema_comp) = weak.upgrade() {
                tell(&koema_comp, &asks);
            }
        });
    };
    press(&area, |c| c.press_target(CaptureTarget::Area));
    press(&screen, |c| c.press_target(CaptureTarget::Screen));
    press(&window_target, |c| c.press_target(CaptureTarget::Window));
    press(&photo, |c| c.press_kind(CaptureKind::Photo));
    press(&video, |c| c.press_kind(CaptureKind::Video));
    press(&rate30, |c| c.press_rate(30));
    press(&rate60, |c| c.press_rate(60));
    press(&sound, Choice::press_computer_sound);
    press(&microphone, Choice::press_microphone);
    let weak = Rc::downgrade(koema_comp);
    close.connect_clicked(move |_| {
        if let Some(koema_comp) = weak.upgrade() {
            tell(&koema_comp, &[Ask::Cancel]);
        }
    });
    window.present();
    area.grab_focus();
    Some(Open {
        window,
        output,
        shows,
    })
}

fn tell(koema_comp: &KoemaComp, asks: &[Ask]) {
    for ask in asks {
        match *ask {
            Ask::Options(kind, sound, microphone) => koema_comp.set_capture_options(kind, sound, microphone),
            Ask::Rate(frames) => koema_comp.set_capture_rate(frames),
            Ask::Target(target) => koema_comp.set_capture_target(target),
            Ask::Cancel => koema_comp.cancel_capture(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_on_area_and_foto_with_the_computer_sound_on_and_the_microphone_off() {
        let start = Choice::START;
        assert_eq!(
            (start.target, start.kind, start.computer_sound, start.microphone),
            (CaptureTarget::Area, CaptureKind::Photo, true, false)
        );
    }

    #[test]
    fn video_makes_a_marked_window_go_back_to_area_and_says_so() {
        let mut choice = Choice::START;
        assert_eq!(
            choice.press_target(CaptureTarget::Window),
            vec![Ask::Target(CaptureTarget::Window)]
        );
        let asks = choice.press_kind(CaptureKind::Video);
        assert_eq!(
            asks,
            vec![
                Ask::Options(CaptureKind::Video, true, false),
                Ask::Target(CaptureTarget::Area)
            ]
        );
        assert_eq!(choice.target, CaptureTarget::Area);
    }

    #[test]
    fn with_video_a_window_cannot_be_chosen_and_nothing_is_sent() {
        let mut choice = Choice::START;
        choice.press_kind(CaptureKind::Video);
        assert!(!choice.allows(CaptureTarget::Window));
        assert!(choice.press_target(CaptureTarget::Window).is_empty());
    }

    #[test]
    fn the_rate_starts_at_30_and_is_sent_only_when_it_changes() {
        let mut choice = Choice::START;
        assert_eq!(choice.rate, 30);
        assert!(choice.press_rate(30).is_empty());
        assert_eq!(choice.press_rate(60), vec![Ask::Rate(60)]);
    }

    #[test]
    fn the_whole_screen_is_asked_for_and_is_not_a_state() {
        let mut choice = Choice::START;
        assert_eq!(
            choice.press_target(CaptureTarget::Screen),
            vec![Ask::Target(CaptureTarget::Screen)]
        );
        assert_eq!(choice.target, CaptureTarget::Area);
    }

    #[test]
    fn each_switch_and_kind_sends_the_options_as_they_stand() {
        let mut choice = Choice::START;
        assert_eq!(
            choice.press_microphone(),
            vec![Ask::Options(CaptureKind::Photo, true, true)]
        );
        assert_eq!(
            choice.press_computer_sound(),
            vec![Ask::Options(CaptureKind::Photo, false, true)]
        );
        assert_eq!(
            choice.press_kind(CaptureKind::Video),
            vec![Ask::Options(CaptureKind::Video, false, true)]
        );
        assert!(choice.press_kind(CaptureKind::Video).is_empty());
    }
}
