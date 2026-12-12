//! The Bluetooth's real source: BlueZ on the system bus, through the copy of its objects that
//! [`crate::system_objects`] keeps. The first adapter and the devices paired with it.
//!
//! The bus is the caller's, and so is the path of the kernel's rfkill device: the shell passes
//! the system bus and `/dev/rfkill`, tests a private bus and a file of their own. BlueZ is never
//! started by this: a machine without it shows the service absent.

use std::{cell::RefCell, io::Write, path::PathBuf, rc::Rc};

use gettextrs::gettext;
use glib::variant::ToVariant;

use super::{
    Ask, Asked, Asking, Device, Failed, Found, NearbyShown, Power, Question, Service, Shown, Switch, agent,
};
use crate::system_objects::{Objects, Properties, TIMEOUT_MS, Tree};

const NAME: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const AGENT_MANAGER: &str = "org.bluez.AgentManager1";
const BLUEZ_PATH: &str = "/org/bluez";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// How long a pairing has: the user types on the device, or on this computer.
const PAIR_TIMEOUT_MS: i32 = 90_000;
/// How long the program ending waits for BlueZ to take back what the page asked.
const LEAVE_TIMEOUT_MS: i32 = 1000;
/// How long a device has to connect: it may be far, or off.
const CONNECT_TIMEOUT_MS: i32 = 30_000;

/// BlueZ on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    /// `None` without a system bus.
    objects: RefCell<Option<Objects>>,
    rfkill: PathBuf,
    asked: RefCell<Asked>,
    /// The radio as last seen, `None` without an adapter: an error is about the state it was
    /// shown in, and goes when that changes.
    last: std::cell::Cell<Option<super::Power>>,
    /// When the block was lifted, until BlueZ says the radio is free, to turn it on then.
    turn_on_when_free: std::cell::Cell<Option<std::time::Instant>>,
    /// What was last told, to tell only of what is shown changing: BlueZ announces much that
    /// is not (a device's signal strength, its battery).
    told: RefCell<Option<Told>>,
    changed: Box<dyn Fn(&Source)>,
    connection: Option<gio::DBusConnection>,
    /// Whether the Bluetooth page of the Painel is shown.
    attended: std::cell::Cell<bool>,
    /// What the shown page has asked BlueZ for: the agent, the discovery, the visibility.
    session: RefCell<Option<Session>>,
    /// The found devices asked to pair and not answered yet, by path.
    pairing: RefCell<Vec<String>>,
    /// The devices whose pairing the user refused: BlueZ then fails it as it likes (a real
    /// BlueZ 5.88 says AuthenticationFailed), and the page says it was cancelled.
    refused: RefCell<Vec<String>>,
    /// What the agent was asked and the user has not answered.
    asking: RefCell<Option<Pending>>,
}

/// What is shown, and so what is told when it changes.
type Told = (Shown, Vec<NearbyShown>, Option<Asking>);

/// What the page asks of BlueZ while it is shown, and gives back when it is not.
struct Session {
    adapter: String,
    /// Whether the adapter was visible to other devices before the page asked it to be.
    discoverable_before: bool,
    /// Whether BlueZ still has the agent: a `Release` or a refusal says it does not.
    registered: bool,
    export: gio::RegistrationId,
    /// A `Discoverable true` asked and not answered yet, or refused.
    showing: bool,
}

/// A question of the agent: the call waits for the user's answer, if it has one.
struct Pending {
    asking: Asking,
    invocation: Option<gio::DBusMethodInvocation>,
}

/// How a session ends: with BlueZ gone there is nobody to tell, and the program ending cannot
/// wait for the main loop.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Talk {
    No,
    Later,
    Now,
}

impl Source {
    /// Starts following BlueZ on the bus `connection` is on, calling `changed` each time what
    /// is shown changes. `rfkill`: the device that lifts the system's block of the radio.
    pub fn start(
        connection: Option<&gio::DBusConnection>,
        rfkill: PathBuf,
        changed: impl Fn(&Source) + 'static,
    ) -> Self {
        let source = Self(Rc::new(Inner {
            objects: RefCell::default(),
            rfkill,
            asked: RefCell::default(),
            last: Default::default(),
            turn_on_when_free: Default::default(),
            told: RefCell::default(),
            changed: Box::new(changed),
            connection: connection.cloned(),
            attended: Default::default(),
            session: RefCell::default(),
            pairing: RefCell::default(),
            refused: RefCell::default(),
            asking: RefCell::default(),
        }));
        // what a view made now shows: the service absent
        *source.0.told.borrow_mut() = Some(source.told());
        if let Some(connection) = connection {
            let weak = Rc::downgrade(&source.0);
            let objects = Objects::start(connection, NAME, "/", move || {
                if let Some(inner) = weak.upgrade() {
                    Source(inner).service_changed();
                }
            });
            *source.0.objects.borrow_mut() = Some(objects);
        }
        source
    }

