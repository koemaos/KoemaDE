//! What the Painéis that the Ilha's network, Bluetooth, media and notifications Widgets open
//! have in common with the Painel do volume: the width, the thin rule between parts, a line that
//! says a part has nothing to show, and the footer that leads to a page of the Painel de
//! Configurações.

use gettextrs::gettext;
use gtk4::{self as gtk, gio, pango, prelude::*};

use super::panel::Panels;

/// How wide the Painel is, with its padding: as the Painel do volume.
pub const WIDTH: i32 = 360;
/// The most letters of a line of text before it is cut with an ellipsis, so that a long name
/// never widens the Painel.
pub const NAME_WIDTH: i32 = 34;

/// The content of a Painel the Tema names `class`: a column of the Painel's width.
pub fn root(class: &str) -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class(class);
    root.set_size_request(WIDTH, -1);
    root
}

/// The thin line between two parts.
pub fn rule() -> gtk::Separator {
    let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
    rule.add_css_class("panel-rule");
    rule
}

/// A line of text that is cut with an ellipsis instead of widening the Painel.
pub fn line(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(NAME_WIDTH)
        .build()
}

/// The button that opens `page` of the Painel de Configurações, with `icon_name` in a column of 32 px
/// and `text` where the rest of the Painel's text starts; the Painel goes, as what there is to
/// change is changed there. `who` begins the line printed if the Painel de Configurações cannot
/// be started.
pub fn footer(panels: &Panels, icon_name: &str, text: &str, page: &'static str, who: String) -> gtk::Button {
    let icon = gtk::Image::from_icon_name(icon_name);
    icon.set_size_request(32, -1);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.append(&icon);
    content.append(&line(text));
    let button = gtk::Button::builder().child(&content).build();
    button.update_property(&[gtk::accessible::Property::Label(text)]);
    button.add_css_class("flat");
    button.add_css_class("panel-footer");
    let panels = panels.clone();
    button.connect_clicked(move |_| {
        let command = format!("koema-painel --pagina {page}");
        let launched = koema_shell::accounts::parental::launch_command(&command);
        if let Err(error) = launched {
            eprintln!("{who} {error}");
        }
        panels.close();
    });
    button
}

/// The footer of the Wi-Fi's Painel.
pub fn network_footer(panels: &Panels) -> gtk::Button {
    footer(
        panels,
        "preferences-system-symbolic",
        &gettext("Configurações de rede"),
        koema_shell::usage::network::PAGE,
        gettext("Koema Shell: rede:"),
    )
}

/// The footer of the Bluetooth's Painel.
pub fn bluetooth_footer(panels: &Panels) -> gtk::Button {
    footer(
        panels,
        "preferences-system-symbolic",
        &gettext("Configurações de Bluetooth"),
        koema_shell::bluetooth::PAGE,
        gettext("Koema Shell: Bluetooth:"),
    )
}
