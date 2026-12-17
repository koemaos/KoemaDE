//! The Data e hora page over `timedated`, as [`koema_shell::timedate::dbus::Source`] follows it:
//! Hora automática (a switch), Fuso horário (the zone now, the time there, and a search over the
//! zones the service lists) and the way to the Barra de Tarefas page for the clock's format, in one
//! section; and Acertar a data e a hora (two entries and a button, free only while the automatic
//! time is off) in another. Without the service the lines are dimmed and say so. The calls allow the
//! interactive authorization: on KoemaOS `wheel` is freed by a polkit rule, anyone else (and
//! everyone on another distribution) is asked the password by the session's polkit agent (the
//! Koema's own prompt).
//!
//! What the service says is shown as plain text, already cut by the model. The lines are there
//! from the start, so that the search finds them before any page is looked at: until the service
//! answered they wait, neither dimmed nor said absent. `timedated` is asked when the Painel opens
//! (two property reads, which the bus starts it for) and again each time the page is shown.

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

use crate::{
    layout,
    network_view::{escape, labelled, note, status_label, wrapped},
    service::ServiceLine,
};

struct View {
    source: Source,
    /// The two sections and their cards.
    hours: (gtk::Box, layout::Group),
    by_hand: (gtk::Box, layout::Group),
    auto: ServiceLine,
    switch: gtk::Switch,
    /// Set while the switch is given what the service says, which its handler must not send.
    updating: Cell<bool>,
    zone: ServiceLine,
    now: gtk::Label,
    search: gtk::SearchEntry,
    found: gtk::Box,
    found_scroll: gtk::ScrolledWindow,
    manual: ServiceLine,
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

/// Puts the sections on `column`, following `timedated` on `system_bus`; without one, it is absent.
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
            hours: layout::section(&gettext("Hora e fuso horário")),
            by_hand: layout::section(&gettext("Acertar à mão")),
            auto: ServiceLine::new(
                "preferences-system-time-symbolic",
                &gettext("Hora automática"),
                &gettext("O relógio se acerta sozinho, pela internet."),
            ),
            switch: gtk::Switch::builder().valign(gtk::Align::Center).build(),
            updating: Cell::new(false),
            zone: ServiceLine::new("mark-location-symbolic", &gettext("Fuso horário"), ""),
            now: status_label(),
            search: gtk::SearchEntry::new(),
            found: gtk::Box::new(gtk::Orientation::Vertical, 2),
            found_scroll: gtk::ScrolledWindow::new(),
            manual: ServiceLine::new(
                "x-office-calendar-symbolic",
                &gettext("Acertar a data e a hora"),
                &gettext("Escreva a data e a hora e toque em Acertar."),
            ),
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
    // asked now, so that the lines are what the service says by the time the search leads to one,
    // and again each time the page is looked at
    view.source.refresh();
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
        let group = &self.hours.1;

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
        self.auto.switch(&self.switch);
        group.append(self.auto.root());

        // Fuso horário: the time there at the end of the line, and under it the search
        self.now.set_xalign(1.0);
        self.now.set_valign(gtk::Align::Center);
        self.zone.line.end.append(&self.now);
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
        // under the name, not under the icon
        let under = gtk::Box::new(gtk::Orientation::Vertical, 4);
        under.set_margin_start(36);
        under.append(&self.search);
        self.found.set_margin_top(2);
        self.found_scroll.set_child(Some(&self.found));
        self.found_scroll.set_propagate_natural_height(true);
        self.found_scroll.set_max_content_height(240);
        self.found_scroll.set_visible(false);
        under.append(&self.found_scroll);
        self.zone.line.strip.append(&under);
        self.zone.line.strip.set_visible(true);
        group.append(self.zone.root());
        // Esc in the search empties it
        escape(
            &self.zone.line.root,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                move || view.search.set_text("")
            ),
        );

        // the clock's 12 or 24 hours is the Barra de Tarefas page's
        let format = ServiceLine::new(
            "preferences-desktop-appearance-symbolic",
            &gettext("Formato do relógio"),
            &gettext("12 ou 24 horas e o que o relógio mostra: ficam na página da Barra de Tarefas."),
        );
        let go = gtk::Button::with_label(&gettext("Ir à Barra de Tarefas"));
        go.set_valign(gtk::Align::Center);
        go.connect_clicked(|button| {
            let _ = button.activate_action("app.show-page", Some(&koema_painel::taskbar::ID.to_variant()));
        });
        format.line.end.append(&go);
        group.append(format.root());
        column.append(&self.hours.0);

        // Acertar a data e a hora: the entries and the button under the name
        let group = &self.by_hand.1;
        self.date
            .update_property(&[gtk::accessible::Property::Label(&gettext("Data"))]);
        self.time
            .update_property(&[gtk::accessible::Property::Label(&gettext("Hora"))]);
        let fields = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        fields.set_margin_start(36);
        fields.append(&labelled(&gettext("Data"), &self.date));
        fields.append(&labelled(&gettext("Hora"), &self.time));
        self.set.add_css_class("suggested-action");
        self.set.set_valign(gtk::Align::End);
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
        fields.append(&self.set);
        self.manual.line.strip.append(&fields);
        self.manual.line.strip.set_visible(true);
        self.manual.line.text.append(&self.error);
        group.append(self.manual.root());
        column.append(&self.by_hand.0);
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
        // nothing is said before the service was asked: "absent" is not known yet, and the lines
        // wait as they are
        let ready = self.source.ready();
        let clock = self.source.clock();
        let present = clock.is_some();
        let absent = absent_text();
        self.zone
            .unavailable((ready && !present).then_some(absent.as_str()));
        self.search.set_sensitive(present);
        let (ntp, can_ntp) = clock
            .as_ref()
            .map_or((false, false), |clock| (clock.ntp, clock.can_ntp));
        self.updating.set(true);
        // without the service, or without a service for the automatic time, the switch waits and
        // says why where its description is
        let no_ntp = no_ntp_text();
        self.auto.unavailable(match (&clock, can_ntp) {
            (None, _) => ready.then_some(absent.as_str()),
            (Some(_), false) => Some(no_ntp.as_str()),
            _ => None,
        });
        self.switch.set_sensitive(present && can_ntp);
        if self.switch.is_active() != ntp {
            self.switch.set_active(ntp);
        }
        self.updating.set(false);
        *self.zone_id.borrow_mut() = clock.as_ref().map(|clock| clock.timezone.clone());
        self.zone.describe(&match &clock {
            None => String::new(),
            Some(clock) if clock.local_rtc => gettext("{zone} · o relógio da placa guarda a hora local")
                .replace("{zone}", &zone_text(&clock.timezone)),
            Some(clock) => zone_text(&clock.timezone),
        });
        self.show_now();
        // by hand only with the automatic time off; the entries take the time of the moment each
        // time it goes off, and the first time
        let off = gettext("Desligue a hora automática para acertar à mão.");
        self.manual.unavailable(match &clock {
            None => ready.then_some(absent.as_str()),
            Some(_) if ntp => Some(off.as_str()),
            Some(_) => None,
        });
        let manual = present && !ntp;
        self.date.set_sensitive(manual);
        self.time.set_sensitive(manual);
        self.set.set_sensitive(manual);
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
