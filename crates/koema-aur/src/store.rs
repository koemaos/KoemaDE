//! What the person accepted: `$XDG_DATA_HOME/koema/aur/<base>/` with `record.json` and `recipe/`, the
//! copy of the files as they were shown. A lock on a file of its own (`.lock`, in `koema/aur/`) is held
//! while reading or writing; a new acceptance is written whole beside the old one and swapped in by
//! renames, so a crash leaves the old record, the new one or none, which only asks the person again
//! (and, at worst, a folder of the kind `<base>.tmp-<pid>` or `<base>.old-<pid>`, deleted by the next
//! acceptance).
//!
//! Loading checks the copy again: plain files only, and the digest of the tree is the one recorded.
//! The record is not trusted either.

use std::{
    fs::{self, File as FsFile, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
};

use gettextrs::gettext;
use serde::{Deserialize, Serialize};

use crate::{
    Aur,
    error::{Error, ctx},
    recipe::{Recipe, export, read_tree},
    rpc::{valid_name, valid_version},
    sandbox::remove_tree,
};

const MAX_RECORD: u64 = 64 * 1024;

/// What the person saw when accepting.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Record {
    pub base: String,
    pub version: String,
    pub digest: String,
    /// `None` when the package was an orphan.
    pub maintainer: Option<String>,
    /// Seconds since 1970.
    pub accepted_at: i64,
    /// The packages the base makes.
    pub packages: Vec<String>,
    /// `Some(true)`: the packages were installed from this recipe (`Aur::mark_installed`, after the
    /// install); `Some(false)`: only accepted so far; `None`: a record from before this was kept.
    #[serde(default)]
    pub installed: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct Accepted {
    pub record: Record,
    /// The copy kept, read back and checked against `record.digest`.
    pub recipe: Recipe,
}

impl Aur {
    fn root(&self) -> PathBuf {
        self.data_home.join("koema").join("aur")
    }

    fn lock(&self, exclusive: bool) -> Result<FsFile, Error> {
        let root = self.root();
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&root).map_err(ctx(gettext("criar a pasta das receitas aceitas")))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(root.join(".lock"))
            .map_err(ctx(gettext("abrir a trava das receitas aceitas")))?;
        let locked = if exclusive { lock.lock() } else { lock.lock_shared() };
        locked.map_err(ctx(gettext("esperar a trava das receitas aceitas")))?;
        Ok(lock)
    }

    /// Records that the person saw this recipe and accepted it, replacing an earlier acceptance of the base.
    pub fn accept(&self, recipe: &Recipe, maintainer: Option<&str>, now: i64) -> Result<Accepted, Error> {
        let _lock = self.lock(true)?;
        let root = self.root();
        // an earlier record says whether the package is already ours: a new acceptance does not undo it
        let installed = match self.read_record(&recipe.base) {
            Ok(Some(old)) => old.installed,
            _ => Some(false),
        };
        let record = Record {
            base: recipe.base.clone(),
            version: recipe.srcinfo.version.clone(),
            digest: recipe.digest.clone(),
            maintainer: maintainer.map(String::from),
            accepted_at: now,
            packages: recipe.srcinfo.packages.iter().map(|p| p.name.clone()).collect(),
            installed,
        };
        // what an earlier crash left
        if let Ok(entries) = fs::read_dir(&root) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.contains(".tmp-") || name.contains(".old-") {
                    remove_tree(&e.path());
                }
            }
        }
        let pid = std::process::id();
        let (fresh, target, old) = (root.join(format!("{}.tmp-{pid}", recipe.base)), root.join(&recipe.base), root.join(format!("{}.old-{pid}", recipe.base)));
        let when = || gettext("guardar a receita aceita");
        let written = (|| {
            fs::DirBuilder::new().mode(0o700).create(&fresh).map_err(ctx(when()))?;
            export(&recipe.files, &fresh.join("recipe"))?;
            let json = serde_json::to_vec_pretty(&record).expect("a record is JSON");
            let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(fresh.join("record.json")).map_err(ctx(when()))?;
            f.write_all(&json).and_then(|_| f.sync_all()).map_err(ctx(when()))?;
            let had = target.exists();
            if had {
                fs::rename(&target, &old).map_err(ctx(when()))?;
            }
            fs::rename(&fresh, &target).map_err(ctx(when()))?;
            if had {
                remove_tree(&old);
            }
            FsFile::open(&root).and_then(|d| d.sync_all()).map_err(ctx(when()))
        })();
        if written.is_err() {
            remove_tree(&fresh);
        }
        written?;
        Ok(Accepted { record, recipe: recipe.clone() })
    }

    /// The acceptance of a base, checked again: `None` when there is none.
    pub fn accepted(&self, base: &str) -> Result<Option<Accepted>, Error> {
        if !valid_name(base) {
            return Err(Error::BadName);
        }
        let _lock = self.lock(false)?;
        let dir = self.root().join(base);
        let Some(record) = self.read_record(base)? else { return Ok(None) };
        let files = read_tree(&dir.join("recipe")).map_err(|e| match e {
            Error::ArchiveRefused => Error::RecipeChanged,
            e => e,
        })?;
        let recipe = Recipe::new(base, files).map_err(|_| Error::RecipeChanged)?;
        if recipe.digest != record.digest || recipe.srcinfo.version != record.version {
            return Err(Error::RecipeChanged);
        }
        Ok(Some(Accepted { record, recipe }))
    }

    /// Every record (not the copies): the packages the person accepted here.
    pub fn accepted_records(&self) -> Result<Vec<Record>, Error> {
        let _lock = self.lock(false)?;
        let mut out = Vec::new();
        for e in fs::read_dir(self.root()).map_err(ctx(gettext("ler as receitas aceitas")))?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if valid_name(&name)
                && let Ok(Some(r)) = self.read_record(&name)
            {
                out.push(r);
            }
        }
        out.sort_by(|a, b| a.base.cmp(&b.base));
        Ok(out)
    }

    /// The packages the person has from the AUR: records of what was installed, and older records of
    /// names that `in_repositories` (what pacman says, as the user) does not say are the system's.
    /// What was only accepted, or whose build failed or was refused, is not here.
    pub fn built_here(&self, in_repositories: &dyn Fn(&str) -> bool) -> Result<Vec<Record>, Error> {
        let mut records = self.accepted_records()?;
        records.retain_mut(|r| match r.installed {
            Some(done) => done,
            None => {
                r.packages.retain(|name| !in_repositories(name));
                !r.packages.is_empty()
            }
        });
        Ok(records)
    }

    /// The packages of this base were installed from the recipe on record: from now on they are the AUR's.
    pub fn mark_installed(&self, base: &str) -> Result<(), Error> {
        if !valid_name(base) {
            return Err(Error::BadName);
        }
        let _lock = self.lock(true)?;
        let Some(mut record) = self.read_record(base)? else { return Ok(()) };
        record.installed = Some(true);
        let (dir, when) = (self.root().join(base), || gettext("guardar a receita aceita"));
        let json = serde_json::to_vec_pretty(&record).expect("a record is JSON");
        let tmp = dir.join("record.json.tmp");
        let mut f = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(ctx(when()))?;
        f.write_all(&json).and_then(|_| f.sync_all()).map_err(ctx(when()))?;
        fs::rename(&tmp, dir.join("record.json")).map_err(ctx(when()))
    }

    /// Forgets an acceptance (the person removed the package, or no longer trusts the recipe).
    pub fn forget(&self, base: &str) -> Result<(), Error> {
        if !valid_name(base) {
            return Err(Error::BadName);
        }
        let _lock = self.lock(true)?;
        remove_tree(&self.root().join(base));
        Ok(())
    }

    fn read_record(&self, base: &str) -> Result<Option<Record>, Error> {
        let path = self.root().join(base).join("record.json");
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::io(gettext("examinar o registro da receita"), e)),
        };
        if !meta.is_file() || meta.len() > MAX_RECORD {
            return Err(Error::RecordInvalid);
        }
        let mut bytes = Vec::new();
        FsFile::open(&path).and_then(|mut f| f.read_to_end(&mut bytes)).map_err(ctx(gettext("ler o registro da receita")))?;
        let record: Record = serde_json::from_slice(&bytes).map_err(|_| Error::RecordInvalid)?;
        let sound = record.base == base
            && valid_version(&record.version)
            && record.digest.len() == 64
            && record.digest.bytes().all(|b| b.is_ascii_hexdigit())
            && record.packages.iter().all(|p| valid_name(p));
        if sound { Ok(Some(record)) } else { Err(Error::RecordInvalid) }
    }
}
