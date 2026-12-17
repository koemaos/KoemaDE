//! The Ilha's Widgets of the processor and memory and of the network speed: what [`super::shown`]
//! says, in buttons the Tema paints. Every name given with `add_css_class` here is a Tema's name for
//! that element, documented in `themes/koema-escuro.css`.

use gtk4::{self as gtk, cairo, prelude::*};

use super::shown::{CpuMemory, NetworkSpeed};
use crate::accessibility::length_follows_text;

/// The icons the Widgets and the Painéis draw themselves, in the colour of the text they sit by:
/// no icon theme has a processor, a memory or the arrows of a network rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Cpu,
    Memory,
    Down,
    Up,
    /// A cable: three nodes joined.
    Wired,
    /// A radio: a dot and three arcs over it.
    Wifi,
    /// A stopwatch: a dial with its hand, a stem with a cap, and a button at the shoulder. For the
    /// Ilha's timer when what counts goes up.
    Stopwatch,
    /// A calendar page: the outline, its header line, two rings and a day, in thin strokes. For
    /// the Aviso of a Lembrete, where the icon theme's calendar is a solid block.
    Calendar,
}

/// The side of an icon at a text scale of 1, and of the grid its strokes are laid on.
pub const ICON: i32 = 16;

/// An icon, drawn with the `color` of its `.usage-glyph` node, as large as the text scale makes it.
pub fn glyph(icon: Icon) -> gtk::DrawingArea {
    // a binding lasts as long as the icon does, and follows the text scale when it changes
    growing(still_glyph(icon))
}

/// [`glyph`] of [`ICON`] px at any text scale: for beside an icon of the icon theme, which does
/// not grow with the text, so that the two are the same size.
pub fn still_glyph(icon: Icon) -> gtk::DrawingArea {
    sized_glyph(icon, ICON)
}

/// [`still_glyph`] `side` px wide: the strokes grow with it, so a large one is a thick one.
pub fn sized_glyph(icon: Icon, side: i32) -> gtk::DrawingArea {
    let area = drawn_sized(side, move |cairo| stroke(cairo, icon));
    area.add_css_class("usage-glyph");
    area
}

/// An icon of [`ICON`] px that `draw` draws on the 16 px grid, with the colour of the node's
/// `color` already the source of the cairo context; at any text scale (see [`glyph`]).
pub fn drawn(draw: impl Fn(&cairo::Context) + 'static) -> gtk::DrawingArea {
    drawn_sized(ICON, draw)
}

fn drawn_sized(side: i32, draw: impl Fn(&cairo::Context) + 'static) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .accessible_role(gtk::AccessibleRole::Presentation)
        .content_width(side)
        .content_height(side)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    area.set_draw_func(move |area, cairo, width, height| {
        let colour = area.color();
        cairo.set_source_rgba(
            f64::from(colour.red()),
            f64::from(colour.green()),
            f64::from(colour.blue()),
            f64::from(colour.alpha()),
        );
        // the 16 px grid, scaled to the side it is given and centred in it
        let scale = f64::from(width.min(height)) / f64::from(ICON);
        cairo.translate(
            (f64::from(width) - f64::from(ICON) * scale) / 2.0,
            (f64::from(height) - f64::from(ICON) * scale) / 2.0,
        );
        cairo.scale(scale, scale);
        draw(cairo);
    });
    area
}

/// Makes `area`, as `drawn` makes it, as large as the text scale makes [`ICON`], now and when the
/// scale changes.
pub fn growing(area: gtk::DrawingArea) -> gtk::DrawingArea {
    for property in ["content-width", "content-height"] {
        length_follows_text(&area, property, ICON);
    }
    area
}

