//! The window: the sidebar (Início, the categories, Instalados and, at the bottom, Configurações),
//! the search on top, and the page of the route the person is on. The catalogue is read in a
//! thread, so the window opens at once and fills when it is read; what PackageKit says of the
//! installed packages comes in beside it. Every page is built from the models of the library;
//! nothing here decides what the catalogue says.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_config::appearance::{Accessibility, Appearance, ColorScheme, Motion};
use koema_loja::{
    CATEGORIES,
    catalog::{self, App},
    install::{Protection, hold_pkg, system_files},
    packagekit::{self, Package},
    queue::Queue,
    search::Index,
};

use crate::icons::Textures;

/// Narrower than this, the sidebar keeps only its icons (the Painel's measure).
pub const NARROW: i32 = 800;

/// What the person is looking at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Category(&'static str),
    Results(String),
    /// By the AppStream id.
    App(String),
    Installed,
    /// The page of the AppImages, only with the Fonte on.
    AppImages,
    /// The Fila: what is in line and what ended.
    Queue,
    /// A package with no entry in the catalogue, by its name.
    Package(String),
    /// A package of the AUR, by its name.
    Aur(String),
    Settings,
}

/// The catalogue as the thread read it.
pub struct Loaded {
    pub apps: Vec<App>,
    pub index: Index,
}

pub enum Catalog {
    Loading,
    Ready(Rc<Loaded>),
    Missing,
    Unreadable(String),
}

/// What PackageKit said of the installed packages, by name.
pub enum Packages {
    Loading,
    Ready(HashMap<String, Package>),
    Absent,
    Failed(String),
}

/// Where the files the Loja reads outside its own are (a test points them at its own).
#[derive(Clone)]
pub struct Paths {
    pub catalog: PathBuf,
    pub pacman_conf: PathBuf,
    pub modules: PathBuf,
}

pub struct Loja {
    pub window: gtk::ApplicationWindow,
    /// The Fila belongs to the application, and goes on with the window closed.
    pub queue: Queue,
    /// What PackageKit says makes the system work (and so is never removed).
    pub protection: RefCell<Protection>,
    pub protection_failed: Cell<bool>,
    paths: Paths,
    /// What a page keeps up to date as the Fila changes; each says whether it is still alive.
    pub(crate) watchers: RefCell<Vec<Box<dyn Fn() -> bool>>>,
    /// The badges of the page shown, by package.
    pub(crate) marks: RefCell<Vec<(String, glib::WeakRef<gtk::Label>)>>,
    pub(crate) bottom_routes: RefCell<Vec<Route>>,
    /// The card over the page, when one asks something.
    pub(crate) sheets: crate::sheet::Shared,
    /// The ratings, the reviews being asked for, what is typed and voted.
    pub(crate) odrs: crate::reviews_page::Shared,
    pub(crate) queue_row: RefCell<Option<gtk::Label>>,
    /// The Flatpak Fonte: whether it is on, what Flatpak says, the joined catalogue.
    pub flatpak: crate::flatpak_ui::FlatpakUi,
    reading: Cell<bool>,
    read_again: Cell<bool>,
    changes: RefCell<Option<packagekit::Changes>>,
    pub config_dir: PathBuf,
    pub pk: packagekit::Client,
    pub textures: Rc<Textures>,
    /// What the pages read: the catalogue without what the account's Controle parental hides.
    pub catalog: RefCell<Catalog>,
    /// The whole catalogue, for what stays in Instalados and for telling a hidden app from a
    /// missing one.
    pub(crate) all: RefCell<Option<Rc<Loaded>>>,
    /// The number of the last filtering: an older one that ends later is dropped.
    pub(crate) filtering: Cell<u64>,
    /// What arrived (a start with arguments) before the Controle parental answered.
    pub(crate) held_args: RefCell<Vec<Vec<String>>>,
    pub packages: RefCell<Packages>,
    pub search: gtk::SearchEntry,
    /// What the page of the route is put in.
    pub holder: gtk::Box,
    provider: gtk::CssProvider,
    look: Cell<Option<(ColorScheme, Accessibility, Motion)>>,
    sidebar: gtk::Box,
    nav: gtk::ListBox,
    pub(crate) bottom: gtk::ListBox,
    /// The route of each row of `nav`.
    nav_routes: RefCell<Vec<Route>>,
    narrow: Cell<bool>,
    pub(crate) route: RefCell<Route>,
    history: RefCell<Vec<Route>>,
    /// Cancelled when the page is left: what it asked for on the way stops.
    pub page: RefCell<gio::Cancellable>,
    /// Set while the code, and not the person, changes the search or the sidebar.
    updating: Cell<bool>,
}

