//! The Data e hora page's cards over `timedated`, as [`koema_shell::timedate::dbus::Source`] follows
//! it: Hora automática (a switch), Fuso horário (the zone now, and a search over the zones the
//! service lists) and Acertar a data e a hora (two entries and a button, free only while the
//! automatic time is off), with a way to the Barra de Tarefas page for the clock's format. Without
//! the service the cards are dimmed and say so. The calls allow the interactive authorization: on
//! KoemaOS `wheel` is freed by a polkit rule, anyone else (and everyone on another distribution) is
//! asked the password by the session's polkit agent (the Koema's own prompt).
//!
//! What the service says is shown as plain text, already cut by the model. `timedated` is started
//! by the bus when it is first asked, so the page asks when it is shown, not before.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::timedate::{
    absent_text, bad_moment_text, dbus::Source, fields_now, find_zones, no_ntp_text, now_text, parse_moment,
    zone_text,
};

use crate::network_view::{card, escape, head, labelled, note, set_dimmed, status_label, wrapped};

struct View {
    source: Source,
    auto: gtk::Box,
    auto_status: gtk::Label,
    switch: gtk::Switch,
    /// Set while the switch is given what the service says, which its handler must not send.
    updating: Cell<bool>,
    auto_note: gtk::Label,
    zone: gtk::Box,
    zone_status: gtk::Label,
    now: gtk::Label,
    search: gtk::SearchEntry,
    found: gtk::Box,
    found_scroll: gtk::ScrolledWindow,
    manual: gtk::Box,
    manual_status: gtk::Label,
    date: gtk::Entry,
    time: gtk::Entry,
    set: gtk::Button,
    error: gtk::Label,
    /// Whether the automatic time was on at the last showing: the entries are filled again when it
    /// goes off.
    was_auto: Cell<Option<bool>>,
    /// The zone of the last showing, for the line with the time now.
    zone_id: RefCell<Option<String>>,
}

