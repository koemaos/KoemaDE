//! The network on screen: NetworkManager as [`koema_shell::network::dbus`] follows it, shown on
//! the Ilha's Widget and on the Wi-Fi's row of the Ajustes rápidos as [`koema_shell::network`]
//! says; the switch and a click on a network ask the source. A new network with a password is
//! asked its password in the row, and the source is given it.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::{
    network::{self, NetworkShown, Shown, dbus::Source},
    zones,
};

use super::{
    panel::Panels,
    quick_row::{self, Head, Item, Row},
    widget_panel,
};

/// What shows the network on a row of the Ajustes rápidos; `false` once the row is gone.
type Rows = Rc<RefCell<Vec<Box<dyn Fn(&Shown) -> bool>>>>;
/// A network on the row: its name's bytes and whether it has a password, and its button.
type Listed = Vec<((Vec<u8>, bool), gtk::Button)>;

/// Where a new network's password is asked: in the row, below the list, which is made anew as
/// the networks come and go. The password is only ever the entry's text: it goes from there to
/// the source, into no tooltip, description or message, and the entry is emptied when the
/// field closes and when it leaves the screen.
struct Field {
    root: gtk::Box,
    title: gtk::Label,
    entry: gtk::Entry,
    reveal: gtk::ToggleButton,
    connect: gtk::Button,
    cancel: gtk::Button,
    /// The network asked about: its name's bytes, and whether its password may be of any
    /// length.
    asked: RefCell<Option<(Vec<u8>, bool)>>,
}

impl Field {
    fn new() -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.add_css_class("quick-settings-password");
        root.set_visible(false);
        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let entry = gtk::Entry::builder()
            .visibility(false)
            .input_purpose(gtk::InputPurpose::Password)
            .hexpand(true)
            .build();
        let reveal = gtk::ToggleButton::builder()
            .icon_name("view-reveal-symbolic")
            .tooltip_text(gettext("Mostrar a senha"))
            .build();
        reveal.update_property(&[gtk::accessible::Property::Label(&gettext("Mostrar a senha"))]);
        let typed = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        typed.append(&entry);
        typed.append(&reveal);
        let connect = gtk::Button::with_label(&gettext("Conectar"));
        connect.add_css_class("suggested-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&connect);
        root.append(&title);
        root.append(&typed);
        root.append(&buttons);

        let field = Rc::new(Self {
            root,
            title,
            entry,
            reveal,
            connect,
            cancel,
            asked: RefCell::default(),
        });
        // the field's own widgets hold it weakly: it goes with the row
        let weak = Rc::downgrade(&field);
        field.reveal.connect_toggled(move |reveal| {
            if let Some(field) = weak.upgrade() {
                field.entry.set_visibility(reveal.is_active());
            }
        });
        // Conectar only for what can be a password
        let weak = Rc::downgrade(&field);
        field.entry.connect_changed(move |entry| {
            if let Some(field) = weak.upgrade() {
                field.allow(&entry.text());
            }
        });
        // off the screen, with the Painel or otherwise: nothing typed stays
        let weak = Rc::downgrade(&field);
        field.root.connect_unmap(move |_| {
            if let Some(field) = weak.upgrade() {
                field.close();
            }
        });
        field
    }

    /// Conectar only for what can be a password; dimmed, it says the rule.
    fn allow(&self, typed: &str) {
        let any_length = (self.asked.borrow().as_ref()).is_some_and(|asked| asked.1);
        let allowed = network::acceptable(typed, any_length);
        let rule = match (allowed, any_length) {
            (true, _) => String::new(),
            (false, true) => gettext("Digite a senha da rede"),
            (false, false) => gettext("A senha tem de 8 a 63 caracteres"),
        };
        self.connect.set_sensitive(allowed);
        self.connect.set_tooltip_text((!allowed).then_some(rule.as_str()));
        (self.connect).update_property(&[gtk::accessible::Property::Description(&rule)]);
    }

    /// Asks the password of `network`, with the keyboard on the entry.
    fn open(&self, network: &NetworkShown) {
        self.close();
        *self.asked.borrow_mut() = Some((network.ssid.clone(), network.sae_only));
        // TRANSLATORS: above the field that asks a Wi-Fi network's password, {network} its name
        let title = gettext("Senha de {network}").replace("{network}", &network.name);
        self.title.set_label(&title);
        (self.entry).update_property(&[gtk::accessible::Property::Label(&title)]);
        // TRANSLATORS: what a Wi-Fi password must be, shown in the empty field
        let hint = gettext("De 8 a 63 caracteres");
        (self.entry).set_placeholder_text((!network.sae_only).then_some(hint.as_str()));
        self.allow("");
        self.root.set_visible(true);
        self.entry.grab_focus();
        super::panel::fit(&self.root);
    }

    /// Closes the field and empties it; the network it asked about, if it was open.
    fn close(&self) -> Option<Vec<u8>> {
        self.entry.set_text("");
        self.reveal.set_active(false);
        let (ssid, _) = self.asked.take()?;
        self.root.set_visible(false);
        super::panel::fit(&self.root);
        Some(ssid)
    }
}

#[derive(Clone)]
pub struct Networks {
    source: Source,
    views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>>,
    rows: Rows,
}

impl Networks {
    /// Follows NetworkManager on `system_bus`; without one, the service is absent.
    pub fn start(system_bus: Option<&gio::DBusConnection>) -> Self {
        let views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>> = Rc::default();
        let rows = Rows::default();
        let (on_views, on_rows) = (views.clone(), rows.clone());
        let source = Source::start(system_bus, move |source| {
            let shown = source.shown();
            on_views.borrow_mut().retain(|view| {
                (view.upgrade())
                    .inspect(|view| zones::show_network(view, &shown))
                    .is_some()
            });
            on_rows.borrow_mut().retain(|show| show(&shown));
        });
        Self { source, views, rows }
    }

