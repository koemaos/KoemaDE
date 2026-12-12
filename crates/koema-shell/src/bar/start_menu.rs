//! The Menu Iniciar's button and Painel. Its real source, the system's app files, is
//! [`koema_shell::start_menu::installed`], read each time the Menu opens; what it lists for what
//! is typed is the model's, [`koema_shell::start_menu::search`].

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_shell::{
    start_menu::{self, Entry},
    theme::{BUILTIN, StartSymbol, Themes, load_symbol as load},
};
use wayland_client::protocol::wl_output::WlOutput;

use super::{
    apps::{self, OpenApps},
    panel::Panels,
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

/// The Menu Iniciar button of one bar: a click opens the Menu on that bar's monitor. Pinning
/// from the Menu needs `open_apps`.
pub fn button(panels: &Panels, open_apps: Option<OpenApps>) -> gtk::Image {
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
    let menu_panels = panels.clone();
    panels.opens(&button, "start-menu", label, move || {
        content(&menu_panels, open_apps.clone())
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
    pub fn toggle(&self, panels: &Panels, open_apps: &OpenApps, output: &WlOutput) {
        let buttons: Vec<_> = self
            .0
            .borrow()
            .iter()
            .filter_map(|(on, button)| Some((on.clone(), button.upgrade()?)))
            .collect();
        if buttons.iter().any(|(_, button)| panels.is_open(button)) {
            panels.close();
        } else if let Some((_, button)) = buttons.iter().find(|(on, _)| on == output) {
            let open_apps = Some(open_apps.clone());
            panels.toggle(button, "start-menu", &gettext("Menu Iniciar"), || {
                content(panels, open_apps.clone())
            });
        }
    }
}

/// The Menu: the search field, with the keyboard, over the apps found, or a message.
fn content(panels: &Panels, open_apps: Option<OpenApps>) -> gtk::Widget {
    let (entries, infos) = start_menu::installed();
    let menu = Rc::new(Menu {
        entries,
        infos,
        found: RefCell::default(),
        panels: panels.clone(),
        open_apps,
        search: gtk::Entry::builder()
            .placeholder_text(gettext("Buscar aplicativos"))
            .build(),
        list: gtk::ListBox::new(),
        scrolled: gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build(),
        nothing: gtk::Label::new(Some(&gettext("Nenhum aplicativo encontrado"))),
        actions: gtk::PopoverMenu::from_model(None::<&gio::MenuModel>),
    });
    // a plain entry: a search entry would take Esc, which closes the Menu
    menu.actions.add_css_class("start-menu-app-menu");
    menu.search.add_css_class("start-menu-search");
    menu.list.add_css_class("start-menu-list");
    menu.nothing.add_css_class("start-menu-empty");
    menu.scrolled.set_child(Some(&menu.list));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&menu.search);
    content.append(&menu.scrolled);
    content.append(&menu.nothing);
    menu.show("");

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
            menu.launch_selected();
        }
    });
    let weak = Rc::downgrade(&menu);
    menu.list.connect_row_activated(move |list, row| {
        list.select_row(Some(row));
        if let Some(menu) = weak.upgrade() {
            menu.launch_selected();
        }
    });

    // the arrows choose from the list, and the menu key opens the chosen app's menu, while
    // the keyboard stays in the search field
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&menu);
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(menu) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        match key {
            gdk::Key::Down => menu.select_by(1),
            gdk::Key::Up => menu.select_by(-1),
            gdk::Key::Menu => menu.popup(),
            gdk::Key::F10 if state.contains(gdk::ModifierType::SHIFT_MASK) => menu.popup(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    menu.search.add_controller(keys);

    if menu.open_apps.is_some() {
        let right = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let weak = Rc::downgrade(&menu);
        right.connect_pressed(move |_, _, _, y| {
            let Some(menu) = weak.upgrade() else {
                return;
            };
            if let Some(row) = menu.list.row_at_y(y as i32) {
                menu.list.select_row(Some(&row));
                menu.popup();
            }
        });
        menu.list.add_controller(right);
        // the content box lets it go when the Menu closes
        menu.actions.set_parent(&content);
        let pin = gio::SimpleAction::new("pin", None);
        let weak = Rc::downgrade(&menu);
        pin.connect_activate(move |_, _| {
            if let Some(menu) = weak.upgrade() {
                menu.toggle_pinned();
            }
        });
        let group = gio::SimpleActionGroup::new();
        group.add_action(&pin);
        content.insert_action_group("start-menu", Some(&group));
    }
    // the Menu lives as long as its content; its handlers hold it weakly
    content.connect_destroy(move |_| {
        let _ = &menu;
    });
    content.upcast()
}

struct Menu {
    entries: Vec<Entry>,
    /// Each entry's app, in the same order.
    infos: Vec<gio::AppInfo>,
    /// The ids of the apps listed, in the list's order.
    found: RefCell<Vec<String>>,
    panels: Panels,
    open_apps: Option<OpenApps>,
    search: gtk::Entry,
    list: gtk::ListBox,
    scrolled: gtk::ScrolledWindow,
    nothing: gtk::Label,
    /// The menu of a listed app.
    actions: gtk::PopoverMenu,
}

impl Menu {
    fn info(&self, id: &str) -> Option<&gio::AppInfo> {
        let at = self.entries.iter().position(|entry| entry.id == id)?;
        Some(&self.infos[at])
    }

    /// Lists the apps found for `text`, the first one chosen.
    fn show(&self, text: &str) {
        let found = start_menu::search(&self.entries, text);
        self.list.remove_all();
        for entry in &found {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.add_css_class("start-menu-app");
            let icon = self.info(&entry.id).and_then(|info| info.icon());
            row.append(&match icon {
                Some(icon) => gtk::Image::from_gicon(&icon),
                None => gtk::Image::from_icon_name("application-x-executable"),
            });
            let name = gtk::Label::new(Some(&entry.name));
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            row.append(&name);
            self.list.append(&row);
        }
        self.list.select_row(self.list.row_at_index(0).as_ref());
        self.scrolled.set_visible(!found.is_empty());
        self.nothing.set_visible(found.is_empty());
        *self.found.borrow_mut() = found.into_iter().map(|entry| entry.id.clone()).collect();
    }

    /// The id of the app chosen in the list.
    fn selected(&self) -> Option<String> {
        let at = self.list.selected_row()?.index();
        self.found.borrow().get(usize::try_from(at).ok()?).cloned()
    }

    /// Chooses the app `by` rows below the chosen one, or above, scrolled into view.
    fn select_by(&self, by: i32) {
        let at = self.list.selected_row().map_or(0, |row| row.index() + by);
        let Some(row) = self.list.row_at_index(at) else {
            return;
        };
        self.list.select_row(Some(&row));
        if let Some(bounds) = row.compute_bounds(&self.list) {
            let (top, bottom) = (bounds.y(), bounds.y() + bounds.height());
            self.scrolled.vadjustment().clamp_page(top.into(), bottom.into());
        }
    }

    /// Opens the chosen app, and closes the Menu.
    fn launch_selected(&self) {
        let Some(id) = self.selected() else {
            return;
        };
        let row = self.list.selected_row();
        match (self.info(&id), &self.open_apps) {
            (Some(info), Some(open_apps)) => {
                open_apps.launch_info(info, row.as_ref().map(|r| r.upcast_ref()))
            }
            (Some(info), None) => apps::launch(info, None),
            (None, _) => {}
        }
        // after the launch: koemaWM is told the row's place while the Menu is there
        self.panels.close();
    }

    /// The chosen app's menu, by its row.
    fn popup(&self) {
        let (Some(open_apps), Some(id), Some(row)) =
            (&self.open_apps, self.selected(), self.list.selected_row())
        else {
            return;
        };
        let parent = self.actions.parent().expect("set in content");
        // shortcut: a row scrolled out of sight gets its menu at the list's edge; fine while
        // the keys keep the chosen row in sight
        let Some(at) = row.compute_bounds(&parent) else {
            return;
        };
        let label = if open_apps.is_pinned(&id) {
            gettext("Desafixar da Barra de Tarefas")
        } else {
            gettext("Fixar na Barra de Tarefas")
        };
        let items = gio::Menu::new();
        items.append(Some(&label), Some("start-menu.pin"));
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

    fn toggle_pinned(&self) {
        if let (Some(open_apps), Some(id)) = (&self.open_apps, self.selected()) {
            open_apps.set_pinned(&id, !open_apps.is_pinned(&id));
        }
    }
}
