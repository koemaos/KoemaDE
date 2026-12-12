//! The Ajustes rápidos: the one Painel with what is changed often, opened from the bar's button.
//! Each row is its source's; this is only their order.

use gtk4::{self as gtk, prelude::*};

use super::{
    bluetooth::Bluetooths, brightness::Brightnesses, network::Networks, power_menu::PowerMenus,
    volume::Volumes,
};

/// As wide as the calendar Painel.
const WIDTH: i32 = 336;

/// The Painel's content, made anew each time it opens.
pub fn content(
    volumes: &Volumes,
    brightnesses: &Brightnesses,
    networks: &Networks,
    bluetooths: &Bluetooths,
    powers: &PowerMenus,
) -> gtk::Widget {
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 8);
    rows.set_size_request(WIDTH, -1);
    rows.append(&volumes.row());
    for row in brightnesses.rows() {
        rows.append(&row);
    }
    rows.append(&networks.row());
    rows.append(&bluetooths.row());
    rows.append(&powers.row());
    rows.upcast()
}
