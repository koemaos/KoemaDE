//! The Ilha's Widget of the Áreas de Trabalho on one monitor, fed by Koema Comp's Área list: the
//! view is the library's, [`zones::island_workspaces`], made anew whenever the Áreas change.

use std::{cell::RefCell, rc::Rc};

use gtk4::{self as gtk, gdk, prelude::*};
use koema_shell::zones;

use crate::koema_comp::KoemaComp;

/// `monitor`'s Áreas, hidden while Koema Comp has told none; a click on one asks Koema Comp to show it.
pub fn view(koema_comp: &Rc<KoemaComp>, monitor: &gdk::Monitor) -> gtk::Box {
    view_as(koema_comp, monitor, |visible, activate| {
        zones::island_workspaces(visible, move |place| activate(place))
    })
}

/// The library's view of the Áreas, each visible or not, with what a click on one does.
type Made = fn(&[bool], Rc<dyn Fn(usize)>) -> gtk::Box;

/// [`view`], with the library's view that `made` gives for the Áreas and what a click does, and
/// each number lit while a window of its Área, which is not shown, asks for attention.
pub fn view_as(koema_comp: &Rc<KoemaComp>, monitor: &gdk::Monitor, made: Made) -> gtk::Box {
    let view = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let shown = RefCell::new(None);
    let show = {
        let (weak, monitor, view) = (Rc::downgrade(koema_comp), monitor.clone(), view.downgrade());
        move || {
            let (Some(koema_comp), Some(view)) = (weak.upgrade(), view.upgrade()) else {
                return;
            };
            let areas = koema_comp.areas_on(&monitor);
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
                if let Some(koema_comp) = weak.upgrade() {
                    koema_comp.activate(&handles[place]);
                }
            });
            view.append(&made(&visible, activate));
            view.set_visible(!areas.is_empty());
            shown.replace(Some(areas));
        }
    };
    show();
    // an Área that is not shown lights its number while a window of it asks for attention. After
    // the callback above, which makes the buttons anew when the Áreas change
    let light = {
        let (weak, on, view) = (Rc::downgrade(koema_comp), monitor.clone(), view.downgrade());
        move || {
            let (Some(koema_comp), Some(view)) = (weak.upgrade(), view.upgrade()) else {
                return;
            };
            let listed = koema_comp.areas_on(&on);
            zones::show_workspaces_asking(&view, &koema_comp.areas_asking(&listed));
        }
    };
    // shortcut: a bar made anew leaves this callback registered, idle once its view is gone;
    // unregister it if bars come to be made anew often
    koema_comp.on_dispatch(move |changed| {
        if changed {
            show();
        }
    });
    light();
    koema_comp.on_dispatch(move |changed| {
        if changed {
            light();
        }
    });
    view
}
