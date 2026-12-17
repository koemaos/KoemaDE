//! The Avisos of the reminders: when an event's reminder is due, the Shell posts one Notificação
//! of its own, as any app does, with `Notify` on the session bus, so the server's rules hold for
//! it (it comes through the Não perturbe, the tela de bloqueio hides it) and it is the
//! server that is asked. A click on the Aviso comes back as `ActionInvoked` and opens the Painel
//! do calendário on the day of the event. It stays on the screen until it is dismissed. There is no
//! sound of its own.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};
use koema_shell::{
    calendar::reminders::Notice,
    events::time::Date,
    notifications::dbus::{NAME, PATH},
};

/// How long `Notify` is waited for.
const TIMEOUT_MS: i32 = 2000;
/// How many times `Notify` is tried, and how long apart.
const TRIES: u32 = 5;
const RETRY: std::time::Duration = std::time::Duration::from_secs(2);
const ICON: &str = "x-office-calendar-symbolic";
/// The key of the action a click on the Aviso itself is.
const DEFAULT: &str = "default";
/// The newest Avisos whose click still does something.
const KEPT: usize = 16;

pub struct Avisos {
    session: Option<gio::DBusConnection>,
    /// The Avisos posted, by the id the server gave them, the oldest first, with the day each opens.
    shown: Rc<RefCell<Vec<(u32, Date)>>>,
    /// Kept as long as the Shell runs: the click's answer.
    _subscription: Option<gio::SignalSubscription>,
}

impl Avisos {
    /// Posts on `session`, if there is a bus; `open` is called, on the main loop, with the day of
    /// the event when an Aviso is clicked.
    pub fn new(session: Option<gio::DBusConnection>, open: impl Fn(Date) + 'static) -> Self {
        let shown: Rc<RefCell<Vec<(u32, Date)>>> = Rc::default();
        let on_signal = shown.clone();
        let subscription = session.as_ref().map(|session| {
            session.subscribe_to_signal(
                None,
                Some(NAME),
                Some("ActionInvoked"),
                Some(PATH),
                None,
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    let Some((id, key)) = signal.parameters.get::<(u32, String)>() else {
                        return;
                    };
                    if key != DEFAULT {
                        return;
                    }
                    let day = (on_signal.borrow().iter())
                        .find(|(shown, _)| *shown == id)
                        .map(|(_, day)| *day);
                    if let Some(day) = day {
                        open(day);
                    }
                },
            )
        });
        Self {
            session,
            shown,
            _subscription: subscription,
        }
    }

    /// Posts the Aviso `notice` says. `done` is told whether the server took it: a Shell that
    /// starts before the server has its name is told no, and tries again.
    pub fn post(&self, notice: Notice, done: Box<dyn FnOnce(bool)>) {
        let Some(session) = self.session.clone() else {
            // nobody to tell in this session: it is not tried again, and not written down as told
            // either, for a Shell that starts with a bus
            eprintln!(
                "{} {}: {}",
                gettext("Koema Shell: lembrete sem Aviso, sem barramento de sessão:"),
                notice.title,
                notice.body
            );
            drop(done);
            return;
        };
        // the category the server lets through the Não perturbe
        let hints: HashMap<String, glib::Variant> = HashMap::from([(
            "category".to_owned(),
            koema_shell::notifications::REMINDER.to_variant(),
        )]);
        // who it is from: the calendar, not the Shell as a whole
        let app = gettext("Calendário");
        let args = (
            &app,
            0u32,
            ICON,
            &notice.title,
            &notice.body,
            vec![DEFAULT.to_owned(), gettext("Abrir o calendário")],
            hints,
            // it never leaves by itself
            0i32,
        )
            .to_variant();
        let shown = self.shown.clone();
        glib::spawn_future_local(async move {
            // a Shell that has just started may ask before the server has its name on the bus: a
            // few more tries, a moment apart, before it is left to the next look at the reminders
            let mut tries = 0;
            let reply = loop {
                let reply = session
                    .call_future(
                        Some(NAME),
                        PATH,
                        NAME,
                        "Notify",
                        Some(&args),
                        None,
                        gio::DBusCallFlags::NO_AUTO_START,
                        TIMEOUT_MS,
                    )
                    .await
                    .map(|reply| reply.get::<(u32,)>());
                tries += 1;
                if reply.is_ok() || tries == TRIES {
                    break reply;
                }
                glib::timeout_future(RETRY).await;
            };
            match reply {
                Ok(Some((id,))) => {
                    let mut shown = shown.borrow_mut();
                    shown.push((id, notice.day));
                    let extra = shown.len().saturating_sub(KEPT);
                    shown.drain(..extra);
                    drop(shown);
                    done(true);
                }
                Ok(None) => done(true),
                Err(error) => {
                    eprintln!("{} {error}", gettext("Koema Shell: Aviso do lembrete:"));
                    done(false);
                }
            }
        });
    }
}
