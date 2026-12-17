//! The tray's view: one button per item, on every bar, and the menu of one of them. What it
//! shows comes from the model, [`koema_shell::tray`], fed by its D-Bus source.

use std::{cell::RefCell, rc::Rc};

use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_shell::tray::{
    Icon, Shown,
    dbus::Source,
    menu::{Section, Toggle},
};

/// The tray of every bar, all shown again together when an item changes.
#[derive(Clone)]
pub struct Trays {
    boxes: Rc<RefCell<Vec<glib::WeakRef<gtk::Box>>>>,
    /// None without a session bus: the tray stays empty.
    source: Option<Source>,
    /// The menu on screen, on the tray whose button opened it.
    menu: Rc<RefCell<Option<Menu>>>,
}

/// An item's menu on screen.
struct Menu {
    address: String,
    popover: gtk::PopoverMenu,
    /// What it shows; None until the app answers, the popover hidden.
    sections: Option<Vec<Section>>,
}

impl Trays {
    pub fn start(connection: Option<gio::DBusConnection>) -> Self {
        let boxes: Rc<RefCell<Vec<glib::WeakRef<gtk::Box>>>> = Rc::default();
        let menu: Rc<RefCell<Option<Menu>>> = Rc::default();
        let source = connection.map(|connection| {
            let (boxes, menu) = (boxes.clone(), menu.clone());
            Source::start(&connection, move |source| {
                let trays = Trays {
                    boxes: boxes.clone(),
                    source: Some(source.clone()),
                    menu: menu.clone(),
                };
                boxes
                    .borrow_mut()
                    .retain(|tray| tray.upgrade().inspect(|tray| trays.fill(tray, source)).is_some());
                trays.show_menu(source);
            })
        });
        Self { boxes, source, menu }
    }

    /// A new tray, for one bar; it stops being shown when the bar goes.
    pub fn view(&self) -> gtk::Box {
        let tray = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tray.add_css_class("taskbar-tray");
        if let Some(source) = &self.source {
            self.fill(&tray, source);
        }
        self.boxes.borrow_mut().push(tray.downgrade());
        tray
    }

    /// Puts the items `source` shows in `tray`, in place of the ones there.
    fn fill(&self, tray: &gtk::Box, source: &Source) {
        super::clear(tray);
        for item in source.shown() {
            tray.append(&self.button(item));
        }
    }

    fn button(&self, item: Shown) -> gtk::Button {
        let button = gtk::Button::new();
        button.add_css_class("taskbar-tray-item");
        button.add_css_class("flat"); // no button frame around an icon, as on Windows 11
        if item.attention {
            button.add_css_class("attention");
        }
        button.set_child(Some(&image(&item.icon)));
        button.set_tooltip_text(Some(&item.tooltip));
        button.update_property(&[gtk::accessible::Property::Label(&item.tooltip)]);
        let trays = self.clone();
        let address = item.address.clone();
        let menu_address = item.address.clone();
        button.connect_clicked(move |button| match &trays.source {
            Some(_) if item.click_opens_menu => trays.open_menu(button, &item.address),
            Some(source) => {
                let (trays, button, address) = (trays.clone(), button.clone(), item.address.clone());
                source.activate(&item.address, move || trays.open_menu(&button, &address));
            }
            None => {}
        });
        let right = gtk::GestureClick::new();
        right.set_button(gdk::BUTTON_SECONDARY);
        let trays = self.clone();
        right.connect_released(move |right, _, _, _| {
            if let Some(button) = right.widget().and_downcast::<gtk::Button>() {
                trays.open_menu(&button, &address);
            }
        });
        button.add_controller(right);
        // and the menu key, with the bar on the keyboard
        let trays = self.clone();
        super::keys::action(&button, "menu", move |button| {
            if let Some(button) = button.downcast_ref::<gtk::Button>() {
                trays.open_menu(button, &menu_address);
            }
        });
        button
    }

    /// Opens the item's menu next to its `button`, in place of any other; it shows when the app
    /// answers.
    fn open_menu(&self, button: &gtk::Button, address: &str) {
        let Some(source) = &self.source else {
            return;
        };
        source.open_menu(address);
        let opened = source.menu().is_some_and(|open| open.address == address);
        // the buttons are made anew at each change: the menu hangs from the tray, which stays
        let Some(popover) = super::menu(button, "taskbar-tray-menu", None).filter(|_| opened) else {
            return;
        };
        let (menu, source, item) = (self.menu.clone(), source.clone(), address.to_owned());
        popover.connect_closed(move |popover| {
            // closed by GTK, for a choice or a click outside; whoever else closes it forgot it first
            let mine = menu.borrow().as_ref().is_some_and(|m| &m.popover == popover);
            if mine {
                menu.borrow_mut().take();
                source.close_menu(&item);
            }
        });
        let replaced = self.menu.replace(Some(Menu {
            address: address.to_owned(),
            popover,
            sections: None,
        }));
        if let Some(replaced) = replaced {
            close(&replaced.popover);
        }
    }

