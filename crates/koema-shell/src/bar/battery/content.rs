//! The Painel the Ilha's battery Widget opens: the charge large with what the battery is doing, a
//! bar and the time left; then the power plan, a choice among the ones the daemon has (or, said
//! plainly, that there is no daemon); and a way to the page of the Painel de Configurações. It
//! follows UPower and the daemon until it closes.

use std::{cell::Cell, cell::RefCell, rc::Rc, time::Duration};

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_shell::accessibility::length_follows_text;
use koema_shell::power::{
    self, PROFILES, Profile, absent_text,
    dbus::Source,
    degraded_note,
    widget::{self, Level},
};

use super::Batteries;
use crate::bar::{
    panel::{self, Hold, Panels},
    panel_parts::{self as parts, Choices},
    widget_panel::{self, WIDTH},
};

const PREFIX: &str = "battery";
/// How long a change of plan is waited for, as long as the daemon itself waits: an administrator
/// may be typing a password, and the Painel must not close under the prompt.
const WAIT: Duration = Duration::from_secs(120);

fn label(class: &str) -> gtk::Label {
    let label = gtk::Label::builder().xalign(0.0).build();
    label.add_css_class(&format!("{PREFIX}-{class}"));
    label
}

impl Batteries {
    /// The Painel's content, made anew each time it opens, which follows the services until it goes.
    pub fn panel(&self, panels: &Panels) -> gtk::Widget {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class(&format!("{PREFIX}-panel"));
        // as wide as the text is large: a longer name at a larger text would otherwise be cut
        length_follows_text(&root, "width-request", WIDTH);

        // the battery: the charge large, the state beside it on one baseline, a bar, the time
        let battery_part = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (number, state) = (label("number"), label("detail"));
        let figure = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        number.set_hexpand(true);
        number.set_valign(gtk::Align::Baseline);
        state.set_xalign(1.0);
        state.set_valign(gtk::Align::Baseline);
        figure.set_baseline_position(gtk::BaselinePosition::Bottom);
        figure.append(&number);
        figure.append(&state);
        let bar = gtk::ProgressBar::new();
        bar.add_css_class(&format!("{PREFIX}-bar"));
        bar.set_margin_top(8);
        bar.update_property(&[gtk::accessible::Property::Label(&gettext("Carga da bateria"))]);
        // what a low or critical battery is called, in the colour of the Widget and in words
        let warning = parts::sentence(PREFIX, "warning");
        warning.set_margin_top(8);
        let time = parts::sentence(PREFIX, "quiet");
        time.set_margin_top(8);
        battery_part.append(&parts::title(PREFIX, &gettext("Bateria")));
        battery_part.append(&figure);
        battery_part.append(&bar);
        battery_part.append(&warning);
        battery_part.append(&time);
        battery_part.append(&widget_panel::rule());

        // the plan: one choice for each the daemon lists, or why there are none
        let plan_part = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let asked: Rc<RefCell<Option<(Profile, Hold)>>> = Rc::default();
        let items: Vec<(Profile, String)> = PROFILES.into_iter().map(|plan| (plan, plan.name())).collect();
        let choices = {
            let (source, panels, asked) = (self.source.clone(), panels.clone(), asked.clone());
            Choices::new(PREFIX, &items, move |_, profile| {
                source.set_profile(profile);
                // the password prompt takes the keyboard: the Painel stays until it is answered
                *asked.borrow_mut() = Some((profile, panels.hold()));
                let asked = asked.clone();
                glib::timeout_add_local_once(WAIT, move || drop(asked.borrow_mut().take()));
            })
        };
        choices.kept_by(&root);
        let (none, words) = parts::nothing(PREFIX);
        words.set_label(&absent_text());
        let (degraded, error) = (parts::sentence(PREFIX, "quiet"), parts::sentence(PREFIX, "error"));
        degraded.set_margin_top(4);
        error.set_margin_top(4);
        plan_part.append(&parts::title(PREFIX, &gettext("Plano de energia")));
        plan_part.append(choices.widget());
        plan_part.append(&none);
        plan_part.append(&degraded);
        plan_part.append(&error);
        plan_part.append(&widget_panel::rule());

        root.append(&battery_part);
        root.append(&plan_part);
        root.append(&widget_panel::footer(
            panels,
            "preferences-system-symbolic",
            &gettext("Configurações de energia"),
            power::PAGE,
            gettext("Koema Shell: não abriu o Painel de Configurações:"),
        ));

        let (weak, shown) = (root.downgrade(), Cell::new(None));
        let show = move |source: &Source| {
            let Some(root) = weak.upgrade() else { return };
            let battery = source.battery().map(|battery| widget::panel(&battery));
            let (present, timed) = (
                battery.is_some(),
                battery.as_ref().is_some_and(|b| b.time.is_some()),
            );
            let warned = battery.as_ref().is_some_and(|b| b.warning.is_some());
            battery_part.set_visible(present);
            if let Some(battery) = battery {
                number.set_label(&battery.percent);
                state.set_label(&battery.state);
                bar.set_fraction(battery.fraction);
                for (class, level) in [("low", Level::Low), ("critical", Level::Critical)] {
                    for coloured in [
                        bar.upcast_ref::<gtk::Widget>(),
                        number.upcast_ref(),
                        warning.upcast_ref(),
                    ] {
                        match battery.level == level {
                            true => coloured.add_css_class(class),
                            false => coloured.remove_css_class(class),
                        }
                    }
                }
                warning.set_label(battery.warning.as_deref().unwrap_or_default());
                warning.set_visible(battery.warning.is_some());
                let words = [
                    Some(battery.percent.as_str()),
                    Some(battery.state.as_str()),
                    battery.time.as_deref(),
                ];
                let said = words
                    .into_iter()
                    .flatten()
                    .filter(|word| !word.is_empty())
                    .collect::<Vec<_>>();
                bar.update_property(&[gtk::accessible::Property::ValueText(&said.join(", "))]);
                time.set_label(battery.time.as_deref().unwrap_or_default());
                time.set_visible(battery.time.is_some());
            }
            // nothing is said of the plan before the services were asked: "absent" is not known yet
            let plans = source.plans();
            plan_part.set_visible(source.ready());
            for plan in PROFILES {
                choices.listed(
                    plan,
                    plans.as_ref().is_some_and(|plans| plans.profiles.contains(&plan)),
                );
            }
            choices.show(
                plans.as_ref().and_then(|plans| plans.active),
                plans.is_some(),
                &[],
            );
            choices.widget().set_visible(plans.is_some());
            none.set_visible(plans.is_none());
            let note = plans
                .as_ref()
                .and_then(|plans| plans.degraded.as_deref())
                .map(degraded_note);
            degraded.set_label(note.as_deref().unwrap_or_default());
            degraded.set_visible(note.is_some());
            let refusal = source.error();
            error.set_label(refusal.as_deref().unwrap_or_default());
            error.set_visible(refusal.is_some());
            // a change of plan that was answered, one way or the other, lets the keyboard go
            let answered = {
                let asked = asked.borrow();
                asked.as_ref().is_some_and(|(profile, _)| {
                    refusal.is_some() || plans.as_ref().and_then(|plans| plans.active) == Some(*profile)
                })
            };
            if answered {
                drop(asked.borrow_mut().take());
            }
            // the Painel's size is its content's: asked again when a part came or went
            let now = Some((
                source.ready(),
                present,
                timed,
                warned,
                plans.is_some(),
                note.is_some(),
                refusal.is_some(),
            ));
            let before = shown.replace(now);
            if before.is_some() && before != now {
                panel::fit(&root);
            }
        };
        show(&self.source);
        let mut contents = self.contents.borrow_mut();
        contents.retain(|(root, _)| root.upgrade().is_some());
        contents.push((root.downgrade(), Rc::new(show)));
        drop(contents);
        root.upcast()
    }
}