/// Puts the cards on `column`, following `timedated` on `system_bus`; without one, it is absent.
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
            auto: card(),
            auto_status: status_label(),
            switch: gtk::Switch::builder().valign(gtk::Align::Center).build(),
            updating: Cell::new(false),
            auto_note: wrapped(),
            zone: card(),
            zone_status: status_label(),
            now: status_label(),
            search: gtk::SearchEntry::new(),
            found: gtk::Box::new(gtk::Orientation::Vertical, 2),
            found_scroll: gtk::ScrolledWindow::new(),
            manual: card(),
            manual_status: status_label(),
            date: gtk::Entry::builder()
                .placeholder_text("2026-12-31")
                .hexpand(true)
                .build(),
            time: gtk::Entry::builder()
                .placeholder_text("14:30")
                .hexpand(true)
                .build(),
            set: gtk::Button::with_label(&gettext("Acertar")),
            error: wrapped(),
            was_auto: Cell::new(None),
            zone_id: RefCell::default(),
        }
    });
    view.build(column);
    view.show();
    // `timedated` is started by the first call: only a page that is looked at asks, and again
    // each time it is looked at
    let weak = Rc::downgrade(&view);
    column.connect_map(move |_| {
        if let Some(view) = weak.upgrade() {
            view.source.refresh();
        }
    });
    // the time now moves on by itself
    let weak = Rc::downgrade(&view);
    glib::timeout_add_seconds_local(1, move || match weak.upgrade() {
        Some(view) => {
            view.show_now();
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        // Hora automática
        let name = gettext("Hora automática");
        self.switch
            .update_property(&[gtk::accessible::Property::Label(&name)]);
        crate::view::switch_keys(&self.switch);
        self.switch.connect_active_notify(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |switch| {
                if !view.updating.get() {
                    view.source.set_ntp(switch.is_active());
                }
            }
        ));
        self.auto.append(&head(
            "preferences-system-time-symbolic",
            &name,
            &self.auto_status,
            Some(&self.switch),
        ));
        self.auto.append(&self.auto_note);
        column.append(&self.auto);

        // Fuso horário
        self.zone.append(&head(
            "mark-location-symbolic",
            &gettext("Fuso horário"),
            &self.zone_status,
            None,
        ));
        self.zone.append(&self.now);
        self.search
            .update_property(&[gtk::accessible::Property::Label(&gettext(
                "Buscar um fuso horário",
            ))]);
        self.search
            .set_placeholder_text(Some(&gettext("Buscar um fuso horário")));
        self.search.connect_search_changed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.show_found()
        ));
        self.zone.append(&self.search);
        self.found.set_margin_top(2);
        self.found_scroll.set_child(Some(&self.found));
        self.found_scroll.set_propagate_natural_height(true);
        self.found_scroll.set_max_content_height(240);
        self.found_scroll.set_visible(false);
        self.zone.append(&self.found_scroll);
        column.append(&self.zone);

        // Acertar a data e a hora
        self.manual.append(&head(
            "x-office-calendar-symbolic",
            &gettext("Acertar a data e a hora"),
            &self.manual_status,
            None,
        ));
        self.date
            .update_property(&[gtk::accessible::Property::Label(&gettext("Data"))]);
        self.time
            .update_property(&[gtk::accessible::Property::Label(&gettext("Hora"))]);
        let fields = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        fields.append(&labelled(&gettext("Data"), &self.date));
        fields.append(&labelled(&gettext("Hora"), &self.time));
        self.manual.append(&fields);
        self.set.add_css_class("suggested-action");
        self.set.set_halign(gtk::Align::Start);
        self.set.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.set_by_hand()
        ));
        for entry in [&self.date, &self.time] {
            entry.connect_activate(glib::clone!(
                #[weak(rename_to = view)]
                self,
                move |_| view.set_by_hand()
            ));
        }
        self.manual.append(&self.set);
        self.manual.append(&self.error);
        // the clock's 12 or 24 hours is the Barra de Tarefas page's
        let format = gtk::Button::with_label(&gettext("Formato do relógio: Barra de Tarefas"));
        format.set_halign(gtk::Align::Start);
        format.add_css_class("flat");
        format.connect_clicked(|button| {
            let _ = button.activate_action("app.show-page", Some(&koema_painel::taskbar::ID.to_variant()));
        });
        self.manual.append(&format);
        column.append(&self.manual);
        // Esc in the search empties it
        escape(
            &self.zone,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                move || view.search.set_text("")
            ),
        );
    }

    fn set_by_hand(&self) {
        let Some(clock) = self.source.clock() else {
            return;
        };
        match parse_moment(
            self.date.text().as_str(),
            self.time.text().as_str(),
            &clock.timezone,
        ) {
            Some(moment) => self.source.set_time(moment),
            None => self.source.fail(bad_moment_text()),
        }
    }

    /// The zones the search finds, as a button each.
    fn show_found(self: &Rc<Self>) {
        while let Some(child) = self.found.first_child() {
            self.found.remove(&child);
        }
        let found = find_zones(&self.source.zones(), self.search.text().as_str());
        self.found_scroll.set_visible(!found.is_empty());
        for zone in found {
            let button = gtk::Button::with_label(&zone_text(&zone));
            button.add_css_class("flat");
            if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                label.set_xalign(0.0);
            }
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = view)]
                self,
                move |_| {
                    view.source.set_timezone(&zone);
                    view.search.set_text("");
                }
            ));
            self.found.append(&button);
        }
    }

    fn show_now(&self) {
        let zone = self.zone_id.borrow().clone();
        self.now
            .set_label(&zone.and_then(|zone| now_text(&zone)).unwrap_or_default());
    }

    fn show(self: &Rc<Self>) {
        // nothing is said before the service was asked: "absent" is not known yet
        let ready = self.source.ready();
        let clock = self.source.clock();
        let present = clock.is_some();
        for card in [&self.auto, &self.zone, &self.manual] {
            card.set_visible(ready);
            set_dimmed(card, !present);
        }
        self.search.set_sensitive(present);
        let (ntp, can_ntp) = clock
            .as_ref()
            .map_or((false, false), |clock| (clock.ntp, clock.can_ntp));
        self.updating.set(true);
        self.switch.set_sensitive(present && can_ntp);
        if self.switch.is_active() != ntp {
            self.switch.set_active(ntp);
        }
        self.updating.set(false);
        self.auto_status.set_label(&match &clock {
            None => absent_text(),
            Some(_) if ntp => gettext("Ligada"),
            Some(_) => gettext("Desligada"),
        });
        note(
            &self.auto_note,
            clock
                .as_ref()
                .filter(|clock| !clock.can_ntp)
                .map(|_| no_ntp_text())
                .as_deref(),
        );
        *self.zone_id.borrow_mut() = clock.as_ref().map(|clock| clock.timezone.clone());
        self.zone_status.set_label(&match &clock {
            None => String::new(),
            Some(clock) if clock.local_rtc => gettext("{zone} · o relógio da placa guarda a hora local")
                .replace("{zone}", &zone_text(&clock.timezone)),
            Some(clock) => zone_text(&clock.timezone),
        });
        self.show_now();
        // by hand only with the automatic time off; the entries take the time of the moment each
        // time it goes off, and the first time
        let manual = present && !ntp;
        self.date.set_sensitive(manual);
        self.time.set_sensitive(manual);
        self.set.set_sensitive(manual);
        self.manual_status.set_label(&match &clock {
            None => String::new(),
            Some(_) if ntp => gettext("Desligue a hora automática para acertar à mão."),
            Some(_) => String::new(),
        });
        if let Some(clock) = &clock {
            let was = self.was_auto.replace(Some(ntp));
            if ((was != Some(ntp) && !ntp) || self.date.text().is_empty())
                && let Some((date, time)) = fields_now(&clock.timezone)
            {
                self.date.set_text(&date);
                self.time.set_text(&time);
            }
        }
        note(&self.error, self.source.error().as_deref());
    }
}
