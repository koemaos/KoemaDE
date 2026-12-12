//! A copy of the objects a system service lists by `org.freedesktop.DBus.ObjectManager` (BlueZ,
//! NetworkManager), kept current: read whole when the service comes, changed by its signals,
//! emptied when it goes. Spoken with gio on the GLib main loop, as the session's sources are.
//!
//! gio's own `DBusObjectManagerClient` is not used: built without blocking, it delivers its
//! signals on the global main context, whatever the thread it was asked from (ADR 0007).
//!
//! The bus is the caller's: the shell passes the system bus, tests a private one. Every call is
//! asynchronous, with a timeout, and never starts the service.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use glib::{Variant, VariantTy, variant::ToVariant};

const MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// How long the service has to answer an ordinary call.
pub const TIMEOUT_MS: i32 = 2000;

pub type Properties = HashMap<String, Variant>;
/// Every object, by path, with the properties of each of its interfaces.
pub type Tree = HashMap<String, HashMap<String, Properties>>;

/// The objects of one service. Cloning gives the same copy.
#[derive(Clone)]
pub struct Objects(Rc<Inner>);

struct Inner {
    connection: gio::DBusConnection,
    name: &'static str,
    root: &'static str,
    /// `None` while the service is not there, or has not listed its objects yet.
    tree: RefCell<Option<Tree>>,
    changed: Box<dyn Fn()>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Objects {
    /// Starts following the service `name`, which lists its objects at `root`, calling
    /// `changed` after each change to the copy. Runs on the thread-default main context.
    pub fn start(
        connection: &gio::DBusConnection,
        name: &'static str,
        root: &'static str,
        changed: impl Fn() + 'static,
    ) -> Self {
        let objects = Self(Rc::new(Inner {
            connection: connection.clone(),
            name,
            root,
            tree: RefCell::default(),
            changed: Box::new(changed),
            subscriptions: RefCell::default(),
        }));
        // followed before read: what changes in between is in the answer, which comes after
        objects.follow();
        objects.read();
        objects
    }

    /// What `read` makes of the objects; `None` while the service is not there.
    pub fn with<T>(&self, read: impl FnOnce(&Tree) -> T) -> Option<T> {
        self.0.tree.borrow().as_ref().map(read)
    }

    /// Calls `method` on an object of the service and passes `then` its reply, or the error's
    /// message.
    pub fn call(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        args: Option<Variant>,
        timeout_ms: i32,
        then: impl FnOnce(Result<Variant, String>) + 'static,
    ) {
        self.call_named(path, interface, method, args, timeout_ms, move |reply| {
            then(reply.map_err(|(_, message)| message));
        });
    }

    /// [`call`](Self::call), with the error's name too (`org.bluez.Error.Failed`) before its
    /// message, for the caller that says in its own words what went wrong.
    pub fn call_named(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        args: Option<Variant>,
        timeout_ms: i32,
        then: impl FnOnce(Result<Variant, (String, String)>) + 'static,
    ) {
        let reply = self.0.connection.call_future(
            Some(self.0.name),
            path,
            interface,
            method,
            args.as_ref(),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            timeout_ms,
        );
        glib::spawn_future_local(async move {
            then(reply.await.map_err(|mut error| {
                let name = gio::DBusError::remote_error(&error)
                    .map(|name| name.to_string())
                    .unwrap_or_default();
                // without "GDBus.Error:org.bluez.Error.Failed: " before the service's words
                gio::DBusError::strip_remote_error(&mut error);
                (name, error.message().to_owned())
            }));
        });
    }

    /// [`call`](Self::call) that waits for the answer, for the one moment nothing may be left
    /// to the main loop: the program ending.
    pub fn call_blocking(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        args: Option<Variant>,
        timeout_ms: i32,
    ) {
        let _ = self.0.connection.call_sync(
            Some(self.0.name),
            path,
            interface,
            method,
            args.as_ref(),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            timeout_ms,
            None::<&gio::Cancellable>,
        );
    }

    /// Sets a property of an object of the service.
    pub fn set(
        &self,
        path: &str,
        interface: &str,
        property: &str,
        value: Variant,
        then: impl FnOnce(Result<Variant, String>) + 'static,
    ) {
        let args =
            Variant::tuple_from_iter([interface.to_variant(), property.to_variant(), value.to_variant()]);
        self.call(path, PROPERTIES, "Set", Some(args), TIMEOUT_MS, then);
    }

    /// Calls `then` at each signal `member` of `interface` the service sends that is not about
    /// its objects' properties, until this copy goes.
    pub fn on_signal(&self, interface: &str, member: &str, then: impl Fn() + 'static) {
        let subscription = self.0.connection.subscribe_to_signal(
            Some(self.0.name),
            Some(interface),
            Some(member),
            None,
            None,
            gio::DBusSignalFlags::NONE,
            move |_| then(),
        );
        self.0.subscriptions.borrow_mut().push(subscription);
    }

    fn change(&self, change: impl FnOnce(&mut Option<Tree>)) {
        change(&mut self.0.tree.borrow_mut());
        (self.0.changed)();
    }

    fn read(&self) {
        let this = self.clone();
        self.call(
            self.0.root,
            MANAGER,
            "GetManagedObjects",
            None,
            TIMEOUT_MS,
            move |reply| {
                // a service may answer anything; one that is not there, or answers nonsense, has
                // no objects until it comes again
                let tree = reply
                    .ok()
                    .and_then(|reply| reply.try_child_value(0))
                    .and_then(|objects| tree(&objects));
                this.change(|kept| *kept = tree);
            },
        );
    }

    fn follow(&self) {
        let subscribe =
            |sender: &str, interface: &str, member: &str, path: Option<&str>, arg0: Option<&str>| {
                let flags = gio::DBusSignalFlags::NONE;
                let this = self.clone();
                let what = member.to_owned();
                let connection = &self.0.connection;
                let subscription = connection.subscribe_to_signal(
                    Some(sender),
                    Some(interface),
                    Some(member),
                    path,
                    arg0,
                    flags,
                    move |signal| this.signal(&what, signal.object_path, signal.parameters),
                );
                self.0.subscriptions.borrow_mut().push(subscription);
            };
        let bus = "org.freedesktop.DBus";
        subscribe(
            bus,
            bus,
            "NameOwnerChanged",
            Some("/org/freedesktop/DBus"),
            Some(self.0.name),
        );
        subscribe(self.0.name, MANAGER, "InterfacesAdded", Some(self.0.root), None);
        subscribe(self.0.name, MANAGER, "InterfacesRemoved", Some(self.0.root), None);
        subscribe(self.0.name, PROPERTIES, "PropertiesChanged", None, None);
    }

    /// One signal of the service's, or of the bus about it; a malformed one changes nothing.
    fn signal(&self, member: &str, path: &str, body: &Variant) {
        match member {
            "NameOwnerChanged" => {
                let Some((_, _, owner)) = body.get::<(String, String, String)>() else {
                    return;
                };
                // gone: nothing left; come, or changed hands: read anew
                self.change(|tree| *tree = None);
                if !owner.is_empty() {
                    self.read();
                }
            }
            "InterfacesAdded" => {
                let (Some(path), Some(added)) = (object_path(body, 0), body.try_child_value(1)) else {
                    return;
                };
                let Some(added) = interfaces(&added) else { return };
                self.change(|tree| {
                    if let Some(tree) = tree {
                        tree.entry(path).or_default().extend(added);
                    }
                });
            }
            "InterfacesRemoved" => {
                let (Some(path), Some(removed)) = (object_path(body, 0), body.try_child_value(1)) else {
                    return;
                };
                let Some(removed) = removed.get::<Vec<String>>() else {
                    return;
                };
                self.change(|tree| {
                    let Some(tree) = tree else { return };
                    if let Some(object) = tree.get_mut(&path) {
                        object.retain(|interface, _| !removed.contains(interface));
                        if object.is_empty() {
                            tree.remove(&path);
                        }
                    }
                });
            }
            _ => {
                let Some((interface, changed, gone)) = body.get::<(String, Properties, Vec<String>)>() else {
                    return;
                };
                self.change(|tree| {
                    let properties = tree
                        .as_mut()
                        .and_then(|tree| tree.get_mut(path)?.get_mut(&interface));
                    if let Some(properties) = properties {
                        properties.extend(changed);
                        properties.retain(|name, _| !gone.contains(name));
                    }
                });
            }
        }
    }
}

/// The object path that is the child `index` of `body`.
fn object_path(body: &Variant, index: usize) -> Option<String> {
    let path = body.try_child_value(index)?;
    (path.type_() == VariantTy::OBJECT_PATH).then(|| path.str().unwrap_or_default().to_owned())
}

/// `a{sa{sv}}`: the interfaces of one object.
fn interfaces(interfaces: &Variant) -> Option<HashMap<String, Properties>> {
    interfaces.get::<HashMap<String, Properties>>()
}

/// `a{oa{sa{sv}}}`: every object.
fn tree(objects: &Variant) -> Option<Tree> {
    if !objects.type_().is_array() {
        return None;
    }
    objects
        .iter()
        .map(|entry| Some((object_path(&entry, 0)?, interfaces(&entry.try_child_value(1)?)?)))
        .collect()
}
