//! The Energia page's first section over the services: Bateria (UPower's display device, absent on
//! a machine without a battery) and Plano de energia (power-profiles-daemon), as
//! [`koema_shell::power::dbus::Source`] follows them. The two times are options drawn by the one
//! view, in the section after it; this only hides the second when the machine has no battery.
//! Without the daemon the plan line is dimmed and says why; a plan the daemon refuses is said in
//! plain words under it. A plan that needs an administrator's password simply asks it: the call
//! allows the interactive authorization, and the session's polkit agent (the Koema's own prompt) is
//! who asks.
//!
//! What the services say is shown as plain text, already cut by the model.

use std::{cell::Cell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::power::{PROFILES, Profile, absent_text, battery_text, dbus::Source, degraded_note};

use crate::{
    layout,
    network_view::{note, wrapped},
    service::ServiceLine,
};

struct View {
    source: Source,
    /// The section of the two lines.
    section: gtk::Box,
    group: layout::Group,
    battery: ServiceLine,
    plan: ServiceLine,
    /// One button for each plan, in the page's order; those the daemon does not list are hidden.
    buttons: Vec<(Profile, gtk::ToggleButton)>,
    /// Set while the buttons are given what the daemon says, which they must not send.
    showing: Cell<bool>,
    degraded: gtk::Label,
    error: gtk::Label,
    /// The option of suspending on battery, which a machine without one does not have.
    suspend: Option<gtk::Widget>,
}

/// Puts the section on `column` before the page's options, following UPower and the daemon on
/// `system_bus`; without one, both are absent. `suspend` is the line of the time to suspend.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>, suspend: Option<gtk::Widget>) {
    let view = Rc::new_cyclic(|weak: &std::rc::Weak<View>| {
        let weak = weak.clone();
        let source = Source::start(system_bus, move |_| {
            if let Some(view) = weak.upgrade() {
                view.show();
            }
        });
        let (section, group) = layout::section(&gettext("Bateria e desempenho"));
        View {
            source,
            section,
            group,
            battery: ServiceLine::new("battery-good-symbolic", &gettext("Bateria"), ""),
            plan: ServiceLine::new(
                "power-profile-balanced-symbolic",
                &gettext("Plano de energia"),
                &gettext("Quanto o computador gasta para render: economizar bateria ou render mais."),
            ),
            buttons: PROFILES
                .into_iter()
                .map(|profile| (profile, gtk::ToggleButton::with_label(&profile.name())))
                .collect(),
            showing: Cell::new(false),
            degraded: wrapped(),
            error: wrapped(),
            // the line's own widget in the card, which hides with it
            suspend: suspend.map(|line| line.parent().unwrap_or(line)),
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
        self.group.append(self.battery.root());
        let segmented = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        segmented.add_css_class("linked");
        segmented.add_css_class("segmented");
        segmented.set_valign(gtk::Align::Center);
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
            segmented.append(button);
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
        segmented.add_controller(keys);
        // under the name, not at the end: three labelled buttons are as wide as a line's text, and
        // at the end they left it a word to a line on a narrow window or a large text
        segmented.set_halign(gtk::Align::Start);
        segmented.set_margin_start(36);
        self.plan.line.strip.append(&segmented);
        self.plan.line.strip.set_visible(true);
        self.plan.line.text.append(&self.degraded);
        self.plan.line.text.append(&self.error);
        self.group.append(self.plan.root());
        // before the options, in the order of the page: the section of the services, then the times
        column.insert_child_after(&self.section, column.first_child().as_ref());
    }

    fn show(&self) {
        // nothing is said before the services were asked: "absent" is not known yet, and the plan
        // line waits as it is, there for the search from the start
        let ready = self.source.ready();
        let battery = self.source.battery();
        self.battery.root().set_visible(battery.is_some());
        if let Some(battery) = battery {
            self.battery.describe(&battery_text(&battery));
        }
        if let Some(suspend) = &self.suspend {
            suspend.set_visible(ready && battery.is_some());
        }
        let plans = self.source.plans();
        self.plan
            .unavailable((ready && plans.is_none()).then(absent_text).as_deref());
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
        // the reason of a reduced performance, if the daemon gives one
        let degraded = plans.as_ref().and_then(|plans| plans.degraded.as_deref());
        note(&self.degraded, degraded.map(degraded_note).as_deref());
        note(&self.error, self.source.error().as_deref());
    }
}
