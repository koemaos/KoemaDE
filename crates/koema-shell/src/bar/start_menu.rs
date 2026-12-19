//! The Menu Iniciar's button and Painel. Its real source, the system's app files, is
//! [`koema_shell::start_menu::installed`], read each time the Menu opens; what it shows for what
//! is typed is the model's, [`koema_shell::start_menu`]. The Menu is the search field, over the
//! pinned apps in a grid and every app by letter or, with something typed, the apps found; and a
//! foot with the user and the power buttons.

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
    sync::Arc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::LayerShell;
use koema_shell::{
    accounts,
    error_strip::Source,
    loja_index::{self, Record},
    pinned,
    start_menu::{self, Entry, Escape, Shown},
    theme::{BUILTIN, StartSymbol, Themes, load_symbol as load},
};
use wayland_client::protocol::wl_output::WlOutput;

mod store;

use super::{
    apps::{self, OpenApps},
    panel::{Panels, Place},
    power_menu::PowerMenus,
};

/// The freedesktop name of a start button's symbol in the icon theme: drawn only when the
/// Tema's symbol does not load.
const FALLBACK: &str = "start-here";

thread_local! {
    /// The symbol of the Tema in force, `None` when it did not load, and every bar's button.
    static SYMBOL: RefCell<(Option<gtk::Svg>, Vec<glib::WeakRef<gtk::Image>>)> = Default::default();
}

/// Shows the Menu Iniciar symbol of `themes`' Tema in force on every button, now and from now on.
/// A Tema's own file that does not load leaves Koema Escuro's.
pub fn follow_symbol(themes: &Themes) {
    let from_file = match themes.start_symbol() {
        StartSymbol::File(path) => std::fs::read(path)
            .map_err(|error| error.to_string())
            .and_then(|svg| load(&svg))
            .inspect_err(|error| report(&path.display().to_string(), error))
            .ok(),
        StartSymbol::Builtin(_) => None,
    };
    let builtin = match themes.start_symbol() {
        StartSymbol::Builtin(svg) => svg,
        StartSymbol::File(_) => BUILTIN[0].2,
    };
    let symbol = from_file.or_else(|| load(builtin).inspect_err(|error| report("Koema", error)).ok());
    SYMBOL.with_borrow_mut(|(shown, buttons)| {
        *shown = symbol;
        buttons.retain(|button| button.upgrade().inspect(|button| show(button, shown)).is_some());
    });
}

fn report(symbol: &str, error: &str) {
    eprintln!(
        "{} {symbol}: {error}",
        gettext("Koema Shell: o símbolo do botão Iniciar não carregou:")
    );
}

fn show(button: &gtk::Image, symbol: &Option<gtk::Svg>) {
    match symbol {
        Some(symbol) => button.set_paintable(Some(symbol)),
        None => button.set_icon_name(Some(FALLBACK)),
    }
}

/// What the Menu draws on besides the apps: the one Painel, the power menu of the Ajustes
/// rápidos, whose actions and question its foot reuses, and the own account.
#[derive(Clone)]
pub struct Parts {
    pub panels: Panels,
    pub powers: PowerMenus,
    pub account: accounts::dbus::Source,
    /// What shows the account, in each Menu that is open: told when the service says something
    /// new, and dropped once its Menu is gone.
    pub watchers: AccountWatchers,
}

pub type AccountWatchers = Rc<RefCell<Vec<Box<dyn Fn(&accounts::dbus::Source) -> bool>>>>;

/// The Menu Iniciar button of one bar: a click opens the Menu on that bar's monitor. Pinning
/// from the Menu to the bar needs `open_apps`.
pub fn button(parts: &Parts, open_apps: Option<OpenApps>) -> gtk::Image {
    let label = gettext("Menu Iniciar");
    let button = gtk::Image::builder()
        .tooltip_text(&label)
        .accessible_role(gtk::AccessibleRole::Button)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    button.add_css_class("taskbar-start-button");
    SYMBOL.with_borrow_mut(|(shown, buttons)| {
        show(&button, shown);
        buttons.push(button.downgrade());
    });
    let (menu_parts, weak) = (parts.clone(), button.downgrade());
    parts
        .panels
        .opens_at(&button, "start-menu", label, Place::Monitor, move || {
            let button = weak.upgrade().expect("the button that opens it is in its bar");
            content(&menu_parts, open_apps.clone(), button.upcast_ref())
        });
    button
}

/// Every bar's Menu Iniciar button, by its monitor, for the keyboard gesture.
#[derive(Clone, Default)]
pub struct Buttons(Rc<RefCell<Vec<Button>>>);

type Button = (WlOutput, glib::WeakRef<gtk::Widget>);

impl Buttons {
    /// Keeps `button`, of the bar on `monitor`, while that bar lasts.
    pub fn add(&self, button: &gtk::Image, monitor: &gdk::Monitor) {
        let output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()
            .and_then(|monitor| monitor.wl_output());
        let mut buttons = self.0.borrow_mut();
        buttons.retain(|(_, button)| button.upgrade().is_some());
        buttons.extend(output.map(|output| (output, button.upcast_ref::<gtk::Widget>().downgrade())));
    }

    /// The keyboard gesture: closes the Menu open on any bar, or else opens it on `output`'s.
    pub fn toggle(&self, parts: &Parts, open_apps: &OpenApps, output: &WlOutput) {
        let buttons: Vec<_> = self
            .0
            .borrow()
            .iter()
            .filter_map(|(on, button)| Some((on.clone(), button.upgrade()?)))
            .collect();
        if buttons.iter().any(|(_, button)| parts.panels.is_open(button)) {
            parts.panels.close();
        } else if let Some((_, button)) = buttons.iter().find(|(on, _)| on == output) {
            let open_apps = Some(open_apps.clone());
            let name = gettext("Menu Iniciar");
            parts
                .panels
                .toggle_at(button, "start-menu", &name, Place::Monitor, || {
                    content(parts, open_apps.clone(), button)
                });
        }
    }
}

/// The side of an app's icon in the grid, in the list, in a result and of the avatar, in px.
const GRID_ICON: i32 = 40;
const LIST_ICON: i32 = 28;
const RESULT_ICON: i32 = 32;
const AVATAR: i32 = 32;
/// The most characters of the user's name the foot has room for, beside the five buttons, with
/// the text at its largest (1,5 times).
const USER_NAME_CHARS: i32 = 20;
/// How long the typing pauses before the Menu looks in the Loja's index.
const STORE_PAUSE: std::time::Duration = std::time::Duration::from_millis(60);
/// The shortest a result may be: two lines of text and the room around them.
const RESULT_HEIGHT: i32 = 48;

