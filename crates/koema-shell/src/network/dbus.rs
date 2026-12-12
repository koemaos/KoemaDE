//! The network's real source: NetworkManager on the system bus, through the copy of its objects
//! that [`crate::system_objects`] keeps. The first Wi-Fi device, its access points, the saved
//! connections and what carries the machine's traffic.
//!
//! The bus is the caller's: the shell passes the system bus, tests a private one.
//! NetworkManager is never started by this, and nothing is asked of it that it has not said
//! this user may do without a password.
//!
//! A connection is asked and answered at once; whether it worked shows later, on the object
//! that stands for it.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use gettextrs::gettext;
use glib::{
    Variant, VariantTy,
    variant::{ObjectPath, ToVariant},
};

use super::{
    AccessPoint, Ask, Cable, Details, Permissions, Saved, Security, Service, Shown, Wifi,
    enterprise::Form as Enterprise,
};
use crate::system_objects::{Objects, Properties, TIMEOUT_MS, Tree};

const NAME: &str = "org.freedesktop.NetworkManager";
const MANAGER: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const SAVED: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const WIRED: &str = "org.freedesktop.NetworkManager.Device.Wired";
const IP4: &str = "org.freedesktop.NetworkManager.IP4Config";
const IP6: &str = "org.freedesktop.NetworkManager.IP6Config";

/// NetworkManager on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

/// A connection asked for and accepted, until it is seen to work or to fail.
struct Awaited {
    /// The object that stands for it.
    active: String,
    /// The network's name, for the error.
    name: String,
    /// The connection saved for it just now, forgotten again if it does not come up.
    created: Option<String>,
    /// Whether the object was in the copy yet: the answer may come before it.
    seen: bool,
    /// What was typed for it just now.
    login: Login,
    /// Why the device failed meanwhile, if it said: NetworkManager's number.
    reason: Option<u32>,
}

/// NetworkManager's reason for a device that failed for want of the right secret.
const NO_SECRETS: u32 = 7;
/// NetworkManager's reason: the network was joined but gave no address.
const NO_ADDRESS: u32 = 5;

/// What was typed for a connection asked just now.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Login {
    #[default]
    Nothing,
    Password,
    /// A company network's login: a user, secrets and certificates.
    Company,
}

/// The Wi-Fi as an error sees it: switched on or not, and the access point in use.
type State = Option<(bool, Option<String>)>;

struct Inner {
    /// `None` without a system bus.
    objects: RefCell<Option<Objects>>,
    /// `None` until NetworkManager says what this user may do.
    permissions: RefCell<Option<Permissions>>,
    /// The saved connections, by path; `None` while one is being read, or if it is not of a
    /// Wi-Fi network.
    saved: RefCell<HashMap<String, Option<Saved>>>,
    awaited: RefCell<Option<Awaited>>,
    /// The active connections the objects hold now, and the ones that were held and are gone: an
    /// answer read after its connection came and went still knows it was there.
    actives: RefCell<HashSet<String>>,
    gone: RefCell<HashSet<String>>,
    /// Set from a connection asked for until NetworkManager answers: a click meanwhile asks
    /// nothing.
    calling: Cell<bool>,
    error: RefCell<Option<String>>,
    /// The Wi-Fi as last seen: an error is about the state it came in, and goes when that
    /// changes.
    last: RefCell<State>,
    /// How many times the permissions were asked: only the last answer counts, an older
    /// question may be answered, or given up, after a newer one.
    asked: Cell<u64>,
    /// Whether the service was there at the last change.
    present: Cell<bool>,
    told: RefCell<Option<Shown>>,
    changed: Box<dyn Fn(&Source)>,
}

