//! The tray's real source: the tray icon protocol over D-Bus (StatusNotifierItem), spoken with
//! gio on the GLib main loop. The shell is a host, showing the items a watcher registers; when no
//! watcher runs on the bus (Koema Comp's own session), the shell is the watcher too, and when one
//! does (Plasma's, in window mode), it uses that one and never queues for its name.
//!
//! The bus is the caller's: the shell passes its session bus, tests a private one. Every call
//! is asynchronous, with a timeout, so an app that does not answer never holds up the bar.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering},
};

use gettextrs::gettext;
use glib::{Variant, VariantDict, variant::ToVariant};

use super::{
    Item, OpenMenu, Pixmap, Shown, Tray,
    menu::{Layout, Toggle},
};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";
/// Where an item lives when its registration names no path.
const DEFAULT_ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_INTERFACE: &str = "com.canonical.dbusmenu";
/// How long an app has to answer a call.
const TIMEOUT_MS: i32 = 2000;

const WATCHER_XML: &str = r#"<node><interface name="org.kde.StatusNotifierWatcher">
  <method name="RegisterStatusNotifierItem"><arg name="service" type="s" direction="in"/></method>
  <method name="RegisterStatusNotifierHost"><arg name="service" type="s" direction="in"/></method>
  <property name="RegisteredStatusNotifierItems" type="as" access="read"/>
  <property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
  <property name="ProtocolVersion" type="i" access="read"/>
  <signal name="StatusNotifierItemRegistered"><arg type="s"/></signal>
  <signal name="StatusNotifierItemUnregistered"><arg type="s"/></signal>
  <signal name="StatusNotifierHostRegistered"/>
  <signal name="StatusNotifierHostUnregistered"/>
</interface></node>"#;

/// The tray items on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    connection: gio::DBusConnection,
    /// The shell's name as a host, unique on the bus.
    host: String,
    tray: RefCell<Tray>,
    /// The items shown or being read, each with its subscription to the item's own signals.
    items: RefCell<HashMap<String, gio::SignalSubscription>>,
    /// The items registered with the shell's own watcher, when the shell is the watcher.
    registered: RefCell<Vec<String>>,
    /// The items being read, each with whether it said it changed meanwhile: one read at a
    /// time per item, however many signals it sends.
    reading: RefCell<HashMap<String, bool>>,
    changed: Box<dyn Fn(&Source)>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
    /// The menu opened last, while it is open and after, until another opens.
    menu: RefCell<Option<Followed>>,
}

/// A menu opened, followed for the app's changes.
struct Followed {
    address: String,
    path: String,
    _changes: gio::SignalSubscription,
}

impl Source {
    /// Starts showing the items of the bus `connection` is on, calling `changed` each time what
    /// the tray shows changes. Runs on the thread-default main context, for as long as the
    /// connection is open.
    pub fn start(connection: &gio::DBusConnection, changed: impl Fn(&Source) + 'static) -> Self {
        // one per shell: never the old koema-shell's name, which ends in "-koema"
        static HOSTS: AtomicU32 = AtomicU32::new(0);
        let host = format!(
            "org.kde.StatusNotifierHost-{}-{}",
            std::process::id(),
            HOSTS.fetch_add(1, Ordering::Relaxed)
        );
        let source = Self(Rc::new(Inner {
            connection: connection.clone(),
            host,
            tray: RefCell::default(),
            items: RefCell::default(),
            registered: RefCell::default(),
            reading: RefCell::default(),
            changed: Box::new(changed),
            subscriptions: RefCell::default(),
            menu: RefCell::default(),
        }));
        // the watcher object before its name, so no app finds the name without the object
        source.export_watcher();
        source.follow_names();
        source.follow_watcher_signals();
        source.request_name(&source.0.host);
        // the bus answers in order: the watcher is the shell's own by the time it is joined,
        // unless another one runs, which is then the one joined
        source.request_name(WATCHER);
        source.attach();
        source
    }

    pub fn shown(&self) -> Vec<Shown> {
        self.0.tray.borrow().shown()
    }

