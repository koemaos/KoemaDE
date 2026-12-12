//! The Ilha page's control over `koema_painel::island::Bars`: the preview of the Ilha, drawn by
//! the shell's own views with sample data, then a section per bar (its name, width, monitors and
//! three Zonas whose rows move by buttons, as the pinned apps do, or dragged to a place of any
//! Zona of the bar) and the row that adds a bar.
//! What each shows, where a Widget goes and what is written come from the model. The monitors
//! are koemaWM's `outputs` answer, asked here, and asked again a few times when it gives none.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_config::island::{Widget, Width};
use koema_painel::{
    Control, Setting,
    island::{self, Bars, Change, Half, Spot, Zone},
    monitors::Output,
    query,
};
use koema_shell::{keyboard_layout, media, theme, volume, window_title, zones};

use super::{Painel, clear, clock_text};

fn title() -> String {
    gettext("Relatório de vendas do trimestre — Editor de Texto")
}

pub(super) struct Input {
    painel: Weak<Painel>,
    root: gtk::Box,
    preview: Preview,
    bars: gtk::Box,
    new_name: gtk::Entry,
    add_bar: gtk::Button,
    model: RefCell<Option<Bars>>,
    /// koemaWM's monitors, `None` outside it.
    outputs: RefCell<Option<Vec<Output>>>,
    unanswered: query::Unanswered,
    /// What the sections show: made again only when it changes, so a reload of the same file
    /// leaves the keyboard where it is.
    shown: RefCell<Option<(Bars, Option<Vec<Output>>)>>,
    /// The names of the controls the keyboard goes to, the first that can take it, once the
    /// sections are made again after a change.
    refocus: RefCell<Vec<String>>,
}

impl Input {
    pub(super) fn new(painel: &Rc<Painel>) -> Rc<Self> {
        let input = Rc::new(Self {
            painel: Rc::downgrade(painel),
            root: gtk::Box::new(gtk::Orientation::Vertical, 16),
            preview: Preview::new(),
            bars: gtk::Box::new(gtk::Orientation::Vertical, 16),
            new_name: gtk::Entry::builder()
                .placeholder_text(gettext("Nome da nova barra"))
                .hexpand(true)
                .build(),
            add_bar: gtk::Button::with_label(&gettext("Acrescentar a barra")),
            model: RefCell::default(),
            outputs: RefCell::default(),
            unanswered: query::Unanswered::default(),
            shown: RefCell::default(),
            refocus: RefCell::default(),
        });
        input.root.append(&input.preview.root);
        input.root.append(&input.bars);
        let add = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        input
            .new_name
            .update_property(&[gtk::accessible::Property::Label(&gettext("Nome da nova barra"))]);
        add.append(&input.new_name);
        add.append(&input.add_bar);
        input.root.append(&add);
        let weak = Rc::downgrade(&input);
        input.new_name.connect_changed(move |_| {
            if let Some(input) = weak.upgrade() {
                input.show_new_name();
            }
        });
        let weak = Rc::downgrade(&input);
        let added = Rc::new(move || {
            let Some(input) = weak.upgrade() else { return };
            let name = input.new_name.text().to_string();
            let Some(bars) = input.model.borrow().as_ref().map(|m| m.island.bars.len()) else {
                return;
            };
            if input.add_bar.is_sensitive() {
                input.new_name.set_text("");
                *input.refocus.borrow_mut() = vec![format!("island-{bars}-name")];
                input.apply(Change::AddBar { name });
            }
        });
        let again = added.clone();
        input.new_name.connect_activate(move |_| again());
        input.add_bar.connect_clicked(move |_| added());
        // asked again each time the page is shown: monitors may have come or gone
        let weak = Rc::downgrade(&input);
        input.root.connect_map(move |_| {
            if let Some(input) = weak.upgrade() {
                input.ask();
            }
        });
        input
    }

    pub(super) fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    pub(super) fn set(self: &Rc<Self>, model: &Setting) {
        let Control::Island(bars) = &model.control else {
            return;
        };
        *self.model.borrow_mut() = Some((**bars).clone());
        // koemaWM is asked only for the page shown: every page's reload comes here
        match self.root.is_mapped() {
            true => self.ask(),
            false => self.show(),
        }
    }