impl Source {
    /// Starts following NetworkManager on the bus `connection` is on, calling `changed` each
    /// time what is shown changes.
    pub fn start(connection: Option<&gio::DBusConnection>, changed: impl Fn(&Source) + 'static) -> Self {
        let source = Self(Rc::new(Inner {
            objects: RefCell::default(),
            permissions: RefCell::default(),
            saved: RefCell::default(),
            awaited: RefCell::default(),
            actives: RefCell::default(),
            gone: RefCell::default(),
            calling: Cell::default(),
            error: RefCell::default(),
            last: RefCell::default(),
            asked: Cell::default(),
            present: Cell::default(),
            told: RefCell::default(),
            changed: Box::new(changed),
        }));
        // what a view made now shows: the service absent
        *source.0.told.borrow_mut() = Some(source.shown());
        if let Some(connection) = connection {
            let weak = Rc::downgrade(&source.0);
            let objects = Objects::start(connection, NAME, "/org/freedesktop", move || {
                if let Some(inner) = weak.upgrade() {
                    Source(inner).service_changed();
                }
            });
            // what this user may do changed: asked again
            let weak = Rc::downgrade(&source.0);
            objects.on_signal(NAME, "CheckPermissions", move || {
                if let Some(inner) = weak.upgrade() {
                    Source(inner).ask_permissions();
                }
            });
            *source.0.objects.borrow_mut() = Some(objects);
        }
        source
    }

    pub fn service(&self) -> Service {
        let objects = self.0.objects.borrow();
        let saved: Vec<Saved> = self.0.saved.borrow().values().flatten().cloned().collect();
        (objects.as_ref())
            .and_then(|objects| objects.with(|tree| service(tree, saved)))
            .unwrap_or(Service::Absent)
    }

    pub fn shown(&self) -> Shown {
        let permissions = *self.0.permissions.borrow();
        super::shown(&self.service(), permissions, self.0.error.borrow().as_deref())
    }

    /// Turns the Wi-Fi on or off, if that is free.
    pub fn switch(&self, on: bool) {
        if !super::switched(&self.service(), *self.0.permissions.borrow(), on) {
            return;
        }
        *self.0.error.borrow_mut() = None;
        // switched off on its way to a network: given up, not failed
        self.forget_awaited();
        let this = self.clone();
        self.with_objects(|objects| {
            objects.set(MANAGER, NAME, "WirelessEnabled", on.to_variant(), move |reply| {
                if let Err(error) = reply {
                    this.failed(error);
                }
            });
        });
        self.tell();
    }

    /// A click on the network of `ssid`: connects to it, or leaves it. Nothing while a
    /// connection asked for is not answered yet.
    pub fn click(&self, ssid: &[u8], secured: bool) {
        if self.0.calling.get() {
            return;
        }
        let ask = super::clicked(&self.service(), *self.0.permissions.borrow(), ssid, secured);
        // a password is asked in the row first, and `join` sends it: nothing changes here
        let Some(ask) = ask.filter(|ask| *ask != Ask::Password) else {
            return;
        };
        let Some(device) = self
            .with_objects(|objects| objects.with(wifi_device).flatten())
            .flatten()
        else {
            return;
        };
        *self.0.error.borrow_mut() = None;
        // leaving, or going to another network, gives up the one on its way: no failure
        self.forget_awaited();
        let name = super::name(ssid);
        let this = self.clone();
        let accepted = move |reply: Result<Variant, String>, created: bool| {
            this.accepted(reply, created, name, Login::Nothing)
        };
        let path = |path: &str| {
            ObjectPath::try_from(path.to_owned())
                .map(|path| path.to_variant())
                .ok()
        };
        let Some(device_path) = path(&device) else { return };
        self.with_objects(|objects| match ask {
            // the device's own, which also keeps it from connecting again by itself
            Ask::Disconnect => {
                let this = self.clone();
                objects.call(&device, DEVICE, "Disconnect", None, TIMEOUT_MS, move |reply| {
                    if let Err(error) = reply {
                        this.failed(error);
                    }
                });
            }
            Ask::Activate { connection, ap } => {
                let (Some(connection), Some(ap)) = (path(&connection), path(&ap)) else {
                    return;
                };
                let args = Variant::tuple_from_iter([connection, device_path, ap]);
                self.0.calling.set(true);
                objects.call(
                    MANAGER,
                    NAME,
                    "ActivateConnection",
                    Some(args),
                    TIMEOUT_MS,
                    move |reply| accepted(reply, false),
                );
            }
            Ask::Add { ap } => {
                let (Some(ap), Some(settings)) = (path(&ap), own_connection()) else {
                    return;
                };
                let args = Variant::tuple_from_iter([settings, device_path, ap]);
                let method = "AddAndActivateConnection";
                self.0.calling.set(true);
                objects.call(MANAGER, NAME, method, Some(args), TIMEOUT_MS, move |reply| {
                    accepted(reply, true)
                });
            }
            Ask::Password => {}
        });
        self.tell();
    }

