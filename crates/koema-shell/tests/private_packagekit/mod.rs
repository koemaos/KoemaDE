//! A fake PackageKit for tests, on a private bus: it lists the updates it is told to, and answers
//! the transactions the Atualizações page opens, noting how it was asked (the method, its
//! arguments and whether the call allowed the interactive authorization). `UpdatePackages` only
//! records its ids and returns: the test says how far it has got ([`Packagekit::progress`]) and
//! when it ends ([`Packagekit::finish`], [`Packagekit::fail`]), so that nothing here waits on a
//! clock. No test reaches the PackageKit of the machine it runs on: nothing is ever updated.
//!
//! The names and the types are those of PackageKit's own `org.freedesktop.PackageKit.xml` and
//! `org.freedesktop.PackageKit.Transaction.xml`.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use glib::{
    Variant,
    variant::{ObjectPath, ToVariant},
};

use crate::private_objects::{Behaviour, Interfaces, Properties, Service, Tree};

pub const NAME: &str = "org.freedesktop.PackageKit";
const ROOT: &str = "/org/freedesktop/PackageKit";
const TRANSACTION: &str = "org.freedesktop.PackageKit.Transaction";
/// How many transactions can be opened: their objects are there from the start, so that the one
/// `CreateTransaction` hands out answers the very next call.
const POOL: usize = 200;

const XML: &str = r#"<node>
<interface name="org.freedesktop.PackageKit">
  <property name="BackendName" type="s" access="read"/>
  <property name="Locked" type="b" access="read"/>
  <property name="NetworkState" type="u" access="read"/>
  <method name="CreateTransaction"><arg type="o" name="tid" direction="out"/></method>
  <signal name="UpdatesChanged"/>
</interface>
<interface name="org.freedesktop.PackageKit.Transaction">
  <property name="Percentage" type="u" access="read"/>
  <property name="Status" type="u" access="read"/>
  <method name="SetHints"><arg type="as" name="hints" direction="in"/></method>
  <method name="GetUpdates"><arg type="t" name="filter" direction="in"/></method>
  <method name="GetDetails"><arg type="as" name="package_ids" direction="in"/></method>
  <method name="RefreshCache"><arg type="b" name="force" direction="in"/></method>
  <method name="UpdatePackages">
    <arg type="t" name="transaction_flags" direction="in"/>
    <arg type="as" name="package_ids" direction="in"/>
  </method>
</interface>
</node>"#;

/// One update the fake lists.
#[derive(Clone)]
pub struct Package {
    /// `name;version;arch;repo`.
    pub id: String,
    pub summary: String,
    /// What `GetDetails` says of its download size: `None`, nothing.
    pub size: Option<u64>,
    /// PackageKit's `Info`: 5 normal, 9 blocked.
    pub info: u32,
}

impl Package {
    pub fn new(name: &str, version: &str, size: Option<u64>) -> Self {
        Self {
            id: format!("{name};{version};x86_64;extra"),
            summary: format!("The {name} package"),
            size,
            info: 5,
        }
    }
}

/// What the fake does when it is asked.
#[derive(Default)]
pub struct Script {
    pub updates: Vec<Package>,
    /// The D-Bus error `RefreshCache` and `UpdatePackages` answer with, if any.
    pub refused: Option<&'static str>,
    /// `RequireRestart`'s type, said before the update finishes: 4 is `system`.
    pub restart: Option<u32>,
    /// `GetUpdates` is answered but lists nothing until [`Packagekit::release_list`]: a slow
    /// PackageKit, as one that is just starting.
    pub hold_list: bool,
}

/// One call on a transaction, as it came.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    pub path: String,
    pub method: String,
    /// Whether the message allowed the interactive authorization.
    pub interactive: bool,
    /// `GetUpdates`' filter, `UpdatePackages`' transaction flags.
    pub flags: u64,
    /// `GetDetails`' and `UpdatePackages`' package ids.
    pub ids: Vec<String>,
    /// `RefreshCache`'s `force`.
    pub force: bool,
    /// `SetHints`' hints.
    pub hints: Vec<String>,
}

pub struct Packagekit {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
    asked: Arc<Mutex<Vec<Asked>>>,
    /// The transaction an `UpdatePackages` is running on.
    running: Arc<Mutex<Option<String>>>,
    /// The transaction a held `GetUpdates` is on.
    listing: Arc<Mutex<Option<String>>>,
}

