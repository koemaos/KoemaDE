//! The editor of an event, the Painel do calendário's second view: the same Painel, the same
//! width, with the month and the list slid out of the way. Nothing here decides what an event is:
//! the fields fill a [`Draft`], which [`koema_shell::calendar::form`] checks and writes.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_shell::{
    calendar::{
        fields,
        form::{self, Choice, Draft, Remind, Scope, shifted},
        source::Source,
    },
    events::{alarm::ALL_DAY_HOUR, store::OccurrenceId, time::Date},
};

/// What the editor is for.
pub enum Target {
    New,
    Existing {
        id: OccurrenceId,
        /// Part of a series: saving and deleting ask which of it.
        repeats: bool,
        /// What the Painel has to say of how the event was read; empty for nothing.
        warning: String,
    },
}

/// A change waiting for the person to say which of a series it is for, or whether to go on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asking {
    SaveWhich,
    DeleteWhich,
    DeleteSure,
}

/// How high the fields are before they scroll, in px, so that with large text the Painel still
/// fits a 720 px monitor, with the buttons under the fields always in view. With the text 1,5 times
/// larger and a reminder the list does not show (the longest the form gets), all of the fields,
/// the notes too, take 456 px.
const FIELDS_HEIGHT: i32 = 456;

pub struct Editor {
    pub root: gtk::Box,
    source: Rc<Source>,
    /// Goes back to the month, choosing the day when there is one to choose.
    back: Rc<dyn Fn(Option<Date>)>,
    target: Target,
    draft: RefCell<Draft>,
    /// Whether the text of each of the four date and time fields is one.
    valid: Cell<[bool; 4]>,
    /// Set while the fields are being written from the draft, which they must not read back.
    writing: Cell<bool>,
    title: gtk::Entry,
    all_day: gtk::Switch,
    dates: [gtk::Entry; 2],
    times: [gtk::Entry; 2],
    end_name: gtk::Label,
    choices: Vec<(Choice, gtk::ToggleButton)>,
    /// What the list of "Avisar" offers, in its order, and the list.
    reminds: Vec<Remind>,
    remind: gtk::DropDown,
    /// Says that the event has a reminder the list does not show; there only when it has.
    remind_note: gtk::Label,
    /// Says what the list counts from in a whole-day event; there only then.
    remind_hint: gtk::Label,
    location: gtk::Entry,
    notes: gtk::TextBuffer,
    message: gtk::Label,
    footer: gtk::Stack,
    save: gtk::Button,
    /// The buttons that answer the question in the footer.
    answers: gtk::Box,
    ask_text: gtk::Label,
}

fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    label.add_css_class(class);
    label
}

/// The first widget of type `T` below `widget`, going down through the children in order.
fn descendant<T: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Option<T> {
    let mut child = widget.first_child();
    while let Some(found) = child {
        if let Some(wanted) = found.downcast_ref::<T>() {
            return Some(wanted.clone());
        }
        if let Some(wanted) = descendant::<T>(&found) {
            return Some(wanted);
        }
        child = found.next_sibling();
    }
    None
}

/// The popup list of a drop-down opens with the keyboard on its first entry, wherever the chosen
/// one is: this has the keyboard on the chosen one, as a person who opens it to change a choice
/// expects. The list is the popover's, found by looking for it, as GTK gives no way to reach it.
fn open_on_the_chosen(dropdown: &gtk::DropDown) {
    let Some(popover) = descendant::<gtk::Popover>(dropdown.upcast_ref()) else {
        return;
    };
    let dropdown = dropdown.downgrade();
    popover.connect_map(move |popover| {
        let (dropdown, popover) = (dropdown.clone(), popover.downgrade());
        // once the list has its entries in place
        glib::idle_add_local_once(move || {
            let (Some(dropdown), Some(popover)) = (dropdown.upgrade(), popover.upgrade()) else {
                return;
            };
            if let Some(list) = descendant::<gtk::ListView>(popover.upcast_ref()) {
                list.scroll_to(dropdown.selected(), gtk::ListScrollFlags::FOCUS, None);
            }
        });
    });
}

fn button(text: &str, class: &str) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.add_css_class(class);
    button
}