    /// Asks koemaWM for its monitors and shows the model with them.
    fn ask(self: &Rc<Self>) {
        let answer = island::outputs(query::ask("outputs"));
        let weak = Rc::downgrade(self);
        // a koemaWM too busy to answer in time keeps the monitors it gave, and is asked again
        // a few times before the page says it is outside koemaWM
        let again = self.unanswered.ask_again(answer.is_some(), move || {
            if let Some(input) = weak.upgrade().filter(|input| input.root.is_mapped()) {
                input.ask();
            }
        });
        if !again {
            // given up: the page shown again asks a few times again, as it always did
            self.unanswered.reset();
            *self.outputs.borrow_mut() = answer;
        }
        self.show();
    }

    fn apply(&self, change: Change) {
        let Some(painel) = self.painel.upgrade() else {
            return;
        };
        if painel.updating.get() {
            return;
        }
        let Some(model) = self.model.borrow().clone() else {
            return;
        };
        if let Err(error) = model.change(change) {
            // shortcut: only logged, as `Painel::write` does; an error in the file dims the page
            eprintln!(
                "{} {error}",
                gettext("Painel de Configurações: a Ilha não foi gravada:")
            );
        }
        painel.reload();
    }

    fn show_new_name(&self) {
        let why = (self.model.borrow().as_ref()).and_then(|m| m.why_not_named(&self.new_name.text()));
        self.add_bar.set_sensitive(why.is_none());
        self.add_bar.set_tooltip_text(why.as_deref());
    }

    fn show(self: &Rc<Self>) {
        let Some(model) = self.model.borrow().clone() else {
            return;
        };
        self.preview.show(&model);
        self.show_new_name();
        let now = (model.clone(), self.outputs.borrow().clone());
        if self.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        // the control with the keyboard, by its name, to give it back once made again
        let focused = (self.root.root().and_then(|root| root.focus()))
            .filter(|widget| widget.is_ancestor(&self.bars))
            .map(|widget| widget.widget_name().to_string())
            .filter(|name| name.starts_with("island-"));
        let mut wanted = self.refocus.take();
        wanted.extend(focused);
        clear(&self.bars);
        for bar in 0..model.island.bars.len() {
            self.bars.append(&self.bar(&model, now.1.as_deref(), bar));
        }
        *self.shown.borrow_mut() = Some(now);
        let mut named = Vec::new();
        descendants(self.bars.upcast_ref(), &mut named);
        // a spin button's own text takes the keyboard for it
        let ready = |widget: &&gtk::Widget| widget.is_sensitive();
        let found =
            (wanted.iter()).find_map(|name| named.iter().filter(ready).find(|w| w.widget_name() == *name));
        if let Some(widget) = found {
            widget.grab_focus();
        }
    }

