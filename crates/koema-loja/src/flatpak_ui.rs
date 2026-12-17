//! The Flatpak Fonte in the window: whether it is on (`store.toml`, followed while the window is
//! open), what Flatpak says is installed, the joined catalogue read off the main thread, the daily
//! refresh and the requests that go to the Fila. With the Fonte off nothing here asks anything of
//! Flatpak or of the network.
//!
//! What the person is looking at does not jump when the rest of the catalogue arrives: the page is
//! built again only if what it would show is different, and then it keeps its scroll.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::store::Store;
use koema_flatpak::{Error, State};
use koema_loja::{
    catalog::{self, App, Catalog as Apps},
    featured,
    flatpak_source::{self as source, Installation, Job},
    install::Kind,
    join::join,
    queue::{Icon, Spec},
    search::Index,
    stats,
};

use crate::loja::{Catalog, Loaded, Loja, Route};

/// What Flatpak said of the installation.
pub enum Flat {
    /// Not asked: the Fonte is off.
    Off,
    Loading,
    Ready(Rc<State>),
    Failed,
}

pub struct FlatpakUi {
    pub installation: Installation,
    /// The Fonte is on in `store.toml`.
    pub on: Cell<bool>,
    pub state: RefCell<Flat>,
    /// The catalogue of the repositories alone, as it was read.
    pub repos: RefCell<Option<Rc<Loaded>>>,
    /// The source the person chose on the page of each card, by the card's id.
    pub chosen: RefCell<HashMap<String, usize>>,
    /// The ids of the most installed apps of Flathub, from the day's list.
    pub popular: RefCell<Option<Vec<String>>>,
    /// The apps that stayed installed when the Fonte was turned off, to ask about.
    pub left: RefCell<Vec<(String, String, String)>>,
    /// The live session of the image shows and does not install.
    pub live: bool,
    reading: Cell<bool>,
    /// 0 nothing, 1 the state once more, 2 the state and the catalogue once more.
    read_again: Cell<u8>,
    asked_popular: Cell<bool>,
    refreshed: Cell<bool>,
    /// Cancelled with the window: what runs for it stops.
    pub stop: gio::Cancellable,
    monitor: RefCell<Option<gio::FileMonitor>>,
}

impl Default for FlatpakUi {
    fn default() -> Self {
        Self {
            installation: Installation::system(),
            on: Cell::new(false),
            state: RefCell::new(Flat::Off),
            repos: RefCell::default(),
            chosen: RefCell::default(),
            popular: RefCell::default(),
            left: RefCell::default(),
            live: koema_painel::atualizacoes::live_session(),
            reading: Cell::new(false),
            read_again: Cell::new(0),
            asked_popular: Cell::new(false),
            refreshed: Cell::new(false),
            stop: gio::Cancellable::new(),
            monitor: RefCell::default(),
        }
    }
}

/// What reading Flatpak's side gave.
struct Read {
    state: Result<State, Error>,
    joined: Option<(Vec<App>, Index)>,
    /// The catalogue is older than a day and the machine has one: ask for a new one.
    refresh: bool,
}

