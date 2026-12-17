//! The tray (bandeja) on the Barra de Tarefas: the icons of the apps in the background. Its
//! source reports each item's StatusNotifierItem properties as plain values under the item's
//! address, and the model says what the tray shows, in order. The real source speaks D-Bus,
//! [`dbus`]; tests also pass items by hand.

pub mod dbus;
pub mod menu;

/// The icon of an item that gives none usable.
const GENERIC_ICON: &str = "application-x-executable";

/// What an item reports about itself: the StatusNotifierItem properties the tray shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// The app's own identifier (`Id`), the same in every session: what the order of the tray
    /// goes by.
    pub id: String,
    pub title: String,
    pub icon_name: String,
    /// A folder of the app's own icons, searched for `icon_name` besides the icon theme.
    pub icon_theme_path: String,
    pub icon_pixmap: Vec<Pixmap>,
    pub tool_tip_title: String,
    pub tool_tip_description: String,
    /// The object path of the item's menu; empty for none.
    pub menu: String,
    /// The item has no main action: a left click opens its menu.
    pub item_is_menu: bool,
    /// `Passive`, `Active` or `NeedsAttention`.
    pub status: String,
    /// The icon shown while the item needs attention.
    pub attention_icon_name: String,
}

/// An icon as pixels: `width` × `height`, each pixel 4 bytes A, R, G, B, not premultiplied.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixmap {
    pub width: i32,
    pub height: i32,
    pub argb: Vec<u8>,
}

impl Pixmap {
    /// The pixels fill the size exactly: anything else comes from a faulty app.
    fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|n| n.checked_mul(4))
                == Some(self.argb.len())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    /// From the icon theme, or from `theme_path` when not empty.
    Named {
        name: String,
        theme_path: String,
    },
    Pixmap(Pixmap),
}

/// One icon on the tray.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The item's address, as its source gave it: what a click goes back to.
    pub address: String,
    pub icon: Icon,
    pub tooltip: String,
    /// A left click opens the menu instead of the item's main action.
    pub click_opens_menu: bool,
    /// The item's app asks to be looked at.
    pub attention: bool,
}

/// The item's menu that is open; one at a time.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenMenu {
    pub address: String,
    /// None until its app answers.
    pub sections: Option<Vec<menu::Section>>,
}

/// The items on the tray: [`Tray::shown`] puts them in order.
#[derive(Default)]
pub struct Tray {
    items: Vec<(String, Item)>,
    menu: Option<OpenMenu>,
}

impl Tray {
    /// An item arrived, or changed: a changed one keeps its place. False when the item was
    /// already there as it is, and the tray shows nothing new.
    pub fn update(&mut self, address: &str, item: Item) -> bool {
        match self.items.iter_mut().find(|(known, _)| known == address) {
            Some((_, known)) if *known == item => false,
            Some((_, known)) => {
                *known = item;
                true
            }
            None => {
                self.items.push((address.to_owned(), item));
                true
            }
        }
    }

    pub fn remove(&mut self, address: &str) {
        self.items.retain(|(known, _)| known != address);
        self.close_menu(address);
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.menu = None;
    }

    /// Opens the item's menu, in place of any other, and gives its object path to ask its app
    /// for; None when the item has no menu.
    pub fn open_menu(&mut self, address: &str) -> Option<String> {
        let (_, item) = self.items.iter().find(|(known, _)| known == address)?;
        let path = menu_path(item)?.to_owned();
        self.menu = Some(OpenMenu {
            address: address.to_owned(),
            sections: None,
        });
        Some(path)
    }

    /// The app answered with its menu's `layout`, the entries of its root. Only the menu open
    /// takes it, and an empty one closes. False when the menu shows nothing new.
    pub fn menu_changed(&mut self, address: &str, layout: &[menu::Layout]) -> bool {
        let Some(open) = self.menu.as_mut().filter(|open| open.address == address) else {
            return false;
        };
        let sections = menu::sections(layout);
        if sections.is_empty() {
            self.menu = None;
            return true;
        }
        if open.sections.as_ref() == Some(&sections) {
            return false;
        }
        open.sections = Some(sections);
        true
    }

    /// Closes the item's menu, if it is the one open; false if it was not.
    pub fn close_menu(&mut self, address: &str) -> bool {
        let open = self.menu.as_ref().is_some_and(|open| open.address == address);
        if open {
            self.menu = None;
        }
        open
    }

    pub fn menu(&self) -> Option<&OpenMenu> {
        self.menu.as_ref()
    }

    /// The icons in order: by the app's `Id`, without regard to case, and by address for two
    /// items of one app. So the order is the same in every session and does not depend on which
    /// app registered first, and an item that changes does not move.
    pub fn shown(&self) -> Vec<Shown> {
        let mut items: Vec<_> = self.items.iter().collect();
        items.sort_by_cached_key(|(address, item)| (item.id.to_lowercase(), address.clone()));
        items
            .into_iter()
            .map(|(address, item)| Shown {
                address: address.clone(),
                icon: icon(item),
                tooltip: tooltip(item),
                click_opens_menu: item.item_is_menu && menu_path(item).is_some(),
                attention: item.status == "NeedsAttention",
            })
            .collect()
    }
}

/// The item's menu, unless it has none: Qt gives this path for none.
fn menu_path(item: &Item) -> Option<&str> {
    Some(item.menu.as_str()).filter(|path| !path.is_empty() && *path != "/NO_DBUSMENU")
}

/// Bigger icon files are not read: an app could name anything.
const MAX_ICON_FILE: u64 = 1024 * 1024;

/// While the item needs attention its attention icon, if usable; otherwise the name from the
/// theme first, then the largest pixmap, then a generic icon. `Passive` items show too: the
/// tray has no hidden area yet.
// shortcut: the attention pixmap (AttentionIconPixmap) is not read; read it once an app on
// the tray gives only that
fn icon(item: &Item) -> Icon {
    let attention = (item.status == "NeedsAttention")
        .then(|| named(&item.attention_icon_name, &item.icon_theme_path))
        .flatten();
    if let Some(icon) = attention.or_else(|| named(&item.icon_name, &item.icon_theme_path)) {
        return icon;
    }
    item.icon_pixmap
        .iter()
        .filter(|pixmap| pixmap.is_valid())
        .max_by_key(|pixmap| pixmap.width * pixmap.height)
        .map(|pixmap| Icon::Pixmap(pixmap.clone()))
        .unwrap_or_else(|| Icon::Named {
            name: GENERIC_ICON.into(),
            theme_path: String::new(),
        })
}

/// The icon named `name`, unless it is empty or a path that is not a regular file of at most
/// a megabyte: reading a FIFO or `/dev/zero` would hang the shell.
fn named(name: &str, theme_path: &str) -> Option<Icon> {
    if name.is_empty() {
        return None;
    }
    let file = || std::fs::metadata(name).is_ok_and(|m| m.is_file() && m.len() <= MAX_ICON_FILE);
    if name.starts_with('/') && !file() {
        return None;
    }
    Some(Icon::Named {
        name: name.to_owned(),
        theme_path: theme_path.to_owned(),
    })
}

/// The tooltip's title over its description; without a tooltip, the item's title.
// shortcut: the description is shown as given, HTML tags included (the spec allows a subset);
// strip them once an app on the tray shows tags
fn tooltip(item: &Item) -> String {
    let title = match item.tool_tip_title.as_str() {
        "" => item.title.as_str(),
        title => title,
    };
    match item.tool_tip_description.as_str() {
        "" => title.to_owned(),
        description => format!("{title}\n{description}"),
    }
}