    /// The section of the bar at `bar`.
    fn bar(self: &Rc<Self>, model: &Bars, outputs: Option<&[Output]>, bar: usize) -> gtk::Box {
        let name = model.island.bars[bar].name.clone();
        let section = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        section.add_css_class("island-bar");
        // TRANSLATORS: a bar of the Ilha, by its name
        let title = gettext("Barra “{name}”").replace("{name}", &name);
        section.update_property(&[gtk::accessible::Property::Label(&title)]);
        let heading = gtk::Label::builder().label(&title).xalign(0.0).build();
        // a long name is cut here, whole in the entry below: uncut, it widened the window
        heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        heading.add_css_class("section-title");
        section.append(&heading);

        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let entry = gtk::Entry::builder().text(&name).hexpand(true).build();
        entry.set_widget_name(&format!("island-{bar}-name"));
        entry.update_property(&[gtk::accessible::Property::Label(&gettext("Nome da barra"))]);
        let weak = Rc::downgrade(self);
        let (model_now, old) = (model.clone(), name.clone());
        entry.connect_activate(move |entry| {
            let Some(input) = weak.upgrade() else { return };
            let new = entry.text().trim().to_owned();
            match model_now.why_not_named(&new) {
                None => {
                    *input.refocus.borrow_mut() = vec![format!("island-{bar}-name")];
                    input.apply(Change::Rename { bar, name: new });
                }
                Some(_) if new == old => {}
                Some(why) => entry.set_tooltip_text(Some(&why)),
            }
        });
        top.append(&entry);
        let remove = gtk::Button::with_label(&gettext("Tirar a barra"));
        remove.set_widget_name(&format!("island-{bar}-remove-bar"));
        let weak = Rc::downgrade(self);
        // a bar and its Widgets at one click: asked first, as "Voltar ao padrão" asks
        remove.connect_clicked(move |_| {
            let Some(painel) = weak.upgrade().and_then(|input| input.painel.upgrade()) else {
                return;
            };
            let dialog = gtk::AlertDialog::builder()
                .modal(true)
                // TRANSLATORS: a bar of the Ilha, by its name
                .message(gettext("Tirar a barra “{name}”?").replace("{name}", &name))
                .detail(gettext("A barra e as zonas dela saem do arquivo."))
                .buttons([gettext("Cancelar"), gettext("Tirar")])
                .cancel_button(0)
                .default_button(0)
                .build();
            let weak = weak.clone();
            dialog.choose(Some(&painel.window), None::<&gio::Cancellable>, move |chosen| {
                if let (Ok(1), Some(input)) = (chosen, weak.upgrade()) {
                    *input.refocus.borrow_mut() = vec![
                        format!("island-{bar}-name"),
                        format!("island-{}-name", bar.saturating_sub(1)),
                    ];
                    input.apply(Change::RemoveBar { bar });
                }
            });
        });
        top.append(&remove);
        section.append(&top);

        section.append(&self.width(model, bar));
        section.append(&self.monitors(model, outputs, bar));
        for zone in Zone::ALL {
            section.append(&self.zone(model, bar, zone));
        }
        section
    }

