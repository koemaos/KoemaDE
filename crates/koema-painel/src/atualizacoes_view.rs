//! The Atualizações page's card over PackageKit, as [`koema_shell::updates::dbus::Source`] follows
//! it: how many updates there are and how big, the list (name, new version, size: to look at, no
//! choosing), "Procurar agora" and "Atualizar tudo", and while one of them runs, what it is doing
//! and how far it is. Without the service the card is dimmed and says so. The calls allow the
//! interactive authorization: someone who is not of `wheel` is asked the password by the session's
//! polkit agent (the Koema's own prompt).
//!
//! What the service says is shown as plain text, already cut by the model. PackageKit is started
//! by the bus when it is first asked, so the page asks when it is shown, not before.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::updates::{
    Outcome, Update, absent_text, dbus::Source, header_text, held, held_text, outcome_text, running_text,
    searching_text, size_text, total_size,
};

use crate::network_view::{card, head, note, set_dimmed, status_label, wrapped};

struct View {
    source: Source,
    card: gtk::Box,
    status: gtk::Label,
    search: gtk::Button,
    update: gtk::Button,
    /// The bar and what it is doing, only while one of the buttons runs.
    progress: gtk::Box,
    doing: gtk::Label,
    bar: gtk::ProgressBar,
    result: gtk::Label,
    /// A line for each update, under the buttons.
    list: gtk::Box,
    /// The updates the lines show, so that they are only made again when the list changed.
    shown: RefCell<Option<Vec<Update>>>,
    /// What `pacman.conf` holds back: PackageKit would upgrade it all the same, so then there is
    /// no "Atualizar tudo", and `held_note` says why.
    held: RefCell<Vec<String>>,
    held_note: gtk::Label,
}

/// Puts the card on `column`, following PackageKit on `system_bus`; without one, it is absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let view = Rc::new_cyclic(|weak: &std::rc::Weak<View>| {
        let weak = weak.clone();
        let source = Source::start(system_bus, move |_| {
            if let Some(view) = weak.upgrade() {
                view.show();
            }
        });
        View {
            source,
            card: card(),
            status: status_label(),
            search: gtk::Button::with_label(&gettext("Procurar agora")),
            update: gtk::Button::with_label(&gettext("Atualizar tudo")),
            progress: gtk::Box::new(gtk::Orientation::Vertical, 6),
            doing: status_label(),
            bar: gtk::ProgressBar::new(),
            result: wrapped(),
            list: gtk::Box::new(gtk::Orientation::Vertical, 6),
            shown: RefCell::default(),
            held: RefCell::default(),
            held_note: wrapped(),
        }
    });
    view.build(column);
    view.show();
    // PackageKit is started by the first call: only a page that is looked at asks, and again
    // each time it is looked at
    let weak = Rc::downgrade(&view);
    column.connect_map(move |_| {
        if let Some(view) = weak.upgrade() {
            view.read_held();
            view.source.refresh();
        }
    });
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        self.card.append(&head(
            "software-update-available-symbolic",
            &gettext("Atualizações do sistema"),
            &self.status,
            None,
        ));
        self.update.add_css_class("suggested-action");
        self.search.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.source.check_now()
        ));
        self.update.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.source.update_all()
        ));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::Start);
        buttons.append(&self.search);
        buttons.append(&self.update);
        self.card.append(&buttons);
        self.card.append(&self.held_note);
        self.bar.set_hexpand(true);
        self.bar
            .update_property(&[gtk::accessible::Property::Label(&gettext("Andamento"))]);
        self.progress.append(&self.doing);
        self.progress.append(&self.bar);
        self.progress.set_visible(false);
        self.card.append(&self.progress);
        self.card.append(&self.result);
        self.list.set_visible(false);
        self.card.append(&self.list);
        column.append(&self.card);
    }

    /// What `pacman.conf` holds back now; a file that cannot be read holds nothing.
    fn read_held(&self) {
        let conf = std::fs::read_to_string(koema_painel::atualizacoes::pacman_conf()).unwrap_or_default();
        *self.held.borrow_mut() = held(&conf);
        self.show();
    }

    fn show(&self) {
        // nothing is said before the service was asked: "absent" is not known yet
        let ready = self.source.ready();
        let updates = self.source.updates();
        let running = self.source.running();
        let absent = ready && updates.is_none();
        set_dimmed(&self.card, absent);
        self.status.set_label(&match &updates {
            _ if absent => absent_text(),
            Some(updates) => header_text(updates.len(), total_size(updates)),
            // the first answer can take a while: PackageKit is started by the bus when asked
            None => searching_text(),
        });
        let any = updates.as_ref().is_some_and(|updates| !updates.is_empty());
        self.search.set_sensitive(ready && !absent && running.is_none());
        let held = self.held.borrow();
        self.update.set_visible(any && held.is_empty());
        note(
            &self.held_note,
            (any && !held.is_empty()).then(|| held_text(&held)).as_deref(),
        );
        self.update.set_sensitive(running.is_none());

        self.progress.set_visible(running.is_some());
        if let Some(running) = &running {
            self.doing.set_label(&running_text(running));
            match running.percentage {
                Some(percentage) => self.bar.set_fraction(f64::from(percentage) / 100.0),
                None => self.bar.pulse(),
            }
        }
        let outcome = self.source.outcome();
        note(&self.result, outcome.as_ref().map(outcome_text).as_deref());
        if matches!(outcome, Some(Outcome::Failed(_))) {
            self.result.add_css_class("error");
        } else {
            self.result.remove_css_class("error");
        }
        self.show_list(updates.filter(|_| !absent).unwrap_or_default());
    }

    /// One line for each update: name, new version, size.
    fn show_list(&self, updates: Vec<Update>) {
        if self.shown.borrow().as_ref() == Some(&updates) {
            return;
        }
        while let Some(line) = self.list.first_child() {
            self.list.remove(&line);
        }
        self.list.set_visible(!updates.is_empty());
        if !updates.is_empty() {
            self.list
                .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        for update in &updates {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let name = gtk::Label::builder()
                .label(&update.name)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            name.add_css_class("card-name");
            let version = status_label();
            version.set_label(&update.version);
            line.append(&name);
            line.append(&version);
            if let Some(bytes) = update.size {
                let size = status_label();
                size.set_label(&size_text(bytes));
                size.set_width_chars(8);
                size.set_xalign(1.0);
                line.append(&size);
            }
            self.list.append(&line);
        }
        self.shown.replace(Some(updates));
    }
}
