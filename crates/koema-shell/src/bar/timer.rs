//! The Ilha's timer on screen: one [`Session`] (the timer, the stopwatch and the Pomodoro) for the
//! whole Shell, the Widget of each Ilha that has one, and the Painel they open. What counts is
//! the session's, as a subtraction from the clock that goes on in sleep
//! ([`koema_shell::boottime`]); this keeps it on screen. It keeps one alarm: set for the earliest
//! deadline and, while the Widget is on an Ilha, for the instant its second changes; with
//! nothing counting it is off, and nothing else wakes the Shell for the timer.
//!
//! The times of the Pomodoro are `timer.toml`, read now and whenever it is saved.

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::{Model, timer::Pomodoro as Times};
use koema_shell::{
    boottime::{self, Alarm},
    error_strip::Source,
    timer::{
        session::{Action, AvisoAction, Session, config_from, settings_from},
        view,
    },
};

use self::avisos::Avisos;
use crate::bar::panel::{self, Panels};

mod avisos;
mod content;

/// What shows the session on a Painel, until the Painel goes.
type Content = Rc<dyn Fn(&Session, std::time::Duration)>;

struct Inner {
    session: RefCell<Session>,
    alarm: Alarm,
    views: RefCell<Vec<glib::WeakRef<gtk::Button>>>,
    contents: RefCell<Vec<(glib::WeakRef<gtk::Box>, Content)>>,
    avisos: Avisos,
    /// What the Widgets were last told they hold aloud, so that it is said once a minute.
    spoken: RefCell<String>,
    /// `timer.toml`, and the watch on it.
    file: std::path::PathBuf,
    _files: RefCell<Vec<gio::FileMonitor>>,
    /// A test's moves of the clock.
    _skew: RefCell<Option<gio::FileMonitor>>,
}

/// The one session of the Shell and what shows it.
#[derive(Clone)]
pub struct Timers(Rc<Inner>);

/// `timer.toml` as it is now, with `in_force` kept for what has an error, which the faixa de
/// erros shows.
fn read(in_force: &Times) -> Times {
    let loaded = koema_config::load(&koema_config::dir(), in_force);
    for warning in &loaded.warnings {
        eprintln!("{} {warning}", gettext("Koema Shell: aviso de configuração:"));
    }
    for error in &loaded.errors {
        eprintln!(
            "{} {error}",
            gettext("Koema Shell: erro no arquivo do timer, os tempos em vigor continuam:")
        );
    }
    crate::errors::report(Source::Timer, loaded.errors);
    loaded.config
}

impl Timers {
    /// Starts with the times `timer.toml` says, and tells of what ends on `bus`, the session bus.
    pub fn start(bus: Option<gio::DBusConnection>) -> Self {
        let file = koema_config::dir().join(Times::FILE);
        let times = read(&Times::default());
        let inner = Rc::new_cyclic(|weak: &Weak<Inner>| {
            let (on_alarm, on_button) = (weak.clone(), weak.clone());
            Inner {
                session: RefCell::new(Session::new(settings_from(&times))),
                alarm: Alarm::new(move || {
                    if let Some(inner) = on_alarm.upgrade() {
                        Timers(inner).refresh();
                    }
                }),
                views: RefCell::default(),
                contents: RefCell::default(),
                avisos: Avisos::new(bus, move |action| {
                    if let Some(inner) = on_button.upgrade() {
                        Timers(inner).on_aviso(action);
                    }
                }),
                spoken: RefCell::default(),
                file: file.clone(),
                _files: RefCell::default(),
                _skew: RefCell::default(),
            }
        });
        let timers = Timers(inner);
        timers.follow_the_file();
        // a test that moves the clock: what counts is read again at once
        let weak = Rc::downgrade(&timers.0);
        *timers.0._skew.borrow_mut() = boottime::watch_skew(move || {
            if let Some(inner) = weak.upgrade() {
                Timers(inner).refresh();
            }
        });
        timers
    }