    /// Joins the new network of `ssid` with `password`, typed just now: saved for this user,
    /// by NetworkManager, with the password. Through the same gates as a click; a password that
    /// cannot be one asks nothing. The password goes into the call and is kept nowhere here,
    /// and nothing NetworkManager says back about it is shown or printed.
    pub fn join(&self, ssid: &[u8], password: &str) {
        if self.0.calling.get() {
            return;
        }
        let Some(join) = super::joined(&self.service(), *self.0.permissions.borrow(), ssid) else {
            return;
        };
        if !super::acceptable(password, join.sae_only) {
            return;
        }
        let device = self
            .with_objects(|objects| objects.with(wifi_device).flatten())
            .flatten();
        let path = |path: &str| {
            ObjectPath::try_from(path.to_owned())
                .map(|path| path.to_variant())
                .ok()
        };
        let paths = device.and_then(|device| Some((path(&device)?, path(&join.ap)?)));
        let (Some((device, ap)), Some(mut settings)) = (paths, own_settings()) else {
            return;
        };
        // 0: NetworkManager itself keeps the password, there is nobody else in the session to
        settings.insert(
            "802-11-wireless-security".to_owned(),
            Properties::from([
                ("key-mgmt".to_owned(), join.key_mgmt.to_variant()),
                ("psk".to_owned(), password.to_variant()),
                ("psk-flags".to_owned(), 0u32.to_variant()),
            ]),
        );
        *self.0.error.borrow_mut() = None;
        self.forget_awaited();
        let args = Variant::tuple_from_iter([settings.to_variant(), device, ap]);
        let (this, name) = (self.clone(), super::name(ssid));
        self.0.calling.set(true);
        self.with_objects(|objects| {
            let method = "AddAndActivateConnection";
            objects.call(MANAGER, NAME, method, Some(args), TIMEOUT_MS, move |reply| {
                this.accepted(reply, true, name, Login::Password)
            });
        });
        self.tell();
    }

    /// Joins the new network of a company, `ssid`, with the login typed just now: saved for this
    /// user, by NetworkManager, with its secrets. The same gates and the same silence about them as
    /// [`Source::join`]; a form that cannot be sent asks nothing.
    pub fn join_enterprise(&self, ssid: &[u8], form: &Enterprise) {
        if self.0.calling.get() || !form.acceptable() {
            return;
        }
        let Some(ap) = super::joined_enterprise(&self.service(), *self.0.permissions.borrow(), ssid) else {
            return;
        };
        let device = self
            .with_objects(|objects| objects.with(wifi_device).flatten())
            .flatten();
        let path = |path: &str| {
            ObjectPath::try_from(path.to_owned())
                .map(|path| path.to_variant())
                .ok()
        };
        let paths = device.and_then(|device| Some((path(&device)?, path(&ap)?)));
        let (Some((device, ap)), Some(mut settings)) = (paths, own_settings()) else {
            return;
        };
        settings.extend(form.settings());
        *self.0.error.borrow_mut() = None;
        self.forget_awaited();
        let args = Variant::tuple_from_iter([settings.to_variant(), device, ap]);
        let (this, name) = (self.clone(), super::name(ssid));
        self.0.calling.set(true);
        self.with_objects(|objects| {
            let method = "AddAndActivateConnection";
            objects.call(MANAGER, NAME, method, Some(args), TIMEOUT_MS, move |reply| {
                this.accepted(reply, true, name, Login::Company)
            });
        });
        self.tell();
    }

