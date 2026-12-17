//! The Controle parental of an account: what an administrator limits in it, kept by `malcontent`
//! in AccountsService (the extension interface `com.endlessm.ParentalControls.AppFilter`, written
//! and read with D-Bus properties, no libmalcontent linked).
//!
//! What is kept: the highest age (as OARS values, `OarsFilter`), whether the account may install
//! (`AllowUserInstallation`), and the blocked apps (`AppFilter`, a blocklist of absolute program
//! paths and Flatpak refs). Whether to show apps with no rating is ours: it is kept in the same
//! list as one entry ([`SHOW_UNRATED`]) that malcontent, Flatpak and the GNOME programs read as an
//! entry that matches nothing.
//!
//! The own session reads its limits ([`start_session`], [`current`]) and the Menu Iniciar and the
//! bar obey them. The bus is the caller's: the shell passes the system bus, tests a private one.
//!
//! The ages of the installed apps come from the Loja's index ([`crate::loja_index`], in the
//! account's own cache folder, so it is no barrier against someone who knows the terminal): an
//! installed app whose menu entry the index knows and whose rating is above the age is blocked as
//! one the administrator listed ([`Control::allows`]). An installed Flatpak (`X-Flatpak`) is also
//! looked up by its Flatpak id, in the ages the index keeps of Flathub's catalogue; where both
//! catalogues know the app, the most severe rating counts. A Flatpak with no known rating follows
//! [`Limits::show_unrated`], as the Loja does. A program the index does not know, or that has no
//! rating (the system's own programs), stays; a missing or changed index can only fail to hide
//! by age, never unblocks what the list blocks.
//!
//! No service or no interface files is "no control". An answer that is there but cannot be read
//! (or was denied) is the strictest: no app, no installing, nothing without a rating. An
//! administrator cannot be controlled: what is kept for one is ignored.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

use gettextrs::gettext;
use gio::prelude::AppInfoExt;
use glib::{Variant, prelude::*, variant::ToVariant};

use super::{
    dbus::{ACCOUNTS, ACCOUNTS_PATH, CHANGE_TIMEOUT_MS, PROPERTIES, USER},
    refusal_text,
};
use crate::system_objects::TIMEOUT_MS;

/// How long until an answer that could not be read is asked for again.
const AGAIN_S: u32 = 5;

/// The extension interface malcontent adds to AccountsService's users.
pub const INTERFACE: &str = "com.endlessm.ParentalControls.AppFilter";
/// The entry of the blocklist that says the apps with no rating are shown. It has no `/` in it, so
/// that no reader takes it for a path, a Flatpak ref or a content type.
pub const SHOW_UNRATED: &str = "koema:show-unrated";
/// The ages the Brazilian rating offers (0 is "L", for everybody).
pub const AGES: [u32; 6] = [0, 10, 12, 14, 16, 18];
const KIND: &str = "oars-1.1";

/// How an age reads: "L", "10 anos"...
pub fn age_name(age: u32) -> String {
    match age {
        0 => gettext("L (livre para todos)"),
        _ => gettext("{idade} anos").replace("{idade}", &age.to_string()),
    }
}

/// libappstream's table of OARS sections: the youngest age (Common Sense Media's) for which the
/// section may be mild, moderate and intense. For `none` it is always 0.
const OARS: [(&str, u32, u32, u32); 28] = [
    ("violence-cartoon", 3, 4, 6),
    ("violence-fantasy", 3, 7, 8),
    ("violence-realistic", 4, 9, 14),
    ("violence-bloodshed", 9, 11, 18),
    ("violence-sexual", 18, 18, 18),
    ("drugs-alcohol", 11, 13, 16),
    ("drugs-narcotics", 12, 14, 17),
    ("drugs-tobacco", 10, 13, 13),
    ("sex-nudity", 12, 14, 14),
    ("sex-themes", 13, 14, 15),
    ("language-profanity", 8, 11, 14),
    ("language-humor", 3, 8, 14),
    ("language-discrimination", 9, 10, 11),
    ("money-advertising", 7, 8, 10),
    ("money-gambling", 7, 10, 18),
    ("money-purchasing", 12, 14, 15),
    ("social-chat", 4, 10, 13),
    ("social-audio", 15, 15, 15),
    ("social-contacts", 12, 12, 12),
    ("social-info", 0, 13, 13),
    ("social-location", 13, 13, 13),
    ("sex-homosexuality", 13, 14, 15),
    ("sex-prostitution", 12, 14, 18),
    ("sex-adultery", 8, 10, 18),
    ("sex-appearance", 10, 10, 15),
    ("violence-worship", 13, 15, 18),
    ("violence-desecration", 13, 15, 18),
    ("violence-slavery", 13, 15, 18),
];

