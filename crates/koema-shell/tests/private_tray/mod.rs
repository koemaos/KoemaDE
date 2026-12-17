//! A fake app with a tray icon and its menu, as libdbusmenu or Qt export them, on a private
//! D-Bus bus: for the tray's own tests, on the test's main context, and for the ones with
//! Koema Comp, on a thread of its own ([`on_its_own_thread`]).

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

use glib::{Variant, variant::ToVariant};
use koema_shell::tray::Pixmap;

pub const WATCHER: &str = "org.kde.StatusNotifierWatcher";
pub const WATCHER_PATH: &str = "/StatusNotifierWatcher";
pub const ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";

pub fn call(connection: &gio::DBusConnection, method: &str, args: Variant) -> Variant {
    connection
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            None::<&gio::Cancellable>,
        )
        .unwrap()
}

/// Owns `name`, failing if someone else has it.
pub fn own(connection: &gio::DBusConnection, name: &str) {
    let reply = call(connection, "RequestName", (name, 4u32).to_variant()); // DO_NOT_QUEUE
    assert_eq!(reply.get::<(u32,)>(), Some((1,)), "{name} was free");
}

pub fn node(xml: &str, interface: &str) -> gio::DBusInterfaceInfo {
    gio::DBusNodeInfo::for_xml(xml)
        .unwrap()
        .lookup_interface(interface)
        .unwrap()
}

pub const ITEM_XML: &str = r#"<node><interface name="org.kde.StatusNotifierItem">
  <method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
  <property name="Id" type="s" access="read"/>
  <property name="Title" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="IconPixmap" type="a(iiay)" access="read"/>
  <property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
  <property name="Menu" type="o" access="read"/>
  <property name="ItemIsMenu" type="b" access="read"/>
  <property name="AttentionIconName" type="s" access="read"/>
  <signal name="NewIcon"/>
  <signal name="NewStatus"><arg type="s"/></signal>
  <signal name="NewToolTip"/>
</interface></node>"#;

/// How an app gives its item to the watcher.
pub enum Registration {
    /// By a well-known name of its own, the item on the default path (Qt, ksni).
    ByName,
    /// By the object path alone, the watcher taking the caller's unique name (libappindicator).
    ByPath,
}

/// An app with a tray icon, like a real one: it registers its item each time a watcher appears.
pub struct FakeApp {
    pub connection: gio::DBusConnection,
    /// The address the tray knows the item by.
    pub address: String,
    /// The `Id` it gives: the app's own identifier.
    pub id: Rc<RefCell<String>>,
    pub icon_name: Rc<RefCell<String>>,
    pub tooltip: Rc<RefCell<String>>,
    pub status: Rc<RefCell<String>>,
    /// The icon the item shows while its status is `NeedsAttention`.
    pub attention_icon: Rc<RefCell<String>>,
    pub activations: Rc<Cell<u32>>,
    /// How many times the tray read all its properties.
    pub reads: Rc<Cell<u32>>,
    /// It has no main action, only a menu, at `MENU_PATH`.
    pub item_is_menu: Rc<Cell<bool>>,
    pub path: String,
    pub _watch: gio::SignalSubscription,
}