    fn width(self: &Rc<Self>, model: &Bars, bar: usize) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let label = gtk::Label::new(Some(&gettext("Largura")));
        row.append(&label);
        let group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        group.add_css_class("linked");
        group.add_css_class("segmented");
        let mut first: Option<gtk::ToggleButton> = None;
        for (width, text) in [
            (Width::Content, gettext("Pelo conteúdo")),
            (Width::Full, gettext("Inteira")),
        ] {
            let button = gtk::ToggleButton::with_label(&text);
            button.set_widget_name(&format!("island-{bar}-width-{}", width.name()));
            button.set_group(first.as_ref());
            button.set_active(model.island.bars[bar].width == width);
            let weak = Rc::downgrade(self);
            button.connect_toggled(move |button| {
                if let (true, Some(input)) = (button.is_active(), weak.upgrade()) {
                    *input.refocus.borrow_mut() = vec![button.widget_name().to_string()];
                    input.apply(Change::Width { bar, width });
                }
            });
            group.append(&button);
            first.get_or_insert(button);
        }
        row.append(&group);
        row
    }

    fn monitors(self: &Rc<Self>, model: &Bars, outputs: Option<&[Output]>, bar: usize) -> gtk::Box {
        let choices = model.monitors(bar, outputs);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let title = gtk::Label::new(Some(&gettext("Monitores")));
        title.set_valign(gtk::Align::Start);
        row.append(&title);
        // one under the other: side by side, long monitor names set the window's smallest width
        let checks = gtk::Box::new(gtk::Orientation::Vertical, 4);
        // every monitor is chosen by choosing none: "all" is only to be turned on
        let all = gtk::CheckButton::with_label(&gettext("Todos os monitores"));
        all.set_widget_name(&format!("island-{bar}-monitors-all"));
        all.set_active(choices.all);
        all.set_sensitive(choices.dimmed.is_none());
        // in force, it looks so, but is passed by: dimmed it read as unavailable
        all.set_can_target(!choices.all);
        all.set_can_focus(!choices.all);
        let weak = Rc::downgrade(self);
        let in_force = choices.all;
        all.connect_toggled(move |all| {
            if in_force {
                all.set_active(true);
            } else if let (true, Some(input)) = (all.is_active(), weak.upgrade()) {
                *input.refocus.borrow_mut() = vec![format!("island-{bar}-monitor-0")];
                input.apply(Change::AllMonitors { bar });
            }
        });
        checks.append(&all);
        for (index, choice) in choices.each.into_iter().enumerate() {
            let check = gtk::CheckButton::with_label(&choice.label);
            check.set_widget_name(&format!("island-{bar}-monitor-{index}"));
            check.set_active(choice.chosen);
            check.set_sensitive(choices.dimmed.is_none());
            let weak = Rc::downgrade(self);
            check.connect_toggled(move |check| {
                if let Some(input) = weak.upgrade() {
                    *input.refocus.borrow_mut() = vec![check.widget_name().to_string()];
                    input.apply(Change::Monitor {
                        bar,
                        monitor: choice.id.clone(),
                        on: check.is_active(),
                    });
                }
            });
            checks.append(&check);
        }
        row.append(&checks);
        column.append(&row);
        if let Some(why) = choices.dimmed {
            let label = gtk::Label::builder().label(why).xalign(0.0).wrap(true).build();
            label.add_css_class("card-why");
            column.append(&label);
        }
        column
    }

    /// A Zona: its rows, each with its buttons, and the button that adds a Widget.
    fn zone(self: &Rc<Self>, model: &Bars, bar: usize, zone: Zone) -> gtk::Box {
        let z = zone as usize;
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        list.update_property(&[gtk::accessible::Property::Label(&zone.name())]);
        list.add_css_class("island-zone");
        let title = gtk::Label::builder().label(zone.name()).xalign(0.0).build();
        title.add_css_class("card-name");
        list.append(&title);
        let rows = model.rows(bar, zone);
        if rows.is_empty() {
            let none = gtk::Label::builder()
                .label(gettext("Nenhum Widget nesta zona."))
                .xalign(0.0)
                .build();
            none.add_css_class("card-description");
            list.append(&none);
        }
        let add_name = format!("island-{bar}-{z}-add");
        let mut lines = Vec::new();
        for (position, row) in rows.iter().enumerate() {
            let at = Spot { zone, position };
            let line = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(8)
                .accessible_role(gtk::AccessibleRole::ListItem)
                .build();
            line.update_property(&[gtk::accessible::Property::Label(&row.label)]);
            line.add_css_class("app-row");
            line.append(
                &gtk::Label::builder()
                    .label(&row.label)
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build(),
            );
            // the drag carries the row's place, and shows the Widget's name instead of it
            let source = gtk::DragSource::new();
            source.set_actions(gdk::DragAction::MOVE);
            let place = format!("{bar} {z} {position}");
            source.connect_prepare(move |_, _, _| Some(gdk::ContentProvider::for_value(&place.to_value())));
            let name = row.label.clone();
            source.connect_drag_begin(move |_, drag| {
                let icon = gtk::DragIcon::for_drag(drag).downcast::<gtk::DragIcon>();
                if let Ok(icon) = icon {
                    let label = gtk::Label::new(Some(&name));
                    // its own surface, outside the window: the window's class gives it the palette
                    label.add_css_class("koema-painel");
                    label.add_css_class("drag-row");
                    icon.set_child(Some(&label));
                }
            });
            line.add_controller(source);
            lines.push(line.clone());
            let id = |kind: &str| format!("island-{bar}-{z}-{position}-{kind}");
            if let Some(max_length) = row.max_length {
                line.append(&self.letters(bar, at, max_length, id("letters")));
            }
            let up = model.up(bar, at);
            let down = model.down(bar, at);
            let to = |spot: Option<Spot>, kind: &str| {
                spot.map(|s| format!("island-{bar}-{}-{}-{kind}", s.zone as usize, s.position))
            };
            let buttons = [
                (
                    "go-up-symbolic",
                    gettext("Mover para cima"),
                    up.map(|to| Change::Move { bar, from: at, to }),
                    vec![to(up, "up"), to(up, "down")],
                ),
                (
                    "go-down-symbolic",
                    gettext("Mover para baixo"),
                    down.map(|to| Change::Move { bar, from: at, to }),
                    vec![to(down, "down"), to(down, "up")],
                ),
                (
                    "list-remove-symbolic",
                    gettext("Tirar da zona"),
                    Some(Change::Remove { bar, at }),
                    // the next Widget's, the one before's, or the Zona's own button
                    vec![
                        Some(id("remove")),
                        position
                            .checked_sub(1)
                            .map(|p| format!("island-{bar}-{z}-{p}-remove")),
                        Some(add_name.clone()),
                    ],
                ),
            ];
            for ((icon, label, change, refocus), kind) in buttons.into_iter().zip(["up", "down", "remove"]) {
                let button = gtk::Button::from_icon_name(icon);
                button.add_css_class("flat");
                button.set_widget_name(&id(kind));
                button.set_tooltip_text(Some(&label));
                button.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{label}: {}",
                    row.label
                ))]);
                button.set_sensitive(change.is_some());
                let weak = Rc::downgrade(self);
                let refocus: Vec<String> = refocus.into_iter().flatten().collect();
                button.connect_clicked(move |_| {
                    if let (Some(input), Some(change)) = (weak.upgrade(), change.clone()) {
                        *input.refocus.borrow_mut() = refocus.clone();
                        input.apply(change);
                    }
                });
                line.append(&button);
            }
            list.append(&line);
        }
        list.add_controller(self.drop_target(bar, zone, lines));

        // the Widgets a Zona can be given, a button each in a popover
        let choices = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let popover = gtk::Popover::builder().child(&choices).build();
        for (name, label) in model.addable() {
            let choice = gtk::Button::with_label(&label);
            choice.add_css_class("flat");
            // a menu's entries start at its left edge: names of many lengths, centred, zigzag
            if let Some(text) = choice.child().and_downcast::<gtk::Label>() {
                text.set_xalign(0.0);
            }
            let (weak, popover, add_name) = (Rc::downgrade(self), popover.downgrade(), add_name.clone());
            choice.connect_clicked(move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                if let Some(input) = weak.upgrade() {
                    *input.refocus.borrow_mut() = vec![add_name.clone()];
                    input.apply(Change::Add {
                        bar,
                        zone,
                        name: name.clone(),
                    });
                }
            });
            choices.append(&choice);
        }
        let add = gtk::MenuButton::builder()
            .label(gettext("Acrescentar um Widget"))
            .popover(&popover)
            .halign(gtk::Align::Start)
            .build();
        add.set_widget_name(&add_name);
        add.update_property(&[gtk::accessible::Property::Label(&format!(
            "{}: {}",
            gettext("Acrescentar um Widget"),
            zone.name()
        ))]);
        list.append(&add);
        list
    }

    /// What makes a Zona's list take a Widget dropped on it: the pointer's place among `lines`,
    /// its rows, given to the model as the row and the half of it.
    fn drop_target(self: &Rc<Self>, bar: usize, zone: Zone, lines: Vec<gtk::Box>) -> gtk::DropTarget {
        // the bar and the place of a row being dragged, as its drag carries them
        let dragged = |value: &str| -> Option<(usize, Spot)> {
            let mut numbers = value.split(' ').map(str::parse::<usize>);
            let (Some(Ok(bar)), Some(Ok(z)), Some(Ok(position))) =
                (numbers.next(), numbers.next(), numbers.next())
            else {
                return None;
            };
            let zone = *Zone::ALL.get(z)?;
            Some((bar, Spot { zone, position }))
        };
        let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
        // only this bar's own rows: a move stays in its bar, so another bar's list is not lit
        target.connect_accept(move |_, drop| {
            let value = (drop.drag()).and_then(|drag| drag.content().value(String::static_type()).ok());
            let value = value.and_then(|value| value.get::<String>().ok());
            value
                .and_then(|value| dragged(&value))
                .is_some_and(|(from, _)| from == bar)
        });
        let weak = Rc::downgrade(self);
        target.connect_drop(move |target, value, _, y| {
            let (Some(input), Some(list)) = (weak.upgrade(), target.widget()) else {
                return false;
            };
            let Some((_, from)) = value.get::<String>().ok().and_then(|value| dragged(&value)) else {
                return false;
            };
            let y = y as f32;
            let rows: Vec<_> = (lines.iter())
                .filter_map(|line| line.compute_bounds(&list))
                .collect();
            // the row the pointer is on, or the nearest: the first above it, the last below it
            let on = (!rows.is_empty()).then(|| {
                let row = rows.iter().rposition(|bounds| bounds.y() <= y).unwrap_or(0);
                let middle = rows[row].y() + rows[row].height() / 2.0;
                (row, if y < middle { Half::Upper } else { Half::Lower })
            });
            let change = (input.model.borrow().as_ref()).and_then(|model| model.dropped(bar, from, zone, on));
            if let Some(change) = change {
                // written once the drop is over: the change makes this list again
                glib::idle_add_local_once(move || input.apply(change));
            }
            true
        });
        target
    }

    /// The letters of a title, written once a change settles.
    fn letters(self: &Rc<Self>, bar: usize, at: Spot, max_length: u32, name: String) -> gtk::SpinButton {
        let range = Widget::MAX_LENGTH;
        let spin = gtk::SpinButton::with_range(*range.start() as f64, *range.end() as f64, 1.0);
        spin.set_value(f64::from(max_length));
        spin.set_widget_name(&name);
        let label = gettext("Letras do título");
        spin.set_tooltip_text(Some(&label));
        spin.update_property(&[gtk::accessible::Property::Label(&label)]);
        let pending: Rc<Cell<Option<glib::SourceId>>> = Rc::default();
        let weak = Rc::downgrade(self);
        spin.connect_value_changed(move |spin| {
            if let Some(source) = pending.take() {
                source.remove();
            }
            let (weak, name, pending_now, max_length) =
                (weak.clone(), name.clone(), pending.clone(), spin.value() as u32);
            pending.set(Some(glib::timeout_add_local_once(
                koema_config::SAVE_SETTLE,
                move || {
                    pending_now.set(None);
                    if let Some(input) = weak.upgrade() {
                        *input.refocus.borrow_mut() = vec![name];
                        input.apply(Change::MaxLength { bar, at, max_length });
                    }
                },
            )));
        });
        spin
    }
}

