//! The Painel do calendário: one component, opened by the clock of the Barra de Tarefas and by
//! the Widget of the Ilha, with the same content in both. The month and the day chosen are on the
//! first view, with the Histórico de notificações under the month; the editor of an event slides in
//! over them and out again. What the events are, when the next one shows and what a key does to
//! the month is [`koema_shell::calendar`]'s; this draws it.

mod agenda;
mod avisos;
mod editor;
mod history;
mod month;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, pango, prelude::*};
use koema_shell::{
    boottime,
    calendar::{
        agenda as rows,
        form::Draft,
        month as model, reminders,
        source::{Source, day_of},
        upcoming, words,
    },
    events::{system, time::Date},
    notifications::dbus::Service,
    zones,
};

pub use history::{Place, history, other_owner, refresh};

use super::panel::{self, Panels};

/// Space around the Painel's content, in px.
const PADDING: i32 = 16;
/// The space between the month and the list of the day.
const GAP: i32 = 24;
/// The column of the list of the day, as wide as its events need.
const AGENDA: i32 = 288;
/// How wide the Painel is, with its padding: the month, the gap and the list of the day. Every
/// view of it is as wide.
const WIDTH: i32 = PADDING * 2 + month::DAY * 7 + GAP + AGENDA;
/// The environment variable with the file to import when the button is pressed, in place of the
/// file chooser, which is the system's and which a test cannot drive.
const IMPORT_VARIABLE: &str = "KOEMA_CALENDAR_IMPORT";

/// The calendar of the session: the file and the next event, which every Painel and the Widgets
/// read, and the Avisos of the reminders.
#[derive(Clone)]
pub struct Calendars {
    source: Rc<Source>,
    /// The clocks of the Barra de Tarefas, one of which a click on an Aviso opens the Painel from.
    clocks: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>>,
    /// The day the next Painel made opens on, when a click on an Aviso asked for one.
    day: Rc<Cell<Option<Date>>>,
    /// A test's moves of the boot clock, which move the calendar's too.
    _skew: Rc<RefCell<Option<gio::FileMonitor>>>,
}

impl Calendars {
    /// `bus` is the session bus, which the Avisos of the reminders go out on; `panels` and
    /// `service` are what a click on one opens the Painel with.
    pub fn start(bus: Option<gio::DBusConnection>, panels: Panels, service: Option<Service>) -> Self {
        // without a home there is no place for the file: what is written then fails, and says so
        let path = system::default_path().unwrap_or_else(|| PathBuf::from("/dev/null/koema/calendar.ics"));
        let source = Source::start(path, super::clock::time(), super::clock::format);
        // each turn of the minute, and a new format or zone, may change the next event
        let weak = Rc::downgrade(&source);
        super::clock::on_each_minute(move || weak.upgrade().inspect(|source| source.tick()).is_some());
        // the clocks of the Barra de Tarefas say the next event too
        source.listen(|| {
            super::clock::show_again();
            true
        });
        let calendars = Self {
            source,
            clocks: Rc::default(),
            day: Rc::default(),
            _skew: Rc::default(),
        };
        let weak = Rc::downgrade(&calendars.source);
        *calendars._skew.borrow_mut() = boottime::watch_skew(move || {
            if let Some(source) = weak.upgrade() {
                source.tick();
            }
        });
        // the reminders: the Aviso, and its click, which opens the Painel on the day
        let opener = calendars.clone();
        let avisos = avisos::Avisos::new(bus, move |day| opener.open_on(&panels, service.as_ref(), day));
        calendars
            .source
            .remind(reminders::memory_path(), move |notice, done| {
                avisos.post(notice, done)
            });
        calendars
    }

    /// Makes `clock`, a clock of a bar, one the Painel can be opened from by an Aviso.
    pub fn opens_from(&self, clock: &gtk::Button) {
        let mut clocks = self.clocks.borrow_mut();
        clocks.retain(|clock| clock.upgrade().is_some());
        clocks.push(clock.downgrade());
    }

    /// Opens the Painel on `day` from a clock of the Barra de Tarefas, a new one if it was open.
    fn open_on(&self, panels: &Panels, service: Option<&Service>, day: Date) {
        let clock = (self.clocks.borrow().iter())
            .filter_map(|clock| clock.upgrade())
            .find(|clock| clock.is_mapped());
        let Some(clock) = clock else { return };
        let widget: &gtk::Widget = clock.upcast_ref();
        self.day.set(Some(day));
        if panels.is_open(widget) {
            panels.close();
        }
        panels.toggle(widget, "calendar-panel", &gettext("Calendário"), || {
            self.content(panels, service)
        });
        self.day.set(None);
    }