/// The OARS value names in order of severity; anything else is unknown (rank 0).
fn rank(value: &str) -> u8 {
    match value {
        "none" => 1,
        "mild" => 2,
        "moderate" => 3,
        "intense" => 4,
        _ => 0,
    }
}

fn name_of(rank: u8) -> &'static str {
    ["unknown", "none", "mild", "moderate", "intense"][usize::from(rank)]
}

/// The most severe value of each OARS section an app may have for `age`, as malcontent's own
/// program sets it for the same age.
fn oars_for_age(age: u32) -> BTreeMap<String, String> {
    OARS.iter()
        .map(|&(id, mild, moderate, intense)| {
            let at = if age >= intense {
                4
            } else if age >= moderate {
                3
            } else if age >= mild {
                2
            } else {
                1
            };
            (id.to_owned(), name_of(at).to_owned())
        })
        .collect()
}

/// What an account is limited in. The default is no limit at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// `AppFilter`'s boolean: the list is of the only apps allowed (set by another program; this
    /// one writes blocklists).
    pub allowlist: bool,
    /// The program paths and Flatpak refs of the list, and content types if another program put
    /// them there. Not [`SHOW_UNRATED`].
    pub list: Vec<String>,
    /// `OarsFilter`: the most severe value allowed for each section; empty is no limit.
    pub oars: BTreeMap<String, String>,
    pub install: bool,
    pub install_system: bool,
    /// Apps with no age rating are shown (they are hidden in a limited account otherwise).
    pub show_unrated: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            allowlist: false,
            list: Vec::new(),
            oars: BTreeMap::new(),
            install: true,
            install_system: true,
            show_unrated: false,
        }
    }
}

impl Limits {
    /// Whether anything is limited: an age, an app, the installing.
    pub fn controlled(&self) -> bool {
        !self.oars.is_empty() || !self.list.is_empty() || self.allowlist || !self.install
    }

    /// The highest age the limit allows, `None` with no age limit. A limit set by another program
    /// is read as the highest of [`AGES`] that is no stricter than it, and "L" when it is.
    pub fn age(&self) -> Option<u32> {
        if self.oars.is_empty() {
            return None;
        }
        let covers = |age: u32| {
            let wanted = oars_for_age(age);
            self.oars
                .iter()
                .all(|(id, value)| wanted.get(id).is_none_or(|w| rank(value) >= rank(w)))
        };
        Some(AGES.into_iter().rev().find(|age| covers(*age)).unwrap_or(0))
    }

    /// Limits the age to `age`, or none.
    pub fn set_age(&mut self, age: Option<u32>) {
        self.oars = age.map(oars_for_age).unwrap_or_default();
    }

    /// Whether the account may install apps.
    pub fn may_install(&self) -> bool {
        self.install
    }

    /// Whether an app with the ratings `rating` (the AppStream catalogue's `content_rating`
    /// values by OARS section; `None` for an app with no `content_rating` at all) may be shown
    /// and installed: Flatpak's own check (`flatpak_oars_check_rating`), but an app with no
    /// rating is shown when [`Self::show_unrated`] says so. The caller says the kind is OARS.
    pub fn allows_rating(&self, rating: Option<&HashMap<String, String>>) -> bool {
        if self.oars.is_empty() {
            return true;
        }
        let Some(rating) = rating else {
            return self.show_unrated;
        };
        self.oars.iter().all(|(section, wanted)| {
            let (wanted, found) = (rank(wanted), rating.get(section).map_or(1, |value| rank(value)));
            // the app's value may not be the more severe, and known goes with known
            !(wanted < found || (found == 0) != (wanted == 0))
        })
    }

