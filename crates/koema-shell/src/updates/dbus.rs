//! The real source of the updates: PackageKit on the system bus, with its `alpm` backend (Arch).
//! A transaction at a time: `CreateTransaction`, its `SetHints`, then one method (`GetUpdates`,
//! `GetDetails` for the sizes, `RefreshCache`, `UpdatePackages`), whose answer is the
//! transaction's own signals (`Package`, `Details`, `ErrorCode`, `RequireRestart`, `Finished`)
//! and properties (`Percentage`, `Status`). The signals are followed by two subscriptions made
//! once, for any transaction, and told apart by the transaction's path (known before the first
//! call is made on it), so none can be missed.
//!
//! PackageKit is started by the bus when it is first called (and quits when idle), so the calls
//! here do not forbid activation: "absent" is the bus answering that nothing provides the name,
//! or that it is not activatable once it went. The bus is the caller's: the shell passes the
//! system bus, tests a private one, so that no test can update the machine it runs on. All the
//! calls allow the interactive authorization: when the policy asks an administrator's password
//! (anyone not in `wheel`), the session's polkit agent (the Koema's own prompt) asks it.
//!
//! The backend upgrades the whole system whatever ids `UpdatePackages` is given (proved on an Arch
//! VM), so the update always sends all of them. A signal that the list changed
//! (`UpdatesChanged`) while a transaction runs is read after it.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use glib::{Variant, variant::ToVariant};

use super::{
    Activity, Outcome, Running, Update, call_failure_text, error_text, exit, exit_text, package_name,
    restarts_computer, unread_text,
};

const PACKAGEKIT: &str = "org.freedesktop.PackageKit";
const ROOT: &str = "/org/freedesktop/PackageKit";
const TRANSACTION: &str = "org.freedesktop.PackageKit.Transaction";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BUS: &str = "org.freedesktop.DBus";
/// `TransactionFlag`'s `ONLY_TRUSTED` (enum value 1) as the bit `UpdatePackages` takes.
const ONLY_TRUSTED: u64 = 1 << 1;
/// `Info`'s `BLOCKED`: an update that `IgnorePkg` keeps from being installed, which the system
/// upgrade will not do either.
const BLOCKED: u32 = 9;
/// `Percentage` when the backend does not know.
const UNKNOWN: u32 = 101;
/// How long a call is waited for: an administrator may be typing a password.
const CALL_TIMEOUT_MS: i32 = 120_000;

/// A D-Bus error: its name (empty when it is not the service's) and its message.
type Failure = (String, String);

/// What a transaction is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    List,
    Details,
    Refresh,
    Update,
}

/// What a transaction said before it finished.
#[derive(Default)]
struct Said {
    /// The ids of the packages (`Package`), for a list.
    packages: Vec<String>,
    /// Bytes to download, by id (`Details`).
    sizes: HashMap<String, u64>,
    /// `ErrorCode`: the code and the service's own details.
    error: Option<(u32, String)>,
    /// `RequireRestart` asked for the whole computer.
    restart: bool,
    /// `Finished`'s `exit`.
    exit: u32,
}

type Done = Box<dyn FnOnce(&Source, Result<Said, Failure>)>;

/// The transaction in flight.
struct Current {
    /// Which of them it is: a late answer of an earlier one is not this one's.
    serial: u64,
    role: Role,
    /// `None` until `CreateTransaction` answers.
    path: Option<String>,
    status: u32,
    said: Said,
    done: Option<Done>,
}

