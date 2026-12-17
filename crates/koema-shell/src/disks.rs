//! The aviso of a USB stick or an external disk: the Koema Shell follows UDisks2 on
//! the system bus (its object manager, through [`crate::system_objects`]) and, when a drive that
//! is removable or on USB gets a file system the session did not have when it started, posts one
//! Notificação of its own with `Notify` on the session bus, as any app does (so the Não perturbe
//! sends it to the Histórico). One per drive, not per partition. "Abrir" mounts the first file
//! system through UDisks2 (nothing is asked of the active local session: UDisks2's own polkit
//! rule allows it) and opens the mount point in the file manager; "Ejetar" unmounts all the
//! drive's file systems, then ejects or powers it off, and says when it is safe to remove.
//!
//! What was plugged in before the session started gets no notice at all, not even a summary: the
//! file manager lists it. A volume that is encrypted is handed to the file manager as it is: the
//! file manager asks for the password. Without UDisks2 nothing is said or done.
//!
//! Whatever UDisks2 answers is said in the Shell's own words, never as the D-Bus error.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gio::prelude::*;
use glib::{Variant, variant::ToVariant};

use crate::{
    notifications::{
        cut,
        dbus::{NAME, PATH},
    },
    system_objects::{Objects, Properties, Tree},
};

const UDISKS: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
/// The icon of the Notificação.
pub const ICON: &str = "drive-removable-media-symbolic";
/// Where the file manager is sent for a volume that needs its password: it lists the volumes,
/// and asks the password when one is clicked.
pub const VOLUMES: &str = "computer:///";
/// How long `Notify` is waited for.
const NOTIFY_TIMEOUT_MS: i32 = 2000;
/// How long a mount or an unmount is waited for (a slow stick).
const WORK_TIMEOUT_MS: i32 = 60_000;
/// The most letters of a name: it comes from the disk.
const MAX_NAME: usize = 60;

/// A drive the Shell tells of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The drive's object path.
    pub drive: String,
    /// What the user knows it by: its label, else its size and model.
    pub name: String,
    /// The first of its blocks that has a file system, or is encrypted.
    pub block: String,
    pub encrypted: bool,
}

/// The texts of the Notificação of a drive that was plugged in.
pub fn notice_texts(name: &str, encrypted: bool) -> (String, String) {
    let body = if encrypted {
        format!(
            "{name}\n{}",
            gettext("Protegido por senha: o gerenciador de arquivos a pede ao abrir.")
        )
    } else {
        name.to_owned()
    };
    (gettext("Disco conectado"), body)
}

/// What to say when `error` (the name UDisks2 gave) made the disk not mount or not eject.
pub fn reason(error: &str) -> String {
    match error.rsplit('.').next().unwrap_or_default() {
        "DeviceBusy" => {
            gettext("Há arquivos em uso no disco. Feche os programas que os usam e tente de novo.")
        }
        "NotAuthorized" | "NotAuthorizedCanObtain" | "NotAuthorizedDismissed" => {
            gettext("O sistema não permitiu a operação para esta sessão.")
        }
        "NotSupported" | "UnknownFilesystemType" => {
            gettext("O sistema de arquivos deste disco não é reconhecido.")
        }
        _ => gettext("O sistema não conseguiu terminar a operação."),
    }
}