    /// Whether the app may run, as `mct_app_filter_is_appinfo_allowed` says: by its program's
    /// path, the content types it opens and its Flatpak id, against the list.
    pub fn allows(&self, info: &gio::AppInfo) -> bool {
        let mut allowed = Vec::new();
        if let Some(path) = program_path(info) {
            allowed.push(self.fold(self.list.contains(&path)));
        }
        for kind in info.supported_types() {
            if kind.split('/').count() == 2 && !kind.starts_with('/') && !kind.ends_with('/') {
                allowed.push(self.fold(self.list.iter().any(|l| l == kind.as_str())));
            }
        }
        for id in flatpak_ids(info) {
            allowed.push(self.fold(self.list.iter().any(|l| ref_of(l, &id))));
        }
        // a blocklist allows what nothing blocks, an allowlist what something lists
        if self.allowlist {
            allowed.contains(&true)
        } else {
            !allowed.contains(&false)
        }
    }

    /// `true` for what a check finds allowed, by the kind of list.
    fn fold(&self, listed: bool) -> bool {
        listed == self.allowlist
    }

    /// Blocks the app as malcontent's own program does: a Flatpak by its ref (its `Exec` is
    /// `flatpak run`, a path every Flatpak app shares), any other app by its program's path.
    pub fn block(&mut self, info: &gio::AppInfo) {
        let entry = match flatpak_ref(info) {
            Some(reference) => Some(reference),
            None => program_path(info),
        };
        if let Some(entry) = entry.filter(|entry| !self.list.contains(entry)) {
            self.list.push(entry);
        }
    }

    /// Lets the app run again, by taking out the entries that name it (not content types).
    pub fn unblock(&mut self, info: &gio::AppInfo) {
        let (path, ids) = (program_path(info), flatpak_ids(info));
        self.list
            .retain(|entry| Some(entry) != path.as_ref() && !ids.iter().any(|id| ref_of(entry, id)));
    }

    /// The `AppFilter` value as it is kept, with [`SHOW_UNRATED`].
    fn app_filter(&self) -> Variant {
        let mut list = self.list.clone();
        // alone it would make readers say "controlled" where the age and the apps say no
        if self.show_unrated && !self.oars.is_empty() {
            list.push(SHOW_UNRATED.to_owned());
        }
        (self.allowlist, list).to_variant()
    }

    fn oars_filter(&self) -> Variant {
        let oars: HashMap<String, String> = self.oars.clone().into_iter().collect();
        (KIND, oars).to_variant()
    }
}

