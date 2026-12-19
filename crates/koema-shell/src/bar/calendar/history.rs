//! The Histórico de notificações: the Não perturbe, and the Notificações that exist, newest first,
//! when the Koema Shell has a session bus to hear them on. One view for the two Painéis that show
//! it, the calendar's, under the month, and the Ilha's Notificações Widget's own.

use std::cell::RefCell;

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_shell::notifications::{
    Notification,
    dbus::{Owner, Service},
};

/// Where the Histórico is: how much of it shows at once, past which the list scrolls.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// Under the month, in a narrow column: the rest of the Painel stays, which keeps it on a
    /// monitor of 720 px even when the Ilha opens it. A whole notification and the edge of the
    /// next one, which says there are more.
    UnderTheMonth,
    /// The Painel of its own, with the room of its width and of the month's height: about three
    /// notifications and the edge of the next.
    OwnPainel,
}

impl Place {
    fn max_height(self) -> i32 {
        match self {
            Self::UnderTheMonth => 128,
            Self::OwnPainel => 248,
        }
    }

    /// How many letters wide the words that say there is nothing to show may be before they wrap.
    fn nothing_width(self) -> i32 {
        match self {
            Self::UnderTheMonth => 12,
            Self::OwnPainel => 34,
        }
    }
}

/// The Histórico of the Painel open now.
struct History {
    list: gtk::Box,
    scrolled: gtk::ScrolledWindow,
    /// Said in place of the list: that it is empty, or who else answers for the Notificações.
    line: gtk::Label,
    clear: gtk::Button,
    /// The Não perturbe.
    quiet: gtk::Switch,
    /// The entries shown, newest first, each with what it shows.
    rows: Vec<(Notification, gtk::Box)>,
}

thread_local! {
    static OPEN: RefCell<Option<History>> = RefCell::default();
}

/// What the Painel says when another program answers for the Notificações; `None` when the Koema
/// Shell does.
pub fn other_owner(service: &Service) -> Option<String> {
    match service.owner() {
        Owner::Ours => None,
        Owner::Other(Some(name)) => Some(
            gettext("As notificações são mostradas por outro programa ({name}), não pelo Koema Shell.")
                .replace("{name}", &name),
        ),
        Owner::Other(None) => Some(gettext(
            "As notificações são mostradas por outro programa, não pelo Koema Shell.",
        )),
    }
}

pub fn history(service: &Service, place: Place) -> gtk::Box {
    let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    section.add_css_class("calendar-panel-notifications");
    let quiet_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    quiet_row.add_css_class("calendar-panel-quiet");
    let name = gtk::Label::new(Some(&gettext("Não perturbe")));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    quiet_row.append(&name);
    let quiet = gtk::Switch::new();
    quiet.set_valign(gtk::Align::Center);
    quiet.update_property(&[gtk::accessible::Property::Label(&gettext("Não perturbe"))]);
    let switched = service.clone();
    quiet.connect_active_notify(move |quiet| switched.set_do_not_disturb(quiet.is_active()));
    quiet_row.append(&quiet);
    section.append(&quiet_row);

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let title = gtk::Label::new(Some(&gettext("Notificações")));
    title.add_css_class("calendar-panel-title");
    title.set_xalign(0.0);
    title.set_hexpand(true);
    header.append(&title);
    let clear = gtk::Button::with_label(&gettext("Limpar"));
    clear.add_css_class("calendar-panel-clear");
    clear.set_tooltip_text(Some(&gettext("Dispensar todas as notificações")));
    let cleared = service.clone();
    // out of the click: it takes the button's own row away
    clear.connect_clicked(move |_| {
        let service = cleared.clone();
        glib::idle_add_local_once(move || service.dismiss_all());
    });
    header.append(&clear);
    section.append(&header);

    let line = gtk::Label::new(None);
    line.add_css_class("calendar-panel-empty");
    line.set_xalign(0.0);
    line.set_wrap(true);
    line.set_max_width_chars(place.nothing_width());
    section.append(&line);

    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scrolled.set_propagate_natural_height(true);
    scrolled.set_max_content_height(place.max_height());
    scrolled.set_child(Some(&list));
    scrolled.set_focusable(false);
    section.append(&scrolled);

    // the one Painel of the session: a new one takes the place of the last
    section.connect_destroy(|_| drop(OPEN.take()));
    let rows = Vec::new();
    OPEN.set(Some(History {
        list,
        scrolled,
        line,
        clear,
        quiet,
        rows,
    }));
    refresh(service);
    section
}

/// Makes the Histórico of the open Painel, if there is one, agree with `service`: the entries
/// that stay keep their widget, and so the keyboard and their place in the list.
pub fn refresh(service: &Service) {
    let Some(mut history) = OPEN.take() else {
        return;
    };
    let other = other_owner(service);
    // dimmed, with why, while another program answers: the Koema Shell shows no Aviso to keep off
    history.quiet.set_sensitive(other.is_none());
    history.quiet.set_tooltip_text(other.as_deref());
    if history.quiet.is_active() != service.do_not_disturb() {
        history.quiet.set_active(service.do_not_disturb());
    }
    let wanted = if other.is_some() {
        Vec::new()
    } else {
        service.history()
    };
    let unchanged = history.rows.iter().map(|(shown, _)| shown).eq(&wanted);
    let said = other.unwrap_or_else(|| gettext("Nenhuma notificação"));
    if !unchanged || history.line.text() != said {
        history.line.set_text(&said);
        history.line.set_visible(wanted.is_empty());
        history.scrolled.set_visible(!wanted.is_empty());
        history.clear.set_visible(!wanted.is_empty());
        let mut old = std::mem::take(&mut history.rows);
        let mut last: Option<gtk::Box> = None;
        for notification in wanted {
            let kept = old.iter().position(|(shown, _)| *shown == notification);
            let row = match kept {
                Some(kept) => old.remove(kept).1,
                None => {
                    let row = crate::avisos::card(&notification, service, true);
                    history.list.append(&row);
                    row
                }
            };
            history.list.reorder_child_after(&row, last.as_ref());
            last = Some(row.clone());
            history.rows.push((notification, row));
        }
        for (_, gone) in old {
            history.list.remove(&gone);
        }
        crate::bar::panel::fit(&history.list);
    }
    OPEN.set(Some(history));
}
