//! The Koema Shell as the notification service of the session: `org.freedesktop.Notifications`
//! on the bus, spoken with gio on the GLib main loop, as the tray and the media Widget are. The
//! bus is the caller's: the shell passes its session bus, tests a private one.
//!
//! The name is asked for without replacing whoever has it and without leaving the bus's queue:
//! with another owner the Koema Shell waits, and the bus hands it the name when that one goes.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use glib::{Variant, variant::ToVariant};

use super::{
    Action, Avisos, Closed, Image, MAX_ACTIONS, MAX_BODY, MAX_NAME, MAX_SUMMARY, Notification, Notifications,
    Pixels, Timeout, Urgency, cut, markup,
};

pub const NAME: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";
/// What the Koema Shell says it does with a Notificação, and nothing else: each one is a promise
/// to the apps.
pub const CAPABILITIES: [&str; 5] = ["actions", "body", "body-markup", "icon-static", "persistence"];
/// How long the other owner has to say who it is.
const TIMEOUT_MS: i32 = 2000;

const XML: &str = r#"<node>
  <interface name="org.freedesktop.Notifications">
    <method name="GetCapabilities"><arg type="as" direction="out"/></method>
    <method name="GetServerInformation">
      <arg type="s" direction="out"/><arg type="s" direction="out"/>
      <arg type="s" direction="out"/><arg type="s" direction="out"/>
    </method>
    <method name="Notify">
      <arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/>
      <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/>
      <arg type="a{sv}" direction="in"/><arg type="i" direction="in"/>
      <arg type="u" direction="out"/>
    </method>
    <method name="CloseNotification"><arg type="u" direction="in"/></method>
    <signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
    <signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
    <signal name="ActivationToken"><arg type="u"/><arg type="s"/></signal>
  </interface>
</node>"#;

/// Who answers for the Notificações on the bus.
#[derive(Clone, Debug, PartialEq)]
pub enum Owner {
    /// The Koema Shell.
    Ours,
    /// Another program, by the name it gives itself, once it said it.
    Other(Option<String>),
}

/// Called each time the owner of the name or the Notificações change.
type Changed = Rc<dyn Fn(&Service)>;

/// The service on one bus. Cloning gives the same service.
#[derive(Clone)]
pub struct Service(Rc<Inner>);

struct Inner {
    connection: gio::DBusConnection,
    notifications: RefCell<Notifications>,
    avisos: RefCell<Avisos>,
    /// The Avisos' time counts from here.
    started: Instant,
    /// Wakes the service when the next Aviso leaves by itself.
    timer: RefCell<Option<glib::JoinHandle<()>>>,
    /// The Não perturbe, and whether a window in tela cheia is in front where the Avisos show.
    do_not_disturb: Cell<bool>,
    fullscreen: Cell<bool>,
    owner: RefCell<Owner>,
    changed: RefCell<Vec<Changed>>,
    /// What keeps the object, the name's place in the queue and the watch on its owner.
    kept: RefCell<Option<(gio::RegistrationId, gio::SignalSubscription)>>,
}

