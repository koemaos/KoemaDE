//! A fake system service for tests: objects with properties on a private bus, listed by
//! `org.freedesktop.DBus.ObjectManager`, as BlueZ and NetworkManager list theirs. It is on a
//! thread of its own, so that it answers whatever the test thread is busy with. What each
//! service does when called is its own module's ([`Behaviour`]); this is only the list.
//!
//! gio 0.22 does not let a Rust type be the skeleton of `GDBusObjectManagerServer`, so the list
//! is served by hand.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use glib::{
    Variant, VariantTy,
    variant::{ObjectPath, ToVariant},
};

const MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const MANAGER_XML: &str = r#"<node><interface name="org.freedesktop.DBus.ObjectManager">
  <method name="GetManagedObjects">
    <arg name="objects" type="a{oa{sa{sv}}}" direction="out"/>
  </method>
  <signal name="InterfacesAdded">
    <arg name="object" type="o"/>
    <arg name="interfaces" type="a{sa{sv}}"/>
  </signal>
  <signal name="InterfacesRemoved">
    <arg name="object" type="o"/>
    <arg name="interfaces" type="as"/>
  </signal>
</interface></node>"#;

pub type Properties = HashMap<String, Variant>;
/// The interfaces of one object, each with its properties.
pub type Interfaces = BTreeMap<String, Properties>;
/// Every object, by path.
pub type Tree = BTreeMap<String, Interfaces>;

/// A method called on an object of the service, to answer on the service's thread.
pub struct Call {
    pub path: String,
    pub method: String,
    pub args: Variant,
    pub invocation: gio::DBusMethodInvocation,
}

pub type OnCall = Box<dyn Fn(&Service, Call) + Send + Sync>;
pub type OnSet = Box<dyn Fn(&Service, &str, &str, &str, &Variant) -> bool + Send + Sync>;

/// What the service does, run on its thread.
pub struct Behaviour {
    /// Answers a call.
    pub call: OnCall,
    /// Whether a property (path, interface, name, value) may be set by a client; one that may is
    /// then kept and announced.
    pub set: OnSet,
}

type Registered = HashMap<(String, String), gio::RegistrationId>;
type Job = Box<dyn FnOnce(&Local) + Send>;

/// What only the service's thread has.
struct Local {
    service: Service,
    node: gio::DBusNodeInfo,
    behaviour: Arc<Behaviour>,
    registered: std::cell::RefCell<Registered>,
}

/// The running service. Cloning gives the same one.
#[derive(Clone)]
pub struct Service {
    connection: gio::DBusConnection,
    /// The type of each property, by interface and name, as the XML has it: a value of another
    /// type is a mistake of the test's, which the real service's clients would never see.
    types: Arc<HashMap<(String, String), String>>,
    root: String,
    tree: Arc<Mutex<Tree>>,
    calls: Arc<Mutex<Vec<String>>>,
    jobs: mpsc::Sender<Job>,
}

