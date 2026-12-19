//! The Ilha page's control over `koema_painel::island::Bars`, in three parts: the preview of the
//! Ilha, drawn by the shell's own views with sample data, where a Widget is dragged to another
//! place or Zona (or moved from the keyboard); under it the Galeria de Widgets, a switch for each
//! type of Widget with a gear for the options of the ones that have any; and, in the option's own
//! line lower on the page, a section for each bar (its name, width and monitors) and the row that
//! adds a bar.
//! What each shows, where a Widget goes and what is written come from the model. The monitors
//! are Koema Comp's `outputs` answer, asked here, and asked again a few times when it gives none.

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::{Rc, Weak},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_config::island::{Widget, Width};
use koema_painel::{
    Control, Dimmed, Lead, Setting,
    island::{
        self, Bars, Change, GalleryRow, Half, Places, Spot, Zone,
        gallery::{self, Group},
    },
    monitors::Output,
    query,
};
use koema_shell::{
    keyboard_layout,
    layout_picker::{self, Look},
    media, theme, volume, window_title, zones,
};

use super::{Painel, clear, clock_text};
use crate::layout;

mod chip;
use chip::Chip;

use super::find;

/// The most letters of a sample song in the preview: the real Widget shows as many as the player
/// says, but the Ilha of the preview should fit the page's column when it can.
const SAMPLE_LETTERS: u32 = 18;

fn title() -> String {
    gettext("Relatório de vendas do trimestre — Editor de Texto")
}

pub(super) struct Input {
    painel: Weak<Painel>,
    /// The option's own line's control: the name of a new bar and the button that adds it.
    root: gtk::Box,
    /// The top of the page: the preview, why the page is dimmed, the Galeria.
    top: gtk::Box,
    preview: Preview,
    gallery: Gallery,
    /// The card of the option's section, which the lines of the bars go in, after the option's own.
    group: RefCell<Option<layout::Group>>,
    /// The lines of the bars now in `group`.
    bar_lines: RefCell<Vec<gtk::Box>>,
    new_name: gtk::Entry,
    add_bar: gtk::Button,
    model: RefCell<Option<Bars>>,
    /// Why the page cannot be changed, and where that leads.
    dimmed: RefCell<Option<Dimmed>>,
    /// Koema Comp's monitors, `None` outside it.
    outputs: RefCell<Option<Vec<Output>>>,
    unanswered: query::Unanswered,
    /// What the page shows: made again only when it changes, so a reload of the same file leaves
    /// the keyboard where it is.
    shown: RefCell<Option<Shown>>,
    /// The names of the controls the keyboard goes to, the first that can take it, once the
    /// parts are made again after a change.
    refocus: RefCell<Vec<String>>,
    /// The Widget a move put somewhere: where it is is said once the keyboard is back on it.
    announce: RefCell<Option<(usize, Spot)>>,
    /// The bar the Galeria and its gears change.
    selected: Cell<usize>,
    /// Set while the page puts its own state in the controls, which their handlers must not write.
    showing: Cell<bool>,
}

type Shown = (Bars, Option<Dimmed>, Option<Vec<Output>>, usize);

impl Input {
    pub(super) fn new(painel: &Rc<Painel>) -> Rc<Self> {
        let input = Rc::new(Self {
            painel: Rc::downgrade(painel),
            root: gtk::Box::new(gtk::Orientation::Horizontal, 8),
            top: gtk::Box::new(gtk::Orientation::Vertical, layout::SECTION_GAP),
            preview: Preview::new(),
            gallery: Gallery::new(),
            group: RefCell::default(),
            bar_lines: RefCell::default(),
            new_name: gtk::Entry::builder()
                .placeholder_text(gettext("Nome da nova barra"))
                .hexpand(true)
                .build(),
            add_bar: gtk::Button::with_label(&gettext("Acrescentar a barra")),
            model: RefCell::default(),
            dimmed: RefCell::default(),
            outputs: RefCell::default(),
            unanswered: query::Unanswered::default(),
            shown: RefCell::default(),
            refocus: RefCell::default(),
            announce: RefCell::default(),
            selected: Cell::new(0),
            showing: Cell::new(false),
        });
        input.top.append(&input.preview.root);
        input.top.append(&input.gallery.reason);
        input.top.append(&input.gallery.root);
        input.top.append(&super::media_options::section());
        input.build_gallery();
        input
            .new_name
            .update_property(&[gtk::accessible::Property::Label(&gettext("Nome da nova barra"))]);
        input.root.append(&input.new_name);
        input.root.append(&input.add_bar);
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
        input.top.connect_map(move |_| {
            if let Some(input) = weak.upgrade() {
                input.ask();
            }
        });
        input
    }

    /// The option's own line: the bars.
    pub(super) fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    /// The top of the page, before the bars: the preview and the Galeria.
    pub(super) fn top(&self) -> gtk::Widget {
        self.top.clone().upcast()
    }

    /// Where the lines of the bars go: the card of the option's section, after the option's own
    /// line, which `group` has by now.
    pub(super) fn lines_in(self: &Rc<Self>, group: &layout::Group) {
        *self.group.borrow_mut() = Some(group.clone());
        *self.shown.borrow_mut() = None;
        self.show();
    }

    pub(super) fn set(self: &Rc<Self>, model: &Setting) {
        let Control::Island(bars) = &model.control else {
            return;
        };
        *self.model.borrow_mut() = Some((**bars).clone());
        *self.dimmed.borrow_mut() = model.dimmed.clone();
        // Koema Comp is asked only for the page shown: every page's reload comes here
        match self.top.is_mapped() {
            true => self.ask(),
            false => self.show(),
        }
    }

