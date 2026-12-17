//! The Ilha's three Widgets of the Tiling on one monitor, fed by what Koema Comp tells through the
//! Protocolo Koema ([`koema_shell::tiling`]) and by its window list: the layout, the Pilha of
//! the active window, and the control. The views are the library's, in [`zones`]; each is shown
//! again only when what it shows changed.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_shell::{
    tiling::{self, AreaTiling, Control},
    zones::{self, ControlButton},
};

use crate::{
    bar::Sources,
    koema_comp::{Area, Handle, KoemaComp, ListedWindow},
};

/// What Koema Comp told of `monitor`: the Área de Trabalho it shows, with its Tiling, and its
/// active window.
struct Here {
    area: Option<Area>,
    tiling: Option<AreaTiling>,
    active: Option<ListedWindow>,
}

fn here(koema_comp: &KoemaComp, monitor: &gdk::Monitor) -> Here {
    let areas = koema_comp.areas_on(monitor);
    let area = areas.into_iter().find(|(_, shown)| *shown).map(|(area, _)| area);
    let received = koema_comp.received.borrow();
    let tiling = area.as_ref().and_then(|area| received.tiling.area(area)).cloned();
    let output = monitor
        .downcast_ref::<gdk4_wayland::WaylandMonitor>()
        .and_then(|monitor| monitor.wl_output());
    let active = output.and_then(|output| {
        let mut windows = received.windows().into_iter();
        windows.find(|window| window.active && window.monitors.contains(&output))
    });
    Here { area, tiling, active }
}

/// Runs `show` now and after each dispatch that brought something.
// shortcut: a bar made anew leaves this callback registered, idle once its view is gone;
// unregister it if bars come to be made anew often
fn follow(koema_comp: &Rc<KoemaComp>, show: impl Fn() + 'static) {
    show();
    koema_comp.on_dispatch(move |changed| {
        if changed {
            show();
        }
    });
}

/// The layout of the Área de Trabalho `monitor` shows; a click asks Koema Comp for the next one,
/// a right click for the one before, and each notch of the wheel for one more.
pub fn layout(koema_comp: &Rc<KoemaComp>, monitor: &gdk::Monitor) -> gtk::Button {
    let button = zones::island_tiling_layout(None);
    let step = {
        let (weak, monitor) = (Rc::downgrade(koema_comp), monitor.clone());
        move |steps: isize| {
            let Some(koema_comp) = weak.upgrade() else {
                return;
            };
            let here = here(&koema_comp, &monitor);
            let (Some(area), Some(tiling)) = (here.area, here.tiling) else {
                return;
            };
            let layouts = koema_comp.received.borrow().tiling.layouts().to_vec();
            if let Some(next) = tiling::layout_after(&layouts, &tiling.layout, steps) {
                koema_comp.set_area_layout(&area, next);
            }
        }
    };
    let next = step.clone();
    button.connect_clicked(move |_| next(1));
    let right = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
    let previous = step.clone();
    right.connect_pressed(move |_, _, _, _| previous(-1));
    button.add_controller(right);
    let scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
    );
    scroll.connect_scroll(move |_, _, notches| {
        // whole notches: down goes on, up goes back
        step(notches.round() as isize);
        glib::Propagation::Stop
    });
    button.add_controller(scroll);

    let shown = RefCell::new(None);
    let (weak, monitor, view) = (Rc::downgrade(koema_comp), monitor.clone(), button.downgrade());
    follow(koema_comp, move || {
        let (Some(koema_comp), Some(view)) = (weak.upgrade(), view.upgrade()) else {
            return;
        };
        let name = tiling::layout_shown(here(&koema_comp, &monitor).tiling.as_ref());
        if *shown.borrow() != Some(name.clone()) {
            zones::show_tiling_layout(&view, name.as_deref());
            shown.replace(Some(name));
        }
    });
    button
}

