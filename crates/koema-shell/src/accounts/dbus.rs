//! The real source of the own account: AccountsService on the system bus. It finds the user by
//! the session's uid (`FindUserById`), reads that user's properties, and reads them again at each
//! change it announces (`Changed`, `PropertiesChanged`) or when the service comes or goes.
//!
//! The bus is the caller's: the shell passes the system bus, tests a private one, so that no test
//! can change an account of the machine it runs on. The service is never started by this. The
//! changes are made with the interactive authorization allowed: for the own user the policy
//! normally asks nothing, and when it asks, the session's polkit agent (the Koema's own prompt)
//! is who asks.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering},
};

use glib::{Variant, variant::ToVariant};
use gtk4::gdk_pixbuf::{InterpType, Pixbuf};

use super::{Account, Kind, PHOTO_SIDE, clean_name, photo_text, refusal_text};
use crate::system_objects::TIMEOUT_MS;

pub(super) const ACCOUNTS: &str = "org.freedesktop.Accounts";
pub(super) const ACCOUNTS_PATH: &str = "/org/freedesktop/Accounts";
pub(super) const USER: &str = "org.freedesktop.Accounts.User";
pub(super) const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// How long a change is waited for: an administrator may be typing a password.
pub(super) const CHANGE_TIMEOUT_MS: i32 = 120_000;

type Values = HashMap<String, Variant>;

/// AccountsService, and the session user's account in it. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    /// `None` without a system bus.
    connection: Option<gio::DBusConnection>,
    uid: u32,
    account: RefCell<Option<Account>>,
    /// The object path of the account, while the service has it.
    path: RefCell<Option<String>>,
    /// Whether the service was asked once.
    ready: Cell<bool>,
    /// How many times it was read: only the last reading counts.
    asked: Cell<u64>,
    error: RefCell<Option<String>>,
    changed: Box<dyn Fn(&Source)>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Source {
    /// Starts following the account of `uid` on the bus `connection` is on, calling `changed` each
    /// time what the service says, or the last error, changes. Without a bus there is nothing to
    /// follow.
    pub fn start(
        connection: Option<&gio::DBusConnection>,
        uid: u32,
        changed: impl Fn(&Source) + 'static,
    ) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            uid,
            account: RefCell::default(),
            path: RefCell::default(),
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
        follow(ACCOUNTS, USER, "Changed", None);
        follow(ACCOUNTS, PROPERTIES, "PropertiesChanged", None);
        *source.0.subscriptions.borrow_mut() = subscriptions;
        source.refresh();
        source
    }

    /// The own account, or `None` when the service is not there (or has no such user).
    pub fn account(&self) -> Option<Account> {
        self.0.account.borrow().clone()
    }

    /// Whether the service was asked once: before that, "absent" is only not known yet.
    pub fn ready(&self) -> bool {
        self.0.ready.get()
    }

    /// What the service said of the last change it refused, in a sentence.
    pub fn error(&self) -> Option<String> {
        self.0.error.borrow().clone()
    }

    /// Reads the account again.
    pub fn refresh(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let asked = self.0.asked.get() + 1;
        self.0.asked.set(asked);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let found = read_account(&connection, this.0.uid).await;
            // an older reading may end after a newer one
            if this.0.asked.get() != asked {
                return;
            }
            let first = !this.0.ready.replace(true);
            let (path, account) = found.unzip();
            *this.0.path.borrow_mut() = path;
            let changed = first | (this.0.account.replace(account.clone()) != account);
            if changed {
                (this.0.changed)(&this);
            }
        });
    }

    /// Asks for the real name `typed` (cleaned first).
    pub fn set_real_name(&self, typed: &str) {
        self.change("SetRealName", clean_name(typed).to_variant(), None);
    }

    /// Asks for the photo made of the image file `image`: cut to a square, scaled, saved as PNG in
    /// a private temporary file that exists only for the call.
    pub fn set_icon_from(&self, image: PathBuf) {
        let this = self.clone();
        glib::spawn_future_local(async move {
            let png = gio::spawn_blocking(move || photo_png(&image)).await;
            let Ok(Ok(png)) = png else {
                this.fail(photo_text());
                return;
            };
            let Ok(file) = write_private(&png) else {
                this.fail(photo_text());
                return;
            };
            this.change("SetIconFile", file.to_string_lossy().to_variant(), Some(file));
        });
    }

    /// A refusal that is no D-Bus reply: said, as a change of the source.
    fn fail(&self, text: String) {
        *self.0.error.borrow_mut() = Some(text);
        (self.0.changed)(self);
    }

    /// Calls `method` of the account with `argument`, deleting `temporary` once it answered.
    fn change(&self, method: &'static str, argument: Variant, temporary: Option<PathBuf>) {
        let (Some(connection), Some(path)) = (self.0.connection.clone(), self.0.path.borrow().clone()) else {
            if let Some(temporary) = temporary {
                let _ = std::fs::remove_file(temporary);
            }
            return;
        };
        if self.0.error.take().is_some() {
            (self.0.changed)(self);
        }
        let reply = connection.call_future(
            Some(ACCOUNTS),
            &path,
            USER,
            method,
            Some(&Variant::tuple_from_iter([argument])),
            None,
            gio::DBusCallFlags::NO_AUTO_START | gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
            CHANGE_TIMEOUT_MS,
        );
        let this = self.clone();
        glib::spawn_future_local(async move {
            let reply = reply.await;
            if let Some(temporary) = temporary {
                let _ = std::fs::remove_file(temporary);
            }
            match reply {
                Ok(_) => this.refresh(),
                Err(mut error) => {
                    let name = gio::DBusError::remote_error(&error).unwrap_or_default();
                    gio::DBusError::strip_remote_error(&mut error);
                    eprintln!(
                        "{} {}",
                        gettextrs::gettext("Koema Shell: contas:"),
                        error.message()
                    );
                    this.fail(refusal_text(&name, error.message()));
                    // the page shows what the service has, which it may have kept
                    this.refresh();
                }
            }
        });
    }
}