/// PackageKit on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    /// `None` without a system bus.
    connection: Option<gio::DBusConnection>,
    /// `None` when the service is not there, or was not read yet.
    updates: RefCell<Option<Vec<Update>>>,
    /// Whether the list was read once: before that, "absent" is only not known yet.
    ready: Cell<bool>,
    /// A transaction, or the chain of them an action is, is going on.
    busy: Cell<bool>,
    /// The calls are those of a program nobody is looking at: no password is asked for them.
    background: Cell<bool>,
    /// The list is to be read again as soon as the chain ends.
    again: Cell<bool>,
    running: RefCell<Option<Running>>,
    outcome: RefCell<Option<Outcome>>,
    current: RefCell<Option<Current>>,
    serial: Cell<u64>,
    changed: Box<dyn Fn(&Source)>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Source {
    /// Starts following PackageKit on the bus `connection` is on, calling `changed` each time
    /// what it says changes. Nothing is asked until [`refresh`](Self::refresh): the service is
    /// started by the first call, and the page asks when it is shown. Without a bus there is
    /// nothing to follow.
    pub fn start(connection: Option<&gio::DBusConnection>, changed: impl Fn(&Source) + 'static) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            updates: RefCell::default(),
            ready: Cell::new(connection.is_none()),
            busy: Cell::default(),
            background: Cell::default(),
            again: Cell::default(),
            running: RefCell::default(),
            outcome: RefCell::default(),
            current: RefCell::default(),
            serial: Cell::default(),
            changed: Box::new(changed),
            subscriptions: RefCell::default(),
        }));
        let Some(connection) = connection else {
            return source;
        };
        let subscribe = |sender: &str,
                         interface: &str,
                         member: Option<&str>,
                         path: Option<&str>,
                         arg0: Option<&str>,
                         handler: fn(&Source, &str, &str, &Variant)| {
            let weak = Rc::downgrade(&source.0);
            connection.subscribe_to_signal(
                Some(sender),
                Some(interface),
                member,
                path,
                arg0,
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    if let Some(inner) = weak.upgrade() {
                        handler(
                            &Source(inner),
                            signal.object_path,
                            signal.signal_name,
                            signal.parameters,
                        );
                    }
                },
            )
        };
        let subscriptions = vec![
            subscribe(
                PACKAGEKIT,
                TRANSACTION,
                None,
                None,
                None,
                Source::transaction_said,
            ),
            subscribe(
                PACKAGEKIT,
                PROPERTIES,
                Some("PropertiesChanged"),
                None,
                Some(TRANSACTION),
                Source::transaction_changed,
            ),
            subscribe(
                PACKAGEKIT,
                PACKAGEKIT,
                Some("UpdatesChanged"),
                Some(ROOT),
                None,
                |source, _, _, _| {
                    source.refresh();
                },
            ),
            subscribe(
                BUS,
                BUS,
                Some("NameOwnerChanged"),
                Some("/org/freedesktop/DBus"),
                Some(PACKAGEKIT),
                Source::name_changed,
            ),
        ];
        *source.0.subscriptions.borrow_mut() = subscriptions;
        source
    }

    /// The updates, or `None` when the service is not there (or has not been read).
    pub fn updates(&self) -> Option<Vec<Update>> {
        self.0.updates.borrow().clone()
    }

    /// Whether the list was asked once: before that, "absent" is only not known yet.
    pub fn ready(&self) -> bool {
        self.0.ready.get()
    }

    /// What a search or an update is doing, while one is.
    pub fn running(&self) -> Option<Running> {
        self.0.running.borrow().clone()
    }

    /// How the last search or update ended, until the next one starts.
    pub fn outcome(&self) -> Option<Outcome> {
        self.0.outcome.borrow().clone()
    }

    /// What went wrong, in a sentence: the [`outcome`](Self::outcome), if it is a failure.
    pub fn error(&self) -> Option<String> {
        match self.outcome() {
            Some(Outcome::Failed(text)) => Some(text),
            _ => None,
        }
    }

    /// Reads the list again (`GetUpdates`, then `GetDetails` for the sizes); when something is
    /// going on, as soon as it ends.
    pub fn refresh(&self) {
        if self.0.connection.is_none() {
            return;
        }
        if self.0.busy.replace(true) {
            self.0.again.set(true);
            return;
        }
        self.read_list();
    }

    /// The calls of this source are made in the background: the service is told so, and it asks
    /// no administrator's password for them (the check of the aviso de atualizações).
    pub fn set_background(&self, on: bool) {
        self.0.background.set(on);
    }

    /// "Procurar agora": `RefreshCache` with `force`, then the list.
    pub fn check_now(&self) {
        self.check(true);
    }

    /// `RefreshCache` (`force` or not), then the list.
    pub fn check(&self, force: bool) {
        if self.0.connection.is_none() || self.0.busy.replace(true) {
            return;
        }
        self.begin(Activity::Searching);
        self.transact(
            Role::Refresh,
            "RefreshCache",
            (force,).to_variant(),
            |source, result| {
                if let Err((name, _)) = &result
                    && absent(name)
                {
                    return source.absent();
                }
                match source.said_or_text(result) {
                    Ok(_) => source.read_list(),
                    Err(text) if text == error_text(0) => source.failed(unread_text()),
                    Err(text) => source.failed(text),
                }
            },
        );
    }

    /// "Atualizar tudo": `UpdatePackages` with `ONLY_TRUSTED` and every id of the list.
    pub fn update_all(&self) {
        let ids: Vec<String> = (self.updates().unwrap_or_default().into_iter())
            .map(|update| update.id)
            .collect();
        if ids.is_empty() || self.0.connection.is_none() || self.0.busy.replace(true) {
            return;
        }
        self.begin(Activity::Preparing);
        self.transact(
            Role::Update,
            "UpdatePackages",
            (ONLY_TRUSTED, ids).to_variant(),
            |source, result| match source.said_or_text(result) {
                Ok(said) => {
                    *source.0.outcome.borrow_mut() = Some(Outcome::Updated {
                        restart: said.restart,
                    });
                    source.read_list();
                }
                Err(text) => source.failed(text),
            },
        );
    }

    /// An action starts: its result is forgotten and the page shows it running.
    fn begin(&self, activity: Activity) {
        *self.0.outcome.borrow_mut() = None;
        *self.0.running.borrow_mut() = Some(Running {
            activity,
            percentage: None,
            package: None,
        });
        (self.0.changed)(self);
    }

    /// The chain ends: nothing is going on, and the list is read again if it was asked meanwhile.
    fn idle(&self) {
        *self.0.running.borrow_mut() = None;
        self.0.busy.set(false);
        (self.0.changed)(self);
        if self.0.again.take() {
            self.refresh();
        }
    }

    /// An action that failed says so, and the list stays as it was.
    fn failed(&self, text: String) {
        *self.0.outcome.borrow_mut() = Some(Outcome::Failed(text));
        self.idle();
    }

    /// What a finished transaction said, or the words for why it failed; the service's own
    /// details go to the log.
    fn said_or_text(&self, result: Result<Said, Failure>) -> Result<Said, String> {
        let log = |details: &str| eprintln!("{} {details}", gettextrs::gettext("Koema Shell: atualizações:"));
        match result {
            Err((name, message)) => {
                log(&format!("{name} {message}"));
                Err(call_failure_text(&name))
            }
            Ok(said) => match &said.error {
                Some((code, details)) => {
                    log(&format!("{code} {details}"));
                    Err(error_text(*code))
                }
                None if said.exit != exit::SUCCESS => Err(exit_text(said.exit)),
                None => Ok(said),
            },
        }
    }

    /// Reads the list; the chain is already `busy`.
    fn read_list(&self) {
        if let Some(running) = self.0.running.borrow_mut().as_mut() {
            *running = Running {
                activity: Activity::Searching,
                percentage: None,
                package: None,
            };
        }
        self.transact(
            Role::List,
            "GetUpdates",
            (0u64,).to_variant(),
            |source, result| {
                if let Err((name, _)) = &result
                    && absent(name)
                {
                    return source.absent();
                }
                match source.said_or_text(result) {
                    Err(text) => source.read_failed(text),
                    Ok(said) if said.packages.is_empty() => source.listed(Vec::new()),
                    Ok(said) => {
                        let ids = said.packages;
                        let args = (ids.clone(),).to_variant();
                        source.transact(Role::Details, "GetDetails", args, move |source, result| {
                            // no sizes is no reason to hide the list
                            let sizes = source
                                .said_or_text(result)
                                .map(|said| said.sizes)
                                .unwrap_or_default();
                            source.listed(
                                (ids.iter())
                                    .filter_map(|id| Update::from_id(id, sizes.get(id).copied()))
                                    .collect(),
                            );
                        });
                    }
                }
            },
        );
    }

    fn listed(&self, updates: Vec<Update>) {
        *self.0.updates.borrow_mut() = Some(updates);
        self.0.ready.set(true);
        self.idle();
    }

    /// The list could not be read, and the service said why.
    fn read_failed(&self, text: String) {
        self.0.ready.set(true);
        *self.0.outcome.borrow_mut() = Some(Outcome::Failed(text));
        self.idle();
    }

    /// The bus answered that nothing provides the service (or it went in the middle): the page
    /// shows it absent, and asks again when it comes back.
    fn absent(&self) {
        *self.0.updates.borrow_mut() = None;
        *self.0.outcome.borrow_mut() = None;
        self.0.ready.set(true);
        self.idle();
    }

    /// Starts one transaction: `done` is called when it finishes (`Finished`), or when it cannot.
    fn transact(
        &self,
        role: Role,
        method: &'static str,
        args: Variant,
        done: impl FnOnce(&Source, Result<Said, Failure>) + 'static,
    ) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let serial = self.0.serial.get() + 1;
        self.0.serial.set(serial);
        *self.0.current.borrow_mut() = Some(Current {
            serial,
            role,
            path: None,
            status: 0,
            said: Said::default(),
            done: Some(Box::new(done)),
        });
        let this = self.clone();
        glib::spawn_future_local(async move {
            let background = this.0.background.get();
            let call = |path: &str, interface: &str, method: &str, args: Option<&Variant>| {
                connection.call_future(
                    Some(PACKAGEKIT),
                    path,
                    interface,
                    method,
                    args,
                    None,
                    if background {
                        gio::DBusCallFlags::NONE
                    } else {
                        gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION
                    },
                    CALL_TIMEOUT_MS,
                )
            };
            let created = call(ROOT, PACKAGEKIT, "CreateTransaction", None).await;
            let path = match created {
                Ok(reply) => reply
                    .get::<(glib::variant::ObjectPath,)>()
                    .map(|(path,)| path.to_string()),
                Err(error) => return this.end(serial, Err(failure(error))),
            };
            let Some(path) = path else {
                return this.end(serial, Err(Failure::default()));
            };
            // from here on, what the transaction says is this one's
            if let Some(current) = this
                .0
                .current
                .borrow_mut()
                .as_mut()
                .filter(|c| c.serial == serial)
            {
                current.path = Some(path.clone());
            }
            let hints = (vec![
                format!("locale={}", locale()),
                format!("interactive={}", !background),
                format!("background={background}"),
            ],)
                .to_variant();
            if let Err(error) = call(&path, TRANSACTION, "SetHints", Some(&hints)).await {
                return this.end(serial, Err(failure(error)));
            }
            if let Err(error) = call(&path, TRANSACTION, method, Some(&args)).await {
                this.end(serial, Err(failure(error)));
            }
        });
    }

    /// The transaction `serial` is over, with `Finished` (`Ok`, the exit) or without it.
    fn end(&self, serial: u64, result: Result<u32, Failure>) {
        let current = {
            let mut current = self.0.current.borrow_mut();
            if current.as_ref().is_none_or(|current| current.serial != serial) {
                return;
            }
            current.take()
        };
        let Some(mut current) = current else { return };
        let Some(done) = current.done.take() else {
            return;
        };
        done(self, result.map(|exit| Said { exit, ..current.said }));
    }

    /// A signal of a transaction: kept if it is the one in flight.
    fn transaction_said(&self, path: &str, member: &str, parameters: &Variant) {
        let mut current = self.0.current.borrow_mut();
        let Some(current_one) = current.as_mut().filter(|c| c.path.as_deref() == Some(path)) else {
            return;
        };
        let serial = current_one.serial;
        let mut shown = false;
        match member {
            "Package" => {
                let Some((info, id, _summary)) = parameters.get::<(u32, String, String)>() else {
                    return;
                };
                if current_one.role == Role::List {
                    if info != BLOCKED && Update::from_id(&id, None).is_some() {
                        current_one.said.packages.push(id);
                    }
                } else if current_one.role == Role::Update {
                    shown = self.on_package(&id);
                }
            }
            "ItemProgress" if current_one.role == Role::Update => {
                if let Some((id, _, _)) = parameters.get::<(String, u32, u32)>() {
                    shown = self.on_package(&id);
                }
            }
            "Details" => {
                let Some((values,)) = parameters.get::<(HashMap<String, Variant>,)>() else {
                    return;
                };
                let text = |key: &str| values.get(key).and_then(Variant::get::<String>);
                let number = |key: &str| values.get(key).and_then(Variant::get::<u64>);
                // PackageKit's own key is `package-id`; the interface's documentation says `package_id`
                if let Some(id) = text("package-id").or_else(|| text("package_id"))
                    && let Some(size) = number("download-size").or_else(|| number("size"))
                {
                    current_one.said.sizes.insert(id, size);
                }
            }
            "ErrorCode" => {
                if let Some((code, details)) = parameters.get::<(u32, String)>() {
                    current_one.said.error = Some((code, details));
                }
            }
            "RequireRestart" => {
                if let Some((kind, _)) = parameters.get::<(u32, String)>() {
                    current_one.said.restart |= restarts_computer(kind);
                }
            }
            "Finished" => {
                let exit = parameters.get::<(u32, u32)>().map_or(0, |(exit, _)| exit);
                drop(current);
                self.end(serial, Ok(exit));
                return;
            }
            _ => {}
        }
        drop(current);
        if shown {
            (self.0.changed)(self);
        }
    }

    /// The package the transaction is on, as `Package` or `ItemProgress` says it.
    fn on_package(&self, id: &str) -> bool {
        let Some(name) = package_name(id) else {
            return false;
        };
        match self.0.running.borrow_mut().as_mut() {
            Some(running) if running.package.as_deref() != Some(name.as_str()) => {
                running.package = Some(name);
                true
            }
            _ => false,
        }
    }

    /// A property of a transaction changed: its percentage and what it is doing.
    fn transaction_changed(&self, path: &str, _member: &str, parameters: &Variant) {
        let Some((interface, values, _)) =
            parameters.get::<(String, HashMap<String, Variant>, Vec<String>)>()
        else {
            return;
        };
        let shown = {
            let mut current = self.0.current.borrow_mut();
            let mut running = self.0.running.borrow_mut();
            let (true, Some(current), Some(running)) = (
                interface == TRANSACTION,
                current.as_mut().filter(|c| c.path.as_deref() == Some(path)),
                running.as_mut(),
            ) else {
                return;
            };
            let before = running.clone();
            if let Some(status) = values.get("Status").and_then(Variant::get::<u32>) {
                current.status = status;
                running.activity = Activity::from_status(current.role == Role::Update, status);
            }
            if let Some(percentage) = values.get("Percentage").and_then(Variant::get::<u32>) {
                running.percentage = (percentage < UNKNOWN).then_some(percentage.min(100));
            }
            *running != before
        };
        if shown {
            (self.0.changed)(self);
        }
    }

    /// The service came or went.
    fn name_changed(&self, _path: &str, _member: &str, parameters: &Variant) {
        let Some((_, _, owner)) = parameters.get::<(String, String, String)>() else {
            return;
        };
        if !owner.is_empty() {
            // back, or started by the bus for this very source: only an absent page needs to ask
            if self.0.updates.borrow().is_none() && !self.0.busy.get() {
                self.refresh();
            }
            return;
        }
        // gone: a transaction in flight is lost, and the list is asked again, which starts the
        // service if the bus can, and says it is absent if it cannot
        let serial = (self.0.current.borrow().as_ref()).map(|current| current.serial);
        if let Some(serial) = serial {
            self.0.again.set(true);
            self.end(
                serial,
                Err(("org.freedesktop.DBus.Error.NoReply".to_owned(), String::new())),
            );
        } else if self.0.connection.is_some() && self.0.ready.get() {
            // idle: PackageKit quits when it has nothing to do and the bus starts it again at the next call
            self.forget_unless_activatable();
        }
    }

    /// The service went while nothing was going on: it is absent unless the bus can start it.
    fn forget_unless_activatable(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let this = self.clone();
        glib::spawn_future_local(async move {
            let activatable = connection
                .call_future(
                    Some(BUS),
                    "/org/freedesktop/DBus",
                    BUS,
                    "ListActivatableNames",
                    None,
                    None,
                    gio::DBusCallFlags::NONE,
                    crate::system_objects::TIMEOUT_MS,
                )
                .await
                .ok()
                .and_then(|reply| reply.get::<(Vec<String>,)>())
                .is_some_and(|(names,)| names.iter().any(|name| name == PACKAGEKIT));
            if !activatable && !this.0.busy.get() && this.0.updates.borrow_mut().take().is_some() {
                (this.0.changed)(&this);
            }
        });
    }
}

/// Whether the error `name` of a call is the bus saying nothing provides PackageKit, or that it
/// went before it answered.
fn absent(name: &str) -> bool {
    ["ServiceUnknown", "NameHasNoOwner", "NoReply"]
        .into_iter()
        .any(|absent| name.ends_with(absent))
}

/// The error of a call, with the service's own name for it.
fn failure(mut error: glib::Error) -> Failure {
    let name = gio::DBusError::remote_error(&error)
        .unwrap_or_default()
        .to_string();
    gio::DBusError::strip_remote_error(&mut error);
    (name, error.message().to_owned())
}

/// The locale the service words its messages in: the session's own.
fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .filter(|value| value != "C" && value != "POSIX")
        .unwrap_or_else(|| "pt_BR.UTF-8".to_owned())
}