    /// Joins the hidden network `name`, typed just now, with `password` if `security` has one:
    /// saved for this user, by NetworkManager, through no access point, as nothing in range
    /// names it. The same gates and the same silence about the password as [`Source::join`].
    pub fn join_hidden(&self, name: &str, security: Security, password: &str) {
        if self.0.calling.get() {
            return;
        }
        let permissions = *self.0.permissions.borrow();
        if !super::joins_hidden(&self.service(), permissions)
            || !super::hidden_acceptable(name, security, password)
        {
            return;
        }
        let device = self
            .with_objects(|objects| objects.with(wifi_device).flatten())
            .flatten();
        let path = |path: &str| {
            ObjectPath::try_from(path.to_owned())
                .map(|path| path.to_variant())
                .ok()
        };
        let (Some(device), Some(mut settings)) = (device.and_then(|device| path(&device)), own_settings())
        else {
            return;
        };
        let shown = super::name(name.as_bytes());
        if let Some(connection) = settings.get_mut("connection") {
            connection.insert("type".to_owned(), "802-11-wireless".to_variant());
            connection.insert("id".to_owned(), shown.to_variant());
        }
        settings.insert(
            "802-11-wireless".to_owned(),
            Properties::from([
                ("ssid".to_owned(), name.as_bytes().to_vec().to_variant()),
                ("mode".to_owned(), "infrastructure".to_variant()),
                ("hidden".to_owned(), true.to_variant()),
            ]),
        );
        if let Some(key_mgmt) = security.key_mgmt() {
            settings.insert(
                "802-11-wireless-security".to_owned(),
                Properties::from([
                    ("key-mgmt".to_owned(), key_mgmt.to_variant()),
                    ("psk".to_owned(), password.to_variant()),
                    ("psk-flags".to_owned(), 0u32.to_variant()),
                ]),
            );
        }
        *self.0.error.borrow_mut() = None;
        self.forget_awaited();
        let args = Variant::tuple_from_iter([settings.to_variant(), device, path("/").expect("a path")]);
        let (this, login) = (
            self.clone(),
            if security == Security::Open {
                Login::Nothing
            } else {
                Login::Password
            },
        );
        self.0.calling.set(true);
        self.with_objects(|objects| {
            let method = "AddAndActivateConnection";
            objects.call(MANAGER, NAME, method, Some(args), TIMEOUT_MS, move |reply| {
                this.accepted(reply, true, shown, login)
            });
        });
        self.tell();
    }

    /// Forgets the saved connection at `path`, if that is free for it.
    pub fn forget(&self, path: &str) {
        if !super::forgotten(&self.service(), *self.0.permissions.borrow(), path) {
            return;
        }
        *self.0.error.borrow_mut() = None;
        let this = self.clone();
        self.with_objects(|objects| {
            objects.call(path, SAVED, "Delete", None, TIMEOUT_MS, move |reply| {
                if let Err(error) = reply {
                    this.failed(error);
                }
            });
        });
    }

    /// NetworkManager's answer to a connection asked for: the object that stands for it and,
    /// with `created`, the connection saved for it.
    fn accepted(&self, reply: Result<Variant, String>, created: bool, name: String, login: Login) {
        self.0.calling.set(false);
        match reply {
            Ok(reply) => {
                let path = |index: usize| reply.try_child_value(index).and_then(|path| object_path(&path));
                let (created, active) = match created {
                    true => (path(0), path(1)),
                    false => (None, path(0)),
                };
                if let Some(active) = active {
                    let seen = self.0.gone.borrow().contains(&active);
                    *self.0.awaited.borrow_mut() = Some(Awaited {
                        active,
                        name,
                        created,
                        seen,
                        login,
                        reason: None,
                    });
                    self.service_changed();
                }
            }
            // the service's words may repeat what it was sent: not shown, not printed
            Err(_) if login != Login::Nothing => {
                // TRANSLATORS: NetworkManager refused to join a network with the password typed, {network} its name
                let text = gettext("O serviço de rede recusou a conexão a {network}");
                self.failed(text.replace("{network}", &name));
            }
            Err(error) => self.failed(error),
        }
    }

    /// Asks for a search of networks, as when the Ajustes rápidos open; a refusal is nothing to
    /// show, NetworkManager refuses one asked too soon after another.
    pub fn scan(&self) {
        if !super::scans(&self.service(), *self.0.permissions.borrow()) {
            return;
        }
        let Some(device) = self
            .with_objects(|objects| objects.with(wifi_device).flatten())
            .flatten()
        else {
            return;
        };
        let options = Variant::tuple_from_iter([HashMap::<String, Variant>::new().to_variant()]);
        self.with_objects(|objects| {
            objects.call(
                &device,
                WIRELESS,
                "RequestScan",
                Some(options),
                TIMEOUT_MS,
                |_| {},
            );
        });
    }

    fn with_objects<T>(&self, then: impl FnOnce(&Objects) -> T) -> Option<T> {
        self.0.objects.borrow().as_ref().map(then)
    }

