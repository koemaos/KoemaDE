//! The window: the sidebar with the search and the pages, and every page's cards and preview of
//! the bar, built from the models in the library by the kind of their control. Nothing here
//! decides what an option shows: a new page needs no code here.

mod island;
mod xkb;

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
    time::Duration,
};

mod shortcuts;
mod tiling;

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_config::{
    appearance::{Accessibility, Appearance, ColorScheme},
    koemawm::{Koemawm, LAYOUTS},
    shell::Clock,
    toml_edit::{Array, Item, value},
};
use koema_painel::{
    App, Control, Lead, Page, Preview, Setting, ThemeChoice, change, css_with, pages, pages_named, search,
    slider_stop,
};
use koema_shell::{
    clock,
    theme::{self, BUILTIN, StartSymbol, Tema},
    zones,
};

/// Narrower than this, the sidebar keeps only its icons.
const NARROW: i32 = 720;
/// The widest a card's texts are, in characters: a FlowBox lines its children up by their natural
/// width, and a wrapping label's is its whole text on one line, which would leave one card a line.
const CARD_CHARS: i32 = 20;
/// How long an option found or led to stays highlighted.
const HIGHLIGHT: Duration = Duration::from_secs(2);
const RESULTS: &str = "results";

pub struct Painel {
    dir: PathBuf,
    /// The system's bus, which the pages of the Sistema group read their services from; `None`
    /// on a machine without one.
    system_bus: Option<gio::DBusConnection>,
    window: gtk::ApplicationWindow,
    provider: gtk::CssProvider,
    scheme: Cell<Option<ColorScheme>>,
    accessibility: Cell<Accessibility>,
    pages: RefCell<Vec<Page>>,
    /// Each page's cards, in its options' order.
    cards: RefCell<Vec<Vec<Card>>>,
    /// Each page's preview of the bar, if it has one.
    previews: RefCell<Vec<Option<Bar>>>,
    /// Each page's preview of the Tiling, if it has one.
    samples: RefCell<Vec<Option<tiling::Sample>>>,
    /// Whether `layouts/` was there when the files were last watched.
    layouts_watched: Cell<bool>,
    sidebar: gtk::Box,
    list: gtk::ListBox,
    content: gtk::Box,
    stack: gtk::Stack,
    search: gtk::SearchEntry,
    results: gtk::ListBox,
    nothing: gtk::Label,
    /// The (page, option) of each result, in the list's order.
    /// The pages found by their name, then the options found.
    found: RefCell<Vec<(usize, Option<usize>)>>,
    narrow: Cell<bool>,
    /// Set while the widgets are given the files' values, which their handlers must not write.
    updating: Cell<bool>,
    reload_pending: Cell<bool>,
    unanswered: koema_painel::query::Unanswered,
    monitors: RefCell<Vec<gio::FileMonitor>>,
}

impl Painel {
    pub fn open(app: &gtk::Application, dir: PathBuf, system_bus: Option<gio::DBusConnection>) {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title(gettext("Painel de Configurações"))
            .icon_name("preferences-system")
            .default_width(960)
            .default_height(680)
            .build();
        window.add_css_class("koema-painel");
        let provider = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &WidgetExt::display(&window),
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        if let Some(settings) = gtk::Settings::default() {
            // GTK's own theme under the palette, whatever theme the desktop has
            settings.set_gtk_theme_name(Some("Default"));
        }
        let painel = Rc::new(Painel {
            dir,
            system_bus,
            window,
            provider,
            scheme: Cell::new(None),
            accessibility: Cell::default(),
            pages: RefCell::default(),
            cards: RefCell::default(),
            previews: RefCell::default(),
            samples: RefCell::default(),
            layouts_watched: Cell::new(false),
            sidebar: gtk::Box::new(gtk::Orientation::Vertical, 8),
            list: gtk::ListBox::new(),
            content: gtk::Box::new(gtk::Orientation::Vertical, 0),
            stack: gtk::Stack::builder()
                .transition_type(gtk::StackTransitionType::Crossfade)
                .transition_duration(150)
                .hexpand(true)
                .vexpand(true)
                .build(),
            search: gtk::SearchEntry::builder()
                .placeholder_text(gettext("Buscar uma opção"))
                .build(),
            results: gtk::ListBox::new(),
            nothing: gtk::Label::new(Some(&gettext("Nenhuma opção encontrada"))),
            found: RefCell::default(),
            narrow: Cell::new(false),
            updating: Cell::new(false),
            reload_pending: Cell::new(false),
            unanswered: Default::default(),
            monitors: RefCell::default(),
        });
        // `--pagina`, from this start or from a later one handed to this Painel
        let show = gio::SimpleAction::new("show-page", Some(glib::VariantTy::STRING));
        show.connect_activate(glib::clone!(
            #[weak]
            painel,
            move |_, page| {
                if let Some(id) = page.and_then(|page| page.get::<String>()) {
                    painel.show_page(&id);
                }
            }
        ));
        app.add_action(&show);
        painel.build();
        painel.reload();
        painel.watch();
        painel.window.present();
        // the Painel lives as long as its window; its handlers hold it weakly
        painel.window.clone().connect_destroy(move |_| {
            let _ = &painel;
        });
    }

