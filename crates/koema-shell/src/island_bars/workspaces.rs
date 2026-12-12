//! The Ilha's Widget of the Áreas de Trabalho on one monitor, fed by koemaWM's Área list: the
//! view is the library's, [`zones::island_workspaces`], made anew whenever the Áreas change.

use std::{cell::RefCell, rc::Rc};

use gtk4::{self as gtk, gdk, prelude::*};
use koema_shell::zones;

use crate::koemawm::Koemawm;

/// `monitor`'s Áreas, hidden while koemaWM has told none; a click on one asks koemaWM to show it.
pub fn view(koemawm: &Rc<Koemawm>, monitor: &gdk::Monitor) -> gtk::Box {
    view_as(koemawm, monitor, |visible, activate| {
        zones::island_workspaces(visible, move |place| activate(place))
    })
}

/// The library's view of the Áreas, each visible or not, with what a click on one does.
type Made = fn(&[bool], Rc<dyn Fn(usize)>) -> gtk::Box;

/// [`view`], with the library's view that `made` gives for the Áreas and what a click does.
pub fn view_as(koemawm: &Rc<Koemawm>, monitor: &gdk::Monitor, made: Made) -> gtk::Box {
    let view = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let shown = RefCell::new(None);
    let show = {
        let (weak, monitor, view) = (Rc::downgrade(koemawm), monitor.clone(), view.downgrade());
        move || {
            let (Some(koemawm), Some(view)) = (weak.upgrade(), view.upgrade()) else {
                return;
            };
            let areas = koemawm.areas_on(&monitor);
            if shown.borrow().as_ref() == Some(&areas) {
                return;
            }
            if let Some(before) = view.first_child() {
                view.remove(&before);
            }
            let visible: Vec<bool> = areas.iter().map(|(_, visible)| *visible).collect();
            let handles: Vec<_> = areas.iter().map(|(area, _)| area.clone()).collect();
            let weak = weak.clone();
            let activate: Rc<dyn Fn(usize)> = Rc::new(move |place| {
                if let Some(koemawm) = weak.upgrade() {
                    koemawm.activate(&handles[place]);
                }
            });
            view.append(&made(&visible, activate));
            view.set_visible(!areas.is_empty());
            shown.replace(Some(areas));
        }
    };
    show();
    // shortcut: a bar made anew leaves this callback registered, idle once its view is gone;
    // unregister it if bars come to be made anew often
    koemawm.on_dispatch(move |changed| {
        if changed {
            show();
        }
    });
    view
}