/// The drives in `tree` that are removable or on USB, not of the system, not ignored, with a file
/// system (or a volume to unlock) not behind another block. Empty card readers are not there.
pub fn found(tree: &Tree) -> BTreeMap<String, Found> {
    let flag = |properties: Option<&Properties>, name: &str| {
        properties
            .and_then(|properties| properties.get(name))
            .and_then(Variant::get::<bool>)
            .unwrap_or(false)
    };
    let text = |properties: Option<&Properties>, name: &str| {
        properties
            .and_then(|properties| properties.get(name))
            .and_then(|value| value.str().map(str::to_owned))
            .unwrap_or_default()
    };
    let mut paths: Vec<&String> = tree.keys().collect();
    paths.sort();
    let mut drives: BTreeMap<String, Found> = BTreeMap::new();
    let mut labelled: HashSet<String> = HashSet::new();
    for path in paths {
        let interfaces = &tree[path];
        let block = interfaces.get(BLOCK);
        let (filesystem, encrypted) = (
            interfaces.contains_key(FILESYSTEM),
            interfaces.contains_key(ENCRYPTED),
        );
        if block.is_none()
            || !(filesystem || encrypted)
            || flag(block, "HintSystem")
            || flag(block, "HintIgnore")
        {
            continue;
        }
        let drive = text(block, "Drive");
        let Some(properties) = tree.get(&drive).and_then(|drive| drive.get(DRIVE)) else {
            continue;
        };
        let properties = Some(properties);
        let external = flag(properties, "Removable")
            || flag(properties, "MediaRemovable")
            || text(properties, "ConnectionBus") == "usb";
        if !external {
            continue;
        }
        let label = text(block, "IdLabel");
        let entry = drives.entry(drive.clone()).or_insert_with(|| {
            let size = properties
                .and_then(|properties| properties.get("Size"))
                .and_then(Variant::get::<u64>)
                .unwrap_or(0);
            let model = [text(properties, "Vendor"), text(properties, "Model")]
                .iter()
                .map(|part| part.trim())
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            // until a label is known: "Disco de 16 GB (SanDisk Cruzer)"
            let mut name = gettext("Disco de ") + &glib::format_size(size);
            if !model.is_empty() {
                name.push_str(&format!(" ({})", cut(&model, MAX_NAME)));
            }
            Found {
                drive,
                name,
                block: path.clone(),
                encrypted: !filesystem,
            }
        });
        // the first label there is names the drive
        if !label.is_empty() && labelled.insert(entry.drive.clone()) {
            entry.name = cut(&label, MAX_NAME);
        }
    }
    drives
}

/// `"/run/media/x/STICK"`, the first mount point of the block at `path`, if it is mounted.
fn mount_point(tree: &Tree, path: &str) -> Option<String> {
    let points = tree
        .get(path)?
        .get(FILESYSTEM)?
        .get("MountPoints")?
        .get::<Vec<Vec<u8>>>()?;
    let point = points.into_iter().next()?;
    Some(String::from_utf8_lossy(point.strip_suffix(&[0]).unwrap_or(&point)).into_owned())
}

/// The file systems of `drive` that are mounted, also those inside an unlocked volume of it.
fn mounted(tree: &Tree, drive: &str) -> Vec<String> {
    let mut paths: Vec<&String> = tree.keys().collect();
    paths.sort();
    let drive_of = |path: &str| -> Option<String> {
        let block = tree.get(path)?.get(BLOCK)?;
        let own = block.get("Drive")?.str()?.to_owned();
        if own != "/" {
            return Some(own);
        }
        let backing = block.get("CryptoBackingDevice")?.str()?.to_owned();
        tree.get(&backing)?
            .get(BLOCK)?
            .get("Drive")?
            .str()
            .map(str::to_owned)
    };
    paths
        .into_iter()
        .filter(|path| mount_point(tree, path).is_some() && drive_of(path).as_deref() == Some(drive))
        .cloned()
        .collect()
}

/// The program of the system for folders opens `uri`.
pub fn open_in_file_manager(uri: &str) {
    // a program the Controle parental blocks does not open it, and nothing else does instead
    let manager = gio::AppInfo::default_for_type("inode/directory", false);
    if manager.as_ref().is_some_and(|app| !crate::accounts::parental::current().allows(app)) {
        return;
    }
    let launched = manager
        .map(|app| app.launch_uris(&[uri], None::<&gio::AppLaunchContext>))
        .unwrap_or_else(|| gio::AppInfo::launch_default_for_uri(uri, None::<&gio::AppLaunchContext>));
    if let Err(error) = launched {
        eprintln!("{} {error}", gettext("Koema Shell: discos:"));
    }
}

/// The watch on UDisks2. Dropping it stops it.
pub struct Notice(Rc<Inner>);

struct Inner {
    objects: Objects,
    session: gio::DBusConnection,
    system: gio::DBusConnection,
    /// What "Abrir" does with the address of a folder.
    opener: Box<dyn Fn(&str)>,
    /// Whether the first list of UDisks2 was read: what it held is not told of.
    ready: std::cell::Cell<bool>,
    /// The drives told of, or there before: until they are gone.
    told: RefCell<HashSet<String>>,
    /// The id the server gave the Notificação of each drive.
    shown: RefCell<HashMap<String, u32>>,
    heard: RefCell<Option<gio::SignalSubscription>>,
}