    /// Puts the source's open menu on screen as it is now, or closes the one there.
    fn show_menu(&self, source: &Source) {
        let open = self.menu.borrow().as_ref().map(|menu| {
            let now = source.menu().filter(|open| open.address == menu.address);
            (menu.popover.clone(), menu.address.clone(), now)
        });
        let Some((popover, address, now)) = open else {
            return;
        };
        let Some(now) = now else {
            self.menu.borrow_mut().take();
            return close(&popover);
        };
        let Some(sections) = now.sections else {
            return;
        };
        let new = self
            .menu
            .borrow_mut()
            .as_mut()
            .filter(|menu| menu.sections.as_ref() != Some(&sections))
            .map(|menu| menu.sections = Some(sections.clone()))
            .is_some();
        if new {
            let (model, actions) = (gio::Menu::new(), gio::SimpleActionGroup::new());
            fill_menu(&model, &actions, &sections, source, &address, &popover);
            popover.insert_action_group("tray-menu", Some(&actions));
            popover.set_menu_model(Some(&model));
            popover.popup();
        }
    }
}

/// Closes a menu, also one never shown, which GTK then does not report closed.
fn close(popover: &gtk::PopoverMenu) {
    popover.popdown();
    let popover = popover.clone();
    glib::idle_add_local_once(move || popover.unparent());
}

/// Puts `sections` in `model`, and each entry's action in `actions`, as `tray-menu.*`.
fn fill_menu(
    model: &gio::Menu,
    actions: &gio::SimpleActionGroup,
    sections: &[Section],
    source: &Source,
    address: &str,
    popover: &gtk::PopoverMenu,
) {
    for section in sections {
        let part = gio::Menu::new();
        for entry in section {
            if !entry.submenu.is_empty() {
                let submenu = gio::Menu::new();
                fill_menu(&submenu, actions, &entry.submenu, source, address, popover);
                part.append_submenu(Some(&entry.label), &submenu);
                continue;
            }
            let name = format!("entry{}", entry.id);
            // GTK draws a check for a boolean state, and a radio button for a state and a target
            let action = match entry.toggle {
                Toggle::None => gio::SimpleAction::new(&name, None),
                Toggle::Check(on) => gio::SimpleAction::new_stateful(&name, None, &on.to_variant()),
                Toggle::Radio(on) => {
                    gio::SimpleAction::new_stateful(&name, Some(glib::VariantTy::BOOLEAN), &on.to_variant())
                }
            };
            action.set_enabled(entry.enabled);
            // the app changes the state itself, and says so
            let (source, address, id) = (source.clone(), address.to_owned(), entry.id);
            let popover = popover.downgrade();
            action.connect_activate(move |_, _| {
                source.choose(&address, id);
                // GTK may keep the menu up after a check or a radio button
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            });
            actions.add_action(&action);
            let item = gio::MenuItem::new(Some(&entry.label), None);
            let target = matches!(entry.toggle, Toggle::Radio(_)).then(|| true.to_variant());
            item.set_action_and_target_value(Some(&format!("tray-menu.{name}")), target.as_ref());
            part.append_item(&item);
        }
        model.append_section(None, &part);
    }
}

/// The size an icon from an app's own folder is looked up at, which the image then scales to
/// the Tema's size.
const TRAY_ICON_LOOKUP_SIZE: i32 = 48;

fn image(icon: &Icon) -> gtk::Image {
    match icon {
        // some apps give a file instead of a name; the model let through only a small one
        Icon::Named { name, .. } if name.starts_with('/') => gtk::Image::from_file(name),
        // the app's own folder is searched for this item alone, never added to the display's theme
        Icon::Named { name, theme_path } if !theme_path.is_empty() => {
            let own = gtk::IconTheme::new();
            own.set_search_path(&[std::path::Path::new(theme_path)]);
            if own.has_icon(name) {
                let icon = own.lookup_icon(
                    name,
                    &[],
                    TRAY_ICON_LOOKUP_SIZE,
                    1,
                    gtk::TextDirection::None,
                    gtk::IconLookupFlags::empty(),
                );
                gtk::Image::from_paintable(Some(&icon))
            } else {
                gtk::Image::from_icon_name(name)
            }
        }
        Icon::Named { name, .. } => gtk::Image::from_icon_name(name),
        Icon::Pixmap(pixmap) => {
            let texture = gdk::MemoryTexture::new(
                pixmap.width,
                pixmap.height,
                gdk::MemoryFormat::A8r8g8b8,
                &glib::Bytes::from(&pixmap.argb),
                pixmap.width as usize * 4,
            );
            gtk::Image::from_paintable(Some(&texture))
        }
    }
}