    fn build(self: &Rc<Self>) {
        let pages = pages(&self.dir);

        self.sidebar.add_css_class("sidebar");
        self.search
            .update_property(&[gtk::accessible::Property::Label(&gettext("Buscar uma opção"))]);
        self.sidebar.append(&self.search);
        self.list.add_css_class("sidebar-pages");
        for page in &pages {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.append(&icon(page.icon));
            row.append(&gtk::Label::new(Some(&page.name)));
            let row = gtk::ListBoxRow::builder()
                .child(&row)
                .tooltip_text(&page.name)
                .build();
            row.update_property(&[gtk::accessible::Property::Label(&page.name)]);
            self.list.append(&row);
        }
        let weak = Rc::downgrade(self);
        self.list.set_header_func(move |row, before| {
            let Some(painel) = weak.upgrade() else { return };
            let pages = painel.pages.borrow();
            let group = |row: &gtk::ListBoxRow| pages.get(row.index() as usize).map(|p| p.group.clone());
            let new_group = group(row).filter(|g| before.and_then(group).as_ref() != Some(g));
            row.set_header(
                new_group
                    .filter(|_| !painel.narrow.get())
                    .map(|group| {
                        let label = gtk::Label::builder().label(group).xalign(0.0).build();
                        label.add_css_class("sidebar-group");
                        label
                    })
                    .as_ref(),
            );
        });
        self.list.connect_row_selected(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |_, row| {
                if let Some(row) = row {
                    painel.choose_page(row);
                }
            }
        ));
        // Tab leaves the sidebar in one step, as anywhere else: GTK's list walks Tab row by row and
        // the row it lands on is chosen, so each Tab changed the page and the keyboard never
        // reached the chosen page (the arrows still go from page to page)
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                let back = match key {
                    gdk::Key::Tab => state.contains(gdk::ModifierType::SHIFT_MASK),
                    gdk::Key::ISO_Left_Tab => true,
                    _ => return glib::Propagation::Proceed,
                };
                // wide, the search is before the list; narrow, it is in the content, after it
                let moved = match (back, painel.narrow.get()) {
                    (true, false) => painel.search.grab_focus(),
                    (true, true) => painel.content.child_focus(gtk::DirectionType::TabBackward),
                    (false, _) => painel.content.child_focus(gtk::DirectionType::TabForward),
                };
                match moved {
                    true => glib::Propagation::Stop,
                    false => glib::Propagation::Proceed,
                }
            }
        ));
        self.list.add_controller(keys);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&self.list)
            .build();
        self.sidebar.append(&scrolled);

        let mut cards = Vec::new();
        let mut previews = Vec::new();
        let mut samples = Vec::new();
        for (p, page) in pages.iter().enumerate() {
            let column = gtk::Box::new(gtk::Orientation::Vertical, 16);
            column.add_css_class("page");
            let title = gtk::Label::builder().label(&page.name).xalign(0.0).build();
            title.add_css_class("page-title");
            column.append(&title);
            let preview = page.preview.as_ref().map(|_| Bar::preview());
            if let Some(preview) = &preview {
                column.append(&preview.root);
            }
            previews.push(preview);
            let sample = page.tiling.as_ref().map(|_| tiling::Sample::new());
            if let Some(sample) = &sample {
                column.append(&sample.root);
            }
            samples.push(sample);
            let new_flow = || {
                gtk::FlowBox::builder()
                    .selection_mode(gtk::SelectionMode::None)
                    // two cards a line when both fit at their natural width (see CARD_CHARS)
                    .max_children_per_line(2)
                    .column_spacing(12)
                    .row_spacing(12)
                    .valign(gtk::Align::Start)
                    .build()
            };
            let mut flow = new_flow();
            let mut page_cards = Vec::new();
            for (s, setting) in page.settings.iter().enumerate() {
                if let Some(section) = &setting.section {
                    column.append(&flow);
                    flow = new_flow();
                    let title = gtk::Label::builder().label(section).xalign(0.0).build();
                    title.add_css_class("section-title");
                    column.append(&title);
                }
                let card = Card::new(self, p, s, setting);
                if is_list(&setting.control) {
                    // a list: the page's width, above the other cards
                    column.append(&card.root);
                } else {
                    // Tab goes straight to the card's controls; as high as its content, not as
                    // its row's tallest card
                    let child = gtk::FlowBoxChild::builder()
                        .child(&card.root)
                        .focusable(false)
                        .valign(gtk::Align::Start)
                        .build();
                    flow.append(&child);
                }
                page_cards.push(card);
            }
            column.append(&flow);
            if page.id == koema_painel::monitors::ID {
                crate::monitors_view::attach(&column, &self.window, &self.dir);
            }
            if page.id == koema_painel::network::ID {
                crate::network_view::attach(&column, self.system_bus.as_ref());
            }
            if page.id == koema_painel::bluetooth::ID {
                crate::bluetooth_view::attach(&column, self.system_bus.as_ref());
            }
            if page.id == koema_painel::impressoras::ID {
                crate::impressoras_view::attach(&column, self.system_bus.as_ref());
            }
            if page.id == koema_painel::som::ID {
                crate::som_view::attach(&column);
            }
            if page.id == koema_painel::energia::ID {
                let suspend = (page.settings.iter().zip(&page_cards))
                    .find(|(setting, _)| koema_painel::energia::is_suspend(setting))
                    .map(|(_, card)| card.root.clone().upcast());
                crate::energia_view::attach(&column, self.system_bus.as_ref(), suspend);
            }
            if page.id == koema_painel::usuarios::ID {
                crate::usuarios_view::attach(&column, self.system_bus.as_ref());
            }
            if page.id == koema_painel::atualizacoes::ID {
                crate::atualizacoes_view::attach(&column, self.system_bus.as_ref());
            }
            if page.id == koema_painel::aplicativos::ID {
                crate::aplicativos_view::attach(&column, &self.dir);
            }
            if page.id == koema_painel::sobre::ID {
                crate::sobre_view::attach(&column);
            }
            if page.id == koema_painel::datahora::ID {
                crate::datahora_view::attach(&column, self.system_bus.as_ref());
            }
            if page.id == koema_painel::idioma::ID {
                crate::idioma_view::attach(&column, self.system_bus.as_ref());
            }
            self.stack.add_named(&scrolled_page(&column), Some(page.id));
            cards.push(page_cards);
        }
        *self.cards.borrow_mut() = cards;
        *self.previews.borrow_mut() = previews;
        *self.samples.borrow_mut() = samples;
        *self.pages.borrow_mut() = pages;
        self.list.invalidate_headers();

        let column = gtk::Box::new(gtk::Orientation::Vertical, 16);
        column.add_css_class("page");
        let title = gtk::Label::builder()
            .label(gettext("Resultados da busca"))
            .xalign(0.0)
            .build();
        title.add_css_class("page-title");
        column.append(&title);
        self.results.add_css_class("results");
        column.append(&self.results);
        self.nothing.add_css_class("card-description");
        column.append(&self.nothing);
        self.stack.add_named(&scrolled_page(&column), Some(RESULTS));
        self.results.connect_row_activated(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |_, row| painel.go_to_result(row.index() as usize)
        ));
        // typed elsewhere, through the key capture: Enter goes to what it found too. At each key,
        // not after the search's delay, so an Enter typed at once never reaches another widget
        self.search.connect_changed(|search| {
            if !search.text().is_empty() && !search.has_focus() {
                search.grab_focus();
                // the text kept, not selected for the next key to replace
                search.set_position(-1);
            }
        });
        self.search.connect_search_changed(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |_| painel.show_results()
        ));
        // Enter goes to the first option found, also before the search caught up with typing
        self.search.connect_activate(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |_| {
                painel.show_results();
                painel.go_to_result(0);
            }
        ));
        self.search.connect_stop_search(|search| search.set_text(""));
        self.search.set_key_capture_widget(Some(&self.window));
        let find = gtk::ShortcutController::new();
        find.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control>f"),
            Some(gtk::CallbackAction::new(glib::clone!(
                #[weak(rename_to = painel)]
                self,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, _| {
                    painel.search.grab_focus();
                    glib::Propagation::Stop
                }
            ))),
        ));
        self.window.add_controller(find);

        self.content.add_css_class("content");
        self.content.append(&self.stack);
        let layout = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        layout.append(&self.sidebar);
        layout.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        layout.append(&self.content);
        self.window.set_child(Some(&layout));
        self.list.select_row(self.list.row_at_index(0).as_ref());

        // the window's width, maximised or tiled too; the sidebar's own does not count, so
        // folding it does not fold it back
        self.window.connect_realize(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |window| {
                let surface = window.surface().expect("a realised window has a surface");
                let weak = Rc::downgrade(&painel);
                surface.connect_layout(move |_, width, _| {
                    let Some(painel) = weak.upgrade() else { return };
                    if painel.narrow.get() != (width < NARROW) {
                        // not inside the layout that reports it
                        glib::idle_add_local_once(move || painel.set_narrow(width < NARROW));
                    }
                });
            }
        ));
    }

    /// Shows the page of the sidebar's `row`. A page chosen ends the search, which would come
    /// back at the next reload.
    fn choose_page(&self, row: &gtk::ListBoxRow) {
        let id = self.pages.borrow()[row.index() as usize].id;
        self.stack.set_visible_child_name(id);
        if !self.search.text().is_empty() {
            self.search.set_text("");
        }
    }

    /// Shows the page called `id` and brings the window forward; an id that is no page's is
    /// ignored.
    fn show_page(&self, id: &str) {
        let index = self.pages.borrow().iter().position(|page| page.id == id);
        let row = index.and_then(|index| self.list.row_at_index(index as i32));
        if let Some(row) = row {
            self.list.select_row(Some(&row));
            self.choose_page(&row);
        }
        self.window.present();
    }

    /// The sidebar with its icons only, and the search above the page.
    fn set_narrow(&self, narrow: bool) {
        if self.narrow.replace(narrow) == narrow {
            return;
        }
        let mut row = self.list.first_child();
        while let Some(widget) = row {
            if let Some(label) = widget
                .first_child()
                .and_then(|row| row.last_child())
                .and_downcast::<gtk::Label>()
            {
                label.set_visible(!narrow);
            }
            row = widget.next_sibling();
        }
        self.list.invalidate_headers();
        let (from, to) = match narrow {
            true => (&self.sidebar, &self.content),
            false => (&self.content, &self.sidebar),
        };
        // the text inside has the keyboard, never the search itself
        let focused = (self.search.state_flags()).contains(gtk::StateFlags::FOCUS_WITHIN);
        from.remove(&self.search);
        to.prepend(&self.search);
        if focused {
            self.search.grab_focus();
        }
        match narrow {
            true => self.sidebar.add_css_class("narrow"),
            false => self.sidebar.remove_css_class("narrow"),
        }
    }

    /// Reads the files again and shows what they say now: after every change, by the Painel or
    /// by hand.
    fn reload(self: &Rc<Self>) {
        self.reload_pending.set(false);
        let running = koema_painel::query::running();
        // koemaWM reads a change of the quality a moment after the Painel wrote it: asked again
        // until it has, for the level it puts in force
        let quality = koema_config::load(&self.dir, &Koemawm::default())
            .config
            .effects
            .quality;
        let answered =
            (running.as_ref()).is_some_and(|running| running.quality.is_none_or(|read| read == quality));
        let weak = Rc::downgrade(self);
        self.unanswered.ask_again(answered, move || {
            if let Some(painel) = weak.upgrade() {
                painel.reload();
            }
        });
        let pages = koema_painel::pages_with(&self.dir, running);
        self.updating.set(true);
        for (cards, page) in self.cards.borrow().iter().zip(&pages) {
            for (card, setting) in cards.iter().zip(&page.settings) {
                card.update(setting);
            }
        }
        for (bar, page) in self.previews.borrow().iter().zip(&pages) {
            if let (Some(bar), Some(preview)) = (bar, &page.preview) {
                bar.show(preview);
            }
        }
        for (sample, page) in self.samples.borrow().iter().zip(&pages) {
            if let (Some(sample), Some(tiling)) = (sample, &page.tiling) {
                sample.show(tiling);
            }
        }
        self.updating.set(false);
        *self.pages.borrow_mut() = pages;
        // a `layouts/` made or taken away since: its files are watched from now on, or no more
        if self.layouts_watched.get() != self.dir.join(LAYOUTS).is_dir() {
            self.watch();
        }
        // the results again only while they are what is shown
        if self.stack.visible_child_name().as_deref() == Some(RESULTS) {
            self.show_results();
        }
        // a file in error keeps the scheme shown, as the bar and the Moldura keep theirs
        let in_force = Appearance {
            color_scheme: self.scheme.get().unwrap_or_default(),
            ..Appearance::default()
        };
        let in_force = Appearance {
            accessibility: self.accessibility.get(),
            ..in_force
        };
        let loaded = koema_config::load(&self.dir, &in_force).config;
        let (scheme, accessibility) = (loaded.color_scheme, loaded.accessibility);
        if self.scheme.replace(Some(scheme)) != Some(scheme)
            || self.accessibility.replace(accessibility) != accessibility
        {
            self.provider.load_from_string(&css_with(scheme, &accessibility));
            if let Some(settings) = gtk::Settings::default() {
                settings.set_gtk_interface_color_scheme(match scheme {
                    ColorScheme::Light => gtk::InterfaceColorScheme::Light,
                    ColorScheme::Dark => gtk::InterfaceColorScheme::Dark,
                });
                koema_shell::accessibility::apply_to_gtk(&settings, &accessibility);
            }
        }
    }

    /// Watches every page's file, existing or not, and the folders of the Temas and of the
    /// Tiling's layouts, if they exist.
    // shortcut: a Tema chosen outside themes/, and a themes/ made by hand while the Painel is
    // open, are not watched (the Painel's own button watches the folder it makes); watch them if
    // it matters
    fn watch(self: &Rc<Self>) {
        self.layouts_watched.set(self.dir.join(LAYOUTS).is_dir());
        let mut files: Vec<_> = self
            .pages
            .borrow()
            .iter()
            .flat_map(|page| page.settings.iter().map(|s| self.dir.join(s.file)))
            .chain([self.dir.join(theme::THEMES_DIR), self.dir.join(LAYOUTS)])
            .flat_map(koema_config::watched)
            .collect();
        files.sort();
        files.dedup();
        let weak = Rc::downgrade(self);
        let monitors = files
            .into_iter()
            .filter_map(|file| {
                // a folder's monitor tells of the files in it
                let monitor = gio::File::for_path(file)
                    .monitor(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                    .ok()?;
                let weak = weak.clone();
                monitor.connect_changed(move |_, _, _, _| {
                    let Some(painel) = weak.upgrade() else { return };
                    if !painel.reload_pending.replace(true) {
                        let weak = weak.clone();
                        glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                            if let Some(painel) = weak.upgrade() {
                                painel.reload();
                            }
                        });
                    }
                });
                Some(monitor)
            })
            .collect();
        *self.monitors.borrow_mut() = monitors;
    }

    /// Writes an option's new value, or takes its key out with `None`, and shows the files as
    /// they are then.
    fn write(self: &Rc<Self>, page: usize, setting: usize, value: Option<Item>) {
        if self.updating.get() {
            return;
        }
        let result = change(&self.dir, &self.pages.borrow()[page].settings[setting], value);
        if let Err(error) = result {
            // shortcut: only logged; the reload below puts the control back, and an error in
            // the file dims it. A message on the card, if a write ever fails otherwise.
            eprintln!(
                "{} {error}",
                gettext("Painel de Configurações: a opção não foi gravada:")
            );
        }
        // shortcut: the file monitor reads the files again once the save settles, which shows
        // the same; the controls keep the keyboard through it (they are made again only when
        // what they show changes). Skip that reload by comparing the files if it is ever slow.
        self.reload();
    }

    fn show_results(&self) {
        let text = self.search.text();
        if text.is_empty() {
            if let Some(row) = self.list.selected_row() {
                let id = self.pages.borrow()[row.index() as usize].id;
                self.stack.set_visible_child_name(id);
            }
            return;
        }
        let pages = self.pages.borrow();
        let found: Vec<_> = (pages_named(&pages, &text).into_iter().map(|p| (p, None)))
            .chain(search(&pages, &text).into_iter().map(|(p, s)| (p, Some(s))))
            .collect();
        self.results.remove_all();
        for &(p, s) in &found {
            let page = &pages[p];
            let (title, about) = match s {
                Some(s) => (&page.settings[s].name, &page.settings[s].description),
                None => (&page.name, &page.group),
            };
            let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let name = gtk::Label::builder().label(title).xalign(0.0).build();
            name.add_css_class("card-name");
            let place = gtk::Label::builder()
                .label(match s {
                    Some(_) => format!("{} · {about}", page.name),
                    None => about.clone(),
                })
                .xalign(0.0)
                .wrap(true)
                .build();
            place.add_css_class("card-description");
            row.append(&name);
            row.append(&place);
            self.results.append(&row);
        }
        self.nothing.set_visible(found.is_empty());
        *self.found.borrow_mut() = found;
        self.stack.set_visible_child_name(RESULTS);
    }

    fn go_to_result(&self, index: usize) {
        let Some(&(page, setting)) = self.found.borrow().get(index) else {
            return;
        };
        self.search.set_text("");
        match setting {
            Some(setting) => self.go(page, setting),
            None => {
                self.list.select_row(self.list.row_at_index(page as i32).as_ref());
                self.stack.set_visible_child_name(self.pages.borrow()[page].id);
                // the page itself, not the stack: the results it is replacing can still be in
                // the stack's way, and would take the keyboard and lose it as they go
                if let Some(page) = self.stack.visible_child() {
                    page.child_focus(gtk::DirectionType::TabForward);
                }
            }
        }
    }

    /// Shows an option on its page, highlighted, with the keyboard on its control.
    fn go(&self, page: usize, setting: usize) {
        self.list.select_row(self.list.row_at_index(page as i32).as_ref());
        self.stack.set_visible_child_name(self.pages.borrow()[page].id);
        let cards = self.cards.borrow();
        let card = &cards[page][setting];
        card.root.add_css_class("highlighted");
        card.input.focus();
        bring_into_view_when_laid_out(&card.root);
        let root = card.root.downgrade();
        glib::timeout_add_local_once(HIGHLIGHT, move || {
            if let Some(root) = root.upgrade() {
                root.remove_css_class("highlighted");
            }
        });
    }

    fn follow(&self, lead: &Lead) {
        match lead {
            Lead::Setting { page, path } => {
                let pages = self.pages.borrow();
                let found = pages.iter().enumerate().find_map(|(p, pg)| {
                    let s = pg.settings.iter().position(|s| s.path == *path)?;
                    (pg.id == *page).then_some((p, s))
                });
                drop(pages);
                if let Some((p, s)) = found {
                    self.go(p, s);
                }
            }
            Lead::File(file) => open_file(&self.window, file),
        }
    }
}

