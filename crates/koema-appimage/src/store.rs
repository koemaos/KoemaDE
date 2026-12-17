//! The AppImages the Loja keeps: one folder per app in `$XDG_DATA_HOME/koema/appimages/<id>/` with
//! the file, the icon and `registro.json`, and a menu entry the Loja writes in
//! `$XDG_DATA_HOME/applications/`. The Loja and the Painel both write here, so every change is made
//! under a lock on a file of its own (`.lock`: the record is replaced by a rename, which would
//! change what a lock on it holds) and every file is written to a temporary one in the same folder,
//! synced, then renamed.
//!
//! Nothing here trusts what is on disk: the record is checked against the folder it is in, no file
//! may be a link, and removal deletes only names it can account for.

use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use gettextrs::gettext;
use glib::{Checksum, ChecksumType};
use serde::{Deserialize, Serialize};

use crate::{
    answer::*,
    confine::Info,
    desktop::{self, EntryFields, MARKER, clean_text, make_id, valid_id},
    error::Error,
    forge::shown_version,
    icon,
    reader::valid_update_info,
};

/// Version of `registro.json`.
pub const FORMAT: u32 = 2;
pub const APP_FILE: &str = "app.AppImage";
pub const ICON_FILE: &str = "icon.png";
pub const RECORD_FILE: &str = "registro.json";
const LOCK_FILE: &str = ".lock";
const TEMP_FILE: &str = ".app.tmp";
const INCOMING: &str = ".incoming";
/// Bytes of the record, and of a menu entry read back.
const MAX_RECORD_BYTES: u64 = 64 * 1024;
/// The largest file kept.
pub const MAX_KEPT_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_CAME_FROM: usize = 2048;
const MAX_ENTRIES_SCANNED: usize = 20_000;

/// The forges a new version can come from (glossary: Origem).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Forge {
    Github,
    Gitlab,
    Codeberg,
}

/// The Origem of an app: where its new versions come from. `project` is `owner/name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub forge: Forge,
    pub project: String,
}

impl Origin {
    pub fn valid(&self) -> bool {
        let parts: Vec<&str> = self.project.split('/').collect();
        (2..=5).contains(&parts.len())
            && parts.iter().all(|p| {
                !p.is_empty()
                    && !p.starts_with('.')
                    && p.len() <= 100
                    && p.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            })
    }
}

/// `registro.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub format: u32,
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    /// Lowercase hexadecimal SHA-256 of the kept file.
    pub sha256: String,
    pub size: u64,
    /// Seconds since 1970-01-01 UTC.
    pub added: u64,
    /// The path or the address the file was taken from, for the person to read.
    pub came_from: String,
    pub origin: Option<Origin>,
    /// The `.upd_info` of the file: what the update by Origem reads.
    pub update_info: Option<String>,
    /// File names inside the app's folder, never paths.
    pub file: String,
    pub icon: Option<String>,
    /// Where the menu entry is: always `entry_path(id)`.
    pub entry: String,
    /// The release the file is from, and when it was published (seconds since 1970): what the
    /// update compares against. Both are `None` for a file that came from the disk.
    pub tag: Option<String>,
    pub published: Option<i64>,
    /// The name the file had where it came from; its shape finds the file of the next release.
    pub asset: Option<String>,
    /// The file the app had before the last update, until it opens once.
    pub previous: Option<Previous>,
    /// Written before the new file is renamed in: what the record becomes when it is. A record
    /// read with a `next` is finished or undone by `heal`.
    #[serde(default)]
    pub next: Option<Next>,
}

/// What `revert` needs to put the previous version back as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Previous {
    pub file: String,
    pub sha256: String,
    pub size: u64,
    pub version: Option<String>,
    pub tag: Option<String>,
    pub published: Option<i64>,
    pub asset: Option<String>,
}

