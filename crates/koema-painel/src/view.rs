//! The window: the sidebar with the search and the pages, and every page's cards and preview of
//! the bar, built from the models in the library by the kind of their control. Nothing here
//! decides what an option shows: a new page needs no code here.

mod find;
mod island;
mod media_options;
mod xkb;

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
};

mod shortcuts;
mod tiling;

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gdk_pixbuf::{InterpType, Pixbuf}, gio, glib, prelude::*};
use koema_config::{
    appearance::{Accessibility, Appearance, ColorScheme, Motion},
    koema_comp::{KoemaComp, LAYOUTS},
    shell::Clock,
    toml_edit::{Array, Item, value},
};
use koema_painel::{
    App, Control, Lead, Page, Preview, Query, Setting, ThemeChoice, change, css_in, pages, pages_named,
    place, slider_stop,
};
use koema_shell::{
    apps::Marker,
    clock,
    theme::{self, BUILTIN, StartSymbol, Tema},
    wallpaper::{Source, plumagem},
    zones,
};

pub(crate) use crate::layout::icon;
use crate::layout::{self, Clamp, Group};
use crate::opening;

/// Narrower than this, the sidebar keeps only its icons. Not less than the narrowest the window
/// goes with the whole sidebar (its 264 px and the widest page's smallest, some 520), or the
/// window would never be narrow enough to fold it.
const NARROW: i32 = 800;
/// The most the controls of a line take before they go on a strip of their own, in characters
/// of the labels of a [`Control::Segmented`].
const SEGMENTS_BESIDE: usize = 30;
/// A description longer than this, in characters, does not leave room at its side for a control
/// wider than a switch.
const LONG_DESCRIPTION: usize = 140;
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
    motion: Cell<Motion>,
    pages: RefCell<Vec<Page>>,
    /// Each page's lines, in its options' order.
    rows: RefCell<Vec<Vec<Row>>>,
    /// Each page's preview of the bar, if it has one.
    previews: RefCell<Vec<Option<Bar>>>,
    /// Each page's preview of the Tiling, if it has one.
    samples: RefCell<Vec<Option<tiling::Sample>>>,
    /// Whether `layouts/` was there when the files were last watched.
    layouts_watched: Cell<bool>,
    sidebar: gtk::Box,
    list: gtk::ListBox,
    /// The row of the page that was chosen when the results of a search took the window: no page is
    /// chosen in the sidebar while they are shown, and this one is chosen again when they go.
    before_search: Cell<Option<i32>>,
    content: gtk::Box,
    stack: gtk::Stack,
    search: gtk::SearchEntry,
    results: gtk::ListBox,
    nothing: gtk::Label,
    /// What each result is, in the list's order: the pages found by their name, then the lines.
    found: RefCell<Vec<find::Found>>,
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
            .icon_name(koema_painel::APP_ID)
            .build();
        window.add_css_class("koema-painel");
        // the title at the left, as the Moldura draws the title of the other windows: GTK centres
        // the one it makes itself, so the title is the first thing of the bar and the middle empty
        let title = gtk::Label::builder()
            .label(gettext("Painel de Configurações"))
            .css_classes(["title"])
            .build();
        let titlebar = gtk::HeaderBar::new();
        titlebar.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
        titlebar.pack_start(&title);
        window.set_titlebar(Some(&titlebar));
        let provider = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &WidgetExt::display(&window),
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        if let Some(settings) = gtk::Settings::default() {
            // GTK's own theme under the palette, whatever theme the desktop has
            settings.set_gtk_theme_name(Some("Default"));
            // the three buttons the Moldura of the other windows has, whatever the desktop says
            settings.set_gtk_decoration_layout(Some(":minimize,maximize,close"));
            // the ring of the keyboard stays where the keyboard is: `apply_to_gtk_with`, which every
            // look the Painel takes goes through, tells GTK not to hide it after a few seconds
        }
        let painel = Rc::new(Painel {
            dir,
            system_bus,
            window,
            provider,
            scheme: Cell::new(None),
            accessibility: Cell::default(),
            motion: Cell::default(),
            pages: RefCell::default(),
            rows: RefCell::default(),
            previews: RefCell::default(),
            samples: RefCell::default(),
            layouts_watched: Cell::new(false),
            sidebar: gtk::Box::new(gtk::Orientation::Vertical, 8),
            list: gtk::ListBox::new(),
            before_search: Cell::new(None),
            content: gtk::Box::new(gtk::Orientation::Vertical, 0),
            stack: gtk::Stack::builder()
                .transition_type(gtk::StackTransitionType::Crossfade)
                .transition_duration(koema_config::movement::NORMAL.as_millis() as u32)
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
        painel.size_window();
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
        // its natural height is all its pages', which the window's first size is made from; it
        // still shrinks, and scrolls, in a window shorter than that
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .propagate_natural_height(true)
            .child(&self.list)
            .build();
        self.sidebar.append(&scrolled);

        let mut rows = Vec::new();
        let mut previews = Vec::new();
        let mut samples = Vec::new();
        for (p, page) in pages.iter().enumerate() {
            let column = gtk::Box::new(gtk::Orientation::Vertical, layout::SECTION_GAP);
            column.add_css_class("page");
            let head = layout::page_head(&page.name, &page.about);
            column.append(&head);
            column.append(&layout::notice());
            let preview = page.preview.as_ref().map(|_| Bar::preview());
            if let Some(preview) = &preview {
                column.append(&preview.root);
            }
            previews.push(preview);
            let sample = page.tiling.as_ref().map(|_| tiling::Sample::new());
            if let Some(sample) = &sample {
                column.append(&sample.root);
            }
            // the switch of the Tiling and its layouts come right after the preview
            if page.id == koema_painel::tiling::ID {
                let after = sample.as_ref().map(|sample| sample.root.clone().upcast());
                crate::tiling_state_view::attach(&column, after.as_ref(), &self.dir);
            }
            samples.push(sample);
            let mut group: Option<Group> = None;
            let mut page_rows = Vec::new();
            for (s, setting) in page.settings.iter().enumerate() {
                // a page whose first option has no section gets one of the page's name, never a
                // line on the page's bare background
                if setting.section.is_some() || group.is_none() {
                    let title = setting.section.as_deref().unwrap_or(&page.name);
                    let (section, card) = layout::section(title);
                    column.append(&section);
                    group = Some(card);
                }
                let row = Row::new(self, p, s, setting);
                // the Ilha page's preview and Galeria go under its title, above the bars' section
                if let Input::Island(island) = &row.input {
                    column.insert_child_after(&island.top(), Some(&head));
                }
                if let Some(group) = &group {
                    group.append(&row.root);
                    // the Ilha page's bars: their lines go in the card, after the option's own
                    if let Input::Island(island) = &row.input {
                        island.lines_in(group);
                    }
                }
                page_rows.push(row);
            }
            if page.id == koema_painel::animations::ID {
                crate::animations_view::attach(&column, head.upcast_ref(), &self.dir);
            }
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
                let suspend = (page.settings.iter().zip(&page_rows))
                    .find(|(setting, _)| koema_painel::energia::is_suspend(setting))
                    .map(|(_, row)| row.root.clone().upcast());
                crate::energia_view::attach(&column, self.system_bus.as_ref(), suspend);
            }
            if page.id == koema_painel::usuarios::ID {
                crate::usuarios_view::attach(&column, self.system_bus.as_ref());
            }
            if page.id == koema_painel::atualizacoes::ID {
                crate::atualizacoes_view::attach(&column, self.system_bus.as_ref(), &self.dir);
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
            rows.push(page_rows);
        }
        *self.rows.borrow_mut() = rows;
        *self.previews.borrow_mut() = previews;
        *self.samples.borrow_mut() = samples;
        *self.pages.borrow_mut() = pages;
        self.list.invalidate_headers();

        let column = gtk::Box::new(gtk::Orientation::Vertical, layout::SECTION_GAP);
        column.add_css_class("page");
        column.append(&layout::page_head(&gettext("Resultados da busca"), ""));
        self.results.add_css_class("results");
        self.results.add_css_class("card");
        column.append(&self.results);
        // under the title, as the one line that says it
        self.nothing.set_xalign(0.0);
        self.nothing.add_css_class("page-about");
        column.append(&self.nothing);
        self.stack.add_named(&scrolled_page(&column), Some(RESULTS));
        // the name of a page over each group of the results of its lines (the lines of a page come
        // together): a header of the list, which the arrows and the keyboard pass over
        self.results.set_header_func(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |row, before| {
                let found = painel.found.borrow();
                let page_of = |row: &gtk::ListBoxRow| match found.get(row.index() as usize) {
                    Some(find::Found::Line(line)) => Some(line.page),
                    _ => None,
                };
                let first_of_its_page = page_of(row).filter(|page| before.and_then(page_of) != Some(*page));
                let header = first_of_its_page.map(|page| {
                    let name = painel.pages.borrow()[page].name.clone();
                    let header = gtk::Label::builder().label(name).xalign(0.0).wrap(true).build();
                    header.add_css_class("results-page");
                    header
                });
                row.set_header(header.as_ref());
            }
        ));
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
        // Down goes from the search to the first result, and the arrows on from there
        let down = gtk::EventControllerKey::new();
        down.set_propagation_phase(gtk::PropagationPhase::Capture);
        down.connect_key_pressed(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                let showing = painel.stack.visible_child_name().as_deref() == Some(RESULTS);
                match (key, showing, painel.results.row_at_index(0)) {
                    (gdk::Key::Down, true, Some(first)) => {
                        first.grab_focus();
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            }
        ));
        self.search.add_controller(down);
        // Esc on a result ends the search too, as it does in the search itself
        let leave = gtk::EventControllerKey::new();
        leave.connect_key_pressed(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| match key {
                gdk::Key::Escape => {
                    painel.search.grab_focus();
                    painel.search.set_text("");
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        ));
        self.results.add_controller(leave);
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
                surface.connect_layout(move |_, _, _| {
                    let Some(painel) = weak.upgrade() else { return };
                    // not inside the layout that reports it; the window's own width, not the
                    // surface's, which has the shadow's margins in it
                    glib::idle_add_local_once(move || {
                        let narrow = painel.window.width() < NARROW;
                        painel.set_narrow(narrow)
                    });
                });
            }
        ));
    }

    /// The size the window opens at, a share of the monitor's (see [`opening::size`]). The window
    /// does not exist yet, so GTK has no monitor for it, and the first one it lists is what the
    /// default size is made from; the compositor, as the window is about to be shown, tells it the
    /// most it may have, which is the area of the monitor it will open on, and by that area the
    /// window goes by the right monitor's size, before it is drawn. It is the default size's own
    /// way of working, only that it knows the monitor: GTK asks for the size again at times (the
    /// window shown again), and a window maximised or in full screen is the compositor's to size.
    fn size_window(self: &Rc<Self>) {
        let sizes = || -> Vec<(i32, i32)> {
            let Some(display) = gdk::Display::default() else {
                return Vec::new();
            };
            let monitors = display.monitors();
            (0..monitors.n_items())
                .filter_map(|at| monitors.item(at).and_downcast::<gdk::Monitor>())
                .map(|monitor| {
                    let size = monitor.geometry();
                    (size.width(), size.height())
                })
                .collect()
        };
        // the sidebar's height, with its search, its pages and their groups
        let sidebar = || self.sidebar.measure(gtk::Orientation::Vertical, -1).1;
        let (width, height) = opening::size(sizes().first().copied(), sidebar());
        self.window.set_default_size(width, height);

        let painel = Rc::downgrade(self);
        self.window.connect_realize(move |window| {
            let Some(toplevel) = window.surface().and_downcast::<gdk::Toplevel>() else {
                return;
            };
            let (painel, window) = (painel.clone(), window.downgrade());
            let (again, done) = (Cell::new(false), Cell::new(false));
            // after GTK's own, which sets the size from the default size
            toplevel.connect_compute_size(move |toplevel, size| {
                let (Some(painel), Some(window), (bounds_width, bounds_height)) =
                    (painel.upgrade(), window.upgrade(), size.bounds())
                else {
                    return;
                };
                if again.get()
                    || window.is_maximized()
                    || window.is_fullscreen()
                    || bounds_width <= 0
                    || bounds_height <= 0
                {
                    return;
                }
                // once: the first size the compositor's area is known for is the window's opening
                // one; GTK asks again at times (the text scale, the sidebar folding) and by then the
                // size is the person's, or GTK's own
                if done.replace(true) {
                    return;
                }
                let monitors = sizes();
                if let Some(monitor) = opening::monitor_of((bounds_width, bounds_height), &monitors) {
                    let sidebar = painel.sidebar.measure(gtk::Orientation::Vertical, -1).1;
                    let (width, height) = opening::size(Some(monitors[monitor]), sidebar);
                    // the sidebar folds before the size is asked for: wide, its minimum plus the
                    // widest page's is more than a small monitor has, and GTK would grow the window
                    // to it; the width is the window's own, as the layout's fold counts it
                    let fold = width < NARROW && !painel.narrow.get();
                    if fold {
                        painel.set_narrow(true);
                    }
                    if fold || window.default_size() != (width, height) {
                        // the default size is what GTK makes the surface's size from, with the
                        // window's shadow, which is its to add: the size is asked for again, by
                        // GTK's own handler, now with the right default
                        window.set_default_size(width, height);
                        again.set(true);
                        toplevel.emit_by_name::<()>("compute-size", &[size]);
                        again.set(false);
                    }
                }
            });
        });
    }

    /// Shows the page of the sidebar's `row`. A page chosen ends the search, which would come
    /// back at the next reload.
    fn choose_page(&self, row: &gtk::ListBoxRow) {
        let id = self.pages.borrow()[row.index() as usize].id;
        self.before_search.set(None);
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
        // Koema Comp reads a change of the quality a moment after the Painel wrote it: asked again
        // until it has, for the level it puts in force
        let quality = koema_config::load(&self.dir, &KoemaComp::default())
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
        for (rows, page) in self.rows.borrow().iter().zip(&pages) {
            for (row, setting) in rows.iter().zip(&page.settings) {
                row.update(setting);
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
        // the Tema chosen says claro ou escuro, whether its CSS has an error or not: the one rule
        // of Koema Comp and the Koema Shell
        let scheme = koema_config::shell::chosen_color_scheme(&self.dir);
        let in_force = Appearance {
            accessibility: self.accessibility.get(),
            motion: self.motion.get(),
            ..Appearance::default()
        };
        let appearance = koema_config::load(&self.dir, &in_force).config;
        let (accessibility, motion) = (appearance.accessibility, appearance.motion);
        // each one taken in, not only the first that changed
        let changed = [
            self.scheme.replace(Some(scheme)) != Some(scheme),
            self.accessibility.replace(accessibility) != accessibility,
            self.motion.replace(motion) != motion,
        ];
        if changed.contains(&true) {
            self.provider
                .load_from_string(&css_in(scheme, &accessibility, &motion));
            if let Some(settings) = gtk::Settings::default() {
                settings.set_gtk_interface_color_scheme(match scheme {
                    ColorScheme::Light => gtk::InterfaceColorScheme::Light,
                    ColorScheme::Dark => gtk::InterfaceColorScheme::Dark,
                });
                koema_shell::accessibility::apply_to_gtk_with(&settings, &accessibility, &motion);
            }
            // the page change is the Painel's own animation, drawn in code and not in the CSS
            self.stack.set_transition_duration(
                koema_config::movement::NORMAL.div_f64(motion.speed).as_millis() as u32,
            );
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
            .flat_map(|page| page.settings.iter().map(|s| koema_config::file_in(&self.dir, s.file)))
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
            // the page of before the search is chosen again, which shows it; or the one chosen
            // meanwhile (a result led to a page) is the one shown
            match (self.list.selected_row(), self.before_search.take()) {
                (None, Some(index)) => self.list.select_row(self.list.row_at_index(index).as_ref()),
                (Some(row), _) => {
                    let id = self.pages.borrow()[row.index() as usize].id;
                    self.stack.set_visible_child_name(id);
                }
                (None, None) => {}
            }
            return;
        }
        // no page is the one chosen in the sidebar while the results are what is shown
        if let Some(row) = self.list.selected_row() {
            self.before_search.set(Some(row.index()));
            self.list.unselect_all();
        }
        let query = Query::new(&text);
        let found: Vec<find::Found> = {
            let pages = self.pages.borrow();
            (pages_named(&pages, &text).into_iter().map(find::Found::Page))
                .chain(
                    (self.lines().into_iter())
                        .filter(|line| query.finds(&format!("{} {}", line.name, line.description)))
                        .map(find::Found::Line),
                )
                .collect()
        };
        self.results.remove_all();
        // before the rows: the headers over the groups are made from them as each row is put in
        *self.found.borrow_mut() = found.clone();
        let pages = self.pages.borrow();
        for result in &found {
            // the name, and under it where it is: the page and the section, or the group of a page;
            // and, when only the description found a line, the part of it that matched
            let (title, under, because) = match result {
                find::Found::Page(p) => (pages[*p].name.clone(), pages[*p].group.clone(), None),
                find::Found::Line(line) => (
                    line.name.clone(),
                    place(&pages[line.page].name, line.section.as_deref()),
                    query.excerpt(&line.name, &line.description),
                ),
            };
            let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let name = gtk::Label::builder().label(&title).xalign(0.0).build();
            name.add_css_class("card-name");
            row.append(&name);
            // a screen reader reads what the eye does: the name, where it is, and the part
            let mut said = format!("{title}, {under}");
            for text in std::iter::once(&under).chain(&because) {
                let label = gtk::Label::builder().label(text).xalign(0.0).wrap(true).build();
                label.add_css_class("card-description");
                row.append(&label);
            }
            if let Some(because) = &because {
                said = format!("{said}, {because}");
            }
            let row = gtk::ListBoxRow::builder().child(&row).build();
            row.update_property(&[gtk::accessible::Property::Label(&said)]);
            self.results.append(&row);
        }
        // no empty card above the sentence that says nothing was found
        self.results.set_visible(!found.is_empty());
        self.nothing.set_visible(found.is_empty());
        self.stack.set_visible_child_name(RESULTS);
    }

    /// Every line of every page, as the pages mounted them, and the options inside the gear of the
    /// Galeria's rows after the row they are in.
    fn lines(&self) -> Vec<find::Line> {
        let (pages, rows) = (self.pages.borrow(), self.rows.borrow());
        let mut all = Vec::new();
        for (p, page) in pages.iter().enumerate() {
            let Some(column) = self.stack.child_by_name(page.id) else {
                continue;
            };
            let mut lines = find::lines(p, &column);
            for row in &rows[p] {
                if let Input::Island(island) = &row.input {
                    for gear in island.gear_lines(p) {
                        let find::Target::Gear { row, .. } = &gear.target else {
                            continue;
                        };
                        let after = lines.iter().rposition(|line| match &line.target {
                            find::Target::Line(line) => line == row,
                            find::Target::Gear { row: other, .. } => other == row,
                        });
                        lines.insert(after.map_or(lines.len(), |at| at + 1), gear);
                    }
                }
            }
            all.extend(lines);
        }
        all
    }

    fn go_to_result(&self, index: usize) {
        let Some(found) = self.found.borrow().get(index).cloned() else {
            return;
        };
        self.search.set_text("");
        match found {
            find::Found::Line(line) => self.lead_to(&line),
            find::Found::Page(page) => {
                self.list.select_row(self.list.row_at_index(page as i32).as_ref());
                self.stack.set_visible_child_name(self.pages.borrow()[page].id);
                // the page itself, not the stack: the results it is replacing can still be in
                // the stack's way, and would take the keyboard and lose it as they go
                // the first control, not the reset button of a changed option, which comes
                // before the option's control
                if let Some(page) = self.stack.visible_child()
                    && !first_control(&page)
                {
                    page.child_focus(gtk::DirectionType::TabForward);
                }
            }
        }
    }

    /// Takes the user to a line: its page chosen, scrolled to it, the line blinking once and the
    /// keyboard on its control. A line the page draws for a gear is led to as the gear lets it:
    /// with the Widget in the bar the gear opens and the keyboard goes to the option itself; with
    /// the Widget off the gear cannot open, so it is the Widget's own row that is shown, with the
    /// keyboard on its switch, which is what makes the option there.
    fn lead_to(&self, line: &find::Line) {
        self.list
            .select_row(self.list.row_at_index(line.page as i32).as_ref());
        self.stack
            .set_visible_child_name(self.pages.borrow()[line.page].id);
        let rows = self.rows.borrow();
        match &line.target {
            find::Target::Line(widget) => {
                // an option of a file's key has its own way to take the keyboard, when it is on
                match rows[line.page]
                    .iter()
                    .find(|row| row.root.upcast_ref::<gtk::Widget>() == widget)
                {
                    Some(row) if !row.root.has_css_class("dimmed") => row.input.focus(),
                    _ => {
                        // a line that is off: what unlocks it, or the line itself; a line inside
                        // something that is off (the Galeria of a file in error) can be neither,
                        // and the keyboard goes to the page's way out of it
                        if !find::focus_in(widget) {
                            island_reason(&rows[line.page]);
                        }
                    }
                }
                find::arrive(widget, widget, false, || {});
            }
            find::Target::Gear { row, type_name, key } => {
                let opened = rows[line.page].iter().find_map(|row| match &row.input {
                    Input::Island(island) => island.open_gear(type_name, key),
                    _ => None,
                });
                match opened {
                    // the options slide down: the keyboard goes once they are there
                    Some(control) => {
                        let option = control.parent().unwrap_or_else(|| control.clone());
                        find::arrive(row, &option, true, move || {
                            control.grab_focus();
                        });
                    }
                    None => {
                        if !find::focus_in(row) {
                            island_reason(&rows[line.page]);
                        }
                        find::arrive(row, row, false, || {});
                    }
                }
            }
        }
    }

    /// Shows an option on its page, with the keyboard on its control: where "Ir até lá" goes.
    fn go(&self, page: usize, setting: usize) {
        let rows = self.rows.borrow();
        let row = &rows[page][setting];
        self.lead_to(&find::Line {
            page,
            section: None,
            name: String::new(),
            description: String::new(),
            target: find::Target::Line(row.root.clone().upcast()),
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

/// A control that does not fit at the right of its line's text: a list, an editor, a group of
/// choices with too many words, or one wider than a switch or a button beside a description so
/// long that the room left for it would cut it at its third line. It goes on a strip of its own under the
/// text, as wide as the line.
fn on_a_strip(control: &Control, description: &str) -> bool {
    let small = matches!(
        control,
        Control::Switch | Control::Keys { .. } | Control::ResetShortcuts { .. }
    );
    if description.chars().count() > LONG_DESCRIPTION && !small {
        return true;
    }
    match control {
        Control::Themes { .. }
        | Control::Apps(_)
        | Control::Commands { .. }
        | Control::Xkb(_)
        | Control::Rules(_)
        | Control::Island(_) => true,
        Control::Segmented(choices) => {
            choices
                .iter()
                .map(|(_, label)| label.chars().count())
                .sum::<usize>()
                > SEGMENTS_BESIDE
        }
        _ => false,
    }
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

/// The keyboard on the first control of a page, in the page's order: what takes it but the reset
/// button beside an option's name, the gear and the way to what unlocks an option, and not the
/// line that holds them, which a line takes by itself when it has nothing else to give it to.
/// `false` when the page has none.
fn first_control(widget: &gtk::Widget) -> bool {
    let mut child = widget.first_child();
    while let Some(next) = child {
        child = next.next_sibling();
        if !next.is_visible()
            || ["reset", "gear", "lead"]
                .iter()
                .any(|class| next.has_css_class(class))
        {
            continue;
        }
        let holds = next.has_css_class(layout::LINE)
            || next.is::<gtk::Viewport>()
            || next.is::<gtk::ScrolledWindow>();
        if !holds && next.is_focusable() && next.is_sensitive() && next.grab_focus() {
            return true;
        }
        if first_control(&next) {
            return true;
        }
    }
    false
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

/// A page's column, no wider than [`layout::COLUMN`] and in the middle of the room it has, in
/// a window that scrolls it.
fn scrolled_page(column: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&Clamp::new(column, layout::COLUMN + 2 * layout::MARGIN))
        .build()
}

/// An option's line in the card of its section: icon, name and description, its control (at the
/// right, or on a strip under the text when it is too wide), the reset button, and, when the
/// option is dimmed, why in place of the description with the way to undo that.
struct Row {
    root: gtk::Box,
    description: gtk::Label,
    input: Input,
    reset: gtk::Button,
    why: gtk::Label,
    lead: gtk::Button,
    /// Where `lead` goes.
    leads_to: Rc<RefCell<Option<Lead>>>,
    /// Whether the model last said the card is not to be shown.
    hidden: Cell<bool>,
}

impl Row {
    fn new(painel: &Rc<Painel>, page: usize, setting: usize, model: &Setting) -> Self {
        let weak = Rc::downgrade(painel);
        let write = Rc::new(move |value: Option<Item>| {
            if let Some(painel) = weak.upgrade() {
                painel.write(page, setting, value);
            }
        });
        let line = layout::line(Some(model.icon), &model.name, &model.description);
        let reset = gtk::Button::from_icon_name("edit-undo-symbolic");
        reset.add_css_class("flat");
        reset.add_css_class("reset");
        reset.set_valign(gtk::Align::Center);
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
        let has_reset = !matches!(model.control, Control::ResetShortcuts { .. } | Control::Rules(_));
        reset.set_visible(has_reset);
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

        let input = Input::new(painel, model, write);
        input
            .labelled()
            .update_property(&[gtk::accessible::Property::Label(&model.name)]);
        let control = input.widget();
        if on_a_strip(&model.control, &model.description) {
            // a list, an editor or a slider takes the strip's width; a group of choices keeps its own
            let wide = matches!(
                model.control,
                Control::Themes { .. }
                    | Control::Apps(_)
                    | Control::Commands { .. }
                    | Control::Xkb(_)
                    | Control::Rules(_)
                    | Control::Island(_)
                    | Control::Slider { .. }
            );
            control.set_halign(if wide { gtk::Align::Fill } else { gtk::Align::Start });
            line.strip.append(&control);
            line.strip.set_visible(true);
        } else {
            control.set_halign(gtk::Align::End);
            control.set_valign(gtk::Align::Center);
            line.end.append(&control);
        }
        // under the text, at its left: beside the buttons it made the page too wide for a narrow window
        if let Input::Image(.., thumb) = &input {
            thumb.root.set_halign(gtk::Align::Start);
            // under the name, not under the icon
            thumb.root.set_margin_start(36);
            line.strip.append(&thumb.root);
            line.strip.set_visible(true);
        }
        // beside the name, not at the end of the line: nothing is kept at the end for it, and the
        // controls of every line end at the card's padding
        line.heading.append(&reset);

        let why = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .visible(false)
            .build();
        why.add_css_class("card-why");
        line.text.append(&why);
        let lead = gtk::Button::builder()
            .halign(gtk::Align::Start)
            .visible(false)
            .build();
        lead.add_css_class("flat");
        lead.add_css_class("lead");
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
        line.text.append(&lead);
        // the whole line is the switch's: a click on the name or the description turns it
        if let Input::Switch(switch) = &input {
            let click = gtk::GestureClick::new();
            let switch = switch.clone();
            click.connect_released(move |_, _, _, _| {
                if switch.is_sensitive() {
                    switch.set_active(!switch.is_active());
                }
            });
            line.root.add_controller(click);
        }
        Row {
            root: line.root,
            description: line.description,
            input,
            reset,
            why,
            lead,
            leads_to,
            hidden: Cell::new(false),
        }
    }

    fn update(&self, model: &Setting) {
        // the card of a key the page keeps only for the files that have it: the card's own
        // visibility is what the card's place in the group and the search follow; only a change of
        // the model's is acted on, for a page that shows and hides a card of its own
        if self.hidden.replace(model.hidden) != model.hidden {
            self.root.set_visible(!model.hidden);
        }
        self.description.set_label(&model.description);
        self.input.set(model);
        let dimmed = model.dimmed.as_ref();
        self.input.widget().set_sensitive(dimmed.is_none());
        self.input.labelled().set_sensitive(dimmed.is_none());
        self.reset.set_sensitive(model.resettable());
        // out of reach of the eye, still there for a screen reader, until the key is in the file
        self.reset.set_opacity(if model.resettable() { 1.0 } else { 0.0 });
        match dimmed {
            Some(_) => self.root.add_css_class("dimmed"),
            None => self.root.remove_css_class("dimmed"),
        }
        // why it is dimmed, in place of what the option is, or else why the file's value is not the
        // one shown, under it
        let why = dimmed.map(|dimmed| dimmed.why.clone()).or_else(|| {
            (model.error.as_ref()).map(|error| format!("{} {error}", gettext("O valor no arquivo não vale:")))
        });
        self.description
            .set_visible(dimmed.is_none() && !model.description.is_empty());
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
        sync_notice(&self.root);
    }
}

/// A page whose every line is dimmed for one reason says it once, under its title; each line keeps
/// it in its tip and for the screen reader, in place of its own text. Anything else leaves the
/// lines to say it. Called by whatever dims or undims a line, with that line.
pub(crate) fn sync_notice(line: &impl IsA<gtk::Widget>) {
    let Some(column) = std::iter::successors(line.parent(), |widget| widget.parent())
        .find(|widget| widget.has_css_class("page"))
    else {
        return;
    };
    let Some(notice) = std::iter::successors(column.first_child(), |widget| widget.next_sibling())
        .find_map(|widget| widget.has_css_class("page-notice").then(|| widget.downcast::<gtk::Label>().ok()).flatten())
    else {
        return;
    };
    let lines: Vec<(gtk::Widget, String)> = find::lines(0, &column)
        .into_iter()
        .filter_map(|found| match found.target {
            find::Target::Line(line) => Some(line),
            find::Target::Gear { .. } => None,
        })
        .map(|line| {
            let why = find::text_of(&line, "card-why").unwrap_or_default();
            let why = if line.has_css_class("dimmed") { why } else { String::new() };
            (line, why)
        })
        .collect();
    let said = lines.first().map(|(_, why)| why.clone()).filter(|why| !why.is_empty());
    let once = lines.len() > 1 && said.is_some() && lines.iter().all(|(_, why)| Some(why) == said.as_ref());
    notice.set_label(said.as_deref().filter(|_| once).unwrap_or_default());
    notice.set_visible(once);
    for (line, why) in &lines {
        line.set_tooltip_text(once.then_some(why.as_str()));
        match once {
            true => line.update_property(&[gtk::accessible::Property::Description(why)]),
            false => line.reset_property(gtk::AccessibleProperty::Description),
        }
        // a line that is not dimmed keeps the label as its own update left it (the file's error)
        if let Some(label) = find::label_of(line, "card-why").filter(|_| !why.is_empty()) {
            label.set_visible(!once);
        }
    }
}

/// The wallpaper in force, small, beside the choice of it: the Plumagem of the Tema, the user's
/// image or, with none, the colour. An image that is big is scaled down off the main loop, as it
/// is read; one that does not open shows an empty frame with the icon of a missing image, and says so.
struct Thumb {
    root: Clamp,
    picture: gtk::Picture,
    dir: PathBuf,
    /// What is shown or being read, so that the same is not read again.
    shown: RefCell<Option<(Option<Source>, [u8; 3])>>,
    /// The read that is waited for: an older one that ends later is dropped.
    reading: Cell<u32>,
}

/// Its width and height in logical pixels, 16 to 9 as the monitors are. It is read at twice that,
/// for a monitor at scale 2, and the width is held by the [`Clamp`]: the picture is as big as its
/// pixels otherwise.
const THUMB: (i32, i32) = (64, 36);

impl Thumb {
    fn new(dir: PathBuf) -> Rc<Self> {
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Fill).build();
        let root = Clamp::new(&picture, THUMB.0);
        root.add_css_class("wallpaper-thumb");
        root.set_size_request(THUMB.0, THUMB.1);
        root.set_valign(gtk::Align::Center);
        // the corners of the frame cut the picture
        root.set_overflow(gtk::Overflow::Hidden);
        root.set_accessible_role(gtk::AccessibleRole::Img);
        Rc::new(Self {
            root,
            picture,
            dir,
            shown: RefCell::default(),
            reading: Cell::new(0),
        })
    }

    /// Shows the image `value` of the key says: none for the Plumagem, `""` for the colour alone.
    fn show(self: &Rc<Self>, value: &Item) {
        let appearance = koema_config::load(&self.dir, &Appearance::default());
        let color = appearance.config.wallpaper.color;
        let source = match value.as_str() {
            None => Some(Source::Plumagem(koema_config::shell::chosen_color_scheme(&self.dir))),
            Some("") => None,
            // an absolute path replaces the folder
            Some(image) => Some(Source::File(self.dir.join(image))),
        };
        let key = (source.clone(), color);
        if self.shown.replace(Some(key.clone())).as_ref() == Some(&key) {
            return;
        }
        let name = koema_painel::appearance::image_label(value);
        let say = |text: String| {
            self.root.update_property(&[gtk::accessible::Property::Label(&text)]);
        };
        say(gettext("Miniatura do fundo: {name}").replace("{name}", &name));
        self.root.remove_css_class("missing");
        let reading = self.reading.get() + 1;
        self.reading.set(reading);
        let Some(source) = source else {
            // the colour, in the thumbnail's own proportion
            let pixels: Vec<u8> = color.repeat((THUMB.0 * THUMB.1) as usize);
            let bytes = glib::Bytes::from_owned(pixels);
            let stride = THUMB.0 as usize * 3;
            let texture = gdk::MemoryTexture::new(THUMB.0, THUMB.1, gdk::MemoryFormat::R8g8b8, &bytes, stride);
            self.picture.set_paintable(Some(&texture));
            return;
        };
        self.picture.set_paintable(None::<&gdk::Paintable>);
        let thumb = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let pixels = gio::spawn_blocking(move || read_scaled(&source)).await.ok().flatten();
            let Some(thumb) = thumb.upgrade().filter(|thumb| thumb.reading.get() == reading) else {
                return;
            };
            match pixels {
                Some((bytes, stride, alpha)) => {
                    let (width, height) = (THUMB.0 * 2, THUMB.1 * 2);
                    let format = if alpha {
                        gdk::MemoryFormat::R8g8b8a8
                    } else {
                        gdk::MemoryFormat::R8g8b8
                    };
                    let texture = gdk::MemoryTexture::new(width, height, format, &bytes, stride);
                    thumb.picture.set_paintable(Some(&texture));
                }
                None => {
                    thumb.root.add_css_class("missing");
                    let text = gettext("Miniatura do fundo: {name} (a imagem não abre)");
                    thumb
                        .root
                        .update_property(&[gtk::accessible::Property::Label(&text.replace("{name}", &name))]);
                }
            }
        });
    }
}

/// The pixels of `source` scaled to cover twice [`THUMB`] and cut to it at the middle, with the
/// length of a row and whether they have alpha; none for one that does not open.
/// shortcut: a big PNG is held whole while it is read (a JPEG is scaled as it is read); cap the
/// size if anyone has images that large.
fn read_scaled(source: &Source) -> Option<(glib::Bytes, usize, bool)> {
    let (width, height) = (THUMB.0 * 2, THUMB.1 * 2);
    let pixbuf = match source {
        Source::File(file) => {
            let (_, w, h) = Pixbuf::file_info(file)?;
            let scale = (f64::from(width) / f64::from(w)).max(f64::from(height) / f64::from(h));
            let to = |side: i32, wanted: i32| ((f64::from(side) * scale).ceil() as i32).max(wanted);
            Pixbuf::from_file_at_scale(file, to(w, width), to(h, height), false).ok()?
        }
        // 16 to 9, as the thumbnail is
        Source::Plumagem(scheme) => {
            let bytes = glib::Bytes::from_static(plumagem(*scheme));
            let stream = gio::MemoryInputStream::from_bytes(&bytes);
            Pixbuf::from_stream_at_scale(&stream, width, height, false, gio::Cancellable::NONE).ok()?
        }
    };
    let (x, y) = ((pixbuf.width() - width).max(0) / 2, (pixbuf.height() - height).max(0) / 2);
    let cut = pixbuf.new_subpixbuf(x, y, width.min(pixbuf.width()), height.min(pixbuf.height())).copy()?;
    // an image smaller than the thumbnail is not covered by the cut: made as big as it is
    let cut = if (cut.width(), cut.height()) == (width, height) {
        cut
    } else {
        cut.scale_simple(width, height, InterpType::Bilinear)?
    };
    let stride = usize::try_from(cut.rowstride()).ok()?;
    Some((cut.read_pixel_bytes(), stride, cut.has_alpha()))
}

/// A line's control, by the kind the model gives.
enum Input {
    Switch(gtk::Switch),
    Segmented(gtk::Box, Vec<(&'static str, gtk::ToggleButton)>),
    Choice(gtk::DropDown, Vec<&'static str>),
    /// With each row's value, as the list now has them.
    Names(gtk::DropDown, Rc<RefCell<Vec<String>>>),
    /// With each row's number of seconds, as the list now has them.
    Seconds(gtk::DropDown, Rc<RefCell<Vec<i64>>>),
    /// The slider with the number beside it, the slider itself, and its write waiting for a drag to
    /// settle.
    Slider(gtk::Box, gtk::Scale, Pending),
    /// Its box, the button that chooses an image, and the one that leaves the colour alone.
    Image(gtk::Box, gtk::Button, gtk::Button, Rc<Thumb>),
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
                let (root, scale) = slider(painel, (min, max, step), write, pending.clone());
                // the night light's temperature is drawn as what it does: from warm to none
                if model.path == ["night_light", "temperature"] {
                    scale.add_css_class("warmth");
                }
                Self::Slider(root, scale, pending)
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
                let thumb = Thumb::new(painel.dir.clone());
                root.append(&button);
                root.append(&colour);
                Self::Image(root, button, colour, thumb)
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
            Self::Slider(widget, ..) => widget.clone().upcast(),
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

    /// The widget the option's name is the accessible name of: the control that takes the keyboard.
    fn labelled(&self) -> gtk::Widget {
        match self {
            Self::Slider(_, scale, _) => scale.clone().upcast(),
            other => other.widget(),
        }
    }

    /// The keyboard on the control.
    fn focus(&self) {
        match self {
            Self::Slider(_, scale, _) => {
                scale.grab_focus();
            }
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
            Self::Image(_, button, ..) => {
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
            Self::Slider(_, _, pending) if is_pending(pending) => {}
            Self::Slider(_, scale, _) => {
                let number = item
                    .as_float()
                    .or_else(|| item.as_integer().map(|n| n as f64))
                    .unwrap_or_default();
                if scale.value() != number {
                    scale.set_value(number);
                }
            }
            Self::Image(_, button, colour, thumb) => {
                thumb.show(item);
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
        // no Tema in the file, or "", is the first one, the default
        let chosen = (model.value.as_str().filter(|theme| !theme.is_empty()))
            .or(choices.first().map(|choice| choice.value.as_str()));
        let mut shown = self.shown.borrow_mut();
        if shown.0 != *choices {
            clear(&self.rows);
            shown.1.clear();
            let mut first: Option<gtk::ToggleButton> = None;
            for choice in choices {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                // the name, and under it whether the Tema makes everything light or dark
                let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
                titles.set_valign(gtk::Align::Center);
                let name = gtk::Label::builder()
                    .label(&choice.name)
                    .xalign(0.0)
                    .width_chars(14)
                    .build();
                name.add_css_class("theme-name");
                titles.append(&name);
                if let Ok(tema) = &choice.tema {
                    let scheme = gtk::Label::builder()
                        .label(match tema.scheme {
                            ColorScheme::Light => gettext("Claro"),
                            ColorScheme::Dark => gettext("Escuro"),
                        })
                        .xalign(0.0)
                        .build();
                    scheme.add_css_class("card-description");
                    titles.append(&scheme);
                }
                row.append(&titles);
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
                        write(Some(value(&value_of)));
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
            if Some(choice.value.as_str()) == chosen && !button.is_active() {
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

/// How wide a slider is, and the room of the number beside it, which no value is wider than: the
/// slider does not move as the number changes.
const SLIDER_WIDTH: i32 = 200;
const NUMBER_CHARS: i32 = 5;

/// A [`Control::Slider`] with its number beside it: it stops only at its steps, and writes once a
/// drag settles, since every write has the Painel, Koema Comp and the Koema Shell read their files
/// again.
fn slider(
    painel: &Rc<Painel>,
    (min, max, step): (f64, f64, f64),
    write: Write,
    pending: Pending,
) -> (gtk::Box, gtk::Scale) {
    let integer = [min, max, step].iter().all(|n| n.fract() == 0.0);
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    scale.set_draw_value(false);
    scale.set_digits(if integer { 0 } else { 2 });
    scale.set_size_request(SLIDER_WIDTH, -1);
    scale.set_valign(gtk::Align::Center);
    // beside the text it has its width; on a strip of its own it takes the strip's
    scale.set_hexpand(true);
    // its last digit is where the controls of the other lines end
    let number = gtk::Label::builder()
        .width_chars(NUMBER_CHARS)
        .xalign(1.0)
        .build();
    number.add_css_class("slider-number");
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    root.append(&scale);
    root.append(&number);
    // what the screen reader says is the number shown ("1,25"), not a percentage of the range
    let said = {
        let number = number.clone();
        move |scale: &gtk::Scale| {
            let text = format!("{:.*}", scale.digits().max(0) as usize, scale.value());
            scale.update_property(&[gtk::accessible::Property::ValueText(&text)]);
            number.set_text(&text);
        }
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
    (root, scale)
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

/// The keyboard on the Galeria's way out of the file's error, if the page has a Galeria that says one:
/// where a search that led to one of its lines, all off, leaves it.
fn island_reason(rows: &[Row]) {
    for row in rows {
        if let Input::Island(island) = &row.input {
            island.focus_reason();
        }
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
    clock: gtk::Button,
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
        root.add_css_class("taskbar-stage");
        root.add_css_class(&scope);
        root.set_overflow(gtk::Overflow::Hidden);
        // the stage's colour is on a child, square, and the rounding is the root's alone: painted
        // by both, with its own softened edge each, the stage's colour showed at the rounded
        // corners, under the translucent bar, as a rim of darker pixels
        let fill = gtk::Box::new(gtk::Orientation::Vertical, 0);
        fill.add_css_class("taskbar-stage-fill");
        root.append(&fill);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        bar.add_css_class("taskbar");
        bar.set_can_target(false);
        bar.set_can_focus(false);
        let start = gtk::Image::new();
        start.add_css_class("taskbar-start-button");
        let apps = zones::zone("taskbar-apps");
        let workspaces = zones::taskbar_workspaces(&[true, false], |_| {});
        let clock = zones::taskbar_clock();
        clock.set_focusable(false);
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
        fill.append(&cut);
        let note = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .build();
        note.add_css_class("bar-note");
        fill.append(&note);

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
            Some(clock) => {
                zones::show_clock(&clock, &clock_text(shown.get()), "", None);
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
        // a box is of no role, and what is of no role has no name for a screen reader
        bar.root.set_accessible_role(gtk::AccessibleRole::Group);
        bar.root
            .update_property(&[gtk::accessible::Property::Label(&gettext(
                "Prévia da Barra de Tarefas",
            ))]);
        bar
    }

    /// Draws `tema` with `apps` pinned and the clock in `format`.
    fn draw(&self, tema: &Tema, apps: &[App], format: Clock) {
        // the bar is translucent: a light one needs a light desktop behind it, or it is drawn grey
        match tema.scheme {
            ColorScheme::Light => self.root.add_css_class("stage-light"),
            ColorScheme::Dark => self.root.remove_css_class("stage-light"),
        }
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
        for (at, app) in apps.iter().enumerate() {
            let button = zones::app_button(&app_icon(app), &app.name);
            button.set_focusable(false);
            // a sample of the Marcador de aplicativo aberto: the first app in front, the second
            // behind, the others not open
            let marker = match at {
                0 => Some(Marker {
                    focused: true,
                    several: false,
                }),
                1 => Some(Marker {
                    focused: false,
                    several: false,
                }),
                _ => None,
            };
            zones::show_app(&button, marker);
            // a sample is no app in front: nothing for a screen reader to say of its state
            button.update_property(&[gtk::accessible::Property::Description("")]);
            self.apps.append(&button);
        }
        self.format.set(format);
        zones::show_clock(&self.clock, &clock_text(format), "", None);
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
                zones::show_clock(&self.clock, &clock_text(preview.clock), "", None);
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
