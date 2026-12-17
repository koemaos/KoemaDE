//! What can be done with an app or a package, as its page offers it: Instalar; the progress and
//! Cancelar in its place while the Fila has it; Abrir and Remover (or why there is no Remover) once
//! it is installed. The lists' badges and the Instalados page say the same thing from the same
//! state: the Fila's and PackageKit's.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_loja::{
    catalog::{App, Source},
    install::Kind,
    queue::{Icon, State},
};

use crate::{
    loja::{Loja, Packages},
    views::text,
};

/// What the actions are about.
#[derive(Clone)]
pub struct Subject {
    /// The package's name: what the Fila and PackageKit know it by.
    pub package: String,
    pub title: String,
    pub icon: Icon,
    /// The other apps that come in the same package, which go with it.
    pub also: Vec<String>,
    /// The menu entry that Abrir starts, for an app of the catalogue.
    pub desktop_id: Option<String>,
    /// The id and branch of a Flatpak: `package` is then its Fila key, `flatpak:<id>`.
    pub flatpak: Option<(String, String)>,
}

impl Subject {
    /// What the page of `app` does with the source `source` it has chosen: that source's own
    /// package or Flatpak, never one guessed from the card.
    pub fn of(app: &App, source: &Source, also: Vec<String>) -> Self {
        let icon = Icon { file: app.icon.clone(), name: app.icon_name.clone() };
        match &source.bundle {
            Some(bundle) => Self {
                package: koema_loja::flatpak_source::key(&bundle.id),
                title: app.name.clone(),
                icon,
                also: Vec::new(),
                desktop_id: Some(format!("{}.desktop", bundle.id)),
                flatpak: Some((bundle.id.clone(), bundle.branch.clone())),
            },
            None => Self { package: source.package.clone(), title: app.name.clone(), icon, also, desktop_id: Some(app.desktop_id()), flatpak: None },
        }
    }

    /// A package of no app: no icon of its own, nothing to open.
    pub fn package(name: &str) -> Self {
        Self {
            package: name.to_owned(),
            title: name.to_owned(),
            icon: Icon { file: None, name: Some("package-x-generic".to_owned()) },
            also: Vec::new(),
            desktop_id: None,
            flatpak: None,
        }
    }
}

impl Loja {
    /// The buttons at the head of a page (`action`) and the line of the Fila under it (`slot`),
    /// kept right as the Fila, PackageKit and the protection change.
    pub fn actions(self: &Rc<Self>, subject: Subject) -> (gtk::Box, gtk::Box) {
        let action = gtk::Box::new(gtk::Orientation::Vertical, 8);
        action.set_valign(gtk::Align::Center);
        let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let built = Rc::new(RefCell::new(String::new()));
        let fill = {
            let (weak, action, slot, subject) = (Rc::downgrade(self), action.downgrade(), slot.downgrade(), subject.clone());
            move || -> bool {
                let (Some(loja), Some(action), Some(slot)) = (weak.upgrade(), action.upgrade(), slot.upgrade()) else {
                    return false;
                };
                loja.fill_actions(&subject, &action, &slot, &built);
                true
            }
        };
        fill();
        self.watch_page(fill);
        (action, slot)
    }

    /// The Fila's entry that decides what the page offers: one still to do, or one that failed.
    fn pending_of(&self, package: &str) -> Option<Rc<koema_loja::queue::Task>> {
        self.queue.of(package).filter(|task| task.state().active() || matches!(task.state(), State::Failed { .. }))
    }