    pub fn service(&self) -> Service {
        let objects = self.0.objects.borrow();
        (objects.as_ref())
            .and_then(|objects| objects.with(service))
            .unwrap_or(Service::Absent)
    }

    pub fn shown(&self) -> Shown {
        super::shown(&self.service(), &self.0.asked.borrow())
    }

    /// Turns the Bluetooth on or off; a radio the system blocks is unblocked first.
    pub fn switch(&self, on: bool) {
        let Some(switch) = super::switched(&self.service(), on) else {
            return;
        };
        self.0.turn_on_when_free.set(None);
        self.0.asked.borrow_mut().error = None;
        match switch {
            Switch::Power(on) => self.set_powered(on),
            Switch::Unblock => {
                let written = (std::fs::OpenOptions::new().write(true).open(&self.0.rfkill))
                    .and_then(|mut rfkill| rfkill.write_all(&super::UNBLOCK));
                match written {
                    Ok(()) => self.0.turn_on_when_free.set(Some(std::time::Instant::now())),
                    Err(error) => {
                        // TRANSLATORS: the Bluetooth's block could not be lifted; {error} is the system's reason
                        let text = gettext("Não foi possível desbloquear o Bluetooth: {error}");
                        let error = error.to_string();
                        self.failed(&error, text.replace("{error}", &error));
                    }
                }
            }
        }
        self.tell();
    }

    /// A click on the device at `path`: connects it, or disconnects it.
    pub fn click(&self, path: &str) {
        let Some(ask) = super::clicked(&self.service(), &self.0.asked.borrow(), path) else {
            return;
        };
        let objects = self.0.objects.borrow();
        let Some(objects) = objects.as_ref() else { return };
        {
            let mut asked = self.0.asked.borrow_mut();
            asked.trying.push(path.to_owned());
            asked.error = None;
        }
        let (method, failed) = match ask {
            Ask::Connect => ("Connect", Failed::Connect),
            Ask::Disconnect => ("Disconnect", Failed::Disconnect),
        };
        let name = self.device_name(path);
        let (this, device) = (self.clone(), path.to_owned());
        objects.call(path, DEVICE, method, None, CONNECT_TIMEOUT_MS, move |reply| {
            this.0
                .asked
                .borrow_mut()
                .trying
                .retain(|trying| *trying != device);
            match reply {
                Ok(_) => this.tell(),
                Err(error) => this.failed(&error, super::failure(failed, &name, &error)),
            }
        });
        self.tell();
    }

    /// Forgets the paired device at `path`: BlueZ removes it, and the list follows.
    pub fn forget(&self, path: &str) {
        if !super::forgotten(&self.service(), path) {
            return;
        }
        let objects = self.0.objects.borrow();
        let adapter = (objects.as_ref()).and_then(|objects| objects.with(adapter).flatten());
        let (Some(objects), Some((adapter, _))) = (objects.as_ref(), adapter) else {
            return;
        };
        let Ok(device) = glib::variant::ObjectPath::try_from(path.to_owned()) else {
            return;
        };
        self.0.asked.borrow_mut().error = None;
        let (this, name) = (self.clone(), self.device_name(path));
        let args = glib::Variant::tuple_from_iter([device.to_variant()]);
        objects.call(
            &adapter,
            ADAPTER,
            "RemoveDevice",
            Some(args),
            CONNECT_TIMEOUT_MS,
            move |reply| {
                if let Err(error) = reply {
                    this.failed(&error, super::failure(Failed::Forget, &name, &error));
                }
            },
        );
        self.tell();
    }

