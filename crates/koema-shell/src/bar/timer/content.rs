//! The Painel of the timer Widget: three tabs (Timer, Cronômetro, Pomodoro) in a segmented control,
//! and under it the page of the tab. Each page has the time, large, over the line that says what
//! it is doing, a thin bar for how much of it went by, and its buttons. The pages are one
//! homogeneous stack, so the Painel is as high on one tab as on another. All of it is what
//! [`koema_shell::timer::session`] says, drawn again by [`Timers::refresh`](super::Timers) at each
//! change and each second, until the Painel closes; nothing here keeps a count.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_config::timer::{self as limits, Pomodoro as Times};
use koema_shell::timer::{
    State,
    session::{Action, Face, Mode, Primary, Session, config_from},
};

use super::Timers;
use crate::bar::panel::{self, Panels};

/// How wide the Painel is, with its padding.
const WIDTH: i32 = 360;

/// The shortcuts of the timer, in minutes.
const PRESETS: [u64; 5] = [1, 5, 10, 15, 30];

fn page_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Timer => "timer",
        Mode::Stopwatch => "stopwatch",
        Mode::Pomodoro => "pomodoro",
    }
}

fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class(class);
    label
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    match on {
        true => widget.add_css_class(class),
        false => widget.remove_css_class(class),
    }
}

/// A button with an icon and a word, which [`Button::set`] changes.
struct Button {
    root: gtk::Button,
    icon: gtk::Image,
    text: gtk::Label,
}

impl Button {
    fn new(icon: &str, text: &str, class: &str) -> Self {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        content.set_halign(gtk::Align::Center);
        let image = gtk::Image::from_icon_name(icon);
        let words = gtk::Label::new(Some(text));
        content.append(&image);
        content.append(&words);
        let root = gtk::Button::builder().child(&content).build();
        root.add_css_class(class);
        root.update_property(&[gtk::accessible::Property::Label(text)]);
        Self {
            root,
            icon: image,
            text: words,
        }
    }

    fn set(&self, icon: &str, text: &str) {
        self.icon.set_icon_name(Some(icon));
        self.text.set_label(text);
        self.root
            .update_property(&[gtk::accessible::Property::Label(text)]);
    }
}

/// What the main button of a tab shows.
fn primary_look(primary: Primary) -> (&'static str, String) {
    match primary {
        Primary::Start => ("media-playback-start-symbolic", gettext("Iniciar")),
        Primary::Pause => ("media-playback-pause-symbolic", gettext("Pausar")),
        Primary::Resume => ("media-playback-start-symbolic", gettext("Continuar")),
    }
}

/// The parts every page has: the line that says what it does, the time, the bar.
struct Head {
    root: gtk::Box,
    caption: gtk::Label,
    time: gtk::Label,
    bar: gtk::ProgressBar,
    spoken: RefCell<String>,
}

impl Head {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("timer-head");
        let caption = label("", "timer-caption");
        let time = label("", "timer-time");
        let bar = gtk::ProgressBar::new();
        bar.add_css_class("timer-progress");
        root.append(&caption);
        root.append(&time);
        root.append(&bar);
        Self {
            root,
            caption,
            time,
            bar,
            spoken: RefCell::default(),
        }
    }

    fn show(&self, face: &Face, spoken: &str) {
        self.caption.set_label(&face.caption);
        self.time.set_label(&face.text);
        set_class(&self.time, "soon", face.soon);
        // the bar keeps its place on the page that has none, so that the page does not move
        self.bar.set_fraction(face.fraction.unwrap_or(0.0));
        self.bar
            .set_opacity(if face.fraction.is_some() { 1.0 } else { 0.0 });
        // said by the minute, as the Widget's: set only when it changed
        if *self.spoken.borrow() != spoken {
            self.time
                .update_property(&[gtk::accessible::Property::Label(spoken)]);
            *self.spoken.borrow_mut() = spoken.to_owned();
        }
    }
}

/// The main button of a page, and the one that sets it back.
struct Controls {
    row: gtk::Box,
    primary: Button,
    reset: Button,
}