impl FakeApp {
    pub fn start(
        connection: gio::DBusConnection,
        registration: Registration,
        path: &str,
        pixmap: Option<Pixmap>,
    ) -> Self {
        let unique = connection.unique_name().unwrap().to_string();
        let (service, address) = match registration {
            Registration::ByName => {
                let name = format!("org.kde.StatusNotifierItem-{}", unique.replace([':', '.'], "_"));
                own(&connection, &name);
                (name.clone(), format!("{name}{path}"))
            }
            Registration::ByPath => (path.to_owned(), format!("{unique}{path}")),
        };
        let id = Rc::new(RefCell::new(String::from("fake-chat")));
        let icon_name = Rc::new(RefCell::new(String::from("chat")));
        let tooltip = Rc::new(RefCell::new(String::from("Bate-papo")));
        let status = Rc::new(RefCell::new(String::from("Active")));
        let attention_icon = Rc::new(RefCell::new(String::from("chat-alert")));
        let activations = Rc::new(Cell::new(0));
        let reads = Rc::new(Cell::new(0));
        let item_is_menu = Rc::new(Cell::new(false));
        let pixmaps: Vec<(i32, i32, Vec<u8>)> = pixmap
            .into_iter()
            .map(|pixmap| (pixmap.width, pixmap.height, pixmap.argb))
            .collect();
        connection
            .register_object(path, &node(ITEM_XML, ITEM_INTERFACE))
            .method_call({
                let activations = activations.clone();
                move |_, _, _, _, method, _, invocation| {
                    assert_eq!(method, "Activate");
                    activations.set(activations.get() + 1);
                    invocation.return_value(None);
                }
            })
            .property({
                let (id, icon_name, tooltip, item_is_menu, reads, status, attention_icon) = (
                    id.clone(),
                    icon_name.clone(),
                    tooltip.clone(),
                    item_is_menu.clone(),
                    reads.clone(),
                    status.clone(),
                    attention_icon.clone(),
                );
                move |_, _, _, _, property| match property {
                    // read once per GetAll
                    "Id" => {
                        reads.set(reads.get() + 1);
                        id.borrow().to_variant()
                    }
                    "Title" => "Bate-papo".to_variant(),
                    "Status" => status.borrow().to_variant(),
                    "AttentionIconName" => attention_icon.borrow().to_variant(),
                    "IconName" => icon_name.borrow().to_variant(),
                    "IconPixmap" => pixmaps.to_variant(),
                    "ToolTip" => (
                        "",
                        Vec::<(i32, i32, Vec<u8>)>::new(),
                        tooltip.borrow().as_str(),
                        "",
                    )
                        .to_variant(),
                    "Menu" => glib::variant::ObjectPath::try_from(MENU_PATH)
                        .unwrap()
                        .to_variant(),
                    "ItemIsMenu" => item_is_menu.get().to_variant(),
                    _ => unreachable!(),
                }
            })
            .build()
            .unwrap();
        // now, and again each time a watcher appears
        let register = move |connection: &gio::DBusConnection| {
            let reply = connection.call_future(
                Some(WATCHER),
                WATCHER_PATH,
                WATCHER,
                "RegisterStatusNotifierItem",
                Some(&(service.as_str(),).to_variant()),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                1000,
            );
            glib::spawn_future_local(async move { reply.await.ok() });
        };
        register(&connection);
        let watch = connection.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            Some(WATCHER),
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if signal
                    .parameters
                    .get::<(String, String, String)>()
                    .is_some_and(|(_, _, owner)| !owner.is_empty())
                {
                    register(signal.connection);
                }
            },
        );
        Self {
            connection,
            address,
            id,
            icon_name,
            tooltip,
            status,
            attention_icon,
            activations,
            reads,
            item_is_menu,
            path: path.to_owned(),
            _watch: watch,
        }
    }

    pub fn set_icon(&self, name: &str) {
        *self.icon_name.borrow_mut() = name.to_owned();
        self.emit("NewIcon");
    }

    pub fn set_tooltip(&self, text: &str) {
        *self.tooltip.borrow_mut() = text.to_owned();
        self.emit("NewToolTip");
    }

    pub fn set_status(&self, status: &str) {
        self.status.replace(status.into());
        let _ = self.connection.emit_signal(
            None,
            &self.path,
            ITEM_INTERFACE,
            "NewStatus",
            Some(&(status,).to_variant()),
        );
    }

    pub fn emit(&self, signal: &str) {
        self.connection
            .emit_signal(None, &self.path, ITEM_INTERFACE, signal, None)
            .unwrap();
    }

    /// The app crashes or quits: its connection goes, and its names with it.
    pub fn quit(&self) {
        self.connection.close_sync(None::<&gio::Cancellable>).unwrap();
    }
}

pub const MENU_PATH: &str = "/MenuBar";

pub const MENU_XML: &str = r#"<node><interface name="com.canonical.dbusmenu">
  <method name="GetLayout">
    <arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/>
    <arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/>
  </method>
  <method name="Event">
    <arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/>
    <arg type="u" direction="in"/>
  </method>
  <method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
  <signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
  <signal name="ItemsPropertiesUpdated"><arg type="a(ia{sv})"/><arg type="a(ias)"/></signal>
</interface></node>"#;

/// One entry of a menu as the D-Bus menu protocol sends it, `(ia{sv}av)`.
pub fn menu_entry(id: i32, properties: &[(&str, Variant)], children: &[Variant]) -> Variant {
    let properties: HashMap<String, Variant> = properties
        .iter()
        .map(|(name, value)| (name.to_string(), value.clone()))
        .collect();
    (id, properties, children.to_vec()).to_variant()
}

