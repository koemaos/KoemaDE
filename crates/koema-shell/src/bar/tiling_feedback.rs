//! What the screen says when the Tiling of the Área de Trabalho the user is on turns on or off,
//! or changes its layout, by whatever way (the shortcut, the switch of the Painel de
//! Configurações, the Widget of the Ilha): the layout's icon and a few words, "Tiling ligado:
//! Colunas", in a small card at the bottom of the monitor, for a little over a second. It is
//! what shows the change with one window alone, where the windows have nowhere else to go. Like
//! the indicator of the volume keys it is a layer surface of its own that takes no input, and it
//! is no Notificação: the Histórico never hears of it.
use crate::{
    bar::{card::Card, media_keys},
    koema_comp::{Area, KoemaComp},
};
use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};
use koema_config::koema_comp::read_tiling_layouts;
use koema_shell::{
    layout_picker::{self, Thumb},
    tiling::AreaTiling,
    tiling_words,
};
use std::{cell::RefCell, rc::Rc};
/// The Tema's name for the card; it is a `.key-indicator` too, which is what a Tema written before
/// it existed styles.
const CLASS: &str = "tiling-indicator";
/// Says every change of the Tiling of an Área de Trabalho that is on the monitor of the user,
/// from now on.
pub fn follow(koema_comp: &Rc<KoemaComp>) {
    let card = Card::new(CLASS, gettext("Indicador do Tiling"), || {
        let icon = Thumb::new(layout_picker::Look::IconLarge);
        icon.add_css_class("tiling-indicator-icon");
        icon.set_valign(gtk::Align::Center);
        icon.upcast()
    });
    // what each Área's Tiling was when it was last looked at
    let known: RefCell<Vec<(Area, AreaTiling)>> = RefCell::default();
    let weak = Rc::downgrade(koema_comp);
    koema_comp.on_dispatch(move |changed| {
        let Some(koema_comp) = weak.upgrade() else {
            return;
        };
        if !changed {
            return;
        }
        let now: Vec<(Area, AreaTiling)> = {
            let received = koema_comp.received.borrow();
            received
                .tiling
                .areas()
                .map(|(area, tiling)| (area.clone(), tiling.clone()))
                .collect()
        };
        let mut known = known.borrow_mut();
        let mut to_say = None;
        for (area, after) in &now {
            let before = known
                .iter()
                .find(|(known, _)| known == area)
                .map(|(_, before)| before);
            if let Some(said) = tiling_words::feedback(before, after) {
                to_say = Some((area.clone(), said));
            }
        }
        // those gone are forgotten, so that one made again is not taken for a change
        *known = now;
        drop(known);
        let Some((area, said)) = to_say else {
            return;
        };
        let monitor = media_keys::monitor_of(&koema_comp);
        let on_it = monitor.as_ref().is_none_or(|monitor| {
            koema_comp
                .areas_on(monitor)
                .iter()
                .any(|(on_it, shown)| *shown && *on_it == area)
        });
        if on_it {
            let custom = read_tiling_layouts(&koema_config::dir()).0;
            card.show(monitor, None, &said.text, |icon| {
                if let Some(icon) = icon.downcast_ref::<Thumb>() {
                    layout_picker::show_icon(icon, said.layout.as_deref(), &custom);
                }
            });
        }
    });
}