/// Opens `file` in its default app, over `window`: the file in error, the Temas' folder.
pub(crate) fn open_file(window: &impl IsA<gtk::Window>, file: &std::path::Path) {
    gtk::FileLauncher::new(Some(&gio::File::for_path(file))).launch(
        Some(window),
        None::<&gio::Cancellable>,
        |result| {
            if let Err(error) = result {
                eprintln!(
                    "{} {error}",
                    gettext("Painel de Configurações: o arquivo não abriu:")
                );
            }
        },
    );
}

/// A control that is a list: its card takes the page's width, above the other cards.
fn is_list(control: &Control) -> bool {
    matches!(
        control,
        Control::Themes { .. }
            | Control::Apps(_)
            | Control::Commands { .. }
            | Control::Xkb(_)
            | Control::Rules(_)
            | Control::Island(_)
    )
}

/// `bring_into_view` once the page has been laid out: what was just shown or moved (a page shown for
/// the first time, a question that appeared) has no place yet, so the keyboard going to it does not
/// bring it into view.
pub(crate) fn bring_into_view_when_laid_out(card: &gtk::Box) {
    let frames = Cell::new(0);
    card.add_tick_callback(move |card, _| {
        frames.set(frames.get() + 1);
        if frames.get() < 2 {
            return glib::ControlFlow::Continue;
        }
        bring_into_view(card);
        glib::ControlFlow::Break
    });
}

