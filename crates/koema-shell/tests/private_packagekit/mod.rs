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
  <method name="SuggestDaemonQuit"/>
  <signal name="UpdatesChanged"/>
  <signal name="InstalledChanged"/>
  <signal name="TransactionListChanged"><arg type="as" name="transaction_ids"/></signal>
</interface>
<interface name="org.freedesktop.PackageKit.Transaction">
  <property name="Percentage" type="u" access="read"/>
  <property name="Status" type="u" access="read"/>
  <property name="AllowCancel" type="b" access="read"/>
  <method name="Cancel"/>
  <method name="InstallPackages">
    <arg type="t" name="transaction_flags" direction="in"/>
    <arg type="as" name="package_ids" direction="in"/>
  </method>
  <method name="InstallFiles">
    <arg type="t" name="transaction_flags" direction="in"/>
    <arg type="as" name="full_paths" direction="in"/>
  </method>
  <method name="RemovePackages">
    <arg type="t" name="transaction_flags" direction="in"/>
    <arg type="as" name="package_ids" direction="in"/>
    <arg type="b" name="allow_deps" direction="in"/>
    <arg type="b" name="autoremove" direction="in"/>
  </method>
  <method name="DependsOn">
    <arg type="t" name="filter" direction="in"/>
    <arg type="as" name="package_ids" direction="in"/>
    <arg type="b" name="recursive" direction="in"/>
  </method>
  <method name="RequiredBy">
    <arg type="t" name="filter" direction="in"/>
    <arg type="as" name="package_ids" direction="in"/>
    <arg type="b" name="recursive" direction="in"/>
  </method>
  <method name="SearchFiles">
    <arg type="t" name="filter" direction="in"/>
    <arg type="as" name="values" direction="in"/>
  </method>
  <method name="SetHints"><arg type="as" name="hints" direction="in"/></method>
  <method name="GetUpdates"><arg type="t" name="filter" direction="in"/></method>
  <method name="GetDetails"><arg type="as" name="package_ids" direction="in"/></method>
  <method name="GetPackages"><arg type="t" name="filter" direction="in"/></method>
  <method name="SearchNames">
    <arg type="t" name="filter" direction="in"/>
    <arg type="as" name="values" direction="in"/>
  </method>
  <method name="WhatProvides">
    <arg type="t" name="filter" direction="in"/>
    <arg type="as" name="values" direction="in"/>
  </method>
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
    /// PackageKit's `Info`: 5 normal, 9 blocked, 1 installed, 2 available.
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

    /// A package of the system's: installed (its id's data starts with `installed`), or available.
    pub fn listed(name: &str, version: &str, size: u64, installed: bool) -> Self {
        Self::listed_in(name, version, size, installed, "extra")
    }

    /// [`Package::listed`] in the repository `repo`.
    pub fn listed_in(name: &str, version: &str, size: u64, installed: bool, repo: &str) -> Self {
        let data = if installed { format!("installed:{repo}") } else { repo.to_owned() };
        Self {
            id: format!("{name};{version};x86_64;{data}"),
            summary: format!("The {name} package"),
            size: Some(size),
            info: if installed { 1 } else { 2 },
        }
    }
}