    /// Tells the caller, if what is shown changed.
    fn tell(&self) {
        let shown = self.shown();
        if self.0.told.borrow().as_ref() != Some(&shown) {
            *self.0.told.borrow_mut() = Some(shown);
            (self.0.changed)(self);
        }
    }

    fn failed(&self, error: String) {
        eprintln!("{} {error}", gettext("Koema Shell: rede:"));
        *self.0.error.borrow_mut() = Some(error);
        self.tell();
    }

    /// The connection on its way is no longer waited for. One saved for it just now would stay
    /// saved for a network never joined, and there is no way here to forget it: it is deleted.
    fn forget_awaited(&self) {
        // asked anew: what went before is no business of the next answer
        self.0.gone.borrow_mut().clear();
        let awaited = self.0.awaited.borrow_mut().take();
        if let Some(created) = awaited.and_then(|awaited| awaited.created) {
            self.with_objects(|objects| objects.call(&created, SAVED, "Delete", None, TIMEOUT_MS, |_| {}));
        }
    }

    fn ask_permissions(&self) {
        let this = self.clone();
        let asked = self.0.asked.get() + 1;
        self.0.asked.set(asked);
        self.with_objects(|objects| {
            objects.call(MANAGER, NAME, "GetPermissions", None, TIMEOUT_MS, move |reply| {
                if this.0.asked.get() != asked {
                    return;
                }
                let answers = reply
                    .ok()
                    .and_then(|reply| reply.try_child_value(0))
                    .and_then(|answers| answers.get::<HashMap<String, String>>());
                // no answer, or nonsense: nothing is free
                let permissions =
                    answers.map(|answers| super::permissions(|action| answers.get(action).cloned()));
                *this.0.permissions.borrow_mut() = permissions;
                this.tell();
            });
        });
    }

    /// Reads the saved connection at `path`: its network's name, and whether it has a password.
    fn read_saved(&self, path: &str) {
        let (this, saved) = (self.clone(), path.to_owned());
        self.with_objects(|objects| {
            objects.call(path, SAVED, "GetSettings", None, TIMEOUT_MS, move |reply| {
                let settings = reply.ok().and_then(|reply| reply.try_child_value(0));
                let settings = settings.and_then(|settings| settings.get::<HashMap<String, Properties>>());
                let network = settings.and_then(|settings| {
                    let users = (settings.get("connection"))
                        .and_then(|connection| connection.get("permissions")?.get::<Vec<String>>())
                        .unwrap_or_default();
                    Some(Saved {
                        path: saved.clone(),
                        ssid: settings.get("802-11-wireless")?.get("ssid")?.get::<Vec<u8>>()?,
                        secured: settings.contains_key("802-11-wireless-security"),
                        own: own(&users),
                    })
                });
                // it may have been removed while it was read
                if let Some(kept) = this.0.saved.borrow_mut().get_mut(&saved) {
                    *kept = network;
                }
                this.tell();
            });
        });
    }