/// The Menu: the search field over what it shows (the pinned apps and every app by letter, the
/// apps found, or that there are none), and the foot with the user and the power buttons. The
/// keyboard goes from the search field to the apps, the list and the foot by Tab and the arrows.
fn content(parts: &Parts, open_apps: Option<OpenApps>, opener: &gtk::Widget) -> gtk::Widget {
    let (entries, infos) = start_menu::installed();
    let bar = opener.root().and_downcast::<gtk::ApplicationWindow>();
    let monitor = bar.as_ref().and_then(|bar| bar.monitor());
    // the size of the monitor the bar is on; a common one when it is not known
    let screen = monitor
        .as_ref()
        .map_or((1280, 720), |m| (m.geometry().width(), m.geometry().height()));
    let width = start_menu::width(screen.0);
    let island = monitor.as_ref().map_or(0, crate::island_bars::height_on);
    let tallest = start_menu::max_height(screen.1, bar.map_or(48, |bar| bar.height()), island);

    let start_ids = match pinned::read_start(&koema_config::dir()) {
        Ok(Some(ids)) => ids,
        Ok(None) => pinned::start_default(&infos),
        Err(error) => {
            eprintln!("{} {error}", gettext("Koema Shell: erro no arquivo dos fixados:"));
            crate::errors::report(Source::Pinned, vec![error]);
            pinned::start_default(&infos)
        }
    };
    let letters = start_menu::by_letter(&entries);
    let all_ids: Vec<String> = letters
        .iter()
        .flat_map(|(_, apps)| apps.iter().map(|app| app.id.clone()))
        .collect();
    let menu = Rc::new(Menu {
        all_ids,
        entries: entries.clone(),
        infos,
        parts: parts.clone(),
        open_apps,
        cell_width: start_menu::cell_width(width),
        search: gtk::Entry::builder()
            .placeholder_text(gettext("Buscar aplicativos"))
            .primary_icon_name("system-search-symbolic")
            .primary_icon_activatable(false)
            .build(),
        stack: gtk::Stack::new(),
        pinned: gtk::Box::new(gtk::Orientation::Vertical, 0),
        grid: gtk::FlowBox::new(),
        all: gtk::ListBox::new(),
        results: gtk::ListBox::new(),
        results_box: gtk::Box::new(gtk::Orientation::Vertical, 0),
        store: gtk::Box::new(gtk::Orientation::Vertical, 0),
        store_list: gtk::ListBox::new(),
        store_ids: RefCell::default(),
        store_for: RefCell::default(),
        store_slots: RefCell::default(),
        store_timer: RefCell::default(),
        store_none: gtk::Label::new(Some(&gettext("Nenhum aplicativo instalado encontrado"))),
        store_index: RefCell::default(),
        store_text: RefCell::default(),
        store_have: RefCell::default(),
        installed_found: Cell::new(0),
        nothing: gtk::Label::new(Some(&gettext("Nenhum aplicativo encontrado"))),
        actions: gtk::PopoverMenu::from_model(None::<&gio::MenuModel>),
        start_ids: RefCell::new(start_ids),
        grid_ids: RefCell::default(),
        found: RefCell::default(),
        target: RefCell::default(),
        result_height: Cell::new(RESULT_HEIGHT),
        result_extra: Cell::new(0),
        footer: RefCell::default(),
        body: RefCell::default(),
    });
    // a plain entry: a search entry would take Esc, which closes the Menu
    menu.search.add_css_class("start-menu-search");
    menu.search
        .update_property(&[gtk::accessible::Property::Label(&gettext("Buscar aplicativos"))]);
    menu.actions.add_css_class("start-menu-app-menu");
    menu.nothing.add_css_class("start-menu-empty");

    // the pinned apps: a title and the grid, six to a line
    let title = section_title(&gettext("Fixados"));
    menu.grid.add_css_class("start-menu-grid");
    menu.grid.set_selection_mode(gtk::SelectionMode::None);
    menu.grid.set_homogeneous(true);
    menu.grid.set_min_children_per_line(start_menu::COLUMNS as u32);
    menu.grid.set_max_children_per_line(start_menu::COLUMNS as u32);
    menu.grid.set_halign(gtk::Align::Start);
    menu.grid
        .update_property(&[gtk::accessible::Property::Label(&gettext("Fixados"))]);
    menu.pinned.append(&title);
    menu.pinned.append(&menu.grid);

    // every app by letter: the letters are the list's own headers
    let all_title = section_title(&gettext("Todos os aplicativos"));
    menu.all.add_css_class("start-menu-list");
    menu.all.set_selection_mode(gtk::SelectionMode::None);
    menu.all
        .update_property(&[gtk::accessible::Property::Label(&gettext("Todos os aplicativos"))]);
    let mut letter_of_row = Vec::new();
    for (letter, apps) in &letters {
        for app in apps {
            menu.all.append(&menu.row(app));
            letter_of_row.push(letter.clone());
        }
    }
    menu.all.set_header_func(move |row, before| {
        let letter = |row: &gtk::ListBoxRow| letter_of_row.get(usize::try_from(row.index()).ok()?);
        let first = letter(row) != before.and_then(letter);
        match (first, row.header().is_some()) {
            (true, false) => row.set_header(Some(&letter_header(letter(row).map_or("", |l| l.as_str())))),
            (false, true) => row.set_header(None::<&gtk::Widget>),
            _ => {}
        }
    });

    let browse = gtk::Box::new(gtk::Orientation::Vertical, 0);
    browse.add_css_class("start-menu-browse");
    browse.append(&menu.pinned);
    browse.append(&all_title);
    browse.append(&menu.all);
    menu.show_pinned();

    menu.results.add_css_class("start-menu-results");
    menu.results
        .update_property(&[gtk::accessible::Property::Label(&gettext("Resultados da busca"))]);

    let scrolled = || {
        gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            // the lists inside take the keyboard: the window around them is no stop of its own, nameless
            .focusable(false)
            .build()
    };
    let (browse_scroll, results_scroll) = (scrolled(), scrolled());
    browse_scroll.set_child(Some(&browse));
    // the group "Na Loja", after every installed app; hidden until the index says something
    menu.store_none.add_css_class("start-menu-empty");
    menu.store_none.set_visible(false);
    menu.store_none.set_margin_top(8);
    menu.store_list.add_css_class("start-menu-results");
    menu.store_list.add_css_class("start-menu-store");
    menu.store_list
        .update_property(&[gtk::accessible::Property::Label(&gettext("Na Loja"))]);
    menu.store.append(&section_title(&gettext("Na Loja")));
    menu.store.append(&menu.store_list);
    menu.store.set_visible(false);
    menu.results_box.append(&menu.results);
    menu.results_box.append(&menu.store_none);
    menu.results_box.append(&menu.store);
    results_scroll.set_child(Some(&menu.results_box));
    menu.stack.add_named(&browse_scroll, Some("browse"));
    menu.stack.add_named(&results_scroll, Some("results"));
    menu.stack.add_named(&menu.nothing, Some("nothing"));

    let footer = parts.powers.footer(&menu.user_button());
    footer.add_css_class("start-menu-footer");
    *menu.footer.borrow_mut() = Some(footer.clone());

    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.add_css_class("start-menu");
    content.set_size_request(width, -1);
    // the foot's tone follows the Menu's rounded corners
    content.set_overflow(gtk::Overflow::Hidden);
    content.append(&menu.search);
    content.append(&footer);
    // what the body may take of the tallest the Menu is, once the search and the foot are
    let room = tallest - content.measure(gtk::Orientation::Vertical, width).1;
    content.insert_child_after(&menu.stack, Some(&menu.search));
    *menu.body.borrow_mut() = Some(Body {
        browse_scroll,
        browse,
        all_title,
        results_scroll,
        width,
        room,
    });
    menu.resize();
    menu.show("");
    // an account that may not install apps has no group, and nothing is read for it
    if accounts::parental::current().may_install() {
        let weak = Rc::downgrade(&menu);
        store::start(move |mut loaded| {
            if accounts::parental::current().has_age() {
                accounts::parental::set_ages(&loaded.index.records, &loaded.ages);
            }
            // only the Controle parental needs them
            loaded.ages = Vec::new();
            if let Some(menu) = weak.upgrade() {
                *menu.store_index.borrow_mut() = Some(Arc::new(loaded));
                let text = menu.store_text.borrow().clone();
                menu.fill_store(&text);
            }
        });
    }

    menu.search.connect_map(|search| {
        search.grab_focus();
    });
    let weak = Rc::downgrade(&menu);
    menu.search.connect_changed(move |search| {
        if let Some(menu) = weak.upgrade() {
            menu.show(&search.text());
        }
    });
    let weak = Rc::downgrade(&menu);
    menu.search.connect_activate(move |_| {
        if let Some(menu) = weak.upgrade() {
            menu.launch_found();
        }
    });
    let weak = Rc::downgrade(&menu);
    menu.results.connect_row_activated(move |results, row| {
        results.select_row(Some(row));
        if let Some(menu) = weak.upgrade() {
            menu.store_list.unselect_all();
            menu.launch_found();
        }
    });
    let weak = Rc::downgrade(&menu);
    menu.store_list.connect_row_activated(move |_, row| {
        if let Some(menu) = weak.upgrade() {
            menu.open_store_row(row);
        }
    });
    let weak = Rc::downgrade(&menu);
    menu.all.connect_row_activated(move |_, row| {
        let Some(menu) = weak.upgrade() else { return };
        let id = usize::try_from(row.index())
            .ok()
            .and_then(|at| menu.all_ids.get(at));
        if let Some(id) = id {
            menu.launch(id, row.upcast_ref());
        }
    });
    let weak = Rc::downgrade(&menu);
    menu.grid.connect_child_activated(move |_, child| {
        let Some(menu) = weak.upgrade() else { return };
        let at = usize::try_from(child.index()).ok();
        let id = at.and_then(|at| menu.grid_ids.borrow().get(at).cloned());
        if let Some(id) = id {
            menu.launch(&id, child.upcast_ref());
        }
    });

    // Esc empties the search before it closes the Menu; the arrows leave the search field for what
    // the Menu shows; the menu key opens the app's menu; a letter typed with the keyboard on an
    // app goes to the search
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&menu);
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(menu) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let typed = key.to_unicode().filter(|c| !c.is_control() && *c != ' ');
        let plain = !state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK);
        match key {
            gdk::Key::Escape if start_menu::escape(&menu.search.text()) == Escape::Clear => {
                menu.search.set_text("");
                menu.search.grab_focus();
            }
            gdk::Key::Down if menu.search_focused() => menu.arrow_in_search(1),
            gdk::Key::Up if menu.search_focused() => menu.arrow_in_search(-1),
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab if plain => {
                menu.tab(key == gdk::Key::ISO_Left_Tab || state.contains(gdk::ModifierType::SHIFT_MASK))
            }
            gdk::Key::Left | gdk::Key::Right | gdk::Key::Up | gdk::Key::Down
                if plain && menu.in_grid(key) => {}
            gdk::Key::Menu => menu.popup(),
            gdk::Key::F10 if state.contains(gdk::ModifierType::SHIFT_MASK) => menu.popup(),
            _ => match typed {
                Some(letter) if plain && !menu.search_focused() => {
                    menu.search.grab_focus_without_selecting();
                    menu.search.insert_text(&letter.to_string(), &mut -1);
                    menu.search.set_position(-1);
                }
                _ => return glib::Propagation::Proceed,
            },
        }
        glib::Propagation::Stop
    });
    content.add_controller(keys);

    // the right click, on an app of the grid, of the list or of the results
    for list in [
        menu.grid.upcast_ref::<gtk::Widget>(),
        menu.all.upcast_ref(),
        menu.results.upcast_ref(),
    ] {
        let right = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let weak = Rc::downgrade(&menu);
        right.connect_pressed(move |right, _, x, y| {
            let (Some(menu), Some(list)) = (weak.upgrade(), right.widget()) else {
                return;
            };
            if let Some((id, app)) = menu.app_at(&list, x, y) {
                menu.popup_for(&id, &app);
            }
        });
        list.add_controller(right);
    }
    // the content box lets it go when the Menu closes
    menu.actions.set_parent(&content);
    let group = gio::SimpleActionGroup::new();
    for (name, on_bar) in [("pin", true), ("pin-start", false)] {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(&menu);
        action.connect_activate(move |_, _| {
            let Some(menu) = weak.upgrade() else { return };
            let id = menu.target.borrow().clone();
            menu.toggle_pinned(on_bar);
            // once the app's menu has closed: the keyboard goes back to the app, which may have
            // moved from the grid to the list
            glib::idle_add_local_once(move || {
                if let Some(id) = id {
                    menu.focus_app(&id);
                }
            });
        });
        group.add_action(&action);
    }
    content.insert_action_group("start-menu", Some(&group));
    // the Menu lives as long as its content; its handlers hold it weakly
    content.connect_destroy(move |_| {
        let _ = &menu;
    });
    content.upcast()
}

