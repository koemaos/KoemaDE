//! The real source of the Ilha's media Widget: the players on the session bus, shown on every
//! view of it as [`koema_shell::media`] says, and a click's request to the player shown.

use std::{cell::RefCell, rc::Rc};

use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::{media::dbus::Source, zones};

#[derive(Clone)]
pub struct Media {
    /// None without a session bus: the Widget never shows.
    source: Option<Source>,
    views: Rc<RefCell<Vec<glib::WeakRef<gtk::Box>>>>,
}

impl Media {
    pub fn start(bus: Option<gio::DBusConnection>) -> Self {
        let views: Rc<RefCell<Vec<glib::WeakRef<gtk::Box>>>> = Rc::default();
        let source = bus.map(|bus| {
            let views = views.clone();
            Source::start(&bus, move |source| {
                let shown = source.shown();
                views.borrow_mut().retain(|view| {
                    (view.upgrade())
                        .inspect(|view| zones::show_media(view, shown.as_ref()))
                        .is_some()
                });
            })
        });
        Self { source, views }
    }

    /// A media key: asks the player shown, as the Widget's buttons do.
    pub fn press(&self, button: koema_shell::media::Button) {
        if let Some(source) = &self.source {
            source.press(button);
        }
    }

    /// A new view, showing the player shown now and at each change until it goes.
    pub fn view(&self) -> gtk::Box {
        let shown = self.source.as_ref().and_then(Source::shown);
        let source = self.source.clone();
        let view = zones::island_media(shown.as_ref(), move |button| {
            if let Some(source) = &source {
                source.press(button);
            }
        });
        self.views.borrow_mut().push(view.downgrade());
        view
    }
}
