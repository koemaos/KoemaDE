//! The Rede page's view over NetworkManager, as [`koema_shell::network::dbus`] follows it and
//! [`koema_shell::network`] says what to show: the Wi-Fi (its switch, the networks in range with
//! their signal, a click that connects or leaves, the password of a new network, a hidden network,
//! the saved networks to forget, a company's network with its login, the details of the connection in use) and the cable.
//! Each control is in one of three states: the service is absent (dimmed, saying so), the action
//! is free, or it would ask an administrator's password (dimmed, saying so, until the Koema's own
//! password prompt exists).
//!
//! Everything from outside (a network's name, an error) is shown as plain text, cut. The
//! password of a new network, or of a hidden one, is the entry's text and nothing else: it goes from
//! there to the source, into no tooltip, description, message or log, and the entry is emptied
//! when the field closes and when it leaves the screen.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, pango, prelude::*};
use koema_shell::network::{
    self, NetworkShown, SavedShown, Security, Shown,
    dbus::Source,
    enterprise::{Eap, Field, Form, Provisioning},
};

/// A network in the list: its name's bytes and whether it has a password, and its button.
type Listed = Vec<((Vec<u8>, bool), gtk::Button)>;

struct View {
    source: Source,
    wifi: gtk::Box,
    status: gtk::Label,
    switch: gtk::Switch,
    /// Set while the switch is given what NetworkManager says, which its handler must not send.
    updating: Cell<bool>,
    why: gtk::Label,
    error: gtk::Label,
    nothing: gtk::Label,
    list: gtk::Box,
    listed: RefCell<Listed>,
    password: Password,
    hidden_open: gtk::Button,
    hidden: Hidden,
    company: Company,
    details: DetailsView,
    saved_title: gtk::Label,
    saved_list: gtk::Box,
    /// The saved connections listed, by path, with the button that forgets each.
    saved_rows: RefCell<Vec<(String, gtk::Button)>>,
    forget: Forget,
    cable: gtk::Box,
    cable_status: gtk::Label,
    cable_details: DetailsView,
}

/// Where the hidden network's name and password are asked: below the list.
struct Hidden {
    root: gtk::Box,
    name: gtk::Entry,
    security: gtk::DropDown,
    /// The password's line, there unless the network has none.
    password_line: gtk::Box,
    password: gtk::Entry,
    reveal: gtk::ToggleButton,
    connect: gtk::Button,
    cancel: gtk::Button,
}

/// The question before a saved network is forgotten.
struct Forget {
    root: gtk::Box,
    title: gtk::Label,
    confirm: gtk::Button,
    cancel: gtk::Button,
    /// The connection asked about, by path.
    asked: RefCell<Option<String>>,
}

/// What the service says of a connection that is up, read only: one line each, cut with an
/// ellipsis, the whole in its tooltip.
struct DetailsView {
    root: gtk::Box,
    shown: RefCell<Option<network::Details>>,
}

/// Where a new network's password is asked: below the list.
struct Password {
    root: gtk::Box,
    title: gtk::Label,
    entry: gtk::Entry,
    reveal: gtk::ToggleButton,
    connect: gtk::Button,
    cancel: gtk::Button,
    /// The network asked about: its name's bytes, and whether its password may be of any length.
    asked: RefCell<Option<(Vec<u8>, bool)>>,
}

/// Puts the page on `column`, following NetworkManager on `system_bus`; without one, the service
/// is absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let view = Rc::new_cyclic(|weak: &Weak<View>| {
        let weak = weak.clone();
        View {
            source: Source::start(system_bus, move |source| {
                if let Some(view) = weak.upgrade() {
                    view.show(&source.shown());
                }
            }),
            wifi: card(),
            status: status_label(),
            switch: gtk::Switch::builder().valign(gtk::Align::Center).build(),
            updating: Cell::new(false),
            why: wrapped(),
            error: wrapped(),
            nothing: gtk::Label::builder()
                .label(gettext("Nenhuma rede ao alcance"))
                .xalign(0.0)
                .visible(false)
                .build(),
            list: gtk::Box::new(gtk::Orientation::Vertical, 2),
            listed: RefCell::default(),
            password: Password::new(),
            hidden_open: gtk::Button::with_label(&gettext("Entrar em uma rede oculta…")),
            hidden: Hidden::new(),
            company: Company::new(),
            details: DetailsView::new(),
            saved_title: gtk::Label::builder()
                .label(gettext("Redes salvas"))
                .xalign(0.0)
                .visible(false)
                .build(),
            saved_list: gtk::Box::new(gtk::Orientation::Vertical, 2),
            saved_rows: RefCell::default(),
            forget: Forget::new(),
            cable: card(),
            cable_status: status_label(),
            cable_details: DetailsView::new(),
        }
    });
    view.build(column);
    view.show(&view.source.shown());
    // one search of networks each time the page is shown, as the Ajustes rápidos ask one when
    // they open
    column.connect_map(glib::clone!(
        #[weak]
        view,
        move |_| view.source.scan()
    ));
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