    /// What the calendar adds to a clock of the Barra de Tarefas: its tooltip and the next event.
    pub fn says_to_the_clock(&self) -> Rc<dyn Fn() -> (String, Option<String>)> {
        let source = self.source.clone();
        Rc::new(move || {
            let upcoming = source.upcoming();
            (
                upcoming::tooltip(day_of(&source.now()), upcoming.as_ref()),
                upcoming.as_ref().map(upcoming::line),
            )
        })
    }

    /// The Ilha's Widget of the calendar: the date and the next event, kept up to date. Opening
    /// the Painel is [`crate::bar::Sources::calendar`]'s.
    pub fn widget(&self) -> gtk::Button {
        let source = self.source.clone();
        let shown = move || upcoming::shown(day_of(&source.now()), source.upcoming().as_ref());
        let button = zones::island_calendar(&shown());
        let weak = button.downgrade();
        self.source.listen(move || {
            weak.upgrade()
                .inspect(|button| zones::show_calendar(button, &shown()))
                .is_some()
        });
        button
    }

    /// The Painel's content, made anew each time it opens, which follows the calendar until it
    /// goes: the same for the clock of the Barra and for the Widget of the Ilha. `service` is the
    /// Notificações, for the Histórico.
    pub fn content(&self, panels: &Panels, service: Option<&Service>) -> gtk::Widget {
        let (painel, root) = Painel::new(self.source.clone(), panels.clone(), service);
        if let Some(day) = self.day.take() {
            painel.select(day, false);
        }
        // the Painel lives as long as its widget, which owns it; every signal holds it weakly
        let weak = Rc::downgrade(&painel);
        self.source
            .listen(move || weak.upgrade().is_some_and(|painel| painel.listening()));
        root.connect_destroy(move |_| painel.gone());
        root.upcast()
    }
}

/// The notice that the calendar file cannot be read, and the way to start a new one.
struct Notice {
    root: gtk::Box,
    why: gtk::Label,
    path: gtk::Label,
}

struct Painel {
    root: glib::WeakRef<gtk::Box>,
    source: Rc<Source>,
    panels: Panels,
    stack: gtk::Stack,
    month: month::MonthView,
    agenda: agenda::AgendaView,
    next: gtk::Button,
    next_text: gtk::Label,
    /// The day the line "A seguir" leads to.
    next_day: Cell<Option<Date>>,
    notice: Notice,
    import: gtk::Button,
    /// What came of the import: the card, its icon and its words.
    import_card: gtk::Box,
    import_icon: gtk::Image,
    import_line: gtk::Label,
    /// The day chosen, whose month is the one shown.
    selected: Cell<Date>,
    editor: RefCell<Option<Rc<editor::Editor>>>,
    /// Set once the widget is gone, so that the source forgets it.
    closed: Cell<bool>,
}

