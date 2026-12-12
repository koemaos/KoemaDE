//! The Sobre page's card: what [`koema_painel::sobre::facts`] reads, a line for each, and
//! "Copiar tudo", which puts it all as plain text on the clipboard of the Painel's own display.

use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};
use koema_painel::sobre;

use crate::network_view::{card, head, status_label};

/// Puts the card on `column`.
pub fn attach(column: &gtk::Box) {
    let root = sobre::root();
    let facts = sobre::facts(&root, sobre::disk_of(&root));
    let status = status_label();
    status.set_label(&gettext(
        "O que este computador tem, para colar num pedido de ajuda",
    ));
    let card = card();
    card.append(&head(
        "help-about-symbolic",
        &gettext("Este computador"),
        &status,
        None,
    ));
    let grid = gtk::Grid::builder().column_spacing(24).row_spacing(6).build();
    for (row, (name, value)) in facts.iter().enumerate() {
        let name = gtk::Label::builder().label(name).xalign(0.0).yalign(0.0).build();
        name.add_css_class("card-description");
        let value = gtk::Label::builder()
            .label(value)
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .build();
        grid.attach(&name, 0, row as i32, 1, 1);
        grid.attach(&value, 1, row as i32, 1, 1);
    }
    card.append(&grid);
    let copy = gtk::Button::with_label(&gettext("Copiar tudo"));
    copy.set_halign(gtk::Align::Start);
    let text = sobre::as_text(&facts);
    copy.connect_clicked(move |button| button.display().clipboard().set_text(&text));
    card.append(&copy);
    column.append(&card);
}
