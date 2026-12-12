//! The authentication agent for polkit, against a fake polkitd (and a fake logind) on a private
//! D-Bus bus that each test starts and stops (`private_bus`), and a scripted helper in place of
//! polkit's: nothing here reaches the polkit, the buses or the accounts of whoever runs the
//! tests, and no password is ever checked. The real helper is exercised on a real polkit in a test VM.

#[allow(dead_code)]
mod private_bus;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use glib::variant::{ObjectPath, ToVariant};
use koema_shell::polkit::{
    Conversation, Event, Helper, agent,
    dbus::{Environment, Prompt, Source},
    own_uid,
};
use private_bus::Bus;

const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";
const FAILED: &str = "org.freedesktop.PolicyKit1.Error.Failed";
const AGENT: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const SESSION_ID: &str = "c7";

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// Runs the main context until `done` holds; fails after a few seconds.
fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs the context for a while, for what must not happen.
fn a_while(context: &glib::MainContext) {
    for _ in 0..20 {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

// ---- the scripted helper ----

type Tell = Rc<dyn Fn(Event)>;

#[derive(Default)]
struct Script {
    /// The uid and cookie of each try started.
    started: RefCell<Vec<(u32, String)>>,
    /// What each try is told with, by try.
    events: RefCell<Vec<Tell>>,
    answers: RefCell<Vec<String>>,
    /// The tries that were cancelled.
    cancelled: RefCell<Vec<usize>>,
    cannot_start: Cell<bool>,
}

impl Script {
    /// What the helper says in try `index`.
    fn say(&self, index: usize, event: Event) {
        let say = self.events.borrow()[index].clone();
        say(event);
    }
}

struct Scripted(Rc<Script>);
struct Try(Rc<Script>, usize);

impl Helper for Scripted {
    fn start(&self, uid: u32, cookie: &str, event: Box<dyn Fn(Event)>) -> Option<Box<dyn Conversation>> {
        if self.0.cannot_start.get() {
            return None;
        }
        self.0.started.borrow_mut().push((uid, cookie.to_owned()));
        self.0.events.borrow_mut().push(Rc::from(event));
        Some(Box::new(Try(self.0.clone(), self.0.started.borrow().len() - 1)))
    }
}

impl Conversation for Try {
    fn respond(&self, answer: &mut String) {
        self.0.answers.borrow_mut().push(std::mem::take(answer));
    }
    fn cancel(&self) {
        self.0.cancelled.borrow_mut().push(self.1);
    }
}

// ---- the fake polkitd and logind ----

type Registered = (String, String, String, String);

#[derive(Default)]
struct Authority {
    /// The subject's kind and session, the locale and the path of each registration.
    registered: RefCell<Vec<Registered>>,
    unregistered: RefCell<Vec<String>>,
    /// How many times registering was asked, refused or not.
    attempts: Cell<u32>,
    /// How registering is refused: the error and its message.
    refuse: RefCell<Option<(&'static str, &'static str)>>,
}

/// The fake polkitd on a connection of its own, owning the authority's name; a restart is
/// another connection, as a real polkitd's is another process.
struct Polkitd {
    connection: RefCell<Option<gio::DBusConnection>>,
    state: Rc<Authority>,
}

const AUTHORITY_XML: &str = r#"<!-- as polkitd declares them: the agent's path is a string (`s`); a real polkitd refuses `o` -->
<node><interface name="org.freedesktop.PolicyKit1.Authority">
  <method name="RegisterAuthenticationAgent">
    <arg type="(sa{sv})" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
  </method>
  <method name="UnregisterAuthenticationAgent">
    <arg type="(sa{sv})" direction="in"/><arg type="s" direction="in"/>
  </method>
</interface></node>"#;

fn own_name(connection: &gio::DBusConnection, name: &str) {
    let owned = connection
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            Some(&(name, 4u32).to_variant()), // DO_NOT_QUEUE
            None,
            gio::DBusCallFlags::NONE,
            1000,
            None::<&gio::Cancellable>,
        )
        .unwrap();
    assert_eq!(owned.get::<(u32,)>(), Some((1,)), "{name} was free");
}

impl Polkitd {
    fn new() -> Self {
        Self {
            connection: RefCell::default(),
            state: Rc::default(),
        }
    }

    /// polkitd is there, on a new connection.
    fn start(&self, bus: &Bus) {
        let connection = bus.connect();
        let info = gio::DBusNodeInfo::for_xml(AUTHORITY_XML)
            .unwrap()
            .lookup_interface("org.freedesktop.PolicyKit1.Authority")
            .unwrap();
        let state = self.state.clone();
        connection
            .register_object("/org/freedesktop/PolicyKit1/Authority", &info)
            .method_call(move |_, _, _, _, method, args, invocation| {
                if method == "UnregisterAuthenticationAgent" {
                    let (_, path) = args
                        .get::<((String, HashMap<String, glib::Variant>), String)>()
                        .unwrap();
                    state.unregistered.borrow_mut().push(path);
                    return invocation.return_value(None);
                }
                state.attempts.set(state.attempts.get() + 1);
                if let Some((error, message)) = *state.refuse.borrow() {
                    return invocation.return_dbus_error(error, message);
                }
                let ((kind, details), locale, path) = args
                    .get::<((String, HashMap<String, glib::Variant>), String, String)>()
                    .expect("a subject, a locale and a path");
                let session = details["session-id"].get::<String>().expect("a session id");
                state.registered.borrow_mut().push((kind, session, locale, path));
                invocation.return_value(None)
            })
            .build()
            .unwrap();
        own_name(&connection, AUTHORITY);
        *self.connection.borrow_mut() = Some(connection);
    }

    /// polkitd is gone: its connection closes.
    fn stop(&self) {
        if let Some(connection) = self.connection.take() {
            connection.close_sync(None::<&gio::Cancellable>).unwrap();
        }
    }

    fn restart(&self, bus: &Bus) {
        self.stop();
        // the bus takes the name back when it has seen the connection close
        let probe = bus.connect();
        let deadline = Instant::now() + Duration::from_secs(5);
        while private_bus::owner(&probe, AUTHORITY).is_some() {
            assert!(Instant::now() < deadline, "the name was not released");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.start(bus);
    }

    /// polkitd calls the agent at `agent`; what it is answered with comes later.
    fn call(&self, to: &str, method: &str, params: glib::Variant) -> Reply {
        let reply: Reply = Rc::default();
        let out = reply.clone();
        let connection = self.connection.borrow().clone().expect("polkitd is there");
        connection.call(
            Some(to),
            agent::PATH,
            AGENT,
            method,
            Some(&params),
            None,
            gio::DBusCallFlags::NONE,
            10_000,
            None::<&gio::Cancellable>,
            move |result| {
                *out.borrow_mut() = Some(result.map(|_| ()).map_err(|error| {
                    gio::DBusError::remote_error(&error)
                        .map(|name| name.to_string())
                        .unwrap_or_default()
                }));
            },
        );
        reply
    }

    fn begin(&self, agent: &str, cookie: &str, uids: &[u32]) -> Reply {
        let users: Vec<(String, HashMap<String, glib::Variant>)> = uids
            .iter()
            .map(|uid| {
                (
                    "unix-user".to_owned(),
                    HashMap::from([("uid".to_owned(), uid.to_variant())]),
                )
            })
            .collect();
        let params = (
            "org.freedesktop.policykit.exec",
            "Autenticação é necessária",
            "dialog-password",
            HashMap::<String, String>::new(),
            cookie,
            users,
        )
            .to_variant();
        self.call(agent, "BeginAuthentication", params)
    }

    fn cancel(&self, agent: &str, cookie: &str) -> Reply {
        self.call(agent, "CancelAuthentication", (cookie,).to_variant())
    }
}

/// What a call to the agent was answered with: nothing yet, ok, or the error's name.
type Reply = Rc<RefCell<Option<Result<(), String>>>>;

fn answered(reply: &Reply) -> Option<Result<(), String>> {
    reply.borrow().clone()
}

/// The fake logind: the session of any process is `SESSION_ID`.
fn logind(bus: &Bus) -> gio::DBusConnection {
    const XML: &str = r#"<node>
<interface name="org.freedesktop.login1.Manager">
  <method name="GetSessionByPID"><arg type="u" direction="in"/><arg type="o" direction="out"/></method>
</interface>
<interface name="org.freedesktop.login1.Session"><property name="Id" type="s" access="read"/></interface>
</node>"#;
    const SESSION: &str = "/org/freedesktop/login1/session/_3c7";
    let connection = bus.connect();
    let node = gio::DBusNodeInfo::for_xml(XML).unwrap();
    connection
        .register_object(
            "/org/freedesktop/login1",
            &node.lookup_interface("org.freedesktop.login1.Manager").unwrap(),
        )
        .method_call(|_, _, _, _, _, args, invocation| {
            assert_eq!(
                args.get::<(u32,)>(),
                Some((std::process::id(),)),
                "this process's session"
            );
            let path = ObjectPath::try_from(SESSION.to_owned()).unwrap();
            invocation.return_value(Some(&(path,).to_variant()))
        })
        .build()
        .unwrap();
    connection
        .register_object(
            SESSION,
            &node.lookup_interface("org.freedesktop.login1.Session").unwrap(),
        )
        .property(|_, _, _, _, _| SESSION_ID.to_variant())
        .build()
        .unwrap();
    own_name(&connection, "org.freedesktop.login1");
    connection
}

// ---- the agent under test ----

struct World {
    bus: Bus,
    polkitd: Polkitd,
    script: Rc<Script>,
    source: Source,
    /// The agent's unique name, as polkitd sees it.
    agent: String,
    /// What the agent told the Faixa de erros, in order.
    lines: Rc<RefCell<Vec<Option<String>>>>,
    changes: Rc<Cell<u32>>,
    _logind: Option<gio::DBusConnection>,
    _connection: gio::DBusConnection,
}

fn environment(desktop: Option<&str>) -> Environment {
    Environment {
        desktop: desktop.map(str::to_owned),
        session_id: None,
        locale: "pt_BR.UTF-8".to_owned(),
    }
}

/// The agent on a bus with a fake logind, and a fake polkitd when `with_polkitd`.
fn world(name: &str, with_polkitd: bool, environment: Environment) -> World {
    world_with(name, with_polkitd, true, environment, |_| ())
}

fn world_with(
    name: &str,
    with_polkitd: bool,
    with_logind: bool,
    environment: Environment,
    before: impl FnOnce(&Polkitd),
) -> World {
    let bus = Bus::start(name);
    let polkitd = Polkitd::new();
    before(&polkitd);
    let logind = with_logind.then(|| logind(&bus));
    if with_polkitd {
        polkitd.start(&bus);
    }
    let script = Rc::new(Script::default());
    let lines: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
    let changes = Rc::new(Cell::new(0));
    let connection = bus.connect();
    let source = Source::start(
        Some(&connection),
        environment,
        Box::new(Scripted(script.clone())),
        {
            let changes = changes.clone();
            move |_| changes.set(changes.get() + 1)
        },
        {
            let lines = lines.clone();
            move |text| lines.borrow_mut().push(text)
        },
    );
    World {
        agent: connection.unique_name().unwrap().to_string(),
        bus,
        polkitd,
        script,
        source,
        lines,
        changes,
        _logind: logind,
        _connection: connection,
    }
}

fn asks_password() -> Event {
    Event::Request {
        prompt: "Password: ".to_owned(),
        echo: false,
    }
}

/// A world with a request begun and its first try asking for the password.
fn asking(context: &glib::MainContext, name: &str, uids: &[u32]) -> (World, Reply) {
    let world = world(name, true, environment(Some("Koema")));
    until(context, "registered", || {
        !world.polkitd.state.registered.borrow().is_empty()
    });
    let reply = world.polkitd.begin(&world.agent, "cookie-1", uids);
    until(context, "the first try", || {
        world.script.started.borrow().len() == 1
    });
    world.script.say(0, asks_password());
    until(context, "the prompt", || {
        world
            .source
            .asking()
            .is_some_and(|asking| asking.prompt.is_some())
    });
    (world, reply)
}

#[test]
fn the_agent_registers_for_the_login_session_of_logind() {
    in_own_context(|context| {
        let world = world("polkit-register", true, environment(Some("Koema")));
        until(context, "registered", || {
            !world.polkitd.state.registered.borrow().is_empty()
        });
        assert_eq!(
            *world.polkitd.state.registered.borrow(),
            [(
                "unix-session".to_owned(),
                SESSION_ID.to_owned(),
                "pt_BR.UTF-8".to_owned(),
                agent::PATH.to_owned()
            )]
        );
        a_while(context);
        assert_eq!(world.polkitd.state.registered.borrow().len(), 1, "once");
        assert!(world.lines.borrow().is_empty(), "nothing for the Faixa de erros");
        assert!(world.source.asking().is_none());
    });
}

#[test]
fn without_logind_the_session_of_the_environment_is_used() {
    in_own_context(|context| {
        let mut here = environment(Some("Koema"));
        here.session_id = Some("from-env".to_owned());
        let world = world_with("polkit-session-env", true, false, here, |_| ());
        until(context, "registered", || {
            !world.polkitd.state.registered.borrow().is_empty()
        });
        assert_eq!(world.polkitd.state.registered.borrow()[0].1, "from-env");
    });
}

#[test]
fn a_request_is_answered_after_a_successful_try() {
    in_own_context(|context| {
        let mine = own_uid();
        let (world, reply) = asking(context, "polkit-success", &[mine + 1, mine]);
        let asking = world.source.asking().unwrap();
        assert_eq!(asking.uid, mine, "the user of the session first, when listed");
        assert_eq!(asking.request.uids, [mine + 1, mine]);
        assert_eq!(asking.request.cookie, "cookie-1");
        assert_eq!(asking.request.icon.as_deref(), Some("dialog-password"));
        assert_eq!(
            asking.prompt,
            Some(Prompt {
                text: "Senha".to_owned(),
                echo: false
            })
        );
        assert!(asking.running);
        assert_eq!(*world.script.started.borrow(), [(mine, "cookie-1".to_owned())]);
        assert_eq!(answered(&reply), None, "polkitd waits");

        let mut typed = "hunter2".to_owned();
        world.source.answer(&mut typed);
        assert!(typed.is_empty(), "the answer is erased");
        assert_eq!(*world.script.answers.borrow(), ["hunter2"]);
        let asking = world.source.asking().unwrap();
        assert_eq!(asking.prompt, None, "answered");
        assert!(!format!("{asking:?}").contains("hunter2"));

        world.script.say(0, Event::Completed(true));
        until(context, "polkitd's answer", || answered(&reply).is_some());
        assert_eq!(answered(&reply), Some(Ok(())));
        assert!(world.source.asking().is_none());
        assert!(world.changes.get() > 0);
    });
}

#[test]
fn an_answer_with_nothing_asked_goes_nowhere_and_is_erased() {
    in_own_context(|_| {
        let world = world("polkit-no-prompt", false, environment(Some("Koema")));
        let mut typed = "hunter2".to_owned();
        world.source.answer(&mut typed);
        assert!(typed.is_empty());
        assert!(world.script.answers.borrow().is_empty());
    });
}

#[test]
fn a_wrong_try_and_a_right_one_are_the_same_request() {
    in_own_context(|context| {
        let (world, reply) = asking(context, "polkit-wrong-then-right", &[own_uid()]);
        let mut typed = "wrong".to_owned();
        world.source.answer(&mut typed);
        world.script.say(0, Event::Completed(false));
        let asking = world.source.asking().unwrap();
        assert_eq!(
            asking.message.as_deref(),
            Some("A senha não está certa. Tente de novo.")
        );
        assert_eq!(asking.prompt, None);
        assert_eq!(answered(&reply), None, "the request goes on");

        // each try is a new conversation, with the same cookie
        until(context, "a second try", || {
            world.script.started.borrow().len() == 2
        });
        assert_eq!(
            world.script.started.borrow()[1],
            (own_uid(), "cookie-1".to_owned())
        );
        world.script.say(1, asks_password());
        until(context, "the prompt again", || {
            world
                .source
                .asking()
                .is_some_and(|asking| asking.prompt.is_some())
        });
        let mut typed = "right".to_owned();
        world.source.answer(&mut typed);
        assert_eq!(*world.script.answers.borrow(), ["wrong", "right"]);
        world.script.say(1, Event::Completed(true));
        until(context, "polkitd's answer", || answered(&reply).is_some());
        assert_eq!(answered(&reply), Some(Ok(())));
    });
}

#[test]
fn what_pam_says_is_shown_and_a_try_that_asked_nothing_is_not_started_again() {
    in_own_context(|context| {
        let world = world("polkit-locked", true, environment(Some("Koema")));
        until(context, "registered", || {
            !world.polkitd.state.registered.borrow().is_empty()
        });
        let reply = world.polkitd.begin(&world.agent, "cookie-1", &[own_uid()]);
        until(context, "the first try", || {
            world.script.started.borrow().len() == 1
        });
        world.script.say(
            0,
            Event::Info("The account is locked due to 3 failed logins.".to_owned()),
        );
        world
            .script
            .say(0, Event::Info("(10 minutes left to unlock)".to_owned()));
        // during the try already, all it said: the second line alone would lose the first
        let both =
            "A conta foi travada depois de 3 tentativas de entrada erradas.\n(10 minutos para destravar)";
        assert_eq!(world.source.asking().unwrap().message.as_deref(), Some(both));
        world.script.say(0, Event::Completed(false));
        let asking = world.source.asking().unwrap();
        assert_eq!(
            asking.message.as_deref(),
            Some(
                "A conta foi travada depois de 3 tentativas de entrada erradas.\n(10 minutos para destravar)"
            )
        );
        assert!(!asking.running);
        a_while(context);
        assert_eq!(world.script.started.borrow().len(), 1, "no new try on its own");
        assert_eq!(answered(&reply), None);
        world.source.cancel();
        until(context, "polkitd's answer", || answered(&reply).is_some());
        assert_eq!(answered(&reply), Some(Err(CANCELLED.to_owned())));
    });
}

#[test]
fn the_users_cancel_answers_cancelled_and_stops_the_try() {
    in_own_context(|context| {
        let (world, reply) = asking(context, "polkit-user-cancel", &[own_uid()]);
        world.source.cancel();
        until(context, "polkitd's answer", || answered(&reply).is_some());
        assert_eq!(answered(&reply), Some(Err(CANCELLED.to_owned())));
        assert_eq!(*world.script.cancelled.borrow(), [0]);
        assert!(world.source.asking().is_none());
        // a try that ends after it is not heard
        world.script.say(0, Event::Completed(true));
        assert!(world.source.asking().is_none());
    });
}

#[test]
fn the_authority_cancelling_ends_the_request() {
    in_own_context(|context| {
        let (world, reply) = asking(context, "polkit-authority-cancel", &[own_uid()]);
        let cancel = world.polkitd.cancel(&world.agent, "cookie-1");
        until(context, "both answers", || {
            answered(&reply).is_some() && answered(&cancel).is_some()
        });
        assert_eq!(answered(&reply), Some(Err(CANCELLED.to_owned())));
        assert_eq!(answered(&cancel), Some(Ok(())));
        assert_eq!(*world.script.cancelled.borrow(), [0]);
        assert!(world.source.asking().is_none());
        // a cookie nobody asked is no error
        let unknown = world.polkitd.cancel(&world.agent, "nobody");
        until(context, "its answer", || answered(&unknown).is_some());
        assert_eq!(answered(&unknown), Some(Ok(())));
    });
}

#[test]
fn requests_are_shown_one_at_a_time_in_order() {
    in_own_context(|context| {
        let (world, first) = asking(context, "polkit-queue", &[own_uid()]);
        let second = world.polkitd.begin(&world.agent, "cookie-2", &[own_uid()]);
        let third = world.polkitd.begin(&world.agent, "cookie-3", &[own_uid()]);
        a_while(context);
        assert_eq!(world.source.asking().unwrap().request.cookie, "cookie-1");
        assert_eq!(world.script.started.borrow().len(), 1, "the others wait");

        // polkitd gives up the third while it waits
        let cancel = world.polkitd.cancel(&world.agent, "cookie-3");
        until(context, "the third's answer", || {
            answered(&third).is_some() && answered(&cancel).is_some()
        });
        assert_eq!(answered(&third), Some(Err(CANCELLED.to_owned())));
        assert_eq!(world.source.asking().unwrap().request.cookie, "cookie-1");

        world.source.cancel();
        until(context, "the first's answer", || answered(&first).is_some());
        until(context, "the second's try", || {
            world.script.started.borrow().len() == 2
        });
        assert_eq!(world.script.started.borrow()[1].1, "cookie-2");
        assert_eq!(world.source.asking().unwrap().request.cookie, "cookie-2");
        assert_eq!(answered(&second), None);
        world.script.say(1, Event::Completed(true));
        until(context, "the second's answer", || answered(&second).is_some());
        assert_eq!(answered(&second), Some(Ok(())));
        assert!(world.source.asking().is_none());
    });
}

#[test]
fn another_administrator_is_a_new_try_and_the_old_one_is_not_heard() {
    in_own_context(|context| {
        let mine = own_uid();
        let (world, reply) = asking(context, "polkit-choose", &[mine, mine + 1]);
        world.source.choose(mine + 7); // not listed
        world.source.choose(mine); // already
        assert_eq!(world.script.started.borrow().len(), 1);
        world.source.choose(mine + 1);
        assert_eq!(
            world.script.started.borrow()[1],
            (mine + 1, "cookie-1".to_owned())
        );
        assert_eq!(*world.script.cancelled.borrow(), [0]);
        assert_eq!(world.source.asking().unwrap().uid, mine + 1);
        world.script.say(0, Event::Completed(true));
        assert!(world.source.asking().is_some(), "the old try's end is not heard");
        assert_eq!(answered(&reply), None);
        world.script.say(1, Event::Completed(true));
        until(context, "polkitd's answer", || answered(&reply).is_some());
        assert_eq!(answered(&reply), Some(Ok(())));
    });
}

#[test]
fn a_try_that_cannot_start_fails_the_request() {
    in_own_context(|context| {
        let world = world("polkit-cannot-start", true, environment(Some("Koema")));
        until(context, "registered", || {
            !world.polkitd.state.registered.borrow().is_empty()
        });
        world.script.cannot_start.set(true);
        let reply = world.polkitd.begin(&world.agent, "cookie-1", &[own_uid()]);
        until(context, "polkitd's answer", || answered(&reply).is_some());
        assert_eq!(answered(&reply), Some(Err(FAILED.to_owned())));
        // and a request with nobody to ask
        let nobody = world.polkitd.begin(&world.agent, "cookie-2", &[]);
        until(context, "polkitd's answer", || answered(&nobody).is_some());
        assert_eq!(answered(&nobody), Some(Err(FAILED.to_owned())));
        assert!(world.source.asking().is_none());
    });
}

#[test]
fn a_call_from_anyone_but_polkitd_is_refused() {
    in_own_context(|context| {
        let world = world("polkit-stranger", true, environment(Some("Koema")));
        until(context, "registered", || {
            !world.polkitd.state.registered.borrow().is_empty()
        });
        let stranger = Polkitd::new();
        *stranger.connection.borrow_mut() = Some(world.bus.connect());
        let begin = stranger.begin(&world.agent, "cookie-x", &[own_uid()]);
        let cancel = stranger.cancel(&world.agent, "cookie-x");
        until(context, "both answers", || {
            answered(&begin).is_some() && answered(&cancel).is_some()
        });
        let denied = Some(Err("org.freedesktop.DBus.Error.AccessDenied".to_owned()));
        assert_eq!(answered(&begin), denied);
        assert_eq!(answered(&cancel), denied);
        assert!(world.source.asking().is_none());
        assert!(world.script.started.borrow().is_empty());
        stranger.stop();
    });
}

#[test]
fn another_agent_registered_is_one_line_for_the_faixa() {
    in_own_context(|context| {
        let world = world_with(
            "polkit-already",
            true,
            true,
            environment(Some("Koema")),
            |polkitd| {
                *polkitd.state.refuse.borrow_mut() = Some((
                    FAILED,
                    "An authentication agent already exists for the given subject",
                ));
            },
        );
        until(context, "the line", || !world.lines.borrow().is_empty());
        a_while(context);
        let lines = world.lines.borrow();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0]
                .as_deref()
                .is_some_and(|text| text.contains("Koema Shell"))
        );
    });
}