    fn fill_actions(self: &Rc<Self>, subject: &Subject, action: &gtk::Box, slot: &gtk::Box, built: &RefCell<String>) {
        let pending = self.pending_of(&subject.package);
        let state = match &subject.flatpak {
            Some((id, _)) => self.flatpak_installed(id),
            None => match &*self.packages.borrow() {
                Packages::Ready(packages) => Some(packages.contains_key(&subject.package)),
                _ => None,
            },
        };
        // a Flatpak is never part of the system
        let can_remove = match &subject.flatpak {
            Some(_) => Some(true),
            None => self.protection.borrow().can_remove(&subject.package),
        };
        // what the account's Controle parental allows: the app that is blocked is not opened from here
        // either, and Instalar is out of reach with the reason (the Fila asks again when it starts)
        let launchable = subject
            .desktop_id
            .as_deref()
            .is_some_and(|id| menu_entry(id).is_some_and(|info| koema_loja::policy::control().allows(&info)));
        let may_install = match &subject.flatpak {
            Some(_) => koema_loja::policy::may_install_flatpak(),
            None => koema_loja::policy::may_install(),
        };
        let key = format!("{:?}", (pending.as_ref().map(|task| task.id), state, can_remove, self.protection_failed.get(), launchable, self.flatpak.live, may_install));
        if *built.borrow() == key {
            return;
        }
        *built.borrow_mut() = key;
        let had_focus = action.focus_child().is_some() || slot.focus_child().is_some();
        // the keyboard rests on the slot while its buttons are replaced: it never wanders to a
        // button further down the page (which would scroll the page to it)
        if had_focus {
            slot.set_focusable(true);
            slot.grab_focus();
        }
        for parent in [action, slot] {
            while let Some(child) = parent.first_child() {
                parent.remove(&child);
            }
        }
        action.set_visible(true);
        if let Some(task) = pending {
            // the line of the Fila in place of the buttons: the same one the Fila's page has
            action.set_visible(false);
            let card = koema_painel::layout::Group::new();
            card.append(&self.task_line(&task, had_focus));
            slot.append(&card.root);
        } else {
            match state {
                Some(true) => self.installed_buttons(subject, action, slot, can_remove, launchable),
                Some(false) if self.flatpak.live => {
                    // the live session shows the apps and does not install them
                    let install = gtk::Button::with_label(&gettext("Instalar"));
                    install.set_sensitive(false);
                    action.append(&install);
                    let note = text(&gettext("Na sessão ao vivo a Loja só mostra os aplicativos. Instale o KoemaOS para instalar."), &["card-description"]);
                    // narrow, so that the button over it stays a button's width
                    note.set_max_width_chars(30);
                    note.set_xalign(0.5);
                    note.set_justify(gtk::Justification::Center);
                    action.append(&note);
                }
                Some(false) if !may_install => {
                    let install = gtk::Button::with_label(&gettext("Instalar"));
                    install.set_sensitive(false);
                    let said = match koema_loja::policy::may_install() {
                        true => gettext("Quem administra o computador escolheu que esta conta não instala aplicativos do Flathub."),
                        false => gettext("Quem administra o computador escolheu que esta conta não instala aplicativos."),
                    };
                    install.update_property(&[gtk::accessible::Property::Description(&said)]);
                    action.append(&install);
                    let note = text(&said, &["card-description"]);
                    note.set_max_width_chars(30);
                    note.set_xalign(0.5);
                    note.set_justify(gtk::Justification::Center);
                    action.append(&note);
                }
                Some(false) => {
                    let install = self.request_button(subject, Kind::Install, &gettext("Instalar"));
                    install.add_css_class("primary");
                    action.append(&install);
                }
                None => {
                    let install = gtk::Button::with_label(&gettext("Instalar"));
                    install.add_css_class("primary");
                    install.set_sensitive(false);
                    action.append(&install);
                }
            }
        }
        // the button that was pressed is gone: the keyboard goes on to the new one once the press
        // is over (the line of the Fila does it for itself)
        if had_focus {
            let (button, slot) = (first_button(action).map(|b| b.downgrade()), slot.downgrade());
            glib::idle_add_local_once(move || {
                if let Some(button) = button.and_then(|b| b.upgrade()) {
                    button.grab_focus();
                }
                if let Some(slot) = slot.upgrade() {
                    // the line of the Fila, if there is one, has taken the keyboard from the slot
                    if !slot.is_focus() {
                        slot.set_focusable(false);
                    }
                }
            });
        }
    }