fn entry(width: i32, name: &str) -> gtk::Entry {
    let entry = gtk::Entry::builder().width_chars(width).build();
    entry.add_css_class("calendar-entry");
    entry.update_property(&[gtk::accessible::Property::Label(name)]);
    entry
}

impl Editor {
    /// The editor for `draft`. `back` is called to leave it.
    pub fn new(
        source: Rc<Source>,
        back: Rc<dyn Fn(Option<Date>)>,
        target: Target,
        draft: Draft,
        width: i32,
    ) -> Rc<Editor> {
        let existing = matches!(target, Target::Existing { .. });
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.add_css_class("calendar-editor");
        root.set_size_request(width, -1);

        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let back_button = gtk::Button::from_icon_name("go-previous-symbolic");
        back_button.add_css_class("calendar-step");
        let back_name = gettext("Voltar");
        back_button.set_tooltip_text(Some(&back_name));
        back_button.update_property(&[gtk::accessible::Property::Label(&back_name)]);
        head.append(&back_button);
        let heading = if existing {
            gettext("Editar evento")
        } else {
            gettext("Novo evento")
        };
        head.append(&label(&heading, "calendar-editor-title"));
        root.append(&head);

        let grid = gtk::Grid::builder().column_spacing(12).row_spacing(8).build();
        let name_of = |text: &str, row: i32, grid: &gtk::Grid| {
            let name = label(text, "calendar-field-name");
            name.set_valign(gtk::Align::Center);
            name.set_size_request(80, -1);
            grid.attach(&name, 0, row, 1, 1);
            name
        };
        let (title_name, location_name) = (gettext("Título"), gettext("Local"));
        name_of(&title_name, 0, &grid);
        let title = entry(0, &title_name);
        title.set_hexpand(true);
        title.set_placeholder_text(Some(&gettext("Título do evento")));
        grid.attach(&title, 1, 0, 1, 1);

        name_of(&gettext("Dia inteiro"), 1, &grid);
        let all_day = gtk::Switch::builder()
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .build();
        all_day.update_property(&[gtk::accessible::Property::Label(&gettext("Dia inteiro"))]);
        grid.attach(&all_day, 1, 1, 1, 1);

        let when = |row: i32, name: &str, kind: &str| {
            let name = name_of(name, row, &grid);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let date = entry(11, &format!("{} ({})", name.label(), gettext("data")));
            let time = entry(8, &format!("{} ({})", name.label(), gettext("hora")));
            date.add_css_class(kind);
            line.append(&date);
            line.append(&time);
            grid.attach(&line, 1, row, 1, 1);
            (name, date, time)
        };
        let (_, start_date, start_time) = when(2, &gettext("Início"), "calendar-start");
        let (end_name, end_date, end_time) = when(3, &gettext("Fim"), "calendar-end");

        name_of(&gettext("Repetição"), 4, &grid);
        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(4)
            .row_spacing(4)
            .min_children_per_line(3)
            .max_children_per_line(6)
            .homogeneous(false)
            .build();
        flow.add_css_class("calendar-repeat");
        let mut choices: Vec<(Choice, gtk::ToggleButton)> = Vec::new();
        let mut offered: Vec<Choice> = Vec::new();
        if draft.repeat == Choice::Custom {
            offered.push(Choice::Custom);
        }
        offered.extend(Choice::OFFERED);
        for choice in offered {
            let toggle = gtk::ToggleButton::with_label(&choice.label());
            toggle.add_css_class("calendar-choice");
            if let Some((_, first)) = choices.first() {
                toggle.set_group(Some(first));
            }
            flow.append(&toggle);
            choices.push((choice, toggle));
        }
        // the flow's children are focusable themselves: the toggles are what take the keyboard
        for child in flow_children(&flow) {
            child.set_focusable(false);
        }
        grid.attach(&flow, 1, 4, 1, 1);

        let remind_name = gettext("Avisar");
        // at the top of its cell, level with the list, whether or not the note is under it
        let name = name_of(&remind_name, 5, &grid);
        name.set_valign(gtk::Align::Start);
        name.set_margin_top(8);
        // the choice that says what the file has that the list does not show comes first, as the
        // repetition's does
        let mut reminds: Vec<Remind> = Vec::new();
        if draft.remind == Remind::Custom {
            reminds.push(Remind::Custom);
        }
        reminds.extend(Remind::OFFERED);
        let labels: Vec<String> = reminds.iter().map(|choice| choice.label()).collect();
        let remind = gtk::DropDown::from_strings(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        remind.add_css_class("calendar-remind");
        remind.set_hexpand(true);
        open_on_the_chosen(&remind);
        remind.update_property(&[gtk::accessible::Property::Label(&remind_name)]);
        let remind_note = label(
            &gettext("Este evento tem um lembrete que o formulário não mostra. Ele continua guardado."),
            "calendar-note",
        );
        remind_note.set_wrap(true);
        remind_note.set_max_width_chars(1);
        remind_note.set_visible(false);
        let remind_hint = label("", "calendar-field-name");
        remind_hint.set_wrap(true);
        remind_hint.set_max_width_chars(1);
        remind_hint.set_visible(false);
        let remind_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        remind_box.append(&remind);
        remind_box.append(&remind_note);
        remind_box.append(&remind_hint);
        grid.attach(&remind_box, 1, 5, 1, 1);

        name_of(&location_name, 6, &grid);
        let location = entry(0, &location_name);
        location.set_hexpand(true);
        grid.attach(&location, 1, 6, 1, 1);

        let notes_name = gettext("Notas");
        let name = name_of(&notes_name, 7, &grid);
        name.set_valign(gtk::Align::Start);
        name.set_margin_top(8);
        let notes_view = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .build();
        notes_view.add_css_class("calendar-notes");
        notes_view.update_property(&[gtk::accessible::Property::Label(&notes_name)]);
        let notes_scroll = gtk::ScrolledWindow::builder()
            .child(&notes_view)
            .min_content_height(72)
            .max_content_height(72)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .focusable(false)
            .build();
        notes_scroll.add_css_class("calendar-notes-box");
        grid.attach(&notes_scroll, 1, 7, 1, 1);
        let fields = gtk::ScrolledWindow::builder()
            .child(&grid)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(FIELDS_HEIGHT)
            .focusable(false)
            .build();
        root.append(&fields);

        let message = label("", "calendar-message");
        message.set_wrap(true);
        message.set_max_width_chars(1);
        message.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        root.append(&message);
        if let Target::Existing { warning, .. } = &target
            && !warning.is_empty()
        {
            let note = label(warning, "calendar-note");
            note.set_wrap(true);
            note.set_max_width_chars(1);
            root.append(&note);
        }

        // the footer: what can be done, or the question a choice leaves
        let footer = gtk::Stack::new();
        footer.set_vhomogeneous(true);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.add_css_class("calendar-actions");
        let delete = button(&gettext("Apagar"), "calendar-danger");
        delete.set_visible(existing);
        actions.append(&delete);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        actions.append(&spacer);
        let cancel = button(&gettext("Cancelar"), "calendar-secondary");
        let save = button(&gettext("Salvar"), "calendar-primary");
        actions.append(&cancel);
        actions.append(&save);
        footer.add_named(&actions, Some("actions"));
        let ask = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        ask.add_css_class("calendar-actions");
        let ask_text = label("", "calendar-ask");
        ask_text.set_hexpand(true);
        ask.append(&ask_text);
        let answers = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        ask.append(&answers);
        footer.add_named(&ask, Some("ask"));
        root.append(&footer);

        let editor = Rc::new(Editor {
            root,
            source,
            back,
            target,
            draft: RefCell::new(draft),
            valid: Cell::new([true; 4]),
            writing: Cell::new(false),
            title,
            all_day,
            dates: [start_date, end_date],
            times: [start_time, end_time],
            end_name,
            choices,
            reminds,
            remind,
            remind_note,
            remind_hint,
            location,
            notes: notes_view.buffer(),
            message,
            footer,
            save,
            answers,
            ask_text,
        });
        editor.connect(&back_button, &cancel, &delete);
        editor.show_draft();
        editor
    }

    /// Connects the widgets to the editor. The widgets hold the closures and the editor holds the
    /// widgets, so every closure holds the editor only weakly.
    fn connect(self: &Rc<Self>, back: &gtk::Button, cancel: &gtk::Button, delete: &gtk::Button) {
        for button in [back, cancel] {
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| (editor.back)(None)
            ));
        }
        // what the fields say goes into the draft as it is typed
        self.title.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.draft.borrow_mut().title = editor.title.text().into()
        ));
        self.location.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.draft.borrow_mut().location = editor.location.text().into()
        ));
        self.notes.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                let (start, end) = editor.notes.bounds();
                editor.draft.borrow_mut().notes = editor.notes.text(&start, &end, false).into();
            }
        ));
        self.all_day.connect_active_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                if !editor.writing.get() {
                    let is_new = matches!(editor.target, Target::New);
                    editor
                        .draft
                        .borrow_mut()
                        .set_all_day(editor.all_day.is_active(), is_new);
                    editor.show_draft();
                }
            }
        ));
        for (choice, toggle) in &self.choices {
            let choice = *choice;
            toggle.connect_toggled(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |toggle| {
                    if !editor.writing.get() && toggle.is_active() {
                        editor.draft.borrow_mut().repeat = choice;
                    }
                }
            ));
        }
        self.remind.connect_selected_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |dropdown| {
                if editor.writing.get() {
                    return;
                }
                if let Some(choice) = editor.reminds.get(dropdown.selected() as usize) {
                    editor.draft.borrow_mut().remind = *choice;
                    editor.remind_note.set_visible(*choice == Remind::Custom);
                    editor.show_the_hour();
                    crate::bar::panel::fit(&editor.root);
                }
            }
        ));
        for at in 0..2 {
            self.dates[at].connect_changed(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| editor.read_date(at)
            ));
            self.times[at].connect_changed(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| editor.read_time(at)
            ));
            self.steps(&self.dates[at], move |draft, up| {
                let seconds = if up { 86_400 } else { -86_400 };
                match at {
                    0 => draft.move_start(shifted(draft.start, seconds)),
                    _ => draft.end = shifted(draft.end, seconds),
                }
            });
            self.steps(&self.times[at], move |draft, up| {
                let seconds = if up { 900 } else { -900 };
                match at {
                    0 => draft.move_start(shifted(draft.start, seconds)),
                    _ => draft.end = shifted(draft.end, seconds),
                }
            });
        }
        // Enter in a field is the Salvar button
        for entry in [
            &self.title,
            &self.dates[0],
            &self.dates[1],
            &self.times[0],
            &self.times[1],
        ] {
            entry.connect_activate(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| editor.save_clicked()
            ));
        }
        self.save.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.save_clicked()
        ));
        delete.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.delete_clicked()
        ));

        // Esc goes back a step instead of closing the Painel: out of a question, then out of the editor
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key != gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                editor.escape();
                glib::Propagation::Stop
            }
        ));
        self.root.add_controller(keys);
        // the keyboard starts on the title, once the Painel has slid it in
        let title = self.title.downgrade();
        self.root.connect_map(move |_| {
            let title = title.clone();
            glib::idle_add_local_once(move || {
                if let Some(title) = title.upgrade() {
                    title.grab_focus();
                }
            });
        });
    }

    /// Up and Down on `entry` change the draft by `step`, which is given the draft and whether it
    /// is up.
    fn steps(self: &Rc<Self>, entry: &gtk::Entry, step: impl Fn(&mut Draft, bool) + 'static) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            if !matches!(key, gdk::Key::Up | gdk::Key::Down) {
                return glib::Propagation::Proceed;
            }
            let Some(editor) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            step(&mut editor.draft.borrow_mut(), key == gdk::Key::Up);
            editor.show_draft();
            glib::Propagation::Stop
        });
        entry.add_controller(keys);
    }

    fn read_date(&self, at: usize) {
        if self.writing.get() {
            return;
        }
        let day = fields::parse_date(&self.dates[at].text());
        self.mark(at, day.is_some(), &self.dates[at]);
        if let Some(day) = day {
            let mut draft = self.draft.borrow_mut();
            let mut civil = if at == 0 { draft.start } else { draft.end };
            civil.date = day;
            if at == 0 {
                draft.move_start(civil);
            } else {
                draft.end = civil;
            }
        }
        self.show_the_rest(at);
    }

    fn read_time(&self, at: usize) {
        if self.writing.get() {
            return;
        }
        let time = fields::parse_time(&self.times[at].text());
        self.mark(2 + at, time.is_some(), &self.times[at]);
        if let Some((hour, minute)) = time {
            let mut draft = self.draft.borrow_mut();
            let mut civil = if at == 0 { draft.start } else { draft.end };
            (civil.hour, civil.minute) = (hour, minute);
            if at == 0 {
                draft.move_start(civil);
            } else {
                draft.end = civil;
            }
        }
        self.show_the_rest(at);
    }

    /// Notes that the field number `at` of the four does or does not hold a date or a time.
    fn mark(&self, at: usize, valid: bool, entry: &gtk::Entry) {
        let mut all = self.valid.get();
        all[at] = valid;
        self.valid.set(all);
        if valid {
            entry.remove_css_class("invalid");
        } else {
            entry.add_css_class("invalid");
        }
    }

    /// After the start was typed the end moved with it: its fields say so, except the one being typed in.
    fn show_the_rest(&self, typed: usize) {
        if typed == 0 {
            self.write_end();
        }
        self.update();
    }

    fn clock(&self) -> koema_config::shell::Clock {
        self.source.clock()
    }

    fn write_end(&self) {
        self.writing.set(true);
        let draft = self.draft.borrow();
        self.dates[1].set_text(&fields::date_text(draft.end.date));
        self.times[1].set_text(&fields::time_text(draft.end.hour, draft.end.minute, self.clock()));
        drop(draft);
        for (at, entry) in [(1, &self.dates[1]), (3, &self.times[1])] {
            self.mark(at, true, entry);
        }
        self.writing.set(false);
    }

    /// Writes every field from the draft.
    fn show_draft(&self) {
        self.writing.set(true);
        let draft = self.draft.borrow().clone();
        if self.title.text() != draft.title {
            self.title.set_text(&draft.title);
        }
        if self.location.text() != draft.location {
            self.location.set_text(&draft.location);
        }
        let (start, end) = self.notes.bounds();
        if self.notes.text(&start, &end, false) != draft.notes {
            self.notes.set_text(&draft.notes);
        }
        self.all_day.set_active(draft.all_day);
        for (at, civil) in [draft.start, draft.end].into_iter().enumerate() {
            self.dates[at].set_text(&fields::date_text(civil.date));
            self.times[at].set_text(&fields::time_text(civil.hour, civil.minute, self.clock()));
            self.times[at].set_visible(!draft.all_day);
        }
        self.valid.set([true; 4]);
        for entry in self.dates.iter().chain(&self.times) {
            entry.remove_css_class("invalid");
        }
        self.end_name.set_label(&if draft.all_day {
            gettext("Último dia")
        } else {
            gettext("Fim")
        });
        for (choice, toggle) in &self.choices {
            toggle.set_active(*choice == draft.repeat);
        }
        if let Some(at) = self.reminds.iter().position(|choice| *choice == draft.remind) {
            self.remind.set_selected(at as u32);
        }
        self.remind_note.set_visible(draft.remind == Remind::Custom);
        self.show_the_hour();
        self.writing.set(false);
        self.update();
    }

    /// Under the list, for a whole-day event whose reminder is one the list makes, the hour it
    /// counts from.
    fn show_the_hour(&self) {
        let draft = self.draft.borrow();
        let counts = draft.all_day && !matches!(draft.remind, Remind::Never | Remind::Custom);
        if counts {
            let at = fields::time_text(ALL_DAY_HOUR as u8, 0, self.clock());
            self.remind_hint.set_label(
                &gettext("Dia inteiro: o aviso conta a partir das {time}.").replace("{time}", &at),
            );
        }
        self.remind_hint.set_visible(counts);
    }

    /// Says what is wrong, if anything, and whether it can be saved.
    fn update(&self) {
        let draft = self.draft.borrow();
        let typed = self.valid.get().iter().all(|valid| *valid);
        let problem = if typed {
            draft.problem()
        } else {
            let example = format!(
                "{} {}",
                fields::date_text(draft.start.date),
                fields::time_text(draft.start.hour, draft.start.minute, self.clock())
            );
            Some(gettext("Confira a data e a hora. Exemplo: {example}").replace("{example}", &example))
        };
        self.message.set_label(problem.as_deref().unwrap_or_default());
        self.message.set_visible(problem.is_some());
        self.save.set_sensitive(problem.is_none());
        crate::bar::panel::fit(&self.root);
    }

    fn say(&self, text: &str) {
        self.message.set_label(text);
        self.message.set_visible(true);
        self.show_actions();
        crate::bar::panel::fit(&self.root);
    }

    fn show_actions(&self) {
        self.footer.set_visible_child_name("actions");
    }

    /// Esc: out of a question to the buttons, or out of the editor.
    fn escape(&self) {
        if self.footer.visible_child_name().as_deref() == Some("ask") {
            self.show_actions();
        } else {
            (self.back)(None);
        }
    }

    fn id(&self) -> Option<(&OccurrenceId, bool)> {
        match &self.target {
            Target::New => None,
            Target::Existing { id, repeats, .. } => Some((id, *repeats)),
        }
    }

    fn save_clicked(self: &Rc<Self>) {
        if !self.save.is_sensitive() {
            return;
        }
        match self.id() {
            Some((_, true)) => self.asks(
                Asking::SaveWhich,
                &gettext("Salvar em:"),
                &[(gettext("Só este"), Scope::Only), (gettext("Todos"), Scope::All)],
            ),
            _ => self.write(Scope::All),
        }
    }

    fn delete_clicked(self: &Rc<Self>) {
        match self.id() {
            Some((_, true)) => self.asks(
                Asking::DeleteWhich,
                &gettext("Apagar:"),
                &[(gettext("Só este"), Scope::Only), (gettext("Todos"), Scope::All)],
            ),
            Some(_) => self.asks(
                Asking::DeleteSure,
                &gettext("Apagar este evento?"),
                &[(gettext("Apagar"), Scope::All)],
            ),
            None => {}
        }
    }

    /// Puts the question `text` in the footer, with a button for each of `answers` and one to
    /// think better of it.
    fn asks(self: &Rc<Self>, asking: Asking, text: &str, answers: &[(String, Scope)]) {
        self.ask_text.set_label(text);
        while let Some(child) = self.answers.first_child() {
            self.answers.remove(&child);
        }
        let cancel = button(&gettext("Cancelar"), "calendar-secondary");
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.show_actions()
        ));
        self.answers.append(&cancel);
        for (at, (answer, scope)) in answers.iter().enumerate() {
            // one main button: the first answer, the one that reaches the least
            let class = match (asking == Asking::SaveWhich, at == 0) {
                (true, true) => "calendar-primary",
                (true, false) => "calendar-secondary",
                (false, true) => "calendar-danger-fill",
                (false, false) => "calendar-danger",
            };
            let chosen = button(answer, class);
            let scope = *scope;
            chosen.connect_clicked(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |_| match asking {
                    Asking::SaveWhich => editor.write(scope),
                    _ => editor.remove(scope),
                }
            ));
            self.answers.append(&chosen);
        }
        self.footer.set_visible_child_name("ask");
        if let Some(first) = self.answers.last_child() {
            first.grab_focus();
        }
    }

    fn write(&self, scope: Scope) {
        let draft = self.draft.borrow().clone();
        let (calendar, now) = (self.source.calendar(), self.source.now());
        let done = match self.id() {
            None => form::create(calendar, &draft, &now),
            Some((id, _)) => form::save(calendar, id, &draft, scope, &now),
        };
        match done {
            Ok(()) => (self.back)(Some(draft.start.date)),
            Err(error) => self.say(&error.text()),
        }
    }

    fn remove(&self, scope: Scope) {
        let Some((id, _)) = self.id() else { return };
        let day = self.draft.borrow().start.date;
        match form::delete(self.source.calendar(), id, scope, &self.source.now()) {
            Ok(()) => (self.back)(Some(day)),
            Err(error) => self.say(&error.text()),
        }
    }
}

/// The children a flow box made for what was appended to it.
fn flow_children(flow: &gtk::FlowBox) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut child = flow.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        found.push(widget);
    }
    found
}
