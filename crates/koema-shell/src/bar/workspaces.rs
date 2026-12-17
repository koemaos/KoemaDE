//! The bar's alternador de Áreas de Trabalho on one monitor: the Ilha's view of the Áreas
//! ([`crate::island_bars::workspaces`]) with the bar's names for the Tema, the wheel going from
//! one Área to the next, and `shell.toml`'s `workspace_switcher` showing or hiding it.

use std::{cell::RefCell, rc::Rc};

use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_shell::zones;

use crate::koema_comp::KoemaComp;

type Shown = (bool, Vec<glib::WeakRef<gtk::Box>>);

thread_local! {
    /// Whether `shell.toml` wants it, and the one of every bar.
    static SHOWN: RefCell<Shown> = const { RefCell::new((true, Vec::new())) };
}

/// Shows or hides the alternador of every bar, now and from now on.
pub fn follow(on: bool) {
    SHOWN.with_borrow_mut(|(shown, views)| {
        *shown = on;
        views.retain(|view| view.upgrade().is_some());
        for view in views.iter().filter_map(|view| view.upgrade()) {
            view.set_visible(on);
        }
    });
}

/// `monitor`'s alternador. The wheel over it shows the next Área, down, or the one before, up,
/// and stops at the first and at the last.
pub fn view(koema_comp: &Rc<KoemaComp>, monitor: &gdk::Monitor) -> gtk::Box {
    let areas = crate::island_bars::workspaces::view_as(koema_comp, monitor, |visible, activate| {
        zones::taskbar_workspaces(visible, move |place| activate(place))
    });
    // the Áreas hide themselves while Koema Comp told none: the key's switch is one box out
    let view = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    view.append(&areas);
    let wheel = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
    );
    let (weak, on) = (Rc::downgrade(koema_comp), monitor.clone());
    wheel.connect_scroll(move |_, _, dy| {
        let Some(koema_comp) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let areas = koema_comp.areas_on(&on);
        let shown = areas.iter().position(|(_, visible)| *visible);
        let to = shown.and_then(|at| {
            if dy > 0.0 {
                at.checked_add(1)
            } else {
                at.checked_sub(1)
            }
        });
        if let Some((area, _)) = to.and_then(|to| areas.get(to)) {
            koema_comp.activate(area);
        }
        glib::Propagation::Stop
    });
    view.add_controller(wheel);
    SHOWN.with_borrow_mut(|(shown, views)| {
        view.set_visible(*shown);
        views.push(view.downgrade());
    });
    view
}
