//! The Ilha's timer Widget as a view: a button with the icon alone while nothing counts, and,
//! while something does, the time beside it. Every name given with `add_css_class` here is a
//! Tema's name for that element, documented in `themes/koema-escuro.css`. The Painel's preview
//! of the Widget builds the same view from a made-up [`Glance`].

use gettextrs::gettext;
use gtk4::{self as gtk, gio, prelude::*};

use super::{
    State,
    pomodoro::Phase,
    session::{Glance, Mode},
};
use crate::usage::view::{Icon, still_glyph};

/// The Tema's name for the Widget.
const CLASS: &str = "island-timer";

/// A view showing `glance`: [`show_timer`] changes it.
pub fn island_timer(glance: &Glance) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let icon = gtk::Image::new();
    icon.add_css_class("island-timer-icon");
    // the stopwatch's own: no icon theme has one, and the despertador would say a countdown
    let stopwatch = still_glyph(Icon::Stopwatch);
    stopwatch.add_css_class("island-timer-icon");
    let time = gtk::Label::new(None);
    time.add_css_class("island-timer-time");
    // the Pomodoro's phase: a disc for a focus, a ring for a break, which do not lean on colour
    let mark = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    mark.add_css_class("island-timer-mark");
    mark.set_valign(gtk::Align::Center);
    content.append(&icon);
    content.append(&stopwatch);
    content.append(&time);
    content.append(&mark);
    let button = gtk::Button::builder().child(&content).build();
    // its name for a screen reader, which then reads what [`describe`] says
    button.update_property(&[gtk::accessible::Property::Label(&gettext("Timer"))]);
    button.add_css_class("flat");
    button.add_css_class(CLASS);
    show_timer(&button, glance);
    describe(&button, glance);
    button
}

/// What the Widget shows in the Painel de Configurações' preview of the Ilha, standing still: a
/// timer with 12 minutes and 34 seconds to go.
pub fn sample() -> Glance {
    use super::session::{Action, Session};
    let mut session = Session::new(Default::default());
    let start = std::time::Duration::ZERO;
    session.act(
        Action::SetTimer(std::time::Duration::from_secs(12 * 60 + 34)),
        start,
    );
    session.act(Action::Toggle(Mode::Timer), start);
    session.glance(start)
}

/// Whether the stopwatch's own icon is what the Widget shows for `glance`: something counts up,
/// and it is not paused (which has its icon, the pause, whatever counts). The Ilha then says that
/// the count goes up, which the despertador of a timer does not.
pub fn shows_the_stopwatch(glance: &Glance) -> bool {
    glance.state != State::Paused && glance.mode == Some(Mode::Stopwatch)
}

/// The icon of the theme for what is shown: the pause while it is paused, otherwise the
/// despertador (the stopwatch has a drawing of its own, [`shows_the_stopwatch`]).
fn icon_of(glance: &Glance) -> gio::ThemedIcon {
    let name = match glance.state {
        State::Paused => "media-playback-pause-symbolic",
        _ => "alarm-symbolic",
    };
    gio::ThemedIcon::new(name)
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    match on {
        true => widget.add_css_class(class),
        false => widget.remove_css_class(class),
    }
}

/// Shows `glance` on a view made by [`island_timer`]: the time with the icon, dimmed and with the
/// pause icon while paused, in the accent for the last seconds and when it ended.
pub fn show_timer(button: &gtk::Button, glance: &Glance) {
    let content = button.child().unwrap();
    let icon = content.first_child().and_downcast::<gtk::Image>().unwrap();
    let stopwatch = icon.next_sibling().unwrap();
    let time = stopwatch.next_sibling().and_downcast::<gtk::Label>().unwrap();
    let mark = time.next_sibling().unwrap();
    icon.set_from_gicon(&icon_of(glance));
    icon.set_visible(!shows_the_stopwatch(glance));
    stopwatch.set_visible(shows_the_stopwatch(glance));
    time.set_label(&glance.text);
    time.set_visible(!glance.text.is_empty());
    mark.set_visible(glance.phase.is_some());
    set_class(
        &mark,
        "rest",
        glance.phase.is_some_and(|phase| phase != Phase::Focus),
    );
    button.set_tooltip_text(Some(&glance.tooltip));
    for (class, on) in [
        ("counting", glance.mode.is_some()),
        ("paused", glance.state == State::Paused),
        ("soon", glance.soon),
    ] {
        set_class(button, class, on);
    }
}

/// Tells a screen reader what the Widget holds, by the minute: set only when it changed, so that
/// it is not read out every second.
pub fn describe(button: &gtk::Button, glance: &Glance) {
    button.update_property(&[gtk::accessible::Property::Description(&glance.spoken)]);
}