/// The canonical path of the program an app runs, if it is found: `.` and `..` resolved without
/// touching the disk, as libmalcontent does.
fn program_path(info: &gio::AppInfo) -> Option<String> {
    // GLib hands a quoted program (a path with spaces) with its quotes; libmalcontent never finds
    // it, and we do
    let executable = info.executable()?;
    let found = glib::find_program_in_path(executable.to_string_lossy().trim_matches('"'))?;
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    for part in found.components() {
        match part {
            std::path::Component::Normal(name) => parts.push(name),
            std::path::Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    let joined: Vec<_> = parts.iter().map(|part| part.to_string_lossy()).collect();
    Some(format!("/{}", joined.join("/")))
}

/// The Flatpak ids an app file says it is, or was.
fn flatpak_ids(info: &gio::AppInfo) -> Vec<String> {
    let Some(file) = info.downcast_ref::<gio_unix::DesktopAppInfo>() else {
        return Vec::new();
    };
    let one = |key: &str| file.string(key).map(|text| text.trim().to_owned());
    let renamed = one("X-Flatpak-RenamedFrom").unwrap_or_default();
    one("X-Flatpak")
        .into_iter()
        .chain(
            renamed
                .split(';')
                .map(|old| old.trim().trim_end_matches(".desktop").trim().to_owned()),
        )
        .filter(|id| !id.is_empty())
        .collect()
}

/// The ref of an installed Flatpak app, `app/ID/arch/branch`, read from where its app file really
/// is (`.../app/ID/<arch>/<branch>/<commit>/export/...`), as malcontent's program asks the Flatpak
/// installation; the current architecture and `stable` when the file is not in such a place.
fn flatpak_ref(info: &gio::AppInfo) -> Option<String> {
    let id = flatpak_ids(info).into_iter().next()?;
    let file = info.downcast_ref::<gio_unix::DesktopAppInfo>()?.filename()?;
    let real = std::fs::canonicalize(file).ok();
    let parts: Vec<String> = real
        .iter()
        .flat_map(|path| path.components())
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let at = parts
        .windows(2)
        .position(|pair| pair[0] == "app" && pair[1] == id);
    Some(match at.and_then(|at| parts.get(at + 2..at + 4)) {
        Some([arch, branch]) => format!("app/{id}/{arch}/{branch}"),
        _ => format!("app/{id}/{}/stable", std::env::consts::ARCH),
    })
}

/// Runs the command line `command` as an app, unless the Controle parental blocks its program (it
/// then does nothing, and says it did).
pub fn launch_command(command: &str) -> Result<(), glib::Error> {
    let info = gio::AppInfo::create_from_commandline(command, None, gio::AppInfoCreateFlags::NONE)?;
    if !current().allows(&info) {
        return Ok(());
    }
    info.launch(&[], None::<&gio::AppLaunchContext>)
}

/// Whether the list entry `entry` is a Flatpak ref of the app `id`.
fn ref_of(entry: &str, id: &str) -> bool {
    let parts: Vec<&str> = entry.split('/').collect();
    parts.len() == 4 && parts[0] == "app" && parts[1] == id && parts[2..].iter().all(|p| !p.is_empty())
}

/// What an account's reading says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// No AccountsService, or no such account in it: no control.
    NoService,
    /// AccountsService has no interface files of malcontent: no control.
    NoInterface,
    /// What the account has; an administrator's is always none.
    Limits(Limits),
    /// The service answered what cannot be read, or refused: the strictest.
    Unreadable,
}

impl Control {
    /// The limits that count: the strictest for an unreadable answer, none for no control.
    fn effective(&self) -> Limits {
        match self {
            Self::Limits(limits) => limits.clone(),
            Self::Unreadable => Limits {
                oars: oars_for_age(0),
                install: false,
                install_system: false,
                ..Limits::default()
            },
            Self::NoService | Self::NoInterface => Limits::default(),
        }
    }

    /// Whether anything is limited.
    pub fn controlled(&self) -> bool {
        self.effective().controlled()
    }

    /// Whether an age limit is set: only then are the apps' ages needed.
    pub fn has_age(&self) -> bool {
        !self.effective().oars.is_empty()
    }

    /// Whether the app may be listed and run.
    pub fn allows(&self, info: &gio::AppInfo) -> bool {
        *self != Self::Unreadable && self.effective().allows(info) && self.allows_age(info)
    }

    /// Whether the age limit lets the app be: it has no say over an app the Loja's index does not
    /// know, or knows with no rating. An account with no age limit reads nothing.
    fn allows_age(&self, info: &gio::AppInfo) -> bool {
        let limits = self.effective();
        if !self.has_age() {
            return true;
        }
        let Some(id) = info.id() else { return true };
        let known = RATED.with(|ages| ages.borrow().get(crate::loja_index::key(&id)).cloned());
        let flatpak = flatpak_ids(info);
        if flatpak.is_empty() {
            return known.is_none_or(|levels| limits.allows_rating(Some(&levels)));
        }
        // a Flatpak: what either catalogue says, all of it, and no word at all is "no rating"
        let found: Vec<HashMap<String, String>> = known
            .into_iter()
            .chain(FLAT_RATED.with(|ages| flatpak.iter().filter_map(|id| ages.borrow().get(id).cloned()).collect::<Vec<_>>()))
            .collect();
        if found.is_empty() {
            return limits.allows_rating(None);
        }
        found.iter().all(|levels| limits.allows_rating(Some(levels)))
    }

    /// [`Limits::allows_rating`] for these limits.
    pub fn allows_rating(&self, rating: Option<&HashMap<String, String>>) -> bool {
        self.effective().allows_rating(rating)
    }

    /// Whether the account may install apps.
    pub fn may_install(&self) -> bool {
        self.effective().may_install()
    }

    /// Whether the account may install apps system-wide, as the Loja's Flatpak does:
    /// malcontent keeps that permission apart from the account's own.
    pub fn may_install_system(&self) -> bool {
        let limits = self.effective();
        limits.install && limits.install_system
    }

    /// Whether AppImage and the AUR may be used: not in an account with control.
    pub fn allows_outside_sources(&self) -> bool {
        !self.controlled()
    }
}

/// An account's Controle parental, followed. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    connection: Option<gio::DBusConnection>,
    uid: u32,
    control: RefCell<Control>,
    path: RefCell<Option<String>>,
    ready: Cell<bool>,
    asked: Cell<u64>,
    /// An unreadable answer is asked again in a moment.
    again: Cell<bool>,
    error: RefCell<Option<String>>,
    changed: Box<dyn Fn(&Source)>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Source {
    /// Starts following the account of `uid` on the bus `connection` is on, calling `changed`
    /// each time what is kept, or the last error, changes. Until the first answer (a few
    /// milliseconds) nothing is known, and no control is applied; without a bus there is no service.
    pub fn start(
        connection: Option<&gio::DBusConnection>,
        uid: u32,
        changed: impl Fn(&Source) + 'static,
    ) -> Self {
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            uid,
            control: RefCell::new(Control::NoService),
            path: RefCell::default(),
            ready: Cell::new(connection.is_none()),
            asked: Cell::default(),
            again: Cell::default(),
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
        follow(ACCOUNTS, PROPERTIES, "PropertiesChanged", None);
        *source.0.subscriptions.borrow_mut() = subscriptions;
        source.refresh();
        source
    }

    pub fn control(&self) -> Control {
        self.0.control.borrow().clone()
    }

    /// Whether the service was asked once.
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
            let (path, control) = read(&connection, this.0.uid).await;
            // an older reading may end after a newer one
            if this.0.asked.get() != asked {
                return;
            }
            let first = !this.0.ready.replace(true);
            *this.0.path.borrow_mut() = path;
            if control == Control::Unreadable {
                this.ask_again();
            }
            let changed = first | (this.0.control.replace(control.clone()) != control);
            if changed {
                (this.0.changed)(&this);
            }
        });
    }

    /// A service that was stuck says nothing when it is back: while its answer cannot be read, it
    /// is asked again, so that nobody is left with the strictest limits for the whole session.
    fn ask_again(&self) {
        if self.0.again.replace(true) {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        glib::spawn_future_local(async move {
            glib::timeout_future_seconds(AGAIN_S).await;
            if let Some(inner) = weak.upgrade() {
                inner.again.set(false);
                Source(inner).refresh();
            }
        });
    }

    /// Asks for `limits`: only what differs from what is kept is written, `AppFilter` last (the
    /// service tells the readers once it changes). The call allows the interactive
    /// authorization: the session's polkit agent asks the administrator's password, which
    /// polkit then keeps for a few minutes.
    pub fn set(&self, limits: &Limits) {
        let (Some(connection), Some(path)) = (self.0.connection.clone(), self.0.path.borrow().clone()) else {
            return;
        };
        let kept = match &*self.0.control.borrow() {
            Control::Limits(limits) => limits.clone(),
            _ => Limits::default(),
        };
        let changes: Vec<(&str, Variant)> = [
            ("OarsFilter", limits.oars != kept.oars, limits.oars_filter()),
            (
                "AllowUserInstallation",
                limits.install != kept.install,
                limits.install.to_variant(),
            ),
            (
                "AllowSystemInstallation",
                limits.install_system != kept.install_system,
                limits.install_system.to_variant(),
            ),
            (
                "AppFilter",
                limits.app_filter() != kept.app_filter(),
                limits.app_filter(),
            ),
        ]
        .into_iter()
        .filter_map(|(name, differs, value)| differs.then_some((name, value)))
        .collect();
        if self.0.error.take().is_some() {
            (self.0.changed)(self);
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            for (name, value) in changes {
                let reply = connection
                    .call_future(
                        Some(ACCOUNTS),
                        &path,
                        PROPERTIES,
                        "Set",
                        Some(&(INTERFACE, name, value).to_variant()),
                        None,
                        gio::DBusCallFlags::NO_AUTO_START
                            | gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
                        CHANGE_TIMEOUT_MS,
                    )
                    .await;
                if let Err(mut error) = reply {
                    let kind = gio::DBusError::remote_error(&error).unwrap_or_default();
                    gio::DBusError::strip_remote_error(&mut error);
                    eprintln!("{} {}", gettext("Koema Shell: contas:"), error.message());
                    *this.0.error.borrow_mut() = Some(refusal_text(&kind, error.message()));
                    (this.0.changed)(&this);
                    break;
                }
            }
            // the page shows what the service has, which it may have kept
            this.refresh();
        });
    }
}