/// The buttons shown and free in `widget`, in order.
fn buttons_in(widget: &gtk::Widget, found: &mut Vec<gtk::Button>) {
    let mut child = widget.first_child();
    while let Some(this) = child {
        if this.is_visible() && this.is_sensitive() {
            match this.downcast_ref::<gtk::Button>() {
                Some(button) => found.push(button.clone()),
                None => buttons_in(&this, found),
            }
        }
        child = this.next_sibling();
    }
}

fn section_title(text: &str) -> gtk::Label {
    let title = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    title.add_css_class("start-menu-section");
    title
}

fn letter_header(letter: &str) -> gtk::Label {
    let header = gtk::Label::builder()
        .label(letter)
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    header.add_css_class("start-menu-letter");
    header
}

/// What the Menu's height is made of, to size it again when the grid changes.
struct Body {
    browse_scroll: gtk::ScrolledWindow,
    browse: gtk::Box,
    all_title: gtk::Label,
    results_scroll: gtk::ScrolledWindow,
    width: i32,
    /// What the body may take of the tallest the Menu is.
    room: i32,
}

struct Menu {
    entries: Vec<Entry>,
    /// Each entry's app, in the same order.
    infos: Vec<gio::AppInfo>,
    parts: Parts,
    open_apps: Option<OpenApps>,
    cell_width: i32,
    search: gtk::Entry,
    stack: gtk::Stack,
    /// The pinned apps' title and grid; hidden with none.
    pinned: gtk::Box,
    grid: gtk::FlowBox,
    all: gtk::ListBox,
    results: gtk::ListBox,
    /// What the results' page scrolls: the results, a note when no installed app was found, and the
    /// group "Na Loja".
    results_box: gtk::Box,
    nothing: gtk::Label,
    /// The group "Na Loja" (its title and list), the list, the id of each row, the note over it
    /// when no installed app was found, and what the search asks of the index.
    store: gtk::Box,
    store_list: gtk::ListBox,
    store_ids: RefCell<Vec<String>>,
    /// The text the group on show was found for.
    store_for: RefCell<String>,
    store_slots: RefCell<Vec<store::Slot>>,
    /// The wait before the group is asked for, while keys keep coming.
    store_timer: RefCell<Option<glib::SourceId>>,
    store_none: gtk::Label,
    /// The index the Loja wrote, once read; the text the group is wanted for ("" when browsing); the
    /// apps installed (asked for at the first search); how many installed apps the search found.
    store_index: RefCell<Option<Arc<store::Loaded>>>,
    store_text: RefCell<String>,
    store_have: RefCell<Option<Arc<HashSet<String>>>>,
    installed_found: Cell<usize>,
    /// The menu of an app.
    actions: gtk::PopoverMenu,
    /// The ids pinned to the Menu, as the file lists them, apps not installed too.
    start_ids: RefCell<Vec<String>>,
    /// The ids of the grid, in its order.
    grid_ids: RefCell<Vec<String>>,
    /// The ids of every app, in the list's order.
    all_ids: Vec<String>,
    /// The ids found, in the results' order.
    found: RefCell<Vec<String>>,
    /// The app whose menu is open.
    target: RefCell<Option<String>>,
    /// How tall a result is: the Menu's height is a whole number of them, the first
    /// `result_extra` of which are a pixel taller to take up what is left of it.
    result_height: Cell<i32>,
    result_extra: Cell<i32>,
    /// The foot, with the user and the power buttons.
    footer: RefCell<Option<gtk::Box>>,
    body: RefCell<Option<Body>>,
}