    fn service_changed(&self) {
        let read = self.with_objects(|objects| {
            objects.with(|tree| {
                let saved: Vec<String> = (tree.iter())
                    .filter(|(_, interfaces)| interfaces.contains_key(SAVED))
                    .map(|(path, _)| path.clone())
                    .collect();
                let mut awaited = self.0.awaited.borrow_mut();
                // why the device failed, while it says: 120 is failed
                let failed = wifi_device(tree)
                    .and_then(|device| {
                        tree.get(&device)?
                            .get(DEVICE)?
                            .get("StateReason")?
                            .get::<(u32, u32)>()
                    })
                    .filter(|(state, _)| *state == 120);
                let active = awaited.as_mut().map(|awaited| {
                    if let Some((_, reason)) = failed {
                        awaited.reason = Some(reason);
                    }
                    let object = tree.get(&awaited.active);
                    let state = object.and_then(|active| number(active.get(ACTIVE)?, "State"));
                    (object.is_some(), state)
                });
                let now: HashSet<String> = (tree.iter())
                    .filter(|(_, interfaces)| interfaces.contains_key(ACTIVE))
                    .map(|(path, _)| path.clone())
                    .collect();
                (saved, active, now)
            })
        });
        let (present, saved_now, active, now) = match read.flatten() {
            Some((saved, active, now)) => (true, saved, active, now),
            None => (false, Vec::new(), None, HashSet::new()),
        };
        // an active connection that was here and is not is gone: the answer that names it may
        // be read after it went, and must not wait for what already happened
        {
            let mut before = self.0.actives.borrow_mut();
            if present {
                self.0.gone.borrow_mut().extend(before.difference(&now).cloned());
            } else {
                // a service that comes again numbers anew
                self.0.gone.borrow_mut().clear();
            }
            *before = now;
        }

        // the service came: what this user may do is asked; it went: nothing is known
        if self.0.present.replace(present) != present {
            *self.0.permissions.borrow_mut() = None;
            if present {
                self.ask_permissions();
            } else {
                *self.0.awaited.borrow_mut() = None;
                self.0.calling.set(false);
            }
        }
        // an error goes when the Wi-Fi is switched, when a network comes into use or is left,
        // and with the service
        let state: State = match self.service() {
            Service::Present {
                wifi: Wifi::On { active, .. },
                ..
            } => Some((true, active)),
            Service::Present { .. } => Some((false, None)),
            Service::Absent => None,
        };
        if self.0.last.replace(state.clone()) != state {
            *self.0.error.borrow_mut() = None;
        }
        // a saved connection that came is read, one that went is forgotten
        // shortcut: one whose network name is edited meanwhile is matched by the old name until it is saved anew; follow its Updated signal if the Painel de Configurações ever edits them
        let new: Vec<String> = {
            let mut saved = self.0.saved.borrow_mut();
            saved.retain(|path, _| saved_now.contains(path));
            let new: Vec<String> = (saved_now.into_iter())
                .filter(|path| !saved.contains_key(path))
                .collect();
            for path in &new {
                saved.insert(path.clone(), None);
            }
            new
        };
        for path in new {
            self.read_saved(&path);
        }
        // the connection asked for: up, or gone without having been
        if let Some((there, state)) = active {
            let over = {
                let mut awaited = self.0.awaited.borrow_mut();
                let waiting = awaited.as_mut().expect("read above");
                waiting.seen |= there;
                // 2: activated; 3 and 4: on its way out
                match (there, state, waiting.seen) {
                    (true, Some(2), _) => Some(true),
                    (true, Some(3 | 4), _) | (false, _, true) => Some(false),
                    _ => None,
                }
            };
            match over {
                Some(true) => *self.0.awaited.borrow_mut() = None,
                Some(false) => {
                    let (name, login, reason) = (self.0.awaited.borrow().as_ref())
                        .map(|awaited| (awaited.name.clone(), awaited.login, awaited.reason))
                        .unwrap_or_default();
                    self.forget_awaited();
                    let text = match (login, reason) {
                        // TRANSLATORS: the Wi-Fi network was joined but gave this machine no address, {network} its name
                        (_, Some(NO_ADDRESS)) => {
                            gettext("Conectou a {network}, mas a rede não deu um endereço")
                        }
                        // TRANSLATORS: a company's network did not take the login typed; a refused server certificate looks the same, {network} its name
                        (Login::Company, _) => gettext(
                            "Não foi possível entrar em {network}: confira o usuário, a senha e o certificado",
                        ),
                        // TRANSLATORS: the Wi-Fi's password was not the right one, {network} the network's name
                        (Login::Password, Some(NO_SECRETS)) => gettext("A senha de {network} não serviu"),
                        // TRANSLATORS: a network joined with a password typed just now did not connect, for a reason not told
                        (Login::Password, _) => {
                            gettext("Não foi possível conectar a {network}. A senha pode estar errada")
                        }
                        // TRANSLATORS: the Wi-Fi could not connect, {network} the network's name
                        (Login::Nothing, _) => gettext("Não foi possível conectar a {network}"),
                    };
                    let text = text.replace("{network}", &name);
                    eprintln!("{} {text}", gettext("Koema Shell: rede:"));
                    *self.0.error.borrow_mut() = Some(text);
                }
                None => {}
            }
        }
        self.tell();
    }
}

/// The settings of a new connection that only this user may use, as a value to send.
fn own_connection() -> Option<Variant> {
    Some(own_settings()?.to_variant())
}

