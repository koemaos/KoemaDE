//! The power menu's real source: logind on the system bus. It lists no objects, so this asks
//! it by itself: whether each action is free, when it comes and each time the row is made, and
//! the action when the user asks.
//!
//! The bus is the caller's: the shell passes the system bus, tests a private one, so that no
//! test can suspend or power off the machine it runs on. logind is never started by this, and
//! every action is asked without interaction: logind then refuses rather than have the system
//! ask a password.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use glib::variant::ToVariant;

use super::{Action, Service, Shown};
use crate::system_objects::TIMEOUT_MS;

const NAME: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
/// The question and the method of each of [`super::OF_LOGIND`].
const METHODS: [(&str, &str); 3] = [
    ("CanSuspend", "Suspend"),
    ("CanReboot", "Reboot"),
    ("CanPowerOff", "PowerOff"),
];

/// How long the action asked last is not asked again: the second click of a double click on
/// Suspender, which asks no question, would otherwise ask logind twice.
pub const AGAIN_AFTER: Duration = Duration::from_secs(2);

/// logind on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    /// `None` without a system bus.
    connection: Option<gio::DBusConnection>,
    service: Cell<Service>,
    /// How many times logind was asked what is free: only the last answer counts.
    asked: Cell<u64>,
    error: RefCell<Option<String>>,
    /// The action asked last, and when.
    last: Cell<Option<(Action, Instant)>>,
    changed: Box<dyn Fn(&Source)>,
    subscription: RefCell<Option<gio::SignalSubscription>>,
}

impl Source {
    /// Starts following logind on the bus `connection` is on, calling `changed` each time what
    /// it says, or the last error, changes.
    pub fn start(connection: Option<&gio::DBusConnection>, changed: impl Fn(&Source) + 'static) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            service: Cell::default(),
            asked: Cell::default(),
            error: RefCell::default(),
            last: Cell::default(),
            changed: Box::new(changed),
            subscription: RefCell::default(),
        }));
        if let Some(connection) = connection {
            // logind going, coming, or changing hands
            let weak = Rc::downgrade(&source.0);
            let bus = "org.freedesktop.DBus";
            let subscription = connection.subscribe_to_signal(
                Some(bus),
                Some(bus),
                Some("NameOwnerChanged"),
                Some("/org/freedesktop/DBus"),
                Some(NAME),
                gio::DBusSignalFlags::NONE,
                move |_| {
                    if let Some(inner) = weak.upgrade() {
                        Source(inner).refresh();
                    }
                },
            );
            *source.0.subscription.borrow_mut() = Some(subscription);
            source.refresh();
        }
        source
    }

    pub fn service(&self) -> Service {
        self.0.service.get()
    }

    /// What the row shows; `can_quit` is Koema Comp's to say.
    pub fn shown(&self, session: super::Session) -> Shown {
        super::shown(self.service(), session, self.0.error.borrow().as_deref())
    }

    /// Asks logind anew what is free, as when the row is made: who else is logged in, and what
    /// holds the machine awake, change without a word from it. The last error goes.
    pub fn refresh(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let asked = self.0.asked.get() + 1;
        self.0.asked.set(asked);
        if self.0.error.take().is_some() {
            (self.0.changed)(self);
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            let mut answers = Vec::new();
            for (question, _) in METHODS {
                let reply = connection
                    .call_future(
                        Some(NAME),
                        PATH,
                        MANAGER,
                        question,
                        None,
                        None,
                        gio::DBusCallFlags::NO_AUTO_START,
                        TIMEOUT_MS,
                    )
                    .await;
                let answer = reply.ok().and_then(|reply| reply.get::<(String,)>());
                answers.push(answer.map(|(answer,)| super::can(&answer)));
            }
            // an older question may be answered, or given up, after a newer one
            if this.0.asked.get() != asked {
                return;
            }
            // no answer, or nonsense, to any of them: logind is not there
            let service: Service = match answers[..] {
                [Some(suspend), Some(restart), Some(power_off)] => Some([suspend, restart, power_off]),
                _ => None,
            };
            if this.0.service.replace(service) != service {
                (this.0.changed)(&this);
            }
        });
    }

    /// Asks logind for `action`, if it said it is free. Locking and quitting are Koema Comp's: nothing.
    pub fn act(&self, action: Action) {
        let Some(index) = super::OF_LOGIND.iter().position(|of_logind| *of_logind == action) else {
            return;
        };
        if !super::allowed(self.service(), super::Session::default(), action) {
            return;
        }
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let now = Instant::now();
        if (self.0.last.get())
            .is_some_and(|(last, when)| last == action && now.duration_since(when) < AGAIN_AFTER)
        {
            return;
        }
        self.0.last.set(Some((action, now)));
        if self.0.error.take().is_some() {
            (self.0.changed)(self);
        }
        let this = self.clone();
        // false: without interaction, never a password asked
        let reply = connection.call_future(
            Some(NAME),
            PATH,
            MANAGER,
            METHODS[index].1,
            Some(&(false,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        );
        glib::spawn_future_local(async move {
            // free a moment ago, and refused all the same: a program holding it back, for one
            if let Err(mut error) = reply.await {
                gio::DBusError::strip_remote_error(&mut error);
                eprintln!("{} {}", gettext("Koema Shell: energia:"), error.message());
                *this.0.error.borrow_mut() = Some(error.message().to_owned());
                (this.0.changed)(&this);
            }
        });
    }
}