pub(crate) fn card() -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
    card.add_css_class("card");
    card
}

/// A line of one row that the page's width never grows: cut with an ellipsis.
pub(crate) fn status_label() -> gtk::Label {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    label.add_css_class("card-description");
    label
}

/// A note that wraps, hidden until it has something to say.
pub(crate) fn wrapped() -> gtk::Label {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .build();
    label.add_css_class("card-why");
    label
}

/// A card's head: its icon, its name and its status line, and what is at its end.
pub(crate) fn head(icon: &str, name: &str, status: &gtk::Label, end: Option<&gtk::Switch>) -> gtk::Box {
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let icon = crate::view::icon(icon);
    icon.set_pixel_size(24);
    icon.add_css_class("card-icon");
    head.append(&icon);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let name = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    name.add_css_class("card-name");
    text.append(&name);
    text.append(status);
    head.append(&text);
    if let Some(end) = end {
        head.append(end);
    }
    head
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        let name = gettext("Wi-Fi");
        self.switch
            .update_property(&[gtk::accessible::Property::Label(&name)]);
        crate::view::switch_keys(&self.switch);
        self.switch.connect_active_notify(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |switch| {
                if !view.updating.get() {
                    view.source.switch(switch.is_active());
                }
            }
        ));
        self.wifi.append(&head(
            "network-wireless-symbolic",
            &name,
            &self.status,
            Some(&self.switch),
        ));
        self.wifi.append(&self.why);
        self.wifi.append(&self.error);
        self.nothing.add_css_class("card-description");
        self.wifi.append(&self.nothing);
        self.wifi.append(&self.list);
        self.password.build(self);
        self.wifi.append(&self.password.root);
        self.hidden_open.set_halign(gtk::Align::Start);
        self.hidden_open.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.open_hidden()
        ));
        self.wifi.append(&self.hidden_open);
        self.hidden.build(self);
        self.wifi.append(&self.hidden.root);
        self.company.build(self);
        self.wifi.append(&self.company.root);
        self.wifi.append(&self.details.root);
        self.saved_title.add_css_class("card-description");
        self.wifi.append(&self.saved_title);
        self.wifi.append(&self.saved_list);
        self.forget.build(self);
        self.wifi.append(&self.forget.root);
        column.append(&self.wifi);

        let name = gettext("Cabo");
        self.cable
            .append(&head("network-wired-symbolic", &name, &self.cable_status, None));
        self.cable.append(&self.cable_details.root);
        column.append(&self.cable);
    }

    fn show(self: &Rc<Self>, shown: &Shown) {
        self.updating.set(true);
        self.switch.set_active(shown.on);
        self.updating.set(false);
        self.switch.set_sensitive(shown.switchable);
        self.switch
            .set_tooltip_text((!shown.why.is_empty()).then_some(shown.why.as_str()));
        self.switch
            .update_property(&[gtk::accessible::Property::Description(&shown.why)]);
        // without a Wi-Fi to switch, the card is dimmed and its status says why
        set_dimmed(&self.wifi, !shown.available);
        self.status.set_label(&shown.status);
        note(&self.why, Some(&shown.why));
        note(&self.error, shown.error.as_deref());
        self.nothing.set_visible(shown.on && shown.networks.is_empty());

        // the field closes when its network leaves, stops being new, or cannot be joined
        let asked = self.password.asked.borrow().clone();
        if let Some((ssid, _)) = asked
            && !(shown.networks.iter()).any(|network| network.ssid == ssid && network.asks_password)
        {
            self.password.close();
        }
        // so does the company's form
        let asked = self.company.asked.borrow().clone();
        if let Some(ssid) = asked
            && !(shown.networks.iter()).any(|network| network.ssid == ssid && network.enterprise)
        {
            self.company.close();
        }
        self.show_networks(&shown.networks);

        // a hidden network is joined while the Wi-Fi is on and saving is free
        self.hidden_open.set_visible(shown.on);
        self.hidden_open.set_sensitive(shown.hidden);
        self.hidden_open
            .set_tooltip_text((!shown.hidden_why.is_empty()).then_some(shown.hidden_why.as_str()));
        (self.hidden_open).update_property(&[gtk::accessible::Property::Description(&shown.hidden_why)]);
        if !shown.hidden {
            self.hidden.close();
        }
        self.details.show(shown.details.as_ref());
        self.show_saved(&shown.saved);

        // the cable card is not there for a machine without a cable's device
        self.cable.set_visible(shown.cable.visible);
        set_dimmed(&self.cable, shown.cable.dimmed);
        self.cable_status.set_label(&shown.cable.status);
        self.cable_details.show(shown.cable.details.as_ref());
    }

    /// The saved connections, to forget: made anew only when the connections change.
    fn show_saved(self: &Rc<Self>, saved: &[SavedShown]) {
        self.saved_title.set_visible(!saved.is_empty());
        // the question goes when its connection does
        let asked = self.forget.asked.borrow().clone();
        if asked.is_some_and(|path| !saved.iter().any(|saved| saved.path == path)) {
            self.forget.close();
        }
        let mut rows = self.saved_rows.borrow_mut();
        let same = rows.len() == saved.len()
            && rows
                .iter()
                .zip(saved)
                .all(|((path, _), saved)| *path == saved.path);
        if !same {
            while let Some(child) = self.saved_list.first_child() {
                self.saved_list.remove(&child);
            }
            *rows = (saved.iter())
                .map(|saved| {
                    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    let name = gtk::Label::builder()
                        .hexpand(true)
                        .xalign(0.0)
                        .ellipsize(pango::EllipsizeMode::End)
                        .build();
                    line.append(&name);
                    let button = gtk::Button::builder()
                        .child(&gtk::Label::new(Some(&gettext("Esquecer"))))
                        .build();
                    button.add_css_class("flat");
                    let path = saved.path.clone();
                    button.connect_clicked(glib::clone!(
                        #[weak(rename_to = view)]
                        self,
                        move |_| view.ask_forget(&path)
                    ));
                    line.append(&button);
                    self.saved_list.append(&line);
                    (saved.path.clone(), button)
                })
                .collect();
        }
        for ((_, button), saved) in rows.iter().zip(saved) {
            let name = button
                .parent()
                .and_then(|line| line.first_child())
                .and_downcast::<gtk::Label>();
            if let Some(name) = name {
                // plain text, whatever the name has in it
                name.set_use_markup(false);
                name.set_label(&saved.name);
            }
            // TRANSLATORS: the button that forgets a saved Wi-Fi network, {network} its name
            let label = gettext("Esquecer {network}").replace("{network}", &saved.name);
            button.update_property(&[
                gtk::accessible::Property::Label(&label),
                gtk::accessible::Property::Description(&saved.why),
            ]);
            button.set_tooltip_text((!saved.why.is_empty()).then_some(saved.why.as_str()));
            button.set_sensitive(saved.forgettable);
        }
    }

    /// A click on Esquecer: the question first, with the keyboard on its safe answer.
    fn ask_forget(&self, path: &str) {
        let shown = self.source.shown();
        let Some(saved) = shown
            .saved
            .iter()
            .find(|saved| saved.path == path && saved.forgettable)
        else {
            return;
        };
        self.password.close();
        self.hidden.close();
        self.company.close();
        self.forget.open(saved);
    }

    /// Esquecer, in the question: the source deletes the connection.
    fn forget(&self) {
        let Some(path) = self.forget.close() else { return };
        self.source.forget(&path);
        if self.hidden_open.is_sensitive() {
            self.hidden_open.grab_focus();
        }
    }

    /// Cancelar, and Esc, in the question: the keyboard back on the Esquecer of its network.
    fn give_up_forgetting(&self) {
        let Some(path) = self.forget.close() else { return };
        if let Some((_, button)) = self.saved_rows.borrow().iter().find(|(saved, _)| *saved == path) {
            button.grab_focus();
        }
    }

    /// A click on the hidden network's button: the form, with the keyboard on the name.
    fn open_hidden(&self) {
        self.password.close();
        self.forget.close();
        self.company.close();
        self.hidden.open();
    }

    /// Conectar, and Enter: the name and the password go to the source, and the form goes.
    fn join_hidden(&self) {
        let (name, password) = (self.hidden.name.text(), self.hidden.password.text());
        let security = self.hidden.kind();
        if network::hidden_acceptable(&name, security, &password) {
            self.hidden.close();
            self.source.join_hidden(&name, security, &password);
        }
    }

    /// Cancelar, and Esc: the form goes, the keyboard back on its button.
    fn give_up_hidden(&self) {
        if self.hidden.close() {
            self.hidden_open.grab_focus();
        }
    }

    /// The list of networks: made anew only when the networks or their order change, so that a
    /// button keeps the keyboard through a change of signal.
    fn show_networks(self: &Rc<Self>, networks: &[NetworkShown]) {
        let mut listed = self.listed.borrow_mut();
        let same = listed.len() == networks.len()
            && (listed.iter().zip(networks))
                .all(|((key, _), network)| key.0 == network.ssid && key.1 == network.secured);
        if !same {
            while let Some(child) = self.list.first_child() {
                self.list.remove(&child);
            }
            *listed = (networks.iter())
                .map(|network| {
                    let button = item();
                    let key = (network.ssid.clone(), network.secured);
                    let clicked = key.clone();
                    button.connect_clicked(glib::clone!(
                        #[weak(rename_to = view)]
                        self,
                        move |_| view.clicked(&clicked.0, clicked.1)
                    ));
                    self.list.append(&button);
                    (key, button)
                })
                .collect();
        }
        for ((_, button), network) in listed.iter().zip(networks) {
            show_item(button, network);
        }
    }

    /// A click on a network: a new one with a password is asked its password here first;
    /// otherwise the source connects to it or leaves it.
    fn clicked(&self, ssid: &[u8], secured: bool) {
        let networks = self.source.shown().networks;
        let asked = |network: &&NetworkShown| network.ssid == ssid && network.secured == secured;
        let asks = networks
            .iter()
            .find(|network| asked(network) && network.asks_password);
        let company = networks
            .iter()
            .find(|network| asked(network) && network.enterprise);
        if let Some(network) = asks {
            self.hidden.close();
            self.forget.close();
            self.company.close();
            self.password.open(network);
        } else if let Some(network) = company {
            self.hidden.close();
            self.forget.close();
            self.password.close();
            self.company.open(network);
        } else {
            self.password.close();
            self.company.close();
            self.source.click(ssid, secured);
        }
    }

    /// Conectar, and Enter: the login goes to the source, and the form goes.
    fn join_company(&self) {
        let Some(ssid) = self.company.asked.borrow().clone() else {
            return;
        };
        let form = self.company.form();
        if form.acceptable() {
            self.company.close();
            self.source.join_enterprise(&ssid, &form);
        }
    }

    /// Cancelar, and Esc: the form goes, the keyboard back on its network.
    fn give_up_company(&self) {
        let Some(ssid) = self.company.close() else { return };
        let listed = self.listed.borrow();
        if let Some((_, button)) = listed.iter().find(|(key, _)| key.0 == ssid && key.1) {
            button.grab_focus();
        }
    }

    /// Conectar, and Enter: the password goes to the source, and the field goes.
    fn join(&self) {
        let Some((ssid, any_length)) = self.password.asked.borrow().clone() else {
            return;
        };
        let password = self.password.entry.text();
        if network::acceptable(&password, any_length) {
            self.password.close();
            self.source.join(&ssid, &password);
        }
    }

    /// Cancelar, and Esc: the field goes, the keyboard back on its network.
    fn give_up(&self) {
        let Some(ssid) = self.password.close() else { return };
        let listed = self.listed.borrow();
        if let Some((_, button)) = listed.iter().find(|(key, _)| key.0 == ssid && key.1) {
            button.grab_focus();
        }
    }
}

