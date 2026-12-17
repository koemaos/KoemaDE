//! The group "Na Loja" at the end of the Menu's search: up to three apps of the Loja's
//! catalogue that are not installed, each with an "Instalar" that opens the app's page in the Loja
//! (`koema-loja --aplicativo <id>`), where the size and the source are seen and the person confirms.
//! The Menu installs nothing.
//!
//! The Menu never reads the catalogue: it reads the small index the Loja writes
//! (`koema_shell::loja_index`), off the main loop and once, and asks the Loja to write it again
//! (at a low priority, not waited for) when it is missing or old. Nothing here is asked of the
//! network, and nothing runs while the Menu is still.

use std::path::Path;

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_config::store::Store;
use koema_shell::loja_index::{self, Index, Record};

/// What the Menu offers at most for a search.
pub const MAX: usize = 3;
const ICON: i32 = 32;

/// The index as read, and what Flatpak's switch said then.
pub struct Loaded {
    pub index: Index,
    pub flatpak_on: bool,
    /// The ages Flathub's catalogue says, for the Controle parental only; the Menu never searches them.
    pub ages: Vec<loja_index::Aged>,
}

/// The index of this session's language; an index of an older catalogue still serves.
fn read() -> Option<Loaded> {
    let (header, records, ages) = loja_index::read_with_ages(&loja_index::path())?;
    (header.languages == loja_index::languages()).then(|| Loaded {
        index: Index::new(records),
        ages,
        flatpak_on: koema_config::load(&koema_config::dir(), &Store::default()).config.flatpak,
    })
}

/// Reads the index away from the main loop and gives it to `deliver`; when it is missing, of
/// another language or older than the catalogue, the Loja is asked to write it and what it wrote
/// is delivered too.
pub fn start(deliver: impl Fn(Loaded) + 'static) {
    glib::spawn_future_local(async move {
        let (loaded, stale) = gio::spawn_blocking(|| (read(), loja_index::is_stale(&loja_index::path(), &loja_index::catalogue_dir())))
            .await
            .unwrap_or_default();
        if let Some(loaded) = loaded {
            deliver(loaded);
        }
        if !stale {
            return;
        }
        let worked = gio::spawn_blocking(|| loja_index::write_again(&loja_index::path(), &loja_index::catalogue_dir(), "koema-loja")).await;
        if worked.is_ok_and(|worked| worked) {
            if let Ok(Some(loaded)) = gio::spawn_blocking(read).await {
                deliver(loaded);
            }
        }
    });
}

/// The ids of the apps installed on this machine, whatever the Menu shows of them.
pub fn installed_keys() -> std::collections::HashSet<String> {
    gio::AppInfo::all().iter().filter_map(|info| info.id()).map(|id| loja_index::key(&id).to_owned()).collect()
}

/// One row of the group, made once and filled again for each search: building widgets is the
/// dear part, and the Menu's keys must not wait for it.
pub struct Slot {
    pub row: gtk::ListBoxRow,
    icon: gtk::Image,
    name: gtk::Label,
    summary: gtk::Label,
    install: gtk::Button,
    /// The app the row shows now; what its button opens.
    id: std::rc::Rc<std::cell::RefCell<String>>,
}

impl Slot {
    /// An empty row; `open` gets the app's id when "Instalar" is pressed.
    pub fn new(open: impl Fn(&str) + 'static) -> Self {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.add_css_class("start-menu-result");
        let icon = gtk::Image::from_icon_name("application-x-executable");
        icon.set_pixel_size(ICON);
        content.append(&icon);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.set_valign(gtk::Align::Center);
        text.set_hexpand(true);
        let label = |class: &str| {
            let label = gtk::Label::new(None);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_xalign(0.0);
            label.add_css_class(class);
            label
        };
        let (name, summary) = (label("start-menu-result-name"), label("start-menu-result-description"));
        text.append(&name);
        text.append(&summary);
        content.append(&text);
        // the button is for the pointer and the screen reader; the keyboard uses the row (Enter)
        let install = gtk::Button::with_label(&gettext("Instalar"));
        install.add_css_class("start-menu-install");
        install.set_valign(gtk::Align::Center);
        install.set_focusable(false);
        let id = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let shown = id.clone();
        install.connect_clicked(move |_| open(&shown.borrow()));
        content.append(&install);
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        row.set_visible(false);
        Self { row, icon, name, summary, install, id }
    }

    /// Shows `record` in the row: its icon (`picture`, already read and decoded, else the theme's),
    /// name and what it is.
    pub fn fill(&self, record: &Record, picture: Option<&gdk::Texture>) {
        *self.id.borrow_mut() = record.id.clone();
        match (picture, record.icon_name.as_str()) {
            (Some(picture), _) => self.icon.set_paintable(Some(picture)),
            (None, name) if !name.is_empty() => self.icon.set_icon_name(Some(name)),
            _ => self.icon.set_icon_name(Some("application-x-executable")),
        }
        self.name.set_label(&record.name);
        self.summary.set_label(&record.summary);
        self.summary.set_visible(!record.summary.is_empty());
        self.install.update_property(&[gtk::accessible::Property::Description(&gettext("Instalar {}").replace("{}", &record.name))]);
        self.row.update_property(&[gtk::accessible::Property::Label(&gettext("{}, na Loja").replace("{}", &record.name))]);
        self.row.set_visible(true);
    }

    pub fn hide(&self) {
        self.row.set_visible(false);
    }
}

/// The apps of the group with their icons: the file in the catalogue's folder, read and decoded
/// here, on the thread that searched, never on the main loop.
pub fn with_icons(found: Vec<Record>, catalogue: &Path) -> Vec<(Record, Option<gdk::Texture>)> {
    found
        .into_iter()
        .map(|record| {
            let file = Some(&record.icon).filter(|icon| !icon.is_empty() && loja_index::valid_icon(icon)).map(|icon| catalogue.join(icon));
            let picture = file.filter(|file| file.is_file()).and_then(|file| gdk::Texture::from_filename(file).ok());
            (record, picture)
        })
        .collect()
}
