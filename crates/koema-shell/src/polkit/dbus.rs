//! The Koema as polkit's authentication agent for this login session: it registers with polkitd
//! on the system bus, holds each `BeginAuthentication` until the authentication ends, and keeps
//! what is being asked now for the window to show. Requests are shown one at a time.
//!
//! The bus is the caller's: the shell passes the system bus, tests a private one with a fake
//! authority. Nothing here answers for the user: [`Source::answer`] and [`Source::cancel`] are
//! the window's. The password is passed on and erased, and is in no log, error or `Debug`.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

use gettextrs::gettext;
use glib::variant::ToVariant;

use super::{
    Conversation, Event, Helper, Request, agent, agent::AUTHORITY, failure_text, first_uid, in_koema,
    own_uid, pam_text,
};
use crate::system_objects::TIMEOUT_MS;

const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";
const FAILED: &str = "org.freedesktop.PolicyKit1.Error.Failed";
const LOGIN1: &str = "org.freedesktop.login1";

/// What the agent reads of the session it runs in; tests give their own.
#[derive(Clone, Debug, Default)]
pub struct Environment {
    /// `XDG_CURRENT_DESKTOP`: the agent runs only in the Koema's own session.
    pub desktop: Option<String>,
    /// `XDG_SESSION_ID`, for when logind does not say.
    pub session_id: Option<String>,
    /// The language polkitd words its messages in.
    pub locale: String,
}

impl Environment {
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        Self {
            desktop: var("XDG_CURRENT_DESKTOP"),
            session_id: var("XDG_SESSION_ID"),
            locale: var("LC_ALL")
                .or_else(|| var("LC_MESSAGES"))
                .or_else(|| var("LANG"))
                .unwrap_or_else(|| "C".to_owned()),
        }
    }
}

/// What PAM asks of the user now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// In the user's language, as plain text.
    pub text: String,
    /// Whether what is typed may be shown.
    pub echo: bool,
}

/// What is being asked now, as the window shows it. Never holds what the user typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub request: Request,
    /// Who answers.
    pub uid: u32,
    /// What PAM waits for; none while the helper works, or has ended the try.
    pub prompt: Option<Prompt>,
    /// The last thing PAM or the Koema said: a wrong password, a locked account.
    pub message: Option<String>,
    /// Whether a try is going on; after a try ended with no question (a locked account) it is
    /// not, and only [`Source::choose`] or [`Source::cancel`] go on.
    pub running: bool,
}

/// polkitd's request, waiting its turn.
struct Waiting {
    request: Request,
    invocation: gio::DBusMethodInvocation,
}

/// The request shown now and its try.
struct Current {
    request: Request,
    invocation: gio::DBusMethodInvocation,
    uid: u32,
    prompt: Option<Prompt>,
    message: Option<String>,
    /// What the helper said in this try.
    said: Vec<String>,
    /// Whether this try asked for the password: if not, a new try would end the same way.
    asked: bool,
    running: bool,
    /// Tells this try from the ones before it: what an old one says is not heard.
    try_id: u32,
    conversation: Option<Rc<dyn Conversation>>,
}

struct Inner {
    /// `None` without a system bus, or out of the Koema's session: the agent is not there.
    connection: Option<gio::DBusConnection>,
    environment: Environment,
    helper: Box<dyn Helper>,
    changed: Box<dyn Fn(&Source)>,
    /// A line for the Faixa de erros, or none.
    report: Box<dyn Fn(Option<String>)>,
    waiting: RefCell<VecDeque<Waiting>>,
    current: RefCell<Option<Current>>,
    tries: Cell<u32>,
    export: RefCell<Option<gio::RegistrationId>>,
    subscription: RefCell<Option<gio::SignalSubscription>>,
    /// The unique name of the polkitd this agent is registered with, or was last asked to be.
    registered_with: RefCell<Option<String>>,
    told_error: Cell<bool>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let (Some(connection), Some(id)) = (&self.connection, self.export.take()) {
            let _ = connection.unregister_object(id);
        }
    }
}

/// polkit's agent on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

