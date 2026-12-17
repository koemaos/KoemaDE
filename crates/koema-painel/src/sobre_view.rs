//! The Sobre page: what [`koema_painel::sobre::facts`] reads, a line each (the fact's name over its
//! value) in two sections, what the KoemaOS is and what this computer is, and "Copiar tudo", which
//! puts it all as plain text on the clipboard of the Painel's own display.

use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};
use koema_painel::sobre;

use crate::layout;

/// Where each fact of [`sobre::facts`] goes: whether it is of the computer and not of the KoemaOS,
/// and its icon, in the order the model lists them.
const PLACES: [(bool, &str); 10] = [
    (false, "help-about-symbolic"),
    (false, "package-x-generic-symbolic"),
    (true, "network-workgroup-symbolic"),
    (true, "emblem-system-symbolic"),
    (true, "media-flash-symbolic"),
    (true, "video-display-symbolic"),
    (true, "drive-harddisk-symbolic"),
    (false, "utilities-terminal-symbolic"),
    (false, "focus-windows-symbolic"),
    (false, "view-app-grid-symbolic"),
];

/// Puts the sections on `column`.
pub fn attach(column: &gtk::Box) {
    let root = sobre::root();
    let facts = sobre::facts(&root, sobre::disk_of(&root));
    debug_assert_eq!(facts.len(), PLACES.len());
    for (of_the_computer, title) in [(false, gettext("O KoemaOS")), (true, gettext("Este computador"))] {
        let (section, group) = layout::section(&title);
        for ((name, value), (_, icon)) in
            (facts.iter().zip(PLACES)).filter(|(_, (own, _))| *own == of_the_computer)
        {
            group.append(&layout::line(Some(icon), name, value).root);
        }
        column.append(&section);
    }

    let (section, group) = layout::section(&gettext("Pedir ajuda"));
    let line = layout::line(
        Some("edit-copy-symbolic"),
        &gettext("Copiar tudo"),
        &gettext("Copia o que está acima, em texto, para colar num pedido de ajuda."),
    );
    // a label as the child, so that the accessible name is the one given, not the label
    let copy = gtk::Button::builder()
        .child(&gtk::Label::new(Some(&gettext("Copiar"))))
        .build();
    copy.set_valign(gtk::Align::Center);
    copy.update_property(&[gtk::accessible::Property::Label(&gettext("Copiar tudo"))]);
    let text = sobre::as_text(&facts);
    copy.connect_clicked(move |button| button.display().clipboard().set_text(&text));
    line.end.append(&copy);
    group.append(&line.root);
    column.append(&section);
}