impl Service {
    /// The service `name` on the bus at `address`, listing `tree` at `root`. `xml` describes
    /// every interface its objects have.
    pub fn start(address: &str, name: &str, root: &str, xml: &str, tree: Tree, behaviour: Behaviour) -> Self {
        let (sent, started) = mpsc::channel();
        let (address, name, root, xml) = (
            address.to_owned(),
            name.to_owned(),
            root.to_owned(),
            xml.to_owned(),
        );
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
                    let (jobs, todo) = mpsc::channel::<Job>();
                    let local = Local {
                        service: Service {
                            connection: connection.clone(),
                            types: Arc::new(property_types(&xml)),
                            root,
                            tree: Arc::new(Mutex::new(tree)),
                            calls: Arc::default(),
                            jobs,
                        },
                        node: gio::DBusNodeInfo::for_xml(&xml).unwrap(),
                        behaviour: Arc::new(behaviour),
                        registered: Default::default(),
                    };
                    local.serve_the_list();
                    let tree = local.service.tree.lock().unwrap().clone();
                    for (path, interfaces) in &tree {
                        local.service.check(path, interfaces);
                        for interface in interfaces.keys() {
                            local.register(path, interface);
                        }
                    }
                    // the objects before the name, as a real service has them
                    let owned = connection
                        .call_sync(
                            Some("org.freedesktop.DBus"),
                            "/org/freedesktop/DBus",
                            "org.freedesktop.DBus",
                            "RequestName",
                            Some(&(name.as_str(), 4u32).to_variant()), // DO_NOT_QUEUE
                            None,
                            gio::DBusCallFlags::NONE,
                            1000,
                            None::<&gio::Cancellable>,
                        )
                        .unwrap();
                    assert_eq!(owned.get::<(u32,)>(), Some((1,)), "{name} was free");
                    sent.send(local.service.clone()).unwrap();
                    while !connection.is_closed() {
                        while let Ok(job) = todo.try_recv() {
                            job(&local);
                        }
                        while context.iteration(false) {}
                        std::thread::sleep(Duration::from_millis(2));
                    }
                })
                .unwrap();
        });
        started.recv().unwrap()
    }

    pub fn get(&self, path: &str, interface: &str, property: &str) -> Option<Variant> {
        let tree = self.tree.lock().unwrap();
        tree.get(path)?.get(interface)?.get(property).cloned()
    }

    /// Fails the test if a property of `interfaces` is not in the XML with its value's type.
    fn check(&self, path: &str, interfaces: &Interfaces) {
        for (interface, properties) in interfaces {
            for (property, value) in properties {
                let declared = self.types.get(&(interface.clone(), property.clone()));
                assert_eq!(
                    declared.map(String::as_str),
                    Some(value.type_().as_str()),
                    "{path} {interface}.{property}: the XML's type, and the value's"
                );
            }
        }
    }

    /// Emits a signal of the service's that is not about a property.
    pub fn signal(&self, path: &str, interface: &str, signal: &str, body: Option<Variant>) {
        let _ = self
            .connection
            .emit_signal(None, path, interface, signal, body.as_ref());
    }

    /// Every object, as it is now.
    pub fn tree(&self) -> Tree {
        self.tree.lock().unwrap().clone()
    }

    /// The object changes and says so.
    pub fn set(&self, path: &str, interface: &str, property: &str, value: Variant) {
        let one = Properties::from([(property.to_owned(), value.clone())]);
        self.check(path, &Interfaces::from([(interface.to_owned(), one)]));
        if let Some(properties) = (self.tree.lock().unwrap().get_mut(path)).and_then(|o| o.get_mut(interface))
        {
            properties.insert(property.to_owned(), value.clone());
        }
        let changed = Properties::from([(property.to_owned(), value)]);
        let body = Variant::tuple_from_iter([
            interface.to_variant(),
            changed.to_variant(),
            Vec::<String>::new().to_variant(),
        ]);
        self.emit(path, "org.freedesktop.DBus.Properties", "PropertiesChanged", body);
    }

    /// A new object, announced once it answers.
    pub fn add(&self, path: &str, interfaces: Interfaces) {
        self.check(path, &interfaces);
        self.tree
            .lock()
            .unwrap()
            .insert(path.to_owned(), interfaces.clone());
        let path = path.to_owned();
        self.job(move |local| {
            for interface in interfaces.keys() {
                local.register(&path, interface);
            }
            let body = Variant::tuple_from_iter([object_path(&path), interfaces.to_variant()]);
            local
                .service
                .emit(&local.service.root, MANAGER, "InterfacesAdded", body);
        });
    }

    /// An object gains an interface, announced.
    pub fn add_interface(&self, path: &str, interface: &str, properties: Properties) {
        let added = Interfaces::from([(interface.to_owned(), properties)]);
        self.check(path, &added);
        if let Some(object) = self.tree.lock().unwrap().get_mut(path) {
            object.extend(added.clone());
        }
        let (path, interface) = (path.to_owned(), interface.to_owned());
        self.job(move |local| {
            local.register(&path, &interface);
            let body = Variant::tuple_from_iter([object_path(&path), added.to_variant()]);
            local
                .service
                .emit(&local.service.root, MANAGER, "InterfacesAdded", body);
        });
    }

    /// An object loses an interface, announced.
    pub fn remove_interface(&self, path: &str, interface: &str) {
        let gone = (self.tree.lock().unwrap().get_mut(path)).and_then(|object| object.remove(interface));
        if gone.is_none() {
            return;
        }
        let (path, interface) = (path.to_owned(), interface.to_owned());
        self.job(move |local| {
            let id = (local.registered.borrow_mut()).remove(&(path.clone(), interface.clone()));
            if let Some(id) = id {
                local.service.connection.unregister_object(id).unwrap();
            }
            let body = Variant::tuple_from_iter([object_path(&path), vec![interface].to_variant()]);
            local
                .service
                .emit(&local.service.root, MANAGER, "InterfacesRemoved", body);
        });
    }

    /// An object goes, announced.
    pub fn remove(&self, path: &str) {
        let Some(interfaces) = self.tree.lock().unwrap().remove(path) else {
            return;
        };
        let path = path.to_owned();
        self.job(move |local| {
            let names: Vec<String> = interfaces.into_keys().collect();
            for name in &names {
                if let Some(id) = local
                    .registered
                    .borrow_mut()
                    .remove(&(path.clone(), name.clone()))
                {
                    local.service.connection.unregister_object(id).unwrap();
                }
            }
            let body = Variant::tuple_from_iter([object_path(&path), names.to_variant()]);
            local
                .service
                .emit(&local.service.root, MANAGER, "InterfacesRemoved", body);
        });
    }

    /// The service's own connection, for what it calls on others.
    pub fn connection(&self) -> &gio::DBusConnection {
        &self.connection
    }

    /// Runs `job` on the service's thread, as a call that came to it would be.
    pub fn run(&self, job: impl FnOnce(&Service) + Send + 'static) {
        self.job(move |local| job(&local.service));
    }

    /// The methods it was called with, in order, each as `<path> <method>`.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// The service quits: its connection goes, and its name with it.
    pub fn quit(&self) {
        self.connection.close_sync(None::<&gio::Cancellable>).unwrap();
    }

    fn job(&self, job: impl FnOnce(&Local) + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }

    fn emit(&self, path: &str, interface: &str, signal: &str, body: Variant) {
        let _ = self
            .connection
            .emit_signal(None, path, interface, signal, Some(&body));
    }
}