impl Controls {
    fn new() -> Self {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("timer-controls");
        row.set_homogeneous(true);
        let (icon, text) = primary_look(Primary::Start);
        let primary = Button::new(icon, &text, "timer-primary");
        let reset = Button::new(
            "media-skip-backward-symbolic",
            &gettext("Zerar"),
            "timer-secondary",
        );
        row.append(&primary.root);
        row.append(&reset.root);
        Self { row, primary, reset }
    }

    fn show(&self, face: &Face) {
        let (icon, text) = primary_look(face.primary);
        self.primary.set(icon, &text);
        self.primary.root.set_sensitive(face.can_start);
        self.reset.root.set_sensitive(face.can_reset);
    }

    fn connect(&self, timers: &Timers, mode: Mode) {
        let on_primary = timers.clone();
        self.primary
            .root
            .connect_clicked(move |_| on_primary.act(Action::Toggle(mode)));
        let on_reset = timers.clone();
        self.reset
            .root
            .connect_clicked(move |_| on_reset.act(Action::Reset(mode)));
    }
}

/// A field of two digits, which a number typed in and the buttons both change.
fn field(range: std::ops::RangeInclusive<f64>, name: &str) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(*range.start(), *range.end(), 1.0);
    spin.set_numeric(true);
    spin.set_width_chars(2);
    spin.set_max_width_chars(3);
    spin.add_css_class("timer-field");
    spin.update_property(&[gtk::accessible::Property::Label(name)]);
    // a time is two digits: "05"
    spin.connect_output(|spin| {
        spin.set_text(&format!("{:02}", spin.value_as_int()));
        glib::Propagation::Stop
    });
    spin
}

/// Gives `spin` `value` if it holds another: set to what it holds, it would rewrite what a
/// person is typing in it.
fn put(spin: &gtk::SpinButton, value: f64) {
    if (spin.value() - value).abs() > f64::EPSILON {
        spin.set_value(value);
    }
}

/// The page of the timer: shortcuts, and the minutes and seconds to count.
struct TimerPage {
    root: gtk::Box,
    head: Head,
    presets: Vec<(u64, gtk::Button)>,
    minutes: gtk::SpinButton,
    seconds: gtk::SpinButton,
    controls: Controls,
    showing: Rc<Cell<bool>>,
}

impl TimerPage {
    fn new(timers: &Timers) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let head = Head::new();
        let showing = Rc::new(Cell::new(false));

        let presets_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        presets_row.set_homogeneous(true);
        presets_row.add_css_class("timer-presets");
        let presets: Vec<_> = PRESETS
            .iter()
            .map(|minutes| {
                let text = gettext("{n} min").replace("{n}", &minutes.to_string());
                // a label of its own child, so that the name said aloud can be another
                let button = gtk::Button::builder()
                    .child(&gtk::Label::new(Some(&text)))
                    .build();
                button.add_css_class("timer-preset");
                let name = ngettext_minutes(*minutes);
                button.update_property(&[gtk::accessible::Property::Label(&name)]);
                let timers = timers.clone();
                let minutes = *minutes;
                button.connect_clicked(move |_| {
                    timers.act(Action::SetTimer(Duration::from_secs(minutes * 60)));
                });
                presets_row.append(&button);
                (minutes, button)
            })
            .collect();

        let minutes = field(0.0..=99.0, &gettext("Minutos"));
        let seconds = field(0.0..=59.0, &gettext("Segundos"));
        let fields = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        fields.set_homogeneous(true);
        for (title, spin) in [(gettext("Minutos"), &minutes), (gettext("Segundos"), &seconds)] {
            let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let heading = label(&title, "timer-field-title");
            heading.set_xalign(0.0);
            column.append(&heading);
            column.append(spin);
            fields.append(&column);
        }
        let changed = {
            let (timers, minutes, seconds, showing) =
                (timers.clone(), minutes.clone(), seconds.clone(), showing.clone());
            move |_: &gtk::SpinButton| {
                if showing.get() {
                    return;
                }
                let total =
                    u64::from(minutes.value_as_int() as u32) * 60 + u64::from(seconds.value_as_int() as u32);
                timers.act(Action::SetTimer(Duration::from_secs(total)));
            }
        };
        minutes.connect_value_changed(changed.clone());
        seconds.connect_value_changed(changed);