impl Painel {
    fn new(source: Rc<Source>, panels: Panels, service: Option<&Service>) -> (Rc<Painel>, gtk::Box) {
        let today = day_of(&source.now());
        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
        stack.set_transition_duration(167);
        stack.set_hhomogeneous(true);
        stack.set_vhomogeneous(true);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("calendar-view");
        root.set_size_request(WIDTH, -1);
        root.append(&stack);
        let owner = root.downgrade();
        let painel = Rc::new_cyclic(|weak: &std::rc::Weak<Painel>| {
            let acts = |f: fn(&Rc<Painel>, month::Action)| {
                let weak = weak.clone();
                Rc::new(move |action| {
                    if let Some(painel) = weak.upgrade() {
                        f(&painel, action);
                    }
                }) as Rc<dyn Fn(month::Action)>
            };
            let month = month::MonthView::new(acts(Painel::on_month));
            let on_agenda = {
                let weak = weak.clone();
                Rc::new(move |action| {
                    if let Some(painel) = weak.upgrade() {
                        painel.on_agenda(action);
                    }
                }) as Rc<dyn Fn(agenda::Action)>
            };
            let agenda = agenda::AgendaView::new(on_agenda, AGENDA);

            let next_text = gtk::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            let next_content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            next_content.append(&gtk::Image::from_icon_name("x-office-calendar-symbolic"));
            next_content.append(&next_text);
            next_content.append(&gtk::Image::from_icon_name("go-next-symbolic"));
            let next = gtk::Button::builder().child(&next_content).build();
            next.add_css_class("calendar-next");
            next.set_visible(false);

            let notice = Notice::new();
            let import = gtk::Button::builder()
                .child(&{
                    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    content.append(&gtk::Image::from_icon_name("document-open-symbolic"));
                    content.append(&gtk::Label::new(Some(&gettext("Importar arquivo .ics…"))));
                    content
                })
                .build();
            import.add_css_class("calendar-import");
            // what came of the import: a card with its icon, which a screen reader is told of
            let import_line = gtk::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .wrap(true)
                .wrap_mode(pango::WrapMode::WordChar)
                .max_width_chars(1)
                .build();
            let import_icon = gtk::Image::new();
            import_icon.set_valign(gtk::Align::Start);
            let import_card = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            import_card.add_css_class("calendar-import-result");
            import_card.append(&import_icon);
            import_card.append(&import_line);
            import_card.set_visible(false);

            Painel {
                root: owner,
                source: source.clone(),
                panels,
                stack,
                month,
                agenda,
                next,
                next_text,
                next_day: Cell::new(None),
                notice,
                import,
                import_line,
                import_icon,
                import_card,
                selected: Cell::new(today),
                editor: RefCell::default(),
                closed: Cell::new(false),
            }
        });
        painel.assemble(&root, service);
        painel.refresh(false);
        (painel, root)
    }

