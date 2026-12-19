//! The sign of the recording of the screen on each Barra de Tarefas, from `recording_started` to
//! `recording_stopped`: a red dot and the time, counted here from the seconds Koema Comp said the
//! recording had lasted. A press stops it, once; until Koema Comp says it ended, the sign says that
//! the file is being finished.

use std::{rc::Rc, time::Duration};

use gtk4::{self as gtk, glib, prelude::*};
use koema_shell::zones;

use crate::koema_comp::KoemaComp;

/// A new sign, kept up to date from Koema Comp's events and a clock of one second, until it goes.
pub fn view(koema_comp: &Rc<KoemaComp>) -> gtk::Button {
    let sign = zones::taskbar_recording();
    let weak = Rc::downgrade(koema_comp);
    sign.connect_clicked({
        let weak = weak.clone();
        move |_| {
            if let Some(koema_comp) = weak.upgrade() {
                koema_comp.stop_recording();
            }
        }
    });
    let update = {
        let (weak_sign, weak) = (sign.downgrade(), weak.clone());
        Rc::new(move || {
            if let (Some(sign), Some(koema_comp)) = (weak_sign.upgrade(), weak.upgrade()) {
                let state = koema_comp
                    .received
                    .borrow()
                    .recording
                    .map(|recording| (recording.seconds(), recording.stopping));
                zones::set_taskbar_recording(&sign, state);
            }
        })
    };
    update();
    let on_dispatch = update.clone();
    koema_comp.on_dispatch(move |_| on_dispatch());
    let weak_sign = sign.downgrade();
    glib::timeout_add_local(Duration::from_millis(500), move || {
        if weak_sign.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        update();
        glib::ControlFlow::Continue
    });
    sign
}