        let controls = Controls::new();
        controls.connect(timers, Mode::Timer);

        let middle = gtk::Box::new(gtk::Orientation::Vertical, 12);
        middle.set_vexpand(true);
        middle.append(&presets_row);
        middle.append(&fields);
        root.append(&head.root);
        root.append(&middle);
        root.append(&controls.row);
        Self {
            root,
            head,
            presets,
            minutes,
            seconds,
            controls,
            showing,
        }
    }

    fn show(&self, session: &Session, now: Duration) {
        let face = session.face(Mode::Timer, now);
        self.head.show(&face, &face.spoken);
        self.controls.show(&face);
        let duration = session.timer_duration();
        let editable = matches!(face.state, State::Idle | State::Finished);
        self.showing.set(true);
        put(&self.minutes, (duration.as_secs() / 60) as f64);
        put(&self.seconds, (duration.as_secs() % 60) as f64);
        self.showing.set(false);
        for spin in [&self.minutes, &self.seconds] {
            spin.set_sensitive(editable);
        }
        for (minutes, button) in &self.presets {
            let chosen = duration == Duration::from_secs(minutes * 60);
            set_class(button, "selected", chosen);
            button.set_sensitive(editable);
            button.update_state(&[gtk::accessible::State::Pressed(if chosen {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
        }
    }
}

/// "5 minutos", "1 minuto": what a shortcut is called aloud.
fn ngettext_minutes(minutes: u64) -> String {
    gettextrs::ngettext("{n} minuto", "{n} minutos", minutes as u32).replace("{n}", &minutes.to_string())
}

/// The page of the stopwatch: the time and its buttons.
struct StopwatchPage {
    root: gtk::Box,
    head: Head,
    controls: Controls,
}

impl StopwatchPage {
    fn new(timers: &Timers) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let head = Head::new();
        let controls = Controls::new();
        controls.connect(timers, Mode::Stopwatch);
        let middle = gtk::Box::new(gtk::Orientation::Vertical, 0);
        middle.set_vexpand(true);
        let hint = label(&gettext("Conta o tempo que passa, sem limite."), "timer-hint");
        hint.set_wrap(true);
        // as wide as the line is, so that the page is not as high as a word-by-word wrap is
        hint.set_width_chars(34);
        hint.set_valign(gtk::Align::Center);
        hint.set_vexpand(true);
        middle.append(&hint);
        root.append(&head.root);
        root.append(&middle);
        root.append(&controls.row);
        Self { root, head, controls }
    }

    fn show(&self, session: &Session, now: Duration) {
        let face = session.face(Mode::Stopwatch, now);
        self.head.show(&face, &face.spoken);
        self.controls.show(&face);
    }
}

/// One of the four times of the Pomodoro: its name, a field and the unit.
fn setting(name: &str, unit: Option<String>, spin: &gtk::SpinButton) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("timer-setting");
    let title = label(name, "timer-setting-title");
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_wrap(true);
    row.append(&title);
    row.append(spin);
    let unit = label(unit.as_deref().unwrap_or(""), "timer-setting-unit");
    unit.set_xalign(0.0);
    unit.set_width_chars(4);
    row.append(&unit);
    row
}

/// The page of the Pomodoro: the phase and round, the time, and under "Ajustar tempos" the four
/// times.
struct PomodoroPage {
    root: gtk::Box,
    head: Head,
    focus: gtk::SpinButton,
    short_break: gtk::SpinButton,
    long_break: gtk::SpinButton,
    rounds: gtk::SpinButton,
    controls: Controls,
    showing: Rc<Cell<bool>>,
}

impl PomodoroPage {
    fn new(timers: &Timers, root_of_the_panel: &gtk::Box) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let head = Head::new();
        let showing = Rc::new(Cell::new(false));
        let range = |range: &std::ops::RangeInclusive<i64>| *range.start() as f64..=*range.end() as f64;
        let focus = field(range(&limits::FOCUS), &gettext("Foco"));
        let short_break = field(range(&limits::SHORT_BREAK), &gettext("Pausa curta"));
        let long_break = field(range(&limits::LONG_BREAK), &gettext("Pausa longa"));
        let rounds = field(range(&limits::ROUNDS), &gettext("Ciclos até a pausa longa"));

        let minutes = || Some(gettext("min"));
        let settings = gtk::Box::new(gtk::Orientation::Vertical, 8);
        settings.add_css_class("timer-settings");
        settings.append(&setting(&gettext("Foco"), minutes(), &focus));
        settings.append(&setting(&gettext("Pausa curta"), minutes(), &short_break));
        settings.append(&setting(&gettext("Pausa longa"), minutes(), &long_break));
        settings.append(&setting(&gettext("Ciclos até a pausa longa"), None, &rounds));
        // shown and hidden, not revealed: a revealer with no transition keeps the room of what
        // it hides, and the Painel is as high as its highest page
        settings.set_visible(false);

        let adjust = gtk::Button::new();
        adjust.add_css_class("timer-adjust");
        let adjust_content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let adjust_title = gtk::Label::new(Some(&gettext("Ajustar tempos")));
        adjust_title.set_hexpand(true);
        adjust_title.set_xalign(0.0);
        let chevron = gtk::Image::from_icon_name("pan-down-symbolic");
        adjust_content.append(&adjust_title);
        adjust_content.append(&chevron);
        adjust.set_child(Some(&adjust_content));
        adjust.update_property(&[gtk::accessible::Property::Label(&gettext("Ajustar tempos"))]);
        adjust.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
        {
            let (settings, chevron, panel_root) =
                (settings.clone(), chevron.clone(), root_of_the_panel.downgrade());
            adjust.connect_clicked(move |adjust| {
                let open = !settings.is_visible();
                settings.set_visible(open);
                chevron.set_icon_name(Some(if open {
                    "pan-up-symbolic"
                } else {
                    "pan-down-symbolic"
                }));
                adjust.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
                // the Painel is as high as its content now
                if let Some(panel_root) = panel_root.upgrade() {
                    panel::fit(&panel_root);
                }
            });
        }

        let changed = {
            let (timers, spins, showing) = (
                timers.clone(),
                [
                    focus.clone(),
                    short_break.clone(),
                    long_break.clone(),
                    rounds.clone(),
                ],
                showing.clone(),
            );
            move |_: &gtk::SpinButton| {
                if showing.get() {
                    return;
                }
                let [focus, short_break, long_break, rounds] = &spins;
                timers.set_pomodoro(Times {
                    focus: focus.value_as_int() as u32,
                    short_break: short_break.value_as_int() as u32,
                    long_break: long_break.value_as_int() as u32,
                    rounds: rounds.value_as_int() as u32,
                });
            }
        };
        for spin in [&focus, &short_break, &long_break, &rounds] {
            spin.connect_value_changed(changed.clone());
        }

        let controls = Controls::new();
        controls.connect(timers, Mode::Pomodoro);
        let skip = Button::new(
            "media-skip-forward-symbolic",
            &gettext("Pular fase"),
            "timer-secondary",
        );
        let on_skip = timers.clone();
        skip.root.connect_clicked(move |_| on_skip.act(Action::Skip));
        // the main button first, then what moves on, then what sets back
        controls
            .row
            .insert_child_after(&skip.root, Some(&controls.primary.root));

        let middle = gtk::Box::new(gtk::Orientation::Vertical, 8);
        middle.set_vexpand(true);
        middle.append(&adjust);
        middle.append(&settings);
        root.append(&head.root);
        root.append(&middle);
        root.append(&controls.row);
        Self {
            root,
            head,
            focus,
            short_break,
            long_break,
            rounds,
            controls,
            showing,
        }
    }

    fn show(&self, session: &Session, now: Duration) {
        let face = session.face(Mode::Pomodoro, now);
        self.head.show(&face, &face.spoken);
        self.controls.show(&face);
        let times = config_from(&session.settings());
        self.showing.set(true);
        put(&self.focus, f64::from(times.focus));
        put(&self.short_break, f64::from(times.short_break));
        put(&self.long_break, f64::from(times.long_break));
        put(&self.rounds, f64::from(times.rounds));
        self.showing.set(false);
    }
}

