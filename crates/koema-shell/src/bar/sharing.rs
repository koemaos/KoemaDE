//! The sign in the Barra de Tarefas while the screen is captured: koemaWM tells when
//! the screen-sharing portal is being given pictures, and a few seconds after the last one.

use std::rc::Rc;

use gtk4::{self as gtk, prelude::*};
use koema_shell::zones;

use crate::koemawm::Koemawm;

/// A new sign, shown now and at each change koemaWM tells, until it goes.
pub fn view(koemawm: &Rc<Koemawm>) -> gtk::Image {
    let sign = zones::taskbar_sharing(koemawm.received.borrow().sharing);
    let (weak_sign, weak) = (sign.downgrade(), Rc::downgrade(koemawm));
    koemawm.on_dispatch(move |_| {
        if let (Some(sign), Some(koemawm)) = (weak_sign.upgrade(), weak.upgrade()) {
            sign.set_visible(koemawm.received.borrow().sharing);
        }
    });
    sign
}
