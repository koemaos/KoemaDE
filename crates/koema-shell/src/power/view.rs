//! The Ilha's battery Widget: what [`super::widget`] says, in a button the Tema paints. Every
//! name given with `add_css_class` here is a Tema's name for that element, documented in
//! `themes/koema-escuro.css`.

use std::{cell::Cell, f64::consts::PI, rc::Rc};

use gtk4::{self as gtk, cairo, prelude::*};

use super::widget::{Level, Shown};
use crate::{
    accessibility::length_follows_text,
    usage::view::{drawn, growing, round_rectangle, steady_label},
};

/// The widest the charge reads.
const WIDEST: &str = "100%";

/// What the icon draws: how full the battery is, or the bolt that stands for it, and the bang.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Gauge {
    fraction: f64,
    bolt: bool,
    bang: bool,
}

/// Where the icon keeps its [`Gauge`], for [`show_battery`] to change.
const GAUGE: &str = "koema-battery-gauge";

/// The battery icon, drawn in the `color` of its node on the 16 px grid: a body with a terminal,
/// filled from the left as far as the charge goes; with a bolt alone in it while the battery
/// comes in, and a bang in it when it is critical (the colour is never the only sign). It grows
/// with the text.
pub fn glyph(shown: &Shown) -> gtk::DrawingArea {
    let gauge = Rc::new(Cell::new(gauge_of(shown)));
    let drawing = gauge.clone();
    let area = growing(drawn(move |cairo| draw(cairo, drawing.get())));
    area.add_css_class("battery-glyph");
    // Safety: this key is this module's alone, and always holds this type
    unsafe { area.set_data(GAUGE, gauge) };
    area
}

fn gauge_of(shown: &Shown) -> Gauge {
    Gauge {
        fraction: shown.fraction,
        bolt: shown.bolt,
        bang: shown.level == Level::Critical,
    }
}

/// Shows `shown` on an icon made by [`glyph`].
fn show_glyph(area: &gtk::DrawingArea, shown: &Shown) {
    // Safety: as in `glyph`
    let gauge = unsafe {
        area.data::<Rc<Cell<Gauge>>>(GAUGE)
            .map(|gauge| gauge.as_ref().clone())
    };
    if let Some(gauge) = gauge {
        gauge.set(gauge_of(shown));
        area.queue_draw();
    }
}

fn draw(cairo: &cairo::Context, gauge: Gauge) {
    cairo.set_line_width(1.5);
    cairo.set_line_cap(cairo::LineCap::Round);
    cairo.set_line_join(cairo::LineJoin::Round);
    // the body and the terminal
    round_rectangle(cairo, 1.75, 4.25, 11.5, 7.5, 1.5);
    let _ = cairo.stroke();
    cairo.rectangle(14.5, 6.5, 1.0, 3.0);
    let _ = cairo.fill();
    if gauge.bolt {
        // coming in: a bolt alone, as tall as the body is and over its outline, which a gap cuts
        // round it. At this size a bolt inside the body is a smudge, and one over the charge
        // is worse; the number beside the icon says how much there is
        let bolt = |cairo: &cairo::Context| {
            for (n, (x, y)) in [
                (9.6, 2.6),
                (5.0, 8.7),
                (7.7, 8.7),
                (6.4, 13.4),
                (11.0, 7.1),
                (8.3, 7.1),
            ]
            .into_iter()
            .enumerate()
            {
                match n {
                    0 => cairo.move_to(x, y),
                    _ => cairo.line_to(x, y),
                }
            }
            cairo.close_path();
        };
        let _ = cairo.save();
        cairo.set_operator(cairo::Operator::Clear);
        cairo.set_line_width(2.0);
        bolt(cairo);
        let _ = cairo.stroke();
        let _ = cairo.restore();
        bolt(cairo);
        let _ = cairo.fill();
    } else if gauge.fraction > 0.0 && !gauge.bang {
        // the charge, a pixel in from the body, never less than a pixel of it when there is any;
        // a critical battery has none worth drawing beside its bang, which would read as two
        cairo.rectangle(3.5, 6.0, (8.0 * gauge.fraction).max(1.0), 4.0);
        let _ = cairo.fill();
    }
    if gauge.bang {
        // the stroke of a bang and its dot
        cairo.move_to(8.0, 6.1);
        cairo.line_to(8.0, 8.3);
        let _ = cairo.stroke();
        cairo.arc(8.0, 10.0, 0.75, 0.0, 2.0 * PI);
        let _ = cairo.fill();
    }
}

/// The parts of the Widget's button, found by their place: its child is a box with the icon and
/// then the room of the figure, which ends in the label.
fn parts(button: &gtk::Button) -> (gtk::DrawingArea, gtk::Label) {
    let content = button.child().expect("the Widget's button has its content");
    let icon = content.first_child().and_downcast::<gtk::DrawingArea>();
    let text = content.last_child().and_then(|room| room.last_child());
    (
        icon.expect("the Widget starts with its icon"),
        text.and_downcast::<gtk::Label>()
            .expect("and ends with its figure"),
    )
}

/// The Ilha's battery showing `shown`, as [`super::widget::shown`] makes it: a button with the
/// icon and the charge, which opens the Painel. [`show_battery`] changes it.
pub fn island_battery(shown: &Shown) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    length_follows_text(&content, "spacing", 4);
    content.set_valign(gtk::Align::Center);
    let (room, _) = steady_label(WIDEST);
    room.set_valign(gtk::Align::Center);
    content.append(&glyph(shown));
    content.append(&room);
    let button = gtk::Button::builder().child(&content).build();
    // its name for a screen reader, which then reads the tooltip
    button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext("Bateria"))]);
    button.add_css_class("flat");
    button.add_css_class("island-battery");
    show_battery(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_battery`]: the Tema's `.charging`, `.full`, `.low` or
/// `.critical` on the button.
pub fn show_battery(button: &gtk::Button, shown: &Shown) {
    let (icon, text) = parts(button);
    show_glyph(&icon, shown);
    text.set_label(&shown.text);
    for class in Level::CLASSES {
        button.remove_css_class(class);
    }
    if let Some(class) = shown.level.class() {
        button.add_css_class(class);
    }
    button.set_tooltip_text(Some(&shown.tooltip));
}