/// The first widget under `root` called `name`.
fn named(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = named(&widget, name) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

impl Loja {
    /// Starts following the Fonte: `store.toml`, and the end of Flatpak's tasks.
    pub fn flatpak_init(self: &Rc<Self>) {
        let store = koema_config::load(&self.config_dir, &Store::default()).config;
        self.flatpak.on.set(store.flatpak);
        let weak = Rc::downgrade(self);
        self.queue.on_end(move |task| {
            if let Some(loja) = weak.upgrade()
                && source::is_key(&task.key)
            {
                loja.flatpak_load(false);
                loja.store_changed();
            }
        });
        let file = gio::File::for_path(&self.config_dir);
        if let Ok(monitor) = file.monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
            let weak = Rc::downgrade(self);
            monitor.connect_changed(move |_, file, _, _| {
                if let Some(loja) = weak.upgrade()
                    && file.basename().is_some_and(|name| name.to_string_lossy().starts_with(Store::FILE_NAME))
                {
                    loja.store_changed();
                }
            });
            *self.flatpak.monitor.borrow_mut() = Some(monitor);
        }
        let stop = self.flatpak.stop.clone();
        self.window.connect_destroy(move |_| stop.cancel());
    }

    pub fn flatpak_on(&self) -> bool {
        self.flatpak.on.get()
    }

    /// `store.toml` changed: a Fonte turned on or off, by this window or by anybody.
    pub fn store_changed(self: &Rc<Self>) {
        let store = koema_config::load(&self.config_dir, &Store::default()).config;
        if self.flatpak.on.replace(store.flatpak) == store.flatpak {
            return;
        }
        if store.flatpak {
            self.flatpak.left.borrow_mut().clear();
            self.flatpak_load(true);
        } else {
            self.flatpak_turned_off();
        }
        if matches!(*self.route.borrow(), Route::Settings) {
            self.refresh_in_place();
        }
    }

    /// The Fonte went off: the repositories' catalogue alone, and what stays installed is told.
    fn flatpak_turned_off(self: &Rc<Self>) {
        let apps: Vec<_> = match &*self.flatpak.state.borrow() {
            Flat::Ready(state) => state
                .installed
                .iter()
                .filter(|app| app.kind == koema_flatpak::Kind::App)
                .map(|app| (app.id.clone(), app.branch.clone(), app.name.clone()))
                .collect(),
            _ => Vec::new(),
        };
        *self.flatpak.left.borrow_mut() = apps;
        *self.flatpak.state.borrow_mut() = Flat::Off;
        *self.flatpak.popular.borrow_mut() = None;
        self.flatpak.chosen.borrow_mut().clear();
        let repos = self.flatpak.repos.borrow().clone();
        match repos {
            Some(repos) => self.apply_catalog(repos),
            None => {
                *self.catalog.borrow_mut() = Catalog::Missing;
                self.build_nav();
                self.refresh_in_place();
            }
        }
    }

    /// Whether Flatpak says some branch of the app `id` is installed.
    pub fn flatpak_has(&self, id: &str) -> bool {
        match &*self.flatpak.state.borrow() {
            Flat::Ready(state) => state.installed.iter().any(|app| app.kind == koema_flatpak::Kind::App && app.id == id),
            _ => false,
        }
    }

    /// Reads what Flatpak says (and, with `with_catalogue`, the catalogue of Flathub joined to the
    /// repositories') away from the main loop; the window shows the repositories meanwhile.
    pub fn flatpak_load(self: &Rc<Self>, with_catalogue: bool) {
        if !self.flatpak.on.get() {
            return;
        }
        if self.flatpak.reading.replace(true) {
            self.flatpak.read_again.set(self.flatpak.read_again.get().max(if with_catalogue { 2 } else { 1 }));
            return;
        }
        if matches!(*self.flatpak.state.borrow(), Flat::Off) {
            *self.flatpak.state.borrow_mut() = Flat::Loading;
        }
        let repos: Vec<App> = match with_catalogue {
            true => self.flatpak.repos.borrow().as_ref().map(|loaded| loaded.apps.clone()).unwrap_or_default(),
            false => Vec::new(),
        };
        let (installation, cancel) = (self.flatpak.installation.clone(), self.flatpak.stop.clone());
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let read = gio::spawn_blocking(move || {
                let state = installation.flatpak.state(&cancel);
                let mut joined = None;
                let refresh = with_catalogue && state.as_ref().is_ok_and(source::flathub_ready) && source::refresh_is_due();
                if with_catalogue
                    && let Ok(state) = &state
                    && source::flathub_ready(state)
                    && let Some(dir) = source::catalogue_dir(state)
                    && dir.join("appstream.xml.gz").is_file()
                {
                    if let Ok(flatpak) = catalog::read_flatpak(&dir, &catalog::session_languages()) {
                        let apps = join(Apps { apps: repos }, flatpak).catalog.apps;
                        let index = Index::new(&apps);
                        joined = Some((apps, index));
                    }
                }
                Read { state, joined, refresh }
            })
            .await;
            let Some(loja) = weak.upgrade() else { return };
            loja.flatpak.reading.set(false);
            if !loja.flatpak.on.get() {
                return;
            }
            let Ok(read) = read else { return };
            *loja.flatpak.state.borrow_mut() = match read.state {
                Ok(state) => Flat::Ready(Rc::new(state)),
                Err(error) => {
                    eprintln!("koema-loja: {} {error:?}", gettextrs::gettext("o Flatpak disse:"));
                    Flat::Failed
                }
            };
            if let Some((apps, index)) = read.joined {
                loja.apply_catalog(Rc::new(Loaded { apps, index }));
            }
            loja.flatpak_state_changed();
            if with_catalogue {
                loja.ask_popular();
            }
            if read.refresh && !loja.flatpak.refreshed.replace(true) {
                loja.refresh_flathub_in_background();
            }
            match loja.flatpak.read_again.replace(0) {
                2 => loja.flatpak_load(true),
                1 => loja.flatpak_load(false),
                _ => {}
            }
        });
    }

    /// What Flatpak says changed: the badges and buttons follow, and a list that shows it is built again.
    fn flatpak_state_changed(self: &Rc<Self>) {
        self.queue_changed();
        let failed = matches!(*self.flatpak.state.borrow(), Flat::Failed);
        if matches!(*self.route.borrow(), Route::Installed | Route::Settings) || (failed && matches!(*self.route.borrow(), Route::App(_))) {
            self.refresh_in_place();
        }
    }

    /// Asks Flathub for a newer catalogue when ours is older than a day, never in the way: the
    /// window already shows what it has, and offline nothing changes.
    fn refresh_flathub_in_background(self: &Rc<Self>) {
        let (flatpak, cancel) = (self.flatpak.installation.flatpak.clone(), self.flatpak.stop.clone());
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let said = gio::spawn_blocking(move || flatpak.refresh_catalogue(koema_flatpak::flathub::NAME, &cancel)).await;
            let Some(loja) = weak.upgrade() else { return };
            if let Ok(Ok(catalogue)) = said {
                source::touch_stamp();
                if catalogue.changed {
                    loja.flatpak_load(true);
                }
            }
        });
    }

    /// The day's list of the most installed apps: from the cache when it is fresh, else asked once.
    fn ask_popular(self: &Rc<Self>) {
        if self.flatpak.asked_popular.replace(true) {
            return;
        }
        let (cache, cancel) = (glib::user_cache_dir().join("koema-loja"), self.flatpak.stop.clone());
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let said = gio::spawn_blocking(move || {
                let stats = source::stats();
                stats.popular(&cache, 24, &cancel).ok().or_else(|| stats::popular_cached(&cache))
            })
            .await;
            let Some(loja) = weak.upgrade() else { return };
            if let Ok(Some(ids)) = said
                && loja.flatpak.on.get()
            {
                let before = loja.view_signature();
                *loja.flatpak.popular.borrow_mut() = Some(ids);
                if loja.view_signature() != before {
                    loja.refresh_in_place();
                }
            }
        });
    }

    // the catalogue ------------------------------------------------------------------------

    /// The catalogue joined with Flathub's arrived: the pages read it as the account may see it, and
    /// build again only what it changes.
    pub fn apply_catalog(self: &Rc<Self>, whole: Rc<Loaded>) {
        *self.all.borrow_mut() = Some(whole);
        self.filter_catalog(false);
    }

    /// Puts `loaded` (what the account may see of it) where the window reads the catalogue, and
    /// builds again only what it changes.
    pub(crate) fn show_catalog(self: &Rc<Self>, loaded: Rc<Loaded>) {
        let before = self.view_signature();
        let categories = |loaded: Option<Rc<Loaded>>| -> Vec<bool> {
            let apps = loaded.map(|loaded| loaded.apps.iter().flat_map(|app| app.categories.clone()).collect::<std::collections::HashSet<_>>());
            koema_loja::CATEGORIES.iter().map(|c| apps.as_ref().is_some_and(|set| set.contains(*c))).collect()
        };
        let had = categories(self.loaded());
        *self.catalog.borrow_mut() = Catalog::Ready(loaded.clone());
        if had != categories(Some(loaded)) {
            self.build_nav();
        }
        if self.view_signature() != before {
            self.refresh_in_place();
        }
    }

    /// What the page shown would say of the catalogue: when it is the same after a change, the
    /// page is left as it is.
    fn view_signature(&self) -> String {
        let Some(loaded) = self.loaded() else { return "none".to_owned() };
        let sources = |at: usize| format!("{}:{}", loaded.apps[at].id, loaded.apps[at].sources.len());
        match self.route.borrow().clone() {
            Route::Home => {
                let list = koema_loja::destaques_list();
                let mut ids: Vec<String> = featured(&loaded.apps, &list, &|app: &App| self.is_installed(app), 3).into_iter().map(sources).collect();
                for category in koema_loja::CATEGORIES {
                    ids.extend(koema_loja::in_row(&loaded.apps, &list, category).into_iter().take(6).map(sources));
                }
                ids.extend(self.popular_picks(&loaded).into_iter().map(sources));
                ids.join(",")
            }
            Route::Category(category) => (0..loaded.apps.len()).filter(|&at| koema_loja::in_category(&loaded.apps[at], category)).map(sources).collect::<Vec<_>>().join(","),
            Route::Results(text) => loaded.index.search(&text).iter().take(50).map(|hit| sources(hit.app)).collect::<Vec<_>>().join(","),
            Route::App(id) => loaded.apps.iter().position(|app| app.id == id).map(sources).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// The page again, with the scroll it had.
    pub fn refresh_in_place(self: &Rc<Self>) {
        let scrolled = self.holder.first_child().and_downcast::<gtk::ScrolledWindow>();
        let value = scrolled.as_ref().map(|page| page.vadjustment().value()).unwrap_or(0.0);
        // the card the keyboard is on (a card's widget is named by its id) gets it back
        let mut focused = gtk::prelude::RootExt::focus(&self.window);
        let card = loop {
            match focused {
                Some(widget) if widget.is::<gtk::FlowBoxChild>() || widget.is::<gtk::ListBoxRow>() => break Some(widget.widget_name().to_string()),
                Some(widget) => focused = widget.parent(),
                None => break None,
            }
        };
        self.refresh();
        if let Some(name) = card.filter(|name| !name.is_empty() && !name.starts_with("Gtk")) {
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(loja) = weak.upgrade() {
                    named(loja.holder.upcast_ref(), &name).map(|widget| widget.grab_focus());
                }
            });
        }
        if value > 0.0
            && let Some(page) = self.holder.first_child().and_downcast::<gtk::ScrolledWindow>()
        {
            let adjustment = page.vadjustment();
            let done: Rc<Cell<Option<glib::SignalHandlerId>>> = Rc::default();
            let handler = adjustment.connect_upper_notify({
                let done = done.clone();
                move |adjustment| {
                    if adjustment.upper() - adjustment.page_size() >= value {
                        adjustment.set_value(value);
                        if let Some(id) = done.take() {
                            adjustment.disconnect(id);
                        }
                    }
                }
            });
            done.set(Some(handler));
        }
    }

    // what Flatpak says --------------------------------------------------------------------

    /// Whether the app `id` is installed, of whatever branch: `None` until Flatpak has said.
    pub fn flatpak_installed(&self, id: &str) -> Option<bool> {
        match &*self.flatpak.state.borrow() {
            Flat::Ready(state) => Some(source::installed_any(state, id).is_some()),
            _ => None,
        }
    }

    /// The branch the installed app `id` has, if it is installed.
    pub fn flatpak_installed_branch(&self, id: &str) -> Option<String> {
        match &*self.flatpak.state.borrow() {
            Flat::Ready(state) => source::installed_any(state, id).map(|app| app.branch.clone()),
            _ => None,
        }
    }

    /// Whether any source of the card has the app installed.
    pub fn is_installed(&self, app: &App) -> bool {
        self.installed_package(app).is_some()
            || (self.flatpak_on()
                && app.sources.iter().filter_map(|s| s.bundle.as_ref()).any(|bundle| self.flatpak_installed(&bundle.id) == Some(true)))
    }

    /// Puts the installing or the removing of a Flatpak in the Fila, under its own key.
    pub fn request_flatpak(self: &Rc<Self>, kind: Kind, id: &str, branch: &str, title: &str, icon: Icon) {
        let job = Job { id: id.to_owned(), branch: branch.to_owned(), title: title.to_owned() };
        let installation = self.flatpak.installation.clone();
        self.queue.add(Spec {
            title: title.to_owned(),
            icon,
            source: source::source_name(),
            key: source::key(id),
            removing: kind == Kind::Remove,
            from: koema_loja::queue::Origin::Flatpak,
            run: match kind {
                Kind::Install => source::install(installation, job),
                Kind::Remove => source::remove(installation, job),
            },
        });
    }
}