impl Menu {
    fn info(&self, id: &str) -> Option<&gio::AppInfo> {
        let at = self.entries.iter().position(|entry| entry.id == id)?;
        Some(&self.infos[at])
    }

    fn icon(&self, id: &str, size: i32) -> gtk::Image {
        let image = match self.info(id).and_then(|info| info.icon()) {
            Some(icon) => gtk::Image::from_gicon(&icon),
            None => gtk::Image::from_icon_name("application-x-executable"),
        };
        image.set_pixel_size(size);
        image
    }

    /// An app of the list: its icon and its name.
    fn row(&self, entry: &Entry) -> gtk::ListBoxRow {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.add_css_class("start-menu-app");
        content.append(&self.icon(&entry.id, LIST_ICON));
        let name = gtk::Label::new(Some(&entry.name));
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_xalign(0.0);
        content.append(&name);
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        row.update_property(&[gtk::accessible::Property::Label(&entry.name)]);
        row
    }

    /// The `at`th app found: its icon, its name and, under it, what its app file says it is.
    fn result(&self, entry: &Entry, at: usize) -> gtk::ListBoxRow {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.add_css_class("start-menu-result");
        content.append(&self.icon(&entry.id, RESULT_ICON));
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.set_valign(gtk::Align::Center);
        let label = |text: &str, class: &str| {
            let label = gtk::Label::new(Some(text));
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_xalign(0.0);
            label.add_css_class(class);
            label
        };
        text.append(&label(&entry.name, "start-menu-result-name"));
        if let Some(description) = entry.description.as_deref() {
            text.append(&label(description, "start-menu-result-description"));
        }
        content.append(&text);
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        let extra = i32::from(i32::try_from(at).is_ok_and(|at| at < self.result_extra.get()));
        row.set_height_request(self.result_height.get() + extra);
        row.update_property(&[gtk::accessible::Property::Label(&entry.name)]);
        row
    }

    /// A pinned app of the grid: the icon and, under it, the name, in two lines at most.
    fn cell(&self, entry: &Entry) -> gtk::FlowBoxChild {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.add_css_class("start-menu-cell");
        let icon = self.icon(&entry.id, GRID_ICON);
        icon.set_halign(gtk::Align::Center);
        content.append(&icon);
        let name = self.cell_name(&entry.name);
        content.append(&name);
        let child = gtk::FlowBoxChild::new();
        child.set_child(Some(&content));
        child.set_size_request(self.cell_width, -1);
        child.update_property(&[gtk::accessible::Property::Label(&entry.name)]);
        child
    }