pub(crate) fn set_dimmed(card: &gtk::Box, dimmed: bool) {
    if dimmed {
        card.add_css_class("dimmed");
    } else {
        card.remove_css_class("dimmed");
    }
}

/// Shows `text` on `note`, which is hidden while there is none.
pub(crate) fn note(note: &gtk::Label, text: Option<&str>) {
    let text = text.filter(|text| !text.is_empty());
    note.set_label(text.unwrap_or_default());
    note.set_visible(text.is_some());
}

/// A network's button: its icon, its name, a lock and its state.
fn item() -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.append(&gtk::Image::new());
    let name = gtk::Label::builder()
        .hexpand(true)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    content.append(&name);
    content.append(&gtk::Image::from_icon_name("changes-prevent-symbolic"));
    let state = gtk::Label::new(None);
    state.add_css_class("card-description");
    content.append(&state);
    let button = gtk::Button::builder().child(&content).build();
    button.add_css_class("flat");
    button.add_css_class("network-item");
    button
}

fn show_item(button: &gtk::Button, network: &NetworkShown) {
    let content = button.child().unwrap();
    let icon = content.first_child().and_downcast::<gtk::Image>().unwrap();
    let name = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
    let lock = name.next_sibling().and_downcast::<gtk::Image>().unwrap();
    let state = lock.next_sibling().and_downcast::<gtk::Label>().unwrap();
    icon.set_icon_name(Some(network.icon));
    // plain text, whatever the name has in it
    name.set_use_markup(false);
    name.set_label(&network.name);
    lock.set_visible(network.secured);
    state.set_label(&network.state);
    let with_password = gettext("com senha");
    // a company's network is joined from here: what the Ajustes rápidos say of it is not said
    let (why, company) = match network.enterprise {
        true => ("", gettext("de empresa")),
        false => (network.why.as_str(), String::new()),
    };
    let said: Vec<&str> = [
        network.state.as_str(),
        if network.secured { &with_password } else { "" },
        company.as_str(),
        why,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect();
    button.update_property(&[
        gtk::accessible::Property::Label(&network.name),
        gtk::accessible::Property::Description(&said.join(". ")),
    ]);
    button.set_tooltip_text((!why.is_empty()).then_some(why));
    button.set_sensitive(network.clickable || network.enterprise);
    if network.in_use {
        button.add_css_class("connected");
    } else {
        button.remove_css_class("connected");
    }
}

impl Password {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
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
        Self {
            root,
            title,
            entry,
            reveal,
            connect,
            cancel,
            asked: RefCell::default(),
        }
    }

    fn build(&self, view: &Rc<View>) {
        self.reveal.connect_toggled(glib::clone!(
            #[weak(rename_to = entry)]
            self.entry,
            move |reveal| entry.set_visibility(reveal.is_active())
        ));
        // Conectar only for what can be a password
        self.entry.connect_changed(glib::clone!(
            #[weak]
            view,
            move |entry| view.password.allow(&entry.text())
        ));
        self.entry.connect_activate(glib::clone!(
            #[weak]
            view,
            move |_| view.join()
        ));
        self.connect.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.join()
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.give_up()
        ));
        // Esc closes the field, not the Painel's search or anything else
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            view,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key != gtk::gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                view.give_up();
                glib::Propagation::Stop
            }
        ));
        self.root.add_controller(keys);
        // off the screen, with the Painel or otherwise: nothing typed stays
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.password.close();
            }
        ));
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
    }

    /// Closes the field and empties it; the network it asked about, if it was open.
    fn close(&self) -> Option<Vec<u8>> {
        self.entry.set_text("");
        self.reveal.set_active(false);
        let (ssid, _) = self.asked.take()?;
        self.root.set_visible(false);
        Some(ssid)
    }
}