/// What the fake does when it is asked.
#[derive(Default)]
pub struct Script {
    pub updates: Vec<Package>,
    /// What `GetPackages` and `SearchNames` list: installed or not, as each says.
    pub packages: Vec<Package>,
    /// The D-Bus error `RefreshCache` and `UpdatePackages` answer with, if any.
    pub refused: Option<&'static str>,
    /// `RequireRestart`'s type, said before the update finishes: 4 is `system`.
    pub restart: Option<u32>,
    /// `GetUpdates` is answered but lists nothing until [`Packagekit::release_list`]: a slow
    /// PackageKit, as one that is just starting.
    pub hold_list: bool,
    /// `GetPackages` and `SearchNames` are answered and never finish: a PackageKit that dies there.
    pub hold_packages: bool,
    /// What a simulation lists besides its targets (and, for an install, the updates the sysupgrade
    /// brings), by the first id asked: `(info, id)`, as `Package` says them.
    pub plans: HashMap<String, Vec<(u32, String)>>,
    /// The download of a real install answers 404 until `RefreshCache` is called.
    pub stale: bool,
    /// Another program (a `pacman -Sy`) changed the databases under the service: a simulation fails
    /// with `PACKAGE_NOT_FOUND` until the service has quit (`SuggestDaemonQuit`) and been started
    /// again this many times.
    pub unseen: u32,
    /// What `RefreshCache` changes in the script, once (the database it renews says something else).
    pub on_refresh: Option<Box<dyn FnOnce(&mut Script) + Send>>,
    /// `Cancel` is answered with an error: the transaction is past the point of no return.
    pub cannot_cancel: bool,
    /// `DependsOn`'s answer, by package name: the names it depends on, directly.
    pub depends: HashMap<String, Vec<String>>,
    /// `RequiredBy`'s answer, by package name: the installed names that need it, directly.
    pub required_by: HashMap<String, Vec<String>>,
    /// `SearchFiles`' answer: the name of the package that owns the file.
    pub files: HashMap<String, String>,
}

/// What a running install or removal does to the fake's packages when [`Packagekit::finish`] ends it.
#[derive(Default)]
pub enum Work {
    /// An update: the updates are gone.
    #[default]
    Update,
    /// These ids (the targets and what the plan brought) become installed.
    Install(Vec<String>),
    /// These ids are no longer installed.
    Remove(Vec<String>),
}

/// The simulation of `method` on `ids`, as the alpm backend gives it: the targets, and for an install
/// the whole system upgrade too; or why it cannot be done. `(info, id)`.
fn plan(script: &Script, method: &str, ids: &[String], key: &[String], allow_deps: bool, autoremove: bool) -> Result<Vec<(u32, String)>, (u32, String)> {
    let name = |id: &str| id.split(';').next().unwrap_or_default().to_owned();
    let mut listed: Vec<(u32, String)> = Vec::new();
    if method == "InstallPackages" || method == "InstallFiles" {
        listed.extend(ids.iter().map(|id| (12, id.clone())));
        listed.extend(script.updates.iter().map(|update| (11, update.id.clone())));
        // what a simulation lists besides the targets is told by the first id (for files, the first path)
        listed.extend(script.plans.get(&key[0]).cloned().unwrap_or_default());
    } else {
        let needing: Vec<&String> = ids.iter().filter_map(|id| script.required_by.get(&name(id))).flatten().collect();
        if !allow_deps && !needing.is_empty() {
            return Err((13, format!("could not satisfy dependencies: {needing:?} need it")));
        }
        listed.extend(ids.iter().map(|id| (13, id.clone())));
        if autoremove {
            listed.extend(script.plans.get(&ids[0]).cloned().unwrap_or_default());
        }
    }
    Ok(listed)
}