    /// What carries the traffic, as NetworkManager says; `None` without it.
    pub fn primary(&self) -> Option<network::Primary> {
        match self.source.service() {
            network::Service::Present { primary, .. } => Some(primary),
            network::Service::Absent => None,
        }
    }

    /// A new view for the Ilha, showing the network now and at each change until it goes.
    pub fn view(&self) -> gtk::Button {
        let view = zones::island_network(&self.source.shown());
        self.views.borrow_mut().push(view.downgrade());
        view
    }

    /// The Painel do Widget de rede: the Wi-Fi's row of the Ajustes rápidos, whole, and the way
    /// to the network's page of the Painel de Configurações, which has what the row has not.
    pub fn panel(&self, panels: &Panels) -> gtk::Widget {
        let root = widget_panel::root("network-panel");
        root.append(&self.make_row(true));
        root.append(&widget_panel::rule());
        root.append(&widget_panel::network_footer(panels));
        root.upcast()
    }

    /// The Wi-Fi's row of the Ajustes rápidos: the switch, the state in a line and, while on,
    /// the networks in range, each a button that connects to it or leaves it. Made when the
    /// Painel opens, which asks for one search of networks; the list then follows what
    /// NetworkManager finds.
    pub fn row(&self) -> gtk::Box {
        self.make_row(false)
    }

    /// [`Self::row`], with the state in a line under the title, wrapped, when `stacked`.
    fn make_row(&self, stacked: bool) -> gtk::Box {
        let source = self.source.clone();
        let (row, parts) = Row::new("quick-settings-network", &gettext("Wi-Fi"), move |on| {
            source.switch(on)
        });
        if stacked {
            parts.stack_status();
        }
        let listed: Rc<RefCell<Listed>> = Rc::default();
        let field = Field::new();
        // below the list, above the error
        let list = row.first_child().and_then(|head| head.next_sibling());
        row.insert_child_after(&field.root, list.as_ref());

        // Conectar, and Enter: the password goes to the source, and the field goes
        let join = {
            let (source, weak) = (self.source.clone(), Rc::downgrade(&field));
            move || {
                let Some(field) = weak.upgrade() else { return };
                let Some((ssid, any_length)) = field.asked.borrow().clone() else {
                    return;
                };
                let password = field.entry.text();
                if network::acceptable(&password, any_length) {
                    field.close();
                    source.join(&ssid, &password);
                }
            }
        };
        field.entry.connect_activate({
            let join = join.clone();
            move |_| join()
        });
        field.connect.connect_clicked(move |_| join());
        // Cancelar, and Esc: the field goes, the Painel stays, the keyboard back on the network
        let give_up = {
            let (weak, listed) = (Rc::downgrade(&field), listed.clone());
            move || {
                let Some(ssid) = weak.upgrade().and_then(|field| field.close()) else {
                    return;
                };
                let listed = listed.borrow();
                if let Some((_, button)) = listed.iter().find(|(key, _)| key.0 == ssid && key.1) {
                    button.grab_focus();
                }
            }
        };
        field.cancel.connect_clicked({
            let give_up = give_up.clone();
            move |_| give_up()
        });
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gtk::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            give_up();
            glib::Propagation::Stop
        });
        field.root.add_controller(keys);

        let source = self.source.clone();
        let show = move |shown: &Shown| {
            let alive = parts.show(&Head {
                icons: &shown.icons,
                status: &shown.status,
                available: shown.available,
                on: shown.on,
                switchable: shown.switchable,
                why: &shown.why,
                error: shown.error.as_deref(),
            });
            if !alive {
                return false;
            }
            // the field closes when its network leaves, stops being new, or cannot be joined
            let asked = field.asked.borrow().clone();
            if let Some((ssid, _)) = asked {
                let still =
                    (shown.networks.iter()).any(|network| network.ssid == ssid && network.asks_password);
                if !still {
                    field.close();
                }
            }
            let mut listed = listed.borrow_mut();
            let same = listed.len() == shown.networks.len()
                && (listed.iter().zip(&shown.networks))
                    .all(|((key, _), network)| key.0 == network.ssid && key.1 == network.secured);
            // made anew only when the list or its order changes; a button keeps its network
            if !same {
                while let Some(child) = parts.items.first_child() {
                    parts.items.remove(&child);
                }
                *listed = (shown.networks.iter())
                    .map(|network| {
                        let button = quick_row::item();
                        let key = (network.ssid.clone(), network.secured);
                        let (source, clicked) = (source.clone(), key.clone());
                        let field = Rc::downgrade(&field);
                        button.connect_clicked(move |_| {
                            let Some(field) = field.upgrade() else { return };
                            // a new network with a password: asked here first
                            let asks = (source.shown().networks.into_iter()).find(|network| {
                                network.ssid == clicked.0
                                    && network.secured == clicked.1
                                    && network.asks_password
                            });
                            match asks {
                                Some(network) => field.open(&network),
                                None => {
                                    field.close();
                                    source.click(&clicked.0, clicked.1);
                                }
                            }
                        });
                        parts.items.append(&button);
                        (key, button)
                    })
                    .collect();
            }
            for ((_, button), network) in listed.iter().zip(&shown.networks) {
                quick_row::show_item(
                    button,
                    &Item {
                        icons: &[network.icon],
                        name: &network.name,
                        state: &network.state,
                        marked: network.in_use,
                        locked: network.secured,
                        clickable: network.clickable,
                        why: &network.why,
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
        self.source.scan();
        row
    }
}
