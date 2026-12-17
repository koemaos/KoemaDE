//! The lists of [`Control::Xkb`]: one row for each chosen, with its buttons to move it and take it
//! out, a search to add one from the system's registry and, for the layouts, a field to try them.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};
use koema_painel::{
    Control, Setting,
    xkb::{XkbChoice, XkbList},
};

use super::{Write, clear};

/// The most results shown: the registry has hundreds.
const RESULTS: usize = 30;

pub struct XkbView {
    pub root: gtk::Box,
    rows: gtk::Box,
    search: gtk::SearchEntry,
    results: gtk::ListBox,
    test: gtk::Entry,
    /// The list shown, and what the search found in it, in the results' order.
    shown: Rc<RefCell<Option<XkbList>>>,
    found: Rc<RefCell<Vec<&'static XkbChoice>>>,
    write: Write,
    /// The row and the button the keyboard goes to once the list is shown again after a change.
    refocus: Rc<Cell<Option<(usize, usize)>>>,
}

impl XkbView {
    pub fn new(write: Write) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.append(&rows);
        let search = gtk::SearchEntry::new();
        root.append(&search);
        let results = gtk::ListBox::new();
        results.add_css_class("results");
        results.set_visible(false);
        root.append(&results);
        let test = gtk::Entry::builder()
            .placeholder_text(gettext("Digite aqui para experimentar o layout e a repetição"))
            .visible(false)
            .build();
        test.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Campo para experimentar o teclado",
        ))]);
        root.append(&test);
        let view = XkbView {
            root,
            rows,
            search,
            results,
            test,
            shown: Rc::default(),
            found: Rc::default(),
            write,
            refocus: Rc::default(),
        };
        let (shown, found, results) = (view.shown.clone(), view.found.clone(), view.results.clone());
        view.search.connect_search_changed(move |search| {
            show_found(&shown, &found, &results, &search.text());
        });
        let (shown, found, write) = (view.shown.clone(), view.found.clone(), view.write.clone());
        let entry = view.search.clone();
        view.results.connect_row_activated(move |_, row| {
            let Some(added) = found.borrow().get(row.index() as usize).copied() else {
                return;
            };
            let Some(key) = shown.borrow().as_ref().map(|list| list.added(&added.value)) else {
                return;
            };
            entry.set_text("");
            write(Some(key));
            entry.grab_focus();
        });
        view
    }

    pub fn set(&self, model: &Setting) {
        let Control::Xkb(list) = &model.control else {
            return;
        };
        // made again only when it changes, so the keyboard stays where it is
        if self.shown.borrow().as_ref() == Some(list) {
            return;
        }
        clear(&self.rows);
        if list.chosen.is_empty() {
            let none = gtk::Label::builder()
                .label(&list.none)
                .xalign(0.0)
                .wrap(true)
                .build();
            none.add_css_class("card-description");
            self.rows.append(&none);
        }
        let shown = Rc::new(list.clone());
        let last = list.chosen.len().saturating_sub(1);
        for (i, choice) in list.chosen.iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.add_css_class("app-row");
            let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
            text.set_hexpand(true);
            // level with the buttons, which are taller than a line of text
            text.set_valign(gtk::Align::Center);
            text.append(
                &gtk::Label::builder()
                    .label(&choice.name)
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .tooltip_text(choice.value.to_string())
                    .build(),
            );
            if !choice.known {
                let why = gtk::Label::builder()
                    .label(&list.unknown)
                    .xalign(0.0)
                    .wrap(true)
                    .build();
                why.add_css_class("theme-error");
                row.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
                text.append(&why);
            }
            row.append(&text);
            let buttons = [
                ("go-up-symbolic", gettext("Mover para cima"), i > 0),
                ("go-down-symbolic", gettext("Mover para baixo"), i < last),
                ("list-remove-symbolic", gettext("Tirar da lista"), true),
            ];
            for (kind, (icon, label, sensitive)) in buttons.into_iter().enumerate() {
                let button = gtk::Button::from_icon_name(icon);
                button.add_css_class("flat");
                button.set_sensitive(sensitive);
                button.set_tooltip_text(Some(&label));
                button.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{label}: {}",
                    choice.name
                ))]);
                let (write, list, focus) = (self.write.clone(), shown.clone(), self.refocus.clone());
                let target = match kind {
                    0 => (i.saturating_sub(1), 0),
                    1 => (i + 1, 1),
                    _ => (i.min(last.saturating_sub(1)), 2),
                };
                button.connect_clicked(move |_| {
                    focus.set(Some(target));
                    write(Some(match kind {
                        2 => list.removed(i),
                        _ => list.moved(i, kind == 0),
                    }));
                });
                row.append(&button);
            }
            self.rows.append(&row);
        }
        self.search.set_sensitive(!list.is_full());
        self.search.set_placeholder_text(Some(&if list.is_full() {
            format!("{} {}", gettext("A lista está cheia; o máximo é"), list.max)
        } else {
            gettext("Buscar para acrescentar")
        }));
        self.search
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "{}: {}",
                gettext("Buscar para acrescentar"),
                model.name
            ))]);
        self.test.set_visible(list.test_field);
        *self.shown.borrow_mut() = Some(list.clone());
        show_found(&self.shown, &self.found, &self.results, &self.search.text());
        self.refocus_button();
    }

    /// The moved one's button, or the next one's after one taken out; another of the row's
    /// buttons when that one cannot be used there.
    fn refocus_button(&self) {
        let Some((index, kind)) = self.refocus.take() else {
            return;
        };
        let row = std::iter::successors(self.rows.first_child(), |w| w.next_sibling()).nth(index);
        let buttons: Vec<gtk::Widget> =
            std::iter::successors(row.and_then(|row| row.first_child()), |w| w.next_sibling())
                .filter(|w| w.is::<gtk::Button>())
                .collect();
        if let Some(button) = buttons
            .get(kind)
            .filter(|b| b.is_sensitive())
            .or(buttons.iter().find(|b| b.is_sensitive()))
        {
            button.grab_focus();
        }
    }
}

/// The results of `text` in the list shown.
fn show_found(
    shown: &RefCell<Option<XkbList>>,
    found: &RefCell<Vec<&'static XkbChoice>>,
    results: &gtk::ListBox,
    text: &str,
) {
    results.remove_all();
    let now: Vec<&'static XkbChoice> = shown
        .borrow()
        .as_ref()
        .filter(|list| !list.is_full())
        .map(|list| list.search(text).into_iter().take(RESULTS).collect())
        .unwrap_or_default();
    for choice in &now {
        let label = gtk::Label::builder()
            .label(&choice.name)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .tooltip_text(choice.value.to_string())
            .build();
        results.append(&label);
    }
    results.set_visible(!now.is_empty());
    *found.borrow_mut() = now;
}
