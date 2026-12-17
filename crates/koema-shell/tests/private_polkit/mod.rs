//! A fake polkitd for tests, on a private system bus and a thread of its own: it takes the
//! registration of an authentication agent, asks it for a password as polkitd does
//! (`BeginAuthentication`, `CancelAuthentication`) and records what the agent answers. It checks
//! no password and authorizes nothing; no test reaches the polkit of the machine it runs on.
//! `tests/polkit_dbus.rs` has its own, on the test's thread, for the agent without a window.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use glib::variant::ToVariant;

const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const AGENT: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
use koema_shell::polkit::agent::PATH as AGENT_PATH;

const XML: &str = r#"<!-- as polkitd declares them: the agent's path is a string (`s`); a real polkitd refuses `o` -->
<node><interface name="org.freedesktop.PolicyKit1.Authority">
  <method name="RegisterAuthenticationAgent">
    <arg type="(sa{sv})" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
  </method>
  <method name="UnregisterAuthenticationAgent">
    <arg type="(sa{sv})" direction="in"/><arg type="s" direction="in"/>
  </method>
</interface></node>"#;

/// What a call to the agent was answered with: nothing yet, ok, or the error's name.
pub type Reply = Arc<Mutex<Option<Result<(), String>>>>;

type Job = Box<dyn FnOnce(&gio::DBusConnection) + Send>;

#[derive(Default)]
struct State {
    /// The agent's unique name, once it registered.
    agent: Option<String>,
    /// How many times registering was asked.
    attempts: u32,
}

pub struct Polkitd {
    state: Arc<Mutex<State>>,
    jobs: mpsc::Sender<Job>,
}

impl Polkitd {
    /// polkitd on the bus at `address`, owning the authority's name.
    pub fn start(address: &str) -> Self {
        let state: Arc<Mutex<State>> = Arc::default();
        let (jobs, todo) = mpsc::channel::<Job>();
        let (ready, started) = mpsc::channel();
        let (address, shared) = (address.to_owned(), state.clone());
        std::thread::spawn(move || {
            let context = glib::MainContext::new();
            context
                .with_thread_default(|| {
                    let connection = gio::DBusConnection::for_address_sync(
                        &address,
                        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                        None,
                        None::<&gio::Cancellable>,
                    )
                    .unwrap();
                    let info = gio::DBusNodeInfo::for_xml(XML)
                        .unwrap()
                        .lookup_interface("org.freedesktop.PolicyKit1.Authority")
                        .unwrap();
                    connection
                        .register_object("/org/freedesktop/PolicyKit1/Authority", &info)
                        .method_call(move |_, sender, _, _, method, _, invocation| {
                            if method == "RegisterAuthenticationAgent" {
                                let mut state = shared.lock().unwrap();
                                state.attempts += 1;
                                state.agent = sender.map(str::to_owned);
                            }
                            invocation.return_value(None)
                        })
                        .build()
                        .unwrap();
                    let owned = connection
                        .call_sync(
                            Some("org.freedesktop.DBus"),
                            "/org/freedesktop/DBus",
                            "org.freedesktop.DBus",
                            "RequestName",
                            Some(&(AUTHORITY, 4u32).to_variant()), // DO_NOT_QUEUE
                            None,
                            gio::DBusCallFlags::NONE,
                            1000,
                            None::<&gio::Cancellable>,
                        )
                        .unwrap();
                    assert_eq!(owned.get::<(u32,)>(), Some((1,)), "{AUTHORITY} was free");
                    ready.send(()).unwrap();
                    while !connection.is_closed() {
                        while let Ok(job) = todo.try_recv() {
                            job(&connection);
                        }
                        while context.iteration(false) {}
                        std::thread::sleep(Duration::from_millis(2));
                    }
                })
                .unwrap();
        });
        started.recv().unwrap();
        Self { state, jobs }
    }

    /// Whether the agent has registered.
    pub fn registered(&self) -> bool {
        self.state.lock().unwrap().agent.is_some()
    }

    /// How many times registering was asked.
    pub fn attempts(&self) -> u32 {
        self.state.lock().unwrap().attempts
    }

    fn call(&self, method: &'static str, params: glib::Variant) -> Reply {
        let reply: Reply = Arc::default();
        let (out, state) = (reply.clone(), self.state.clone());
        let job: Job = Box::new(move |connection| {
            let agent = state.lock().unwrap().agent.clone().expect("the agent registered");
            connection.call(
                Some(&agent),
                AGENT_PATH,
                AGENT,
                method,
                Some(&params),
                None,
                gio::DBusCallFlags::NONE,
                600_000,
                None::<&gio::Cancellable>,
                move |result| {
                    *out.lock().unwrap() = Some(result.map(|_| ()).map_err(|error| {
                        gio::DBusError::remote_error(&error)
                            .map(|name| name.to_string())
                            .unwrap_or_else(|| error.to_string())
                    }));
                },
            );
        });
        self.jobs.send(job).unwrap();
        reply
    }

    /// polkitd asks the agent to authenticate one of `uids`; the reply comes when it ends.
    pub fn begin(&self, cookie: &str, message: &str, icon: &str, uids: &[u32]) -> Reply {
        self.begin_action("org.freedesktop.policykit.exec", cookie, message, icon, uids)
    }

    /// [`Polkitd::begin`] for the action `action_id`.
    pub fn begin_action(&self, action_id: &str, cookie: &str, message: &str, icon: &str, uids: &[u32]) -> Reply {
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
            action_id,
            message,
            icon,
            HashMap::<String, String>::new(),
            cookie,
            users,
        )
            .to_variant();
        self.call("BeginAuthentication", params)
    }

    /// polkitd withdraws the request `cookie`.
    pub fn cancel(&self, cookie: &str) -> Reply {
        self.call("CancelAuthentication", (cookie,).to_variant())
    }
}

/// What `reply` was answered with, if it was.
pub fn answered(reply: &Reply) -> Option<Result<(), String>> {
    reply.lock().unwrap().clone()
}
