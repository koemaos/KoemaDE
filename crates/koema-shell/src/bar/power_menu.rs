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

use crate::koemawm::Koemawm;

/// What shows the power menu on a row of the Ajustes rápidos; `false` once the row is gone.
type Rows = Rc<RefCell<Vec<Box<dyn Fn(&Shown) -> bool>>>>;

#[derive(Clone)]
pub struct PowerMenus {
    source: Source,
    /// Locking and quitting are koemaWM's; `None` when its protocols are not there.
    koemawm: Option<Rc<Koemawm>>,
    rows: Rows,
}

impl PowerMenus {
    /// Follows logind on `system_bus`; without one, the service is absent.
    pub fn start(system_bus: Option<&gio::DBusConnection>, koemawm: Option<Rc<Koemawm>>) -> Self {
        let rows = Rows::default();
        let (on_rows, of_koemawm) = (rows.clone(), koemawm.clone());
        let source = Source::start(system_bus, move |source| {
            let shown = source.shown(session(of_koemawm.as_ref()));
            on_rows.borrow_mut().retain(|show| show(&shown));
        });
        Self {
            source,
            koemawm,
            rows,
        }
    }

    /// The row: the buttons, the question of the one that asks first, and the last error.
    /// Made when the Painel opens, which asks logind anew what is free.
    pub fn row(&self) -> gtk::Box {
        // as koemaWM says when the Painel opens
        let session = session(self.koemawm.as_ref());
        let row = gtk::Box::new(gtk::Orientation::Vertical, 6);
        row.add_css_class("quick-settings-power");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        buttons.set_homogeneous(true);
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
        row.append(&buttons);
        row.append(&asking);
        row.append(&message);

        // what is being asked about, if anything
        let asked: Rc<Cell<Option<Action>>> = Rc::default();
        // when the question came up: Confirmar is deaf to the rest of a double click
        let asked_at = Rc::new(Cell::new(std::time::Instant::now()));
        // closes the question; the buttons take clicks again as the model says
        let close = {
            let (asked, asking, buttons, source) = (
                asked.clone(),
                asking.downgrade(),
                buttons.downgrade(),
                self.source.clone(),
            );
            move || {
                let (Some(asking), Some(buttons)) = (asking.upgrade(), buttons.upgrade()) else {
                    return None;
                };
                let action = asked.take()?;
                asking.set_visible(false);
                let shown = source.shown(session);
                let mut button = buttons.first_child();
                for of in &shown.buttons {
                    let Some(this) = button else { break };
                    this.set_sensitive(of.sensitive);
                    button = this.next_sibling();
                }
                super::panel::fit(&buttons);
                Some(action)
            }
        };
        // does what was asked, if it is still allowed
        let act = {
            let (source, koemawm) = (self.source.clone(), self.koemawm.clone());
            move |action: Action| {
                if !power_menu::allowed(source.service(), session, action) {
                    return;
                }
                match (action, &koemawm) {
                    (Action::Lock, Some(koemawm)) => koemawm.lock(),
                    (Action::Lock, None) => {}
                    (Action::Quit, Some(koemawm)) => koemawm.quit(),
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
            let (close, buttons) = (close.clone(), buttons.downgrade());
            move || {
                let Some(action) = close() else { return };
                let shown = power_menu::shown(None, session, None);
                let position = (shown.buttons.iter())
                    .position(|of| of.action == action)
                    .unwrap_or(0);
                let mut button = buttons.upgrade().and_then(|buttons| buttons.first_child());
                for _ in 0..position {
                    button = button.and_then(|button| button.next_sibling());
                }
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

        let made: RefCell<Vec<(Action, gtk::Button)>> = RefCell::default();
        let weak = row.downgrade();
        let show = move |shown: &Shown| {
            let Some(row) = weak.upgrade() else { return false };
            let mut made = made.borrow_mut();
            // the same buttons for as long as the row lives: koemaWM does not change its mind
            if made.is_empty() {
                *made = (shown.buttons.iter())
                    .map(|of| {
                        let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
                        content.append(&gtk::Image::from_gicon(&gio::ThemedIcon::from_names(of.icons)));
                        content.append(&gtk::Label::new(Some(&of.label)));
                        let button = gtk::Button::builder().child(&content).build();
                        button.add_css_class("flat");
                        button.add_css_class("quick-settings-power-button");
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
            }
            // the question closes when its action stops being free
            if let Some(action) = asked.get() {
                let still = (shown.buttons.iter()).any(|of| of.action == action && of.sensitive);
                if !still {
                    close();
                }
            }
            for ((_, button), of) in made.iter().zip(&shown.buttons) {
                button.set_sensitive(of.sensitive && asked.get().is_none());
                button.update_property(&[gtk::accessible::Property::Description(&of.why)]);
                button.set_tooltip_text((!of.why.is_empty()).then_some(of.why.as_str()));
            }
            // without logind the row says so where an error would be
            let says = shown.error.as_deref().unwrap_or(&shown.why);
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

fn session(koemawm: Option<&Rc<Koemawm>>) -> Session {
    Session {
        can_quit: koemawm.is_some_and(|koemawm| koemawm.can_quit()),
        can_lock: koemawm.is_some_and(|koemawm| koemawm.can_lock()),
    }
}