/// Scrolls the page `card` is on, as little as needed, until the whole card shows.
fn bring_into_view(card: &gtk::Box) {
    let scrolled = card.ancestor(gtk::ScrolledWindow::static_type());
    let Some(scrolled) = scrolled.and_downcast::<gtk::ScrolledWindow>() else {
        return;
    };
    let Some(at) = card.compute_bounds(&scrolled) else {
        return;
    };
    let (top, bottom) = (f64::from(at.y()), f64::from(at.y() + at.height()));
    let room = f64::from(scrolled.height());
    let margin = 16.0;
    let adjustment = scrolled.vadjustment();
    if top < margin {
        adjustment.set_value(adjustment.value() + top - margin);
    } else if bottom > room - margin {
        adjustment.set_value(adjustment.value() + bottom - room + margin);
    }
}

fn scrolled_page(column: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(column)
        .build()
}

/// An option's card: icon, name and description, its control, the reset button, and why it is
/// dimmed with the way to undo that.
struct Card {
    root: gtk::Box,
    description: gtk::Label,
    input: Input,
    reset: gtk::Button,
    why: gtk::Label,
    lead: gtk::Button,
    /// Where `lead` goes.
    leads_to: Rc<RefCell<Option<Lead>>>,
}

impl Card {
    fn new(painel: &Rc<Painel>, page: usize, setting: usize, model: &Setting) -> Self {
        let weak = Rc::downgrade(painel);
        let write = Rc::new(move |value: Option<Item>| {
            if let Some(painel) = weak.upgrade() {
                painel.write(page, setting, value);
            }
        });
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.add_css_class("card");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let icon = icon(model.icon);
        icon.set_pixel_size(24);
        icon.set_valign(gtk::Align::Start);
        icon.add_css_class("card-icon");
        top.append(&icon);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        let name = gtk::Label::builder()
            .label(&model.name)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(CARD_CHARS)
            .build();
        name.add_css_class("card-name");
        let description = gtk::Label::builder()
            .label(&model.description)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(CARD_CHARS)
            .build();
        description.add_css_class("card-description");
        text.append(&name);
        text.append(&description);
        top.append(&text);
        let reset = gtk::Button::from_icon_name("edit-undo-symbolic");
        reset.add_css_class("flat");
        reset.set_valign(gtk::Align::Start);
        reset.set_tooltip_text(Some(&gettext("Voltar ao padrão")));
        reset.update_property(&[gtk::accessible::Property::Label(&format!(
            "{}: {}",
            gettext("Voltar ao padrão"),
            model.name
        ))]);
        let undo = write.clone();
        let (weak, keys) = (Rc::downgrade(painel), model.control.clone());
        // "Todos os atalhos" has its own button for it; the rules go out one by one, each by
        // its own button: this one would take them all out at a click
        reset.set_visible(!matches!(
            model.control,
            Control::ResetShortcuts { .. } | Control::Rules(_)
        ));
        reset.connect_clicked(move |_| match (&keys, weak.upgrade()) {
            // an action's default may be another's now: asked first, as the recorder asks
            (&Control::Keys { action, .. }, Some(painel)) => painel.reset_action(painel.mode(), action),
            // every one of the user's shortcuts at one click: asked first
            (Control::Commands { .. }, Some(painel)) => {
                let dialog = gtk::AlertDialog::builder()
                    .modal(true)
                    .message(gettext("Apagar todos os seus atalhos?"))
                    .detail(gettext(
                        "Os atalhos que rodam um comando voltam ao padrão, que é nenhum.",
                    ))
                    .buttons([gettext("Cancelar"), gettext("Apagar todos")])
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                let undo = undo.clone();
                dialog.choose(Some(&painel.window), None::<&gio::Cancellable>, move |chosen| {
                    if chosen == Ok(1) {
                        undo(None);
                    }
                });
            }
            // every bar at one click: asked first
            (Control::Island(_), Some(painel)) => {
                let dialog = gtk::AlertDialog::builder()
                    .modal(true)
                    .message(gettext("Voltar a Ilha ao padrão?"))
                    .detail(gettext(
                        "As barras saem do arquivo e volta a Ilha padrão: uma barra no topo de \
                         cada monitor.",
                    ))
                    .buttons([gettext("Cancelar"), gettext("Voltar ao padrão")])
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                let undo = undo.clone();
                dialog.choose(Some(&painel.window), None::<&gio::Cancellable>, move |chosen| {
                    if chosen == Ok(1) {
                        undo(None);
                    }
                });
            }
            _ => undo(None),
        });
        top.append(&reset);
        root.append(&top);

        let input = Input::new(painel, model, write);
        input
            .widget()
            .update_property(&[gtk::accessible::Property::Label(&model.name)]);
        let list = is_list(&model.control);
        input
            .widget()
            .set_halign(if list { gtk::Align::Fill } else { gtk::Align::Start });
        root.append(&input.widget());

        let why = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(CARD_CHARS)
            .visible(false)
            .build();
        why.add_css_class("card-why");
        root.append(&why);
        let lead = gtk::Button::builder()
            .halign(gtk::Align::Start)
            .visible(false)
            .build();
        let leads_to: Rc<RefCell<Option<Lead>>> = Rc::default();
        let weak = Rc::downgrade(painel);
        lead.connect_clicked(glib::clone!(
            #[strong]
            leads_to,
            move |_| {
                if let (Some(painel), Some(lead)) = (weak.upgrade(), leads_to.borrow().clone()) {
                    painel.follow(&lead);
                }
            }
        ));
        root.append(&lead);
        Card {
            root,
            description,
            input,
            reset,
            why,
            lead,
            leads_to,
        }
    }

