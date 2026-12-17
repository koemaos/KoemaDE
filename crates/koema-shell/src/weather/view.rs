//! The Ilha's weather Widget as a view: the sky's icon and the temperature, or, with no city
//! chosen, the cloud and a word that invites to choose one. Every name given with `add_css_class`
//! here is a Tema's name for that element, documented in `themes/koema-escuro.css`. The Painel de
//! Configurações' preview of the Widget builds the same view from [`sample`].

use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};

use super::{
    state::{State, age_text},
    units::System,
};

/// The Tema's name for the Widget.
const CLASS: &str = "island-weather";

/// The letters of the temperature the Widget always has room for ("-40°", "104°"): it keeps its
/// width while the forecast comes, goes old, or the temperature goes from 9 to 10 or from -1 to
/// -10, so that the Widgets beside it keep their places. A longer text makes it wider.
const TEXT_WIDTH: i32 = 4;

/// What the Widget shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// A symbolic icon of the theme.
    pub icon: &'static str,
    /// The temperature, or the word that invites.
    pub text: String,
    /// What it says when the pointer rests on it.
    pub tooltip: String,
    /// What a screen reader reads after the Widget's name.
    pub spoken: String,
    /// The forecast shown is old: the Widget is dimmed, and the tooltip says how old.
    pub old: bool,
    /// No city is chosen.
    pub invites: bool,
}

/// What the Widget shows for `state`, the numbers in `system`, with the name of the chosen
/// `city` if there is one.
pub fn shown(state: &State, system: System, city: Option<&str>) -> Shown {
    let long = state.long_text(system);
    let mut tooltip = match (city, state) {
        (Some(city), State::Ready { .. } | State::Old { .. }) => format!("{city}: {long}"),
        _ => long,
    };
    if let (true, Some(age)) = (state.is_old(), state.age()) {
        let note = gettext("Atualizado {age}").replace("{age}", &age_text(age));
        tooltip = format!("{tooltip}\n{note}");
    }
    if let State::Old {
        problem: Some(problem),
        ..
    } = state
    {
        tooltip = format!("{tooltip}\n{}", problem.text());
    }
    Shown {
        icon: state.icon(),
        text: state.short_text(system),
        spoken: tooltip.replace('\n', ". "),
        tooltip,
        old: state.is_old(),
        invites: matches!(state, State::NoCity),
    }
}

/// What the Widget shows in the Painel de Configurações' preview of the Ilha, standing still:
/// 23 degrees under a few clouds.
pub fn sample() -> Shown {
    Shown {
        icon: "weather-few-clouds-symbolic",
        text: "23°".to_owned(),
        tooltip: gettext("Clima"),
        spoken: gettext("Clima"),
        old: false,
        invites: false,
    }
}

/// A view showing `shown`: [`show_weather`] changes it.
pub fn island_weather(shown: &Shown) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let icon = gtk::Image::new();
    icon.add_css_class("island-weather-icon");
    let text = gtk::Label::new(None);
    text.add_css_class("island-weather-text");
    text.set_width_chars(TEXT_WIDTH);
    // next to the icon whatever its length; what it does not fill is on the right
    text.set_xalign(0.0);
    content.append(&icon);
    content.append(&text);
    let button = gtk::Button::builder().child(&content).build();
    // its name for a screen reader, which then reads what [`show_weather`] says
    button.update_property(&[gtk::accessible::Property::Label(&gettext("Clima"))]);
    button.add_css_class("flat");
    button.add_css_class(CLASS);
    show_weather(&button, shown);
    button
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    match on {
        true => widget.add_css_class(class),
        false => widget.remove_css_class(class),
    }
}

/// Shows `shown` on a view made by [`island_weather`].
pub fn show_weather(button: &gtk::Button, shown: &Shown) {
    let content = button.child().expect("the Widget's content");
    let icon = content
        .first_child()
        .and_downcast::<gtk::Image>()
        .expect("the Widget's icon");
    let text = icon
        .next_sibling()
        .and_downcast::<gtk::Label>()
        .expect("the Widget's text");
    icon.set_icon_name(Some(shown.icon));
    text.set_label(&shown.text);
    button.set_tooltip_text(Some(&shown.tooltip));
    button.update_property(&[gtk::accessible::Property::Description(&shown.spoken)]);
    set_class(button, "old", shown.old);
    set_class(button, "invites", shown.invites);
}