/// An entry that hides what is typed, and the button that shows it while asked to.
pub(crate) fn secret_line() -> (gtk::Box, gtk::Entry, gtk::ToggleButton) {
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
    reveal.connect_toggled(glib::clone!(
        #[weak]
        entry,
        move |reveal| entry.set_visibility(reveal.is_active())
    ));
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    line.append(&entry);
    line.append(&reveal);
    (line, entry, reveal)
}

/// Esc, on `root`, does `then`, and goes no further: not to the Painel's search or anything else.
pub(crate) fn escape(root: &gtk::Box, then: impl Fn() + 'static) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gtk::gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        then();
        glib::Propagation::Stop
    });
    root.add_controller(keys);
}

impl Hidden {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder()
            .label(gettext("Rede oculta"))
            .xalign(0.0)
            .build();
        let name = gtk::Entry::builder()
            .placeholder_text(gettext("Nome da rede"))
            .hexpand(true)
            .build();
        name.update_property(&[gtk::accessible::Property::Label(&gettext("Nome da rede"))]);
        let security =
            gtk::DropDown::from_strings(&[&gettext("Sem senha"), &gettext("WPA e WPA2"), &gettext("WPA3")]);
        security.update_property(&[gtk::accessible::Property::Label(&gettext("Proteção"))]);
        let (password_line, password, reveal) = secret_line();
        password.update_property(&[gtk::accessible::Property::Label(&gettext("Senha da rede oculta"))]);
        // TRANSLATORS: shown in the empty password field of a hidden Wi-Fi network
        password.set_placeholder_text(Some(&gettext("Senha")));
        let connect = gtk::Button::with_label(&gettext("Conectar"));
        connect.add_css_class("suggested-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&connect);
        root.append(&title);
        root.append(&name);
        root.append(&security);
        root.append(&password_line);
        root.append(&buttons);
        Self {
            root,
            name,
            security,
            password_line,
            password,
            reveal,
            connect,
            cancel,
        }
    }