    fn set_powered(&self, on: bool) {
        let objects = self.0.objects.borrow();
        let path = objects
            .as_ref()
            .and_then(|objects| objects.with(adapter).flatten());
        let (Some(objects), Some((path, _))) = (objects.as_ref(), path) else {
            return;
        };
        let this = self.clone();
        let failed = if on { Failed::PowerOn } else { Failed::PowerOff };
        objects.set(&path, ADAPTER, "Powered", on.to_variant(), move |reply| {
            if let Err(error) = reply {
                this.failed(&error, super::failure(failed, "", &error));
            }
        });
    }

    /// Tells the caller, if what is shown changed.
    fn tell(&self) {
        let told = self.told();
        if self.0.told.borrow().as_ref() != Some(&told) {
            *self.0.told.borrow_mut() = Some(told);
            (self.0.changed)(self);
        }
    }

    fn told(&self) -> Told {
        (self.shown(), self.nearby(), self.asking())
    }

    /// `error` in the log, as BlueZ said it; `shown` on the page, in plain words.
    fn failed(&self, error: &str, shown: String) {
        eprintln!("{} {error}", gettext("Koema Shell: Bluetooth:"));
        self.0.asked.borrow_mut().error = Some(shown);
        self.tell();
    }

    /// The name of the paired device at `path`, for what is said of it.
    fn device_name(&self, path: &str) -> String {
        match self.service() {
            Service::Adapter { devices, .. } => (devices.into_iter())
                .find(|device| device.path == path)
                .map(|device| device.name)
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn service_changed(&self) {
        let service = self.service();
        let power = match &service {
            Service::Adapter { power, .. } => Some(*power),
            _ => None,
        };
        if self.0.last.replace(power) != power {
            self.0.asked.borrow_mut().error = None;
        }
        // what was being tried on a device that went is over
        if let Service::Adapter { devices, .. } = &service {
            let listed = |path: &String| devices.iter().any(|device| device.path == *path);
            self.0.asked.borrow_mut().trying.retain(listed);
        } else {
            self.0.asked.borrow_mut().trying.clear();
        }
        self.sync(&service, Talk::Later);
        self.keep_visible();
        if let Some(lifted) = self.0.turn_on_when_free.get() {
            match super::switched(&service, true) {
                Some(Switch::Power(true)) => {
                    self.0.turn_on_when_free.set(None);
                    if super::turned_on_after(lifted.elapsed()) {
                        self.set_powered(true);
                    }
                }
                // still blocked: wait
                Some(Switch::Unblock) => {}
                // on by itself, or gone
                _ => self.0.turn_on_when_free.set(None),
            }
        }
        self.tell();
    }
}

impl Source {
    /// The Bluetooth page is shown: while the radio is on, the agent is registered, the adapter
    /// looks for devices and is visible to the other ones.
    pub fn attend(&self) {
        self.0.attended.set(true);
        self.sync(&self.service(), Talk::Later);
        self.tell();
    }

    /// The page is not shown any more: what [`attend`](Self::attend) asked is given back.
    pub fn leave(&self) {
        self.0.attended.set(false);
        self.sync(&self.service(), Talk::Later);
        self.tell();
    }

    /// [`leave`](Self::leave) for the program ending: BlueZ is asked and waited for.
    pub fn leave_now(&self) {
        self.0.attended.set(false);
        self.sync(&self.service(), Talk::Now);
    }

    /// The devices found, not paired, to list: nothing while the page is not asking BlueZ to look.
    pub fn nearby(&self) -> Vec<NearbyShown> {
        if self.0.session.borrow().is_none() {
            return Vec::new();
        }
        let found = (self.0.objects.borrow().as_ref()).and_then(|objects| objects.with(found));
        super::nearby(&found.unwrap_or_default(), &self.0.pairing.borrow())
    }

    /// What the agent asks the user now.
    pub fn asking(&self) -> Option<Asking> {
        self.0
            .asking
            .borrow()
            .as_ref()
            .map(|pending| pending.asking.clone())
    }

    /// Whether the agent is registered with BlueZ and the adapter looking, for the tests.
    pub fn attending(&self) -> bool {
        self.0.session.borrow().is_some()
    }

    /// A click on the found device at `path`: pairs it, then trusts it and connects it.
    pub fn pair(&self, path: &str) {
        let objects = self.0.objects.borrow();
        let Some(objects) = objects.as_ref() else { return };
        let found = objects.with(found).unwrap_or_default();
        if self.0.session.borrow().is_none() || !super::pairable(&found, &self.0.pairing.borrow(), path) {
            return;
        }
        self.0.pairing.borrow_mut().push(path.to_owned());
        self.0.asked.borrow_mut().error = None;
        let (this, device) = (self.clone(), path.to_owned());
        objects.call_named(path, DEVICE, "Pair", None, PAIR_TIMEOUT_MS, move |reply| {
            this.0.pairing.borrow_mut().retain(|pairing| *pairing != device);
            let refused = this.0.refused.borrow().contains(&device);
            this.0.refused.borrow_mut().retain(|refused| *refused != device);
            // a pairing that ended because the page did is not news
            let attended = this.0.session.borrow().is_some();
            match reply {
                Ok(_) => this.trust_and_connect(&device),
                Err((name, message)) if attended => {
                    eprintln!("{} {name} {message}", gettext("Koema Shell: Bluetooth:"));
                    let name = if refused {
                        "org.bluez.Error.Canceled"
                    } else {
                        name.as_str()
                    };
                    this.0.asked.borrow_mut().error = Some(super::pairing_failure(name));
                }
                Err(_) => {}
            }
            // whatever it asked of the user is over with it
            if (this.0.asking.borrow().as_ref()).is_some_and(|pending| pending.asking.path == device) {
                this.close_asking(None);
            }
            this.tell();
        });
        self.tell();
    }

    /// Parear, in the question: a confirmation or an authorization is given.
    pub fn confirm(&self) {
        let mut asking = self.0.asking.borrow_mut();
        let confirmed = matches!(
            asking.as_ref().map(|pending| &pending.asking.question),
            Some(Question::Confirm(_) | Question::Authorize)
        );
        if confirmed && let Some(invocation) = asking.take().and_then(|pending| pending.invocation) {
            invocation.return_value(None);
        }
        drop(asking);
        self.tell();
    }

    /// Cancelar, in the question: what BlueZ asked is refused; a code that was only shown ends
    /// the pairing that showed it.
    pub fn refuse(&self) {
        let asked = (self.0.asking.borrow().as_ref()).map(|pending| pending.asking.path.clone());
        if let Some(path) = asked.filter(|path| self.0.pairing.borrow().contains(path)) {
            self.0.refused.borrow_mut().push(path);
        }
        self.close_asking(Some("org.bluez.Error.Rejected"));
        self.tell();
    }

    /// The PIN or the passkey the user typed, for the question that asks it. `false`, and the
    /// question left open, for what cannot be sent.
    pub fn type_in(&self, typed: &str) -> bool {
        let mut asking = self.0.asking.borrow_mut();
        let reply = match asking.as_ref().map(|pending| &pending.asking.question) {
            Some(Question::Pin) if super::pin_acceptable(typed) => typed.to_variant(),
            Some(Question::Passkey) => match super::passkey(typed) {
                Some(passkey) => passkey.to_variant(),
                None => return false,
            },
            _ => return false,
        };
        if let Some(invocation) = asking.take().and_then(|pending| pending.invocation) {
            invocation.return_value(Some(&glib::Variant::tuple_from_iter([reply])));
        }
        drop(asking);
        self.tell();
        true
    }

    /// Ends what the agent was asked: `error` is the answer BlueZ gets to a question that waits,
    /// `None` for BlueZ having ended it itself. A code only shown is gone, and with the user's
    /// refusal so is the pairing that showed it.
    fn close_asking(&self, error: Option<&str>) {
        let Some(pending) = self.0.asking.borrow_mut().take() else {
            return;
        };
        match pending.invocation {
            Some(invocation) => {
                invocation.return_dbus_error(error.unwrap_or("org.bluez.Error.Canceled"), "");
            }
            None if error.is_some() => self.cancel_pairing(&pending.asking.path),
            None => {}
        }
    }

    fn cancel_pairing(&self, path: &str) {
        if let Some(objects) = self.0.objects.borrow().as_ref() {
            objects.call(path, DEVICE, "CancelPairing", None, CONNECT_TIMEOUT_MS, |_| {});
        }
    }

    /// The new device is trusted, so that it connects by itself next time, and connected.
    fn trust_and_connect(&self, path: &str) {
        let objects = self.0.objects.borrow();
        let Some(objects) = objects.as_ref() else { return };
        self.0.asked.borrow_mut().trying.push(path.to_owned());
        let (this, device) = (self.clone(), path.to_owned());
        let connect = objects.clone();
        // trusted whether it was asked or not: the connection does not wait for it
        objects.set(path, DEVICE, "Trusted", true.to_variant(), move |_| {
            let path = device.clone();
            connect.call(&path, DEVICE, "Connect", None, CONNECT_TIMEOUT_MS, move |reply| {
                this.0
                    .asked
                    .borrow_mut()
                    .trying
                    .retain(|trying| *trying != device);
                if reply.is_err() {
                    // TRANSLATORS: the device paired, and connecting it did not work
                    let text =
                        gettext("Pareado, mas não foi possível conectar agora. Tente Conectar na lista.");
                    this.0.asked.borrow_mut().error = Some(text);
                }
                this.tell();
            });
        });
    }

    /// Starts or ends the session to match the page: the radio on, and the page shown.
    fn sync(&self, service: &Service, talk: Talk) {
        let on = matches!(service, Service::Adapter { power: Power::On, .. });
        let has = self.0.session.borrow().is_some();
        if self.0.attended.get() && on && !has {
            self.start_session();
        } else if has && !(self.0.attended.get() && on) {
            let gone = matches!(service, Service::Absent | Service::NoAdapter);
            self.stop_session(if gone { Talk::No } else { talk });
        }
    }

    fn start_session(&self) {
        let objects = self.0.objects.borrow();
        let (Some(objects), Some(connection)) = (objects.as_ref(), self.0.connection.as_ref()) else {
            return;
        };
        let Some((adapter, properties)) = objects.with(adapter).flatten() else {
            return;
        };
        let this = self.clone();
        let export = agent::export(connection, move |method, args, invocation| {
            this.agent_called(method, &args, invocation);
        });
        let export = match export {
            Ok(export) => export,
            Err(error) => {
                eprintln!("{} {error}", gettext("Koema Shell: Bluetooth:"));
                return;
            }
        };
        let discoverable_before = flag(&properties, "Discoverable");
        *self.0.session.borrow_mut() = Some(Session {
            adapter: adapter.clone(),
            discoverable_before,
            registered: true,
            export,
            showing: !discoverable_before,
        });
        let agent_path = glib::variant::ObjectPath::try_from(agent::PATH.to_owned()).expect("an object path");
        let register =
            glib::Variant::tuple_from_iter([agent_path.to_variant(), "KeyboardDisplay".to_variant()]);
        let default = glib::Variant::tuple_from_iter([agent_path.to_variant()]);
        let (this, manager) = (self.clone(), objects.clone());
        objects.call(
            BLUEZ_PATH,
            AGENT_MANAGER,
            "RegisterAgent",
            Some(register),
            TIMEOUT_MS,
            move |reply| {
                if let Err(error) = reply {
                    log(&error);
                    if let Some(session) = this.0.session.borrow_mut().as_mut() {
                        session.registered = false;
                    }
                    return;
                }
                manager.call(
                    BLUEZ_PATH,
                    AGENT_MANAGER,
                    "RequestDefaultAgent",
                    Some(default),
                    TIMEOUT_MS,
                    |reply| {
                        if let Err(error) = reply {
                            log(&error);
                        }
                    },
                );
            },
        );
        if !discoverable_before {
            self.show(objects, &adapter);
        }
        objects.call(&adapter, ADAPTER, "StartDiscovery", None, TIMEOUT_MS, |reply| {
            if let Err(error) = reply {
                log(&error);
            }
        });
    }

    /// Makes the adapter visible to other devices. BlueZ hides it again after its
    /// `DiscoverableTimeout` (180 s by default), which is kept: while the page is shown it is
    /// made visible again each time ([`Source::keep_visible`]), and a Painel that ends without
    /// giving it back leaves it visible for 3 minutes at most.
    fn show(&self, objects: &Objects, adapter: &str) {
        let this = self.clone();
        objects.set(
            adapter,
            ADAPTER,
            "Discoverable",
            true.to_variant(),
            move |reply| match reply {
                Ok(_) => {
                    if let Some(session) = this.0.session.borrow_mut().as_mut() {
                        session.showing = false;
                    }
                }
                // refused: not asked again while the page is shown, or each device found would ask
                Err(error) => log(&error),
            },
        );
    }

    /// Visible again when BlueZ's timeout hid the adapter while the page is shown.
    fn keep_visible(&self) {
        let objects = self.0.objects.borrow();
        let Some(objects) = objects.as_ref() else { return };
        let hidden = (objects.with(adapter).flatten())
            .map(|(path, properties)| (path, !flag(&properties, "Discoverable")));
        let mut session = self.0.session.borrow_mut();
        let Some(session) = session
            .as_mut()
            .filter(|session| !session.discoverable_before && !session.showing)
        else {
            return;
        };
        if let Some((path, true)) = hidden.filter(|(path, _)| *path == session.adapter) {
            session.showing = true;
            self.show(objects, &path);
        }
    }

    fn stop_session(&self, talk: Talk) {
        let Some(session) = self.0.session.borrow_mut().take() else {
            return;
        };
        // whatever waits for the user is answered, once
        self.close_asking(Some("org.bluez.Error.Rejected"));
        let pairing = std::mem::take(&mut *self.0.pairing.borrow_mut());
        if talk != Talk::No
            && let Some(objects) = self.0.objects.borrow().as_ref()
        {
            let send = |path: &str, interface: &str, method: &str, args: Option<glib::Variant>| {
                if talk == Talk::Now {
                    objects.call_blocking(path, interface, method, args, LEAVE_TIMEOUT_MS);
                } else {
                    objects.call(path, interface, method, args, TIMEOUT_MS, |_| {});
                }
            };
            for path in &pairing {
                send(path, DEVICE, "CancelPairing", None);
            }
            send(&session.adapter, ADAPTER, "StopDiscovery", None);
            if !session.discoverable_before {
                let args = glib::Variant::tuple_from_iter([
                    ADAPTER.to_variant(),
                    "Discoverable".to_variant(),
                    false.to_variant().to_variant(),
                ]);
                send(&session.adapter, PROPERTIES, "Set", Some(args));
            }
            if session.registered {
                let agent_path =
                    glib::variant::ObjectPath::try_from(agent::PATH.to_owned()).expect("an object path");
                let args = glib::Variant::tuple_from_iter([agent_path.to_variant()]);
                send(BLUEZ_PATH, AGENT_MANAGER, "UnregisterAgent", Some(args));
            }
        }
        if let Some(connection) = &self.0.connection {
            let _ = connection.unregister_object(session.export);
        }
    }

    /// One call of BlueZ to the agent; each is answered once, now or when the user answers.
    fn agent_called(&self, method: &str, args: &glib::Variant, invocation: gio::DBusMethodInvocation) {
        let device = args
            .try_child_value(0)
            .and_then(|path| path.str().map(str::to_owned));
        let device = device.unwrap_or_default();
        let question = match method {
            "Release" => {
                // BlueZ has dropped the agent: nothing to unregister
                if let Some(session) = self.0.session.borrow_mut().as_mut() {
                    session.registered = false;
                }
                return invocation.return_value(None);
            }
            "Cancel" => {
                self.close_asking(None);
                invocation.return_value(None);
                return self.tell();
            }
            "AuthorizeService" => {
                // a device paired and trusted only; the page never asks about a service
                let known = (self.0.objects.borrow().as_ref())
                    .and_then(|objects| objects.with(|tree| trusted(tree, &device)));
                return match known {
                    Some(true) => invocation.return_value(None),
                    _ => invocation.return_dbus_error("org.bluez.Error.Rejected", ""),
                };
            }
            "RequestConfirmation" => args
                .try_child_value(1)
                .and_then(|n| n.get::<u32>())
                .map(Question::Confirm),
            "RequestAuthorization" => Some(Question::Authorize),
            "RequestPinCode" => Some(Question::Pin),
            "RequestPasskey" => Some(Question::Passkey),
            "DisplayPinCode" => (args.try_child_value(1))
                .and_then(|pin| pin.get::<String>())
                .map(Question::DisplayPin),
            "DisplayPasskey" => args
                .try_child_value(1)
                .and_then(|n| n.get::<u32>())
                .map(Question::DisplayPasskey),
            _ => {
                return invocation.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method);
            }
        };
        let Some(question) = question else {
            return invocation.return_dbus_error("org.bluez.Error.Rejected", "");
        };
        let shown = self.0.session.borrow().is_some();
        let name = (self.0.objects.borrow().as_ref())
            .and_then(|objects| objects.with(|tree| device_name(tree, &device)));
        let name = name.flatten();
        let asking = Asking {
            path: device,
            device: super::cut(&name.unwrap_or_default(), super::MAX_NAME),
            question,
        };
        let waits = asking.answerable();
        let busy = (self.0.asking.borrow().as_ref()).is_some_and(|pending| pending.invocation.is_some());
        if !shown || busy {
            // not asked of the user: one question at a time, and none with the page gone
            return if waits {
                invocation.return_dbus_error("org.bluez.Error.Rejected", "")
            } else {
                invocation.return_value(None)
            };
        }
        // a new question: what the last pairing said is over
        self.0.asked.borrow_mut().error = None;
        if waits {
            *self.0.asking.borrow_mut() = Some(Pending {
                asking,
                invocation: Some(invocation),
            });
        } else {
            // a code to show: BlueZ goes on at once
            *self.0.asking.borrow_mut() = Some(Pending {
                asking,
                invocation: None,
            });
            invocation.return_value(None);
        }
        self.tell();
    }
}

fn log(error: &str) {
    eprintln!("{} {error}", gettext("Koema Shell: Bluetooth:"));
}

/// Whether the device at `path` is paired and trusted.
fn trusted(tree: &Tree, path: &str) -> bool {
    let device = tree.get(path).and_then(|interfaces| interfaces.get(DEVICE));
    device.is_some_and(|device| flag(device, "Paired") && flag(device, "Trusted"))
}

/// What the device at `path` is called: its alias, its name or its address.
fn device_name(tree: &Tree, path: &str) -> Option<String> {
    let device = tree.get(path)?.get(DEVICE)?;
    ["Alias", "Name", "Address"]
        .into_iter()
        .filter_map(|property| text(device, property))
        .find(|name| !name.is_empty())
}

/// The devices BlueZ lists that are not paired.
fn found(tree: &Tree) -> Vec<Found> {
    let Some((adapter, _)) = adapter(tree) else {
        return Vec::new();
    };
    let prefix = format!("{adapter}/");
    (tree.iter())
        .filter(|(path, _)| path.starts_with(&prefix))
        .filter_map(|(path, interfaces)| Some((path, interfaces.get(DEVICE)?)))
        .filter(|(_, device)| !flag(device, "Paired"))
        .map(|(path, device)| Found {
            path: path.clone(),
            alias: text(device, "Alias").unwrap_or_default(),
            name: text(device, "Name").unwrap_or_default(),
            address: text(device, "Address").unwrap_or_default(),
            icon: text(device, "Icon").unwrap_or_default(),
            class: device.get("Class").and_then(|class| class.get::<u32>()),
        })
        .collect()
}

fn text(properties: &Properties, name: &str) -> Option<String> {
    properties.get(name)?.get::<String>()
}

fn flag(properties: &Properties, name: &str) -> bool {
    properties.get(name).and_then(|value| value.get::<bool>()) == Some(true)
}

/// The first adapter, by path, and its properties.
// shortcut: a second adapter is ignored; choose one in the Painel de Configurações if a machine with two ever matters
fn adapter(tree: &Tree) -> Option<(String, Properties)> {
    (tree.iter())
        .filter_map(|(path, interfaces)| Some((path.clone(), interfaces.get(ADAPTER)?.clone())))
        .min_by(|a, b| a.0.cmp(&b.0))
}

/// What BlueZ's objects say; a missing or mistyped property is left empty or false.
fn service(tree: &Tree) -> Service {
    let Some((adapter, properties)) = adapter(tree) else {
        return Service::NoAdapter;
    };
    let power_state = text(&properties, "PowerState");
    let prefix = format!("{adapter}/");
    let devices = (tree.iter())
        .filter(|(path, _)| path.starts_with(&prefix))
        .filter_map(|(path, interfaces)| Some((path, interfaces.get(DEVICE)?)))
        .filter(|(_, device)| flag(device, "Paired"))
        .map(|(path, device)| Device {
            path: path.clone(),
            name: text(device, "Alias")
                .or_else(|| text(device, "Name"))
                .unwrap_or_default(),
            icon: text(device, "Icon").unwrap_or_default(),
            connected: flag(device, "Connected"),
            address: text(device, "Address").unwrap_or_default(),
            class: device.get("Class").and_then(|class| class.get::<u32>()),
            battery: (tree.get(path))
                .and_then(|interfaces| interfaces.get(BATTERY)?.get("Percentage")?.get::<u8>()),
        })
        .collect();
    Service::Adapter {
        power: super::power(power_state.as_deref(), flag(&properties, "Powered")),
        devices,
    }
}