    fn update(&self, model: &Setting) {
        self.description.set_label(&model.description);
        self.input.set(model);
        let dimmed = model.dimmed.as_ref();
        self.input.widget().set_sensitive(dimmed.is_none());
        self.reset.set_sensitive(model.resettable());
        match dimmed {
            Some(_) => self.root.add_css_class("dimmed"),
            None => self.root.remove_css_class("dimmed"),
        }
        // why it is dimmed, or else why the file's value is not the one shown
        let why = dimmed.map(|dimmed| dimmed.why.clone()).or_else(|| {
            (model.error.as_ref()).map(|error| format!("{} {error}", gettext("O valor no arquivo não vale:")))
        });
        self.why.set_visible(why.is_some());
        self.why.set_label(why.as_deref().unwrap_or_default());
        let lead = dimmed.and_then(|dimmed| dimmed.leads_to.clone());
        self.lead.set_visible(lead.is_some());
        if let Some(lead) = &lead {
            self.lead.set_label(&match lead {
                Lead::Setting { .. } => gettext("Ir até lá"),
                Lead::File(_) => gettext("Abrir o arquivo"),
            });
        }
        *self.leads_to.borrow_mut() = lead;
    }
}

/// A card's control, by the kind the model gives.
enum Input {
    Switch(gtk::Switch),
    Segmented(gtk::Box, Vec<(&'static str, gtk::ToggleButton)>),
    Choice(gtk::DropDown, Vec<&'static str>),
    /// With each row's value, as the list now has them.
    Names(gtk::DropDown, Rc<RefCell<Vec<String>>>),
    /// With each row's number of seconds, as the list now has them.
    Seconds(gtk::DropDown, Rc<RefCell<Vec<i64>>>),
    /// With its write waiting for a drag to settle.
    Slider(gtk::Scale, Pending),
    /// Its box, the button that chooses an image, and the one that leaves the colour alone.
    Image(gtk::Box, gtk::Button, gtk::Button),
    Color(gtk::ColorDialogButton),
    Themes(ThemeList),
    Apps(AppList),
    Xkb(xkb::XkbView),
    /// The Atalhos page's, in `view/shortcuts.rs`.
    Shortcuts(shortcuts::Input),
    /// The Ilha page's, in `view/island.rs`.
    Island(Rc<island::Input>),
    /// The Tiling page's rules, in `view/tiling.rs`.
    Rules(tiling::RuleList),
}

pub(crate) type Write = Rc<dyn Fn(Option<Item>)>;

impl Input {
    fn new(painel: &Rc<Painel>, model: &Setting, write: Write) -> Self {
        if let Some(input) = shortcuts::Input::new(painel, model, &write) {
            return Self::Shortcuts(input);
        }
        if let Control::Island(_) = &model.control {
            return Self::Island(island::Input::new(painel));
        }
        match &model.control {
            Control::Switch => {
                let switch = gtk::Switch::new();
                switch.connect_active_notify(move |switch| write(Some(value(switch.is_active()))));
                switch_keys(&switch);
                Self::Switch(switch)
            }
            Control::Segmented(choices) => {
                let group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                group.add_css_class("linked");
                group.add_css_class("segmented");
                let mut buttons: Vec<(&'static str, gtk::ToggleButton)> = Vec::new();
                for (choice, label) in choices {
                    let choice = *choice;
                    let button = gtk::ToggleButton::with_label(label);
                    if let Some((_, first)) = buttons.first() {
                        button.set_group(Some(first));
                    }
                    let write = write.clone();
                    button.connect_toggled(move |button| {
                        if button.is_active() {
                            write(Some(value(choice)));
                        }
                    });
                    group.append(&button);
                    buttons.push((choice, button));
                }
                // the arrows go from one choice to the next: GTK's own move by the arrows
                // leaves the group for the card beside it
                let keys = gtk::EventControllerKey::new();
                let choices: Vec<_> = buttons.iter().map(|(_, button)| button.clone()).collect();
                keys.connect_key_pressed(move |_, key, _, _| {
                    let step: isize = match key {
                        gtk::gdk::Key::Left => -1,
                        gtk::gdk::Key::Right => 1,
                        _ => return glib::Propagation::Proceed,
                    };
                    let Some(at) = choices.iter().position(|button| button.has_focus()) else {
                        return glib::Propagation::Proceed;
                    };
                    if let Some(next) = at.checked_add_signed(step).and_then(|i| choices.get(i)) {
                        next.grab_focus();
                    }
                    glib::Propagation::Stop
                });
                group.add_controller(keys);
                Self::Segmented(group, buttons)
            }
            Control::Choice(choices) => {
                let labels: Vec<&str> = choices.iter().map(|(_, label)| label.as_str()).collect();
                let values: Vec<&'static str> = choices.iter().map(|(choice, _)| *choice).collect();
                let list = gtk::DropDown::from_strings(&labels);
                let chosen = values.clone();
                list.connect_selected_notify(move |list| {
                    if let Some(choice) = chosen.get(list.selected() as usize) {
                        write(Some(value(*choice)));
                    }
                });
                Self::Choice(list, values)
            }
            Control::Names(_) => {
                let list = gtk::DropDown::from_strings(&[]);
                let values: Rc<RefCell<Vec<String>>> = Rc::default();
                let (chosen, weak) = (values.clone(), Rc::downgrade(painel));
                list.connect_selected_notify(move |list| {
                    // the file's value being shown, not a choice: the write below is too late
                    // for the Painel to tell
                    if weak.upgrade().is_none_or(|painel| painel.updating.get()) {
                        return;
                    }
                    let Some(choice) = chosen.borrow().get(list.selected() as usize).cloned() else {
                        return;
                    };
                    // once GTK is done choosing the row: what is written may change the list
                    // (a name the folder no longer has goes out of it), under the list's feet
                    let write = write.clone();
                    glib::idle_add_local_once(move || write(Some(value(choice))));
                });
                Self::Names(list, values)
            }
            Control::Seconds(_) => {
                let list = gtk::DropDown::from_strings(&[]);
                let values: Rc<RefCell<Vec<i64>>> = Rc::default();
                let (chosen, weak) = (values.clone(), Rc::downgrade(painel));
                list.connect_selected_notify(move |list| {
                    // the file's value being shown, not a choice
                    if weak.upgrade().is_none_or(|painel| painel.updating.get()) {
                        return;
                    }
                    if let Some(choice) = chosen.borrow().get(list.selected() as usize).copied() {
                        write(Some(value(choice)));
                    }
                });
                Self::Seconds(list, values)
            }
            &Control::Slider { min, max, step } => {
                let pending = Pending::default();
                let scale = slider(painel, (min, max, step), write, pending.clone());
                Self::Slider(scale, pending)
            }
            Control::Image => {
                let button = gtk::Button::new();
                let weak = Rc::downgrade(painel);
                let title = model.name.clone();
                let choose = write.clone();
                button.connect_clicked(move |_| choose_image(&weak, &title, choose.clone()));
                let colour = gtk::Button::with_label(&gettext("Usar só a cor"));
                colour.connect_clicked(move |_| write(Some(value(""))));
                let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                root.append(&button);
                root.append(&colour);
                Self::Image(root, button, colour)
            }
            Control::Color => {
                let dialog = gtk::ColorDialog::builder().with_alpha(false).build();
                let button = gtk::ColorDialogButton::new(Some(dialog));
                button.connect_rgba_notify(move |button| {
                    let rgba = button.rgba();
                    let channel = |c: f32| (c * 255.0).round() as u8;
                    write(Some(value(format!(
                        "#{:02x}{:02x}{:02x}",
                        channel(rgba.red()),
                        channel(rgba.green()),
                        channel(rgba.blue())
                    ))));
                });
                Self::Color(button)
            }
            Control::Themes { folder, .. } => {
                let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
                let rows = gtk::Box::new(gtk::Orientation::Vertical, 6);
                root.append(&rows);
                let open = gtk::Button::with_label(&gettext("Abrir a pasta dos Temas"));
                open.set_halign(gtk::Align::Start);
                let (weak, folder) = (Rc::downgrade(painel), folder.clone());
                open.connect_clicked(move |_| {
                    let Some(painel) = weak.upgrade() else { return };
                    // made on the first visit, and watched from then on
                    if !folder.exists() && std::fs::create_dir_all(&folder).is_ok() {
                        painel.watch();
                    }
                    painel.follow(&Lead::File(folder.clone()));
                });
                root.append(&open);
                Self::Themes(ThemeList {
                    root,
                    rows,
                    write,
                    shown: RefCell::default(),
                })
            }
            Control::Apps(_) => Self::Apps(AppList {
                rows: gtk::Box::new(gtk::Orientation::Vertical, 4),
                write,
                refocus: Rc::default(),
                shown: RefCell::default(),
            }),
            Control::Xkb(_) => Self::Xkb(xkb::XkbView::new(write)),
            Control::Rules(_) => Self::Rules(tiling::RuleList::new(painel)),
            Control::Keys { .. }
            | Control::Program(_)
            | Control::Commands { .. }
            | Control::ResetShortcuts { .. } => unreachable!("made by shortcuts::Input above"),
            Control::Island(_) => unreachable!("made by island::Input above"),
        }
    }

    fn widget(&self) -> gtk::Widget {
        match self {
            Self::Switch(widget) => widget.clone().upcast(),
            Self::Segmented(widget, _) => widget.clone().upcast(),
            Self::Choice(widget, _) | Self::Names(widget, _) | Self::Seconds(widget, _) => {
                widget.clone().upcast()
            }
            Self::Slider(widget, _) => widget.clone().upcast(),
            Self::Image(widget, ..) => widget.clone().upcast(),
            Self::Color(widget) => widget.clone().upcast(),
            Self::Themes(list) => list.root.clone().upcast(),
            Self::Apps(list) => list.rows.clone().upcast(),
            Self::Xkb(list) => list.root.clone().upcast(),
            Self::Rules(list) => list.root.clone().upcast(),
            Self::Shortcuts(input) => input.widget(),
            Self::Island(input) => input.widget(),
        }
    }

    /// The keyboard on the control.
    fn focus(&self) {
        match self {
            Self::Segmented(_, buttons) => {
                let active = buttons.iter().find(|(_, b)| b.is_active()).or(buttons.first());
                if let Some((_, button)) = active {
                    button.grab_focus();
                }
            }
            Self::Themes(_) | Self::Apps(_) | Self::Xkb(_) | Self::Rules(_) | Self::Island(_) => {
                self.widget().child_focus(gtk::DirectionType::TabForward);
            }
            Self::Shortcuts(input) => input.focus(),
            Self::Image(_, button, _) => {
                button.grab_focus();
            }
            other => {
                other.widget().grab_focus();
            }
        }
    }

    /// Shows the option's value in the file; only what differs is set, so nothing is written
    /// back.
    fn set(&self, model: &Setting) {
        let item = &model.value;
        match self {
            Self::Switch(switch) => {
                let on = item.as_bool().unwrap_or_default();
                if switch.is_active() != on {
                    switch.set_active(on);
                }
            }
            Self::Segmented(_, buttons) => {
                for (choice, button) in buttons {
                    if Some(*choice) == item.as_str() && !button.is_active() {
                        button.set_active(true);
                    }
                }
            }
            Self::Choice(list, values) => {
                if let Some(i) = values.iter().position(|v| Some(*v) == item.as_str())
                    && list.selected() != i as u32
                {
                    list.set_selected(i as u32);
                }
            }
            Self::Names(list, values) => {
                let Control::Names(choices) = &model.control else {
                    return;
                };
                let new: Vec<String> = choices.iter().map(|(choice, _)| choice.clone()).collect();
                if *values.borrow() != new {
                    let labels: Vec<&str> = choices.iter().map(|(_, label)| label.as_str()).collect();
                    // the values first: the new model selects its first row, read by the handler
                    *values.borrow_mut() = new;
                    list.set_model(Some(&gtk::StringList::new(&labels)));
                }
                let chosen = item.as_str().unwrap_or_default();
                if let Some(i) = values.borrow().iter().position(|v| v == chosen)
                    && list.selected() != i as u32
                {
                    list.set_selected(i as u32);
                }
            }
            Self::Seconds(list, values) => {
                let Control::Seconds(choices) = &model.control else {
                    return;
                };
                let new: Vec<i64> = choices.iter().map(|(seconds, _)| *seconds).collect();
                if *values.borrow() != new {
                    let labels: Vec<&str> = choices.iter().map(|(_, label)| label.as_str()).collect();
                    // the values first: the new model selects its first row, read by the handler
                    *values.borrow_mut() = new;
                    list.set_model(Some(&gtk::StringList::new(&labels)));
                }
                let chosen = item.as_integer().unwrap_or_default();
                if let Some(i) = values.borrow().iter().position(|v| *v == chosen)
                    && list.selected() != i as u32
                {
                    list.set_selected(i as u32);
                }
            }
            // a write of its own is still to come, and its reading shows it: the reading of the
            // write before must not pull the slider back
            Self::Slider(_, pending) if is_pending(pending) => {}
            Self::Slider(scale, _) => {
                let number = item
                    .as_float()
                    .or_else(|| item.as_integer().map(|n| n as f64))
                    .unwrap_or_default();
                if scale.value() != number {
                    scale.set_value(number);
                }
            }
            Self::Image(_, button, colour) => {
                button.set_label(&koema_painel::appearance::image_label(item));
                button.set_tooltip_text(Some(
                    item.as_str()
                        .filter(|path| !path.is_empty())
                        .unwrap_or(&gettext("Escolher uma imagem…")),
                ));
                // the colour alone already: its reset goes back to the Plumagem
                colour.set_visible(item.as_str() != Some(""));
            }
            Self::Color(button) => {
                if let Ok(rgba) = gdk::RGBA::parse(item.as_str().unwrap_or_default())
                    && button.rgba() != rgba
                {
                    button.set_rgba(&rgba);
                }
            }
            Self::Themes(list) => list.set(model),
            Self::Apps(list) => list.set(model),
            Self::Xkb(list) => list.set(model),
            Self::Rules(list) => list.set(model),
            Self::Shortcuts(input) => input.set(model),
            Self::Island(input) => input.set(model),
        }
    }
}

/// The Temas of [`Control::Themes`], one toggle each with its sample or its error.
struct ThemeList {
    root: gtk::Box,
    rows: gtk::Box,
    write: Write,
    /// The choices the rows show, with their samples: made again only when they change, so the
    /// keyboard stays on the row just chosen.
    shown: RefCell<(Vec<ThemeChoice>, Vec<Bar>)>,
}

impl ThemeList {
    fn set(&self, model: &Setting) {
        let Control::Themes { choices, .. } = &model.control else {
            return;
        };
        // "" in the file is Automático too
        let chosen = model
            .value
            .as_str()
            .filter(|theme| model.written && !theme.is_empty());
        let mut shown = self.shown.borrow_mut();
        if shown.0 != *choices {
            clear(&self.rows);
            shown.1.clear();
            let mut first: Option<gtk::ToggleButton> = None;
            for choice in choices {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                let name = gtk::Label::builder()
                    .label(&choice.name)
                    .xalign(0.0)
                    .width_chars(14)
                    .build();
                row.append(&name);
                match &choice.tema {
                    Ok(tema) => {
                        let sample = Bar::new();
                        sample.draw(tema, &[], Clock::default());
                        sample.root.set_hexpand(true);
                        row.append(&sample.root);
                        shown.1.push(sample);
                    }
                    Err(error) => {
                        let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
                        icon.add_css_class("theme-error");
                        row.append(&icon);
                        let why = gtk::Label::builder()
                            .label(format!(
                                "{}\n{error}",
                                gettext("Este Tema tem um erro e a barra não o usa:")
                            ))
                            .xalign(0.0)
                            .wrap(true)
                            .hexpand(true)
                            .build();
                        why.add_css_class("theme-error");
                        row.append(&why);
                    }
                }
                let button = gtk::ToggleButton::builder().child(&row).build();
                button.add_css_class("theme-choice");
                button.update_property(&[gtk::accessible::Property::Label(&choice.name)]);
                match &first {
                    Some(first) => button.set_group(Some(first)),
                    None => first = Some(button.clone()),
                }
                let (write, value_of) = (self.write.clone(), choice.value.clone());
                button.connect_toggled(move |button| {
                    if button.is_active() {
                        write(value_of.as_deref().map(value));
                    }
                });
                self.rows.append(&button);
            }
            shown.0 = choices.clone();
        }
        let mut row = self.rows.first_child();
        for choice in &shown.0 {
            let Some(button) = row.and_downcast::<gtk::ToggleButton>() else {
                break;
            };
            if choice.value.as_deref() == chosen && !button.is_active() {
                button.set_active(true);
            }
            row = button.next_sibling();
        }
    }
}

/// The apps of [`Control::Apps`], one row each with its buttons to move it and take it out.
struct AppList {
    rows: gtk::Box,
    write: Write,
    /// The row and the button the keyboard goes to once the list is shown again after a change.
    refocus: Rc<Cell<Option<(usize, usize)>>>,
    /// The apps the rows show: made again only when they change, so a reload of the same file
    /// leaves the keyboard where it is.
    shown: RefCell<Option<Vec<App>>>,
}

impl AppList {
    fn set(&self, model: &Setting) {
        let Control::Apps(apps) = &model.control else {
            return;
        };
        if self.shown.borrow().as_ref() == Some(apps) {
            return;
        }
        *self.shown.borrow_mut() = Some(apps.clone());
        clear(&self.rows);
        if apps.is_empty() {
            let none = gtk::Label::builder()
                .label(gettext("Nenhum aplicativo fixado: fixe um pelo Menu Iniciar."))
                .xalign(0.0)
                .build();
            none.add_css_class("card-description");
            self.rows.append(&none);
        }
        let ids: Vec<String> = apps.iter().map(|app| app.id.clone()).collect();
        let last = apps.len().saturating_sub(1);
        for (i, app) in apps.iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.add_css_class("app-row");
            let icon = app_icon(app);
            icon.set_pixel_size(24);
            row.append(&icon);
            row.append(
                &gtk::Label::builder()
                    .label(&app.name)
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build(),
            );
            let buttons = [
                ("go-up-symbolic", gettext("Mover para cima"), i > 0),
                ("go-down-symbolic", gettext("Mover para baixo"), i < last),
                ("list-remove-symbolic", gettext("Tirar da barra"), true),
            ];
            for (kind, (icon, label, sensitive)) in buttons.into_iter().enumerate() {
                let button = gtk::Button::from_icon_name(icon);
                button.add_css_class("flat");
                button.set_sensitive(sensitive);
                button.set_tooltip_text(Some(&label));
                button.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{label}: {}",
                    app.name
                ))]);
                let (write, ids) = (self.write.clone(), ids.clone());
                let target = match kind {
                    0 => (i.saturating_sub(1), 0),
                    1 => (i + 1, 1),
                    _ => (i.min(last.saturating_sub(1)), 2),
                };
                let focus = self.refocus.clone();
                button.connect_clicked(move |_| {
                    let mut ids = ids.clone();
                    match kind {
                        0 => ids.swap(i, i - 1),
                        1 => ids.swap(i, i + 1),
                        _ => {
                            ids.remove(i);
                        }
                    }
                    focus.set(Some(target));
                    write(Some(value(ids.iter().collect::<Array>())));
                });
                row.append(&button);
            }
            self.rows.append(&row);
        }
        // the moved app's button, or the next app's after one taken out; another of the row's
        // buttons when that one cannot be used there
        let Some((index, kind)) = self.refocus.take() else {
            return;
        };
        let mut row = self.rows.first_child();
        for _ in 0..index {
            row = row.and_then(|row| row.next_sibling());
        }
        let buttons: Vec<gtk::Widget> =
            std::iter::successors(row.and_then(|row| row.first_child()), |w| w.next_sibling())
                .filter(|w| w.is::<gtk::Button>())
                .collect();
        if let Some(button) = buttons
            .get(kind)
            .filter(|b| b.is_sensitive())
            .or(buttons.iter().find(|b| b.is_sensitive()))
        {
            button.grab_focus();
        }
    }
}