    fn build(&self, view: &Rc<View>) {
        for entry in [&self.name, &self.password] {
            entry.connect_changed(glib::clone!(
                #[weak]
                view,
                move |_| view.hidden.allow()
            ));
            entry.connect_activate(glib::clone!(
                #[weak]
                view,
                move |_| view.join_hidden()
            ));
        }
        self.security.connect_selected_notify(glib::clone!(
            #[weak]
            view,
            move |_| {
                let hidden = &view.hidden;
                let has_password = hidden.kind() != Security::Open;
                hidden.password_line.set_visible(has_password);
                if !has_password {
                    hidden.password.set_text("");
                    hidden.reveal.set_active(false);
                }
                hidden.allow();
            }
        ));
        self.connect.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.join_hidden()
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.give_up_hidden()
        ));
        escape(
            &self.root,
            glib::clone!(
                #[weak]
                view,
                move || view.give_up_hidden()
            ),
        );
        // off the screen, with the Painel or otherwise: nothing typed stays
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.hidden.close();
            }
        ));
    }

    fn kind(&self) -> Security {
        match self.security.selected() {
            0 => Security::Open,
            2 => Security::Wpa3,
            _ => Security::Wpa,
        }
    }

    /// Conectar only for what can be a name and a password; dimmed, it says the rule.
    fn allow(&self) {
        let (name, password, security) = (self.name.text(), self.password.text(), self.kind());
        let rule = if !network::hidden_name_acceptable(&name) {
            match name.len() > network::MAX_SSID {
                true => gettext("O nome tem até 32 bytes"),
                false => gettext("Digite o nome da rede"),
            }
        } else if network::hidden_acceptable(&name, security, &password) {
            String::new()
        } else if security == Security::Wpa {
            gettext("A senha tem de 8 a 63 caracteres")
        } else {
            gettext("Digite a senha da rede")
        };
        self.connect.set_sensitive(rule.is_empty());
        self.connect
            .set_tooltip_text((!rule.is_empty()).then_some(rule.as_str()));
        (self.connect).update_property(&[gtk::accessible::Property::Description(&rule)]);
    }

    /// Opens the form, empty and with the usual protection, with the keyboard on the name.
    fn open(&self) {
        self.close();
        self.root.set_visible(true);
        self.allow();
        self.name.grab_focus();
    }

    /// Closes the form and empties it; whether it was open.
    fn close(&self) -> bool {
        self.name.set_text("");
        self.password.set_text("");
        self.reveal.set_active(false);
        // WPA and WPA2, the usual one
        self.security.set_selected(1);
        self.password_line.set_visible(true);
        let was_open = self.root.is_visible();
        self.root.set_visible(false);
        was_open
    }
}

