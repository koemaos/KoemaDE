//! The Atualizações page over PackageKit, as [`koema_shell::updates::dbus::Source`] follows it: a
//! line that says how many updates there are and how big, with "Procurar agora"; "Atualizar tudo"
//! when there are some, and while one of them runs, what it is doing and how far it is; and the
//! list (name, new version, size: to look at, no choosing). Without the service the first line is
//! dimmed and says so. The calls allow the interactive authorization: someone who is not of `wheel`
//! is asked the password by the session's polkit agent (the Koema's own prompt).
//!
//! What the service says is shown as plain text, already cut by the model. PackageKit is started
//! by the bus when it is first asked, so the page asks when it is shown, not before.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_painel::atualizacoes;
use koema_shell::updates::{
    Outcome, Update, absent_text, dbus::Source, header_text, held, held_text, outcome_text, running_text,
    searching_text, size_text, total_size, unknown_text,
};

use crate::{
    layout::{self, Group},
    network_view::{note, wrapped},
    service::{self, ServiceLine},
};

pub(crate) struct View {
    source: Source,
    /// "Procurar atualizações": the state of the system's updates, and the button that looks.
    state: ServiceLine,
    search: gtk::Button,
    result: gtk::Label,
    /// "Atualizar tudo", there while there are updates.
    update_line: ServiceLine,
    update: gtk::Button,
    /// What is running and how far, only while one of the buttons runs.
    progress: ServiceLine,
    bar: gtk::ProgressBar,
    /// The section of the list, and its card: a line for each update.
    list_section: gtk::Box,
    list: Group,
    /// The updates the lines show, so that they are only made again when the list changed.
    shown: RefCell<Option<Vec<Update>>>,
    /// The lines of the list, to take out when it changes.
    lines: RefCell<Vec<gtk::Box>>,
    /// Why there is no "Atualizar tudo", said on its line: the live session, or what `pacman.conf`
    /// holds back (PackageKit would upgrade it all the same).
    blocked: RefCell<Option<String>>,
    /// What the Fontes of the Loja do with each change of this section (`atualizacoes_fontes.rs`).
    changed: RefCell<Option<Box<dyn Fn()>>>,
}

/// Puts the sections on `column`, following PackageKit on `system_bus`; without one, it is absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>, dir: &std::path::Path) {
    let view = Rc::new_cyclic(|weak: &std::rc::Weak<View>| {
        let weak = weak.clone();
        let source = Source::start(system_bus, move |_| {
            if let Some(view) = weak.upgrade() {
                view.show();
            }
        });
        let (list_section, list) = layout::section(&gettext("Pacotes a atualizar"));
        View {
            source,
            state: ServiceLine::new(
                "view-refresh-symbolic",
                &gettext("Procurar atualizações"),
                &searching_text(),
            ),
            search: gtk::Button::with_label(&gettext("Procurar agora")),
            result: wrapped(),
            update_line: ServiceLine::new(
                "software-update-available-symbolic",
                &gettext("Atualizar tudo"),
                &gettext("Baixa e instala todas as atualizações da lista."),
            ),
            update: gtk::Button::with_label(&gettext("Atualizar tudo")),
            progress: ServiceLine::new("emblem-system-symbolic", &gettext("Andamento"), ""),
            bar: gtk::ProgressBar::new(),
            list_section,
            list,
            shown: RefCell::default(),
            lines: RefCell::default(),
            blocked: RefCell::default(),
            changed: RefCell::default(),
        }
    });
    view.build(column);
    view.show();
    // PackageKit is started by the first call: only a page that is looked at asks, and again
    // each time it is looked at
    let weak = Rc::downgrade(&view);
    column.connect_map(move |_| {
        if let Some(view) = weak.upgrade() {
            view.read_blocked();
            view.source.refresh();
        }
    });
    crate::atualizacoes_fontes::attach(column, &view, dir, system_bus);
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

/// What the Fontes of the Loja ask of the system's section, which is otherwise as it was.
impl View {
    /// The section's card, to put what comes after it.
    pub(crate) fn section(&self) -> Option<gtk::Widget> {
        self.list_section.prev_sibling()
    }

    pub(crate) fn on_change(&self, changed: Box<dyn Fn()>) {
        *self.changed.borrow_mut() = Some(changed);
    }

    /// Also does this when "Procurar agora" is pressed.
    pub(crate) fn on_search(&self, search: Box<dyn Fn()>) {
        self.search.connect_clicked(move |_| search());
    }

    /// With other Fontes on the page "Atualizar tudo" is theirs too, so this one says what it does.
    pub(crate) fn set_others(&self, others: bool) {
        let text = if others { gettext("Atualizar o sistema") } else { gettext("Atualizar tudo") };
        self.update_line.line.name.set_label(&text);
        self.update.set_label(&text);
    }