/// The record of the file that is about to take the place of the kept one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Next {
    pub sha256: String,
    pub size: u64,
    pub version: Option<String>,
    pub tag: Option<String>,
    pub published: Option<i64>,
    pub asset: Option<String>,
    pub update_info: Option<String>,
}

/// Where a kept file comes from, besides the file.
#[derive(Debug, Clone, Default)]
pub struct Provenance {
    pub came_from: String,
    pub origin: Option<Origin>,
    pub tag: Option<String>,
    pub published: Option<i64>,
    pub asset: Option<String>,
}

/// How `keep_with` takes the file in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// A second copy; the source stays.
    Copy,
    /// A rename: the source must be in `incoming()`, on the same disk. Nothing is copied.
    Move,
}

/// One folder of the store: its id and the record, or why it is not usable.
#[derive(Debug)]
pub struct Listed {
    pub id: String,
    pub record: Result<Record, Error>,
}

/// Whether removal also takes the app's data that the Loja can account for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Data {
    Keep,
    Delete,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Removal {
    /// The app's data that was left in the folder because it was not asked for.
    pub kept_data: Vec<String>,
    /// Names in the folder that are not ours or could not be removed; the folder stays with them.
    pub left: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Store {
    data_home: PathBuf,
    system_data_dirs: Vec<PathBuf>,
}

pub(crate) fn ctx(what: String) -> impl FnOnce(std::io::Error) -> Error {
    move |e| Error::io(what, e)
}

fn is_hex_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && ![RECORD_FILE, LOCK_FILE, TEMP_FILE].contains(&name)
        && !name.chars().any(|c| c == '/' || c == '\0' || c.is_control())
}

pub(crate) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Temporary file in the same folder, synced, renamed over `path`, then the folder synced.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    let dir = path.parent().expect("a file has a folder");
    let temp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap().to_string_lossy(),
        std::process::id()
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        sync_dir(dir)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub(crate) fn plain_file(path: &Path) -> Result<fs::Metadata, Error> {
    let meta = fs::symlink_metadata(path).map_err(ctx(gettext("examinar um arquivo do aplicativo")))?;
    if meta.is_file() {
        Ok(meta)
    } else {
        Err(Error::NotRegular)
    }
}

/// SHA-256 of what is read, and its length; when `copy` is given, what is read is also written there.
pub(crate) fn hash(from: &mut impl Read, mut copy: Option<&mut File>) -> Result<(String, u64), Error> {
    let mut sum = Checksum::new(ChecksumType::Sha256).expect("glib has SHA-256");
    let (mut buf, mut total) = (vec![0u8; 256 * 1024], 0u64);
    loop {
        let n = from.read(&mut buf).map_err(ctx(gettext("ler o arquivo")))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_KEPT_BYTES {
            return Err(Error::TooLarge);
        }
        sum.update(&buf[..n]);
        if let Some(out) = copy.as_mut() {
            out.write_all(&buf[..n])
                .map_err(ctx(gettext("guardar o arquivo")))?;
        }
    }
    Ok((sum.string().unwrap_or_default().to_string(), total))
}

impl Store {
    /// `data_home` is `$XDG_DATA_HOME`; `system_data_dirs` are the folders whose `applications/`
    /// hold the installed entries (only read, to keep a window class from taking another app's place).
    pub fn new(data_home: PathBuf, system_data_dirs: Vec<PathBuf>) -> Self {
        Store {
            data_home,
            system_data_dirs,
        }
    }

    /// The person's own folders (the only constructor that looks at the environment).
    pub fn user() -> Self {
        Store::new(glib::user_data_dir(), glib::system_data_dirs())
    }

    pub(crate) fn root(&self) -> PathBuf {
        self.data_home.join("koema").join("appimages")
    }

    pub fn folder(&self, id: &str) -> PathBuf {
        self.root().join(id)
    }

    pub fn entry_path(&self, id: &str) -> PathBuf {
        self.data_home
            .join("applications")
            .join(format!("koema-appimage-{id}.desktop"))
    }