impl Source {
    /// Starts the agent on `connection`, `changed` called each time what is asked changes and
    /// `report` with the line for the Faixa de erros (or none) when another agent holds the
    /// session. Out of the Koema's session (`environment.desktop`) nothing is exported or asked.
    pub fn start(
        connection: Option<&gio::DBusConnection>,
        environment: Environment,
        helper: Box<dyn Helper>,
        changed: impl Fn(&Source) + 'static,
        report: impl Fn(Option<String>) + 'static,
    ) -> Self {
        let connection = connection.filter(|_| in_koema(environment.desktop.as_deref()));
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            environment,
            helper,
            changed: Box::new(changed),
            report: Box::new(report),
            waiting: RefCell::default(),
            current: RefCell::default(),
            tries: Cell::new(0),
            export: RefCell::default(),
            subscription: RefCell::default(),
            registered_with: RefCell::default(),
            told_error: Cell::new(false),
        }));
        let Some(connection) = connection else {
            return source;
        };
        let weak = Rc::downgrade(&source.0);
        match agent::export(connection, move |method, args, invocation| {
            if let Some(inner) = weak.upgrade() {
                Source(inner).called(method, args, invocation);
            }
        }) {
            Ok(id) => *source.0.export.borrow_mut() = Some(id),
            Err(error) => {
                eprintln!(
                    "{} {error}",
                    gettext("Koema Shell: o agente do polkit não foi oferecido:")
                );
                return source;
            }
        }
        // polkitd starting, restarting, or changing hands: the registration is its, and is gone
        let weak = Rc::downgrade(&source.0);
        let bus = "org.freedesktop.DBus";
        let subscription = connection.subscribe_to_signal(
            Some(bus),
            Some(bus),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            Some(AUTHORITY),
            gio::DBusSignalFlags::NONE,
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    Source(inner).register();
                }
            },
        );
        *source.0.subscription.borrow_mut() = Some(subscription);
        source.register();
        source
    }

    /// What is being asked now, if anything.
    pub fn asking(&self) -> Option<Asking> {
        let current = self.0.current.borrow();
        let current = current.as_ref()?;
        Some(Asking {
            request: current.request.clone(),
            uid: current.uid,
            prompt: current.prompt.clone(),
            message: current.message.clone(),
            running: current.running,
        })
    }

    /// Asks the administrator `uid` instead, in a new try: only one of the request's.
    pub fn choose(&self, uid: u32) {
        let old = {
            let mut current = self.0.current.borrow_mut();
            let Some(current) = current.as_mut() else {
                return;
            };
            if current.uid == uid || !current.request.uids.contains(&uid) {
                return;
            }
            current.uid = uid;
            current.message = None;
            current.conversation.take()
        };
        self.start_try();
        if let Some(old) = old {
            old.cancel();
            retire(old);
        }
    }

    /// Gives `answer` to the helper, which checks it through PAM, and erases it, whether or not
    /// anything was asked.
    pub fn answer(&self, answer: &mut String) {
        let conversation = {
            let mut current = self.0.current.borrow_mut();
            let asked = current
                .as_mut()
                .filter(|current| current.running && current.prompt.is_some());
            asked.and_then(|current| {
                current.prompt = None;
                current.conversation.clone()
            })
        };
        match conversation {
            Some(conversation) => conversation.respond(answer),
            None => wipe(answer),
        }
        self.notify();
    }

    /// The user gives up: polkitd is told so, and the next request, if any, is shown.
    pub fn cancel(&self) {
        self.finish(Err(CANCELLED));
    }

    fn notify(&self) {
        (self.0.changed)(self);
    }

    fn called(&self, method: &str, args: glib::Variant, invocation: gio::DBusMethodInvocation) {
        match method {
            "BeginAuthentication" => match Request::parse(&args) {
                Some(request) => {
                    self.0
                        .waiting
                        .borrow_mut()
                        .push_back(Waiting { request, invocation });
                    self.advance();
                }
                None => invocation.return_dbus_error("org.freedesktop.DBus.Error.InvalidArgs", ""),
            },
            "CancelAuthentication" => {
                let cookie = args
                    .get::<(String,)>()
                    .map(|(cookie,)| cookie)
                    .unwrap_or_default();
                self.cancel_cookie(&cookie);
                invocation.return_value(None);
            }
            _ => invocation.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method),
        }
    }

    /// polkitd ends the request of `cookie`: the one shown, or one waiting.
    fn cancel_cookie(&self, cookie: &str) {
        let shown =
            (self.0.current.borrow().as_ref()).is_some_and(|current| current.request.cookie == cookie);
        if shown {
            return self.finish(Err(CANCELLED));
        }
        let waiting = {
            let mut waiting = self.0.waiting.borrow_mut();
            let place = waiting
                .iter()
                .position(|waiting| waiting.request.cookie == cookie);
            place.and_then(|place| waiting.remove(place))
        };
        if let Some(waiting) = waiting {
            waiting.invocation.return_dbus_error(CANCELLED, "");
        }
    }

    /// Shows the next waiting request, when none is shown.
    fn advance(&self) {
        while self.0.current.borrow().is_none() {
            let next = self.0.waiting.borrow_mut().pop_front();
            let Some(Waiting { request, invocation }) = next else {
                return;
            };
            let Some(uid) = first_uid(&request.uids, own_uid()) else {
                invocation.return_dbus_error(FAILED, "no administrator to ask");
                continue;
            };
            *self.0.current.borrow_mut() = Some(Current {
                request,
                invocation,
                uid,
                prompt: None,
                message: None,
                said: Vec::new(),
                asked: false,
                running: false,
                try_id: 0,
                conversation: None,
            });
            self.start_try();
        }
    }

    /// A new try for the shown request and its administrator.
    fn start_try(&self) {
        let id = self.0.tries.get() + 1;
        self.0.tries.set(id);
        let (uid, cookie) = {
            let mut current = self.0.current.borrow_mut();
            let Some(current) = current.as_mut() else {
                return;
            };
            current.try_id = id;
            current.prompt = None;
            current.said.clear();
            current.asked = false;
            current.running = true;
            current.conversation = None;
            (current.uid, current.request.cookie.clone())
        };
        let weak = Rc::downgrade(&self.0);
        let started = self.0.helper.start(
            uid,
            &cookie,
            Box::new(move |event| {
                if let Some(inner) = weak.upgrade() {
                    Source(inner).event(id, event);
                }
            }),
        );
        match started {
            Some(conversation) => {
                let mut current = self.0.current.borrow_mut();
                match current.as_mut().filter(|current| current.try_id == id) {
                    Some(current) => current.conversation = Some(Rc::from(conversation)),
                    None => retire(Rc::from(conversation)),
                }
            }
            None => {
                if (self.0.current.borrow().as_ref()).is_some_and(|current| current.try_id == id) {
                    return self.finish(Err(FAILED));
                }
            }
        }
        self.notify();
    }

    /// What the helper said in try `id`.
    fn event(&self, id: u32, event: Event) {
        let mut retry = false;
        let mut success = false;
        {
            let mut current = self.0.current.borrow_mut();
            let Some(current) = current.as_mut().filter(|current| current.try_id == id) else {
                return;
            };
            match event {
                Event::Request { prompt, echo } => {
                    current.prompt = Some(Prompt {
                        text: pam_text(&prompt),
                        echo,
                    });
                    current.asked = true;
                }
                Event::Error(text) | Event::Info(text) => {
                    // all the try has said so far: PAM's locked account comes as two lines
                    current.said.push(pam_text(&text));
                    current.message = Some(current.said.join("\n"));
                }
                Event::Completed(true) => success = true,
                Event::Completed(false) => {
                    current.running = false;
                    current.prompt = None;
                    current.message = Some(failure_text(&current.said));
                    // not from inside the try's own signal: dropping it ends the helper
                    if let Some(conversation) = current.conversation.take() {
                        retire(conversation);
                    }
                    // a try that never asked would end the same way: the user decides
                    retry = current.asked;
                }
            }
        }
        if success {
            return self.finish(Ok(()));
        }
        if retry {
            let weak = Rc::downgrade(&self.0);
            later(move || {
                if let Some(inner) = weak.upgrade() {
                    Source(inner).retry(id);
                }
            });
        }
        self.notify();
    }

    /// A new try, when try `id` is still the last and has ended.
    fn retry(&self, id: u32) {
        let ended = (self.0.current.borrow().as_ref())
            .is_some_and(|current| current.try_id == id && !current.running);
        if ended {
            self.start_try();
        }
    }

    /// Ends the shown request: `Ok` for an authenticated user, else polkit's error to answer
    /// `BeginAuthentication` with; the helper is stopped; the next request comes.
    fn finish(&self, result: Result<(), &'static str>) {
        let Some(current) = self.0.current.take() else {
            return;
        };
        match result {
            Ok(()) => current.invocation.return_value(None),
            Err(error) => current.invocation.return_dbus_error(error, ""),
        }
        if let Some(conversation) = current.conversation {
            if result.is_err() {
                conversation.cancel();
            }
            retire(conversation);
        }
        self.advance();
        self.notify();
    }

    /// Registers with the polkitd that is there, if it is not yet: asked again when it changes.
    fn register(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let this = self.clone();
        glib::spawn_future_local(async move {
            let owner = connection
                .call_future(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                    "GetNameOwner",
                    Some(&(AUTHORITY,).to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    TIMEOUT_MS,
                )
                .await
                .ok()
                .and_then(|reply| reply.child_value(0).get::<String>());
            // no authority is no error: the machine has no polkit, or it comes later
            let Some(owner) = owner else {
                this.0.registered_with.take();
                return;
            };
            if this.0.registered_with.borrow().as_deref() == Some(&owner) {
                return;
            }
            *this.0.registered_with.borrow_mut() = Some(owner);
            let Some(session_id) = session_id(&connection, &this.0.environment).await else {
                this.0.registered_with.take();
                eprintln!(
                    "{}",
                    gettext("Koema Shell: a sessão de login não foi achada para o agente do polkit")
                );
                return;
            };
            let details = glib::VariantDict::new(None);
            details.insert_value("session-id", &session_id.to_variant());
            let subject = glib::Variant::tuple_from_iter(["unix-session".to_variant(), details.end()]);
            // polkitd takes the agent's path as a string (`s`): it refuses an object path
            let args = glib::Variant::tuple_from_iter([
                subject,
                this.0.environment.locale.to_variant(),
                agent::PATH.to_variant(),
            ]);
            let reply = connection
                .call_future(
                    Some(AUTHORITY),
                    "/org/freedesktop/PolicyKit1/Authority",
                    "org.freedesktop.PolicyKit1.Authority",
                    "RegisterAuthenticationAgent",
                    Some(&args),
                    None,
                    gio::DBusCallFlags::NONE,
                    TIMEOUT_MS,
                )
                .await;
            match reply {
                Ok(_) => {
                    if this.0.told_error.replace(false) {
                        (this.0.report)(None);
                    }
                }
                Err(error) => {
                    let remote = gio::DBusError::remote_error(&error);
                    let name = remote.as_deref().unwrap_or_default();
                    if name == FAILED && error.message().contains("already exists") {
                        this.0.told_error.set(true);
                        (this.0.report)(Some(gettext(
                            "Outro programa já pede as senhas de administrador desta sessão, não o Koema Shell.",
                        )));
                    } else {
                        // asked again when polkitd changes, or not at all if it is gone
                        this.0.registered_with.take();
                        let gone = [
                            "org.freedesktop.DBus.Error.ServiceUnknown",
                            "org.freedesktop.DBus.Error.NameHasNoOwner",
                        ];
                        if !gone.contains(&name) {
                            eprintln!(
                                "{} {}",
                                gettext("Koema Shell: o agente do polkit não foi registrado:"),
                                error.message()
                            );
                        }
                    }
                }
            }
        });
    }
}

