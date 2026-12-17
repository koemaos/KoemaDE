//! The real source of the Ilha's keyboard layout: what Koema Comp tells of the keyboard, shown on
//! every view of it as [`koema_shell::keyboard_layout`] says, and a click's request for the next.

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use gtk4::{self as gtk, glib, prelude::*};
use koema_shell::{keyboard_layout, zones};

use crate::koema_comp::KoemaComp;

#[derive(Clone)]
pub struct KeyboardLayouts {
    koema_comp: Weak<KoemaComp>,
    views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>>,
}

impl KeyboardLayouts {
    /// Follows what `koema-comp` tells, from now on.
    pub fn start(koema_comp: &Rc<KoemaComp>) -> Self {
        let layouts = Self {
            koema_comp: Rc::downgrade(koema_comp),
            views: Rc::default(),
        };
        let shown = layouts.clone();
        koema_comp.on_keyboard_and_monitors(move || shown.show());
        layouts
    }

    /// A new view, showing the layout in force now and at each change until it goes; a click on
    /// it puts the next one in force.
    pub fn view(&self) -> gtk::Button {
        let button = zones::island_keyboard_layout(self.shown().as_ref());
        let layouts = self.clone();
        button.connect_clicked(move |_| layouts.click());
        self.views.borrow_mut().push(button.downgrade());
        button
    }

    fn shown(&self) -> Option<keyboard_layout::Shown> {
        let koema_comp = self.koema_comp.upgrade()?;
        keyboard_layout::shown(&koema_comp.received.borrow().keyboard_and_monitors)
    }

    fn show(&self) {
        let shown = self.shown();
        self.views.borrow_mut().retain(|view| {
            (view.upgrade())
                .inspect(|view| zones::show_keyboard_layout(view, shown.as_ref()))
                .is_some()
        });
    }

    fn click(&self) {
        let Some(koema_comp) = self.koema_comp.upgrade() else {
            return;
        };
        let next = keyboard_layout::after_click(&koema_comp.received.borrow().keyboard_and_monitors);
        if let Some(next) = next {
            koema_comp.set_keyboard_layout(next);
        }
    }
}