impl Notice {
    /// Starts watching UDisks2 on `system` (none: nothing is ever looked for) and posting on
    /// `session`; `opener` is what "Abrir" does with the folder's address (`file:///...`, or
    /// [`VOLUMES`] for an encrypted volume).
    pub fn start(
        session: &gio::DBusConnection,
        system: Option<&gio::DBusConnection>,
        opener: impl Fn(&str) + 'static,
    ) -> Option<Self> {
        let system = system?;
        let inner = Rc::new_cyclic(|weak: &std::rc::Weak<Inner>| {
            let weak = weak.clone();
            let objects = Objects::start(system, UDISKS, ROOT, move || {
                if let Some(inner) = weak.upgrade() {
                    inner.changed();
                }
            });
            Inner {
                objects,
                session: session.clone(),
                system: system.clone(),
                opener: Box::new(opener),
                ready: Default::default(),
                told: RefCell::default(),
                shown: RefCell::default(),
                heard: RefCell::default(),
            }
        });
        let weak = Rc::downgrade(&inner);
        let heard = session.subscribe_to_signal(
            None,
            Some(NAME),
            Some("ActionInvoked"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let (Some(inner), Some((id, key))) =
                    (weak.upgrade(), signal.parameters.get::<(u32, String)>())
                else {
                    return;
                };
                inner.acted(id, &key);
            },
        );
        *inner.heard.borrow_mut() = Some(heard);
        Some(Self(inner))
    }

    /// The id the server gave the Notificação of `drive`, once it answered.
    pub fn shown(&self, drive: &str) -> Option<u32> {
        self.0.shown.borrow().get(drive).copied()
    }
}

impl Inner {
    /// UDisks2's objects changed: tell of the drives that are new.
    fn changed(self: &Rc<Self>) {
        let Some(now) = self.objects.with(found) else {
            // the service is gone: what comes with it is what was there
            self.ready.set(false);
            return;
        };
        if !self.ready.replace(true) {
            *self.told.borrow_mut() = now.keys().cloned().collect();
            return;
        }
        let mut told = self.told.borrow_mut();
        told.retain(|drive| now.contains_key(drive));
        // a drive that is gone takes its notice with it (its buttons would do nothing, and the
        // id is all the Shell had to tell whose they are); plugged in again it is a new one
        let mut gone = Vec::new();
        self.shown.borrow_mut().retain(|drive, id| {
            let stays = now.contains_key(drive);
            if !stays {
                gone.push(*id);
            }
            stays
        });
        for id in gone {
            self.close(id);
        }
        let new: Vec<Found> = now
            .into_values()
            .filter(|found| told.insert(found.drive.clone()))
            .collect();
        drop(told);
        for found in new {
            let (summary, body) = notice_texts(&found.name, found.encrypted);
            self.post(&found.drive, summary, body, true);
        }
    }

    /// The user chose `key` of the Notificação `id`.
    fn acted(self: &Rc<Self>, id: u32, key: &str) {
        let drive = (self.shown.borrow().iter())
            .find(|(_, shown)| **shown == id)
            .map(|(drive, _)| drive.clone());
        let Some(found) = drive.and_then(|drive| self.objects.with(found)?.remove(&drive)) else {
            return;
        };
        let this = self.clone();
        match key {
            "abrir" => {
                glib::spawn_future_local(async move { this.open(found, 3).await });
            }
            "ejetar" => {
                glib::spawn_future_local(async move { this.eject(found).await });
            }
            _ => {}
        }
    }

    async fn open(self: Rc<Self>, found: Found, retries: u8) {
        if found.encrypted {
            (self.opener)(VOLUMES);
            return;
        }
        let uri = |point: &str| gio::File::for_path(point).uri().to_string();
        if let Some(point) = self
            .objects
            .with(|tree| mount_point(tree, &found.block))
            .flatten()
        {
            (self.opener)(&uri(&point));
            return;
        }
        match call(&self.system, &found.block, FILESYSTEM, "Mount").await {
            Ok(reply) => {
                if let Some((point,)) = reply.get::<(String,)>() {
                    (self.opener)(&uri(&point));
                }
            }
            // the file manager's own volume monitor mounted it a moment before: its mount
            // point is in the list as soon as UDisks2 tells it
            Err((error, _)) if error.ends_with("AlreadyMounted") && retries > 0 => {
                glib::timeout_future(Duration::from_millis(300)).await;
                if let Some(found) = self.objects.with(found_again(&found)).flatten() {
                    Box::pin(self.open(found, retries - 1)).await;
                }
            }
            Err((error, _)) => {
                let summary = gettext("Não foi possível abrir {name}").replace("{name}", &found.name);
                self.post(&found.drive, summary, reason(&error), true);
            }
        }
    }