    /// Puts the parts in the first view and connects what is pressed.
    fn assemble(self: &Rc<Self>, root: &gtk::Box, service: Option<&Service>) {
        let left = gtk::Box::new(gtk::Orientation::Vertical, 12);
        left.set_size_request(month::DAY * 7, -1);
        left.append(&self.month.root);
        if let Some(service) = service {
            left.append(&history(service, Place::UnderTheMonth));
        }
        let right = gtk::Box::new(gtk::Orientation::Vertical, 8);
        right.append(&self.agenda.root);
        let import = gtk::Box::new(gtk::Orientation::Vertical, 4);
        import.append(&self.import);
        import.append(&self.import_card);
        right.append(&import);
        let columns = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
        columns.append(&left);
        columns.append(&right);

        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.add_css_class("calendar-page");
        page.append(&self.notice.root);
        page.append(&self.next);
        page.append(&columns);
        self.stack.add_named(&page, Some("month"));

        self.next.connect_clicked(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |_| {
                if let Some(day) = painel.next_day.get() {
                    painel.select(day, true);
                }
            }
        ));
        self.import.connect_clicked(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |_| painel.import_clicked()
        ));
        self.notice.button().connect_clicked(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |_| painel.start_again()
        ));
        // the keyboard starts on the chosen day of the month, never on a button above it
        root.connect_map(glib::clone!(
            #[weak(rename_to = painel)]
            self,
            move |_| {
                glib::idle_add_local_once(move || {
                    if painel.stack.visible_child_name().as_deref() == Some("month") {
                        painel.refresh(true);
                    }
                });
            }
        ));
    }

    fn gone(&self) {
        self.closed.set(true);
    }

    /// Whether the source should go on telling this Painel: it redraws.
    fn listening(self: &Rc<Self>) -> bool {
        if self.closed.get() {
            return false;
        }
        self.refresh(false);
        true
    }

    fn on_month(self: &Rc<Self>, action: month::Action) {
        let today = day_of(&self.source.now());
        let selected = self.selected.get();
        match action {
            month::Action::Pick(day) => self.select(day, true),
            month::Action::Key(key) => self.select(model::moved(selected, key, today), true),
            month::Action::Open => {
                self.agenda.first().grab_focus();
            }
            month::Action::Shift(by) => {
                let key = if by < 0 {
                    model::Key::PageUp
                } else {
                    model::Key::PageDown
                };
                self.select(model::moved(selected, key, today), false);
            }
            month::Action::Today => self.select(today, true),
        }
    }

    fn on_agenda(self: &Rc<Self>, action: agenda::Action) {
        let zones = koema_shell::events::time::Zones::new(&self.source.now().timezone());
        match action {
            agenda::Action::New => {
                let now = self.source.now();
                let reading = zones.local_reading(now.to_unix());
                self.edit(editor::Target::New, Draft::fresh(self.selected.get(), reading));
            }
            agenda::Action::Open(id) => {
                let loaded = Draft::load(&self.source.calendar().store(), &id, &zones);
                let warning = self.warning_of(&id);
                if let Some(loaded) = loaded {
                    let target = editor::Target::Existing {
                        id,
                        repeats: loaded.repeats,
                        warning,
                    };
                    self.edit(target, loaded.draft);
                }
            }
        }
    }

    /// What the list says under the event `id` of the day chosen, for the editor to say too.
    fn warning_of(&self, id: &koema_shell::events::store::OccurrenceId) -> String {
        let local = self.source.now().timezone();
        let day = self.selected.get();
        let occurrences = self.source.calendar().store().on_day(day, &local);
        rows::rows(&occurrences, day, self.source.clock())
            .into_iter()
            .find(|row| row.id == *id)
            .map(|row| row.warning)
            .unwrap_or_default()
    }

    /// Chooses `day`, which makes its month the one shown.
    fn select(&self, day: Date, focus: bool) {
        self.selected.set(day);
        self.refresh(focus);
    }

    /// Draws the first view from the calendar. `focus` gives the keyboard to the chosen day.
    fn refresh(&self, focus: bool) {
        let now = self.source.now();
        let (today, selected, local) = (day_of(&now), self.selected.get(), now.timezone());
        let (marked, counts, events) = {
            let calendar = self.source.calendar();
            let store = calendar.store();
            let marked = store.days_with_events(selected.year, selected.month, &local);
            let counts: HashMap<u8, usize> = marked
                .iter()
                .filter_map(|day| Date::new(selected.year, selected.month, *day).map(|date| (*day, date)))
                .map(|(day, date)| (day, store.on_day(date, &local).len()))
                .collect();
            let events = rows::rows(&store.on_day(selected, &local), selected, self.source.clock());
            (marked, counts, events)
        };
        let grid = model::month(
            selected.year,
            selected.month,
            words::week_start(),
            today,
            selected,
            &marked,
        );
        let away = (selected.year, selected.month) != (today.year, today.month);
        let count = |date: Date| {
            if date.month == selected.month && date.year == selected.year {
                counts.get(&date.day).copied().unwrap_or(0)
            } else {
                0
            }
        };
        self.month.show(&grid, &count, away, focus);

        let problem = self.source.calendar().problem();
        self.agenda.show(selected, &events, problem.is_none());
        self.import.set_sensitive(problem.is_none());
        let was = (self.notice.root.is_visible(), self.next.is_visible());
        self.notice.show(
            problem.as_ref().map(|problem| problem.text()),
            self.source.calendar().path(),
        );

        let upcoming = self.source.upcoming();
        self.next.set_visible(upcoming.is_some());
        if let Some(upcoming) = &upcoming {
            let line = upcoming::line(upcoming);
            self.next_text.set_label(&line);
            self.next
                .update_property(&[gtk::accessible::Property::Label(&line)]);
        }
        self.next_day.set(upcoming.map(|upcoming| upcoming.day));
        if was != (self.notice.root.is_visible(), self.next.is_visible()) {
            self.fit();
        }
    }

    /// Opens the editor over the month.
    fn edit(self: &Rc<Self>, target: editor::Target, draft: Draft) {
        let weak = Rc::downgrade(self);
        let back: Rc<dyn Fn(Option<Date>)> = Rc::new(move |day| {
            if let Some(painel) = weak.upgrade() {
                painel.leave_editor(day);
            }
        });
        let editor = editor::Editor::new(self.source.clone(), back, target, draft, WIDTH - PADDING * 2);
        if let Some(old) = self.stack.child_by_name("editor") {
            self.stack.remove(&old);
        }
        self.stack.add_named(&editor.root, Some("editor"));
        self.stack
            .set_visible_child_full("editor", gtk::StackTransitionType::SlideLeft);
        *self.editor.borrow_mut() = Some(editor);
        // every view is as high as the highest, so the Painel takes the editor's height now
        self.fit();
    }

    /// Goes back to the month, on `day` when there is one to choose.
    fn leave_editor(self: &Rc<Self>, day: Option<Date>) {
        if let Some(day) = day {
            self.selected.set(day);
        }
        self.stack
            .set_visible_child_full("month", gtk::StackTransitionType::SlideRight);
        self.refresh(true);
        // once it has slid out
        let painel = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(500), move || {
            let Some(painel) = painel.upgrade() else { return };
            if painel.stack.visible_child_name().as_deref() == Some("month") {
                if let Some(old) = painel.stack.child_by_name("editor") {
                    painel.stack.remove(&old);
                }
                painel.editor.take();
                painel.fit();
            }
        });
    }

    fn import_clicked(self: &Rc<Self>) {
        if let Some(file) = std::env::var_os(IMPORT_VARIABLE) {
            self.imported(Path::new(&file));
            return;
        }
        // the chooser takes the keyboard, which would close the Painel
        let hold = self.panels.hold();
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Calendários (.ics)")));
        filter.add_pattern("*.ics");
        filter.add_mime_type("text/calendar");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Importar eventos"))
            .filters(&filters)
            .default_filter(&filter)
            .modal(true)
            .build();
        let window = self
            .root
            .upgrade()
            .and_then(|root| root.root())
            .and_downcast::<gtk::Window>();
        dialog.open(
            window.as_ref(),
            None::<&gio::Cancellable>,
            glib::clone!(
                #[weak(rename_to = painel)]
                self,
                move |chosen| {
                    drop(hold);
                    if let Some(path) = chosen.ok().and_then(|file| file.path()) {
                        painel.imported(&path);
                    }
                }
            ),
        );
    }

    /// Imports `file` and says what came of it in one line.
    fn imported(&self, file: &Path) {
        match self.source.calendar().import(file) {
            Ok(report) => self.say(&rows::import_text(&report), false),
            Err(error) => self.say(&error.text(), true),
        }
    }

    fn start_again(&self) {
        match self.source.calendar().set_aside() {
            Ok(Some(kept)) => {
                let name = kept
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.say(
                    &gettext("O arquivo antigo foi guardado como {name}.").replace("{name}", &name),
                    false,
                );
            }
            Ok(None) => {}
            Err(error) => self.say(&error.text(), true),
        }
    }

    /// The card under the import button, and a screen reader's telling of it: it comes with no
    /// keyboard focus, so nothing but this would say it. As the Avisos do, the reader is told
    /// through GTK and, GTK's telling not reaching Orca, to Orca directly.
    fn say(&self, text: &str, error: bool) {
        self.import_line.set_label(text);
        self.import_icon.set_icon_name(Some(if error {
            "dialog-warning-symbolic"
        } else {
            "object-select-symbolic"
        }));
        self.import_card.set_visible(true);
        if error {
            self.import_card.add_css_class("error");
        } else {
            self.import_card.remove_css_class("error");
        }
        let priority = if error {
            gtk::AccessibleAnnouncementPriority::High
        } else {
            gtk::AccessibleAnnouncementPriority::Medium
        };
        self.import_line.announce(text, priority);
        koema_shell::accessibility::say(text);
        self.fit();
    }

    /// Makes the Painel as high as the view in it now.
    fn fit(&self) {
        if let Some(root) = self.root.upgrade() {
            panel::fit(&root);
        }
    }
}