/// The account of `uid`'s object path and what it has.
async fn read(connection: &gio::DBusConnection, uid: u32) -> (Option<String>, Control) {
    let call = |path: &str, interface: &str, method: &str, args: Variant| {
        connection.call_future(
            Some(ACCOUNTS),
            path,
            interface,
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        )
    };
    // a computer busy with the login may be slow to answer: the strictest would empty the menu of
    // somebody nobody limited, so it is asked again before
    let ask = async |path: &str, interface: &str, method: &str, args: Variant| {
        let mut reply = call(path, interface, method, args.clone()).await;
        for _ in 0..3 {
            if !matches!(&reply, Err(error) if error.matches(gio::IOErrorEnum::TimedOut)) {
                break;
            }
            reply = call(path, interface, method, args.clone()).await;
        }
        reply
    };
    let found = match ask(ACCOUNTS_PATH, ACCOUNTS, "FindUserById", (i64::from(uid),).to_variant()).await {
        // a service that is there and does not answer is not "no service"
        Err(error) if error.matches(gio::IOErrorEnum::TimedOut) => return (None, Control::Unreadable),
        found => found.ok(),
    };
    let Some(path) = found
        .and_then(|found| found.get::<(glib::variant::ObjectPath,)>())
        .map(|found| found.0.to_string())
    else {
        return (None, Control::NoService);
    };
    let found = Some(path.clone());
    // the account's type: an administrator is not controlled
    let kind = ask(&path, PROPERTIES, "Get", (USER, "AccountType").to_variant()).await;
    let administrator = kind
        .ok()
        .and_then(|reply| reply.get::<(Variant,)>()?.0.get::<i32>())
        == Some(1);
    let control = match ask(&path, PROPERTIES, "GetAll", (INTERFACE,).to_variant()).await {
        Err(error) => match gio::DBusError::remote_error(&error).as_deref() {
            Some(
                "org.freedesktop.DBus.Error.InvalidArgs"
                | "org.freedesktop.DBus.Error.UnknownInterface"
                | "org.freedesktop.Accounts.User.UnknownInterface",
            ) => Control::NoInterface,
            Some(
                "org.freedesktop.DBus.Error.ServiceUnknown" | "org.freedesktop.DBus.Error.NameHasNoOwner",
            ) => Control::NoService,
            _ => Control::Unreadable,
        },
        Ok(reply) => reply
            .get::<(HashMap<String, Variant>,)>()
            .and_then(|(values,)| parse(&values))
            .map_or(Control::Unreadable, Control::Limits),
    };
    let control = match control {
        Control::Limits(_) | Control::Unreadable if administrator => Control::Limits(Limits::default()),
        other => other,
    };
    (found, control)
}