fn stroke(cairo: &cairo::Context, icon: Icon) {
    cairo.set_line_width(1.5);
    cairo.set_line_cap(cairo::LineCap::Round);
    cairo.set_line_join(cairo::LineJoin::Round);
    match icon {
        // a chip: a body, a die in it and two pins on each side
        Icon::Cpu => {
            round_rectangle(cairo, 3.75, 3.75, 8.5, 8.5, 1.5);
            let _ = cairo.stroke();
            cairo.rectangle(6.5, 6.5, 3.0, 3.0);
            let _ = cairo.fill();
            for at in [6.5, 9.5] {
                for (from, to) in [(1.0, 3.75), (12.25, 15.0)] {
                    cairo.move_to(at, from);
                    cairo.line_to(at, to);
                    cairo.move_to(from, at);
                    cairo.line_to(to, at);
                }
            }
            let _ = cairo.stroke();
        }
        // a memory module: a board with three chips on it and the contacts under it
        Icon::Memory => {
            round_rectangle(cairo, 1.75, 3.75, 12.5, 6.5, 1.5);
            let _ = cairo.stroke();
            for at in [4.0, 7.0, 10.0] {
                cairo.rectangle(at, 6.0, 2.0, 2.0);
            }
            let _ = cairo.fill();
            for at in [4.5, 6.5, 8.5, 10.5, 12.5] {
                cairo.move_to(at - 0.5, 10.25);
                cairo.line_to(at - 0.5, 12.5);
            }
            let _ = cairo.stroke();
        }
        Icon::Down => arrow(cairo, true),
        Icon::Up => arrow(cairo, false),
        Icon::Wired => {
            for (x, y) in [(6.0, 2.0), (2.0, 10.0), (10.0, 10.0)] {
                cairo.rectangle(x, y, 4.0, 4.0);
            }
            let _ = cairo.fill();
            // the trunk from the top node, the bar across, and a branch down to each of the others
            for ((x1, y1), (x2, y2)) in [
                ((8.0, 6.0), (8.0, 8.25)),
                ((4.0, 8.25), (12.0, 8.25)),
                ((4.0, 8.25), (4.0, 10.0)),
                ((12.0, 8.25), (12.0, 10.0)),
            ] {
                cairo.move_to(x1, y1);
                cairo.line_to(x2, y2);
            }
            let _ = cairo.stroke();
        }
        Icon::Stopwatch => {
            // a little heavier than the others: it stands where the despertador of an icon theme
            // does, whose strokes are
            cairo.set_line_width(1.75);
            cairo.new_sub_path();
            cairo.arc(8.0, 9.25, 5.5, 0.0, 8.0 * std::f64::consts::FRAC_PI_4);
            let _ = cairo.stroke();
            // the hand, the stem and its cap, and the button at the shoulder
            for ((x1, y1), (x2, y2)) in [
                ((8.0, 9.25), (10.5, 6.75)),
                ((8.0, 4.0), (8.0, 2.25)),
                ((6.25, 1.75), (9.75, 1.75)),
                ((11.9, 5.5), (13.1, 4.3)),
            ] {
                cairo.move_to(x1, y1);
                cairo.line_to(x2, y2);
            }
            let _ = cairo.stroke();
        }
        Icon::Calendar => {
            // thin: the Aviso draws it at 32 px, where the stroke is 2 px
            cairo.set_line_width(1.0);
            round_rectangle(cairo, 1.5, 3.0, 13.0, 11.5, 2.0);
            let _ = cairo.stroke();
            // the header line, and the two rings that stand over the page's edge
            for ((x1, y1), (x2, y2)) in [
                ((1.5, 6.5), (14.5, 6.5)),
                ((5.0, 1.25), (5.0, 4.5)),
                ((11.0, 1.25), (11.0, 4.5)),
            ] {
                cairo.move_to(x1, y1);
                cairo.line_to(x2, y2);
            }
            let _ = cairo.stroke();
            // the day
            cairo.arc(8.0, 10.5, 1.1, 0.0, 8.0 * std::f64::consts::FRAC_PI_4);
            let _ = cairo.fill();
        }
        Icon::Wifi => {
            let quarter = std::f64::consts::FRAC_PI_4;
            for radius in [4.0, 7.5, 11.0] {
                cairo.new_sub_path();
                cairo.arc(8.0, 13.5, radius, -3.0 * quarter, -quarter);
            }
            let _ = cairo.stroke();
            cairo.arc(8.0, 13.0, 1.25, 0.0, 4.0 * quarter * 2.0);
            let _ = cairo.fill();
        }
    }
}

/// A shaft and the head of an arrow, down or up.
fn arrow(cairo: &cairo::Context, down: bool) {
    let y = |y: f64| if down { y } else { f64::from(ICON) - y };
    cairo.move_to(8.0, y(2.75));
    cairo.line_to(8.0, y(13.25));
    cairo.move_to(4.0, y(9.25));
    cairo.line_to(8.0, y(13.25));
    cairo.line_to(12.0, y(9.25));
    let _ = cairo.stroke();
}

/// A rounded rectangle path: `x`, `y`, `width`, `height` and `radius` on the grid.
pub fn round_rectangle(cairo: &cairo::Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let quarter = std::f64::consts::FRAC_PI_2;
    cairo.new_sub_path();
    cairo.arc(x + width - radius, y + radius, radius, -quarter, 0.0);
    cairo.arc(x + width - radius, y + height - radius, radius, 0.0, quarter);
    cairo.arc(x + radius, y + height - radius, radius, quarter, 2.0 * quarter);
    cairo.arc(x + radius, y + radius, radius, 2.0 * quarter, 3.0 * quarter);
    cairo.close_path();
}

/// A label that keeps the width of `widest`, the longest text it will be given, whatever it says:
/// the text sits at the left of a room that the invisible `widest` makes, so that its icon stays
/// beside it and the slack of a short figure is left at the end. Digits are all of one width (the
/// Tema asks for them), and the room follows the font and the text scale.
pub fn steady_label(widest: &str) -> (gtk::Overlay, gtk::Label) {
    let room = gtk::Label::builder()
        .label(widest)
        .xalign(0.0)
        .opacity(0.0)
        .can_target(false)
        .build();
    room.add_css_class("usage-value");
    room.update_state(&[gtk::accessible::State::Hidden(true)]);
    let text = gtk::Label::builder()
        .xalign(0.0)
        .halign(gtk::Align::Start)
        .build();
    text.add_css_class("usage-value");
    let overlay = gtk::Overlay::builder().child(&room).build();
    overlay.add_overlay(&text);
    (overlay, text)
}