/// The login session this process is in: logind's, or `XDG_SESSION_ID`.
async fn session_id(connection: &gio::DBusConnection, environment: &Environment) -> Option<String> {
    let from_logind = async {
        let reply = connection
            .call_future(
                Some(LOGIN1),
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
                "GetSessionByPID",
                Some(&(std::process::id(),).to_variant()),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                TIMEOUT_MS,
            )
            .await
            .ok()?;
        let path = reply.child_value(0).str()?.to_owned();
        let reply = connection
            .call_future(
                Some(LOGIN1),
                &path,
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(&("org.freedesktop.login1.Session", "Id").to_variant()),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                TIMEOUT_MS,
            )
            .await
            .ok()?;
        reply.get::<(glib::Variant,)>()?.0.get::<String>()
    };
    from_logind.await.or_else(|| environment.session_id.clone())
}

/// Ends a conversation later, from the main loop: dropping it stops the helper, which must not
/// happen inside its own signal.
fn retire(conversation: Rc<dyn Conversation>) {
    later(move || drop(conversation));
}

/// Runs `then` from the thread's main context, after what is running now: not from inside a
/// signal of the helper's session.
fn later(then: impl FnOnce() + 'static) {
    glib::spawn_future_local(async move {
        glib::timeout_future(std::time::Duration::ZERO).await;
        then();
    });
}

/// Zeros `answer`, which no try took.
fn wipe(answer: &mut String) {
    let mut bytes = std::mem::take(answer).into_bytes();
    bytes.fill(0);
    std::hint::black_box(&bytes);
}