impl Forget {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder().xalign(0.0).wrap(true).build();
        let note = gtk::Label::builder()
            .label(gettext("A senha salva dela também será apagada."))
            .xalign(0.0)
            .wrap(true)
            .build();
        note.add_css_class("card-description");
        let confirm = gtk::Button::with_label(&gettext("Esquecer"));
        confirm.add_css_class("destructive-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&confirm);
        root.append(&title);
        root.append(&note);
        root.append(&buttons);
        Self {
            root,
            title,
            confirm,
            cancel,
            asked: RefCell::default(),
        }
    }

    fn build(&self, view: &Rc<View>) {
        self.confirm.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.forget()
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.give_up_forgetting()
        ));
        escape(
            &self.root,
            glib::clone!(
                #[weak]
                view,
                move || view.give_up_forgetting()
            ),
        );
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.forget.close();
            }
        ));
    }

    /// Asks about `saved`, with the keyboard on Cancelar: nothing is forgotten by a stray Enter.
    fn open(&self, saved: &SavedShown) {
        self.close();
        *self.asked.borrow_mut() = Some(saved.path.clone());
        // TRANSLATORS: asks whether to forget a saved Wi-Fi network, {network} its name
        let title = gettext("Esquecer {network}?").replace("{network}", &saved.name);
        self.title.set_use_markup(false);
        self.title.set_label(&title);
        self.root.set_visible(true);
        self.cancel.grab_focus();
    }

    /// Closes the question; the connection it asked about, if it was open.
    fn close(&self) -> Option<String> {
        let path = self.asked.take()?;
        self.root.set_visible(false);
        Some(path)
    }
}

impl DetailsView {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 2);
        root.set_visible(false);
        Self {
            root,
            shown: RefCell::default(),
        }
    }

    /// Shows `details`, or nothing; the lines are made anew only when they change.
    fn show(&self, details: Option<&network::Details>) {
        if self.shown.borrow().as_ref() == details {
            return;
        }
        *self.shown.borrow_mut() = details.cloned();
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
        let Some(details) = details else {
            self.root.set_visible(false);
            return;
        };
        let title = gtk::Label::builder()
            .label(gettext("Detalhes"))
            .xalign(0.0)
            .build();
        title.add_css_class("card-description");
        self.root.append(&title);
        let lines = [
            (gettext("Endereço IPv4"), &details.ipv4),
            (gettext("Endereço IPv6"), &details.ipv6),
            (gettext("Roteador"), &details.gateway),
            (gettext("DNS"), &details.dns),
        ];
        for (key, values) in lines.iter().filter(|(_, values)| !values.is_empty()) {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let key = gtk::Label::builder().label(key).xalign(0.0).build();
            let all = values.join(", ");
            // plain text, cut with an ellipsis: the whole is in the tooltip
            let value = gtk::Label::builder()
                .label(&all)
                .use_markup(false)
                .xalign(1.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .tooltip_text(&all)
                .build();
            line.append(&key);
            line.append(&value);
            self.root.append(&line);
        }
        self.root.set_visible(true);
    }
}

/// One field of the company's form: its label and its entry, with what goes beside it.
struct Row {
    root: gtk::Box,
    entry: gtk::Entry,
    /// Of a secret: the button that shows it while asked to.
    reveal: Option<gtk::ToggleButton>,
}

