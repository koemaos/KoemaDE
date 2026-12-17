//! The Bluetooth on screen: BlueZ as [`koema_shell::bluetooth::dbus`] follows it, shown on the
//! Ilha's Widget and on the row of the Ajustes rápidos as [`koema_shell::bluetooth`] says; the
//! switch and a click on a device ask the source.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::{
    bluetooth::{Shown, dbus::Source},
    zones,
};

use super::{
    panel::Panels,
    quick_row::{self, Head, Item, Row},
    widget_panel,
};

/// What shows the Bluetooth on a row of the Ajustes rápidos; `false` once the row is gone.
type Rows = Rc<RefCell<Vec<Box<dyn Fn(&Shown) -> bool>>>>;

#[derive(Clone)]
pub struct Bluetooths {
    source: Source,
    views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>>,
    rows: Rows,
}

impl Bluetooths {
    /// Follows BlueZ on `system_bus`; without one, the service is absent.
    pub fn start(system_bus: Option<&gio::DBusConnection>) -> Self {
        let views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>> = Rc::default();
        let rows = Rows::default();
        let (on_views, on_rows) = (views.clone(), rows.clone());
        let source = Source::start(
            system_bus,
            koema_shell::bluetooth::rfkill_device(),
            move |source| {
                let shown = source.shown();
                on_views.borrow_mut().retain(|view| {
                    (view.upgrade())
                        .inspect(|view| zones::show_bluetooth(view, &shown))
                        .is_some()
                });
                on_rows.borrow_mut().retain(|show| show(&shown));
            },
        );
        Self { source, views, rows }
    }

    /// A new view for the Ilha, showing the Bluetooth now and at each change until it goes.
    pub fn view(&self) -> gtk::Button {
        let view = zones::island_bluetooth(&self.source.shown());
        self.views.borrow_mut().push(view.downgrade());
        view
    }

    /// The Painel do Widget de Bluetooth: the Bluetooth's row of the Ajustes rápidos, whole, and
    /// the way to the Bluetooth's page of the Painel de Configurações, which has what the row has
    /// not.
    pub fn panel(&self, panels: &Panels) -> gtk::Widget {
        let root = widget_panel::root("bluetooth-panel");
        root.append(&self.make_row(true));
        root.append(&widget_panel::rule());
        root.append(&widget_panel::bluetooth_footer(panels));
        root.upcast()
    }

    /// The Bluetooth's row of the Ajustes rápidos: the switch, the state in a line and, while
    /// on, the paired devices, each a button that connects or disconnects it. Without BlueZ or
    /// an adapter the row is dimmed and says why.
    pub fn row(&self) -> gtk::Box {
        self.make_row(false)
    }

    /// [`Self::row`], with the state in a line under the title, wrapped, when `stacked`.
    fn make_row(&self, stacked: bool) -> gtk::Box {
        let source = self.source.clone();
        let (row, parts) = Row::new("quick-settings-bluetooth", &gettext("Bluetooth"), move |on| {
            source.switch(on)
        });
        if stacked {
            parts.stack_status();
        }
        // the devices on the row, by BlueZ's path, each with its button
        let listed: RefCell<Vec<(String, gtk::Button)>> = RefCell::default();
        let source = self.source.clone();
        let show = move |shown: &Shown| {
            let alive = parts.show(&Head {
                icons: &shown.icons,
                status: &shown.status,
                available: shown.available,
                on: shown.on,
                switchable: shown.switchable,
                why: "",
                error: shown.error.as_deref(),
            });
            if !alive {
                return false;
            }
            let mut listed = listed.borrow_mut();
            let same = listed.len() == shown.devices.len()
                && listed
                    .iter()
                    .zip(&shown.devices)
                    .all(|(old, new)| old.0 == new.path);
            // made anew only when the list changes: the keyboard stays on a button otherwise
            if !same {
                while let Some(child) = parts.items.first_child() {
                    parts.items.remove(&child);
                }
                *listed = (shown.devices.iter())
                    .map(|device| {
                        let button = quick_row::item();
                        let (source, path) = (source.clone(), device.path.clone());
                        button.connect_clicked(move |_| source.click(&path));
                        parts.items.append(&button);
                        (device.path.clone(), button)
                    })
                    .collect();
            }
            for ((_, button), device) in listed.iter().zip(&shown.devices) {
                // BlueZ names the coloured icon; its symbolic one first, and the Bluetooth's
                // for none
                let symbolic = format!("{}-symbolic", device.icon);
                let icons: Vec<&str> = [symbolic.as_str(), device.icon.as_str()]
                    .into_iter()
                    .filter(|_| !device.icon.is_empty())
                    .chain(["bluetooth-symbolic", "network-bluetooth-symbolic"])
                    .collect();
                quick_row::show_item(
                    button,
                    &Item {
                        icons: &icons,
                        name: &device.name,
                        state: &device.state,
                        marked: device.connected,
                        locked: false,
                        clickable: !device.trying,
                        why: "",
                    },
                );
            }
            parts.fit();
            true
        };
        let shown = self.source.shown();
        show(&shown);
        // the rows of the Painéis closed since go now, not at the service's next change
        let mut rows = self.rows.borrow_mut();
        rows.retain(|show| show(&shown));
        rows.push(Box::new(show));
        drop(rows);
        row
    }
}
