//! The Ilha's brightness Widget: what [`super::widget`] says, in a button the Tema paints. Every
//! name given with `add_css_class` here is a Tema's name for that element, documented in
//! `themes/koema-escuro.css`.

use std::f64::consts::PI;

use gtk4::{self as gtk, cairo, prelude::*};

use super::widget::Shown;
use crate::{
    accessibility::length_follows_text,
    usage::view::{drawn, growing, steady_label},
};

/// The widest the brightness reads.
const WIDEST: &str = "100%";

/// The sun, drawn in the `color` of its node on the 16 px grid: a disc and eight rays. It grows
/// with the text.
pub fn glyph() -> gtk::DrawingArea {
    let area = growing(drawn(draw));
    area.add_css_class("brightness-glyph");
    area
}

fn draw(cairo: &cairo::Context) {
    cairo.set_line_width(1.5);
    cairo.set_line_cap(cairo::LineCap::Round);
    cairo.new_sub_path();
    cairo.arc(8.0, 8.0, 3.0, 0.0, 2.0 * PI);
    let _ = cairo.stroke();
    for ray in 0..8 {
        let angle = f64::from(ray) * PI / 4.0;
        let (sin, cos) = angle.sin_cos();
        cairo.move_to(8.0 + 5.4 * cos, 8.0 + 5.4 * sin);
        cairo.line_to(8.0 + 7.1 * cos, 8.0 + 7.1 * sin);
    }
    let _ = cairo.stroke();
}

/// The Ilha's brightness showing `shown`, as [`super::widget::shown`] makes it: a button with the
/// sun and the brightness, which opens the Painel. [`show_brightness`] changes it.
pub fn island_brightness(shown: &Shown) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    length_follows_text(&content, "spacing", 4);
    content.set_valign(gtk::Align::Center);
    let (room, _) = steady_label(WIDEST);
    room.set_valign(gtk::Align::Center);
    content.append(&glyph());
    content.append(&room);
    let button = gtk::Button::builder().child(&content).build();
    // its name for a screen reader, which then reads the tooltip
    button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext("Brilho"))]);
    button.add_css_class("flat");
    button.add_css_class("island-brightness");
    show_brightness(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_brightness`]: dimmed, with no figure, without a screen
/// the system dims; a click still opens the Painel, which says so.
pub fn show_brightness(button: &gtk::Button, shown: &Shown) {
    let content = button.child().expect("the Widget's button has its content");
    let text = content
        .last_child()
        .and_then(|room| room.last_child())
        .and_downcast::<gtk::Label>()
        .expect("the Widget ends with its figure");
    text.set_label(&shown.text);
    if shown.present {
        button.remove_css_class("unavailable");
    } else {
        button.add_css_class("unavailable");
    }
    button.set_tooltip_text(Some(&shown.tooltip));
}