/// The id of a package file `.../name-pkgver-pkgrel-arch.pkg.tar.xz`: `name;pkgver-pkgrel;arch;local`.
fn local_id(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or_default();
    let stem = file.split(".pkg.tar").next().unwrap_or_default();
    let mut parts = stem.rsplitn(4, '-');
    let (arch, rel, ver, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    format!("{name};{ver}-{rel};{arch};local")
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
    /// `SearchNames`' values.
    pub values: Vec<String>,
    /// `GetDetails`' and `UpdatePackages`' package ids.
    pub ids: Vec<String>,
    /// `RefreshCache`'s `force`.
    pub force: bool,
    /// `RemovePackages`' `allow_deps` and `autoremove`; `DependsOn`'s and `RequiredBy`'s `recursive`
    /// is in `allow_deps` too.
    pub allow_deps: bool,
    pub autoremove: bool,
    /// `SetHints`' hints.
    pub hints: Vec<String>,
}

pub struct Packagekit {
    pub service: Service,
    pub script: Arc<Mutex<Script>>,
    asked: Arc<Mutex<Vec<Asked>>>,
    /// The transaction an `UpdatePackages`, `InstallPackages` or `RemovePackages` is running on.
    running: Arc<Mutex<Option<String>>>,
    /// What the running one does to the packages when it finishes.
    work: Arc<Mutex<Work>>,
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
        let work: Arc<Mutex<Work>> = Arc::default();
        let (said, runs, lists, works) = (script.clone(), running.clone(), listing.clone(), work.clone());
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
                if call.path == ROOT && call.method == "SuggestDaemonQuit" {
                    {
                        let mut script = said.lock().unwrap();
                        script.unseen = script.unseen.saturating_sub(1);
                    }
                    call.invocation.return_value(None);
                    // the service quits and the bus starts it again at the next call: its name changes hands
                    let ask = |method: &str, args: Variant| {
                        let _ = service.connection().call_sync(
                            Some("org.freedesktop.DBus"),
                            "/org/freedesktop/DBus",
                            "org.freedesktop.DBus",
                            method,
                            Some(&args),
                            None,
                            gio::DBusCallFlags::NONE,
                            1000,
                            None::<&gio::Cancellable>,
                        );
                    };
                    ask("ReleaseName", (NAME,).to_variant());
                    ask("RequestName", (NAME, 4u32).to_variant());
                    return;
                }
                let mut script = said.lock().unwrap();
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
                        let known = script.updates.iter().chain(&script.packages);
                        for package in known.filter(|package| ids.contains(&package.id)) {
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
                    "GetPackages" | "SearchNames" => {
                        call.invocation.return_value(None);
                        if script.hold_packages {
                            return;
                        }
                        let filter = call.args.child_value(0).get::<u64>().unwrap_or_default();
                        let values = call.args.try_child_value(1).and_then(|v| v.get::<Vec<String>>()).unwrap_or_default();
                        for package in &script.packages {
                            let installed = package.info == 1;
                            let name = package.id.split(';').next().unwrap_or_default();
                            // PackageKit's filter bits: installed is 1 << 2
                            let wanted = (filter & (1 << 2) == 0 || installed)
                                && values.iter().all(|value| name.contains(&value.to_lowercase()));
                            if wanted {
                                let body = Variant::tuple_from_iter([
                                    package.info.to_variant(),
                                    package.id.to_variant(),
                                    package.summary.to_variant(),
                                ]);
                                signal("Package", body);
                            }
                        }
                        signal("Finished", finished);
                    }
                    "RefreshCache" | "UpdatePackages" => {
                        if let Some(error) = script.refused {
                            return call.invocation.return_dbus_error(error, "refused by the fake");
                        }
                        call.invocation.return_value(None);
                        if call.method == "UpdatePackages" {
                            *works.lock().unwrap() = Work::Update;
                            *runs.lock().unwrap() = Some(path.clone());
                        } else {
                            // the database is renewed: what was old is not, and the script may say more
                            script.stale = false;
                            if let Some(change) = script.on_refresh.take() {
                                change(&mut script);
                            }
                            signal("Finished", finished);
                        }
                    }
                    "InstallPackages" | "InstallFiles" | "RemovePackages" => {
                        let flags = call.args.child_value(0).get::<u64>().unwrap_or_default();
                        let ids = call.args.child_value(1).get::<Vec<String>>().unwrap_or_default();
                        // a local file: the id the alpm backend makes of it is its name, version and architecture
                        let files = call.method == "InstallFiles";
                        let ids: Vec<String> = if files { ids.iter().map(|path| local_id(path)).collect() } else { ids };
                        let key = if files { call.args.child_value(1).get::<Vec<String>>().unwrap_or_default() } else { ids.clone() };
                        let flag = |at: usize| call.args.try_child_value(at).and_then(|v| v.get::<bool>()).unwrap_or_default();
                        let simulate = flags & (1 << 2) != 0;
                        // a simulation asks nothing of polkit; the real call may be refused
                        if let (false, Some(error)) = (simulate, script.refused) {
                            return call.invocation.return_dbus_error(error, "refused by the fake");
                        }
                        call.invocation.return_value(None);
                        let planned = match script.unseen > 0 && simulate {
                            true => Err((8, "alpm: não foi possível ler ou escrever o pacote".to_owned())),
                            false => plan(&script, &call.method, &ids, &key, flag(2), flag(3)),
                        };
                        match (planned, simulate) {
                            (Err((code, details)), _) => {
                                signal("ErrorCode", Variant::tuple_from_iter([code.to_variant(), details.to_variant()]));
                                signal("Finished", Variant::tuple_from_iter([2u32.to_variant(), 1u32.to_variant()]));
                            }
                            (Ok(listed), true) => {
                                for (info, id) in listed {
                                    let summary = format!("The {id} package");
                                    signal("Package", Variant::tuple_from_iter([info.to_variant(), id.to_variant(), summary.to_variant()]));
                                }
                                signal("Finished", finished);
                            }
                            (Ok(_), false) if script.stale && call.method == "InstallPackages" => {
                                let details = "failed retrieving file 'x.pkg.tar.zst' from mirror.invalid : The requested URL returned error: 404";
                                signal("ErrorCode", Variant::tuple_from_iter([10u32.to_variant(), details.to_variant()]));
                                signal("Finished", Variant::tuple_from_iter([2u32.to_variant(), 1u32.to_variant()]));
                            }
                            (Ok(listed), false) => {
                                let mut ids = ids;
                                let extra: Vec<String> = listed.into_iter().map(|(_, id)| id).filter(|id| !ids.contains(id)).collect();
                                ids.extend(extra);
                                *works.lock().unwrap() = match call.method.as_str() {
                                    "InstallPackages" | "InstallFiles" => Work::Install(ids),
                                    _ => Work::Remove(ids),
                                };
                                *runs.lock().unwrap() = Some(path.clone());
                            }
                        }
                    }
                    "Cancel" => {
                        if script.cannot_cancel {
                            return call
                                .invocation
                                .return_dbus_error("org.freedesktop.PackageKit.Transaction.CannotCancel", "past the point of no return");
                        }
                        call.invocation.return_value(None);
                        if runs.lock().unwrap().take().is_some_and(|running| running == path) {
                            signal("ErrorCode", Variant::tuple_from_iter([17u32.to_variant(), "cancelled".to_variant()]));
                            signal("Finished", Variant::tuple_from_iter([3u32.to_variant(), 1u32.to_variant()]));
                        }
                    }
                    "DependsOn" | "RequiredBy" => {
                        call.invocation.return_value(None);
                        let ids = call.args.child_value(1).get::<Vec<String>>().unwrap_or_default();
                        let recursive = call.args.child_value(2).get::<bool>().unwrap_or_default();
                        let table = if call.method == "DependsOn" { &script.depends } else { &script.required_by };
                        let mut found: Vec<String> = Vec::new();
                        let mut todo: Vec<String> = ids.iter().map(|id| id.split(';').next().unwrap_or_default().to_owned()).collect();
                        while let Some(name) = todo.pop() {
                            for next in table.get(&name).into_iter().flatten() {
                                if !found.contains(next) {
                                    found.push(next.clone());
                                    if recursive {
                                        todo.push(next.clone());
                                    }
                                }
                            }
                        }
                        for name in found {
                            let id = script
                                .packages
                                .iter()
                                .find(|package| package.id.split(';').next() == Some(name.as_str()) && package.info == 1)
                                .map(|package| package.id.clone())
                                .unwrap_or_else(|| format!("{name};1-1;x86_64;installed:extra"));
                            signal("Package", Variant::tuple_from_iter([1u32.to_variant(), id.to_variant(), "".to_variant()]));
                        }
                        signal("Finished", finished);
                    }
                    "SearchFiles" => {
                        call.invocation.return_value(None);
                        let values = call.args.child_value(1).get::<Vec<String>>().unwrap_or_default();
                        for name in values.iter().filter_map(|file| script.files.get(file)) {
                            let id = script
                                .packages
                                .iter()
                                .find(|package| package.id.split(';').next() == Some(name.as_str()) && package.info == 1)
                                .map(|package| package.id.clone())
                                .unwrap_or_else(|| format!("{name};1-1;x86_64;installed:extra"));
                            signal("Package", Variant::tuple_from_iter([1u32.to_variant(), id.to_variant(), "".to_variant()]));
                        }
                        signal("Finished", finished);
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
                        ("AllowCancel".to_owned(), true.to_variant()),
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
                        "GetPackages" => asked.flags = argument(0).and_then(|v| v.get()).unwrap_or_default(),
                        "SearchNames" => {
                            asked.flags = argument(0).and_then(|v| v.get()).unwrap_or_default();
                            asked.values = argument(1).and_then(|v| v.get()).unwrap_or_default();
                        }
                        "RefreshCache" => asked.force = argument(0).and_then(|v| v.get()).unwrap_or_default(),
                        "InstallPackages" | "InstallFiles" => {
                            asked.flags = argument(0).and_then(|v| v.get()).unwrap_or_default();
                            asked.ids = argument(1).and_then(|v| v.get()).unwrap_or_default();
                        }
                        "RemovePackages" => {
                            asked.flags = argument(0).and_then(|v| v.get()).unwrap_or_default();
                            asked.ids = argument(1).and_then(|v| v.get()).unwrap_or_default();
                            asked.allow_deps = argument(2).and_then(|v| v.get()).unwrap_or_default();
                            asked.autoremove = argument(3).and_then(|v| v.get()).unwrap_or_default();
                        }
                        "DependsOn" | "RequiredBy" => {
                            asked.flags = argument(0).and_then(|v| v.get()).unwrap_or_default();
                            asked.ids = argument(1).and_then(|v| v.get()).unwrap_or_default();
                            asked.allow_deps = argument(2).and_then(|v| v.get()).unwrap_or_default();
                        }
                        "SearchFiles" | "WhatProvides" => {
                            asked.flags = argument(0).and_then(|v| v.get()).unwrap_or_default();
                            asked.values = argument(1).and_then(|v| v.get()).unwrap_or_default();
                        }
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
            work,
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
        {
            let mut script = self.script.lock().unwrap();
            // an install upgrades the whole system too, as the alpm backend does
            script.updates.clear();
            let name = |id: &str| id.split(';').next().unwrap_or_default().to_owned();
            match std::mem::take(&mut *self.work.lock().unwrap()) {
                Work::Update => {}
                Work::Install(ids) => {
                    for id in ids {
                        let id = match id.rsplit_once(';') {
                            Some((head, data)) if !data.starts_with("installed:") => format!("{head};installed:{data}"),
                            _ => id,
                        };
                        match script.packages.iter_mut().find(|package| name(&package.id) == name(&id)) {
                            Some(package) => (package.id, package.info) = (id, 1),
                            None => script.packages.push(Package { summary: format!("The {} package", name(&id)), size: Some(1_000_000), info: 1, id }),
                        }
                    }
                }
                Work::Remove(ids) => {
                    for id in ids {
                        if let Some(package) = script.packages.iter_mut().find(|package| name(&package.id) == name(&id)) {
                            package.id = package.id.replace(";installed:", ";");
                            package.info = 2;
                        }
                    }
                }
            }
        }
        let body = Variant::tuple_from_iter([1u32.to_variant(), 7u32.to_variant()]);
        self.service.signal(&path, TRANSACTION, "Finished", Some(body));
        self.service.signal(ROOT, NAME, "UpdatesChanged", None);
        self.service.signal(ROOT, NAME, "InstalledChanged", None);
        self.service.signal(ROOT, NAME, "TransactionListChanged", Some(Variant::tuple_from_iter([Vec::<String>::new().to_variant()])));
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

    /// The running transaction says it does something to a package: `Package`, as the alpm backend does
    /// while it works (`info` 11 updating, 12 installing, 13 removing).
    pub fn package(&self, info: u32, id: &str) {
        let path = self.transaction();
        let body = Variant::tuple_from_iter([info.to_variant(), id.to_variant(), "".to_variant()]);
        self.service.signal(&path, TRANSACTION, "Package", Some(body));
    }

    /// The running transaction says whether it can still be cancelled (`AllowCancel`).
    pub fn allow_cancel(&self, allowed: bool) {
        let path = self.transaction();
        self.service.set(&path, TRANSACTION, "AllowCancel", allowed.to_variant());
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