impl Packagekit {
    /// PackageKit on the bus at `address`, listing `updates`.
    pub fn start(address: &str, updates: Vec<Package>) -> Self {
        let script = Arc::new(Mutex::new(Script {
            updates,
            ..Script::default()
        }));
        let next = Arc::new(AtomicUsize::new(0));
        let running: Arc<Mutex<Option<String>>> = Arc::default();
        let listing: Arc<Mutex<Option<String>>> = Arc::default();
        let (said, runs, lists) = (script.clone(), running.clone(), listing.clone());
        let behaviour = Behaviour {
            call: Box::new(move |service, call| {
                if call.path == ROOT && call.method == "CreateTransaction" {
                    let path = format!("/tx/{}", next.fetch_add(1, Ordering::SeqCst));
                    assert!(
                        next.load(Ordering::SeqCst) <= POOL,
                        "more transactions than the pool"
                    );
                    let path = ObjectPath::try_from(path).unwrap();
                    return call
                        .invocation
                        .return_value(Some(&Variant::tuple_from_iter([path.to_variant()])));
                }
                let script = said.lock().unwrap();
                let (path, finished) = (
                    call.path.clone(),
                    Variant::tuple_from_iter([1u32.to_variant(), 1u32.to_variant()]),
                );
                let signal = |name: &str, body: Variant| service.signal(&path, TRANSACTION, name, Some(body));
                match call.method.as_str() {
                    "SetHints" => call.invocation.return_value(None),
                    "GetUpdates" => {
                        call.invocation.return_value(None);
                        if script.hold_list {
                            *lists.lock().unwrap() = Some(path.clone());
                        } else {
                            list(service, &path, &script.updates);
                        }
                    }
                    "GetDetails" => {
                        call.invocation.return_value(None);
                        let ids = call.args.child_value(0).get::<Vec<String>>().unwrap_or_default();
                        for package in script.updates.iter().filter(|package| ids.contains(&package.id)) {
                            // PackageKit's keys: `package-id`, and the size in `size` and `download-size`
                            let mut details = HashMap::from([("package-id", package.id.to_variant())]);
                            if let Some(size) = package.size {
                                details.insert("download-size", size.to_variant());
                                details.insert("size", (size * 3).to_variant());
                            }
                            let details: HashMap<String, Variant> = details
                                .into_iter()
                                .map(|(key, value)| (key.to_owned(), value))
                                .collect();
                            signal("Details", Variant::tuple_from_iter([details.to_variant()]));
                        }
                        signal("Finished", finished);
                    }
                    "RefreshCache" | "UpdatePackages" => {
                        if let Some(error) = script.refused {
                            return call.invocation.return_dbus_error(error, "refused by the fake");
                        }
                        call.invocation.return_value(None);
                        if call.method == "UpdatePackages" {
                            *runs.lock().unwrap() = Some(path.clone());
                        } else {
                            signal("Finished", finished);
                        }
                    }
                    _ => call
                        .invocation
                        .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", &call.method),
                }
            }),
            set: Box::new(|_, _, _, _, _| false),
        };
        let mut tree = Tree::new();
        tree.insert(
            ROOT.to_owned(),
            Interfaces::from([(
                NAME.to_owned(),
                Properties::from([
                    ("BackendName".to_owned(), "alpm".to_variant()),
                    ("Locked".to_owned(), false.to_variant()),
                    ("NetworkState".to_owned(), 3u32.to_variant()),
                ]),
            )]),
        );
        for index in 0..POOL {
            tree.insert(
                format!("/tx/{index}"),
                Interfaces::from([(
                    TRANSACTION.to_owned(),
                    Properties::from([
                        ("Percentage".to_owned(), 101u32.to_variant()),
                        ("Status".to_owned(), 1u32.to_variant()),
                    ]),
                )]),
            );
        }
        let service = Service::start(address, NAME, "/fake", XML, tree, behaviour);
        // each call on a transaction as the message came: only the connection sees the flags
        let asked: Arc<Mutex<Vec<Asked>>> = Arc::default();
        let record = asked.clone();
        service.run(move |service| {
            service.connection().add_filter(move |_, message, incoming| {
                if incoming
                    && message.message_type() == gio::DBusMessageType::MethodCall
                    && message.interface().as_deref() == Some(TRANSACTION)
                {
                    let body = message.body();
                    let argument = |index: usize| body.as_ref().map(|body| body.child_value(index));
                    let method = message.member().unwrap_or_default().to_string();
                    let mut asked = Asked {
                        path: message.path().unwrap_or_default().to_string(),
                        interactive: message
                            .flags()
                            .contains(gio::DBusMessageFlags::ALLOW_INTERACTIVE_AUTHORIZATION),
                        ..Asked::default()
                    };
                    match method.as_str() {
                        "SetHints" => asked.hints = argument(0).and_then(|v| v.get()).unwrap_or_default(),
                        "GetUpdates" => asked.flags = argument(0).and_then(|v| v.get()).unwrap_or_default(),
                        "GetDetails" => asked.ids = argument(0).and_then(|v| v.get()).unwrap_or_default(),
                        "RefreshCache" => asked.force = argument(0).and_then(|v| v.get()).unwrap_or_default(),
                        "UpdatePackages" => {
                            asked.flags = argument(0).and_then(|v| v.get()).unwrap_or_default();
                            asked.ids = argument(1).and_then(|v| v.get()).unwrap_or_default();
                        }
                        _ => {}
                    }
                    asked.method = method;
                    record.lock().unwrap().push(asked);
                }
                Some(message.clone())
            });
        });
        Self {
            service,
            script,
            asked,
            running,
            listing,
        }
    }