    /// The item's main action, as for a left click.
    /// `refused` runs when the app has no such action (Steam's item has no Activate and does
    /// not say it is only a menu), so the caller can open the menu instead, as the Plasma does.
    pub fn activate(&self, address: &str, refused: impl FnOnce() + 'static) {
        let (bus, path) = split(address);
        // a Wayland client knows no screen position: (0, 0)
        self.call_for_reply(
            bus,
            path,
            ITEM_INTERFACE,
            "Activate",
            (0i32, 0i32).to_variant(),
            |reply| {
                if reply.is_none() {
                    refused();
                }
            },
        );
    }

    /// The item's menu that is open, if any.
    pub fn menu(&self) -> Option<OpenMenu> {
        self.0.tray.borrow().menu().cloned()
    }

    /// Opens the item's menu, as for a right click, in place of any other. It shows once the app
    /// answers, and follows the app's changes until it closes. Like `choose` and `close_menu`,
    /// it does not call `changed`: the caller knows; the app's answers and changes do.
    pub fn open_menu(&self, address: &str) {
        let Some(path) = self.0.tray.borrow_mut().open_menu(address) else {
            return;
        };
        let (bus, _) = split(address);
        let this = self.clone();
        let (item, menu) = (address.to_owned(), path.clone());
        let changes = self.0.connection.subscribe_to_signal(
            Some(bus),
            Some(MENU_INTERFACE),
            None,
            Some(&path),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                // any change: the whole menu again
                if matches!(signal.signal_name, "LayoutUpdated" | "ItemsPropertiesUpdated") {
                    this.read_menu(&item, &menu);
                }
            },
        );
        *self.0.menu.borrow_mut() = Some(Followed {
            address: address.to_owned(),
            path: path.clone(),
            _changes: changes,
        });
        // some apps fill their menu when told; the answer is not waited for
        // shortcut: only the root is told (id 0), so a submenu an app fills only when told about
        // it shows empty; tell each submenu as it opens once an app on the tray does that
        let args = (0i32,).to_variant();
        self.call(bus, &path, MENU_INTERFACE, "AboutToShow", args, |_| {});
        self.read_menu(address, &path);
    }

    /// The entry `id` of the item's menu was chosen: the menu closes and the app is told.
    pub fn choose(&self, address: &str, id: i32) {
        self.close_menu(address);
        // the menu that opened last: GTK may have closed it before the choice comes
        let Some(path) = self
            .0
            .menu
            .borrow()
            .as_ref()
            .filter(|menu| menu.address == address)
            .map(|menu| menu.path.clone())
        else {
            return;
        };
        let (bus, _) = split(address);
        // a Wayland client knows no time the app could use: 0
        let args = (id, "clicked", 0i32.to_variant(), 0u32).to_variant();
        self.call(bus, &path, MENU_INTERFACE, "Event", args, |_| {});
    }

    /// Closes the item's menu, if it is the one open.
    pub fn close_menu(&self, address: &str) {
        self.0.tray.borrow_mut().close_menu(address);
    }

    fn notify(&self) {
        (self.0.changed)(self);
    }

    /// Reads the whole menu of the item, while it is open.
    fn read_menu(&self, address: &str, path: &str) {
        let open = |tray: &Tray| tray.menu().is_some_and(|menu| menu.address == address);
        if !open(&self.0.tray.borrow()) {
            return;
        }
        let (bus, _) = split(address);
        let this = self.clone();
        let address = address.to_owned();
        // from the root, every level, every property
        let args = (0i32, -1i32, Vec::<String>::new()).to_variant();
        self.call_for_reply(bus, path, MENU_INTERFACE, "GetLayout", args, move |reply| {
            // an app may answer anything, or nothing in time: then the menu closes
            let root = reply
                .and_then(|reply| reply.try_child_value(1))
                .and_then(|root| layout(&root));
            let changed = match root {
                Some(root) => this.0.tray.borrow_mut().menu_changed(&address, &root.children),
                None => this.0.tray.borrow_mut().close_menu(&address),
            };
            if changed {
                this.notify();
            }
        });
    }

    /// Calls `method` and passes its reply to `then`; an error is only printed.
    fn call(
        &self,
        bus: &str,
        path: &str,
        interface: &str,
        method: &str,
        args: Variant,
        then: impl FnOnce(Variant) + 'static,
    ) {
        self.call_for_reply(bus, path, interface, method, args, |reply| {
            if let Some(reply) = reply {
                then(reply);
            }
        });
    }

    /// As `call`, also passing on an error or a call not answered in time, as None.
    fn call_for_reply(
        &self,
        bus: &str,
        path: &str,
        interface: &str,
        method: &str,
        args: Variant,
        then: impl FnOnce(Option<Variant>) + 'static,
    ) {
        let reply = self.0.connection.call_future(
            Some(bus),
            path,
            interface,
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        );
        let what = format!("{bus}{path} {method}");
        glib::spawn_future_local(async move {
            match reply.await {
                Ok(reply) => then(Some(reply)),
                Err(error) => {
                    eprintln!("{} {what}: {error}", gettext("Koema Shell: bandeja:"));
                    then(None);
                }
            }
        });
    }

    /// Owns `name` if it is free; never waits in line for it.
    fn request_name(&self, name: &str) {
        const DO_NOT_QUEUE: u32 = 4;
        let args = (name, DO_NOT_QUEUE).to_variant();
        self.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            args,
            |_| {},
        );
    }

    /// Joins the watcher that appeared, the shell's own or another's: registers as a host and
    /// reads the items already there.
    fn attach(&self) {
        let this = self.clone();
        let register = (self.0.host.as_str(),).to_variant();
        self.call(
            WATCHER,
            WATCHER_PATH,
            WATCHER,
            "RegisterStatusNotifierHost",
            register,
            move |_| {
                let property = (WATCHER, "RegisteredStatusNotifierItems").to_variant();
                let that = this.clone();
                this.call(
                    WATCHER,
                    WATCHER_PATH,
                    "org.freedesktop.DBus.Properties",
                    "Get",
                    property,
                    move |reply| {
                        // typed reads: a reply of the wrong type gives nothing
                        let items = reply
                            .get::<(Variant,)>()
                            .and_then(|(items,)| items.get::<Vec<String>>());
                        for address in items.unwrap_or_default() {
                            that.add(&address);
                        }
                    },
                );
            },
        );
    }

    fn follow_watcher_signals(&self) {
        let this = self.clone();
        let subscription = self.0.connection.subscribe_to_signal(
            Some(WATCHER),
            Some(WATCHER),
            None,
            Some(WATCHER_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some((address,)) = signal.parameters.get::<(String,)>() else {
                    return;
                };
                match signal.signal_name {
                    "StatusNotifierItemRegistered" => this.add(&address),
                    "StatusNotifierItemUnregistered" => this.remove(&address),
                    _ => {}
                }
            },
        );
        self.0.subscriptions.borrow_mut().push(subscription);
    }

    /// An app whose name goes takes its items with it, from the tray and from the shell's watcher.
    fn follow_names(&self) {
        let this = self.clone();
        let subscription = self.0.connection.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some((name, _, new_owner)) = signal.parameters.get::<(String, String, String)>() else {
                    return;
                };
                if name == WATCHER {
                    return this.watcher_changed(!new_owner.is_empty());
                }
                if !new_owner.is_empty() {
                    return;
                }
                let on_name = |address: &String| split(address).0 == name;
                let gone: Vec<String> = this
                    .0
                    .items
                    .borrow()
                    .keys()
                    .filter(|a| on_name(a))
                    .cloned()
                    .collect();
                for address in gone {
                    this.remove(&address);
                }
                let unregistered: Vec<String> = this
                    .0
                    .registered
                    .borrow()
                    .iter()
                    .filter(|a| on_name(a))
                    .cloned()
                    .collect();
                this.0.registered.borrow_mut().retain(|address| !on_name(address));
                for address in unregistered {
                    this.emit_watcher_signal(
                        "StatusNotifierItemUnregistered",
                        Some(&(address,).to_variant()),
                    );
                }
            },
        );
        self.0.subscriptions.borrow_mut().push(subscription);
    }

    /// A new watcher is joined; when the watcher goes, its items go with it, and the shell
    /// takes its place, if no other shell was first.
    fn watcher_changed(&self, appeared: bool) {
        if appeared {
            return self.attach();
        }
        self.0.items.borrow_mut().clear();
        self.0.tray.borrow_mut().clear();
        self.notify();
        self.request_name(WATCHER);
    }

    /// An item to show: read it now, and again each time it says it changed.
    fn add(&self, address: &str) {
        // another watcher's list or signal is no more trusted than an app
        if self.0.items.borrow().contains_key(address) || !is_address(address) {
            return;
        }
        let (bus, path) = split(address);
        let this = self.clone();
        let item = address.to_owned();
        let subscription = self.0.connection.subscribe_to_signal(
            Some(bus),
            Some(ITEM_INTERFACE),
            None,
            Some(path),
            None,
            gio::DBusSignalFlags::NONE,
            move |_| this.read(&item),
        );
        self.0.items.borrow_mut().insert(address.to_owned(), subscription);
        self.read(address);
    }

    fn read(&self, address: &str) {
        if let Some(changed) = self.0.reading.borrow_mut().get_mut(address) {
            *changed = true;
            return;
        }
        self.0.reading.borrow_mut().insert(address.to_owned(), false);
        let (bus, path) = split(address);
        let this = self.clone();
        let address = address.to_owned();
        let args = (ITEM_INTERFACE,).to_variant();
        self.call_for_reply(
            bus,
            path,
            "org.freedesktop.DBus.Properties",
            "GetAll",
            args,
            move |reply| {
                // an app may answer anything; only a dictionary is read
                let properties = reply
                    .and_then(|reply| reply.try_child_value(0))
                    .filter(|properties| properties.is_type(glib::VariantTy::VARDICT));
                // it may have gone while it was read
                let known = this.0.items.borrow().contains_key(&address);
                if let Some(properties) = properties.filter(|_| known) {
                    let changed = this.0.tray.borrow_mut().update(&address, item(&properties));
                    if changed {
                        this.notify();
                    }
                }
                let changed_meanwhile = this.0.reading.borrow_mut().remove(&address);
                if changed_meanwhile == Some(true) && known {
                    this.read(&address);
                }
            },
        );
    }

    fn remove(&self, address: &str) {
        if self.0.items.borrow_mut().remove(address).is_some() {
            self.0.tray.borrow_mut().remove(address);
            self.notify();
        }
    }

    /// The shell's own watcher, reachable once the shell owns the watcher name.
    fn export_watcher(&self) {
        let info = gio::DBusNodeInfo::for_xml(WATCHER_XML)
            .expect("the watcher's interface is valid")
            .lookup_interface(WATCHER)
            .expect("the watcher's interface is there");
        let this = self.clone();
        let that = self.clone();
        let registration = self
            .0
            .connection
            .register_object(WATCHER_PATH, &info)
            .method_call(move |_, sender, _, _, method, args, invocation| {
                if method == "RegisterStatusNotifierItem" {
                    let (service,) = args.get::<(String,)>().unwrap_or_default();
                    let address = registered_address(&service, sender.unwrap_or_default());
                    if !is_address(&address) {
                        return invocation.return_dbus_error(
                            "org.freedesktop.DBus.Error.InvalidArgs",
                            "not a bus name or object path",
                        );
                    }
                    let sender = sender.unwrap_or_default();
                    if split(&address).0 == sender {
                        this.register(address);
                        return invocation.return_value(None);
                    }
                    // a name nobody owns would be kept forever: no NameOwnerChanged would drop it
                    let (that, bus) = (this.clone(), split(&address).0.to_owned());
                    return this.call_for_reply(
                        "org.freedesktop.DBus",
                        "/org/freedesktop/DBus",
                        "org.freedesktop.DBus",
                        "GetNameOwner",
                        (bus,).to_variant(),
                        move |owner| match owner {
                            Some(_) => {
                                that.register(address);
                                invocation.return_value(None);
                            }
                            None => invocation.return_dbus_error(
                                "org.freedesktop.DBus.Error.NameHasNoOwner",
                                "nobody owns that name",
                            ),
                        },
                    );
                }
                invocation.return_value(None);
            })
            .property(move |_, _, _, _, property| match property {
                "RegisteredStatusNotifierItems" => that.0.registered.borrow().to_variant(),
                // the host is the shell itself, so there always is one
                "IsStatusNotifierHostRegistered" => true.to_variant(),
                _ => 0i32.to_variant(),
            })
            .build();
        if let Err(error) = registration {
            eprintln!("{} {error}", gettext("Koema Shell: bandeja:"));
        }
    }

    /// An item registered with the shell's own watcher, its name owned.
    fn register(&self, address: String) {
        if !self.0.registered.borrow().contains(&address) {
            self.0.registered.borrow_mut().push(address.clone());
        }
        // said again for a repeated registration: the host may have missed the first
        self.emit_watcher_signal("StatusNotifierItemRegistered", Some(&(address,).to_variant()));
    }

    fn emit_watcher_signal(&self, signal: &str, args: Option<&Variant>) {
        let _ = self
            .0
            .connection
            .emit_signal(None, WATCHER_PATH, WATCHER, signal, args);
    }
}