    pub(crate) fn lock(&self, exclusive: bool) -> Result<File, Error> {
        let root = self.root();
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)
            .map_err(ctx(gettext("criar a pasta dos AppImages")))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(root.join(LOCK_FILE))
            .map_err(ctx(gettext("abrir a trava dos AppImages")))?;
        let locked = if exclusive {
            lock.lock()
        } else {
            lock.lock_shared()
        };
        locked.map_err(ctx(gettext("esperar a trava dos AppImages")))?;
        Ok(lock)
    }

    fn class_taken(&self, class: &str) -> bool {
        let class = class.to_ascii_lowercase();
        let dirs = std::iter::once(&self.data_home).chain(&self.system_data_dirs);
        for dir in dirs.map(|d| d.join("applications")) {
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for entry in entries.flatten().take(MAX_ENTRIES_SCANNED) {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name == format!("{class}.desktop") {
                    return true;
                }
                let mut text = String::new();
                let read = name.ends_with(".desktop")
                    && File::open(entry.path())
                        .and_then(|f| f.take(MAX_RECORD_BYTES).read_to_string(&mut text))
                        .is_ok();
                let taken = |l: &str| {
                    l.trim()
                        .strip_prefix("StartupWMClass=")
                        .is_some_and(|c| c.trim().eq_ignore_ascii_case(&class))
                };
                if read && text.lines().any(taken) {
                    return true;
                }
            }
        }
        false
    }

    /// The private folder (0700) where downloads wait: keeping one is a rename.
    pub fn incoming(&self) -> PathBuf {
        self.root().join(INCOMING)
    }

    /// Keeps `source` as a new app by copying it: see `keep_with`.
    pub fn keep(
        &self,
        source: &Path,
        info: &Info,
        came_from: &str,
        origin: Option<Origin>,
    ) -> Result<Record, Error> {
        let provenance = Provenance {
            came_from: came_from.to_string(),
            origin,
            ..Default::default()
        };
        self.keep_with(source, Placement::Copy, info, provenance)
    }

    /// Keeps `source` as a new app: takes the file in (without the executable bit), keeps the icon,
    /// writes the menu entry and, last, the record, hashing the file where it ends up. A failure in
    /// the middle removes what was written.
    pub fn keep_with(
        &self,
        source: &Path,
        placement: Placement,
        info: &Info,
        provenance: Provenance,
    ) -> Result<Record, Error> {
        // before opening: opening a FIFO waits for a writer for ever
        if !fs::metadata(source)
            .map_err(ctx(gettext("abrir o arquivo")))?
            .is_file()
        {
            return Err(Error::NotAppImage);
        }
        if placement == Placement::Move && source.parent() != Some(self.incoming().as_path()) {
            return Err(Error::NotKept);
        }
        let png = info
            .icon
            .as_deref()
            .map(icon::clean_png)
            .transpose()
            .map_err(Error::from)?;
        let _lock = self.lock(true)?;
        let base = make_id(&info.name);
        let mut id = base.clone();
        for n in 2.. {
            match fs::create_dir(self.folder(&id)) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => id = format!("{base}-{n}"),
                Err(e) => return Err(Error::io(gettext("criar a pasta do aplicativo"), e)),
            }
        }
        let record = self.keep_in(&id, source, placement, info, png.as_deref(), provenance);
        if record.is_err() {
            let _ = self.remove_named(&id, None, Data::Delete);
        }
        record
    }

    fn keep_in(
        &self,
        id: &str,
        source: &Path,
        placement: Placement,
        info: &Info,
        png: Option<&[u8]>,
        provenance: Provenance,
    ) -> Result<Record, Error> {
        let folder = self.folder(id);
        let (sha256, size) = match placement {
            Placement::Copy => {
                let mut from = File::open(source).map_err(ctx(gettext("abrir o arquivo")))?;
                let mut temp = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o644)
                    .open(folder.join(TEMP_FILE))
                    .map_err(ctx(gettext("guardar o arquivo")))?;
                let sum = hash(&mut from, Some(&mut temp))?;
                temp.sync_all().map_err(ctx(gettext("guardar o arquivo")))?;
                sum
            }
            Placement::Move => {
                fs::rename(source, folder.join(TEMP_FILE)).map_err(ctx(gettext("guardar o arquivo")))?;
                let temp = File::open(folder.join(TEMP_FILE)).map_err(ctx(gettext("guardar o arquivo")))?;
                temp.set_permissions(fs::Permissions::from_mode(0o644))
                    .map_err(ctx(gettext("guardar o arquivo")))?;
                let sum = hash(&mut &temp, None)?;
                temp.sync_all().map_err(ctx(gettext("guardar o arquivo")))?;
                sum
            }
        };
        let Provenance {
            came_from,
            origin,
            tag,
            published,
            asset,
        } = provenance;
        let came_from = came_from.as_str();
        fs::rename(folder.join(TEMP_FILE), folder.join(APP_FILE))
            .map_err(ctx(gettext("guardar o arquivo")))?;
        if let Some(png) = png {
            write_atomic(&folder.join(ICON_FILE), png, 0o644).map_err(ctx(gettext("guardar o ícone")))?;
        }

        let entry = self.entry_path(id);
        let applications = entry.parent().expect("an entry has a folder");
        DirBuilder::new()
            .recursive(true)
            .create(applications)
            .map_err(ctx(gettext("criar a pasta dos menus")))?;
        if let Ok(existing) = fs::symlink_metadata(&entry)
            && (!existing.is_file() || !is_ours(&entry))
        {
            return Err(Error::EntryTaken);
        }
        let icon_path = png.map(|_| folder.join(ICON_FILE));
        let icon_path = icon_path.as_deref().and_then(Path::to_str);
        let wm_class = info.wm_class.as_deref().filter(|c| !self.class_taken(c));
        let text = desktop::generate(&EntryFields {
            id,
            name: &info.name,
            comment: info.comment.as_deref(),
            categories: &info.categories,
            terminal: info.terminal,
            icon_path,
            wm_class,
        });
        write_atomic(&entry, text.as_bytes(), 0o644).map_err(ctx(gettext("escrever a entrada de menu")))?;

        let record = Record {
            format: FORMAT,
            id: id.to_string(),
            name: clean_text(&info.name, MAX_NAME_CHARS),
            version: shown_version(info.version.as_deref(), tag.as_deref()),
            sha256,
            size,
            added: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            came_from: clean_text(came_from, MAX_CAME_FROM),
            origin,
            update_info: info.update_info.clone(),
            file: APP_FILE.to_string(),
            icon: png.map(|_| ICON_FILE.to_string()),
            entry: entry.to_string_lossy().into_owned(),
            tag,
            published,
            asset,
            previous: None,
            next: None,
        };
        self.validate(id, &record)?;
        let json = serde_json::to_vec_pretty(&record).map_err(|_| Error::RecordInvalid)?;
        write_atomic(&folder.join(RECORD_FILE), &json, 0o644).map_err(ctx(gettext("escrever o registro")))?;
        Ok(record)
    }

    pub(crate) fn validate(&self, id: &str, r: &Record) -> Result<(), Error> {
        if !valid_id(id) {
            return Err(Error::BadId);
        }
        if !plain_name(&r.file)
            || r.icon.as_deref().is_some_and(|i| !plain_name(i))
            || r.entry != self.entry_path(id).to_string_lossy()
        {
            return Err(Error::RecordOutside);
        }
        let text = |s: &str, max| clean_text(s, max) == s && !s.is_empty();
        let valid = r.format == FORMAT
            && r.id == id
            && text(&r.name, MAX_NAME_CHARS)
            && r.version.as_deref().is_none_or(|v| text(v, MAX_VERSION_CHARS))
            && is_hex_sha256(&r.sha256)
            && r.came_from.chars().count() <= MAX_CAME_FROM
            && !r.came_from.chars().any(char::is_control)
            && r.origin.as_ref().is_none_or(Origin::valid)
            && r.update_info.as_deref().is_none_or(valid_update_info)
            && r.tag.as_deref().is_none_or(|t| text(t, 200))
            && r.asset.as_deref().is_none_or(|t| text(t, 200))
            && r.next.as_ref().is_none_or(|n| {
                is_hex_sha256(&n.sha256)
                    && n.version.as_deref().is_none_or(|v| text(v, MAX_VERSION_CHARS))
                    && n.tag.as_deref().is_none_or(|t| text(t, 200))
                    && n.asset.as_deref().is_none_or(|t| text(t, 200))
                    && n.update_info.as_deref().is_none_or(valid_update_info)
            })
            && r.previous.as_ref().is_none_or(|p| {
                plain_name(&p.file)
                    && p.file != r.file
                    && Some(&p.file) != r.icon.as_ref()
                    && is_hex_sha256(&p.sha256)
                    && p.version.as_deref().is_none_or(|v| text(v, MAX_VERSION_CHARS))
                    && p.tag.as_deref().is_none_or(|t| text(t, 200))
                    && p.asset.as_deref().is_none_or(|t| text(t, 200))
            });
        if valid { Ok(()) } else { Err(Error::RecordInvalid) }
    }

    /// The record of `id`, checked against the folder it is in (not the file's contents).
    pub(crate) fn load(&self, id: &str) -> Result<Record, Error> {
        if !valid_id(id) {
            return Err(Error::BadId);
        }
        let folder = self.folder(id);
        match fs::symlink_metadata(&folder) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(Error::NotRegular),
            Err(_) => return Err(Error::NotKept),
        }
        let path = folder.join(RECORD_FILE);
        if fs::symlink_metadata(&path).is_err() {
            return Err(Error::NotKept);
        }
        plain_file(&path)?;
        let mut json = Vec::new();
        File::open(&path)
            .and_then(|f| f.take(MAX_RECORD_BYTES + 1).read_to_end(&mut json))
            .map_err(ctx(gettext("ler o registro")))?;
        if json.len() as u64 > MAX_RECORD_BYTES {
            return Err(Error::RecordInvalid);
        }
        let record: Record = serde_json::from_slice(&json).map_err(|_| Error::RecordInvalid)?;
        self.validate(id, &record)?;
        Ok(record)
    }

    /// The apps in the store, by id. A folder whose record is not usable is listed with the reason.
    pub fn list(&self) -> Result<Vec<Listed>, Error> {
        let _lock = self.lock(true)?;
        let mut ids: Vec<String> = fs::read_dir(self.root())
            .map_err(ctx(gettext("listar os AppImages")))?
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| valid_id(n))
            .collect();
        ids.sort();
        for id in &ids {
            self.heal_locked(id)?;
        }
        Ok(ids
            .into_iter()
            .map(|id| Listed {
                record: self.load(&id),
                id,
            })
            .collect())
    }

    pub(crate) fn check_locked(&self, id: &str) -> Result<Record, Error> {
        let record = self.load(id)?;
        let folder = self.folder(id);
        let meta = plain_file(&folder.join(&record.file))?;
        if let Some(icon) = &record.icon {
            plain_file(&folder.join(icon))?;
        }
        if meta.len() != record.size {
            return Err(Error::SizeDiffers);
        }
        let mut file = File::open(folder.join(&record.file)).map_err(ctx(gettext("abrir o arquivo")))?;
        if hash(&mut file, None)?.0 != record.sha256 {
            return Err(Error::HashDiffers);
        }
        Ok(record)
    }

    /// The record and the file agree: structure, no links, size and SHA-256.
    pub fn check(&self, id: &str) -> Result<Record, Error> {
        let _lock = self.lock(true)?;
        self.heal_locked(id)?;
        self.check_locked(id)
    }

    /// Sets the executable bit, after the person confirmed. The file is checked first, so what
    /// becomes executable is what the record says; nothing is run.
    pub fn confirm_executable(&self, id: &str) -> Result<(), Error> {
        let _lock = self.lock(true)?;
        let record = self.check_locked(id)?;
        let file = File::open(self.folder(id).join(&record.file)).map_err(ctx(gettext("abrir o arquivo")))?;
        let meta = file.metadata().map_err(ctx(gettext("abrir o arquivo")))?;
        if !meta.is_file() || meta.len() != record.size {
            return Err(Error::NotRegular);
        }
        file.set_permissions(fs::Permissions::from_mode(0o755))
            .map_err(ctx(gettext("tornar o arquivo executável")))
    }

    /// Removes the app: its menu entry (only if it is ours), its file, icon and record, and the
    /// folder if nothing else is in it.
    ///
    /// What the Loja knows of the app's data is only what the AppImage runtime keeps beside the
    /// file in its portable mode: `<file>.home` and `<file>.config`. Where the app keeps the rest
    /// (`~/.config/<name>`, `~/.local/share/<name>`) is not in the file or in the record, so it is
    /// never touched and never guessed; the caller says so to the person.
    pub fn remove(&self, id: &str, data: Data) -> Result<Removal, Error> {
        if !valid_id(id) {
            return Err(Error::BadId);
        }
        let _lock = self.lock(true)?;
        let record = self.load(id).ok();
        match fs::symlink_metadata(self.folder(id)) {
            Ok(m) if m.is_dir() => {}
            _ => return Err(Error::NotKept),
        }
        self.remove_named(id, record.as_ref(), data)
    }

    fn remove_named(&self, id: &str, record: Option<&Record>, data: Data) -> Result<Removal, Error> {
        let folder = self.folder(id);
        let mut removal = Removal::default();
        let entry = self.entry_path(id);
        if fs::symlink_metadata(&entry).is_ok_and(|m| m.is_file()) && is_ours(&entry) {
            fs::remove_file(&entry).map_err(ctx(gettext("remover a entrada de menu")))?;
        }
        let file = record.map_or(APP_FILE, |r| r.file.as_str());
        let mut names = vec![file, ICON_FILE, APP_FILE, TEMP_FILE];
        names.extend(record.and_then(|r| r.icon.as_deref()));
        names.extend(record.and_then(|r| r.previous.as_ref()).map(|p| p.file.as_str()));
        names.extend([".new.AppImage", "app.AppImage.previous"]);
        for name in names {
            if let Ok(meta) = fs::symlink_metadata(folder.join(name)) {
                if meta.is_dir() {
                    removal.left.push(name.to_string());
                } else {
                    fs::remove_file(folder.join(name))
                        .map_err(ctx(gettext("remover um arquivo do aplicativo")))?;
                }
            }
        }
        for name in [format!("{file}.home"), format!("{file}.config")] {
            let path = folder.join(&name);
            if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                if data == Data::Delete {
                    fs::remove_dir_all(&path).map_err(ctx(gettext("remover os dados do aplicativo")))?;
                } else {
                    removal.kept_data.push(name);
                }
            }
        }
        // the record goes last: while it is there, the app is still ours to remove
        match fs::remove_file(folder.join(RECORD_FILE)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(gettext("remover o registro"), e)),
        }
        if fs::remove_dir(&folder).is_err() {
            let mut rest: Vec<String> = fs::read_dir(&folder)
                .map(|d| {
                    d.flatten()
                        .filter_map(|e| e.file_name().into_string().ok())
                        .collect()
                })
                .unwrap_or_default();
            rest.retain(|n| !removal.kept_data.contains(n) && !removal.left.contains(n));
            removal.left.extend(rest);
        }
        Ok(removal)
    }
}

