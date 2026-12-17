//! What the pages of a service (Rede, Bluetooth, Energia, ...) add to [`layout::line`]: a line that
//! can be out of reach, as the lines of the options in a file are, with the reason in place of its
//! description. The line is the one the rule draws (the search reads it off the page, so a page of
//! a service is searched like any other); a service that is not there dims it, it does not take it
//! off the page.

use std::cell::Cell;

use gtk4::{self as gtk, prelude::*};

use crate::layout::{self, Line};

/// A line for something in a list a service gives (a network in range, a paired device, an
/// update): the line the rule draws, which the search does not hold, as it finds options and not
/// what a list happens to have in it.
pub fn item(icon: Option<&str>, name: &str, description: &str) -> Line {
    let line = layout::line(icon, name, description);
    line.root.add_css_class(layout::ITEM);
    line
}

pub struct ServiceLine {
    pub line: Line,
    /// Why the line is out of reach, where its description is.
    why: gtk::Label,
    off: Cell<bool>,
}

impl ServiceLine {
    pub fn new(icon: &str, name: &str, description: &str) -> Self {
        let line = layout::line(Some(icon), name, description);
        let why = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .visible(false)
            .build();
        why.add_css_class("card-why");
        line.text.append(&why);
        Self {
            line,
            why,
            off: Cell::new(false),
        }
    }

    /// The line, to put in a card.
    pub fn root(&self) -> &gtk::Box {
        &self.line.root
    }

    /// What the option is, or what it says now (the state of a switch, the value of a fact): the
    /// description, which an empty text takes away.
    pub fn describe(&self, text: &str) {
        self.line.description.set_label(text);
        self.line
            .description
            .set_visible(!text.is_empty() && !self.off.get());
    }

    /// Out of reach (`Some(why)`, said where the description is, the controls off, the name and
    /// the icon dimmed) or back (`None`). Each control is switched on its own, not the places they
    /// are in, which is what an accessibility tree says of a control: so a page that wants one off
    /// for another reason says it after this.
    pub fn unavailable(&self, why: Option<&str>) {
        let off = why.is_some();
        self.off.set(off);
        if off {
            self.line.root.add_css_class("dimmed");
        } else {
            self.line.root.remove_css_class("dimmed");
        }
        self.line
            .description
            .set_visible(!off && !self.line.description.label().is_empty());
        self.why.set_label(why.unwrap_or_default());
        self.why.set_visible(off);
        for place in [&self.line.end, &self.line.strip] {
            let mut control = place.first_child();
            while let Some(widget) = control {
                widget.set_sensitive(!off);
                control = widget.next_sibling();
            }
        }
        crate::view::sync_notice(&self.line.root);
    }

    /// `switch` at the end of the line, which a click anywhere on the line turns.
    pub fn switch(&self, switch: &gtk::Switch) {
        switch.set_valign(gtk::Align::Center);
        self.line.end.append(switch);
        let click = gtk::GestureClick::new();
        let switch = switch.clone();
        click.connect_released(move |_, _, _, _| {
            if switch.is_sensitive() {
                switch.set_active(!switch.is_active());
            }
        });
        self.line.root.add_controller(click);
    }
}
