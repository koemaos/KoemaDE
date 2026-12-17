//! What the screen says when Caps Lock turns on or off, as Koema Comp tells it from the keymap's
//! modifier state: the keyboard icon and "Caps Lock ligado" or "Caps Lock desligado" in the
//! [`Card`], coming out under the Ilha (at the bottom of a monitor with no Ilha, where the others
//! are). No Notificação: the Histórico never hears of it, nor does "Não perturbe" hold it back.
//! It is not said while the session is locked (the lock screen says it itself) nor with a window
//! in tela cheia in front (a game may use the key as a plain one), and a change then is not said
//! later. A change while the card is there is said in the same card.
use crate::{
    avisos,
    bar::{card::Card, media_keys},
    island_bars,
    koema_comp::KoemaComp,
};
use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};
use std::{cell::Cell, rc::Rc};

/// The Tema's name for the card.
const CLASS: &str = "caps-lock-indicator";

/// What a change says, if it is to be said: `None` for the first state told (the one of when the
/// Shell started), for no change, and while `silenced`. `known` follows every state told.
fn said(known: &Cell<Option<bool>>, now: Option<bool>, silenced: bool) -> Option<bool> {
    let before = known.replace(now.or(known.get()));
    match (before, now) {
        (Some(before), Some(now)) if before != now && !silenced => Some(now),
        _ => None,
    }
}

/// Says every change of Caps Lock from now on.
pub fn follow(koema_comp: &Rc<KoemaComp>) {
    let card = Card::new(CLASS, gettext("Indicador do Caps Lock"), || {
        let icon = gtk::Image::from_icon_name("input-keyboard-symbolic");
        icon.set_pixel_size(32);
        icon.add_css_class("key-indicator-icon");
        icon.upcast()
    });
    let known: Cell<Option<bool>> = Cell::new(None);
    let weak = Rc::downgrade(koema_comp);
    // not gated on the dispatch's flag: a catch-up may have taken the event in already
    koema_comp.on_dispatch(move |_| {
        let Some(koema_comp) = weak.upgrade() else {
            return;
        };
        let (now, silenced) = {
            let received = koema_comp.received.borrow();
            (
                received.caps_lock,
                received.session_locked || received.fullscreen_in_front(),
            )
        };
        let Some(on) = said(&known, now, silenced) else {
            return;
        };
        let monitor = media_keys::monitor_of(&koema_comp);
        let origin = monitor
            .as_ref()
            .filter(|monitor| island_bars::has_bars_on(monitor))
            .and_then(avisos::origin_on);
        let text = if on {
            gettext("Caps Lock ligado")
        } else {
            gettext("Caps Lock desligado")
        };
        card.show(
            monitor,
            origin.map(|origin| (&*koema_comp, origin)),
            &text,
            |_| {},
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_made_while_silenced_is_never_said_later() {
        let known = Cell::new(None);
        assert_eq!(
            said(&known, Some(false), false),
            None,
            "the first state is not a change"
        );
        assert_eq!(said(&known, Some(true), true), None, "silenced");
        assert_eq!(
            said(&known, Some(true), false),
            None,
            "already known, not said after"
        );
        assert_eq!(said(&known, Some(false), false), Some(false));
        assert_eq!(said(&known, None, false), None, "nothing told");
    }
}