/// A slider's write waiting for its drag to settle.
type Pending = Rc<Cell<Option<glib::SourceId>>>;

fn is_pending(pending: &Pending) -> bool {
    let source = pending.take();
    let waiting = source.is_some();
    pending.set(source);
    waiting
}

/// A [`Control::Slider`]: it stops only at its steps, and writes once a drag settles, since every
/// write has the Painel, koemaWM and the Koema Shell read their files again.
fn slider(
    painel: &Rc<Painel>,
    (min, max, step): (f64, f64, f64),
    write: Write,
    pending: Pending,
) -> gtk::Scale {
    let integer = [min, max, step].iter().all(|n| n.fract() == 0.0);
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    scale.set_draw_value(true);
    scale.set_digits(if integer { 0 } else { 2 });
    scale.set_size_request(240, -1);
    // what the screen reader says is the number shown ("1,25"), not a percentage of the range
    let said = |scale: &gtk::Scale| {
        let text = format!("{:.*}", scale.digits().max(0) as usize, scale.value());
        scale.update_property(&[gtk::accessible::Property::ValueText(&text)]);
    };
    said(&scale);
    scale.connect_change_value(move |scale, _, to| {
        scale.set_value(slider_stop(min, step, to));
        glib::Propagation::Stop
    });
    let weak = Rc::downgrade(painel);
    scale.connect_value_changed(move |scale| {
        said(scale);
        // the files' value being shown, which is never written back
        if weak.upgrade().is_none_or(|painel| painel.updating.get()) {
            return;
        }
        if let Some(source) = pending.take() {
            source.remove();
        }
        let (write, pending_now, number) = (write.clone(), pending.clone(), scale.value());
        pending.set(Some(glib::timeout_add_local_once(
            koema_config::SAVE_SETTLE,
            move || {
                pending_now.set(None);
                write(Some(match integer {
                    true => value(number.round() as i64),
                    false => value(number),
                }));
            },
        )));
    });
    scale
}