    /// The name under a pinned app: in two lines that break between words. A wrapped label is
    /// never narrower than its longest word, so a word wider than the cell's room (the text at its
    /// largest, a long name) would widen the Menu, and breaking it in two is no better: such a name
    /// is one line, cut with an ellipsis. The room is the cell's less the Tema's 4 px at each side.
    fn cell_name(&self, text: &str) -> gtk::Label {
        let name = |wrap: bool| {
            let label = gtk::Label::builder()
                .label(text)
                .wrap(wrap)
                .wrap_mode(gtk::pango::WrapMode::Word)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .justify(gtk::Justification::Center)
                .max_width_chars(1)
                .valign(gtk::Align::Start)
                // the first line of every name at the top of the two lines the cell keeps for it
                .yalign(0.0)
                .build();
            if wrap {
                label.set_lines(2);
            } else {
                label.set_width_chars(1);
            }
            label.add_css_class("start-menu-cell-name");
            label
        };
        let wrapped = name(true);
        match wrapped.measure(gtk::Orientation::Horizontal, -1).0 > self.cell_width - 8 {
            true => name(false),
            false => wrapped,
        }
    }

    /// The grid, from the ids pinned now; the section goes when there are none.
    fn show_pinned(&self) {
        self.grid.remove_all();
        let start_ids = self.start_ids.borrow();
        let pinned = start_menu::pinned_apps(&self.entries, &start_ids);
        for entry in &pinned {
            self.grid.append(&self.cell(entry));
        }
        self.pinned.set_visible(!pinned.is_empty());
        *self.grid_ids.borrow_mut() = pinned.into_iter().map(|entry| entry.id.clone()).collect();
    }

    /// Sizes the body again: the browsing, then the results as tall as it.
    fn resize(&self) {
        let body = self.body.borrow();
        let Some(body) = &*body else { return };
        let letters = start_menu::by_letter(&self.entries);
        let height = self.size_browse(
            &body.browse_scroll,
            &body.browse,
            &body.all_title,
            &letters,
            body.width,
            body.room,
        );
        self.size_results(&body.results_scroll, height, body.width);
    }

    /// Makes the browsing as tall as the Menu has room for, ending at the bottom of a row of the
    /// list, so that none is cut in half where it rests; gives that height. `room`: what the Menu
    /// has for the body.
    fn size_browse(
        &self,
        scroll: &gtk::ScrolledWindow,
        browse: &gtk::Box,
        title: &gtk::Label,
        letters: &[(String, Vec<&Entry>)],
        width: i32,
        room: i32,
    ) -> i32 {
        let measure = |widget: &gtk::Widget| widget.measure(gtk::Orientation::Vertical, width).1;
        let row = self
            .all
            .row_at_index(0)
            .map_or(0, |row| measure(row.upcast_ref()));
        let header = measure(letter_header("A").upcast_ref());
        let mut bottom = measure(self.pinned.upcast_ref()) + measure(title.upcast_ref());
        let mut bottoms = Vec::new();
        for (_, apps) in letters {
            bottom += header;
            for _ in apps {
                bottom += row;
                bottoms.push(bottom);
            }
        }
        // the whole of it when it fits, as the browsing measures itself
        let height = match measure(browse.upcast_ref()).max(bottom) <= room {
            true => measure(browse.upcast_ref()).max(bottom),
            false => start_menu::snap(&bottoms, room),
        };
        scroll.set_max_content_height(height);
        height
    }

    /// The results as tall as the browsing, in a whole number of rows too: each a little taller
    /// than the least a result is (the text's size makes it more than [`RESULT_HEIGHT`] when it
    /// is large), if need be.
    fn size_results(&self, scroll: &gtk::ScrolledWindow, height: i32, width: i32) {
        scroll.set_max_content_height(height);
        let rows = (height / self.least_result(width)).max(1);
        self.result_height.set(height / rows);
        self.result_extra.set(height % rows);
    }

    /// How tall a result with its description is at the least, as the Tema and the text's size
    /// make it: measured on one put in the list, for the Tema's rules to reach it, and taken out.
    fn least_result(&self, width: i32) -> i32 {
        let entry = Entry {
            id: String::new(),
            name: "A".to_owned(),
            generic_name: None,
            keywords: Vec::new(),
            description: Some("A".to_owned()),
        };
        let sample = self.result(&entry, usize::MAX);
        sample.set_height_request(-1);
        self.results.append(&sample);
        let height = sample.measure(gtk::Orientation::Vertical, width).1;
        self.results.remove(&sample);
        height.max(RESULT_HEIGHT)
    }

    /// What the search field says, shown: the pinned apps and the list, the apps found with the
    /// first chosen, or that there are none. The group "Na Loja" comes after, once these are on the
    /// screen.
    fn show(self: &Rc<Self>, text: &str) {
        let shown = start_menu::shown(&self.entries, text);
        match &shown {
            Shown::Browse => {}
            Shown::Found(found) => {
                self.results.remove_all();
                for (at, entry) in found.iter().enumerate() {
                    self.results.append(&self.result(entry, at));
                }
                self.results.select_row(self.results.row_at_index(0).as_ref());
                if let Some(scroll) = self.results_scroll() {
                    scroll.vadjustment().set_value(0.0);
                }
            }
            Shown::NothingFound => self.results.remove_all(),
        }
        self.installed_found.set(match &shown {
            Shown::Found(found) => found.len(),
            _ => 0,
        });
        *self.found.borrow_mut() = match shown {
            Shown::Found(found) => found.into_iter().map(|entry| entry.id.clone()).collect(),
            _ => Vec::new(),
        };
        // what was chosen in the group is not, for another text
        self.store_list.unselect_all();
        let browsing = text.trim().is_empty();
        *self.store_text.borrow_mut() = if browsing { String::new() } else { text.to_owned() };
        if browsing {
            self.stack.set_visible_child_name("browse");
            return;
        }
        // the group on show is of an older text: it stays while the text only grows or shrinks (it
        // is what the next answer will mostly be), and goes when the text is another
        let shown = self.store_for.borrow().clone();
        if !self.store_ids.borrow().is_empty() && !(text.starts_with(&shown) || shown.starts_with(text)) {
            self.show_store(Vec::new(), text);
        }
        self.arrange();
        // the group is asked for once the typing pauses, never before the installed apps are drawn:
        // a key that comes sooner takes the place of this one
        if let Some(pending) = self.store_timer.borrow_mut().take() {
            pending.remove();
        }
        let (weak, text) = (Rc::downgrade(self), text.to_owned());
        let timer = glib::timeout_add_local_once(STORE_PAUSE, move || {
            if let Some(menu) = weak.upgrade() {
                menu.store_timer.borrow_mut().take();
                menu.fill_store(&text);
            }
        });
        *self.store_timer.borrow_mut() = Some(timer);
    }

    /// The page for what is typed: the results (the installed apps, the group, or both) or that
    /// there are none.
    fn arrange(&self) {
        if self.store_text.borrow().is_empty() {
            return;
        }
        let in_store = !self.store_ids.borrow().is_empty();
        self.store.set_visible(in_store);
        self.store_none.set_visible(in_store && self.installed_found.get() == 0);
        let page = match self.installed_found.get() > 0 || in_store {
            true => "results",
            false => "nothing",
        };
        self.stack.set_visible_child_name(page);
    }