/// The Portuguese name of a category and its icon.
pub fn category_name(id: &str) -> String {
    match id {
        "AudioVideo" => gettext("Áudio e vídeo"),
        "Development" => gettext("Programação"),
        "Education" => gettext("Educação"),
        "Game" => gettext("Jogos"),
        "Graphics" => gettext("Imagens e desenho"),
        "Network" => gettext("Internet"),
        "Office" => gettext("Escritório"),
        "Science" => gettext("Ciência"),
        "System" => gettext("Sistema"),
        _ => gettext("Utilitários"),
    }
}

fn category_icon(id: &str) -> &'static str {
    match id {
        "AudioVideo" => "applications-multimedia-symbolic",
        "Development" => "applications-engineering-symbolic",
        "Education" => "accessories-dictionary-symbolic",
        "Game" => "applications-games-symbolic",
        "Graphics" => "applications-graphics-symbolic",
        "Network" => "network-workgroup-symbolic",
        "Office" => "x-office-document-symbolic",
        "Science" => "applications-science-symbolic",
        "System" => "applications-system-symbolic",
        _ => "applications-utilities-symbolic",
    }
}

impl Loja {
    pub fn open(app: &gtk::Application, paths: Paths, pk: packagekit::Client, queue: Queue) {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title(gettext("Loja"))
            .icon_name(koema_loja::APP_ID)
            .default_width(1280)
            .default_height(800)
            .build();
        window.add_css_class("koema-painel");
        window.add_css_class("koema-loja");
        // the title at the left, as the Painel's and the Moldura's
        let title = gtk::Label::builder().label(gettext("Loja")).css_classes(["title"]).build();
        let titlebar = gtk::HeaderBar::new();
        titlebar.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
        titlebar.pack_start(&title);
        window.set_titlebar(Some(&titlebar));
        let provider = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(&window),
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_theme_name(Some("Default"));
            settings.set_gtk_decoration_layout(Some(":minimize,maximize,close"));
        }
        let loja = Rc::new(Self {
            window,
            queue,
            protection: RefCell::default(),
            protection_failed: Cell::new(false),
            paths: paths.clone(),
            watchers: RefCell::default(),
            marks: RefCell::default(),
            bottom_routes: RefCell::new(vec![Route::Settings]),
            sheets: Default::default(),
            odrs: Default::default(),
            queue_row: RefCell::new(None),
            flatpak: Default::default(),
            reading: Cell::new(false),
            read_again: Cell::new(false),
            changes: RefCell::new(None),
            config_dir: koema_config::dir(),
            pk,
            textures: Rc::default(),
            catalog: RefCell::new(Catalog::Loading),
            all: RefCell::default(),
            filtering: Cell::new(0),
            held_args: RefCell::default(),
            packages: RefCell::new(Packages::Loading),
            search: gtk::SearchEntry::builder().placeholder_text(gettext("Buscar aplicativos")).build(),
            holder: gtk::Box::new(gtk::Orientation::Vertical, 0),
            provider,
            look: Cell::new(None),
            sidebar: gtk::Box::new(gtk::Orientation::Vertical, 8),
            nav: gtk::ListBox::new(),
            bottom: gtk::ListBox::new(),
            nav_routes: RefCell::default(),
            narrow: Cell::new(false),
            route: RefCell::new(Route::Home),
            history: RefCell::default(),
            page: RefCell::new(gio::Cancellable::new()),
            updating: Cell::new(false),
        });
        loja.build();
        crate::appimages::register(&loja);
        loja.reload_look();
        loja.watch_look();
        loja.show(Route::Home);
        loja.window.present();
        // the old screenshots of the cache go, away from the window's loop
        let _ = gio::spawn_blocking(crate::shots::prune);
        // the limits of the account: nothing is shown until they have been read, and a change
        // while the window is open is followed
        let weak = Rc::downgrade(&loja);
        koema_shell::accounts::parental::on_change(move || {
            if let Some(loja) = weak.upgrade() {
                loja.parental_changed();
            }
        });
        loja.flatpak_init();
        // read beside the catalogue, so that the cards come with their stars instead of growing later
        loja.ensure_ratings();
        loja.read_catalog(paths.catalog);
        loja.read_packages();
        loja.watch_queue_and_packagekit();
        // the Loja lives as long as its window; its handlers hold it weakly
        loja.window.clone().connect_destroy(move |_| {
            let _ = &loja;
        });
    }

    fn build(self: &Rc<Self>) {
        self.sidebar.add_css_class("sidebar");
        self.nav.add_css_class("sidebar-pages");
        self.bottom.add_css_class("sidebar-pages");
        for list in [&self.nav, &self.bottom] {
            // no selection of GTK's: it would choose a section as the keyboard merely passes by; the
            // section shown is marked by `current`
            list.set_selection_mode(gtk::SelectionMode::None);
            list.set_activate_on_single_click(true);
        }
        self.nav.update_property(&[gtk::accessible::Property::Label(&gettext("Seções da Loja"))]);
        self.bottom.append(&Self::nav_row("preferences-system-symbolic", &gettext("Configurações")));
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&self.nav)
            .build();
        self.sidebar.append(&scrolled);
        self.sidebar.append(&self.bottom);
        self.build_nav();
        // the categories are a group of their own, under a quiet title; folded, a thin divider
        let weak = Rc::downgrade(self);
        self.nav.set_header_func(move |row, before| {
            let Some(loja) = weak.upgrade() else { return };
            let category = |at: i32| matches!(loja.nav_routes.borrow().get(at as usize), Some(Route::Category(_)));
            let first = category(row.index()) && before.is_none_or(|before| !category(before.index()));
            let header: Option<gtk::Widget> = match (first, loja.narrow.get()) {
                (false, _) => None,
                (true, true) => {
                    let line = gtk::Separator::new(gtk::Orientation::Horizontal);
                    line.add_css_class("hairline");
                    line.set_margin_start(8);
                    line.set_margin_end(8);
                    Some(line.upcast())
                }
                (true, false) => {
                    let label = gtk::Label::builder().label(gettext("Categorias")).xalign(0.0).build();
                    label.add_css_class("sidebar-group");
                    Some(label.upcast())
                }
            };
            row.set_header(header.as_ref());
        });
        for (list, bottom) in [(&self.nav, false), (&self.bottom, true)] {
            let weak = Rc::downgrade(self);
            let choose = move |row: &gtk::ListBoxRow| {
                let Some(loja) = weak.upgrade() else { return };
                let routes = match bottom {
                    true => loja.bottom_routes.borrow(),
                    false => loja.nav_routes.borrow(),
                };
                let Some(route) = routes.get(row.index() as usize).cloned() else {
                    return;
                };
                drop(routes);
                loja.go_top(route);
            };
            list.connect_row_activated(move |_, row| choose(row));
        }

        // the search: the results while there is text, the page before when it goes
        self.search.add_css_class("loja-search");
        self.search
            .update_property(&[gtk::accessible::Property::Label(&gettext("Buscar aplicativos"))]);
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |entry| {
            let Some(loja) = weak.upgrade() else { return };
            if loja.updating.get() {
                return;
            }
            let text = entry.text().trim().to_owned();
            let in_results = matches!(*loja.route.borrow(), Route::Results(_));
            match (text.is_empty(), in_results) {
                (false, true) => loja.show(Route::Results(text)),
                (false, false) => loja.go(Route::Results(text)),
                (true, true) => loja.back(),
                (true, false) => {}
            }
        });
        // Esc in the search: empties it, and when it is empty goes back
        let weak = Rc::downgrade(self);
        self.search.connect_stop_search(move |entry| {
            let Some(loja) = weak.upgrade() else { return };
            match entry.text().is_empty() {
                true => loja.back(),
                false => entry.set_text(""),
            }
        });
        // Down from the search goes to the first of what it found
        let down = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        down.connect_key_pressed(move |_, key, _, _| match key {
            gdk::Key::Down => match weak.upgrade() {
                Some(loja) if loja.holder.child_focus(gtk::DirectionType::TabForward) => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            },
            _ => glib::Propagation::Proceed,
        });
        self.search.add_controller(down);

        // Ctrl+F reaches the search from anywhere; Esc and Alt+Left go back
        let keys = gtk::ShortcutController::new();
        keys.set_scope(gtk::ShortcutScope::Managed);
        let weak = Rc::downgrade(self);
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control>f"),
            Some(gtk::CallbackAction::new(move |_, _| match weak.upgrade() {
                Some(loja) => {
                    loja.search.grab_focus();
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            })),
        ));
        let weak = Rc::downgrade(self);
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape|<Alt>Left"),
            Some(gtk::CallbackAction::new(move |_, _| match weak.upgrade() {
                Some(loja) => {
                    loja.back();
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            })),
        ));
        self.window.add_controller(keys);

        // Tab leaves a list of the sidebar in one step (GTK's walks it row by row): the sections,
        // then Configurações, then the search and the page
        for (list, bottom) in [(&self.nav, false), (&self.bottom, true)] {
            let tab = gtk::EventControllerKey::new();
            tab.set_propagation_phase(gtk::PropagationPhase::Capture);
            let weak = Rc::downgrade(self);
            tab.connect_key_pressed(move |_, key, _, state| {
                let back = match key {
                    gdk::Key::Tab => state.contains(gdk::ModifierType::SHIFT_MASK),
                    gdk::Key::ISO_Left_Tab => true,
                    _ => return glib::Propagation::Proceed,
                };
                let Some(loja) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let moved = match (bottom, back) {
                    (false, false) => loja.bottom.row_at_index(0).is_some_and(|row| row.grab_focus()),
                    (true, false) => loja.search.grab_focus(),
                    (true, true) => loja
                        .nav_current()
                        .is_some_and(|row| row.grab_focus()),
                    (false, true) => false,
                };
                match moved {
                    true => glib::Propagation::Stop,
                    false => glib::Propagation::Proceed,
                }
            });
            list.add_controller(tab);
        }

        // the arrows go from section to section and show each, as the Painel's sidebar does
        let arrows = gtk::EventControllerKey::new();
        arrows.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        arrows.connect_key_pressed(move |_, key, _, _| {
            let Some(loja) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let focused = loja.nav.focus_child().and_downcast::<gtk::ListBoxRow>().map(|row| row.index());
            let rows = loja.nav_routes.borrow().len() as i32;
            let to = match (key, focused) {
                (gdk::Key::Down, Some(at)) => (at + 1).min(rows - 1),
                (gdk::Key::Up, Some(at)) => (at - 1).max(0),
                (gdk::Key::Home, Some(_)) => 0,
                (gdk::Key::End, Some(_)) => rows - 1,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(row) = loja.nav.row_at_index(to) {
                row.grab_focus();
                let route = loja.nav_routes.borrow()[to as usize].clone();
                loja.go_top(route);
            }
            glib::Propagation::Stop
        });
        self.nav.add_controller(arrows);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.add_css_class("content");
        content.set_hexpand(true);
        self.holder.set_vexpand(true);
        // the search in the same column as the pages: the same left edge at every width
        content.append(&koema_painel::layout::Clamp::new(&self.search, crate::views::WIDE + 2 * koema_painel::layout::MARGIN));
        content.append(&self.holder);
        let layout = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        layout.append(&self.sidebar);
        layout.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        layout.append(&content);
        // the cards (`sheet`) are laid over the page
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&layout));
        *self.sheets.overlay.borrow_mut() = Some(overlay.clone());
        self.window.set_child(Some(&overlay));

        // the window's width, maximised or tiled too
        self.window.connect_realize({
            let weak = Rc::downgrade(self);
            move |window| {
                let surface = window.surface().expect("a realised window has a surface");
                let weak = weak.clone();
                surface.connect_layout(move |_, width, _| {
                    let Some(loja) = weak.upgrade() else { return };
                    if loja.narrow.get() != (width < NARROW) {
                        glib::idle_add_local_once(move || loja.set_narrow(width < NARROW));
                    }
                });
            }
        });
    }

    fn nav_row(icon: &str, name: &str) -> gtk::ListBoxRow {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.append(&koema_painel::layout::icon(icon));
        row.append(&gtk::Label::new(Some(name)));
        let row = gtk::ListBoxRow::builder().child(&row).tooltip_text(name).build();
        row.update_property(&[gtk::accessible::Property::Label(name)]);
        row
    }

    /// The sidebar's rows: Início, the categories that have apps, Instalados.
    pub fn build_nav(&self) {
        while let Some(row) = self.nav.first_child() {
            self.nav.remove(&row);
        }
        let mut routes = vec![Route::Home, Route::Installed];
        self.nav.append(&Self::nav_row("go-home-symbolic", &gettext("Início")));
        self.nav.append(&Self::nav_row("view-list-symbolic", &gettext("Instalados")));
        if self.appimages_on() {
            self.nav.append(&Self::nav_row("application-x-executable-symbolic", &gettext("AppImages")));
            routes.push(Route::AppImages);
        }
        if let Catalog::Ready(loaded) = &*self.catalog.borrow() {
            for category in CATEGORIES {
                if loaded.apps.iter().any(|app| koema_loja::in_category(app, category)) {
                    self.nav.append(&Self::nav_row(category_icon(category), &category_name(category)));
                    routes.push(Route::Category(category));
                }
            }
        }
        *self.nav_routes.borrow_mut() = routes;
        self.nav.invalidate_headers();
        self.set_narrow_labels();
        self.sync_nav();
    }

    /// The row of the route shown is the current one: marked for the eye and for the screen reader.
    pub(crate) fn sync_nav(&self) {
        let route = self.route.borrow().clone();
        let routes = self.nav_routes.borrow().clone();
        let mark = |list: &gtk::ListBox, current: Option<usize>| {
            let mut at = 0;
            let mut row = list.first_child();
            while let Some(widget) = row {
                if let Ok(item) = widget.clone().downcast::<gtk::ListBoxRow>() {
                    let on = current == Some(at);
                    match on {
                        true => item.add_css_class("current"),
                        false => item.remove_css_class("current"),
                    }
                    item.update_state(&[gtk::accessible::State::Selected(Some(on))]);
                    at += 1;
                }
                row = widget.next_sibling();
            }
        };
        // an app or the results are under no row of the sidebar
        mark(&self.nav, routes.iter().position(|r| *r == route));
        mark(&self.bottom, self.bottom_routes.borrow().iter().position(|r| *r == route));
    }

    /// The row of the section shown, or the first.
    fn nav_current(&self) -> Option<gtk::ListBoxRow> {
        let route = self.route.borrow().clone();
        let at = self.nav_routes.borrow().iter().position(|r| *r == route).unwrap_or(0);
        self.nav.row_at_index(at as i32)
    }

    pub(crate) fn set_narrow_labels(&self) {
        for list in [&self.nav, &self.bottom] {
            let mut row = list.first_child();
            while let Some(widget) = row {
                // the icon stays; the words and the count after it go when the sidebar folds
                let mut part = widget.first_child().and_then(|row| row.first_child()).and_then(|icon| icon.next_sibling());
                while let Some(label) = part {
                    label.set_visible(!self.narrow.get());
                    part = label.next_sibling();
                }
                row = widget.next_sibling();
            }
        }
    }

    /// The sidebar with its icons only.
    fn set_narrow(&self, narrow: bool) {
        if self.narrow.replace(narrow) == narrow {
            return;
        }
        self.set_narrow_labels();
        self.nav.invalidate_headers();
        match narrow {
            true => self.sidebar.add_css_class("narrow"),
            false => self.sidebar.remove_css_class("narrow"),
        }
    }

    /// Whether there is a page to go back to.
    pub fn has_way_back(&self) -> bool {
        !self.history.borrow().is_empty()
    }

    pub fn set_search(&self, text: &str) {
        self.updating.set(true);
        self.search.set_text(text);
        self.updating.set(false);
    }

    /// Goes to `route`, the one shown now kept for the way back.
    pub fn go(self: &Rc<Self>, route: Route) {
        let before = self.route.borrow().clone();
        if before == route {
            return;
        }
        self.history.borrow_mut().push(before);
        self.show(route);
    }

    /// Goes to a section of the sidebar: a new start, whose way back is the Início.
    pub(crate) fn go_top(self: &Rc<Self>, route: Route) {
        if *self.route.borrow() == route {
            return;
        }
        self.history.borrow_mut().clear();
        self.set_search("");
        self.show(route);
    }

    /// Back to the page before; from the first, to the Início.
    pub fn back(self: &Rc<Self>) {
        let popped = self.history.borrow_mut().pop();
        let route = match popped {
            Some(route) => route,
            None if *self.route.borrow() == Route::Home => return,
            None => Route::Home,
        };
        // the results go with the text that found them
        match &route {
            Route::Results(text) => self.set_search(text),
            _ => self.set_search(""),
        }
        self.show(route);
    }

    /// Shows the page of `route` in place of the one shown.
    pub fn show(self: &Rc<Self>, route: Route) {
        // what the page before asked for stops
        self.page.replace(gio::Cancellable::new()).cancel();
        self.watchers.borrow_mut().clear();
        self.marks.borrow_mut().clear();
        *self.route.borrow_mut() = route.clone();
        self.keep_reviews_for(&route);
        self.sync_nav();
        while let Some(child) = self.holder.first_child() {
            self.holder.remove(&child);
        }
        let page = match &route {
            Route::Settings => self.settings_page(),
            _ => match self.catalog_notice() {
                Some(notice) => notice,
                None => match &route {
                    Route::Home => self.home_page(),
                    Route::Category(category) => self.category_page(category),
                    Route::Results(text) => self.results_page(text),
                    Route::Aur(_) | Route::AppImages if !koema_loja::policy::outside_sources_allowed() => self.hidden_page(),
                    Route::App(id) if self.is_hidden(id) => self.hidden_page(),
                    Route::App(id) => self.app_page(id),
                    Route::Installed => self.installed_page(),
                    Route::AppImages => self.appimages_page(),
                    Route::Queue => self.queue_page(),
                    Route::Package(name) if self.package_hidden(name) => self.hidden_page(),
                    Route::Package(name) => self.package_page(name),
                    Route::Aur(name) => self.aur_page(name),
                    Route::Settings => unreachable!(),
                },
            },
        };
        self.holder.append(&page);
        crate::memory::after_leaving_a_page();
    }

    /// The page again, as the catalogue or PackageKit now say.
    pub fn refresh(self: &Rc<Self>) {
        let route = self.route.borrow().clone();
        // the page of an AUR package holds what the person is reading: only its buttons follow
        if matches!(route, Route::Aur(_)) {
            return self.queue_changed();
        }
        self.show(route);
    }

    /// The catalogue as this account may see it.
    pub fn loaded(&self) -> Option<Rc<Loaded>> {
        match &*self.catalog.borrow() {
            Catalog::Ready(loaded) => Some(loaded.clone()),
            _ => None,
        }
    }

    /// The whole catalogue, hidden apps too: only what is installed and the check that an app is
    /// hidden (never its name or summary) read it. `None` while the account's limits are unknown.
    pub fn loaded_all(&self) -> Option<Rc<Loaded>> {
        match (&*self.catalog.borrow(), koema_loja::policy::ready()) {
            (Catalog::Ready(_), true) => self.all.borrow().clone(),
            _ => None,
        }
    }

    /// Whether the app `id` is in the catalogue and this account may not see it.
    pub fn is_hidden(&self, id: &str) -> bool {
        let (Some(all), Some(seen)) = (self.loaded_all(), self.loaded()) else { return false };
        all.apps.iter().any(|app| app.id == id) && !seen.apps.iter().any(|app| app.id == id)
    }

    /// Whether the package `name` is of an app this account may not see, or has no entry in the
    /// catalogue (no rating) and the account may not see what has none.
    pub fn package_hidden(&self, name: &str) -> bool {
        let (Some(all), Some(seen)) = (self.loaded_all(), self.loaded()) else { return false };
        match all.apps.iter().any(|app| app.package == name) {
            true => !seen.apps.iter().any(|app| app.package == name),
            false => !koema_loja::policy::shows_unrated(),
        }
    }

    /// Makes what the pages read from the whole catalogue and the account's limits. `hold` is a
    /// change of the limits (or the first catalogue): everything is built again, and until the
    /// view is made the page waits; without it (the catalogue was joined with Flathub's) the page
    /// stays as it is unless what it would say changed. Until the limits have been read, nothing
    /// is shown.
    pub(crate) fn filter_catalog(self: &Rc<Self>, hold: bool) {
        let Some(all) = self.all.borrow().clone() else {
            // no catalogue to filter (missing, or not read yet): the sections and the page still
            // follow the limits
            if hold {
                self.build_nav();
                self.refresh();
            }
            return;
        };
        let number = self.filtering.get() + 1;
        self.filtering.set(number);
        let wait = |loja: &Rc<Self>| {
            *loja.catalog.borrow_mut() = Catalog::Loading;
            loja.build_nav();
            loja.refresh();
        };
        if !koema_loja::policy::ready() {
            return wait(self);
        }
        let control = koema_loja::policy::control();
        if !control.controlled() {
            return self.put_catalog(all, hold);
        }
        if hold {
            wait(self);
        }
        // made away from the main loop, as the catalogue was read
        let apps = all.apps.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let made = gio::spawn_blocking(move || {
                let apps: Vec<App> = apps.into_iter().filter(|app| koema_loja::policy::shows(&control, app)).collect();
                let index = Index::new(&apps);
                Loaded { apps, index }
            })
            .await;
            let (Some(loja), Ok(made)) = (weak.upgrade(), made) else { return };
            // a newer answer of the limits came meanwhile: it is the one that counts
            if loja.filtering.get() == number {
                loja.put_catalog(Rc::new(made), hold);
            }
        });
    }

    /// Puts `loaded` where the pages read the catalogue.
    fn put_catalog(self: &Rc<Self>, loaded: Rc<Loaded>, hold: bool) {
        if hold {
            *self.catalog.borrow_mut() = Catalog::Ready(loaded);
            self.build_nav();
            self.refresh();
            return;
        }
        self.show_catalog(loaded);
    }

    /// The Controle parental of the account answered, or changed.
    fn parental_changed(self: &Rc<Self>) {
        self.filter_catalog(true);
        // the sources that come from outside are gone from what is shown, and the page with them
        if matches!(*self.route.borrow(), Route::AppImages | Route::Aur(_)) && !koema_loja::policy::outside_sources_allowed() {
            self.go_top(Route::Home);
        }
        for args in std::mem::take(&mut *self.held_args.borrow_mut()) {
            if koema_loja::policy::ready() {
                self.deliver(&args);
            } else {
                self.held_args.borrow_mut().push(args);
            }
        }
    }

    /// The page of what this account may not see: it says so and says nothing of the app.
    fn hidden_page(&self) -> gtk::Widget {
        crate::views::status(
            "changes-prevent-symbolic",
            &gettext("Esta conta não pode ver este aplicativo"),
            &gettext("Quem administra o computador escolheu o que esta conta pode ver na Loja."),
        )
    }

    /// Reads the catalogue away from the main loop; the window shows that it is loading.
    fn read_catalog(self: &Rc<Self>, dir: PathBuf) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let languages = catalog::session_languages();
            let read = gio::spawn_blocking(move || {
                catalog::read(&dir, &languages).map(|catalog| {
                    let index = Index::new(&catalog.apps);
                    (catalog.apps, index)
                })
            })
            .await;
            let Some(loja) = weak.upgrade() else { return };
            match read {
                Ok(Ok((apps, index))) => {
                    let loaded = Rc::new(Loaded { apps, index });
                    *loja.flatpak.repos.borrow_mut() = Some(loaded.clone());
                    // what the account may see is made from it (and held back until it is known)
                    *loja.all.borrow_mut() = Some(loaded);
                    loja.filter_catalog(true);
                }
                Ok(Err(catalog::Error::Missing)) => {
                    *loja.catalog.borrow_mut() = Catalog::Missing;
                    loja.build_nav();
                    loja.refresh();
                }
                Ok(Err(catalog::Error::Unreadable(why))) => {
                    eprintln!("koema-loja: {} {why}", gettext("não consegui ler o catálogo:"));
                    *loja.catalog.borrow_mut() = Catalog::Unreadable(why);
                    loja.build_nav();
                    loja.refresh();
                }
                Err(_) => {
                    *loja.catalog.borrow_mut() = Catalog::Unreadable(String::new());
                    loja.build_nav();
                    loja.refresh();
                }
            }
            // with the Fonte on, the rest comes when it is read, and the window does not jump
            loja.flatpak_load(true);
        });
    }

    /// Asks PackageKit which packages are installed, beside the catalogue, and which of them make
    /// the system work. A page shows again only when the answer is not what it showed.
    pub fn read_packages(self: &Rc<Self>) {
        if self.reading.replace(true) {
            self.read_again.set(true);
            return;
        }
        let (weak, pk) = (Rc::downgrade(self), self.pk.clone());
        glib::spawn_future_local(async move {
            let said = pk.installed().await;
            let Some(loja) = weak.upgrade() else { return };
            let next = match said {
                Ok(packages) => Packages::Ready(packages.into_iter().map(|p| (p.name.clone(), p)).collect()),
                Err(packagekit::Failure::Absent) => Packages::Absent,
                Err(packagekit::Failure::Failed(why)) => {
                    eprintln!("koema-loja: {} {why}", gettext("o serviço de pacotes deu um erro:"));
                    Packages::Failed(why)
                }
            };
            if let Packages::Ready(installed) = &next {
                let conf = std::fs::read_to_string(&loja.paths.pacman_conf).ok();
                let (hold, files) = (hold_pkg(conf.as_deref()), system_files(&loja.paths.modules));
                match pk.protection(installed, &hold, &files).await {
                    Ok(protection) => {
                        *loja.protection.borrow_mut() = protection;
                        loja.protection_failed.set(false);
                    }
                    Err(_) => loja.protection_failed.set(true),
                }
            }
            let same = match (&*loja.packages.borrow(), &next) {
                (Packages::Ready(before), Packages::Ready(now)) => before == now,
                (Packages::Absent, Packages::Absent) | (Packages::Failed(_), Packages::Failed(_)) => true,
                _ => false,
            };
            *loja.packages.borrow_mut() = next;
            loja.reading.set(false);
            if !same || !loja.protection_known() {
                loja.refresh();
            }
            if loja.read_again.replace(false) {
                loja.read_packages();
            }
        });
    }

    fn protection_known(&self) -> bool {
        !matches!(&*self.packages.borrow(), Packages::Ready(_)) || self.protection.borrow().can_remove("").is_some()
    }

    /// What the Fila and PackageKit say changes what the pages show: the badges, the row of the
    /// Fila in the sidebar, the lists of packages.
    fn watch_queue_and_packagekit(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.queue.watch(move || {
            if let Some(loja) = weak.upgrade() {
                loja.queue_changed();
            }
        });
        // a task that ended changed the packages
        let weak = Rc::downgrade(self);
        self.queue.on_end(move |_| {
            if let Some(loja) = weak.upgrade() {
                loja.read_packages();
            }
        });
        // what other programs do to the packages is read too; the Fila's own work is not read twice
        let weak = Rc::downgrade(self);
        *self.changes.borrow_mut() = self.pk.changes(move || {
            if let Some(loja) = weak.upgrade() {
                loja.read_packages();
            }
        });
        self.sync_queue_row();
    }

    pub(crate) fn queue_changed(self: &Rc<Self>) {
        self.update_marks();
        self.sync_queue_row();
        // a watcher never changes the page itself (that is `idle_add_local_once`'s)
        let list = std::mem::take(&mut *self.watchers.borrow_mut());
        let kept: Vec<_> = list.into_iter().filter(|watcher| watcher()).collect();
        self.watchers.borrow_mut().splice(0..0, kept);
    }

    /// A page asks to be told when the Fila changes, for as long as it is shown.
    pub fn watch_page(&self, watcher: impl Fn() -> bool + 'static) {
        self.watchers.borrow_mut().push(Box::new(watcher));
    }

    /// The installed package called `name`, if PackageKit says there is one.
    pub fn installed_name(&self, name: &str) -> Option<Package> {
        match &*self.packages.borrow() {
            Packages::Ready(packages) => packages.get(name).cloned(),
            _ => None,
        }
    }

    /// The installed package of `app`, if PackageKit says there is one.
    pub fn installed_package(&self, app: &App) -> Option<Package> {
        match &*self.packages.borrow() {
            Packages::Ready(packages) => packages.get(&app.package).cloned(),
            _ => None,
        }
    }

    /// Reads the look the files say (claro or escuro, alto contraste, the text's scale, the speed
    /// of the movement) and puts it on the window.
    fn reload_look(&self) {
        let scheme = koema_config::shell::chosen_color_scheme(&self.config_dir);
        let in_force = Appearance {
            accessibility: self.look.get().map(|l| l.1).unwrap_or_default(),
            motion: self.look.get().map(|l| l.2).unwrap_or_default(),
            ..Appearance::default()
        };
        let appearance = koema_config::load(&self.config_dir, &in_force).config;
        let look = (scheme, appearance.accessibility, appearance.motion);
        if self.look.replace(Some(look)) == Some(look) {
            return;
        }
        let (scheme, accessibility, motion) = look;
        let own = koema_shell::accessibility::scale_motion(
            &koema_shell::accessibility::scale_text(include_str!("loja.css"), accessibility.text_scale),
            motion.speed,
        );
        self.provider
            .load_from_string(&(koema_painel::css_in(scheme, &accessibility, &motion) + &own));
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_interface_color_scheme(match scheme {
                ColorScheme::Light => gtk::InterfaceColorScheme::Light,
                ColorScheme::Dark => gtk::InterfaceColorScheme::Dark,
            });
            koema_shell::accessibility::apply_to_gtk_with(&settings, &accessibility, &motion);
        }
    }

    /// The look follows the files while the window is open.
    fn watch_look(self: &Rc<Self>) {
        let dir = gio::File::for_path(&self.config_dir);
        let Ok(monitor) = dir.monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) else {
            return;
        };
        let weak = Rc::downgrade(self);
        monitor.connect_changed(move |_, file, _, _| {
            let named = |name: &str| file.basename().is_some_and(|b| b.to_string_lossy().starts_with(name));
            if let Some(loja) = weak.upgrade()
                && (named("shell.toml") || named("appearance.toml"))
            {
                loja.reload_look();
            }
        });
        // as long as the window
        let monitor = RefCell::new(Some(monitor));
        self.window.connect_destroy(move |_| {
            monitor.take();
        });
    }
}