/// An app's icon, or a generic one.
fn app_icon(app: &App) -> gtk::Image {
    match app
        .icon
        .as_deref()
        .and_then(|icon| gio::Icon::for_string(icon).ok())
    {
        Some(icon) => gtk::Image::from_gicon(&icon),
        None => gtk::Image::from_icon_name("application-x-executable"),
    }
}

/// Takes every widget out of `parent`.
pub(crate) fn clear(parent: &gtk::Box) {
    while let Some(child) = parent.first_child() {
        parent.remove(&child);
    }
}

fn choose_image(painel: &Weak<Painel>, title: &str, write: Write) {
    let Some(painel) = painel.upgrade() else { return };
    let images = gtk::FileFilter::new();
    images.set_name(Some(&gettext("Imagens")));
    images.add_mime_type("image/*");
    let dialog = gtk::FileDialog::builder()
        .title(title)
        .modal(true)
        .default_filter(&images)
        .build();
    dialog.open(Some(&painel.window), None::<&gio::Cancellable>, move |chosen| {
        if let Some(path) = chosen.ok().and_then(|file| file.path()) {
            write(Some(value(path.to_string_lossy().into_owned())));
        }
    });
}

thread_local! {
    /// The number of the next [`Bar`], for its class.
    static BARS: Cell<u32> = const { Cell::new(0) };
}