#[test]
fn any_other_refusal_is_no_line_for_the_faixa() {
    in_own_context(|context| {
        let world = world_with(
            "polkit-refused",
            true,
            true,
            environment(Some("Koema")),
            |polkitd| {
                *polkitd.state.refuse.borrow_mut() = Some((FAILED, "Some other trouble"));
            },
        );
        until(context, "asked", || world.polkitd.state.attempts.get() == 1);
        a_while(context);
        assert!(world.lines.borrow().is_empty());
        assert!(world.polkitd.state.registered.borrow().is_empty());
    });
}

#[test]
fn without_an_authority_nothing_is_said_and_it_registers_when_it_comes() {
    in_own_context(|context| {
        let world = world("polkit-absent", false, environment(Some("Koema")));
        a_while(context);
        assert!(world.lines.borrow().is_empty(), "silent");
        world.polkitd.start(&world.bus);
        until(context, "registered", || {
            !world.polkitd.state.registered.borrow().is_empty()
        });
        assert!(world.lines.borrow().is_empty());
    });
}

#[test]
fn the_agent_registers_again_when_polkitd_comes_back() {
    in_own_context(|context| {
        let world = world("polkit-restart", true, environment(Some("Koema")));
        until(context, "registered", || {
            !world.polkitd.state.registered.borrow().is_empty()
        });
        world.polkitd.restart(&world.bus);
        until(context, "registered again", || {
            world.polkitd.state.registered.borrow().len() == 2
        });
        a_while(context);
        assert_eq!(
            world.polkitd.state.registered.borrow().len(),
            2,
            "once per polkitd"
        );
        // and it is the new polkitd that is obeyed
        let reply = world.polkitd.begin(&world.agent, "cookie-1", &[own_uid()]);
        until(context, "the first try", || {
            world.script.started.borrow().len() == 1
        });
        world.source.cancel();
        until(context, "polkitd's answer", || answered(&reply).is_some());
        assert_eq!(answered(&reply), Some(Err(CANCELLED.to_owned())));
    });
}

#[test]
fn out_of_the_koemas_session_polkitd_is_never_called() {
    in_own_context(|context| {
        for (name, desktop) in [("polkit-window-mode", Some("GNOME")), ("polkit-no-desktop", None)] {
            let world = world(name, true, environment(desktop));
            a_while(context);
            assert!(world.polkitd.state.registered.borrow().is_empty(), "{desktop:?}");
            assert!(world.lines.borrow().is_empty());
            // the agent is not even there to be asked
            let reply = world.polkitd.begin(&world.agent, "cookie-1", &[own_uid()]);
            until(context, "an error", || answered(&reply).is_some());
            assert!(matches!(answered(&reply), Some(Err(_))));
            assert!(world.source.asking().is_none());
            assert!(world.script.started.borrow().is_empty());
        }
    });
}
