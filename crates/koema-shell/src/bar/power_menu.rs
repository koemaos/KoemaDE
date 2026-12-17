//! The power menu on screen, at the foot of the Ajustes rápidos: a button for each action
//! [`koema_shell::power_menu`] offers. Suspending is done at the click; restarting, powering
//! off and quitting are asked about first, in a line below the buttons, so that neither a
//! double click nor a key held down confirms: the buttons take no click meanwhile, the
//! keyboard is put on Cancelar, and Confirmar takes no click for as long as a double click
//! lasts (a Painel that grows upwards puts it where the pointer was).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::power_menu::{self, Action, Session, Shown, dbus::Source};

use crate::koema_comp::KoemaComp;

/// What shows the power menu on a row of the Ajustes rápidos; `false` once the row is gone.
type Rows = Rc<RefCell<Vec<Box<dyn Fn(&Shown) -> bool>>>>;

/// How a row of the power menu looks.
enum Look {
    /// The Ajustes rápidos': each button an icon over its name.
    Labelled,
    /// The Menu Iniciar's foot: icons alone, with the widget at their left.
    Footer(gtk::Widget),
}

#[derive(Clone)]
pub struct PowerMenus {
    source: Source,
    /// Locking and quitting are Koema Comp's; `None` when its protocols are not there.
    koema_comp: Option<Rc<KoemaComp>>,
    rows: Rows,
}

impl PowerMenus {
    /// Follows logind on `system_bus`; without one, the service is absent.
    pub fn start(system_bus: Option<&gio::DBusConnection>, koema_comp: Option<Rc<KoemaComp>>) -> Self {
        let rows = Rows::default();
        let (on_rows, of_koema_comp) = (rows.clone(), koema_comp.clone());
        let source = Source::start(system_bus, move |source| {
            let shown = source.shown(session(of_koema_comp.as_ref()));
            on_rows.borrow_mut().retain(|show| show(&shown));
        });
        Self {
            source,
            koema_comp,
            rows,
        }
    }

    /// The row: the buttons, the question of the one that asks first, and the last error.
    /// Made when the Painel opens, which asks logind anew what is free.
    pub fn row(&self) -> gtk::Box {
        self.made(Look::Labelled)
    }

    /// The foot of the Menu Iniciar: the buttons for locking, suspending, restarting, powering off
    /// and quitting, icons alone, with `user` at their left; the question takes the place of both,
    /// so that the foot keeps its height. The same actions, in the same order, and the same
    /// question as [`Self::row`].
    pub fn footer(&self, user: &impl IsA<gtk::Widget>) -> gtk::Box {
        self.made(Look::Footer(user.clone().upcast()))
    }