/// The menu of a `FakeApp`, on the app's connection, as libdbusmenu or Qt export one.
pub struct FakeMenu {
    pub connection: gio::DBusConnection,
    /// Its root entry, whose children are what the menu shows.
    pub root: Rc<RefCell<Variant>>,
    /// Each `Event` the app got: the entry's id and what happened to it.
    pub events: Rc<RefCell<Vec<(i32, String)>>>,
    pub about_to_show: Rc<Cell<u32>>,
    /// Some while the app hangs: the `GetLayout` calls it never answers.
    pub held: Rc<RefCell<Option<Vec<gio::DBusMethodInvocation>>>>,
    pub revision: Cell<u32>,
}

impl FakeMenu {
    pub fn start(app: &FakeApp, entries: &[Variant]) -> Self {
        let root = Rc::new(RefCell::new(menu_entry(0, &[], entries)));
        let events = Rc::new(RefCell::new(Vec::new()));
        let about_to_show = Rc::new(Cell::new(0));
        let held: Rc<RefCell<Option<Vec<gio::DBusMethodInvocation>>>> = Rc::default();
        app.connection
            .register_object(MENU_PATH, &node(MENU_XML, "com.canonical.dbusmenu"))
            .method_call({
                let (root, events, about_to_show, held) =
                    (root.clone(), events.clone(), about_to_show.clone(), held.clone());
                move |connection, _, _, _, method, args, invocation| match method {
                    "GetLayout" => {
                        assert_eq!(
                            args.get::<(i32, i32, Vec<String>)>(),
                            Some((0, -1, vec![])),
                            "the whole menu, every property"
                        );
                        if let Some(held) = held.borrow_mut().as_mut() {
                            return held.push(invocation);
                        }
                        // by hand: gio would not let its own reply carry a faulty root
                        let reply = invocation.message().new_method_reply();
                        reply.set_body(&Variant::tuple_from_iter([
                            1u32.to_variant(),
                            root.borrow().clone(),
                        ]));
                        // the app may have quit since it was asked: then nobody hears the answer
                        let _ = connection.send_message(&reply, gio::DBusSendMessageFlags::NONE);
                    }
                    "Event" => {
                        let (id, event, _, _) = args.get::<(i32, String, Variant, u32)>().unwrap();
                        events.borrow_mut().push((id, event));
                        invocation.return_value(None);
                    }
                    "AboutToShow" => {
                        about_to_show.set(about_to_show.get() + 1);
                        invocation.return_value(Some(&(false,).to_variant()));
                    }
                    _ => unreachable!(),
                }
            })
            .build()
            .unwrap();
        Self {
            connection: app.connection.clone(),
            root,
            events,
            about_to_show,
            held,
            revision: Cell::new(1),
        }
    }

    /// The app changes its menu and says so, as with a whole new layout.
    pub fn set(&self, entries: &[Variant]) {
        *self.root.borrow_mut() = menu_entry(0, &[], entries);
        self.revision.set(self.revision.get() + 1);
        self.emit("LayoutUpdated", (self.revision.get(), 0i32).to_variant());
    }

    pub fn emit(&self, signal: &str, args: Variant) {
        self.connection
            .emit_signal(None, MENU_PATH, "com.canonical.dbusmenu", signal, Some(&args))
            .unwrap();
    }
}

/// A [`FakeApp`] by name, its tooltip `tooltip`, with a menu of `entries`, on the bus at
/// `address`, served on a thread of its own, so that it answers whatever the test thread is busy
/// with. It quits when its connection, the one returned, is closed.
pub fn on_its_own_thread(address: &str, tooltip: &str, entries: Vec<Variant>) -> gio::DBusConnection {
    let (sent, connection) = std::sync::mpsc::channel();
    let (address, tooltip) = (address.to_owned(), tooltip.to_owned());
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
                let app = FakeApp::start(
                    connection.clone(),
                    Registration::ByName,
                    "/StatusNotifierItem",
                    None,
                );
                *app.tooltip.borrow_mut() = tooltip;
                let _menu = FakeMenu::start(&app, &entries);
                sent.send(connection.clone()).unwrap();
                while !connection.is_closed() {
                    while context.iteration(false) {}
                    std::thread::sleep(Duration::from_millis(2));
                }
            })
            .unwrap();
    });
    connection.recv().unwrap()
}