/// The segmented control: a tab for each mode, marked while something in it is going.
struct Tabs {
    root: gtk::Box,
    tabs: Vec<(Mode, gtk::ToggleButton, gtk::Box)>,
    showing: Rc<Cell<bool>>,
}

impl Tabs {
    fn new(timers: &Timers) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("timer-tabs");
        root.set_homogeneous(true);
        let showing = Rc::new(Cell::new(false));
        let mut group: Option<gtk::ToggleButton> = None;
        let tabs = Mode::ALL
            .iter()
            .map(|mode| {
                let tab = gtk::ToggleButton::builder()
                    .child(&gtk::Label::new(Some(&mode.name())))
                    .build();
                // what is going on in the tab: a dot under its name, which takes no room of its
                // own, so that the Painel is as wide whichever tab is marked
                let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                dot.add_css_class("timer-tab-dot");
                dot.set_halign(gtk::Align::Center);
                dot.set_valign(gtk::Align::End);
                dot.set_margin_bottom(2);
                dot.set_can_target(false);
                let overlay = gtk::Overlay::new();
                overlay.set_child(Some(&tab));
                overlay.add_overlay(&dot);
                tab.add_css_class("timer-tab");
                tab.set_group(group.as_ref());
                group.get_or_insert_with(|| tab.clone());
                let (timers, showing, mode) = (timers.clone(), showing.clone(), *mode);
                tab.connect_toggled(move |tab| {
                    if tab.is_active() && !showing.get() {
                        timers.act(Action::Select(mode));
                    }
                });
                root.append(&overlay);
                (mode, tab, dot)
            })
            .collect();
        Self { root, tabs, showing }
    }

    fn show(&self, session: &Session) {
        self.showing.set(true);
        for (mode, tab, dot) in &self.tabs {
            tab.set_active(*mode == session.selected());
            let going = session.in_progress(*mode);
            dot.set_visible(going);
            let name = match going {
                true => gettext("{name}, em andamento").replace("{name}", &mode.name()),
                false => mode.name(),
            };
            tab.update_property(&[gtk::accessible::Property::Label(&name)]);
        }
        self.showing.set(false);
    }
}