    fn made(&self, look: Look) -> gtk::Box {
        // as Koema Comp says when the Painel opens
        let session = session(self.koema_comp.as_ref());
        let footer = matches!(look, Look::Footer(_));
        let row = gtk::Box::new(gtk::Orientation::Vertical, 6);
        row.add_css_class(if footer {
            "start-menu-power"
        } else {
            "quick-settings-power"
        });
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        buttons.set_homogeneous(!footer);
        let question = gtk::Label::builder().hexpand(true).xalign(0.0).build();
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let confirm = gtk::Button::with_label(&gettext("Confirmar"));
        confirm.add_css_class("destructive-action");
        let asking = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        asking.add_css_class("quick-settings-confirm");
        asking.set_visible(false);
        asking.append(&question);
        asking.append(&cancel);
        asking.append(&confirm);
        let message = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(1)
            .visible(false)
            .build();
        message.add_css_class("quick-settings-error");
        match &look {
            Look::Labelled => row.append(&buttons),
            Look::Footer(user) => {
                let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                user.set_hexpand(true);
                top.append(user);
                top.append(&buttons);
                row.append(&top);
                asking.connect_visible_notify(move |asking| top.set_visible(!asking.is_visible()));
            }
        }
        row.append(&asking);
        row.append(&message);

        // each button of the row, by its action
        let made: Rc<RefCell<Vec<(Action, gtk::Button)>>> = Rc::default();
        // what is being asked about, if anything
        let asked: Rc<Cell<Option<Action>>> = Rc::default();
        // when the question came up: Confirmar is deaf to the rest of a double click
        let asked_at = Rc::new(Cell::new(std::time::Instant::now()));
        // closes the question; the buttons take clicks again as the model says
        let close = {
            let (asked, asking, buttons, source, made) = (
                asked.clone(),
                asking.downgrade(),
                buttons.downgrade(),
                self.source.clone(),
                made.clone(),
            );
            move || {
                let (Some(asking), Some(buttons)) = (asking.upgrade(), buttons.upgrade()) else {
                    return None;
                };
                let action = asked.take()?;
                asking.set_visible(false);
                let shown = source.shown(session);
                for (action, button) in made.borrow().iter() {
                    if let Some(of) = shown.buttons.iter().find(|of| of.action == *action) {
                        button.set_sensitive(of.sensitive);
                    }
                }
                super::panel::fit(&buttons);
                Some(action)
            }
        };
        // does what was asked, if it is still allowed
        let act = {
            let (source, koema_comp) = (self.source.clone(), self.koema_comp.clone());
            move |action: Action| {
                if !power_menu::allowed(source.service(), session, action) {
                    return;
                }
                match (action, &koema_comp) {
                    (Action::Lock, Some(koema_comp)) => koema_comp.lock(),
                    (Action::Lock, None) => {}
                    (Action::Quit, Some(koema_comp)) => koema_comp.quit(),
                    (Action::Quit, None) => {}
                    _ => source.act(action),
                }
            }
        };
        confirm.connect_clicked({
            let (close, act, asked_at) = (close.clone(), act.clone(), asked_at.clone());
            move |confirm| {
                let double_click = confirm.settings().gtk_double_click_time().max(0) as u128;
                if asked_at.get().elapsed().as_millis() <= double_click {
                    return;
                }
                if let Some(action) = close() {
                    act(action);
                }
            }
        });
        // Cancelar, and Esc: the question goes, the Painel stays, the keyboard back on the button
        let give_up = {
            let (close, made) = (close.clone(), made.clone());
            move || {
                let Some(action) = close() else { return };
                let button = (made.borrow().iter())
                    .find(|(of, _)| *of == action)
                    .map(|(_, button)| button.clone());
                if let Some(button) = button {
                    button.grab_focus();
                }
            }
        };
        cancel.connect_clicked({
            let give_up = give_up.clone();
            move |_| give_up()
        });
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gtk::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            give_up();
            glib::Propagation::Stop
        });
        asking.add_controller(keys);

        let weak = row.downgrade();
        let show = move |shown: &Shown| {
            let Some(row) = weak.upgrade() else { return false };
            // the same buttons for as long as the row lives: Koema Comp does not change its mind
            if made.borrow().is_empty() {
                let new: Vec<_> = shown
                    .buttons
                    .iter()
                    .map(|of| {
                        let icon = gio::ThemedIcon::from_names(of.icons);
                        let button = match footer {
                            // the name is the tooltip's and the screen reader's
                            true => {
                                let image = gtk::Image::from_gicon(&icon);
                                image.set_pixel_size(20);
                                let button = gtk::Button::builder().child(&image).build();
                                button.add_css_class("start-menu-power-button");
                                button
                            }
                            false => {
                                let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
                                content.append(&gtk::Image::from_gicon(&icon));
                                content.append(&gtk::Label::new(Some(&of.label)));
                                let button = gtk::Button::builder().child(&content).build();
                                button.add_css_class("quick-settings-power-button");
                                button
                            }
                        };
                        button.add_css_class("flat");
                        button.update_property(&[gtk::accessible::Property::Label(&of.label)]);
                        let action = of.action;
                        let (asked, asking, question, cancel) =
                            (asked.clone(), asking.clone(), question.clone(), cancel.clone());
                        let asked_at = asked_at.clone();
                        let (act, weak_buttons) = (act.clone(), buttons.downgrade());
                        button.connect_clicked(move |_| match power_menu::question(action) {
                            None => act(action),
                            Some(text) => {
                                let Some(buttons) = weak_buttons.upgrade() else {
                                    return;
                                };
                                asked.set(Some(action));
                                asked_at.set(std::time::Instant::now());
                                question.set_label(&text);
                                // no button takes a click while one is asked about
                                let mut button = buttons.first_child();
                                while let Some(this) = button {
                                    this.set_sensitive(false);
                                    button = this.next_sibling();
                                }
                                asking.set_visible(true);
                                cancel.grab_focus();
                                super::panel::fit(&asking);
                            }
                        });
                        buttons.append(&button);
                        (action, button)
                    })
                    .collect();
                *made.borrow_mut() = new;
            }
            // the question closes when its action stops being free
            if let Some(action) = asked.get() {
                let still = (shown.buttons.iter()).any(|of| of.action == action && of.sensitive);
                if !still {
                    close();
                }
            }
            for (action, button) in made.borrow().iter() {
                let Some(of) = shown.buttons.iter().find(|of| of.action == *action) else {
                    continue;
                };
                button.set_sensitive(of.sensitive && asked.get().is_none());
                button.update_property(&[gtk::accessible::Property::Description(&of.why)]);
                let tooltip = match (footer, of.why.is_empty()) {
                    (false, true) => None,
                    (false, false) => Some(of.why.clone()),
                    // an icon alone: the tooltip names it, and says why it does nothing
                    (true, true) => Some(of.label.clone()),
                    (true, false) => Some(format!("{}: {}", of.label, of.why)),
                };
                button.set_tooltip_text(tooltip.as_deref());
            }
            // without logind the row says so where an error would be; the foot, whose buttons
            // say it in their tooltips, only tells of an error
            let says = match (shown.error.as_deref(), footer) {
                (Some(error), _) => error,
                (None, false) => &shown.why,
                (None, true) => "",
            };
            message.set_label(says);
            message.set_visible(!says.is_empty());
            if shown.available {
                message.add_css_class("quick-settings-error");
                message.remove_css_class("quick-settings-status");
            } else {
                message.remove_css_class("quick-settings-error");
                message.add_css_class("quick-settings-status");
            }
            super::panel::fit(&row);
            true
        };
        let shown = self.source.shown(session);
        show(&shown);
        // the rows of the Painéis closed since go now, not at logind's next change
        let mut rows = self.rows.borrow_mut();
        rows.retain(|show| show(&shown));
        rows.push(Box::new(show));
        drop(rows);
        self.source.refresh();
        row
    }
}

fn session(koema_comp: Option<&Rc<KoemaComp>>) -> Session {
    Session {
        can_quit: koema_comp.is_some_and(|koema_comp| koema_comp.can_quit()),
        can_lock: koema_comp.is_some_and(|koema_comp| koema_comp.can_lock()),
    }
}