impl Service {
    /// Offers the service on the bus `connection` is on, calling `changed` each time the owner
    /// of the name or the Notificações change. Runs on the thread-default main context.
    pub fn start(connection: &gio::DBusConnection, changed: impl Fn(&Service) + 'static) -> Option<Self> {
        let service = Self(Rc::new(Inner {
            connection: connection.clone(),
            notifications: RefCell::default(),
            avisos: RefCell::default(),
            started: Instant::now(),
            timer: RefCell::default(),
            do_not_disturb: Cell::new(false),
            fullscreen: Cell::new(false),
            // until the bus answers, nobody is known to be it
            owner: RefCell::new(Owner::Other(None)),
            changed: RefCell::new(vec![Rc::new(changed)]),
            kept: RefCell::default(),
        }));
        let info = gio::DBusNodeInfo::for_xml(XML)
            .expect("the interface is valid")
            .lookup_interface(NAME)
            .expect("the interface is there");
        let this = service.clone();
        // the object before the name: a call that comes with the name finds it
        let registration = connection
            .register_object(PATH, &info)
            .method_call(move |_, sender, _, _, method, args, invocation| {
                this.called(sender.unwrap_or_default(), method, &args, invocation);
            })
            .build();
        let registration = match registration {
            Ok(registration) => registration,
            Err(error) => {
                eprintln!("{} {error}", gettext("Koema Shell: notificações:"));
                return None;
            }
        };
        let this = service.clone();
        // GLib tells when the name is lost or not got, but not when it passes from one other
        // program to another; and every name, for the apps that leave the bus
        let watch = connection.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some((name, _, owner)) = signal.parameters.get::<(String, String, String)>() else {
                    return;
                };
                let own = this.0.connection.unique_name();
                if name == NAME {
                    if Some(owner.as_str()) == own.as_deref() {
                        // it waited in the queue, and the other owner went
                        this.set_owner(Owner::Ours);
                    } else if !owner.is_empty() {
                        this.other_owns();
                    }
                } else if owner.is_empty() && this.0.notifications.borrow_mut().sender_left(&name) {
                    this.changed();
                }
            },
        );
        // the name asked of the bus by hand, waiting in the queue behind another owner: gio's own
        // way calls back with no connection when the bus goes away, and its Rust wrapper panics
        // on that inside a C callback, which would abort the Koema Shell
        let this = service.clone();
        connection.call(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            Some(&(NAME, 0u32).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            TIMEOUT_MS,
            gio::Cancellable::NONE,
            // 1: the owner now; anything else: another has it, or the bus did not answer
            move |reply| match reply.ok().and_then(|reply| reply.get::<(u32,)>()) {
                Some((1,)) => this.set_owner(Owner::Ours),
                _ => this.other_owns(),
            },
        );
        *service.0.kept.borrow_mut() = Some((registration, watch));
        Some(service)
    }

    pub fn owner(&self) -> Owner {
        self.0.owner.borrow().clone()
    }

    /// The Histórico, newest first.
    pub fn history(&self) -> Vec<Notification> {
        self.0.notifications.borrow().history().cloned().collect()
    }

    /// How many Notificações the Histórico holds, with none of them copied.
    pub fn count(&self) -> usize {
        self.0.notifications.borrow().history().count()
    }

    /// The Notificações with an Aviso on screen, from the bottom one up.
    pub fn on_screen(&self) -> Vec<Notification> {
        let notifications = self.0.notifications.borrow();
        let on_screen = self.0.avisos.borrow().on_screen();
        on_screen
            .into_iter()
            .filter_map(|id| notifications.get(id).cloned())
            .collect()
    }

    /// Calls `changed` too, each time the owner of the name or the Notificações change.
    pub fn follow(&self, changed: impl Fn(&Service) + 'static) {
        self.0.changed.borrow_mut().push(Rc::new(changed));
    }

    /// The user dismisses the Notificação `id`: it is gone for good, and its app is told.
    pub fn dismiss(&self, id: u32) {
        let closed = self.0.notifications.borrow_mut().dismiss(id);
        if closed.is_some() {
            self.0.avisos.borrow_mut().ended(id, self.now());
            self.tell(closed);
            self.changed();
        }
    }

    /// Whether the Não perturbe is on: it starts off with the Koema Shell.
    pub fn do_not_disturb(&self) -> bool {
        self.0.do_not_disturb.get()
    }

    /// Turns the Não perturbe on or off. On, the Avisos that are not urgent leave the screen,
    /// their Notificações staying in the Histórico, and only an urgent one that arrives gets one.
    pub fn set_do_not_disturb(&self, on: bool) {
        if self.0.do_not_disturb.replace(on) == on {
            return;
        }
        self.quiet();
        if on {
            let gone = self.0.avisos.borrow_mut().silence();
            for id in gone {
                let closed = self.0.notifications.borrow_mut().left_screen(id);
                self.tell(closed);
            }
        }
        self.changed();
    }

    /// Whether a window in tela cheia is in front on the monitor the Avisos would show on: as
    /// the Não perturbe for the Notificações that arrive meanwhile. Those on screen stay.
    pub fn set_fullscreen(&self, on: bool) {
        self.0.fullscreen.set(on);
        self.quiet();
    }

    /// Whether [`Self::set_fullscreen`] was last told there is one.
    pub fn fullscreen(&self) -> bool {
        self.0.fullscreen.get()
    }

    fn quiet(&self) {
        let quiet = self.0.do_not_disturb.get() || self.0.fullscreen.get();
        self.0.avisos.borrow_mut().set_quiet(quiet);
    }

    /// The user empties the Histórico: every Notificação goes, and each app is told.
    pub fn dismiss_all(&self) {
        let closed = self.0.notifications.borrow_mut().dismiss_all();
        for closed in &closed {
            self.0.avisos.borrow_mut().ended(closed.id, self.now());
        }
        self.tell(closed);
        self.changed();
    }

    /// The user chose the action `key` of the Notificação `id` (`default` for a click on it):
    /// its app is told, first the activation `token` by which it may bring its window to the
    /// user. The Notificação then goes, unless it is `resident`. Nothing for an action the app
    /// does not offer, or no longer does.
    pub fn invoke(&self, id: u32, key: &str, token: Option<&str>) {
        let Some((to, closed)) = self.0.notifications.borrow_mut().invoked(id, key) else {
            return;
        };
        let token = token.map(|token| ("ActivationToken", (id, token).to_variant()));
        for (signal, said) in token
            .into_iter()
            .chain([("ActionInvoked", (id, key).to_variant())])
        {
            if let Err(error) = self
                .0
                .connection
                .emit_signal(Some(&to), PATH, NAME, signal, Some(&said))
            {
                eprintln!("{} {error}", gettext("Koema Shell: notificações:"));
            }
        }
        if closed.is_some() {
            self.0.avisos.borrow_mut().ended(id, self.now());
            self.tell(closed);
        }
        self.changed();
    }

    /// The pointer came over the Aviso of `id` or left it: its time stops meanwhile.
    pub fn hover(&self, id: u32, over: bool) {
        self.0.avisos.borrow_mut().hover(id, over, self.now());
        self.wake_for_the_next();
    }

    fn now(&self) -> Duration {
        self.0.started.elapsed()
    }

    /// Tells whoever follows the service, and sets the wake-up for the next Aviso to leave.
    fn changed(&self) {
        self.wake_for_the_next();
        // a copy: one of them may come back into the service
        let changed = self.0.changed.borrow().clone();
        for changed in changed {
            changed(self);
        }
    }

    fn wake_for_the_next(&self) {
        if let Some(timer) = self.0.timer.take() {
            timer.abort();
        }
        let Some(next) = self.0.avisos.borrow().next() else {
            return;
        };
        let this = self.clone();
        // a millisecond more: the wait is cut to whole milliseconds, and must not end early
        let wait = next.saturating_sub(self.now()) + Duration::from_millis(1);
        // on the thread's own main context, as the calls are
        let timer = glib::spawn_future_local(async move {
            glib::timeout_future(wait).await;
            // it ran: nothing left to stop
            drop(this.0.timer.take());
            let gone = this.0.avisos.borrow_mut().expired(this.now());
            for id in gone {
                let closed = this.0.notifications.borrow_mut().left_screen(id);
                this.tell(closed);
            }
            this.changed();
        });
        self.0.timer.replace(Some(timer));
    }

    fn set_owner(&self, owner: Owner) {
        if self.0.owner.replace(owner.clone()) != owner {
            self.changed();
        }
    }

    /// Another program has the name: it is asked who it is, and has a while to say.
    fn other_owns(&self) {
        // told at once, also when it is the first thing known: this one may never say its name
        self.0.owner.replace(Owner::Other(None));
        self.changed();
        let reply = self.0.connection.call_future(
            Some(NAME),
            PATH,
            NAME,
            "GetServerInformation",
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        );
        let this = self.clone();
        glib::spawn_future_local(async move {
            let name = reply
                .await
                .ok()
                .and_then(|reply| reply.get::<(String, String, String, String)>());
            // the name may have come to the Koema Shell meanwhile
            if let (Some((name, ..)), Owner::Other(_)) = (name, this.owner()) {
                this.set_owner(Owner::Other(Some(name).filter(|name| !name.is_empty())));
            }
        });
    }

    fn called(&self, sender: &str, method: &str, args: &Variant, invocation: gio::DBusMethodInvocation) {
        // a call sent to the connection itself while another program has the name
        if self.owner() != Owner::Ours {
            return invocation.return_dbus_error(
                "org.freedesktop.DBus.Error.ServiceUnknown",
                "the Koema Shell does not own org.freedesktop.Notifications",
            );
        }
        match method {
            "GetCapabilities" => invocation.return_value(Some(&(CAPABILITIES.to_vec(),).to_variant())),
            "GetServerInformation" => invocation.return_value(Some(
                &("Koema Shell", "KoemaOS", env!("CARGO_PKG_VERSION"), "1.3").to_variant(),
            )),
            "Notify" => {
                type Args = (
                    String,
                    u32,
                    String,
                    String,
                    String,
                    Vec<String>,
                    HashMap<String, Variant>,
                    i32,
                );
                let Some((app_name, replaces, app_icon, summary, body, actions, hints, timeout)) =
                    args.get::<Args>()
                else {
                    return invocation.return_dbus_error(
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        "not the arguments of Notify",
                    );
                };
                let flag = |key: &str| hints.get(key).and_then(Variant::get::<bool>).unwrap_or_default();
                let text = |key: &str| {
                    hints
                        .get(key)
                        .and_then(Variant::get::<String>)
                        .filter(|text| !text.is_empty())
                };
                let urgency = hints.get("urgency").and_then(|urgency| {
                    // a byte in the specification, an integer from some apps
                    urgency
                        .get::<u8>()
                        .map(i64::from)
                        .or_else(|| urgency.get::<i32>().map(i64::from))
                });
                let pixels = ["image-data", "image_data", "icon_data"]
                    .into_iter()
                    .find_map(|key| {
                        let (width, height, rowstride, has_alpha, bits, channels, bytes) = hints
                            .get(key)?
                            .get::<(i32, i32, i32, bool, i32, i32, Vec<u8>)>()?;
                        Pixels::checked(width, height, rowstride, has_alpha, bits, channels, bytes)
                    });
                let path = ["image-path", "image_path"]
                    .into_iter()
                    .find_map(|key| Image::named(&text(key)?));
                let notification = Notification {
                    id: 0,
                    sender: sender.to_owned(),
                    app_name: cut(&app_name, MAX_NAME),
                    image: pixels
                        .map(Image::Pixels)
                        .or(path)
                        .or_else(|| Image::named(&app_icon)),
                    summary: cut(&summary, MAX_SUMMARY),
                    // cut first: what is left of a tag cut in two is made text
                    body: markup(&cut(&body, MAX_BODY)),
                    urgency: match urgency {
                        Some(0) => Urgency::Low,
                        Some(2) => Urgency::Critical,
                        _ => Urgency::Normal,
                    },
                    timeout: match timeout {
                        0 => Timeout::Never,
                        millis if millis > 0 => Timeout::Millis(millis as u32),
                        _ => Timeout::Default,
                    },
                    // pairs of key and label; a key left without its label is dropped
                    actions: actions
                        .as_chunks::<2>()
                        .0
                        .iter()
                        // a key goes back to the app as it came: one too long to keep is dropped
                        .filter(|pair| pair[0].len() <= MAX_SUMMARY)
                        .take(MAX_ACTIONS)
                        .map(|pair| Action {
                            key: pair[0].clone(),
                            label: cut(&pair[1], MAX_NAME),
                        })
                        .collect(),
                    transient: flag("transient"),
                    resident: flag("resident"),
                    desktop_entry: text("desktop-entry"),
                    category: text("category"),
                    at: glib::DateTime::now_utc().map_or(0, |now| now.to_unix()),
                };
                let (id, closed) = self.0.notifications.borrow_mut().notify(notification, replaces);
                invocation.return_value(Some(&(id,).to_variant()));
                {
                    let (notifications, mut avisos) =
                        (self.0.notifications.borrow(), self.0.avisos.borrow_mut());
                    // one the Histórico dropped to make room takes its Aviso along
                    for closed in &closed {
                        avisos.ended(closed.id, self.now());
                    }
                    let shown = notifications
                        .get(id)
                        .is_some_and(|notification| avisos.arrived(notification, self.now()));
                    drop(notifications);
                    // with no Aviso to leave the screen, a passing one ends here
                    if !shown {
                        let ended = self.0.notifications.borrow_mut().left_screen(id);
                        self.tell(ended);
                    }
                }
                self.tell(closed);
                self.changed();
            }
            "CloseNotification" => {
                let (id,) = args.get::<(u32,)>().unwrap_or_default();
                let closed = self.0.notifications.borrow_mut().close(id);
                // one that is gone already is no error for the app, as in GNOME and mako
                invocation.return_value(None);
                if closed.is_some() {
                    self.0.avisos.borrow_mut().ended(id, self.now());
                    self.tell(closed);
                    self.changed();
                }
            }
            _ => invocation.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", "no such method"),
        }
    }

    /// Tells each app that one of its Notificações ended.
    fn tell(&self, closed: impl IntoIterator<Item = Closed>) {
        for closed in closed {
            let told = self.0.connection.emit_signal(
                Some(&closed.to),
                PATH,
                NAME,
                "NotificationClosed",
                Some(&(closed.id, closed.reason as u32).to_variant()),
            );
            if let Err(error) = told {
                eprintln!("{} {error}", gettext("Koema Shell: notificações:"));
            }
        }
    }
}