impl Notice {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        root.add_css_class("calendar-notice");
        root.set_visible(false);
        let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        icon.set_valign(gtk::Align::Start);
        root.append(&icon);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
        text.set_hexpand(true);
        let title = gtk::Label::builder()
            .label(gettext("O arquivo de eventos não pôde ser lido"))
            .xalign(0.0)
            .build();
        title.add_css_class("calendar-notice-title");
        let why = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .max_width_chars(1)
            .build();
        // as wide as the Painel lets it be, never wider: a long path must not widen the Painel
        let path = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::Middle)
            .max_width_chars(1)
            .selectable(true)
            .build();
        path.add_css_class("calendar-notice-path");
        text.append(&title);
        text.append(&why);
        text.append(&path);
        root.append(&text);
        let button = gtk::Button::with_label(&gettext("Começar de novo"));
        button.add_css_class("calendar-secondary");
        button.set_valign(gtk::Align::Center);
        button.set_tooltip_text(Some(&gettext(
            "Põe o arquivo de lado, sem apagar, e começa um calendário vazio",
        )));
        root.append(&button);
        Notice { root, why, path }
    }

    fn button(&self) -> gtk::Button {
        self.root
            .last_child()
            .and_downcast::<gtk::Button>()
            .expect("the notice ends in its button")
    }

    fn show(&self, problem: Option<String>, path: &Path) {
        self.root.set_visible(problem.is_some());
        if let Some(problem) = problem {
            self.why.set_label(&problem);
            self.path.set_label(&path.display().to_string());
            self.path.set_tooltip_text(Some(&path.display().to_string()));
        }
    }
}