    async fn eject(self: Rc<Self>, found: Found) {
        let failed = |error: String| {
            let summary = gettext("Não foi possível ejetar {name}").replace("{name}", &found.name);
            self.post(&found.drive, summary, reason(&error), true);
        };
        let mounted = self
            .objects
            .with(|tree| mounted(tree, &found.drive))
            .unwrap_or_default();
        for block in mounted {
            if let Err((error, _)) = call(&self.system, &block, FILESYSTEM, "Unmount").await {
                return failed(error);
            }
        }
        let flag = |name: &str| {
            self.objects
                .with(|tree| tree.get(&found.drive)?.get(DRIVE)?.get(name)?.get::<bool>())
                .flatten()
                .unwrap_or(false)
        };
        let method = if flag("Ejectable") {
            Some("Eject")
        } else if flag("CanPowerOff") {
            Some("PowerOff")
        } else {
            None
        };
        if let Some(method) = method
            && let Err((error, _)) = call(&self.system, &found.drive, DRIVE, method).await
        {
            return failed(error);
        }
        let summary = gettext("Pode remover {name} com segurança").replace("{name}", &found.name);
        self.post(
            &found.drive,
            summary,
            gettext("O disco já pode ser tirado do computador."),
            false,
        );
    }

    /// Closes the Notificação `id`, from the Aviso and from the Histórico.
    fn close(&self, id: u32) {
        let session = self.session.clone();
        glib::spawn_future_local(async move {
            let closed = session
                .call_future(
                    Some(NAME),
                    PATH,
                    NAME,
                    "CloseNotification",
                    Some(&(id,).to_variant()),
                    None,
                    gio::DBusCallFlags::NO_AUTO_START,
                    NOTIFY_TIMEOUT_MS,
                )
                .await;
            if let Err(error) = closed {
                eprintln!("{} {error}", gettext("Koema Shell: discos:"));
            }
        });
    }

    /// Posts a Notificação for `drive`, in the place of the one before if it is there.
    fn post(self: &Rc<Self>, drive: &str, summary: String, body: String, actions: bool) {
        let mut hints: HashMap<String, Variant> = HashMap::new();
        if actions {
            // "Ejetar" stays offered after "Abrir"
            hints.insert("resident".to_owned(), true.to_variant());
        }
        let buttons = actions;
        let actions = if actions {
            vec![
                "abrir".to_owned(),
                gettext("Abrir"),
                "ejetar".to_owned(),
                gettext("Ejetar"),
            ]
        } else {
            Vec::new()
        };
        // one with no buttons is nobody's to close when the drive goes (the drive often goes right
        // as it is said): not kept, and at once, as the drive's going can come before the reply
        let replaces = if buttons {
            self.shown.borrow().get(drive).copied()
        } else {
            self.shown.borrow_mut().remove(drive)
        }
        .unwrap_or(0);
        let args = (
            "Koema Shell",
            replaces,
            ICON,
            summary,
            body,
            actions,
            hints,
            -1i32,
        )
            .to_variant();
        let (this, drive) = (self.clone(), drive.to_owned());
        glib::spawn_future_local(async move {
            let told = this
                .session
                .call_future(
                    Some(NAME),
                    PATH,
                    NAME,
                    "Notify",
                    Some(&args),
                    None,
                    gio::DBusCallFlags::NO_AUTO_START,
                    NOTIFY_TIMEOUT_MS,
                )
                .await
                .map(|reply| reply.get::<(u32,)>());
            match told {
                Ok(Some((id,))) if buttons => {
                    this.shown.borrow_mut().insert(drive, id);
                }
                Ok(_) => {}
                Err(error) => eprintln!("{} {error}", gettext("Koema Shell: discos:")),
            }
        });
    }
}

/// The same drive read again from `tree`.
fn found_again(old: &Found) -> impl FnOnce(&Tree) -> Option<Found> + '_ {
    move |tree| found(tree).remove(&old.drive)
}

/// Calls `method` of `interface` on the UDisks2 object `path`, with no options; the error is the
/// name UDisks2 gave it and its message.
async fn call(
    system: &gio::DBusConnection,
    path: &str,
    interface: &str,
    method: &str,
) -> Result<Variant, (String, String)> {
    let options: HashMap<String, Variant> = HashMap::new();
    system
        .call_future(
            Some(UDISKS),
            path,
            interface,
            method,
            Some(&(options,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            WORK_TIMEOUT_MS,
        )
        .await
        .map_err(|mut error| {
            let name = gio::DBusError::remote_error(&error)
                .map(|name| name.to_string())
                .unwrap_or_default();
            gio::DBusError::strip_remote_error(&mut error);
            (name, error.message().to_owned())
        })
}