    /// Reads `timer.toml` again whenever it is saved.
    fn follow_the_file(&self) {
        let pending = Rc::new(std::cell::Cell::new(false));
        let monitors = koema_config::watched(self.0.file.clone())
            .into_iter()
            .filter_map(|file| {
                gio::File::for_path(file)
                    .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                    .ok()
            })
            .collect::<Vec<_>>();
        for monitor in &monitors {
            let (weak, pending) = (Rc::downgrade(&self.0), pending.clone());
            monitor.connect_changed(move |_, _, _, _| {
                // read once the save settles, as the other files are
                if !pending.replace(true) {
                    let (weak, pending) = (weak.clone(), pending.clone());
                    glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                        pending.set(false);
                        if let Some(inner) = weak.upgrade() {
                            Timers(inner).reload();
                        }
                    });
                }
            });
        }
        *self.0._files.borrow_mut() = monitors;
    }

    fn reload(&self) {
        let in_force = config_from(&self.0.session.borrow().settings());
        let times = read(&in_force);
        if times != in_force {
            self.act(Action::SetPomodoro(settings_from(&times)));
        }
    }

    /// What the button of an Aviso asks for.
    fn on_aviso(&self, action: AvisoAction) {
        self.act(match action {
            AvisoAction::AddMinute => Action::AddMinute,
            AvisoAction::SkipPhase => Action::Skip,
        });
    }

    /// Does what the person asked, and shows it.
    pub fn act(&self, action: Action) {
        self.0.session.borrow_mut().act(action, boottime::now());
        self.refresh();
    }

    /// Saves the Pomodoro's times in `timer.toml`, and uses them: for the phases that begin from
    /// now on. A file that cannot be written says why, on the faixa de erros, and the times
    /// still hold until the Shell restarts.
    pub fn set_pomodoro(&self, times: Times) {
        self.act(Action::SetPomodoro(settings_from(&times)));
        if let Err(error) = koema_config::timer::save_pomodoro(&self.0.file, &times) {
            eprintln!(
                "{} {error}",
                gettext("Koema Shell: não gravou os tempos do Pomodoro:")
            );
            crate::errors::report(Source::Timer, vec![error]);
        }
    }

    /// What ended is told, everything on screen shows the time it is, and the alarm is set for
    /// the next thing: after any action, and each time the alarm rings.
    fn refresh(&self) {
        let now = boottime::now();
        let told = self.0.session.borrow_mut().poll(now);
        for told in told {
            self.0.avisos.post(told);
        }
        let session = self.0.session.borrow().clone();
        let glance = session.glance(now);
        let on_screen = {
            let mut views = self.0.views.borrow_mut();
            views.retain(|view| view.upgrade().is_some());
            views.iter().filter_map(|view| view.upgrade()).collect::<Vec<_>>()
        };
        let say = *self.0.spoken.borrow() != glance.spoken;
        for view in &on_screen {
            view::show_timer(view, &glance);
            if say {
                view::describe(view, &glance);
            }
        }
        *self.0.spoken.borrow_mut() = glance.spoken.clone();
        // a copy: what a Painel shows may ask for something, which shows again
        let contents: Vec<Content> = {
            let mut contents = self.0.contents.borrow_mut();
            contents.retain(|(root, _)| root.upgrade().is_some());
            contents.iter().map(|(_, show)| show.clone()).collect()
        };
        for show in contents {
            show(&session, now);
        }
        self.0.alarm.set(session.next_wake(now, !on_screen.is_empty()));
    }

    /// A new Widget, showing what counts now and at each change until it goes: a click opens
    /// the Painel below it, the middle button pauses and continues what it shows.
    pub fn view(&self, panels: &Panels) -> gtk::Button {
        let now = boottime::now();
        let button = view::island_timer(&self.0.session.borrow().glance(now));
        let middle = gtk::GestureClick::builder()
            .button(gtk::gdk::BUTTON_MIDDLE)
            .build();
        let timers = self.clone();
        middle.connect_released(move |_, _, _, _| timers.act(Action::PauseShown));
        button.add_controller(middle);
        let (timers, panels) = (self.clone(), panels.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Timer");
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                timers.panel(&panels)
            });
        });
        self.0.views.borrow_mut().push(button.downgrade());
        // the alarm now ticks for it
        self.refresh();
        button
    }
}