impl Local {
    fn serve_the_list(&self) {
        let info = gio::DBusNodeInfo::for_xml(MANAGER_XML)
            .unwrap()
            .lookup_interface(MANAGER)
            .unwrap();
        let service = self.service.clone();
        (self.service.connection)
            .register_object(&self.service.root, &info)
            .method_call(move |_, _, _, _, _, _, invocation| {
                let tree = service.tree.lock().unwrap().clone();
                let entries = (tree.iter()).map(|(path, interfaces)| {
                    Variant::from_dict_entry(&object_path(path), &interfaces.to_variant())
                });
                let objects =
                    Variant::array_from_iter_with_type(VariantTy::new("{oa{sa{sv}}}").unwrap(), entries);
                invocation.return_value(Some(&Variant::tuple_from_iter([objects])));
            })
            .build()
            .unwrap();
    }

    fn register(&self, path: &str, interface: &str) {
        let info = self
            .node
            .lookup_interface(interface)
            .expect("an interface of the XML");
        let (service, behaviour) = (self.service.clone(), self.behaviour.clone());
        let (getter, setter) = (self.service.clone(), self.service.clone());
        let allows = self.behaviour.clone();
        let id = (self.service.connection)
            .register_object(path, &info)
            .method_call(move |_, _, path, _, method, args, invocation| {
                service.calls.lock().unwrap().push(format!("{path} {method}"));
                let call = Call {
                    path: path.to_owned(),
                    method: method.to_owned(),
                    args,
                    invocation,
                };
                (behaviour.call)(&service, call);
            })
            .property(move |_, _, path, interface, property| {
                getter
                    .get(path, interface, property)
                    .expect("a property the object has")
            })
            .set_property(move |_, _, path, interface, property, value| {
                let allowed = (allows.set)(&setter, path, interface, property, &value);
                if allowed {
                    setter.set(path, interface, property, value);
                }
                allowed
            })
            .build()
            .unwrap();
        (self.registered.borrow_mut()).insert((path.to_owned(), interface.to_owned()), id);
    }
}

fn object_path(path: &str) -> Variant {
    ObjectPath::try_from(path.to_owned())
        .expect("an object path")
        .to_variant()
}

/// The type of each property of each interface of `xml`: `<property name=".." type=".."` inside
/// `<interface name="..">`, as the fakes here write them.
fn property_types(xml: &str) -> HashMap<(String, String), String> {
    let quoted = |text: &str, key: &str| {
        let start = text.find(&format!("{key}=\""))? + key.len() + 2;
        Some(text[start..].split('"').next()?.to_owned())
    };
    let mut types = HashMap::new();
    for interface in xml.split("<interface ").skip(1) {
        let name = quoted(interface, "name").expect("an interface's name");
        for property in interface.split("<property ").skip(1) {
            let tag = property.split('>').next().unwrap();
            let property_name = quoted(tag, "name").expect("a property's name");
            types.insert(
                (name.clone(), property_name),
                quoted(tag, "type").expect("a property's type"),
            );
        }
    }
    types
}