    /// Looks in the index for `text`, if it is still what is typed, away from the main loop: an
    /// answer for an older text is dropped. Two letters at least; nothing when the index is not read
    /// (yet) or the account may not install.
    fn fill_store(self: &Rc<Self>, text: &str) {
        if *self.store_text.borrow() != text {
            return;
        }
        let control = accounts::parental::current();
        let index = self.store_index.borrow().clone().filter(|_| control.may_install());
        let Some(index) = index else {
            self.show_store(Vec::new(), text);
            return;
        };
        let have = self
            .store_have
            .borrow_mut()
            .get_or_insert_with(|| Arc::new(store::installed_keys()))
            .clone();
        let (weak, wanted) = (Rc::downgrade(self), text.to_owned());
        glib::spawn_future_local(async move {
            let asked = wanted.clone();
            let found = gio::spawn_blocking(move || {
                let found = loja_index::search(&index.index, &asked, &have, index.flatpak_on, &|rating| control.allows_rating(rating), store::MAX)
                    .into_iter()
                    .cloned()
                    .collect();
                store::with_icons(found, &loja_index::catalogue_dir())
            })
            .await
            .unwrap_or_default();
            if let Some(menu) = weak.upgrade().filter(|menu| *menu.store_text.borrow() == wanted) {
                menu.show_store(found, &wanted);
            }
        });
    }

    /// The group as `found` says; the same apps as before leave it as it is. The three rows are
    /// made once, when the first app is found, and filled again after that.
    fn show_store(&self, found: Vec<(Record, Option<gdk::Texture>)>, text: &str) {
        *self.store_for.borrow_mut() = text.to_owned();
        let ids: Vec<String> = found.iter().map(|(record, _)| record.id.clone()).collect();
        if ids != *self.store_ids.borrow() {
            let mut slots = self.store_slots.borrow_mut();
            if slots.is_empty() && !found.is_empty() {
                for _ in 0..store::MAX {
                    let slot = store::Slot::new(self.opener());
                    self.store_list.append(&slot.row);
                    slots.push(slot);
                }
            }
            for (at, slot) in slots.iter().enumerate() {
                match found.get(at) {
                    Some((record, picture)) => slot.fill(record, picture.as_ref()),
                    None => slot.hide(),
                }
            }
            *self.store_ids.borrow_mut() = ids;
        }
        self.arrange();
    }

