//! The Ilha's two Widgets of the Notificações: how many the Histórico holds, and the Não
//! perturbe. Each view follows the service until it goes.

use std::{cell::RefCell, rc::Rc};

use gtk4::{self as gtk, glib, prelude::*};
use koema_shell::{
    notifications::{count_shown, dbus::Service, quiet_shown},
    zones,
};

use super::{
    calendar::{Place, history, other_owner},
    widget_panel,
};

pub struct Notices {
    service: Service,
    counts: RefCell<Vec<glib::WeakRef<gtk::Button>>>,
    quiets: RefCell<Vec<glib::WeakRef<gtk::ToggleButton>>>,
}

impl Notices {
    pub fn start(service: &Service) -> Rc<Self> {
        let notices = Rc::new(Self {
            service: service.clone(),
            counts: RefCell::default(),
            quiets: RefCell::default(),
        });
        let weak = Rc::downgrade(&notices);
        service.follow(move |_| {
            if let Some(notices) = weak.upgrade() {
                notices.show();
            }
        });
        notices
    }

    /// A new view of the count, showing it now and at each change until it goes.
    pub fn count(&self) -> gtk::Button {
        let other = other_owner(&self.service);
        let view = zones::island_notifications(count_shown(self.service.count(), other.as_deref()).as_ref());
        self.counts.borrow_mut().push(view.downgrade());
        view
    }

    /// A new view of the Não perturbe, which a click turns on and off.
    pub fn quiet(&self) -> gtk::ToggleButton {
        let other = other_owner(&self.service);
        let view =
            zones::island_do_not_disturb(&quiet_shown(self.service.do_not_disturb(), other.as_deref()));
        let service = self.service.clone();
        view.connect_toggled(move |view| service.set_do_not_disturb(view.is_active()));
        self.quiets.borrow_mut().push(view.downgrade());
        view
    }

    /// The Painel do Widget de notificações: the Histórico, the one the calendar's Painel has
    /// under the month, in a Painel of its own.
    pub fn panel(&self) -> gtk::Widget {
        let root = widget_panel::root("notifications-panel");
        root.append(&history(&self.service, Place::OwnPainel));
        root.upcast()
    }

    fn show(&self) {
        let other = other_owner(&self.service);
        let count = count_shown(self.service.count(), other.as_deref());
        let quiet = quiet_shown(self.service.do_not_disturb(), other.as_deref());
        // the views alive, taken out first: showing one may come back here
        let counts: Vec<_> = {
            let mut views = self.counts.borrow_mut();
            views.retain(|view| view.upgrade().is_some());
            views.iter().filter_map(glib::WeakRef::upgrade).collect()
        };
        let quiets: Vec<_> = {
            let mut views = self.quiets.borrow_mut();
            views.retain(|view| view.upgrade().is_some());
            views.iter().filter_map(glib::WeakRef::upgrade).collect()
        };
        for view in counts {
            zones::show_notifications(&view, count.as_ref());
        }
        for view in quiets {
            zones::show_do_not_disturb(&view, &quiet);
        }
    }
}