/// The widest a rate reads: three digits and the widest unit.
const WIDEST_RATE: &str = "888 MB/s";
/// The widest a percentage reads.
const WIDEST_PERCENT: &str = "100%";

/// An icon and its text, side by side.
fn group(class: &str, icon: Icon, widest: &str) -> (gtk::Box, gtk::Label) {
    let group = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    length_follows_text(&group, "spacing", 4);
    group.add_css_class(class);
    group.set_valign(gtk::Align::Center);
    let (room, text) = steady_label(widest);
    room.set_valign(gtk::Align::Center);
    group.append(&glyph(icon));
    group.append(&room);
    (group, text)
}

/// Adds or takes off a class of a node.
fn mark(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

/// The parts of a Widget's button, found by their place: the button's child is a box, and the
/// text of its n-th child is the last thing in the room of its second child.
fn parts(button: &gtk::Button) -> Vec<gtk::Widget> {
    let content = button.child().expect("a Widget's button has its content");
    std::iter::successors(content.first_child(), |child| child.next_sibling()).collect()
}

/// The text of a group made by [`group`].
fn text_of(group: &gtk::Widget) -> gtk::Label {
    group
        .last_child()
        .and_then(|room| room.last_child())
        .and_downcast::<gtk::Label>()
        .expect("a group ends in the room of its text")
}

/// What a Widget is called for a screen reader, which then reads its tooltip.
fn name(button: &gtk::Button, text: &str) {
    button.update_property(&[gtk::accessible::Property::Label(text)]);
}

/// The Ilha's processor and memory showing `shown`, as [`super::shown::cpu_memory`] makes it: a
/// button with the processor's icon and figure and the memory's, which opens the Painel.
/// [`show_cpu_memory`] changes it.
pub fn island_cpu_memory(shown: &CpuMemory) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    length_follows_text(&content, "spacing", 8);
    content.set_valign(gtk::Align::Center);
    let (cpu, _) = group("usage-cpu", Icon::Cpu, WIDEST_PERCENT);
    let (memory, _) = group("usage-memory", Icon::Memory, WIDEST_PERCENT);
    content.append(&cpu);
    content.append(&memory);
    let button = gtk::Button::builder().child(&content).build();
    name(&button, &gettextrs::gettext("Processador e memória"));
    button.add_css_class("flat");
    button.add_css_class("island-cpu-memory");
    show_cpu_memory(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_cpu_memory`]; a figure in warning takes the Tema's
/// `.alarm`.
pub fn show_cpu_memory(button: &gtk::Button, shown: &CpuMemory) {
    let parts = parts(button);
    for (part, text, alarm) in [
        (&parts[0], &shown.cpu, shown.cpu_alarm),
        (&parts[1], &shown.memory, shown.memory_alarm),
    ] {
        text_of(part).set_label(text);
        mark(part, "alarm", alarm);
    }
    button.set_tooltip_text(Some(&shown.tooltip));
}

/// The Ilha's network speed showing `shown`, as [`super::shown::network_speed`] makes it: a button
/// with the two rates, or the calm words when there is no network in use, which opens the Painel.
/// [`show_network_speed`] changes it.
pub fn island_network_speed(shown: &NetworkSpeed) -> gtk::Button {
    let stack = gtk::Stack::new();
    let rates = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    length_follows_text(&rates, "spacing", 8);
    rates.set_valign(gtk::Align::Center);
    let (down, _) = group("usage-down", Icon::Down, WIDEST_RATE);
    let (up, _) = group("usage-up", Icon::Up, WIDEST_RATE);
    rates.append(&down);
    rates.append(&up);
    stack.add_named(&rates, Some("rates"));
    // as wide as the rates, so the Widget keeps its size when the network comes and goes
    let calm = gtk::Label::builder()
        .label(gettextrs::gettext("Sem rede"))
        .valign(gtk::Align::Center)
        .build();
    calm.add_css_class("usage-calm");
    stack.add_named(&calm, Some("calm"));
    let button = gtk::Button::builder().child(&stack).build();
    name(&button, &gettextrs::gettext("Velocidade da rede"));
    button.add_css_class("flat");
    button.add_css_class("island-network-speed");
    show_network_speed(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_network_speed`].
pub fn show_network_speed(button: &gtk::Button, shown: &NetworkSpeed) {
    let stack = button
        .child()
        .and_downcast::<gtk::Stack>()
        .expect("the Widget's stack");
    let rates = stack.child_by_name("rates").expect("the rates");
    let groups: Vec<_> = std::iter::successors(rates.first_child(), |child| child.next_sibling()).collect();
    text_of(&groups[0]).set_label(&shown.down);
    text_of(&groups[1]).set_label(&shown.up);
    stack.set_visible_child_name(if shown.calm { "calm" } else { "rates" });
    mark(button, "calm", shown.calm);
    button.set_tooltip_text(Some(&shown.tooltip));
}