    /// What "Instalar" does: opens the app's page in the Loja, which the Menu does not wait for.
    fn opener(&self) -> impl Fn(&str) + 'static {
        let panels = self.parts.panels.clone();
        move |id: &str| {
            if loja_index::valid_id(id) {
                let started = accounts::parental::launch_command(&format!("koema-loja --aplicativo {id}"));
                if let Err(error) = started {
                    eprintln!("{} {error}", gettext("Koema Shell: não abriu a Loja:"));
                }
            }
            panels.close();
        }
    }

    fn open_store_row(&self, row: &gtk::ListBoxRow) {
        let id = usize::try_from(row.index()).ok().and_then(|at| self.store_ids.borrow().get(at).cloned());
        if let Some(id) = id {
            (self.opener())(&id);
        }
    }

    /// What Tab goes through, in order, each a region and the widget that takes the keyboard when
    /// Tab comes to it: the search field, the pinned apps, the list (or the results), and each
    /// button of the foot. The arrows go through what is in a region.
    fn stops(&self) -> Vec<(gtk::Widget, gtk::Widget)> {
        let both = |region: &gtk::Widget, target: &gtk::Widget| (region.clone(), target.clone());
        let mut stops = vec![both(self.search.upcast_ref(), self.search.upcast_ref())];
        match self.stack.visible_child_name().as_deref() {
            Some("browse") => {
                if let Some(first) = self.grid.child_at_index(0).filter(|_| self.pinned.is_visible()) {
                    stops.push(both(self.grid.upcast_ref(), first.upcast_ref()));
                }
                if let Some(first) = self.all.row_at_index(0) {
                    stops.push(both(self.all.upcast_ref(), first.upcast_ref()));
                }
            }
            Some("results") => {
                let row = self
                    .results
                    .selected_row()
                    .or_else(|| self.results.row_at_index(0));
                if let Some(row) = row {
                    stops.push(both(self.results.upcast_ref(), row.upcast_ref()));
                }
                if let Some(first) = self.store_list.row_at_index(0).filter(|_| self.store.is_visible()) {
                    stops.push(both(self.store_list.upcast_ref(), first.upcast_ref()));
                }
            }
            _ => {}
        }
        let mut buttons = Vec::new();
        if let Some(footer) = &*self.footer.borrow() {
            buttons_in(footer.upcast_ref(), &mut buttons);
        }
        stops.extend(
            buttons
                .iter()
                .map(|button| both(button.upcast_ref(), button.upcast_ref())),
        );
        stops
    }

    /// An arrow with the keyboard on a pinned app: it goes to the one at the left, the right, above
    /// or below, in the grid's two dimensions; leaving the grid at the top it goes to the search
    /// field, at the bottom to the list. `false` when the keyboard is not in the grid.
    fn in_grid(&self, arrow: gdk::Key) -> bool {
        let focus = self.search.root().and_then(|root| root.focus());
        let child = focus.and_then(|focus| focus.ancestor(gtk::FlowBoxChild::static_type()));
        let Some(child) = child.and_downcast::<gtk::FlowBoxChild>() else {
            return false;
        };
        if child.parent().as_ref() != Some(self.grid.upcast_ref()) {
            return false;
        }
        let columns = start_menu::COLUMNS as i32;
        let (at, count) = (child.index(), self.grid_ids.borrow().len() as i32);
        let next = match arrow {
            gdk::Key::Left => Some((at - 1).max(0)),
            gdk::Key::Right => Some((at + 1).min(count - 1)),
            gdk::Key::Up if at >= columns => Some(at - columns),
            // a line below that is not whole: its last app
            gdk::Key::Down if at + columns < count => Some(at + columns),
            gdk::Key::Down if at / columns < (count - 1) / columns => Some(count - 1),
            _ => None,
        };
        match (next, arrow) {
            (Some(next), _) => {
                if let Some(next) = self.grid.child_at_index(next) {
                    next.grab_focus();
                }
            }
            (None, gdk::Key::Up) => {
                self.search.grab_focus();
            }
            (None, _) => {
                if let Some(first) = self.all.row_at_index(0) {
                    first.grab_focus();
                }
            }
        }
        true
    }

    /// Tab, or Shift+Tab (`back`): the keyboard goes to the next stop, round to the first.
    fn tab(&self, back: bool) {
        let stops = self.stops();
        let focus = self.search.root().and_then(|root| root.focus());
        let at = focus.and_then(|focus| {
            stops
                .iter()
                .position(|(region, _)| &focus == region || focus.is_ancestor(region))
        });
        let next = match (at, back) {
            (Some(at), false) => (at + 1) % stops.len(),
            (Some(at), true) => (at + stops.len() - 1) % stops.len(),
            (None, _) => 0,
        };
        stops[next].1.grab_focus();
    }

    /// Whether the keyboard is in the search field: its text, a part of it, has the focus.
    fn search_focused(&self) -> bool {
        let focus = self.search.root().and_then(|root| root.focus());
        focus.is_some_and(|focus| {
            &focus == self.search.upcast_ref::<gtk::Widget>() || focus.is_ancestor(&self.search)
        })
    }

    fn results_scroll(&self) -> Option<gtk::ScrolledWindow> {
        self.results
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast()
    }

    /// The id of the app chosen among the results.
    fn selected(&self) -> Option<String> {
        let at = self.results.selected_row()?.index();
        self.found.borrow().get(usize::try_from(at).ok()?).cloned()
    }

    /// Down or Up in the search field: among the results, chooses the next or the previous; with
    /// nothing typed, Down takes the keyboard to the first app.
    fn arrow_in_search(&self, by: i32) {
        if self.stack.visible_child_name().as_deref() == Some("results") {
            self.select_by(by);
        } else if by > 0 {
            let first: Option<gtk::Widget> = match self.grid.child_at_index(0) {
                Some(child) => Some(child.upcast()),
                None => self.all.row_at_index(0).map(|row| row.upcast()),
            };
            if let Some(first) = first {
                first.grab_focus();
            }
        }
    }

    /// Chooses the result `by` rows below the chosen one, or above, scrolled into view; after the
    /// last installed app comes the group "Na Loja", and back.
    fn select_by(&self, by: i32) {
        if let Some(row) = self.store_list.selected_row() {
            let found = i32::try_from(self.found.borrow().len()).unwrap_or(0);
            match (self.store_row(row.index() + by), by < 0) {
                (Some(next), _) => self.choose(&self.store_list, &next),
                (None, true) if found > 0 => self.choose_result(self.results.row_at_index(found - 1)),
                _ => {}
            }
            return;
        }
        let at = self.results.selected_row().map_or(0, |row| row.index() + by);
        match self.results.row_at_index(at) {
            Some(row) => self.choose(&self.results, &row),
            None if by > 0 => {
                if let Some(first) = self.store_row(0) {
                    self.choose(&self.store_list, &first);
                }
            }
            None => {}
        }
    }

    /// The `at`th app of the group, if it shows one there (the rows that are not used are hidden).
    fn store_row(&self, at: i32) -> Option<gtk::ListBoxRow> {
        let shown = i32::try_from(self.store_ids.borrow().len()).unwrap_or(0);
        self.store_list.row_at_index(at).filter(|_| (0..shown).contains(&at))
    }

    fn choose_result(&self, row: Option<gtk::ListBoxRow>) {
        if let Some(row) = row {
            self.choose(&self.results, &row);
        }
    }

    /// Chooses `row` of `list` (the results or the group), the other list having none, in sight.
    fn choose(&self, list: &gtk::ListBox, row: &gtk::ListBoxRow) {
        let other = if list == &self.store_list { &self.results } else { &self.store_list };
        other.unselect_all();
        list.select_row(Some(row));
        if let (Some(bounds), Some(scroll)) = (row.compute_bounds(&self.results_box), self.results_scroll()) {
            let (top, bottom) = (bounds.y(), bounds.y() + bounds.height());
            scroll.vadjustment().clamp_page(top.into(), bottom.into());
        }
    }

    /// Opens the app `id`, from `from`, which was chosen, and closes the Menu.
    fn launch(&self, id: &str, from: &gtk::Widget) {
        // an app typed for and opened before the frame that lays it out has no place yet: the
        // window opens from the search field
        let from = match from.width() > 0 && from.height() > 0 {
            true => from,
            false => self.search.upcast_ref(),
        };
        match (self.info(id), &self.open_apps) {
            (Some(info), Some(open_apps)) => open_apps.launch_info(info, Some(from)),
            (Some(info), None) => apps::launch(info, None),
            (None, _) => {}
        }
        // after the launch: Koema Comp is told the place while the Menu is there
        self.parts.panels.close();
    }

    /// Opens the app chosen among the results.
    fn launch_found(&self) {
        if let Some(row) = self.store_list.selected_row() {
            self.open_store_row(&row);
            return;
        }
        if let (Some(id), Some(row)) = (self.selected(), self.results.selected_row()) {
            self.launch(&id, row.upcast_ref());
        }
    }

    /// The id and the widget of the app at `(x, y)` of `list`, the grid, the list or the results.
    fn app_at(&self, list: &gtk::Widget, x: f64, y: f64) -> Option<(String, gtk::Widget)> {
        if list == self.grid.upcast_ref::<gtk::Widget>() {
            let child = self.grid.child_at_pos(x as i32, y as i32)?;
            let id = self
                .grid_ids
                .borrow()
                .get(usize::try_from(child.index()).ok()?)?
                .clone();
            return Some((id, child.upcast()));
        }
        let (list, ids) = if list == self.all.upcast_ref::<gtk::Widget>() {
            (&self.all, self.all_ids.clone())
        } else {
            (&self.results, self.found.borrow().clone())
        };
        let row = list.row_at_y(y as i32)?;
        Some((ids.get(usize::try_from(row.index()).ok()?)?.clone(), row.upcast()))
    }

    /// The id and the widget of the app the keyboard is on: the chosen result while it is in the
    /// search field, else the app that has the focus.
    fn focused_app(&self) -> Option<(String, gtk::Widget)> {
        let focus = self.search.root()?.focus()?;
        if let Some(child) = focus.ancestor(gtk::FlowBoxChild::static_type()) {
            let at = usize::try_from(child.downcast_ref::<gtk::FlowBoxChild>()?.index()).ok()?;
            return Some((self.grid_ids.borrow().get(at)?.clone(), child));
        }
        if let Some(row) = focus.ancestor(gtk::ListBoxRow::static_type()) {
            let list = row.parent()?;
            // the apps of the Loja are not installed: no menu of pins for them
            if &list == self.store_list.upcast_ref::<gtk::Widget>() {
                return None;
            }
            let at = usize::try_from(row.downcast_ref::<gtk::ListBoxRow>()?.index()).ok()?;
            let id = match &list == self.all.upcast_ref::<gtk::Widget>() {
                true => self.all_ids.get(at)?.clone(),
                false => self.found.borrow().get(at)?.clone(),
            };
            return Some((id, row));
        }
        let row = self.results.selected_row()?;
        Some((self.selected()?, row.upcast()))
    }

    fn popup(&self) {
        if let Some((id, app)) = self.focused_app() {
            self.popup_for(&id, &app);
        }
    }

    /// The menu of the app `id`, whose widget is `app`: pin it to the Barra de Tarefas and to the
    /// Menu, or take it out.
    fn popup_for(&self, id: &str, app: &gtk::Widget) {
        let parent = self.actions.parent().expect("set in content");
        // shortcut: an app scrolled out of sight gets its menu at the edge of what shows; fine
        // while the keys keep the app in sight
        let Some(at) = app.compute_bounds(&parent) else {
            return;
        };
        let items = gio::Menu::new();
        if let Some(open_apps) = &self.open_apps {
            let label = match open_apps.is_pinned(id) {
                true => gettext("Desafixar da Barra de Tarefas"),
                false => gettext("Fixar na Barra de Tarefas"),
            };
            items.append(Some(&label), Some("start-menu.pin"));
        }
        let label = match self.start_ids.borrow().iter().any(|pinned| pinned == id) {
            true => gettext("Desafixar do Menu Iniciar"),
            false => gettext("Fixar no Menu Iniciar"),
        };
        items.append(Some(&label), Some("start-menu.pin-start"));
        *self.target.borrow_mut() = Some(id.to_owned());
        self.actions.set_menu_model(Some(&items));
        let rect = gdk::Rectangle::new(
            at.x() as i32,
            at.y() as i32,
            at.width() as i32,
            at.height() as i32,
        );
        self.actions.set_pointing_to(Some(&rect));
        self.actions.popup();
    }

    /// Gives the keyboard to the app `id`: its place in the grid, else in the list, else, among
    /// the results, to the search field.
    fn focus_app(&self, id: &str) {
        let in_grid = self.grid_ids.borrow().iter().position(|pinned| pinned == id);
        let child = in_grid.and_then(|at| self.grid.child_at_index(at as i32));
        let in_list = self.all_ids.iter().position(|listed| listed == id);
        let row = in_list.and_then(|at| self.all.row_at_index(at as i32));
        let browsing = self.stack.visible_child_name().as_deref() == Some("browse");
        match (child, row, browsing) {
            (Some(child), _, true) => child.grab_focus(),
            (None, Some(row), true) => row.grab_focus(),
            _ => self.search.grab_focus(),
        };
    }

    /// Pins the app of the open menu to the Barra de Tarefas (`on_bar`) or to the Menu, or takes it
    /// out of where it is.
    fn toggle_pinned(&self, on_bar: bool) {
        let Some(id) = self.target.borrow().clone() else {
            return;
        };
        if on_bar {
            if let Some(open_apps) = &self.open_apps {
                open_apps.set_pinned(&id, !open_apps.is_pinned(&id));
            }
            return;
        }
        let shown = self.start_ids.borrow().clone();
        let pin = !shown.iter().any(|pinned| pinned == &id);
        let saved = pinned::set_start(&koema_config::dir(), &id, pin, &shown);
        crate::errors::report(
            Source::Pinned,
            saved.as_ref().err().cloned().into_iter().collect(),
        );
        let ids = saved.unwrap_or_else(|error| {
            eprintln!(
                "{} {error}",
                gettext("Koema Shell: os fixados não foram gravados:")
            );
            let mut ids = shown;
            pinned::toggle(&mut ids, &id, pin);
            ids
        });
        *self.start_ids.borrow_mut() = ids;
        self.show_pinned();
        // a line more or less of the grid moves where the list is cut
        self.resize();
        super::panel::fit(&self.search);
    }

    /// The foot's left: who is using the Menu, whose click opens the Painel de Configurações on its
    /// Usuários page.
    fn user_button(&self) -> gtk::Button {
        let (name, face) = user_face(&self.parts.account);
        let hint = gettext("Abrir as configurações de Usuários");
        let button = gtk::Button::builder()
            .child(&face)
            .tooltip_text(&hint)
            .halign(gtk::Align::Start)
            .build();
        button.add_css_class("flat");
        button.add_css_class("start-menu-user");
        button.update_property(&[
            gtk::accessible::Property::Label(&name),
            gtk::accessible::Property::Description(&hint),
        ]);
        // the service may answer after the Menu opens: the user shows when it does
        let weak = button.downgrade();
        self.parts.watchers.borrow_mut().push(Box::new(move |account| {
            let Some(button) = weak.upgrade() else {
                return false;
            };
            let (name, face) = user_face(account);
            button.set_child(Some(&face));
            button.update_property(&[gtk::accessible::Property::Label(&name)]);
            true
        }));
        let panels = self.parts.panels.clone();
        button.connect_clicked(move |_| {
            super::open_page(accounts::PAGE);
            panels.close();
        });
        button
    }
}

