//! The computer's accounts in AccountsService, for the Usuários page's list: `ListCachedUsers` and
//! each user's properties, read again when the service says an account came, went or changed.
//! The changes (create, delete, the type of an account) are calls with the interactive
//! authorization allowed: the session's polkit agent, the Koema's own prompt, asks the
//! administrator's password. The bus is the caller's, as in [`super::dbus`]: tests give a private
//! one, so no test changes an account of the machine it runs on.
//!
//! A new account's password: with none typed, `SetPasswordMode(1)` ("set at first login": the
//! password is expired and the login screen asks for one); with one typed, `SetPassword` with a
//! crypted hash made here ([`super::hash`]), as `SetPassword` takes only that. The typed password
//! is wiped as soon as it is hashed and goes in no message.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use glib::{Variant, variant::ToVariant};

use super::{
    Kind, Listed,
    dbus::{ACCOUNTS, ACCOUNTS_PATH, CHANGE_TIMEOUT_MS, USER, read_path},
    hash, password_failed_text, refusal_text,
};
use crate::system_objects::TIMEOUT_MS;

/// AccountsService's `SetPasswordMode` for "set at the first login".
const AT_FIRST_LOGIN: i32 = 1;

/// The accounts, followed. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    connection: Option<gio::DBusConnection>,
    list: RefCell<Vec<Listed>>,
    ready: Cell<bool>,
    asked: Cell<u64>,
    error: RefCell<Option<String>>,
    changed: Box<dyn Fn(&Source)>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Source {
    /// Starts following the accounts on the bus `connection` is on, calling `changed` each time
    /// the list, or the last error, changes.
    pub fn start(connection: Option<&gio::DBusConnection>, changed: impl Fn(&Source) + 'static) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            list: RefCell::default(),
            ready: Cell::new(connection.is_none()),
            asked: Cell::default(),
            error: RefCell::default(),
            changed: Box::new(changed),
            subscriptions: RefCell::default(),
        }));
        let Some(connection) = connection else {
            return source;
        };
        let mut subscriptions = Vec::new();
        let mut follow = |sender: &str, interface: &str, member: &str, arg0: Option<&str>| {
            let weak = Rc::downgrade(&source.0);
            subscriptions.push(connection.subscribe_to_signal(
                Some(sender),
                Some(interface),
                Some(member),
                None,
                arg0,
                gio::DBusSignalFlags::NONE,
                move |_| {
                    if let Some(inner) = weak.upgrade() {
                        Source(inner).refresh();
                    }
                },
            ));
        };
        let bus = "org.freedesktop.DBus";
        follow(bus, bus, "NameOwnerChanged", Some(ACCOUNTS));
        follow(ACCOUNTS, ACCOUNTS, "UserAdded", None);
        follow(ACCOUNTS, ACCOUNTS, "UserDeleted", None);
        follow(ACCOUNTS, USER, "Changed", None);
        follow(ACCOUNTS, super::dbus::PROPERTIES, "PropertiesChanged", None);
        *source.0.subscriptions.borrow_mut() = subscriptions;
        source.refresh();
        source
    }

    /// The accounts, by uid; empty when the service is not there.
    pub fn accounts(&self) -> Vec<Listed> {
        self.0.list.borrow().clone()
    }

    /// Whether the service was asked once.
    pub fn ready(&self) -> bool {
        self.0.ready.get()
    }

    /// What the service said of the last change it refused, in a sentence.
    pub fn error(&self) -> Option<String> {
        self.0.error.borrow().clone()
    }

    /// Reads the list again.
    pub fn refresh(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let asked = self.0.asked.get() + 1;
        self.0.asked.set(asked);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let list = read_list(&connection).await;
            if this.0.asked.get() != asked {
                return;
            }
            let first = !this.0.ready.replace(true);
            let changed = first | (this.0.list.replace(list.clone()) != list);
            if changed {
                (this.0.changed)(&this);
            }
        });
    }

    fn fail(&self, text: String) {
        *self.0.error.borrow_mut() = Some(text);
        (self.0.changed)(self);
    }

    fn clear_error(&self) {
        if self.0.error.take().is_some() {
            (self.0.changed)(self);
        }
    }

    /// Calls `method` of `interface` at `path` and gives its answer, or `None` after saying why not.
    async fn call(&self, path: &str, interface: &str, method: &str, args: Variant) -> Option<Variant> {
        let connection = self.0.connection.clone()?;
        let reply = connection
            .call_future(
                Some(ACCOUNTS),
                path,
                interface,
                method,
                Some(&args),
                None,
                gio::DBusCallFlags::NO_AUTO_START | gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
                CHANGE_TIMEOUT_MS,
            )
            .await;
        match reply {
            Ok(reply) => Some(reply),
            Err(mut error) => {
                let name = gio::DBusError::remote_error(&error).unwrap_or_default();
                gio::DBusError::strip_remote_error(&mut error);
                eprintln!(
                    "{} {}",
                    gettextrs::gettext("Koema Shell: contas:"),
                    error.message()
                );
                self.fail(refusal_text(&name, error.message()));
                None
            }
        }
    }

    /// Creates the account `login` with the real name `real_name`, `kind`, and `password` if one
    /// was typed (else it asks for one at the first login); `done` is told whether it was made.
    pub fn create(
        &self,
        login: &str,
        real_name: &str,
        kind: Kind,
        password: Option<String>,
        done: impl FnOnce(bool) + 'static,
    ) {
        self.clear_error();
        let (this, login, real_name) = (self.clone(), login.to_owned(), super::clean_name(real_name));
        glib::spawn_future_local(async move {
            // hashed first, off the main loop: a hash takes a moment, and the password is gone
            let hashed = match password {
                Some(password) => {
                    let hashed = gio::spawn_blocking(move || {
                        let hashed = hash::crypt(&password);
                        let mut bytes = password.into_bytes();
                        bytes.fill(0);
                        std::hint::black_box(&bytes);
                        hashed
                    })
                    .await;
                    match hashed {
                        Ok(Some(hashed)) => Some(hashed),
                        _ => {
                            this.fail(password_failed_text());
                            done(false);
                            return;
                        }
                    }
                }
                None => None,
            };
            let kind = i32::from(kind == Kind::Administrator);
            let created = this
                .call(
                    ACCOUNTS_PATH,
                    ACCOUNTS,
                    "CreateUser",
                    (login.as_str(), real_name.as_str(), kind).to_variant(),
                )
                .await;
            let Some(path) = created
                .and_then(|reply| reply.get::<(glib::variant::ObjectPath,)>())
                .map(|path| path.0.to_string())
            else {
                this.refresh();
                done(false);
                return;
            };
            let set = match &hashed {
                Some(hashed) => {
                    this.call(&path, USER, "SetPassword", (hashed.as_str(), "").to_variant())
                        .await
                }
                None => {
                    this.call(&path, USER, "SetPasswordMode", (AT_FIRST_LOGIN,).to_variant())
                        .await
                }
            };
            if set.is_none() {
                // the account is there, with the password locked: it is said, and asked at the login
                if hashed.is_some() {
                    this.call(&path, USER, "SetPasswordMode", (AT_FIRST_LOGIN,).to_variant())
                        .await;
                    this.fail(password_failed_text());
                }
            }
            this.refresh();
            done(true);
        });
    }

    /// Deletes the account of `uid`, with its home folder if `remove_files`.
    pub fn delete(&self, uid: u64, remove_files: bool) {
        self.clear_error();
        let this = self.clone();
        glib::spawn_future_local(async move {
            this.call(
                ACCOUNTS_PATH,
                ACCOUNTS,
                "DeleteUser",
                (uid as i64, remove_files).to_variant(),
            )
            .await;
            this.refresh();
        });
    }

    /// Makes the account at `path` of `kind`.
    pub fn set_kind(&self, path: &str, kind: Kind) {
        self.clear_error();
        let (this, path) = (self.clone(), path.to_owned());
        glib::spawn_future_local(async move {
            this.call(
                &path,
                USER,
                "SetAccountType",
                (i32::from(kind == Kind::Administrator),).to_variant(),
            )
            .await;
            this.refresh();
        });
    }
}

/// The cached accounts, by uid.
async fn read_list(connection: &gio::DBusConnection) -> Vec<Listed> {
    let Ok(reply) = connection
        .call_future(
            Some(ACCOUNTS),
            ACCOUNTS_PATH,
            ACCOUNTS,
            "ListCachedUsers",
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        )
        .await
    else {
        return Vec::new();
    };
    let paths = reply
        .get::<(Vec<glib::variant::ObjectPath>,)>()
        .map(|paths| paths.0)
        .unwrap_or_default();
    let mut list = Vec::new();
    for path in paths {
        let path = path.to_string();
        if let Some((account, uid)) = read_path(connection, &path).await {
            list.push(Listed { path, uid, account });
        }
    }
    list.sort_by_key(|listed| listed.uid);
    list
}