    /// There is something to update and nothing is in the way.
    pub(crate) fn can_update(&self) -> bool {
        let any = self.source.updates().is_some_and(|updates| !updates.is_empty());
        any && self.blocked.borrow().is_none() && self.source.running().is_none()
    }

    pub(crate) fn running(&self) -> bool {
        self.source.running().is_some()
    }

    /// Starts the update; whether it did.
    pub(crate) fn begin_update(&self) -> bool {
        self.source.update_all();
        self.source.running().is_some()
    }

    /// How the update ended, once it did.
    pub(crate) fn result(&self) -> Option<Result<(), String>> {
        match self.source.outcome()? {
            Outcome::Updated { .. } => Some(Ok(())),
            Outcome::Failed(text) => Some(Err(text)),
        }
    }
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        let (section, group) = layout::section(&gettext("Atualizações do sistema"));
        self.search.set_valign(gtk::Align::Center);
        self.search.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.source.check_now()
        ));
        self.state.line.end.append(&self.search);
        self.state.line.text.append(&self.result);
        group.append(self.state.root());

        self.update.add_css_class("suggested-action");
        self.update.set_valign(gtk::Align::Center);
        self.update.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.source.update_all()
        ));
        self.update_line.line.end.append(&self.update);
        group.append(self.update_line.root());

        self.bar.set_hexpand(true);
        self.bar
            .update_property(&[gtk::accessible::Property::Label(&gettext("Andamento"))]);
        self.progress.line.strip.append(&self.bar);
        self.progress.line.strip.set_visible(true);
        // under the name, not under the icon
        self.bar.set_margin_start(36);
        group.append(self.progress.root());
        self.progress.root().set_visible(false);
        column.append(&section);

        self.list_section.set_visible(false);
        column.append(&self.list_section);
    }

    /// What is in the way of updating now; a `pacman.conf` that cannot be read holds nothing.
    fn read_blocked(&self) {
        let blocked = if atualizacoes::live_session() {
            Some(atualizacoes::live_text())
        } else {
            let conf = std::fs::read_to_string(atualizacoes::pacman_conf()).unwrap_or_default();
            let held = held(&conf);
            (!held.is_empty()).then(|| held_text(&held))
        };
        self.blocked.replace(blocked);
        self.show();
    }

    fn show(&self) {
        // nothing is said before the service was asked: "absent" is not known yet
        let ready = self.source.ready();
        let updates = self.source.updates();
        let running = self.source.running();
        let outcome = self.source.outcome();
        let absent = ready && updates.is_none();
        self.state.describe(&match &updates {
            _ if absent => absent_text(),
            Some(updates) if updates.is_empty() && matches!(outcome, Some(Outcome::Failed(_))) => unknown_text(),
            Some(updates) => header_text(updates.len(), total_size(updates)),
            // the first answer can take a while: PackageKit is started by the bus when asked
            None => searching_text(),
        });
        self.state.unavailable(absent.then(absent_text).as_deref());
        self.search.set_sensitive(ready && !absent && running.is_none());

        let any = updates.as_ref().is_some_and(|updates| !updates.is_empty());
        let blocked = self.blocked.borrow();
        self.update_line.root().set_visible(any);
        self.update_line.unavailable(blocked.as_deref().filter(|_| any));
        self.update.set_sensitive(running.is_none() && blocked.is_none());

        self.progress.root().set_visible(running.is_some());
        if let Some(running) = &running {
            self.progress.describe(&running_text(running));
            match running.percentage {
                Some(percentage) => self.bar.set_fraction(f64::from(percentage) / 100.0),
                None => self.bar.pulse(),
            }
        }
        note(&self.result, outcome.as_ref().map(outcome_text).as_deref());
        if matches!(outcome, Some(Outcome::Failed(_))) {
            self.result.add_css_class("error");
        } else {
            self.result.remove_css_class("error");
        }
        self.show_list(updates.filter(|_| !absent).unwrap_or_default());
        if let Some(changed) = self.changed.borrow().as_ref() {
            changed();
        }
    }

    /// One line for each update: name, new version, size.
    fn show_list(&self, updates: Vec<Update>) {
        if self.shown.borrow().as_ref() == Some(&updates) {
            return;
        }
        for line in self.lines.borrow_mut().drain(..) {
            self.list.remove(&line);
        }
        self.list_section.set_visible(!updates.is_empty());
        for update in &updates {
            let line = service::item(Some("package-x-generic-symbolic"), &update.name, &update.version);
            line.name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            if let Some(bytes) = update.size {
                let size = gtk::Label::builder()
                    .label(size_text(bytes))
                    .width_chars(8)
                    .xalign(1.0)
                    .build();
                size.add_css_class("card-description");
                line.end.append(&size);
            }
            self.list.append(&line.root);
            self.lines.borrow_mut().push(line.root);
        }
        self.shown.replace(Some(updates));
    }
}