/// The address a registration gives, in the form Plasma's watcher uses: the bus name and the
/// path. An app gives its bus name (the item on the default path) or only a path (on the
/// caller's own connection).
fn registered_address(service: &str, sender: &str) -> String {
    if service.starts_with('/') {
        format!("{sender}{service}")
    } else if service.contains('/') {
        service.to_owned()
    } else {
        format!("{service}{DEFAULT_ITEM_PATH}")
    }
}

/// The address holds a valid bus name and object path: any app can send any string, and gio
/// aborts on an invalid one.
fn is_address(address: &str) -> bool {
    let (bus, path) = split(address);
    gio::dbus_is_name(bus) && Variant::is_object_path(path)
}

/// An address's bus name and object path.
fn split(address: &str) -> (&str, &str) {
    match address.find('/') {
        Some(slash) => address.split_at(slash),
        None => (address, DEFAULT_ITEM_PATH),
    }
}

type RawPixmap = (i32, i32, Vec<u8>);

/// The item from its properties, `a{sv}`; a missing or mistyped one is left empty.
fn item(properties: &Variant) -> Item {
    let properties = VariantDict::new(Some(properties));
    let string = |key| {
        properties
            .lookup::<String>(key)
            .ok()
            .flatten()
            .unwrap_or_default()
    };
    let (_, _, tool_tip_title, tool_tip_description) = properties
        .lookup::<(String, Vec<RawPixmap>, String, String)>("ToolTip")
        .ok()
        .flatten()
        .unwrap_or_default();
    Item {
        id: string("Id"),
        title: string("Title"),
        icon_name: string("IconName"),
        icon_theme_path: string("IconThemePath"),
        icon_pixmap: properties
            .lookup::<Vec<RawPixmap>>("IconPixmap")
            .ok()
            .flatten()
            .unwrap_or_default()
            .into_iter()
            .map(|(width, height, argb)| Pixmap { width, height, argb })
            .collect(),
        tool_tip_title,
        tool_tip_description,
        // typed: gio has checked the path
        menu: properties
            .lookup_value("Menu", Some(glib::VariantTy::OBJECT_PATH))
            .and_then(|path| path.str().map(str::to_owned))
            .unwrap_or_default(),
        item_is_menu: properties
            .lookup::<bool>("ItemIsMenu")
            .ok()
            .flatten()
            .unwrap_or_default(),
        status: string("Status"),
        attention_icon_name: string("AttentionIconName"),
    }
}