    fn installed_buttons(self: &Rc<Self>, subject: &Subject, action: &gtk::Box, slot: &gtk::Box, can_remove: Option<bool>, launchable: bool) {
        if launchable && let Some(id) = &subject.desktop_id {
            let open = gtk::Button::with_label(&gettext("Abrir"));
            open.add_css_class("primary");
            let (id, opening, slot, title) = (id.clone(), Rc::new(std::cell::Cell::new(false)), slot.downgrade(), subject.title.clone());
            open.connect_clicked(move |button| {
                // another click while the first app is coming does not start a second one
                if opening.replace(true) {
                    return;
                }
                if let Some(info) = menu_entry(&id) {
                    let (slot, title) = (slot.clone(), title.clone());
                    // an error end in the first seconds is said on the page
                    let started = crate::opening::launch(&info, move |said| {
                        if let Some(slot) = slot.upgrade() {
                            crate::opening::show_note(&slot, &title, &said);
                        }
                    });
                    if let Err(error) = started {
                        eprintln!("koema-loja: {} {error}", gettext("não abriu o aplicativo:"));
                    }
                }
                // shortcut: the Loja cannot see another program's window, so the word stays a few seconds
                // (one timer, only after the click) and not until the window shows; upgrade with a protocol
                // that lists the windows
                button.set_label(&gettext("Abrindo…"));
                let (button, opening) = (button.downgrade(), opening.clone());
                glib::timeout_add_seconds_local_once(3, move || {
                    opening.set(false);
                    if let Some(button) = button.upgrade() {
                        button.set_label(&gettext("Abrir"));
                    }
                });
            });
            action.append(&open);
        }
        match can_remove {
            Some(true) => action.append(&self.request_button(subject, Kind::Remove, &gettext("Remover"))),
            Some(false) => {
                let why = text(&gettext("Faz parte do sistema"), &["card-description"]);
                why.set_xalign(0.5);
                action.append(&why);
            }
            None => {
                let said = match self.protection_failed.get() {
                    true => gettext("Não consegui conferir se pode ser removido"),
                    false => gettext("Conferindo se pode ser removido…"),
                };
                action.append(&text(&said, &["card-description"]));
            }
        }
    }

    fn request_button(self: &Rc<Self>, subject: &Subject, kind: Kind, label: &str) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        let (weak, subject) = (Rc::downgrade(self), subject.clone());
        button.connect_clicked(move |_| {
            if let Some(loja) = weak.upgrade() {
                match &subject.flatpak {
                    Some((id, branch)) => {
                        // what is removed is the branch that is there, whichever the catalogue says
                        let installed = loja.flatpak_installed_branch(id).filter(|_| kind == Kind::Remove);
                        loja.request_flatpak(kind, id, installed.as_deref().unwrap_or(branch), &subject.title, subject.icon.clone())
                    }
                    None => loja.request(kind, &subject.package, &subject.title, subject.icon.clone(), subject.also.clone()),
                }
            }
        });
        button
    }
}

/// The menu entry called `id` (`org.example.App.desktop`), if the system has it.
fn menu_entry(id: &str) -> Option<gio::AppInfo> {
    gio::AppInfo::all().into_iter().find(|info| info.id().is_some_and(|have| have == id))
}

fn buttons(widget: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut child = widget.first_child();
    while let Some(current) = child {
        if current.is::<gtk::Button>() {
            found.push(current.clone());
        }
        found.extend(buttons(&current));
        child = current.next_sibling();
    }
    found
}

fn first_button(widget: &impl IsA<gtk::Widget>) -> Option<gtk::Widget> {
    buttons(widget).into_iter().next()
}