/// The settings of a new connection that only this user may use: one that every user may use
/// asks an administrator's password. `None` for a user whose name cannot be written there.
fn own_settings() -> Option<HashMap<String, Properties>> {
    let user = glib::user_name().to_str()?.to_owned();
    if user.is_empty() || user.contains(':') {
        return None;
    }
    let connection = Properties::from([(
        "permissions".to_owned(),
        vec![format!("user:{user}:")].to_variant(),
    )]);
    Some(HashMap::from([("connection".to_owned(), connection)]))
}

/// Whether `permissions` of a connection name this user and nobody else, which is what makes
/// NetworkManager ask `settings.modify.own` of it.
fn own(permissions: &[String]) -> bool {
    let user = glib::user_name();
    matches!(permissions, [only] if user.to_str().is_some_and(|user| only.starts_with(&format!("user:{user}"))))
}

fn object_path(value: &Variant) -> Option<String> {
    (value.type_() == VariantTy::OBJECT_PATH)
        .then(|| value.str().map(str::to_owned))
        .flatten()
        .filter(|path| path != "/")
}

fn number(properties: &Properties, name: &str) -> Option<u32> {
    properties.get(name)?.get::<u32>()
}

fn flag(properties: &Properties, name: &str) -> bool {
    properties.get(name).and_then(|value| value.get::<bool>()) == Some(true)
}

fn path_of(properties: &Properties, name: &str) -> Option<String> {
    object_path(properties.get(name)?)
}

/// The first Wi-Fi device, by path.
// shortcut: a second Wi-Fi device is ignored; choose one in the Painel de Configurações if a machine with two ever matters
fn wifi_device(tree: &Tree) -> Option<String> {
    // the one NetworkManager manages: another radio may be left to hostapd or to another program
    (tree.iter())
        .filter_map(|(path, interfaces)| Some((path, interfaces.get(DEVICE)?)))
        .filter(|(_, device)| number(device, "DeviceType") == Some(2))
        .min_by_key(|(path, device)| (!flag(device, "Managed"), path.as_str()))
        .map(|(path, _)| path.clone())
}

/// What NetworkManager's objects say; a missing or mistyped property is left empty or false.
fn service(tree: &Tree, saved: Vec<Saved>) -> Service {
    let manager = tree.get(MANAGER).and_then(|manager| manager.get(NAME));
    let text = |name: &str| manager.and_then(|manager| manager.get(name)?.get::<String>());
    let enabled = |name: &str| manager.is_some_and(|manager| flag(manager, name));
    let primary = super::primary(&text("PrimaryConnectionType").unwrap_or_default());
    let wifi = match wifi_device(tree) {
        None => Wifi::NoDevice,
        Some(_) if !enabled("WirelessHardwareEnabled") => Wifi::Off { blocked: true },
        Some(_) if !enabled("WirelessEnabled") => Wifi::Off { blocked: false },
        Some(device) => {
            let object = &tree[&device];
            let wireless = object.get(WIRELESS);
            let listed = wireless
                .and_then(|wireless| wireless.get("AccessPoints"))
                .filter(|aps| aps.type_().is_array())
                .map(|aps| aps.iter().filter_map(|ap| object_path(&ap)).collect::<Vec<_>>())
                .unwrap_or_default();
            let aps = (listed.iter())
                .filter_map(|path| Some((path, tree.get(path)?.get(AP)?)))
                .map(|(path, ap)| {
                    let flags = |name: &str| number(ap, name).unwrap_or(0);
                    let (secured, personal, sae_only) =
                        super::protection(flags("Flags"), flags("WpaFlags"), flags("RsnFlags"));
                    AccessPoint {
                        path: path.clone(),
                        ssid: ap
                            .get("Ssid")
                            .and_then(|ssid| ssid.get::<Vec<u8>>())
                            .unwrap_or_default(),
                        strength: ap.get("Strength").and_then(|s| s.get::<u8>()).unwrap_or_default(),
                        secured,
                        personal,
                        sae_only,
                        enterprise: super::enterprise(flags("WpaFlags"), flags("RsnFlags")),
                    }
                })
                .collect();
            // the device may name its access point from the start of a connection, so that
            // alone does not say the network is in use: the device's state does. 100 is up; 40
            // to 90 are the steps on the way.
            let general = object.get(DEVICE);
            let state = general.and_then(|device| number(device, "State"));
            let current = wireless.and_then(|wireless| path_of(wireless, "ActiveAccessPoint"));
            // the access point the connection was asked through; one NetworkManager started by
            // itself may name none
            let asked_through = general
                .and_then(|device| path_of(device, "ActiveConnection"))
                .and_then(|path| path_of(tree.get(&path)?.get(ACTIVE)?, "SpecificObject"));
            let (active, connecting) = match state {
                Some(100) => (current, None),
                Some(40..=90) => (None, asked_through.or(current)),
                _ => (None, None),
            };
            Wifi::On {
                aps,
                active,
                connecting,
            }
        }
    };
    let wifi_details = match &wifi {
        Wifi::On { active: Some(_), .. } => {
            wifi_device(tree).and_then(|device| details(tree, tree.get(&device)?.get(DEVICE)?))
        }
        _ => None,
    };
    Service::Present {
        wifi,
        primary,
        saved,
        cable: cable(tree),
        wifi_details,
    }
}