/// Every named widget inside `parent`, the popovers' too.
fn descendants(parent: &gtk::Widget, found: &mut Vec<gtk::Widget>) {
    let mut child = parent.first_child();
    while let Some(widget) = child {
        if widget.widget_name().starts_with("island-") {
            found.push(widget.clone());
        }
        descendants(&widget, found);
        child = widget.next_sibling();
    }
}

thread_local! {
    /// The number of the next [`Preview`], for its class.
    static PREVIEWS: Cell<u32> = const { Cell::new(0) };
}

/// The Ilha drawn in the Painel: each bar of the file, with the shell's own Zonas and Widget
/// views over sample data, the Tema scoped to it, without the Desfoque. Only shown: the pointer
/// and the keyboard pass it by.
struct Preview {
    root: gtk::Box,
    scope: String,
    provider: gtk::CssProvider,
    /// The shell's own style under every Tema, under the Tema here too.
    fallback: gtk::CssProvider,
    bars: gtk::Box,
    drawn: RefCell<Option<Bars>>,
}

impl Preview {
    fn new() -> Self {
        let scope = format!("koema-island-{}", PREVIEWS.replace(PREVIEWS.get() + 1));
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.add_css_class("bar-stage");
        root.add_css_class("bar-preview");
        root.add_css_class("island-stage");
        root.add_css_class(&scope);
        root.set_overflow(gtk::Overflow::Hidden);
        root.update_property(&[gtk::accessible::Property::Label(&gettext("Prévia da Ilha"))]);
        let bars = gtk::Box::new(gtk::Orientation::Vertical, 8);
        bars.set_margin_top(8);
        bars.set_margin_bottom(8);
        bars.set_margin_start(8);
        bars.set_margin_end(8);
        bars.set_can_target(false);
        bars.set_can_focus(false);
        // a wide Ilha scrolls inside its frame: unframed, it set the window's smallest width
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            // a picture, not a control: the keyboard goes straight to the bar's name
            .can_focus(false)
            .child(&bars)
            .build();
        root.append(&scrolled);
        let provider = gtk::CssProvider::new();
        let fallback = gtk::CssProvider::new();
        fallback.load_from_string(&theme::scoped(&theme::island_fallback(), &format!(".{scope}")));
        if let Some(display) = gdk::Display::default() {
            // over the Painel's own style sheet, inside the preview
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
            gtk::style_context_add_provider_for_display(
                &display,
                &fallback,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        Self {
            root,
            scope,
            provider,
            fallback,
            bars,
            drawn: RefCell::default(),
        }
    }

    fn show(&self, model: &Bars) {
        if self.drawn.borrow().as_ref() == Some(model) {
            return;
        }
        *self.drawn.borrow_mut() = Some(model.clone());
        // a Tema in error: the shell keeps the one in force, the preview the one it shows
        if let Some(tema) = &model.tema {
            self.provider
                .load_from_string(&theme::scoped(&tema.css, &format!(".{}", self.scope)));
        }
        clear(&self.bars);
        let bars = model.preview();
        if bars.is_empty() {
            let none = gtk::Label::new(Some(&gettext("Nenhuma barra: a Ilha não aparece.")));
            none.add_css_class("bar-note");
            self.bars.append(&none);
        }
        for bar in bars {
            let [left, center, right] = bar.zones.map(|zone| {
                (zone.iter())
                    .map(|widget| sample(widget, model))
                    .collect::<Vec<_>>()
            });
            let island = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            island.add_css_class("island");
            island.append(&zones::island(bar.width, &left, &center, &right));
            match bar.width {
                Width::Content => island.set_halign(gtk::Align::Center),
                Width::Full => island.set_hexpand(true),
            }
            // a bar with nothing to show is not drawn, and keeps its room, as in the shell
            if [&left, &center, &right].iter().all(|zone| zone.is_empty()) {
                island.set_opacity(0.0);
            }
            self.bars.append(&island);
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&display, &self.provider);
            gtk::style_context_remove_provider_for_display(&display, &self.fallback);
        }
    }
}

/// The shell's view of `widget`, with sample data: the Painel never asks the sound server, the
/// players or koemaWM for them.
fn sample(widget: &Widget, model: &Bars) -> gtk::Widget {
    match widget {
        Widget::Workspaces => zones::island_workspaces(&[true, false, false], |_| {}).upcast(),
        Widget::WindowTitle { max_length } => {
            zones::island_window_title(Some(&window_title::cut(&title(), *max_length))).upcast()
        }
        Widget::Media => {
            let shown = media::Shown {
                text: window_title::cut(&gettext("Águas de Março – Elis Regina"), 50),
                playing: true,
                previous: true,
                play_pause: true,
                next: true,
            };
            zones::island_media(Some(&shown), |_| {}).upcast()
        }
        Widget::Volume => {
            let output = volume::Output {
                percent: 60,
                muted: false,
            };
            zones::island_volume(&volume::shown(Some(&output))).upcast()
        }
        Widget::KeyboardLayout => {
            let shown = keyboard_layout::Shown {
                text: "br".into(),
                tooltip: gettext("Português (Brasil)"),
            };
            zones::island_keyboard_layout(Some(&shown)).upcast()
        }
        // the time it was drawn at, standing still: decided by the owner on 2026-11-27
        Widget::Clock => zones::island_clock(&clock_text(model.clock)).upcast(),
        Widget::TilingLayout => {
            let name = koema_config::koemawm::TilingLayout::label("columns");
            zones::island_tiling_layout(Some(&name)).upcast()
        }
        Widget::Stack => {
            let window =
                |icon: &str, title: &str, shown| (gtk::Image::from_icon_name(icon), title.to_owned(), shown);
            let windows = vec![
                window("utilities-terminal", "Terminal", true),
                window("text-x-generic", &title(), false),
            ];
            zones::island_stack(windows, |_| {}).upcast()
        }
        Widget::Notifications => {
            let shown = koema_shell::notifications::count_shown(3, None);
            zones::island_notifications(shown.as_ref()).upcast()
        }
        Widget::DoNotDisturb => {
            zones::island_do_not_disturb(&koema_shell::notifications::quiet_shown(false, None)).upcast()
        }
        Widget::QuickSettings => zones::island_quick_settings().upcast(),
        Widget::Bluetooth => zones::island_bluetooth(&koema_shell::bluetooth::sample()).upcast(),
        Widget::Network => zones::island_network(&koema_shell::network::sample()).upcast(),
        Widget::TilingControl {
            tiling,
            monocle,
            floating,
        } => {
            let shown = koema_shell::tiling::Control {
                tiling: true,
                monocle: Some(false),
                floating: Some(false),
            };
            zones::island_tiling_control([*tiling, *monocle, *floating], Some(&shown), |_, _| {}).upcast()
        }
    }
}
