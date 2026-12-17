//! The Painel the Ilha's brightness Widget opens: a slider for the screen the system dims (or, in
//! its place, why there is none), the luz noturna as a choice of its three modes, and a way to its
//! page of the Painel de Configurações. The slider follows the screen until the Painel closes.

use std::{cell::Cell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};
use koema_config::koema_comp::NightLightMode;
use koema_shell::accessibility::length_follows_text;
use koema_shell::brightness::{self, MIN_PERCENT, night, system::Source, view::glyph, widget};

use super::Brightnesses;
use crate::bar::{
    panel::{self, Panels},
    panel_parts::{self as parts, Choices},
    widget_panel::{self, WIDTH},
};

const PREFIX: &str = "brightness";

impl Brightnesses {
    /// The Painel's content, made anew each time it opens, which follows the screen until it goes.
    pub fn panel(&self, panels: &Panels) -> gtk::Widget {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class(&format!("{PREFIX}-panel"));
        // as wide as the text is large: a longer name at a larger text would otherwise be cut
        length_follows_text(&root, "width-request", WIDTH);

        // the brightness: the sun in its column, the slider and the figure; or why there is none
        let icon = glyph();
        parts::icon_column(PREFIX, &icon);
        // 0 to 100 as the Ajustes rápidos and the keys, 5% a step, never below the floor
        let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, f64::from(MIN_PERCENT), 100.0, 5.0);
        slider.set_draw_value(false);
        slider.set_round_digits(0);
        slider.adjustment().set_page_increment(5.0);
        slider.set_hexpand(true);
        slider.set_valign(gtk::Align::Center);
        slider.add_css_class(&format!("{PREFIX}-slider"));
        slider.update_property(&[gtk::accessible::Property::Label(&gettext("Brilho"))]);
        // the percent has the room of its widest, so the slider never moves with it
        let value = gtk::Label::builder().width_chars(4).xalign(1.0).build();
        value.add_css_class(&format!("{PREFIX}-value"));
        let control = parts::line();
        control.add_css_class(&format!("{PREFIX}-control"));
        control.append(&icon);
        control.append(&slider);
        control.append(&value);
        let (none, why) = parts::nothing(PREFIX);

        // set while the slider is moved to where the screen is, which asks for nothing
        let showing = Rc::new(Cell::new(false));
        let (source, shown) = (self.source.clone(), showing.clone());
        slider.connect_value_changed(move |slider| {
            if !shown.get() {
                source.slide(slider.value());
            }
        });

        // the luz noturna
        let dir = koema_config::dir();
        let modes = night::modes();
        let error = parts::sentence(PREFIX, "error");
        error.set_margin_top(4);
        // what the file says is in force, which a refusal leaves as it was
        let show_mode = {
            let dir = dir.clone();
            move |choices: &Choices<NightLightMode>| {
                let light = night::read(&dir);
                let hours = [(NightLightMode::Schedule, night::schedule_text(&light))];
                choices.show(Some(light.mode), true, &hours);
            }
        };
        let choices = {
            let (dir, error) = (dir.clone(), error.clone());
            Choices::new(PREFIX, &modes, move |choices, mode| {
                match night::set(&dir, mode) {
                    Ok(()) => error.set_visible(false),
                    Err(reason) => {
                        // TRANSLATORS: the luz noturna could not be saved, {reason} as the file's error
                        let said = gettext("Não foi possível mudar a luz noturna: {reason}")
                            .replace("{reason}", &reason);
                        error.set_label(&said);
                        error.set_visible(true);
                    }
                }
                show_mode(choices);
            })
        };
        let light = night::read(&dir);
        let hours = [(NightLightMode::Schedule, night::schedule_text(&light))];
        choices.show(Some(light.mode), true, &hours);

        choices.kept_by(&root);

        root.append(&parts::title(PREFIX, &gettext("Brilho")));
        root.append(&control);
        root.append(&none);
        root.append(&widget_panel::rule());
        root.append(&parts::title(PREFIX, &gettext("Luz noturna")));
        root.append(choices.widget());
        root.append(&error);
        root.append(&widget_panel::rule());
        root.append(&widget_panel::footer(
            panels,
            "night-light-symbolic",
            &gettext("Configurações da luz noturna"),
            night::PAGE,
            gettext("Koema Shell: não abriu o Painel de Configurações:"),
        ));

        let (weak, slider, shape) = (root.downgrade(), slider.downgrade(), Cell::new(None));
        let show = move |source: &Source| {
            let (Some(root), Some(slider)) = (weak.upgrade(), slider.upgrade()) else {
                return false;
            };
            let light = source.shown();
            let said = widget::slider(light.as_ref());
            control.set_visible(light.is_some());
            // left where the finger put it while it stands for the step the screen is at
            if let Some(backlight) = source.backlight()
                && (!brightness::stands_for(&backlight, slider.value()) || !said.enabled)
            {
                showing.set(true);
                slider.set_value(f64::from(said.percent));
                showing.set(false);
            }
            value.set_label(&said.text);
            slider.update_property(&[
                gtk::accessible::Property::ValueText(&said.text),
                gtk::accessible::Property::Description(&said.why),
            ]);
            control.set_sensitive(said.enabled);
            // its own state too, which is what a screen reader is told
            slider.set_sensitive(said.enabled);
            why.set_label(&said.why);
            none.set_visible(!said.enabled);
            // the Painel's size is its content's: asked again when a part came or went
            let now = Some((light.is_some(), said.enabled));
            let before = shape.replace(now);
            if before.is_some() && before != now {
                panel::fit(&root);
            }
            true
        };
        show(&self.source);
        self.rows.borrow_mut().push(Box::new(show));
        self.follows(&root);
        root.upcast()
    }
}