/// The Pilha of the active window of `monitor`: an icon for each of its windows; a click on one
/// asks Koema Comp to show it. Hidden while the active window is in none.
pub fn stack(sources: &Sources, koema_comp: &Rc<KoemaComp>, monitor: &gdk::Monitor) -> gtk::Box {
    let view = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    view.set_visible(false);
    // what is shown: each window, its app, its title and whether it is the one in sight
    let shown: RefCell<Vec<(Handle, String, String, bool)>> = RefCell::default();
    let (weak, monitor, sources) = (Rc::downgrade(koema_comp), monitor.clone(), sources.clone());
    let weak_view = view.downgrade();
    follow(koema_comp, move || {
        let (Some(koema_comp), Some(view)) = (weak.upgrade(), weak_view.upgrade()) else {
            return;
        };
        let now = {
            let active = here(&koema_comp, &monitor).active;
            let received = koema_comp.received.borrow();
            let windows = received.windows();
            let area = active
                .as_ref()
                .and_then(|active| received.area_of(&active.handle));
            // the windows of the active one's Área de Trabalho: a Pilha's number is the Área's
            let of_its_area: Vec<Handle> = (windows.iter())
                .filter(|window| area.is_some() && received.area_of(&window.handle) == area)
                .map(|window| window.handle.clone())
                .collect();
            let members = active.map_or_else(Vec::new, |active| {
                tiling::stack(&received.tiling, &active.handle, &of_its_area)
            });
            let listed = members.into_iter().filter_map(|(handle, in_sight)| {
                let window = windows.iter().find(|window| window.handle == handle)?;
                Some((handle, window.app_id.clone(), window.title.clone(), in_sight))
            });
            listed.collect::<Vec<_>>()
        };
        if *shown.borrow() == now {
            return;
        }
        if let Some(before) = view.first_child() {
            view.remove(&before);
        }
        let icons = (now.iter())
            .map(|(_, app_id, title, in_sight)| (sources.app_image(app_id), title.clone(), *in_sight))
            .collect();
        let handles: Vec<Handle> = now.iter().map(|(handle, ..)| handle.clone()).collect();
        let weak = weak.clone();
        view.append(&zones::island_stack(icons, move |place| {
            if let Some(koema_comp) = weak.upgrade() {
                koema_comp.activate_window(&handles[place]);
            }
        }));
        view.set_visible(!now.is_empty());
        shown.replace(now);
    });
    view
}

/// The control of the Tiling on `monitor`, with those of its buttons that `buttons` keeps
/// (Tiling, monóculo, flutuante): each asks Koema Comp for the other state of the Área de Trabalho
/// the monitor shows, or of its active window.
pub fn control(koema_comp: &Rc<KoemaComp>, monitor: &gdk::Monitor, buttons: [bool; 3]) -> gtk::Box {
    let press = {
        let (weak, monitor) = (Rc::downgrade(koema_comp), monitor.clone());
        move |button: ControlButton, on: bool| {
            let Some(koema_comp) = weak.upgrade() else {
                return;
            };
            let here = here(&koema_comp, &monitor);
            match (button, here.area, here.active) {
                (ControlButton::Tiling, Some(area), _) => koema_comp.set_area_tiling(&area, on),
                (ControlButton::Monocle, Some(area), _) => koema_comp.set_area_monocle(&area, on),
                (ControlButton::Floating, _, Some(active)) => {
                    koema_comp.set_window_floating(&active.handle, on)
                }
                _ => {}
            }
        }
    };
    let view = zones::island_tiling_control(buttons, None, press);
    let shown: Cell<Option<Option<Control>>> = Cell::new(None);
    let (weak, monitor, weak_view) = (Rc::downgrade(koema_comp), monitor.clone(), view.downgrade());
    follow(koema_comp, move || {
        let (Some(koema_comp), Some(view)) = (weak.upgrade(), weak_view.upgrade()) else {
            return;
        };
        let here = here(&koema_comp, &monitor);
        let active = here.active.and_then(|active| {
            let received = koema_comp.received.borrow();
            received.tiling.window(&active.handle)
        });
        let now = tiling::control(here.tiling.as_ref(), active);
        if shown.get() != Some(now) {
            zones::show_tiling_control(&view, now.as_ref());
            shown.set(Some(now));
        }
    });
    view
}