impl Store {
    /// A record that carries a `next` was left in the middle of a swap (see `update`): when the file
    /// is the new one the swap is finished, when it is the old one it is undone. Needs the exclusive lock.
    pub(crate) fn heal_locked(&self, id: &str) -> Result<(), Error> {
        let Ok(mut record) = self.load(id) else {
            return Ok(());
        };
        let Some(next) = record.next.take() else {
            return Ok(());
        };
        let folder = self.folder(id);
        let mut file = File::open(folder.join(&record.file)).map_err(ctx(gettext("abrir o arquivo")))?;
        plain_file(&folder.join(&record.file))?;
        let sum = hash(&mut file, None)?.0;
        if sum == next.sha256 {
            record.sha256 = next.sha256;
            record.size = next.size;
            record.version = next.version;
            record.tag = next.tag;
            record.published = next.published;
            record.asset = next.asset;
            record.update_info = next.update_info.or(record.update_info);
        } else if sum == record.sha256 {
            let bogus = |p: &Previous| p.sha256 == record.sha256 || !folder.join(&p.file).exists();
            if let Some(previous) = record.previous.take_if(|p| bogus(p)) {
                let _ = fs::remove_file(folder.join(previous.file));
            }
        } else {
            return Ok(());
        }
        self.write_record(id, &record)
    }