/// A label above what it names, as one line of the form.
pub(crate) fn labelled(text: &str, what: &impl IsA<gtk::Widget>) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    label.add_css_class("card-description");
    line.append(&label);
    line.append(what);
    line
}

/// Where a company's login is asked: below the list. The method chosen changes the fields; the
/// secrets are the entries' text and nothing else, emptied when the form closes and when it
/// leaves the screen.
struct Company {
    root: gtk::Box,
    title: gtk::Label,
    eap: gtk::DropDown,
    rows: Vec<(Field, Row)>,
    inner: gtk::DropDown,
    inner_line: gtk::Box,
    provisioning: gtk::DropDown,
    provisioning_line: gtk::Box,
    /// "Não conferir o servidor", for a method that checks it, with no network certificate.
    unverified: gtk::CheckButton,
    /// The danger of not checking it, while it is checked.
    unverified_why: gtk::Label,
    /// Why Conectar is not free, or nothing.
    rule: gtk::Label,
    connect: gtk::Button,
    cancel: gtk::Button,
    /// The network asked about: its name's bytes.
    asked: RefCell<Option<Vec<u8>>>,
}

impl Company {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_visible(false);
        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        root.append(&title);
        let eap = gtk::DropDown::from_strings(&Eap::ALL.map(Eap::label));
        eap.update_property(&[gtk::accessible::Property::Label(&gettext("Método"))]);
        root.append(&labelled(&gettext("Método"), &eap));
        // the order of the fields is the order the form is read in
        let order = [
            Field::Identity,
            Field::AnonymousIdentity,
            Field::Password,
            Field::CaCert,
            Field::ClientCert,
            Field::PrivateKey,
            Field::PrivateKeyPassword,
            Field::PacFile,
        ];
        let rows: Vec<(Field, Row)> = order.into_iter().map(|field| (field, Self::row(field))).collect();
        // the inner method goes after the password, the provisioning before the files
        let inner = gtk::DropDown::from_strings(&[]);
        inner.update_property(&[gtk::accessible::Property::Label(&gettext("Autenticação interna"))]);
        let inner_line = labelled(&gettext("Autenticação interna"), &inner);
        let labels = Provisioning::ALL.map(|kind| kind.label());
        let provisioning =
            gtk::DropDown::from_strings(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        provisioning.update_property(&[gtk::accessible::Property::Label(&gettext("Provisionamento"))]);
        let provisioning_line = labelled(&gettext("Provisionamento"), &provisioning);
        for (field, row) in &rows {
            root.append(&row.root);
            if *field == Field::Password {
                root.append(&inner_line);
            }
            if *field == Field::PrivateKeyPassword {
                root.append(&provisioning_line);
            }
        }
        let unverified = gtk::CheckButton::with_label(&gettext("Não conferir o servidor"));
        root.append(&unverified);
        let unverified_why = wrapped();
        root.append(&unverified_why);
        let rule = wrapped();
        root.append(&rule);
        let connect = gtk::Button::with_label(&gettext("Conectar"));
        connect.add_css_class("suggested-action");
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&connect);
        root.append(&buttons);
        Self {
            root,
            title,
            eap,
            rows,
            inner,
            inner_line,
            provisioning,
            provisioning_line,
            unverified,
            unverified_why,
            rule,
            connect,
            cancel,
            asked: RefCell::default(),
        }
    }

    fn row(field: Field) -> Row {
        let label = field.label();
        let (line, entry, reveal) = match field.is_secret() {
            true => {
                let (line, entry, reveal) = secret_line();
                (line, entry, Some(reveal))
            }
            false => {
                let entry = gtk::Entry::builder().hexpand(true).build();
                (gtk::Box::new(gtk::Orientation::Horizontal, 6), entry, None)
            }
        };
        entry.set_width_chars(1);
        entry.update_property(&[gtk::accessible::Property::Label(&label)]);
        if reveal.is_none() {
            line.append(&entry);
        }
        if field.is_path() {
            // a path may be typed or pasted; the button asks the file chooser for it
            entry.set_placeholder_text(Some(&gettext("Caminho do arquivo")));
            let choose = gtk::Button::builder()
                .child(&gtk::Label::new(Some(&gettext("Escolher…"))))
                .build();
            // TRANSLATORS: the button that opens the file chooser, {field} what the file is
            let name = gettext("{field}: escolher arquivo").replace("{field}", &label);
            choose.update_property(&[gtk::accessible::Property::Label(&name)]);
            choose.connect_clicked(glib::clone!(
                #[weak]
                entry,
                move |button| choose_file(button, &entry)
            ));
            line.append(&choose);
        }
        Row {
            root: labelled(&label, &line),
            entry,
            reveal,
        }
    }

    fn build(&self, view: &Rc<View>) {
        for (_, row) in &self.rows {
            row.entry.connect_changed(glib::clone!(
                #[weak]
                view,
                move |_| view.company.allow()
            ));
            row.entry.connect_activate(glib::clone!(
                #[weak]
                view,
                move |_| view.join_company()
            ));
        }
        self.eap.connect_selected_notify(glib::clone!(
            #[weak]
            view,
            move |_| view.company.layout()
        ));
        self.unverified.connect_toggled(glib::clone!(
            #[weak]
            view,
            move |_| view.company.allow()
        ));
        for list in [&self.inner, &self.provisioning] {
            list.connect_selected_notify(glib::clone!(
                #[weak]
                view,
                move |_| view.company.allow()
            ));
        }
        self.connect.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.join_company()
        ));
        self.cancel.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.give_up_company()
        ));
        escape(
            &self.root,
            glib::clone!(
                #[weak]
                view,
                move || view.give_up_company()
            ),
        );
        // off the screen, with the Painel or otherwise: nothing typed stays
        self.root.connect_unmap(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.company.close();
            }
        ));
    }

    fn method(&self) -> Eap {
        Eap::ALL[(self.eap.selected() as usize).min(Eap::ALL.len() - 1)]
    }

    /// What is typed, for the method chosen.
    fn form(&self) -> Form {
        let mut form = Form::new(self.method());
        form.inner = self.inner.selected() as usize;
        form.provisioning = Provisioning::ALL[(self.provisioning.selected() as usize).min(3)];
        for (field, row) in &self.rows {
            form.set(*field, &row.entry.text());
        }
        form.unverified = self.unverified.is_active();
        form
    }

    /// Shows the fields of the method chosen, and its inner methods.
    fn layout(&self) {
        let eap = self.method();
        for (field, row) in &self.rows {
            row.root.set_visible(eap.fields().contains(field));
        }
        let labels: Vec<&str> = eap.inners().iter().map(|inner| inner.label).collect();
        self.inner.set_model(Some(&gtk::StringList::new(&labels)));
        self.inner_line.set_visible(!labels.is_empty());
        self.provisioning_line.set_visible(eap.provisions());
        self.allow();
    }

    /// Conectar only for what can be sent; dimmed, it says the rule.
    fn allow(&self) {
        let form = self.form();
        // with no network certificate the system's trusted ones check the server; not checking
        // it is a choice made on purpose, said with its danger
        let unchecked = form.checks_server() && form.ca_cert.is_empty();
        self.unverified.set_visible(unchecked);
        let why = (unchecked && form.unverified).then(|| {
            gettext("Sem conferir o servidor, uma rede falsa com o mesmo nome pode pegar a sua senha.")
        });
        note(&self.unverified_why, why.as_deref());
        let rule = form.rule();
        self.connect.set_sensitive(rule.is_none());
        let text = rule.unwrap_or_default();
        note(&self.rule, Some(&text));
        self.connect
            .set_tooltip_text((!text.is_empty()).then_some(text.as_str()));
        (self.connect).update_property(&[gtk::accessible::Property::Description(&text)]);
    }

    /// Asks the login of `network`, with the keyboard on the first field.
    fn open(&self, network: &NetworkShown) {
        self.close();
        *self.asked.borrow_mut() = Some(network.ssid.clone());
        // TRANSLATORS: above the form of a company's Wi-Fi network, {network} its name
        let title = gettext("Rede de empresa: {network}").replace("{network}", &network.name);
        self.title.set_use_markup(false);
        self.title.set_label(&title);
        self.layout();
        self.root.set_visible(true);
        self.rows[0].1.entry.grab_focus();
    }

    /// Closes the form and empties it; the network it asked about, if it was open.
    fn close(&self) -> Option<Vec<u8>> {
        for (_, row) in &self.rows {
            row.entry.set_text("");
            if let Some(reveal) = &row.reveal {
                reveal.set_active(false);
            }
        }
        // PEAP, the usual one, with its usual inner method
        self.eap.set_selected(0);
        self.inner.set_selected(0);
        self.provisioning.set_selected(1);
        self.unverified.set_active(false);
        let ssid = self.asked.take()?;
        self.root.set_visible(false);
        Some(ssid)
    }
}

/// The file chooser, which puts the path of the file chosen in `entry`.
fn choose_file(button: &gtk::Button, entry: &gtk::Entry) {
    let window = button.root().and_downcast::<gtk::Window>();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Escolher o arquivo"))
        .build();
    dialog.open(
        window.as_ref(),
        gio::Cancellable::NONE,
        glib::clone!(
            #[weak]
            entry,
            move |file| {
                if let Some(path) = file.ok().and_then(|file| file.path()) {
                    entry.set_text(&path.to_string_lossy());
                }
            }
        ),
    );
}
