//! The Avisos of the timer: when a timer ends or a Pomodoro changes phase, the Shell posts one
//! Notificação of its own, as any app does, with `Notify` on the session bus, so the server's
//! rules hold for it (the Não perturbe sends it to the Histórico) and it is the server that is
//! asked. What an Aviso offers ("Mais 1 minuto", "Pular a pausa") is a button of it, and its
//! click comes back as `ActionInvoked`. There is no sound of its own.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};
use koema_shell::{
    notifications::dbus::{NAME, PATH},
    timer::session::{AvisoAction, Told},
};

/// How long `Notify` is waited for.
const TIMEOUT_MS: i32 = 2000;
const ICON: &str = "alarm-symbolic";
/// The key of the button an Aviso offers.
const BUTTON: &str = "action";
/// The newest Avisos whose button still does something.
const KEPT: usize = 8;

pub struct Avisos {
    session: Option<gio::DBusConnection>,
    /// The Avisos with a button, by the id the server gave them, the oldest first.
    offered: Rc<RefCell<Vec<(u32, AvisoAction)>>>,
    /// Kept as long as the Shell runs: the button's answer.
    _subscription: Option<gio::SignalSubscription>,
}

impl Avisos {
    /// Posts on `session`, if there is a bus; `act` is called, on the main loop, with what a
    /// button of an Aviso asks for.
    pub fn new(session: Option<gio::DBusConnection>, act: impl Fn(AvisoAction) + 'static) -> Self {
        let offered: Rc<RefCell<Vec<(u32, AvisoAction)>>> = Rc::default();
        let on_signal = offered.clone();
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
                    if key != BUTTON {
                        return;
                    }
                    let action = (on_signal.borrow().iter())
                        .find(|(offered, _)| *offered == id)
                        .map(|(_, action)| *action);
                    if let Some(action) = action {
                        act(action);
                    }
                },
            )
        });
        Self {
            session,
            offered,
            _subscription: subscription,
        }
    }

    /// Posts the Aviso `told` says.
    pub fn post(&self, told: Told) {
        let Some(session) = self.session.clone() else {
            eprintln!(
                "{} {}: {}",
                gettext("Koema Shell: timer sem Aviso, sem barramento de sessão:"),
                told.notice.title,
                told.notice.body
            );
            return;
        };
        let actions = match told.action {
            Some(action) => vec![BUTTON.to_owned(), action.label()],
            None => Vec::new(),
        };
        let hints: HashMap<String, glib::Variant> = HashMap::new();
        // who it is from: the Widget, by the name the Galeria de Widgets gives it
        let app = gettext("Timer e cronômetro");
        let args = (
            &app,
            0u32,
            ICON,
            told.notice.title,
            told.notice.body,
            actions,
            hints,
            -1i32,
        )
            .to_variant();
        let offered = self.offered.clone();
        glib::spawn_future_local(async move {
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
            match (reply, told.action) {
                (Ok(Some((id,))), Some(action)) => {
                    let mut offered = offered.borrow_mut();
                    offered.push((id, action));
                    let extra = offered.len().saturating_sub(KEPT);
                    offered.drain(..extra);
                }
                (Ok(_), _) => {}
                (Err(error), _) => eprintln!("{} {error}", gettext("Koema Shell: Aviso do timer:")),
            }
        });
    }
}