/// The wired device: the first with a cable plugged in, or else the first.
fn cable(tree: &Tree) -> Cable {
    let plugged = |interfaces: &HashMap<String, Properties>| {
        interfaces.get(WIRED).is_some_and(|wired| flag(wired, "Carrier"))
    };
    let device = (tree.iter())
        .filter(|(_, interfaces)| {
            interfaces
                .get(DEVICE)
                .and_then(|device| number(device, "DeviceType"))
                == Some(1)
        })
        .min_by_key(|(path, interfaces)| (!plugged(interfaces), path.as_str()));
    let Some((_, interfaces)) = device else {
        return Cable::NoDevice;
    };
    if !plugged(interfaces) {
        return Cable::Unplugged;
    }
    let general = interfaces.get(DEVICE);
    // 100 is up
    let up = general.and_then(|device| number(device, "State")) == Some(100);
    Cable::Plugged {
        up,
        details: general.filter(|_| up).and_then(|device| details(tree, device)),
    }
}

/// The `key` of one dictionary of a list of them, as `T`.
fn entry_field<T: glib::variant::FromVariant>(entry: &Variant, key: &str) -> Option<T> {
    entry.get::<Properties>()?.get(key)?.get::<T>()
}

/// What the IP configurations of `device` say, as text cut short; nothing if they say nothing.
fn details(tree: &Tree, device: &Properties) -> Option<Details> {
    let config = |property: &str, interface: &str| {
        path_of(device, property).and_then(|path| tree.get(&path)?.get(interface))
    };
    let (v4, v6) = (config("Ip4Config", IP4), config("Ip6Config", IP6));
    let addresses = |config: Option<&Properties>| -> Vec<String> {
        let list = config.and_then(|config| config.get("AddressData"));
        (list.into_iter().flat_map(|list| list.iter()))
            .filter_map(|entry| {
                let address = entry_field::<String>(&entry, "address")?;
                let prefix = entry_field::<u32>(&entry, "prefix")?;
                Some(crate::notifications::cut(
                    &format!("{address}/{prefix}"),
                    super::MAX_VALUE,
                ))
            })
            .collect()
    };
    let gateway = [v4, v6]
        .into_iter()
        .flatten()
        .filter_map(|config| config.get("Gateway")?.get::<String>())
        .filter(|gateway| !gateway.is_empty())
        .map(|gateway| crate::notifications::cut(&gateway, super::MAX_VALUE));
    // IPv4 names its servers in a list of dictionaries; IPv6 in a list of 16 bytes each
    let dns4 = (v4.and_then(|config| config.get("NameserverData")).into_iter())
        .flat_map(|list| list.iter())
        .filter_map(|entry| entry_field::<String>(&entry, "address"));
    let dns6 = (v6.and_then(|config| config.get("Nameservers")).into_iter())
        .flat_map(|list| list.iter())
        .filter_map(|entry| {
            Some(std::net::Ipv6Addr::from(<[u8; 16]>::try_from(entry.get::<Vec<u8>>()?).ok()?).to_string())
        });
    let details = Details {
        ipv4: addresses(v4),
        ipv6: addresses(v6),
        gateway: gateway.collect(),
        dns: dns4
            .chain(dns6)
            .map(|dns| crate::notifications::cut(&dns, super::MAX_VALUE))
            .collect(),
    };
    (details != Details::default()).then_some(details)
}