    /// Whether a `GetUpdates` is held, waiting for [`Self::release_list`].
    pub fn listing(&self) -> bool {
        self.listing.lock().unwrap().is_some()
    }

    /// The held `GetUpdates` lists its updates and finishes; later ones are not held.
    pub fn release_list(&self) {
        let path = self.listing.lock().unwrap().take().expect("a held GetUpdates");
        let mut script = self.script.lock().unwrap();
        script.hold_list = false;
        list(&self.service, &path, &script.updates);
    }

    /// Every call on a transaction so far, in order.
    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    /// The calls of `method` so far.
    pub fn asked_of(&self, method: &str) -> Vec<Asked> {
        self.asked()
            .into_iter()
            .filter(|asked| asked.method == method)
            .collect()
    }

    /// Whether an `UpdatePackages` was answered and has not ended: what to wait for before
    /// saying how far it has got.
    pub fn updating(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    /// The transaction the `UpdatePackages` in flight runs on.
    fn transaction(&self) -> String {
        self.running
            .lock()
            .unwrap()
            .clone()
            .expect("an UpdatePackages in flight")
    }

    /// The update is at `status` (`PkStatusEnum`: 8 download, 9 install) and `percentage` (101:
    /// unknown), on the package `id`.
    pub fn progress(&self, status: u32, percentage: u32, id: &str) {
        let path = self.transaction();
        self.service
            .set(&path, TRANSACTION, "Status", status.to_variant());
        self.service
            .set(&path, TRANSACTION, "Percentage", percentage.to_variant());
        let body = Variant::tuple_from_iter([id.to_variant(), status.to_variant(), percentage.to_variant()]);
        self.service
            .signal(&path, TRANSACTION, "ItemProgress", Some(body));
    }

    /// The update succeeds: the system has nothing left to update.
    pub fn finish(&self) {
        let path = self
            .running
            .lock()
            .unwrap()
            .take()
            .expect("an UpdatePackages in flight");
        let restart = self.script.lock().unwrap().restart;
        if let Some(kind) = restart {
            let body = Variant::tuple_from_iter([kind.to_variant(), "linux;6.1;x86_64;core".to_variant()]);
            self.service
                .signal(&path, TRANSACTION, "RequireRestart", Some(body));
        }
        self.script.lock().unwrap().updates.clear();
        let body = Variant::tuple_from_iter([1u32.to_variant(), 7u32.to_variant()]);
        self.service.signal(&path, TRANSACTION, "Finished", Some(body));
        self.service.signal(ROOT, NAME, "UpdatesChanged", None);
    }

    /// The update fails with `code` (`PkErrorEnum`) and `details`.
    pub fn fail(&self, code: u32, details: &str) {
        let path = self
            .running
            .lock()
            .unwrap()
            .take()
            .expect("an UpdatePackages in flight");
        let body = Variant::tuple_from_iter([code.to_variant(), details.to_variant()]);
        self.service.signal(&path, TRANSACTION, "ErrorCode", Some(body));
        let body = Variant::tuple_from_iter([2u32.to_variant(), 1u32.to_variant()]);
        self.service.signal(&path, TRANSACTION, "Finished", Some(body));
    }

    /// Another program changes the updates, and PackageKit says so.
    pub fn change_updates(&self, updates: Vec<Package>) {
        self.script.lock().unwrap().updates = updates;
        self.service.signal(ROOT, NAME, "UpdatesChanged", None);
    }
}

/// `GetUpdates` on `path`: each of `updates`, then `Finished`.
fn list(service: &Service, path: &str, updates: &[Package]) {
    for package in updates {
        let body = Variant::tuple_from_iter([
            package.info.to_variant(),
            package.id.to_variant(),
            package.summary.to_variant(),
        ]);
        service.signal(path, TRANSACTION, "Package", Some(body));
    }
    let finished = Variant::tuple_from_iter([1u32.to_variant(), 1u32.to_variant()]);
    service.signal(path, TRANSACTION, "Finished", Some(finished));
}
