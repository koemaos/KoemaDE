//! The Ilha's Widget of the Tiling: one icon that says whether the Tiling of the Área de
//! Trabalho its monitor shows is on and, if it is, which layout it has. A click opens its Painel
//! do Widget, with the switch of the Tiling and the layouts to choose from; the middle button
//! turns the Tiling on and off at once. What it shows and what its Painel shows are what Koema Comp
//! tells ([`koema_shell::tiling`]), so a change by the shortcut, by the Painel de Configurações
//! or by a script is seen here as it happens.
use crate::{
    bar::panel::{self, Panels},
    koema_comp::{Area, KoemaComp},
};
use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_config::koema_comp::{CustomLayout, KoemaComp as Config, read_tiling_layouts};
use koema_shell::{
    layout_picker::{self, Picker},
    tiling::AreaTiling,
    tiling_words,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
/// How long a request is waited for before the Painel shows again what Koema Comp said.
const ASKED: Duration = Duration::from_millis(400);
/// How wide the Painel is: four cards of a layout and the room between them.
const WIDTH: i32 = 400;
/// The Área de Trabalho the monitor shows and its Tiling, as Koema Comp told them; `None` for each
/// not told yet.
fn here(koema_comp: &KoemaComp, monitor: &gdk::Monitor) -> (Option<Area>, Option<AreaTiling>) {
    let area = (koema_comp.areas_on(monitor).into_iter())
        .find(|(_, shown)| *shown)
        .map(|(area, _)| area);
    let tiling = area
        .as_ref()
        .and_then(|area| koema_comp.received.borrow().tiling.area(area).cloned());
    (area, tiling)
}
/// The layouts of `layouts/`, when `name` is one of them and not of the seven.
fn custom_for(name: &str) -> Vec<Arc<CustomLayout>> {
    let builtin = koema_config::koema_comp::TilingLayout::VALUES
        .iter()
        .any(|(_, builtin)| *builtin == name);
    match builtin || name.is_empty() {
        true => Vec::new(),
        false => read_tiling_layouts(&koema_config::dir()).0,
    }
}
/// The keys of the shortcut, as the user presses them, from the configuration.
fn keys() -> Option<String> {
    thread_local! {
        // what Koema Comp said `Mod` is, kept once it said it; asked again while it has not
        static MODIFIER: std::cell::Cell<Option<koema_config::shortcuts::Modifier>> = const { std::cell::Cell::new(None) };
    }
    let modifier = MODIFIER.with(|modifier| {
        if modifier.get().is_none() {
            let socket = koema_config::compositor_socket()?;
            modifier.set(tiling_words::session_modifier(std::path::Path::new(&socket)));
        }
        Some(modifier.get())
    });
    tiling_words::toggle_keys(&koema_config::dir(), modifier.flatten())
}
/// What the Painel do Widget shows, for the Widget to keep up with Koema Comp while it is open.
struct Parts {
    switch: gtk::Switch,
    picker: Picker,
    /// Set while the switch is moved to what Koema Comp told, which asks for nothing.
    showing: Cell<bool>,
    /// The layouts of `layouts/` and the layout of an Área that has none yet.
    custom: Vec<Arc<CustomLayout>>,
    default_layout: String,
}
impl Parts {
    /// Shows what Koema Comp told of the Tiling of `monitor`'s Área.
    fn show(&self, koema_comp: &KoemaComp, monitor: &gdk::Monitor) {
        let (area, tiling) = here(koema_comp, monitor);
        self.showing.set(true);
        self.switch.set_sensitive(area.is_some());
        self.switch
            .set_active(tiling.as_ref().is_some_and(|tiling| tiling.tiling));
        self.showing.set(false);
        let mut names = koema_comp.received.borrow().tiling.layouts().to_vec();
        if names.is_empty() {
            names = layout_picker::names_with(&self.custom);
        }
        let chosen = tiling
            .as_ref()
            .map(|tiling| tiling.layout.clone())
            .filter(|layout| !layout.is_empty())
            .unwrap_or_else(|| self.default_layout.clone());
        let choices = layout_picker::choices(&names, &self.custom);
        self.picker.show(&choices, Some(&chosen), area.is_some());
    }
}
/// The Widget on `monitor`. Hidden until Koema Comp tells the Área's Tiling.
pub fn view(koema_comp: &Rc<KoemaComp>, panels: &Panels, monitor: &gdk::Monitor) -> gtk::Button {
    let (button, icon) = layout_picker::island_button(None);
    button.set_visible(false);
    let parts: Rc<RefCell<Option<Rc<Parts>>>> = Rc::default();
    // the click: the Painel do Widget, closed by a second click
    let (weak, monitor_now, panels, open_parts) = (
        Rc::downgrade(koema_comp),
        monitor.clone(),
        panels.clone(),
        parts.clone(),
    );
    button.connect_clicked(move |button| {
        let Some(koema_comp) = weak.upgrade() else {
            return;
        };
        let name = gettext("Tiling");
        panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
            let (content, made) = content(&koema_comp, &monitor_now);
            made.show(&koema_comp, &monitor_now);
            *open_parts.borrow_mut() = Some(made);
            content.upcast()
        });
    });
    // the middle button: on and off, with no Painel
    let middle = gtk::GestureClick::builder().button(gdk::BUTTON_MIDDLE).build();
    let (weak, monitor_now) = (Rc::downgrade(koema_comp), monitor.clone());
    middle.connect_released(move |_, _, _, _| {
        if let Some(koema_comp) = weak.upgrade()
            && let (Some(area), Some(tiling)) = here(&koema_comp, &monitor_now)
        {
            koema_comp.set_area_tiling(&area, !tiling.tiling);
        }
    });
    button.add_controller(middle);
    // the tip says the state and the shortcut as they are when it is asked for
    button.set_has_tooltip(true);
    let (weak, monitor_now) = (Rc::downgrade(koema_comp), monitor.clone());
    button.connect_query_tooltip(move |button, _, _, _, tooltip| {
        let Some(koema_comp) = weak.upgrade() else {
            return false;
        };
        let state = tiling_words::state_of(here(&koema_comp, &monitor_now).1.as_ref());
        tooltip.set_text(Some(&tiling_words::tip(&state, keys().as_deref())));
        let _ = button;
        true
    });
    let shown: RefCell<Option<Option<AreaTiling>>> = RefCell::new(None);
    let (weak, monitor_now) = (Rc::downgrade(koema_comp), monitor.clone());
    let (weak_button, weak_icon) = (button.downgrade(), icon.downgrade());
    let panel_parts = parts.clone();
    koema_comp.on_dispatch(move |changed| {
        let (Some(koema_comp), Some(button), Some(icon)) =
            (weak.upgrade(), weak_button.upgrade(), weak_icon.upgrade())
        else {
            return;
        };
        let now = here(&koema_comp, &monitor_now).1;
        if !changed && shown.borrow().as_ref() == Some(&now) {
            return;
        }
        // the Painel open follows too, whoever changed what it shows
        let open = panel_parts.borrow().clone();
        if let Some(open) = open.filter(|open| open.switch.root().is_some()) {
            open.show(&koema_comp, &monitor_now);
        }
        if shown.borrow().as_ref() == Some(&now) {
            return;
        }
        *shown.borrow_mut() = Some(now.clone());
        button.set_visible(now.is_some());
        let on = now.as_ref().is_some_and(|tiling| tiling.tiling);
        let layout = now
            .as_ref()
            .map(|tiling| tiling.layout.as_str())
            .unwrap_or_default();
        let named = (on && !layout.is_empty()).then_some(layout);
        layout_picker::show_icon(&icon, named, &custom_for(layout));
        for (class, set) in [("on", on), ("off", !on)] {
            match set {
                true => button.add_css_class(class),
                false => button.remove_css_class(class),
            }
        }
        let state = tiling_words::state_of(now.as_ref());
        button.update_property(&[
            gtk::accessible::Property::Label(&state),
            gtk::accessible::Property::Description(&gettext(
                "Abre as opções do Tiling. O clique do meio liga e desliga.",
            )),
        ]);
    });
    button
}
/// The Painel do Widget: the switch with what it does in a line, and under it the layouts.
fn content(koema_comp: &Rc<KoemaComp>, monitor: &gdk::Monitor) -> (gtk::Box, Rc<Parts>) {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("tiling-panel");
    root.set_width_request(WIDTH);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let title = gtk::Label::builder()
        .label(gettext("Tiling nesta Área de Trabalho"))
        .xalign(0.0)
        .wrap(true)
        .build();
    title.add_css_class("tiling-title");
    let about = gtk::Label::builder()
        .label(gettext("Arruma as janelas lado a lado, sozinho."))
        .xalign(0.0)
        .wrap(true)
        .build();
    about.add_css_class("tiling-about");
    text.append(&title);
    text.append(&about);
    let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
    switch.update_property(&[gtk::accessible::Property::Label(&gettext(
        "Tiling nesta Área de Trabalho",
    ))]);
    head.append(&text);
    head.append(&switch);
    root.append(&head);
    let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
    rule.add_css_class("tiling-rule");
    root.append(&rule);
    let section = gtk::Label::builder().label(gettext("Layout")).xalign(0.0).build();
    section.add_css_class("tiling-section");
    root.append(&section);
    // a choice goes to Koema Comp; the picker moves when Koema Comp says it was done
    let (weak, monitor_now) = (Rc::downgrade(koema_comp), monitor.clone());
    let picker = Picker::new(move |name| {
        if let Some(koema_comp) = weak.upgrade()
            && let (Some(area), _) = here(&koema_comp, &monitor_now)
        {
            koema_comp.set_area_layout(&area, name);
        }
    });
    root.append(picker.widget());
    let hint = gtk::Label::builder()
        .label(tiling_words::shortcut_line(keys().as_deref()))
        .xalign(0.0)
        .wrap(true)
        .build();
    hint.add_css_class("tiling-hint");
    root.append(&hint);
    let dir = koema_config::dir();
    let parts = Rc::new(Parts {
        switch: switch.clone(),
        picker,
        showing: Cell::new(false),
        custom: read_tiling_layouts(&dir).0,
        default_layout: koema_config::load(&dir, &Config::default())
            .config
            .tiling
            .default_layout
            .name()
            .to_owned(),
    });
    // the switch asks Koema Comp; if Koema Comp does not do it, in a moment the switch shows what it is
    let (weak, monitor_now, weak_parts) = (Rc::downgrade(koema_comp), monitor.clone(), Rc::downgrade(&parts));
    switch.connect_active_notify(move |switch| {
        let (Some(koema_comp), Some(parts)) = (weak.upgrade(), weak_parts.upgrade()) else {
            return;
        };
        if parts.showing.get() {
            return;
        }
        if let (Some(area), _) = here(&koema_comp, &monitor_now) {
            koema_comp.set_area_tiling(&area, switch.is_active());
        }
        let (weak, monitor_now, weak_parts) = (
            Rc::downgrade(&koema_comp),
            monitor_now.clone(),
            Rc::downgrade(&parts),
        );
        glib::timeout_add_local_once(ASKED, move || {
            if let (Some(koema_comp), Some(parts)) = (weak.upgrade(), weak_parts.upgrade()) {
                parts.show(&koema_comp, &monitor_now);
            }
        });
    });
    (root, parts)
}