/// The account of `uid` and its path, or `None` if the service does not answer or has no such user.
async fn read_account(connection: &gio::DBusConnection, uid: u32) -> Option<(String, Account)> {
    let found = connection
        .call_future(
            Some(ACCOUNTS),
            ACCOUNTS_PATH,
            ACCOUNTS,
            "FindUserById",
            Some(&(i64::from(uid),).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        )
        .await
        .ok()?;
    let path = found.get::<(glib::variant::ObjectPath,)>()?.0.to_string();
    let (account, _) = read_path(connection, &path).await?;
    Some((path, account))
}

/// The account at `path`, and its uid.
pub(super) async fn read_path(connection: &gio::DBusConnection, path: &str) -> Option<(Account, u64)> {
    let reply = connection
        .call_future(
            Some(ACCOUNTS),
            path,
            PROPERTIES,
            "GetAll",
            Some(&(USER,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        )
        .await
        .ok()?;
    let values: Values = reply.get::<(Values,)>()?.0;
    let text = |name: &str| values.get(name).and_then(Variant::get::<String>);
    let icon = text("IconFile").filter(|file| !file.is_empty());
    Some((
        Account {
            user_name: text("UserName")?,
            real_name: text("RealName").unwrap_or_default(),
            icon_file: icon.map(PathBuf::from),
            kind: Kind::from_accounts(
                values
                    .get("AccountType")
                    .and_then(Variant::get::<i32>)
                    .unwrap_or(0),
            ),
        },
        values.get("Uid").and_then(Variant::get::<u64>).unwrap_or(0),
    ))
}

/// The image at `image` as a PNG of [`PHOTO_SIDE`] pixels each side: turned as its file says,
/// cut to the square at its middle, and scaled. A file that is no image is the error.
pub fn photo_png(image: &Path) -> Result<Vec<u8>, glib::Error> {
    let (_, width, height) =
        Pixbuf::file_info(image).ok_or_else(|| glib::Error::new(glib::FileError::Inval, "not an image"))?;
    // the shorter side at its final size, decoded already scaled when the format can
    let (to_width, to_height) = if width < height {
        (PHOTO_SIDE, -1)
    } else {
        (-1, PHOTO_SIDE)
    };
    let loaded = Pixbuf::from_file_at_scale(image, to_width, to_height, true)?;
    let turned = loaded.apply_embedded_orientation().unwrap_or(loaded);
    let side = turned.width().min(turned.height());
    let square = turned.new_subpixbuf(
        (turned.width() - side) / 2,
        (turned.height() - side) / 2,
        side,
        side,
    );
    let photo = if side == PHOTO_SIDE {
        square
    } else {
        square
            .scale_simple(PHOTO_SIDE, PHOTO_SIDE, InterpType::Bilinear)
            .ok_or_else(|| glib::Error::new(glib::FileError::Nomem, "cannot scale"))?
    };
    photo.save_to_bufferv("png", &[])
}

/// A new file for `bytes`, readable by the user alone, in the runtime folder (or the temporary
/// one); its path.
fn write_private(bytes: &[u8]) -> std::io::Result<PathBuf> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let file = dir.join(format!(
        "koema-foto-{}-{}.png",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)?;
    if let Err(error) = out.write_all(bytes) {
        let _ = std::fs::remove_file(&file);
        return Err(error);
    }
    Ok(file)
}