/// A menu entry with its submenu, from `(ia{sv}av)`; None if it is not that. A missing or
/// mistyped property keeps the protocol's default.
fn layout(entry: &Variant) -> Option<Layout> {
    let shape = glib::VariantTy::new("(ia{sv}av)").expect("a valid type");
    if !entry.is_type(shape) {
        return None;
    }
    let properties = VariantDict::new(Some(&entry.child_value(1)));
    let string = |key| {
        properties
            .lookup::<String>(key)
            .ok()
            .flatten()
            .unwrap_or_default()
    };
    let flag = |key| properties.lookup::<bool>(key).ok().flatten();
    let on = properties.lookup::<i32>("toggle-state").ok().flatten() == Some(1);
    Some(Layout {
        id: entry.child_value(0).get()?,
        separator: string("type") == "separator",
        label: string("label"),
        disabled: flag("enabled") == Some(false),
        hidden: flag("visible") == Some(false),
        toggle: match string("toggle-type").as_str() {
            "checkmark" => Toggle::Check(on),
            "radio" => Toggle::Radio(on),
            _ => Toggle::None,
        },
        children: entry
            .child_value(2)
            .iter()
            .filter_map(|child| child.as_variant())
            .filter_map(|child| layout(&child))
            .collect(),
    })
}