/// The user's name and what shows it: the photo, or the initial in a circle, and the name.
fn user_face(source: &accounts::dbus::Source) -> (String, gtk::Box) {
    let account = source.account();
    let name = account
        .as_ref()
        .map(|account| account.real_name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .or_else(|| account.as_ref().map(|account| account.user_name.clone()))
        .unwrap_or_else(|| glib::user_name().to_string_lossy().into_owned());
    let photo = (account.and_then(|account| account.icon_file))
        .and_then(|file| gdk::Texture::from_filename(file).ok());
    let avatar: gtk::Widget = match &photo {
        Some(photo) => {
            let image = gtk::Image::from_paintable(Some(photo));
            image.set_pixel_size(AVATAR);
            image.upcast()
        }
        None => gtk::Label::new(Some(&start_menu::initial(&name))).upcast(),
    };
    avatar.add_css_class("start-menu-avatar");
    avatar.set_valign(gtk::Align::Center);
    // a photo takes the circle's shape
    avatar.set_overflow(gtk::Overflow::Hidden);
    let label = gtk::Label::new(Some(&name));
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    // an ellipsis lets the name shrink, but a Painel is as wide as its content wants to be: a
    // long name must not widen the Menu or push the buttons out of the foot
    label.set_max_width_chars(USER_NAME_CHARS);
    label.add_css_class("start-menu-user-name");
    let face = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    face.append(&avatar);
    face.append(&label);
    (name, face)
}