    /// Writes `record` as the record of `id` (the caller holds the exclusive lock).
    pub(crate) fn write_record(&self, id: &str, record: &Record) -> Result<(), Error> {
        self.validate(id, record)?;
        let json = serde_json::to_vec_pretty(record).map_err(|_| Error::RecordInvalid)?;
        write_atomic(&self.folder(id).join(RECORD_FILE), &json, 0o644)
            .map_err(ctx(gettext("escrever o registro")))
    }

    /// The record of `id` as it is on disk now, checked against its folder but not hashed.
    pub fn record(&self, id: &str) -> Result<Record, Error> {
        let _lock = self.lock(false)?;
        self.load(id)
    }

    /// Writes the Origem of an app. Only the person's acceptance calls this: an Origem read from
    /// a file's `.upd_info` is a proposal until then.
    pub fn set_origin(&self, id: &str, origin: Origin) -> Result<Record, Error> {
        let _lock = self.lock(true)?;
        let mut record = self.load(id)?;
        record.origin = Some(origin);
        self.write_record(id, &record)?;
        Ok(record)
    }

    /// Gives an app the tag and date of the release its kept file turned out to be.
    pub(crate) fn adopt_release(&self, id: &str, tag: &str, published: Option<i64>) -> Result<(), Error> {
        let _lock = self.lock(true)?;
        let mut record = self.load(id)?;
        if record.tag.is_none() && record.published.is_none() {
            record.tag = Some(tag.to_string());
            record.published = published;
            self.write_record(id, &record)?;
        }
        Ok(())
    }

    /// Deletes the previous version and forgets it: the app opened once, so the new one stands.
    pub fn drop_previous(&self, id: &str) -> Result<(), Error> {
        let _lock = self.lock(true)?;
        let mut record = self.load(id)?;
        let Some(previous) = record.previous.take() else {
            return Ok(());
        };
        self.write_record(id, &record)?;
        let path = self.folder(id).join(&previous.file);
        if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_dir()) {
            fs::remove_file(path).map_err(ctx(gettext("remover um arquivo do aplicativo")))?;
        }
        Ok(())
    }

    /// The private folder for downloads, made if it is not there.
    pub(crate) fn incoming_dir(&self) -> Result<PathBuf, Error> {
        let dir = self.incoming();
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .map_err(ctx(gettext("criar a pasta dos AppImages")))?;
        Ok(dir)
    }
}

/// The entry at `path` is one the Loja wrote: its first line is the marker.
fn is_ours(path: &Path) -> bool {
    let mut head = vec![0u8; MARKER.len()];
    File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head == MARKER.as_bytes()
}
