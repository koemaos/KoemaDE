//! The day chosen in the Painel do calendário: its date, the button for a new event and the list
//! of the day's events, each of which opens in the editor.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, pango, prelude::*};
use koema_shell::{
    calendar::{agenda::Row, words},
    events::{store::OccurrenceId, time::Date},
};

/// How high the list is before it scrolls: four events with the room between them and a part of
/// the fifth, which tells that there is more under it.
pub const LIST_HEIGHT: i32 = 280;

pub enum Action {
    /// A click on an event.
    Open(OccurrenceId),
    /// The button for a new event on this day.
    New,
}

pub struct AgendaView {
    pub root: gtk::Box,
    title: gtk::Label,
    date: gtk::Label,
    new: gtk::Button,
    list: gtk::Box,
    on: Rc<dyn Fn(Action)>,
    /// What the list shows now, so that what has not changed is not made again: the keyboard
    /// stays where it is.
    shown: RefCell<Option<(bool, Vec<Row>)>>,
}

impl AgendaView {
    pub fn new(on: Rc<dyn Fn(Action)>, width: i32) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.add_css_class("calendar-agenda");
        root.set_size_request(width, -1);

        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        // the weekday over the date, so that the longest of either still has room
        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        title.add_css_class("calendar-agenda-title");
        let date = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        date.add_css_class("calendar-agenda-date");
        let day = gtk::Box::new(gtk::Orientation::Vertical, 0);
        day.set_hexpand(true);
        day.set_valign(gtk::Align::Center);
        day.append(&title);
        day.append(&date);
        head.append(&day);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        content.append(&gtk::Image::from_icon_name("list-add-symbolic"));
        content.append(&gtk::Label::new(Some(&gettext("Novo evento"))));
        let new = gtk::Button::builder().child(&content).build();
        new.add_css_class("calendar-new");
        let clicked = on.clone();
        new.connect_clicked(move |_| clicked(Action::New));
        head.append(&new);
        root.append(&head);

        let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let scrolled = gtk::ScrolledWindow::new();
        // the Tema fades its edges where there is more to see
        scrolled.add_css_class("calendar-agenda-list");
        scrolled.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scrolled.set_min_content_height(LIST_HEIGHT);
        scrolled.set_max_content_height(LIST_HEIGHT);
        scrolled.set_child(Some(&list));
        scrolled.set_focusable(false);
        root.append(&scrolled);
        Self {
            root,
            title,
            date,
            new,
            list,
            on,
            shown: RefCell::default(),
        }
    }

    /// Shows `day` with the events of `rows`. `can_change` is false while the calendar file
    /// cannot be written, which dims what makes an event. Whether the list was made anew.
    pub fn show(&self, day: Date, rows: &[Row], can_change: bool) -> bool {
        self.title.set_label(&words::weekday_name(day));
        self.date.set_label(&words::full_date(day));
        self.new.set_sensitive(can_change);
        let now = (can_change, rows.to_vec());
        if self.shown.borrow().as_ref() == Some(&now) {
            return false;
        }
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        if rows.is_empty() {
            self.list.append(&self.nothing());
        }
        for row in rows {
            self.list.append(&self.event(row));
        }
        *self.shown.borrow_mut() = Some(now);
        true
    }

    /// The first event of the list, or the button for a new one when there is none: where the
    /// keyboard goes when the day is opened.
    pub fn first(&self) -> gtk::Widget {
        match self.list.first_child().filter(|child| child.is::<gtk::Button>()) {
            Some(first) => first,
            None => self.new.clone().upcast(),
        }
    }

    fn nothing(&self) -> gtk::Label {
        let empty = gtk::Label::builder()
            .label(gettext("Nenhum evento neste dia"))
            .xalign(0.0)
            .build();
        empty.add_css_class("calendar-empty");
        empty
    }

    fn event(&self, row: &Row) -> gtk::Button {
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
        lines.set_hexpand(true);
        // the lines in the middle of the button, which is taller than they are
        lines.set_valign(gtk::Align::Center);
        let title = gtk::Label::builder()
            .label(&row.title)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        title.add_css_class("calendar-event-title");
        let first = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        title.set_hexpand(true);
        first.append(&title);
        if row.repeats {
            let repeat = gtk::Image::from_icon_name("media-playlist-repeat-symbolic");
            repeat.add_css_class("calendar-event-repeat");
            repeat.set_tooltip_text(Some(&gettext("Repete")));
            first.append(&repeat);
        }
        lines.append(&first);
        let when = if row.place.is_empty() {
            row.when.clone()
        } else {
            format!("{} · {}", row.when, row.place)
        };
        let detail = gtk::Label::builder()
            .label(when)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        detail.add_css_class("calendar-event-detail");
        lines.append(&detail);
        if !row.warning.is_empty() {
            let warning = gtk::Label::builder()
                .label(&row.warning)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(pango::WrapMode::WordChar)
                .max_width_chars(1)
                .build();
            warning.add_css_class("calendar-event-warning");
            lines.append(&warning);
        }
        let button = gtk::Button::builder().child(&lines).build();
        button.add_css_class("calendar-event");
        button.update_property(&[gtk::accessible::Property::Label(&row.name)]);
        let (on, id) = (self.on.clone(), row.id.clone());
        button.connect_clicked(move |_| on(Action::Open(id.clone())));
        button
    }
}
