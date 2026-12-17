//! The sign in the Barra de Tarefas while the screen is captured: Koema Comp tells when
//! the screen-sharing portal is being given pictures, and a few seconds after the last one.
//! Where the Ilha has a privacy Widget on screen on the same monitor, the Widget says it and the
//! sign is not shown twice; anywhere else, and whenever it is in doubt, the sign is shown.

use std::rc::Rc;

use gtk4::{self as gtk, gdk, prelude::*};
use koema_shell::zones;

use super::privacy::Privacies;
use crate::koema_comp::KoemaComp;

/// A new sign, shown now and at each change Koema Comp tells, or a privacy Widget on this monitor
/// takes it over or gives it back, until it goes.
pub fn view(koema_comp: &Rc<KoemaComp>, monitor: &gdk::Monitor, privacies: &Privacies) -> gtk::Image {
    let sign = zones::taskbar_sharing(false);
    let (weak_sign, weak, on, privacies_here) = (
        sign.downgrade(),
        Rc::downgrade(koema_comp),
        monitor.clone(),
        privacies.downgrade(),
    );
    let update = Rc::new(move || {
        if let (Some(sign), Some(koema_comp)) = (weak_sign.upgrade(), weak.upgrade()) {
            let captured = koema_comp.received.borrow().sharing;
            let covered = privacies_here
                .upgrade()
                .is_some_and(|privacies| privacies.covers(&on));
            sign.set_visible(captured && !covered);
        }
    });
    update();
    let on_dispatch = update.clone();
    koema_comp.on_dispatch(move |_| on_dispatch());
    privacies.on_cover_change(&sign, move || update());
    sign
}
