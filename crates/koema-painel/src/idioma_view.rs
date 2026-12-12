//! The Idioma page's card over `systemd-localed` (see [`koema_painel::idioma`]): one choice for
//! each language offered, the one in force marked, and after a change the word that it takes effect
//! at the next session, with the button that ends this one (logind, as the Painel has no connection
//! to koemaWM), only in the Koema's own session and after the same question as the Shell's power
//! menu. Without the service the card is dimmed and says so.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_painel::idioma::{self, LANGUAGES};
use koema_shell::power_menu::{self, Action};

use crate::network_view::{card, head, note, set_dimmed, status_label, wrapped};

struct View {
    connection: Option<gio::DBusConnection>,
    card: gtk::Box,
    status: gtk::Label,
    choices: Vec<gtk::ToggleButton>,
    /// Set while the choices are given what the service says, which their handlers must not send.
    updating: Cell<bool>,
    /// What the service's `Locale` said last: `change` sends what it needs on top of the `LANG`.
    locale: RefCell<Vec<String>>,
    next_session: gtk::Label,
    end_session: gtk::Button,
    /// "Sair agora?" with Cancelar and Confirmar, as the Shell's power menu asks.
    asking: gtk::Box,
    error: gtk::Label,
}

/// Puts the card on `column`, following `systemd-localed` on `system_bus`; without one, it is absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let first = gtk::ToggleButton::new();
    let choices = LANGUAGES
        .iter()
        .map(|(_, name)| {
            let choice = gtk::ToggleButton::with_label(name);
            choice.set_group(Some(&first));
            choice
        })
        .collect::<Vec<_>>();
    let view = Rc::new(View {
        connection: system_bus.cloned(),
        card: card(),
        status: status_label(),
        choices,
        updating: Cell::new(false),
        locale: RefCell::default(),
        next_session: wrapped(),
        end_session: gtk::Button::with_label(&gettext("Encerrar a sessão agora")),
        asking: gtk::Box::new(gtk::Orientation::Horizontal, 6),
        error: wrapped(),
    });
    view.build(column);
    view.refresh();
    // the page is read again each time it is looked at
    let weak = Rc::downgrade(&view);
    column.connect_map(move |_| {
        if let Some(view) = weak.upgrade() {
            view.refresh();
        }
    });
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        let name = gettext("Idioma");
        self.card.append(&head(
            "preferences-desktop-locale-symbolic",
            &name,
            &self.status,
            None,
        ));
        let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
        list.update_property(&[gtk::accessible::Property::Label(&gettext("Escolher o idioma"))]);
        for (index, choice) in self.choices.iter().enumerate() {
            choice.connect_toggled(glib::clone!(
                #[weak(rename_to = view)]
                self,
                move |choice| {
                    if choice.is_active() && !view.updating.get() {
                        view.change(index);
                    }
                }
            ));
            list.append(choice);
        }
        self.card.append(&list);
        self.next_session.set_label(&gettext(
            "A mudança vale a partir da próxima sessão: o login, a Barra de Tarefas e os programas abrem no novo idioma depois de sair e entrar de novo.",
        ));
        self.next_session.set_visible(false);
        self.card.append(&self.next_session);
        self.end_session.set_halign(gtk::Align::Start);
        self.end_session.set_visible(false);
        self.end_session.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |button| {
                // nothing reaches logind before the answer
                button.set_visible(false);
                view.asking.set_visible(true);
            }
        ));
        self.card.append(&self.end_session);
        let question = gtk::Label::builder()
            .label(power_menu::question(Action::Quit).unwrap_or_default())
            .hexpand(true)
            .xalign(0.0)
            .build();
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let confirm = gtk::Button::with_label(&gettext("Confirmar"));
        confirm.add_css_class("destructive-action");
        for widget in [
            question.upcast_ref::<gtk::Widget>(),
            cancel.upcast_ref(),
            confirm.upcast_ref(),
        ] {
            self.asking.append(widget);
        }
        self.asking.set_visible(false);
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.stop_asking()
        ));
        confirm.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.stop_asking();
                let Some(connection) = &view.connection else {
                    return;
                };
                let error = view.error.clone();
                idioma::end_session(connection, move |result| {
                    if let Err(text) = result {
                        note(&error, Some(&text));
                    }
                });
            }
        ));
        self.card.append(&self.asking);
        self.card.append(&self.error);
        column.append(&self.card);
    }

    /// Marks the language the system has.
    fn refresh(self: &Rc<Self>) {
        let Some(connection) = &self.connection else {
            self.absent();
            return;
        };
        let view = self.clone();
        idioma::read(connection, move |locale| match locale {
            Some(locale) => view.show(locale),
            None => view.absent(),
        });
    }

    /// Closes the question and gives the button back, if the change is still pending.
    fn stop_asking(&self) {
        self.asking.set_visible(false);
        self.end_session.set_visible(self.next_session.is_visible());
    }

    fn absent(&self) {
        set_dimmed(&self.card, true);
        self.status
            .set_label(&gettext("O serviço de idioma do sistema não respondeu."));
    }

    fn show(&self, locale: Vec<String>) {
        set_dimmed(&self.card, false);
        let lang = idioma::messages_of(&locale);
        *self.locale.borrow_mut() = locale;
        let offered = idioma::offered(&lang);
        self.updating.set(true);
        for (index, choice) in self.choices.iter().enumerate() {
            choice.set_active(Some(index) == offered);
        }
        self.updating.set(false);
        let text = match (offered, lang.is_empty()) {
            (Some(index), _) => LANGUAGES[index].1.to_owned(),
            (None, false) => lang,
            (None, true) => gettext("O sistema não tem idioma definido: usa o padrão (C)."),
        };
        self.status.set_label(&text);
    }

    /// Asks for the language `index` of [`LANGUAGES`].
    fn change(self: &Rc<Self>, index: usize) {
        let Some(connection) = &self.connection else {
            return;
        };
        let locale = self.locale.borrow().clone();
        // no check for "already the language" (Español on es_AR): the toggle group emits no
        // `toggled` for its active member, so choosing the current one never gets here
        note(&self.error, None);
        let view = self.clone();
        idioma::set(connection, LANGUAGES[index].0, &locale, move |result| {
            match result {
                Ok(()) => {
                    view.next_session.set_visible(true);
                    // only the Koema's own session: in the window mode it is the developer's
                    view.end_session.set_visible(idioma::in_koema_session());
                }
                Err(text) => note(&view.error, Some(&text)),
            }
            // what the service has, which it may have kept
            view.refresh();
        });
    }
}