    /// Asks Koema Comp for its monitors and shows the model with them.
    fn ask(self: &Rc<Self>) {
        let answer = island::outputs(query::ask("outputs"));
        let weak = Rc::downgrade(self);
        // a Koema Comp too busy to answer in time keeps the monitors it gave, and is asked again
        // a few times before the page says it is outside Koema Comp
        let again = self.unanswered.ask_again(answer.is_some(), move || {
            if let Some(input) = weak.upgrade().filter(|input| input.top.is_mapped()) {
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
            // what a switch was turned to is not what the file says: shown again
            *self.shown.borrow_mut() = None;
        }
        painel.reload();
    }

    fn show_new_name(&self) {
        let why = (self.model.borrow().as_ref()).and_then(|m| m.why_not_named(&self.new_name.text()));
        self.add_bar.set_sensitive(why.is_none());
        self.add_bar.set_tooltip_text(why.as_deref());
    }

    /// Shows the page as it is now, from the first and again whenever it changes.
    fn show(self: &Rc<Self>) {
        let Some(model) = self.model.borrow().clone() else {
            return;
        };
        let bars = model.island.bars.len();
        let selected = self.selected.get().min(bars.saturating_sub(1));
        self.selected.set(selected);
        self.show_new_name();
        let dimmed = self.dimmed.borrow().clone();
        let now = (
            model.clone(),
            dimmed.clone(),
            self.outputs.borrow().clone(),
            selected,
        );
        if self.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        // the control with the keyboard, by its name, to give it back once made again
        let focused = (self.top.root().and_then(|root| root.focus()))
            .filter(|widget| {
                widget.is_ancestor(&self.top)
                    || (self.bar_lines.borrow().iter()).any(|line| widget.is_ancestor(line))
            })
            .map(|widget| widget.widget_name().to_string())
            .filter(|name| name.starts_with("island-"));
        let mut wanted = self.refocus.take();
        wanted.extend(focused);

        self.showing.set(true);
        let editable = dimmed.is_none();
        self.preview.show(self, &model, selected, editable);
        self.show_gallery(&model, selected, dimmed.as_ref());
        // the lines of the bars: the ones of before out of the card, the ones of now in
        if let Some(group) = self.group.borrow().as_ref() {
            for line in self.bar_lines.take() {
                group.remove(&line);
            }
            for bar in 0..bars {
                let lines = self.bar(&model, now.2.as_deref(), bar);
                for line in lines.iter() {
                    line.set_sensitive(dimmed.is_none());
                    if dimmed.is_some() {
                        line.add_css_class("dimmed");
                    }
                    group.append(line);
                }
                self.bar_lines.borrow_mut().extend(lines);
            }
        }
        *self.shown.borrow_mut() = Some(now);
        self.showing.set(false);

        let mut named = Vec::new();
        descendants(self.top.upcast_ref(), &mut named);
        for line in self.bar_lines.borrow().iter() {
            descendants(line.upcast_ref(), &mut named);
        }
        // a spin button's own text takes the keyboard for it
        let ready = |widget: &&gtk::Widget| widget.is_sensitive();
        let found =
            (wanted.iter()).find_map(|name| named.iter().filter(ready).find(|w| w.widget_name() == *name));
        if let Some(widget) = found {
            widget.grab_focus();
            if let Some((bar, spot)) = self.announce.take() {
                let said = model.where_is(bar, spot);
                widget.announce(&said, gtk::AccessibleAnnouncementPriority::Medium);
            }
        }
    }

    /// The lines of the bar at `bar`, for the card of the option's section: its name (with the button
    /// that takes it out), its width and its monitors, each named by the bar so that the search
    /// tells the lines of two bars apart.
    fn bar(self: &Rc<Self>, model: &Bars, outputs: Option<&[Output]>, bar: usize) -> Vec<gtk::Box> {
        let name = model.island.bars[bar].name.clone();
        // TRANSLATORS: a bar of the Ilha, by its name
        let title = gettext("Barra “{name}”").replace("{name}", &name);
        let called = |text: String| text.replace("{name}", &name);

        let line = layout::line(
            Some("document-edit-symbolic"),
            &title,
            &gettext("O nome da barra, e o botão para tirá-la da Ilha."),
        );
        // the group the line is, by the bar it is of
        line.root
            .update_property(&[gtk::accessible::Property::Label(&title)]);
        let entry = gtk::Entry::builder().text(&name).build();
        // a long name is cut here, whole when it is edited: uncut, it widened the window
        entry.set_width_chars(20);
        entry.set_max_width_chars(20);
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
        line.end.append(&entry);
        let remove = gtk::Button::with_label(&gettext("Tirar a barra"));
        remove.set_widget_name(&format!("island-{bar}-remove-bar"));
        let weak = Rc::downgrade(self);
        let removed = name.clone();
        // a bar and its Widgets at one click: asked first, as "Voltar ao padrão" asks
        remove.connect_clicked(move |_| {
            let Some(painel) = weak.upgrade().and_then(|input| input.painel.upgrade()) else {
                return;
            };
            let dialog = gtk::AlertDialog::builder()
                .modal(true)
                // TRANSLATORS: a bar of the Ilha, by its name
                .message(gettext("Tirar a barra “{name}”?").replace("{name}", &removed))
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
        line.end.append(&remove);

        // TRANSLATORS: the width of a bar of the Ilha, by its name
        let wide = layout::line(
            Some("view-fullscreen-symbolic"),
            &called(gettext("Largura da barra “{name}”")),
            &gettext("Do tamanho dos Widgets ou do tamanho do monitor."),
        );
        wide.end.append(&self.width(model, bar));

        // TRANSLATORS: the monitors of a bar of the Ilha, by its name
        let monitors = layout::line(
            Some("video-display-symbolic"),
            &called(gettext("Monitores da barra “{name}”")),
            &gettext("Os monitores em que a barra aparece."),
        );
        let (checks, why) = self.monitors(model, outputs, bar);
        monitors.end.append(&checks);
        if let Some(why) = why {
            monitors.text.append(&why);
        }
        vec![line.root, wide.root, monitors.root]
    }

    /// The choice of the width of the bar at `bar`.
    fn width(self: &Rc<Self>, model: &Bars, bar: usize) -> gtk::Box {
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
        group
    }

    /// The choice of the monitors of the bar at `bar`, and why it cannot be made when it cannot.
    fn monitors(
        self: &Rc<Self>,
        model: &Bars,
        outputs: Option<&[Output]>,
        bar: usize,
    ) -> (gtk::Box, Option<gtk::Label>) {
        let choices = model.monitors(bar, outputs);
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
        let why = choices.dimmed.map(|why| {
            let label = gtk::Label::builder().label(why).xalign(0.0).wrap(true).build();
            label.add_css_class("card-why");
            label
        });
        (checks, why)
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

// The Galeria de Widgets.

/// One line of the Galeria: the switch of a type of Widget, its gear when it has options, and the
/// options themselves, which the gear opens under the line.
struct GalleryLine {
    type_name: &'static str,
    /// The line in its card.
    root: gtk::Box,
    switch: gtk::Switch,
    /// How many times the bar cites the type, when more than once.
    times: gtk::Label,
    gear: Option<gtk::ToggleButton>,
    revealer: gtk::Revealer,
    options: gtk::Box,
    /// The bar and the places the options were drawn for: made again only when they change.
    drawn: RefCell<(usize, Places)>,
}

struct Gallery {
    root: gtk::Box,
    /// Why the Galeria cannot be used now, above it.
    reason: gtk::Box,
    reason_text: gtk::Label,
    reason_lead: gtk::Button,
    /// Which bar the switches are for, when there are two or more.
    selector: gtk::Box,
    names: gtk::DropDown,
    bar_names: RefCell<Vec<String>>,
    /// Said when there is no bar at all.
    none: gtk::Label,
    /// The cards, by group.
    cards: gtk::Box,
    lines: RefCell<Vec<GalleryLine>>,
    /// The types whose gear is open.
    open: RefCell<HashSet<&'static str>>,
}

impl Gallery {
    fn new() -> Self {
        let reason = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        reason.set_visible(false);
        let reason_text = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .hexpand(true)
            .build();
        reason_text.add_css_class("card-why");
        let reason_lead = gtk::Button::builder().valign(gtk::Align::Start).build();
        reason_lead.add_css_class("flat");
        reason_lead.add_css_class("lead");
        reason.append(&reason_text);
        reason.append(&reason_lead);

        let (selector, names) = {
            let line = layout::line(
                Some("view-grid-symbolic"),
                &gettext("Barra"),
                &gettext("Os interruptores e as engrenagens abaixo valem para esta barra."),
            );
            let names = gtk::DropDown::from_strings(&[]);
            names.update_property(&[gtk::accessible::Property::Label(&gettext("Barra"))]);
            line.end.append(&names);
            // a section of its own, like every other group of the page: the search says where the
            // line is by it
            let (holder, card) = layout::section(&gettext("Galeria de Widgets"));
            card.append(&line.root);
            holder.set_visible(false);
            (holder, names)
        };
        let none = gtk::Label::builder()
            .label(gettext(
                "Nenhuma barra: acrescente uma, no fim da página, para escolher os Widgets.",
            ))
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .build();
        none.add_css_class("card-description");
        let root = gtk::Box::new(gtk::Orientation::Vertical, layout::SECTION_GAP);
        root.append(&selector);
        root.append(&none);
        let cards = gtk::Box::new(gtk::Orientation::Vertical, layout::SECTION_GAP);
        root.append(&cards);
        Self {
            root,
            reason,
            reason_text,
            reason_lead,
            selector,
            names,
            bar_names: RefCell::default(),
            none,
            cards,
            lines: RefCell::default(),
            open: RefCell::default(),
        }
    }
}

/// The icon of `line`, a named one of the theme, taken out for the outline of a window, which the
/// Widget of the Tiling wears in the Ilha while it is off: the Shell's own drawing, in the Tema's
/// rules for it, 16 px in the 20 that the icon of a line takes.
fn wear_the_outline(line: &layout::Line) {
    let Some(image) = &line.icon else { return };
    let Some(line_main) = image.parent().and_downcast::<gtk::Box>() else {
        return;
    };
    let outline = layout_picker::Thumb::new(Look::Icon);
    layout_picker::show_icon(&outline, None, &[]);
    outline.add_css_class("card-icon");
    outline.set_margin_top(2);
    outline.set_margin_bottom(2);
    outline.set_margin_start(2);
    outline.set_margin_end(2);
    line_main.insert_child_after(&outline, Some(image));
    line_main.remove(image);
}

impl Input {
    /// The cards and the lines of the Galeria, one line for each type of Widget in the order of the
    /// Galeria's table, made once: what changes is set in them by [`Input::show_gallery`].
    fn build_gallery(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.gallery.reason_lead.connect_clicked(move |_| {
            let Some(input) = weak.upgrade() else { return };
            let lead = input
                .dimmed
                .borrow()
                .as_ref()
                .and_then(|dimmed| dimmed.leads_to.clone());
            if let (Some(lead), Some(painel)) = (lead, input.painel.upgrade()) {
                painel.follow(&lead);
            }
        });
        let weak = Rc::downgrade(self);
        self.gallery.names.connect_selected_notify(move |names| {
            let Some(input) = weak.upgrade() else { return };
            if input.showing.get() {
                return;
            }
            let at = names.selected() as usize;
            if at < input.gallery.bar_names.borrow().len() && at != input.selected.get() {
                input.selected.set(at);
                // the Galeria and the preview for the bar chosen
                *input.shown.borrow_mut() = None;
                input.show();
            }
        });
        let mut lines = Vec::new();
        for group in Group::ALL {
            let rows: Vec<gallery::Entry> = (gallery::rows().into_iter())
                .filter(|entry| entry.group == group)
                .collect();
            if rows.is_empty() {
                continue;
            }
            let (section, card) = layout::section(&group.title());
            for entry in &rows {
                let (line, root) = self.gallery_line(entry);
                card.append(&root);
                lines.push(line);
            }
            self.gallery.cards.append(&section);
        }
        *self.gallery.lines.borrow_mut() = lines;
    }

    /// The line of `entry`: its icon, its name (and a note when it comes and goes), the one line on
    /// what it does, the gear when it has options and the switch.
    fn gallery_line(self: &Rc<Self>, entry: &gallery::Entry) -> (GalleryLine, gtk::Box) {
        let line = layout::line(Some(entry.icon), &entry.name, &entry.about);
        if entry.outline {
            wear_the_outline(&line);
        }
        // the notes beside the name: what comes and goes, and how many times it is in the bar
        // wrapped under the name when the window is narrow or the text large: never cut
        let head = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(false)
            .min_children_per_line(1)
            .max_children_per_line(3)
            .column_spacing(8)
            .row_spacing(2)
            .halign(gtk::Align::Start)
            .build();
        head.add_css_class("island-head");
        head.set_can_focus(false);
        // the notes take the place of the heading, which is only the name here
        line.heading.remove(&line.name);
        line.text.remove(&line.heading);
        head.append(&line.name);
        if entry.comes_and_goes {
            let note = gtk::Label::new(Some(&gallery::when_there_is_something()));
            note.add_css_class("card-badge");
            note.set_valign(gtk::Align::Center);
            head.append(&note);
        }
        let times = gtk::Label::new(None);
        times.add_css_class("card-badge");
        times.add_css_class("accent");
        times.set_valign(gtk::Align::Center);
        times.set_visible(false);
        head.append(&times);
        line.text.prepend(&head);

        let type_name = entry.type_name;
        let switch = gtk::Switch::new();
        // centred, as on every other line: filling the line it would grow to the gear's height
        switch.set_valign(gtk::Align::Center);
        switch.set_widget_name(&format!("island-gallery-{type_name}"));
        switch.update_property(&[gtk::accessible::Property::Label(&entry.name)]);
        super::switch_keys(&switch);
        let weak = Rc::downgrade(self);
        switch.connect_active_notify(move |switch| {
            let Some(input) = weak.upgrade() else { return };
            if input.showing.get() || input.painel.upgrade().is_none_or(|painel| painel.updating.get()) {
                return;
            }
            *input.refocus.borrow_mut() = vec![switch.widget_name().to_string()];
            input.apply(Change::Toggle {
                bar: input.selected.get(),
                type_name: type_name.to_owned(),
                on: switch.is_active(),
            });
        });

        let has_options = Widget::of_type(type_name).is_some_and(|widget| island::has_options(&widget));
        let strip = line.strip;
        let revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(koema_config::movement::NORMAL.as_millis() as u32)
            .build();
        let options = gtk::Box::new(gtk::Orientation::Vertical, 8);
        options.add_css_class("island-options");
        revealer.set_child(Some(&options));
        let gear = has_options.then(|| {
            let gear = gtk::ToggleButton::new();
            gear.set_icon_name("emblem-system-symbolic");
            gear.add_css_class("flat");
            gear.add_css_class("gear");
            gear.set_valign(gtk::Align::Center);
            gear.set_widget_name(&format!("island-gallery-{type_name}-gear"));
            gear.set_tooltip_text(Some(&gettext("Opções")));
            gear.update_property(&[gtk::accessible::Property::Label(&format!(
                "{} {}",
                gettext("Opções:"),
                entry.name
            ))]);
            strip.append(&revealer);
            let weak = Rc::downgrade(self);
            let (revealer_weak, strip_weak) = (revealer.downgrade(), strip.downgrade());
            gear.connect_toggled(move |gear| {
                let (Some(input), Some(revealer), Some(strip)) =
                    (weak.upgrade(), revealer_weak.upgrade(), strip_weak.upgrade())
                else {
                    return;
                };
                match gear.is_active() {
                    true => {
                        input.gallery.open.borrow_mut().insert(type_name);
                        strip.set_visible(true);
                        revealer.set_reveal_child(true);
                    }
                    false => {
                        input.gallery.open.borrow_mut().remove(type_name);
                        revealer.set_reveal_child(false);
                    }
                }
            });
            // the strip's gap goes with the options, once they are hidden
            let strip = strip.downgrade();
            revealer.connect_child_revealed_notify(move |revealer| {
                if !revealer.is_child_revealed()
                    && !revealer.reveals_child()
                    && let Some(strip) = strip.upgrade()
                {
                    strip.set_visible(false);
                }
            });
            line.end.append(&gear);
            gear
        });
        line.end.append(&switch);

        // the whole line is the switch's, but not what is under it: the options are its own
        if let Some(main) = line.root.first_child() {
            let click = gtk::GestureClick::new();
            let switch = switch.clone();
            click.connect_released(move |_, _, _, _| {
                if switch.is_sensitive() {
                    switch.set_active(!switch.is_active());
                }
            });
            main.add_controller(click);
        }
        let root = line.root;
        (
            GalleryLine {
                type_name,
                root: root.clone(),
                switch,
                times,
                gear,
                revealer,
                options,
                drawn: RefCell::default(),
            },
            root,
        )
    }

    /// The options inside the gears of the Galeria's rows, as lines the search finds, each in the
    /// section called as its Widget: named by the model, which has them whether the Widget is in
    /// the bar or not (the options are drawn only while it is).
    pub(super) fn gear_lines(&self, page: usize) -> Vec<find::Line> {
        // no bar, no Galeria to lead to
        if !self.gallery.cards.is_visible() {
            return Vec::new();
        }
        let lines = self.gallery.lines.borrow();
        lines
            .iter()
            .filter(|line| line.root.is_visible())
            .flat_map(|line| {
                let widget = gallery::of(line.type_name).map(|entry| entry.name);
                gallery::options_of(line.type_name)
                    .into_iter()
                    .map(move |option| find::Line {
                        page,
                        section: widget.clone(),
                        name: option.name,
                        description: option.about,
                        target: find::Target::Gear {
                            row: line.root.clone().upcast(),
                            type_name: line.type_name,
                            key: option.key,
                        },
                    })
            })
            .collect()
    }

    /// Opens the gear of the type `type_name` and gives the control of its option `key` (the first
    /// place the bar has the Widget at). `None` when the Widget is not in the bar or the page
    /// cannot be changed: its gear cannot open then.
    pub(super) fn open_gear(&self, type_name: &str, key: &str) -> Option<gtk::Widget> {
        let lines = self.gallery.lines.borrow();
        let line = lines.iter().find(|line| line.type_name == type_name)?;
        let gear = line.gear.as_ref().filter(|gear| gear.is_sensitive())?;
        gear.set_active(true);
        let mut named = Vec::new();
        descendants(line.options.upcast_ref(), &mut named);
        let suffix = format!("-{key}");
        named
            .into_iter()
            .find(|widget| widget.widget_name().ends_with(&suffix))
    }

    /// The keyboard on the way out of an error in the file that the Galeria shows over its lines,
    /// when it shows one: the lines are all off then, and there is nothing else on the page to take it.
    pub(super) fn focus_reason(&self) {
        let lead = &self.gallery.reason_lead;
        if lead.is_visible() && lead.is_sensitive() {
            lead.grab_focus();
        }
    }

    /// The Galeria for the bar `selected` of `model`, with `dimmed` if the file cannot be changed.
    fn show_gallery(self: &Rc<Self>, model: &Bars, selected: usize, dimmed: Option<&Dimmed>) {
        let gallery = &self.gallery;
        let bars = model.island.bars.len();
        gallery.none.set_visible(bars == 0);
        gallery.cards.set_visible(bars > 0);
        gallery.reason.set_visible(dimmed.is_some());
        if let Some(dimmed) = dimmed {
            gallery.reason_text.set_label(&dimmed.why);
            gallery.reason_lead.set_visible(dimmed.leads_to.is_some());
            gallery.reason_lead.set_label(&match &dimmed.leads_to {
                Some(Lead::File(_)) => gettext("Abrir o arquivo"),
                _ => gettext("Ir até lá"),
            });
        }
        let editable = dimmed.is_none();
        gallery.cards.set_sensitive(editable);
        gallery.names.set_sensitive(editable);
        // the choice of bar, when there is one to make
        gallery.selector.set_visible(bars > 1);
        let names: Vec<String> = model.island.bars.iter().map(|bar| bar.name.clone()).collect();
        if *gallery.bar_names.borrow() != names {
            let labels: Vec<&str> = names.iter().map(String::as_str).collect();
            gallery.names.set_model(Some(&gtk::StringList::new(&labels)));
            *gallery.bar_names.borrow_mut() = names;
        }
        if bars > 0 && gallery.names.selected() as usize != selected {
            gallery.names.set_selected(selected as u32);
        }
        if bars == 0 {
            return;
        }
        let rows = model.gallery(selected);
        let lines = gallery.lines.borrow();
        for row in &rows {
            if let Some(line) = lines.iter().find(|line| line.type_name == row.entry.type_name) {
                self.show_line(line, row, selected, editable);
            }
        }
    }

    /// `row` on its line: the switch, how many times, and the gear with its options.
    fn show_line(self: &Rc<Self>, line: &GalleryLine, row: &GalleryRow, bar: usize, editable: bool) {
        let on = row.on();
        // each control on its own: a screen reader is not told what a parent of it is off
        line.switch.set_sensitive(editable);
        if line.switch.is_active() != on {
            line.switch.set_active(on);
        }
        let count = row.places.len();
        line.times.set_visible(count > 1);
        line.times
            .set_label(&gettext("{n} vezes").replace("{n}", &count.to_string()));
        let Some(gear) = &line.gear else { return };
        // options of a Widget that is not in the bar cannot be set, and the gear says so
        gear.set_sensitive(on && editable);
        gear.set_tooltip_text(Some(&match on {
            true => gettext("Opções"),
            false => gettext("Ligue o Widget para mudar as opções dele."),
        }));
        let open = on && self.gallery.open.borrow().contains(line.type_name);
        if gear.is_active() != open {
            gear.set_active(open);
        }
        if !on && line.revealer.reveals_child() {
            line.revealer.set_reveal_child(false);
        }
        if line.drawn.borrow().0 == bar && line.drawn.borrow().1 == row.places {
            return;
        }
        *line.drawn.borrow_mut() = (bar, row.places.clone());
        clear(&line.options);
        for (index, (at, _, widget)) in row.places.iter().enumerate() {
            // TRANSLATORS: where a Widget is among those of its Zona, as "Centro, posição 1"
            let place = gettext("{zone}, posição {position}")
                .replace("{zone}", &at.zone.name())
                .replace("{position}", &(at.position + 1).to_string());
            let place = (count > 1).then_some(place);
            if let Some(place) = &place {
                let caption = gtk::Label::builder().label(place).xalign(0.0).build();
                caption.add_css_class("card-why");
                line.options.append(&caption);
            }
            let id = |kind: &str| format!("island-{bar}-opt-{}-{index}-{kind}", line.type_name);
            match widget {
                Widget::WindowTitle { max_length } => {
                    line.options.append(&self.letters(
                        bar,
                        *at,
                        *max_length,
                        id("letters"),
                        place.as_deref(),
                    ));
                }
                Widget::TilingControl {
                    tiling,
                    monocle,
                    floating,
                } => {
                    let buttons = [*tiling, *monocle, *floating];
                    for (which, shown) in buttons.iter().enumerate() {
                        let name = id(&format!("button-{which}"));
                        let label = gallery::option("tiling_control", &format!("button-{which}")).name;
                        line.options.append(&self.button_option(
                            bar,
                            *at,
                            (which, &label, *shown),
                            name,
                            place.as_deref(),
                            [*tiling, *monocle, *floating],
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    /// A line of the options: its `label` at the left, with a `note` under it when there is one,
    /// and `control` at the right.
    fn option_line(label: &str, note: Option<&str>, control: &impl IsA<gtk::Widget>) -> gtk::Box {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.add_css_class("island-option");
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        let name = gtk::Label::builder().label(label).xalign(0.0).wrap(true).build();
        name.add_css_class("card-description");
        text.append(&name);
        if let Some(note) = note {
            let note = gtk::Label::builder().label(note).xalign(0.0).wrap(true).build();
            note.add_css_class("card-why");
            text.append(&note);
        }
        line.append(&text);
        control.set_valign(gtk::Align::Center);
        line.append(control);
        line
    }

    /// The letters of a title, written once a change settles.
    fn letters(
        self: &Rc<Self>,
        bar: usize,
        at: Spot,
        max_length: u32,
        name: String,
        place: Option<&str>,
    ) -> gtk::Box {
        let range = Widget::MAX_LENGTH;
        let spin = gtk::SpinButton::with_range(*range.start() as f64, *range.end() as f64, 1.0);
        spin.set_value(f64::from(max_length));
        spin.set_widget_name(&name);
        let option = gallery::option("window_title", "letters");
        let label = option.name;
        let named = match place {
            Some(place) => format!("{label}: {place}"),
            None => label.clone(),
        };
        spin.set_tooltip_text(Some(&label));
        spin.update_property(&[gtk::accessible::Property::Label(&named)]);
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
                        input.apply(Change::Options {
                            bar,
                            at,
                            widget: Widget::WindowTitle { max_length },
                        });
                    }
                },
            )));
        });
        // the letters are also how wide the Widget is, which keeps the ones beside it in place
        Self::option_line(&label, Some(&option.about), &spin)
    }

    /// One of the Tiling's three buttons, shown or not: `which` of `all`, `label` and `shown` its own.
    fn button_option(
        self: &Rc<Self>,
        bar: usize,
        at: Spot,
        (which, label, shown): (usize, &str, bool),
        name: String,
        place: Option<&str>,
        all: [bool; 3],
    ) -> gtk::Box {
        let switch = gtk::Switch::new();
        switch.set_active(shown);
        switch.set_widget_name(&name);
        let named = match place {
            Some(place) => format!("{label}: {place}"),
            None => label.to_owned(),
        };
        switch.update_property(&[gtk::accessible::Property::Label(&named)]);
        super::switch_keys(&switch);
        let weak = Rc::downgrade(self);
        switch.connect_active_notify(move |switch| {
            let Some(input) = weak.upgrade() else { return };
            if input.showing.get() || input.painel.upgrade().is_none_or(|painel| painel.updating.get()) {
                return;
            }
            let mut buttons = all;
            buttons[which] = switch.is_active();
            *input.refocus.borrow_mut() = vec![switch.widget_name().to_string()];
            input.apply(Change::Options {
                bar,
                at,
                widget: Widget::TilingControl {
                    tiling: buttons[0],
                    monocle: buttons[1],
                    floating: buttons[2],
                },
            });
        });
        Self::option_line(label, None, &switch)
    }
}

// The preview.

thread_local! {
    /// The number of the next [`Preview`], for its class.
    static PREVIEWS: Cell<u32> = const { Cell::new(0) };
}

/// The Ilha drawn in the Painel: each bar of the file, with the shell's own Widget views over sample
/// data, the Tema scoped to it, without the Desfoque. Each Widget is a stop of the keyboard that
/// moves with Alt and the arrows, and a thing to drag to another place of its bar.
struct Preview {
    root: gtk::Box,
    scope: String,
    provider: gtk::CssProvider,
    /// The shell's own style under every Tema, under the Tema here too.
    fallback: gtk::CssProvider,
    bars: gtk::Box,
}

impl Preview {
    fn new() -> Self {
        let scope = format!("koema-island-{}", PREVIEWS.replace(PREVIEWS.get() + 1));
        let stage = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        stage.add_css_class("bar-stage");
        stage.add_css_class("bar-preview");
        stage.add_css_class("island-stage");
        stage.add_css_class(&scope);
        stage.set_overflow(gtk::Overflow::Hidden);
        stage.update_property(&[gtk::accessible::Property::Label(&gettext("Prévia da Ilha"))]);
        let bars = gtk::Box::new(gtk::Orientation::Vertical, 16);
        bars.set_margin_top(12);
        bars.set_margin_bottom(12);
        bars.set_margin_start(12);
        bars.set_margin_end(12);
        // a wide Ilha scrolls inside its frame: unframed, it set the window's smallest width
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            // a stop of the keyboard only when no Widget in it is one (an Ilha with none): GTK puts a
            // scrolled window that cannot be a stop in the chain anyway, and reports the keyboard
            // moved when it did not
            .child(&bars)
            .build();
        scroll_with_a_dragged_widget(&scrolled, &bars);
        stage.append(&scrolled);
        let hint = gtk::Label::builder()
            .label(gettext(
                "Arraste um Widget para mudar a ordem ou a zona. Com o teclado: Alt + setas move, Delete tira.",
            ))
            .xalign(0.0)
            .wrap(true)
            .build();
        hint.add_css_class("card-description");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.append(&stage);
        root.append(&hint);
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
        }
    }

    /// Draws `model`'s bars; `selected` is the one the Galeria changes, and `editable` whether the
    /// Widgets can be moved.
    fn show(&self, input: &Rc<Input>, model: &Bars, selected: usize, editable: bool) {
        // a Tema in error: the shell keeps the one in force, the preview the one it shows
        if let Some(tema) = &model.tema {
            self.provider
                .load_from_string(&theme::scoped(&tema.css, &format!(".{}", self.scope)));
        }
        clear(&self.bars);
        let count = model.island.bars.len();
        if count == 0 {
            let none = gtk::Label::new(Some(&gettext("Nenhuma barra: a Ilha não aparece.")));
            none.add_css_class("bar-note");
            self.bars.append(&none);
        }
        for bar in 0..count {
            let section = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let width = model.island.bars[bar].width;
            // which bar is which, and the one the Galeria changes
            if count > 1 {
                let caption = gtk::Label::builder()
                    .label(&model.island.bars[bar].name)
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build();
                caption.add_css_class("island-caption");
                if bar == selected {
                    caption.add_css_class("selected");
                }
                section.append(&caption);
            }
            let zones = Zone::ALL.map(|zone| input.zone(model, bar, zone, editable));
            let island = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            island.add_css_class("island");
            // as the shell lays its Zonas out: side by side as wide as the Widgets, or the
            // monitor's width, one at each end and one in the middle
            let layout: gtk::Widget = match width {
                Width::Content => {
                    let layout = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    zones.iter().for_each(|zone| layout.append(zone));
                    layout.upcast()
                }
                Width::Full => {
                    let layout = gtk::CenterBox::new();
                    layout.set_hexpand(true);
                    layout.set_start_widget(Some(&zones[0]));
                    layout.set_center_widget(Some(&zones[1]));
                    layout.set_end_widget(Some(&zones[2]));
                    layout.upcast()
                }
            };
            island.append(&layout);
            match width {
                Width::Content => island.set_halign(gtk::Align::Center),
                Width::Full => island.set_hexpand(true),
            }
            section.append(&island);
            section.append(&Self::zone_names(width, &zones));
            self.bars.append(&section);
        }
    }
}

impl Preview {
    /// The names of the three Zonas under the Ilha, each as wide as its Zona so that it stays under it.
    fn zone_names(width: Width, zones: &[gtk::Box; 3]) -> gtk::Widget {
        let names = Zone::ALL.map(|zone| {
            let name = gtk::Label::new(Some(&zone.name()));
            name.add_css_class("island-zone-name");
            // said by the lists themselves: this is only for who sees the preview
            name.update_state(&[gtk::accessible::State::Hidden(true)]);
            name
        });
        // a group for each: all of one group are as wide as the widest of it
        for (zone, name) in zones.iter().zip(&names) {
            let widths = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
            widths.add_widget(zone);
            widths.add_widget(name);
        }
        match width {
            Width::Content => {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                names.iter().for_each(|name| row.append(name));
                row.set_halign(gtk::Align::Center);
                row.upcast()
            }
            Width::Full => {
                let row = gtk::CenterBox::new();
                row.set_hexpand(true);
                row.set_start_widget(Some(&names[0]));
                row.set_center_widget(Some(&names[1]));
                row.set_end_widget(Some(&names[2]));
                row.upcast()
            }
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

impl Input {
    /// The Zona `zone` of the bar `bar` in the preview: a list of its Widgets, each a stop of the
    /// keyboard and a thing to drag, and a place to drop one. An empty Zona is a frame that says to
    /// drop there, so that it can be dropped on.
    fn zone(self: &Rc<Self>, model: &Bars, bar: usize, zone: Zone, editable: bool) -> gtk::Box {
        let class = match zone {
            Zone::Left => "island-left",
            Zone::Center => "island-center",
            Zone::Right => "island-right",
        };
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        list.add_css_class(class);
        list.add_css_class("island-zone");
        list.update_property(&[gtk::accessible::Property::Label(&zone.name())]);
        let rows = model.rows(bar, zone);
        if rows.is_empty() {
            let well = gtk::Label::new(Some(&gettext("Solte aqui")));
            well.add_css_class("island-well");
            list.append(&well);
        }
        for (position, row) in rows.iter().enumerate() {
            let at = Spot { zone, position };
            list.append(&self.chip(model, bar, at, row, editable));
        }
        if editable {
            list.add_controller(self.drop_target(bar, zone));
        }
        list
    }

    /// The Widget `row` at `at` in the preview.
    fn chip(self: &Rc<Self>, model: &Bars, bar: usize, at: Spot, row: &island::Row, editable: bool) -> Chip {
        let z = at.zone as usize;
        // what the real Widget looks like, which the pointer and the keyboard pass by
        let view = sample(&row.widget, model);
        view.set_can_target(false);
        view.set_can_focus(false);
        let chip = Chip::new(&view);
        chip.set_focusable(editable);
        chip.add_css_class("island-chip");
        chip.set_widget_name(&format!("island-{bar}-chip-{z}-{}", at.position));
        chip.set_sensitive(editable);
        let place = model.where_is(bar, at);
        chip.update_property(&[
            gtk::accessible::Property::Label(&place),
            gtk::accessible::Property::Description(&gettext(
                "Alt + seta para a esquerda ou para a direita move; Delete tira.",
            )),
        ]);
        if !editable {
            return chip;
        }
        chip.set_cursor_from_name(Some("grab"));

        // a press takes the keyboard, as it does on a button, and the pointer is no reason for the
        // ring of the keyboard
        let press = gtk::GestureClick::new();
        press.connect_pressed(|press, _, _, _| {
            if let Some(chip) = press.widget() {
                chip.grab_focus();
                if let Some(window) = chip.root().and_downcast::<gtk::Window>() {
                    window.set_focus_visible(false);
                }
            }
        });
        chip.add_controller(press);

        // the drag carries the Widget's place, and shows the Widget as it is
        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::MOVE);
        let place_of = format!("{bar} {z} {}", at.position);
        let picture = gtk::WidgetPaintable::new(Some(&chip));
        source.connect_prepare(move |source, x, _| {
            // the copy hangs under the row of Widgets, where the pointer's own row (and the mark of
            // where the drop goes, which is on it) stays in sight
            let below = picture.intrinsic_height() / 2 + 8;
            source.set_icon(Some(&picture), x as i32, -below);
            Some(gdk::ContentProvider::for_value(&place_of.to_value()))
        });
        let weak = chip.downgrade();
        source.connect_drag_begin(move |_, _| {
            if let Some(chip) = weak.upgrade() {
                chip.add_css_class("dragging");
            }
        });
        let weak = chip.downgrade();
        source.connect_drag_end(move |_, _, _| {
            if let Some(chip) = weak.upgrade() {
                chip.remove_css_class("dragging");
            }
        });
        chip.add_controller(source);

        // the keyboard's way: Alt and the arrows move it, Delete takes it out
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(input) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let Some(model) = input.model.borrow().clone() else {
                return glib::Propagation::Proceed;
            };
            let alt = state.contains(gdk::ModifierType::ALT_MASK);
            let to = match key {
                gdk::Key::Left if alt => model.up(bar, at),
                gdk::Key::Right if alt => model.down(bar, at),
                gdk::Key::Delete | gdk::Key::KP_Delete => {
                    let name =
                        |spot: Spot| format!("island-{bar}-chip-{}-{}", spot.zone as usize, spot.position);
                    // the Widget after it, which takes its place, or the one before
                    let after = Spot {
                        position: at.position,
                        ..at
                    };
                    let before = at.position.checked_sub(1).map(|position| Spot { position, ..at });
                    *input.refocus.borrow_mut() =
                        [Some(after), before].into_iter().flatten().map(name).collect();
                    input.apply(Change::Remove { bar, at });
                    return glib::Propagation::Stop;
                }
                _ => return glib::Propagation::Proceed,
            };
            // the Widget stays where it is at the ends: nothing to write, and nothing to say
            if let Some(to) = to {
                *input.refocus.borrow_mut() =
                    vec![format!("island-{bar}-chip-{}-{}", to.zone as usize, to.position)];
                *input.announce.borrow_mut() = Some((bar, to));
                input.apply(Change::Move { bar, from: at, to });
            }
            glib::Propagation::Stop
        });
        chip.add_controller(keys);
        chip
    }

    /// What makes a Zona of the preview take a Widget dropped on it: the pointer's place among its
    /// Widgets, given to the model as the Widget and the half of it.
    fn drop_target(self: &Rc<Self>, bar: usize, zone: Zone) -> gtk::DropTarget {
        // the bar and the place of a Widget being dragged, as its drag carries them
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
        // only this bar's own Widgets: a move stays in its bar, so another bar's Zonas are not lit
        target.connect_accept(move |_, drop| {
            let value = (drop.drag()).and_then(|drag| drag.content().value(String::static_type()).ok());
            let value = value.and_then(|value| value.get::<String>().ok());
            value
                .and_then(|value| dragged(&value))
                .is_some_and(|(from, _)| from == bar)
        });
        // where it would land, marked on the Widget it would go before or after
        target.connect_motion(|target, x, _| {
            if let Some(list) = target.widget().and_downcast::<gtk::Box>() {
                mark(&list, place_among(&list, x as f32));
            }
            gdk::DragAction::MOVE
        });
        target.connect_leave(|target| {
            if let Some(list) = target.widget().and_downcast::<gtk::Box>() {
                mark(&list, None);
            }
        });
        let weak = Rc::downgrade(self);
        target.connect_drop(move |target, value, x, _| {
            let (Some(input), Some(list)) = (weak.upgrade(), target.widget().and_downcast::<gtk::Box>())
            else {
                return false;
            };
            mark(&list, None);
            let Some((_, from)) = value.get::<String>().ok().and_then(|value| dragged(&value)) else {
                return false;
            };
            let on = place_among(&list, x as f32);
            let change = (input.model.borrow().as_ref()).and_then(|model| model.dropped(bar, from, zone, on));
            if let Some(change) = change {
                // where it will be, said once the keyboard is on it again
                if let Change::Move { to, .. } = &change {
                    *input.announce.borrow_mut() = Some((bar, *to));
                    *input.refocus.borrow_mut() =
                        vec![format!("island-{bar}-chip-{}-{}", to.zone as usize, to.position)];
                }
                // written once the drop is over: the change makes these Zonas again
                glib::idle_add_local_once(move || input.apply(change));
            }
            true
        });
        target
    }
}

/// How near an edge of the preview's frame a dragged Widget has to be for the preview to scroll
/// that way, in pixels; and how fast it goes at the edge itself, in pixels per second, less the
/// farther from the edge.
const DRAG_EDGE: f64 = 56.0;
const DRAG_SPEED: f64 = 720.0;

/// Makes the preview scroll by itself while a Widget is dragged over `scrolled` near the left or
/// the right edge of it: GTK scrolls for no drag, and the Zona a Widget is to go to can be out of
/// view in an Ilha wider than the frame. It goes on while the pointer rests there (a drag sends
/// no motion to a pointer that rests), a frame at a time, by the frame clock's time, and stops
/// when the drag leaves the frame, ends or goes to the middle. `bars` is what the Zonas are in,
/// for the mark of the drop: what it marked is not where the pointer is once the preview moves.
fn scroll_with_a_dragged_widget(scrolled: &gtk::ScrolledWindow, bars: &gtk::Box) {
    let pointer = Rc::new(Cell::new(None::<f64>));
    let ticking = Rc::new(Cell::new(false));
    let motion = gtk::DropControllerMotion::new();
    motion.connect_motion(glib::clone!(
        #[strong]
        pointer,
        #[strong]
        ticking,
        #[weak]
        scrolled,
        #[weak]
        bars,
        move |controller, x, _| {
            pointer.set(Some(x));
            if ticking.replace(true) {
                return;
            }
            let last = Cell::new(None::<i64>);
            let (pointer, ticking, controller) = (pointer.clone(), ticking.clone(), controller.clone());
            scrolled.add_tick_callback(move |scrolled, clock| {
                let (now, before) = (clock.frame_time(), last.replace(Some(clock.frame_time())));
                // the drag ended (a drop sends no more than the drag's last motion) or left
                let Some(x) = pointer.get().filter(|_| controller.contains_pointer()) else {
                    ticking.set(false);
                    return glib::ControlFlow::Break;
                };
                let width = f64::from(scrolled.width());
                // -1 at the left edge to 1 at the right one, 0 between the edges' two bands
                let toward = match x {
                    x if x < DRAG_EDGE => (x - DRAG_EDGE) / DRAG_EDGE,
                    x if x > width - DRAG_EDGE => (x - (width - DRAG_EDGE)) / DRAG_EDGE,
                    _ => 0.0,
                };
                let seconds = before.map_or(0.0, |before| ((now - before) as f64 / 1e6).min(0.1));
                let adjustment = scrolled.hadjustment();
                let moved = adjustment.value() + toward.clamp(-1.0, 1.0) * DRAG_SPEED * seconds;
                if toward != 0.0 && moved != adjustment.value() {
                    adjustment.set_value(moved);
                    // the mark and the frame of the Zona were for what the pointer was over, which
                    // moved from under it: they are taken away until the pointer moves and the
                    // drag says where it is again
                    let mut zones = Vec::new();
                    zone_lists(bars.upcast_ref(), &mut zones);
                    for list in &zones {
                        mark(list, None);
                        list.unset_state_flags(gtk::StateFlags::DROP_ACTIVE);
                    }
                }
                glib::ControlFlow::Continue
            });
        }
    ));
    motion.connect_leave(glib::clone!(
        #[strong]
        pointer,
        move |_| pointer.set(None)
    ));
    scrolled.add_controller(motion);
}

/// The lists of Widgets of every Zona under `parent`.
fn zone_lists(parent: &gtk::Widget, found: &mut Vec<gtk::Box>) {
    let mut child = parent.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        match widget.downcast_ref::<gtk::Box>() {
            Some(list) if list.has_css_class("island-zone") => found.push(list.clone()),
            _ => zone_lists(&widget, found),
        }
    }
}

/// The Widgets of a Zona of the preview, in order.
fn chips(list: &gtk::Box) -> Vec<gtk::Widget> {
    std::iter::successors(list.first_child(), |child| child.next_sibling())
        .filter(|child| child.has_css_class("island-chip"))
        .collect()
}

/// The Widget a pointer at `x` of `list` is on or nearest to, and the half of it: `None` when the
/// Zona has no Widget, where a drop goes to its end.
fn place_among(list: &gtk::Box, x: f32) -> Option<(usize, Half)> {
    let places: Vec<_> = chips(list)
        .iter()
        .filter_map(|chip| chip.compute_bounds(list))
        .collect();
    (!places.is_empty()).then(|| {
        let at = places.iter().rposition(|bounds| bounds.x() <= x).unwrap_or(0);
        let middle = places[at].x() + places[at].width() / 2.0;
        (at, if x < middle { Half::Before } else { Half::After })
    })
}

/// Marks the Widget a drop at `on` would go before or after, and no other.
fn mark(list: &gtk::Box, on: Option<(usize, Half)>) {
    let chips = chips(list);
    for chip in &chips {
        chip.remove_css_class("drop-before");
        chip.remove_css_class("drop-after");
    }
    if let Some((at, half)) = on
        && let Some(chip) = chips.get(at)
    {
        chip.add_css_class(match half {
            Half::Before => "drop-before",
            Half::After => "drop-after",
        });
    }
}

/// The shell's view of `widget`, with sample data: the Painel never asks the sound server, the
/// players or Koema Comp for them.
fn sample(widget: &Widget, model: &Bars) -> gtk::Widget {
    match widget {
        Widget::Workspaces => zones::island_workspaces(&[true, false, false], |_| {}).upcast(),
        // as wide as the Ilha's own, which keeps the room of the longest title it can show
        Widget::WindowTitle { max_length } => {
            let label = zones::island_window_title(Some(&window_title::cut(&title(), *max_length)));
            zones::keep_title_width(&label, *max_length);
            label.upcast()
        }
        Widget::Media => {
            let shown = media::Shown {
                text: window_title::cut(&gettext("Águas de Março – Elis Regina"), SAMPLE_LETTERS),
                playing: true,
                previous: true,
                play_pause: true,
                next: true,
                // the Painel de mídia is not in the preview
                ..media::Shown::nothing()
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
            let name = koema_config::koema_comp::TilingLayout::label("columns");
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
        Widget::CpuMemory => {
            koema_shell::usage::view::island_cpu_memory(&koema_shell::usage::shown::sample_cpu_memory())
                .upcast()
        }
        Widget::NetworkSpeed => {
            koema_shell::usage::view::island_network_speed(&koema_shell::usage::shown::sample_network_speed())
                .upcast()
        }
        Widget::Timer => koema_shell::timer::view::island_timer(&koema_shell::timer::view::sample()).upcast(),
        Widget::Battery => {
            koema_shell::power::view::island_battery(&koema_shell::power::widget::sample()).upcast()
        }
        Widget::Brightness => {
            koema_shell::brightness::view::island_brightness(&koema_shell::brightness::widget::sample())
                .upcast()
        }
        // the day of the calendar's own clock, which is the Ilha's, and an event of the sample, standing
        // still as the clock's time does
        Widget::Calendar => {
            let today = koema_shell::calendar::source::day_of(
                &koema_shell::calendar::source::Now::from_environment().get(),
            );
            let upcoming = koema_shell::calendar::upcoming::Upcoming {
                text: gettext("Dentista às 15:00"),
                day: today,
            };
            zones::island_calendar(&koema_shell::calendar::upcoming::shown(today, Some(&upcoming))).upcast()
        }
        Widget::Weather => {
            koema_shell::weather::view::island_weather(&koema_shell::weather::view::sample()).upcast()
        }
        Widget::Tiling => koema_shell::layout_picker::island_button(Some("columns"))
            .0
            .upcast(),
        // the Widget is gone from the Ilha while nothing is in use; the preview shows it in use
        Widget::Privacy => {
            koema_shell::privacy::view::island_privacy(&koema_shell::privacy::view::sample()).upcast()
        }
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