impl Timers {
    /// The Painel's content, made anew each time it opens, which follows the session until it
    /// goes.
    pub(super) fn panel(&self, _panels: &Panels) -> gtk::Widget {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.add_css_class("timer-panel");
        root.set_size_request(WIDTH, -1);

        let tabs = Tabs::new(self);
        let timer = TimerPage::new(self);
        let stopwatch = StopwatchPage::new(self);
        let pomodoro = PomodoroPage::new(self, &root);
        let pages = gtk::Stack::new();
        // as high as the highest, whichever is shown
        pages.set_hhomogeneous(true);
        pages.set_vhomogeneous(true);
        pages.set_transition_type(gtk::StackTransitionType::None);
        pages.add_named(&timer.root, Some(page_name(Mode::Timer)));
        pages.add_named(&stopwatch.root, Some(page_name(Mode::Stopwatch)));
        pages.add_named(&pomodoro.root, Some(page_name(Mode::Pomodoro)));
        root.append(&tabs.root);
        root.append(&pages);

        let show = move |session: &Session, now: Duration| {
            tabs.show(session);
            pages.set_visible_child_name(page_name(session.selected()));
            timer.show(session, now);
            stopwatch.show(session, now);
            pomodoro.show(session, now);
        };
        let session = self.0.session.borrow().clone();
        show(&session, koema_shell::boottime::now());
        self.0
            .contents
            .borrow_mut()
            .push((root.downgrade(), Rc::new(show)));
        root.upcast()
    }
}