/// The limits in `values`, as libmalcontent reads them: what is missing has its default, but
/// `AppFilter` is the one the service leaves out when it denies the reading. `None` for an
/// answer of another type or another rating kind.
fn parse(values: &HashMap<String, Variant>) -> Option<Limits> {
    let (allowlist, mut list) = values.get("AppFilter")?.get::<(bool, Vec<String>)>()?;
    let (kind, oars) = match values.get("OarsFilter") {
        Some(value) => value.get::<(String, HashMap<String, String>)>()?,
        None => (KIND.to_owned(), HashMap::new()),
    };
    if kind != "oars-1.0" && kind != "oars-1.1" {
        return None;
    }
    let flag = |name: &str, default: bool| match values.get(name) {
        Some(value) => value.get::<bool>(),
        None => Some(default),
    };
    let show_unrated = list.contains(&SHOW_UNRATED.to_owned());
    list.retain(|entry| entry != SHOW_UNRATED);
    Some(Limits {
        allowlist,
        list,
        oars: oars.into_iter().collect(),
        install: flag("AllowUserInstallation", true)?,
        install_system: flag("AllowSystemInstallation", false)?,
        show_unrated,
    })
}

thread_local! {
    /// The rated apps of the Loja's index by menu entry, once read (only for an account with an age).
    static RATED: RefCell<HashMap<String, HashMap<String, String>>> = RefCell::default();
    /// The same for the apps only Flathub's catalogue has, by Flatpak id.
    static FLAT_RATED: RefCell<HashMap<String, HashMap<String, String>>> = RefCell::default();
    static AGES_ASKED: Cell<bool> = const { Cell::new(false) };
    static SESSION: RefCell<Option<Source>> = const { RefCell::new(None) };
    #[allow(clippy::type_complexity)]
    static WATCHERS: RefCell<Vec<Rc<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
}