/// The Barra de Tarefas drawn in the Painel: the shell's own zones, with a Tema scoped to it so
/// that nothing else of the Painel takes it, and without the Desfoque. Only shown: the pointer and
/// the keyboard pass it by. Its tray is empty and its apps have no window open.
struct Bar {
    root: gtk::Box,
    /// The class its Tema is scoped to.
    scope: String,
    provider: gtk::CssProvider,
    start: gtk::Image,
    apps: gtk::Box,
    clock: gtk::Label,
    /// Two Áreas de Trabalho for a sample, the first one shown.
    workspaces: gtk::Box,
    /// The `.taskbar` and its zones, for its size and its alignment.
    bar: gtk::Box,
    zones: gtk::CenterBox,
    format: Rc<Cell<Clock>>,
    /// Why the Tema chosen is not the one shown, for the preview.
    note: gtk::Label,
}

impl Bar {
    fn new() -> Self {
        let scope = format!("koema-bar-{}", BARS.replace(BARS.get() + 1));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("bar-stage");
        root.add_css_class(&scope);
        root.set_overflow(gtk::Overflow::Hidden);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        bar.add_css_class("taskbar");
        bar.set_can_target(false);
        bar.set_can_focus(false);
        let start = gtk::Image::new();
        start.add_css_class("taskbar-start-button");
        let apps = zones::zone("taskbar-apps");
        let workspaces = zones::taskbar_workspaces(&[true, false], |_| {});
        let clock = gtk::Label::new(None);
        clock.set_justify(gtk::Justification::Center);
        clock.add_css_class("taskbar-clock");
        let zones = zones::zones(
            &start,
            &apps,
            &zones::zone("taskbar-tray"),
            &zones::quick_settings_button(),
            &clock,
            Some(&zones::show_desktop_strip(false)),
            Some(&workspaces),
        );
        bar.append(&zones);
        // in a window narrower than the sample bar, the bar is cut at the right and the window
        // stays as narrow as its pages let it
        let cut = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&bar)
            .build();
        cut.set_can_target(false);
        cut.set_can_focus(false);
        root.append(&cut);
        let note = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .build();
        note.add_css_class("bar-note");
        root.append(&note);

        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            // over the Painel's own style sheet, inside the bar
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
        let format = Rc::new(Cell::new(Clock::default()));
        // the clock goes on while the Painel is open
        let (label, shown) = (clock.downgrade(), format.clone());
        glib::timeout_add_seconds_local(15, move || match label.upgrade() {
            Some(label) => {
                label.set_text(&clock_text(shown.get()));
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        Bar {
            root,
            scope,
            provider,
            start,
            apps,
            clock,
            workspaces,
            bar,
            zones,
            format,
            note,
        }
    }

    /// The preview on top of a page.
    fn preview() -> Self {
        let bar = Self::new();
        bar.root.add_css_class("bar-preview");
        bar.root
            .update_property(&[gtk::accessible::Property::Label(&gettext(
                "Prévia da Barra de Tarefas",
            ))]);
        bar
    }

    /// Draws `tema` with `apps` pinned and the clock in `format`.
    fn draw(&self, tema: &Tema, apps: &[App], format: Clock) {
        self.provider
            .load_from_string(&theme::scoped(&tema.css, &format!(".{}", self.scope)));
        let symbol = match &tema.start_symbol {
            StartSymbol::Builtin(svg) => theme::load_symbol(svg),
            StartSymbol::File(path) => std::fs::read(path)
                .map_err(|error| error.to_string())
                .and_then(|svg| theme::load_symbol(&svg)),
        };
        match symbol.or_else(|_| theme::load_symbol(BUILTIN[0].2)) {
            Ok(symbol) => self.start.set_paintable(Some(&symbol)),
            Err(_) => self.start.set_icon_name(Some("start-here")),
        }
        clear(&self.apps);
        for app in apps {
            let button = zones::app_button(&app_icon(app), &app.name);
            button.set_focusable(false);
            button.add_css_class("closed");
            self.apps.append(&button);
        }
        self.format.set(format);
        self.clock.set_text(&clock_text(format));
    }

    /// Shows `preview`: a Tema the bar would not take leaves the one shown, as the bar keeps the
    /// one in force, and says why.
    fn show(&self, preview: &Preview) {
        self.workspaces.set_visible(preview.workspace_switcher);
        zones::size(&self.bar, preview.size);
        zones::align(&self.zones, preview.alignment);
        match &preview.tema {
            Ok(tema) => self.draw(tema, &preview.apps, preview.clock),
            Err(_) => {
                self.format.set(preview.clock);
                self.clock.set_text(&clock_text(preview.clock));
            }
        }
        self.note.set_visible(preview.tema.is_err());
        if let Err(error) = &preview.tema {
            self.note.set_label(&format!(
                "{}\n{error}",
                gettext("O Tema escolhido tem um erro: a barra continua com o que estava em vigor.")
            ));
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

fn clock_text(format: Clock) -> String {
    glib::DateTime::now_local().map_or_else(|_| String::new(), |now| clock::text(&now, format))
}

/// Gives `switch` space and Enter of its own: it has none, and the window's come after the
/// search's key capture, which takes them as typing.
pub(crate) fn switch_keys(switch: &gtk::Switch) {
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("space|Return|KP_Enter"),
        Some(gtk::ActivateAction::get()),
    ));
    switch.add_controller(keys);
}

/// The image of the icon called `name`, an Adwaita name, or of its Breeze name when the icon
/// theme lacks it (Breeze has no `bluetooth-symbolic`, ...: seen broken on a KDE machine).
pub(crate) fn icon(name: &str) -> gtk::Image {
    let breeze = match name {
        "bluetooth-symbolic" => "network-bluetooth-symbolic",
        "preferences-desktop-appearance-symbolic" => "preferences-desktop-theme-global-symbolic",
        "preferences-desktop-keyboard-shortcuts-symbolic" => "preferences-desktop-keyboard-shortcut-symbolic",
        "video-display-symbolic" => "monitor-symbolic",
        "view-pin-symbolic" => "pin-symbolic",
        "preferences-system-time-symbolic" => "clock-symbolic",
        "power-profile-balanced-symbolic" => "speedometer-symbolic",
        "software-update-available-symbolic" => "system-software-update-symbolic",
        "web-browser-symbolic" => "internet-web-browser-symbolic",
        "image-x-generic-symbolic" => "folder-pictures-symbolic",
        // not in Adwaita either: its nearest is focus-windows-symbolic
        "preferences-system-windows-symbolic" => {
            return gtk::Image::from_gicon(&gio::ThemedIcon::from_names(&[
                name,
                "window-symbolic",
                "focus-windows-symbolic",
            ]));
        }
        _ => return gtk::Image::from_icon_name(name),
    };
    gtk::Image::from_gicon(&gio::ThemedIcon::from_names(&[name, breeze]))
}
