//! The Idioma page over `systemd-localed` (see [`koema_painel::idioma`]): a line with the list of the
//! languages offered, the one in force chosen, and after a change a line that says it takes effect
//! at the next session, with the button that ends this one (logind, as the Painel has no connection
//! to Koema Comp), only in the Koema's own session and after the same question as the Shell's power
//! menu. Without the service the line is dimmed and says so.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_painel::idioma::{self, LANGUAGES};
use koema_shell::power_menu::{self, Action};

use crate::{
    layout,
    network_view::{note, wrapped},
    service::ServiceLine,
};

struct View {
    connection: Option<gio::DBusConnection>,
    /// The line of the list of languages.
    language: ServiceLine,
    list: gtk::DropDown,
    /// Whether the list has a first item of its own, for a language of the system that is none of
    /// those offered: GTK shows no item as chosen for a list with nothing chosen in it.
    skip: Cell<usize>,
    /// Set while the list is given what the service says, which its handler must not send.
    updating: Cell<bool>,
    /// What the service's `Locale` said last: `change` sends what it needs on top of the `LANG`.
    locale: RefCell<Vec<String>>,
    error: gtk::Label,
    /// The line that says the change waits for the next session, with the button that ends this one.
    next: ServiceLine,
    end_session: gtk::Button,
    /// "Sair agora?" with Cancelar and Confirmar, as the Shell's power menu asks.
    asking: gtk::Box,
    end_error: gtk::Label,
}

/// Puts the section on `column`, following `systemd-localed` on `system_bus`; without one, it is
/// absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let view = Rc::new(View {
        connection: system_bus.cloned(),
        language: ServiceLine::new(
            "preferences-desktop-locale-symbolic",
            &gettext("Idioma"),
            &gettext("O idioma do login, da Barra de Tarefas e dos programas."),
        ),
        list: gtk::DropDown::from_strings(&[]),
        skip: Cell::new(0),
        updating: Cell::new(false),
        locale: RefCell::default(),
        error: wrapped(),
        next: ServiceLine::new(
            "system-log-out-symbolic",
            &gettext("Aplicar a mudança"),
            &gettext(
                "A mudança vale a partir da próxima sessão: o login, a Barra de Tarefas e os programas abrem no novo idioma depois de sair e entrar de novo.",
            ),
        ),
        end_session: gtk::Button::with_label(&gettext("Encerrar a sessão agora")),
        asking: gtk::Box::new(gtk::Orientation::Horizontal, 6),
        end_error: wrapped(),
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
        let (section, group) = layout::section(&gettext("Idioma do sistema"));
        self.list.set_valign(gtk::Align::Center);
        self.list
            .update_property(&[gtk::accessible::Property::Label(&gettext("Idioma"))]);
        self.list.connect_selected_notify(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |list| {
                if view.updating.get() {
                    return;
                }
                if let Some(index) = (list.selected() as usize).checked_sub(view.skip.get()) {
                    view.change(index);
                }
            }
        ));
        self.language.line.end.append(&self.list);
        self.language.line.text.append(&self.error);
        group.append(self.language.root());

        // the line of the next session, there after a change
        self.next.root().set_visible(false);
        self.end_session.set_valign(gtk::Align::Center);
        self.end_session.set_visible(false);
        self.end_session.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |button| {
                // nothing reaches logind before the answer
                button.set_visible(false);
                view.ask(true);
            }
        ));
        self.next.line.end.append(&self.end_session);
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
        self.asking.set_margin_start(36);
        self.next.line.strip.append(&self.asking);
        self.asking.set_visible(false);
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.ask(false)
        ));
        confirm.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.ask(false);
                let Some(connection) = &view.connection else {
                    return;
                };
                let error = view.end_error.clone();
                idioma::end_session(connection, move |result| {
                    if let Err(text) = result {
                        note(&error, Some(&text));
                    }
                });
            }
        ));
        self.next.line.text.append(&self.end_error);
        group.append(self.next.root());
        column.append(&section);
    }

    /// The question, or the button back: the button only while the change is pending.
    fn ask(&self, asking: bool) {
        self.asking.set_visible(asking);
        self.next.line.strip.set_visible(asking);
        self.end_session
            .set_visible(!asking && self.next.root().is_visible() && idioma::in_koema_session());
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

    fn absent(&self) {
        // an empty list says nothing: the line says why there is none
        self.list.set_visible(false);
        self.language
            .unavailable(Some(&gettext("O serviço de idioma do sistema não respondeu.")));
    }

    fn show(&self, locale: Vec<String>) {
        self.list.set_visible(true);
        self.language.unavailable(None);
        let lang = idioma::messages_of(&locale);
        *self.locale.borrow_mut() = locale;
        let offered = idioma::offered(&lang);
        // a language that is none of those offered, or none at all, is the list's first item
        let other = match (offered, lang.is_empty()) {
            (Some(_), _) => None,
            (None, false) => Some(lang),
            (None, true) => Some(gettext("O sistema não tem idioma definido: usa o padrão (C).")),
        };
        let mut names: Vec<&str> = LANGUAGES.iter().map(|(_, name)| *name).collect();
        if let Some(other) = &other {
            names.insert(0, other);
        }
        self.updating.set(true);
        self.skip.set(usize::from(other.is_some()));
        self.list.set_model(Some(&gtk::StringList::new(&names)));
        self.list.set_selected(offered.map_or(0, |index| index as u32));
        self.updating.set(false);
    }

    /// Asks for the language `index` of [`LANGUAGES`].
    fn change(self: &Rc<Self>, index: usize) {
        let Some(connection) = &self.connection else {
            return;
        };
        let locale = self.locale.borrow().clone();
        note(&self.error, None);
        let view = self.clone();
        idioma::set(connection, LANGUAGES[index].0, &locale, move |result| {
            match result {
                Ok(()) => {
                    view.next.root().set_visible(true);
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
