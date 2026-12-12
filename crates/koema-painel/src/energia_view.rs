//! The Energia page's cards over the services: Bateria (UPower's display device, absent on a machine
//! without a battery) and Plano de energia (power-profiles-daemon), as [`koema_shell::power::dbus::Source`]
//! follows them. The two times are options drawn by the one view; this only hides the second when
//! the machine has no battery. Without the daemon the plan card is dimmed and says why; a plan the
//! daemon refuses is said in plain words on the card. A plan that needs an administrator's password
//! simply asks it: the call allows the interactive authorization, and the session's polkit agent
//! (the Koema's own prompt) is who asks.
//!
//! What the services say is shown as plain text, already cut by the model.

use std::{cell::Cell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::power::{PROFILES, Profile, absent_text, battery_text, dbus::Source, degraded_note};

use crate::network_view::{card, head, note, set_dimmed, status_label, wrapped};

struct View {
    source: Source,
    battery: gtk::Box,
    battery_status: gtk::Label,
    plan: gtk::Box,
    plan_status: gtk::Label,
    /// One button for each plan, in the page's order; those the daemon does not list are hidden.
    buttons: Vec<(Profile, gtk::ToggleButton)>,
    /// Set while the buttons are given what the daemon says, which they must not send.
    showing: Cell<bool>,
    degraded: gtk::Label,
    error: gtk::Label,
    /// The option of suspending on battery, which a machine without one does not have.
    suspend: Option<gtk::Widget>,
}

/// Puts the cards on `column` before the page's options, following UPower and the daemon on
/// `system_bus`; without one, both are absent. `suspend` is the card of the time to suspend.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>, suspend: Option<gtk::Widget>) {
    let view = Rc::new_cyclic(|weak: &std::rc::Weak<View>| {
        let weak = weak.clone();
        let source = Source::start(system_bus, move |_| {
            if let Some(view) = weak.upgrade() {
                view.show();
            }
        });
        View {
            source,
            battery: card(),
            battery_status: status_label(),
            plan: card(),
            plan_status: status_label(),
            buttons: PROFILES
                .into_iter()
                .map(|profile| (profile, gtk::ToggleButton::with_label(&profile.name())))
                .collect(),
            showing: Cell::new(false),
            degraded: wrapped(),
            error: wrapped(),
            // the card's own widget in the flow, which hides with it
            suspend: suspend.map(|card| card.parent().unwrap_or(card)),
        }
    });
    view.build(column);
    view.show();
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        self.battery.append(&head(
            "battery-good-symbolic",
            &gettext("Bateria"),
            &self.battery_status,
            None,
        ));
        self.plan.append(&head(
            "power-profile-balanced-symbolic",
            &gettext("Plano de energia"),
            &self.plan_status,
            None,
        ));
        let group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        group.add_css_class("linked");
        group.add_css_class("segmented");
        group.set_halign(gtk::Align::Start);
        for (index, (profile, button)) in self.buttons.iter().enumerate() {
            if index > 0 {
                button.set_group(Some(&self.buttons[0].1));
            }
            let (weak, profile) = (Rc::downgrade(self), *profile);
            button.connect_toggled(move |button| {
                let Some(view) = weak.upgrade() else { return };
                if button.is_active() && !view.showing.get() {
                    view.source.set_profile(profile);
                }
            });
            group.append(button);
        }
        // the arrows go from one plan to the next: GTK's own move leaves the group
        let keys = gtk::EventControllerKey::new();
        let buttons: Vec<_> = self.buttons.iter().map(|(_, button)| button.clone()).collect();
        keys.connect_key_pressed(move |_, key, _, _| {
            let step: isize = match key {
                gtk::gdk::Key::Left => -1,
                gtk::gdk::Key::Right => 1,
                _ => return glib::Propagation::Proceed,
            };
            let shown: Vec<_> = buttons.iter().filter(|button| button.is_visible()).collect();
            let Some(at) = shown.iter().position(|button| button.has_focus()) else {
                return glib::Propagation::Proceed;
            };
            if let Some(next) = at.checked_add_signed(step).and_then(|i| shown.get(i)) {
                next.grab_focus();
            }
            glib::Propagation::Stop
        });
        group.add_controller(keys);
        self.plan.append(&group);
        self.plan.append(&self.degraded);
        self.plan.append(&self.error);
        // before the options, in the order of the page: Bateria, Plano de energia, then the times
        let title = column.first_child();
        column.insert_child_after(&self.battery, title.as_ref());
        column.insert_child_after(&self.plan, Some(&self.battery));
    }

    fn show(&self) {
        // nothing is said before the services were asked: "absent" is not known yet
        let ready = self.source.ready();
        let battery = self.source.battery();
        self.battery.set_visible(battery.is_some());
        if let Some(battery) = battery {
            self.battery_status.set_label(&battery_text(&battery));
        }
        if let Some(suspend) = &self.suspend {
            suspend.set_visible(ready && battery.is_some());
        }
        self.plan.set_visible(ready);
        let plans = self.source.plans();
        set_dimmed(&self.plan, plans.is_none());
        self.showing.set(true);
        for (profile, button) in &self.buttons {
            let listed = plans
                .as_ref()
                .is_none_or(|plans| plans.profiles.contains(profile));
            button.set_visible(listed);
            button.set_sensitive(plans.is_some());
            let active = plans.as_ref().and_then(|plans| plans.active) == Some(*profile);
            if button.is_active() != active {
                button.set_active(active);
            }
        }
        self.showing.set(false);
        let status = match &plans {
            None => absent_text(),
            Some(plans) => plans.active.map_or_else(String::new, Profile::name),
        };
        self.plan_status.set_label(&status);
        // the reason of a reduced performance, if the daemon gives one
        let degraded = plans.as_ref().and_then(|plans| plans.degraded.as_deref());
        note(&self.degraded, degraded.map(degraded_note).as_deref());
        note(&self.error, self.source.error().as_deref());
    }
}
