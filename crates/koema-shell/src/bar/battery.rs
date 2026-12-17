//! The Ilha's battery on screen: UPower's display device as [`koema_shell::power::dbus`] follows
//! it, shown on every view of the Widget as [`koema_shell::power::widget`] says, and on the Painel
//! the Widget opens. The Widget is not there on a machine without a battery, or until the service
//! has answered once.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::power::{
    dbus::Source,
    view::{island_battery, show_battery},
    widget,
};

use super::panel::{self, Panels};

mod content;

/// A Painel on screen: its root, so that it is dropped from the list once it is gone, and what
/// shows the services on it.
type Contents = Rc<RefCell<Vec<(glib::WeakRef<gtk::Box>, Rc<dyn Fn(&Source)>)>>>;

#[derive(Clone)]
pub struct Batteries {
    source: Source,
    views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>>,
    contents: Contents,
}

/// Shows the battery on `button`: hidden while the machine has none.
fn show(button: &gtk::Button, source: &Source) {
    let battery = source.battery();
    button.set_visible(battery.is_some());
    if let Some(battery) = battery {
        show_battery(button, &widget::shown(&battery));
    }
}

impl Batteries {
    /// Follows UPower and the power-profiles daemon on `system_bus`; without one, the machine has
    /// no battery.
    pub fn start(system_bus: Option<&gio::DBusConnection>) -> Self {
        let views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>> = Rc::default();
        let contents = Contents::default();
        let (on_views, on_contents) = (views.clone(), contents.clone());
        let source = Source::start(system_bus, move |source| {
            on_views
                .borrow_mut()
                .retain(|view| view.upgrade().inspect(|view| show(view, source)).is_some());
            // a copy: what a Painel shows may ask the source for something, which tells again
            let shown: Vec<_> = (on_contents.borrow().iter())
                .filter(|(root, _)| root.upgrade().is_some())
                .map(|(_, show)| show.clone())
                .collect();
            on_contents
                .borrow_mut()
                .retain(|(root, _)| root.upgrade().is_some());
            for show in shown {
                show(source);
            }
        });
        Self {
            source,
            views,
            contents,
        }
    }

    /// A new view, showing the battery now and at each change until it goes. A click opens the
    /// Painel below it.
    pub fn view(&self, panels: &Panels) -> gtk::Button {
        let button = island_battery(&widget::sample());
        show(&button, &self.source);
        self.views.borrow_mut().push(button.downgrade());
        let (batteries, panels) = (self.clone(), panels.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Bateria");
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                batteries.panel(&panels)
            });
        });
        button
    }
}