/// Starts following the session user's own Controle parental on `connection` (the shell, once).
pub fn start_session(connection: Option<&gio::DBusConnection>, uid: u32) {
    let source = Source::start(connection, uid, |_| {
        notify();
        // an account with an age needs the apps' ages; one with none reads and pays nothing
        if current().has_age() {
            ask_ages();
        }
    });
    SESSION.with(|session| *session.borrow_mut() = Some(source));
}

fn notify() {
    let watchers: Vec<_> = WATCHERS.with(|all| all.borrow().clone());
    for watcher in watchers {
        watcher();
    }
}

/// Keeps the ages of the rated apps among `records`, and those Flathub's catalogue says (`flat`),
/// and tells the watchers when they changed.
pub fn set_ages(records: &[crate::loja_index::Record], flat: &[crate::loja_index::Aged]) {
    let flat: HashMap<String, HashMap<String, String>> =
        flat.iter().map(|age| (age.id.clone(), age.levels.iter().cloned().collect())).collect();
    let flat_changed = FLAT_RATED.with(|kept| kept.replace(flat.clone())) != flat;
    let ages: HashMap<_, _> = records
        .iter()
        .filter(|record| !record.entry.is_empty())
        .filter_map(|record| Some((record.entry.clone(), record.levels()?)))
        .collect();
    if RATED.with(|kept| kept.replace(ages.clone())) != ages || flat_changed {
        notify();
    }
}

/// Reads the Loja's index, once, off the main loop. An account that may not install has no Menu
/// reading it for the group "Na Loja", so it also has the Loja write it, once per catalogue; an
/// account that may install gets the ages from the Menu's own reading ([`set_ages`]), so that
/// two writers never meet.
fn ask_ages() {
    use crate::loja_index as index;
    if AGES_ASKED.replace(true) {
        return;
    }
    glib::spawn_future_local(async move {
        let read = || index::read_with_ages(&index::path()).map(|(_, records, ages)| (records, ages));
        if let Ok(Some((records, ages))) = gio::spawn_blocking(read).await {
            set_ages(&records, &ages);
        }
        if current().may_install() {
            return;
        }
        let wrote = gio::spawn_blocking(|| index::write_again(&index::path(), &index::catalogue_dir(), "koema-loja")).await;
        if wrote.is_ok_and(|wrote| wrote) {
            if let Ok(Some((records, ages))) = gio::spawn_blocking(read).await {
                set_ages(&records, &ages);
            }
        }
    });
}

/// The session user's own limits; no control until [`start_session`].
pub fn current() -> Control {
    SESSION.with(|session| {
        session
            .borrow()
            .as_ref()
            .map_or(Control::NoService, Source::control)
    })
}

/// Whether the session's reader has had its first answer (also true with none started: nothing
/// is limited then).
pub fn session_ready() -> bool {
    SESSION.with(|session| session.borrow().as_ref().is_none_or(Source::ready))
}

/// Calls `watcher` each time the session user's limits change.
pub fn on_change(watcher: impl Fn() + 'static) {
    WATCHERS.with(|all| all.borrow_mut().push(Rc::new(watcher)));
}
