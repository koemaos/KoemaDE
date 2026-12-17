//! Downloading a file into the store's private folder, and swapping a kept app for a newer one
//! without ever leaving it unopenable.
//!
//! The swap never has a moment with no `app.AppImage`: the old file is hard-linked as the previous
//! version, the previous version is written in the record (the record is still true for the file
//! that is there), the new file is renamed over the name, and the record is written last. A cut
//! between any two of these leaves a file that opens (the old one up to the rename, the new one,
//! already checked, after it); only a cut between the rename and the last record leaves a record
//! whose sum does not match, which `check` and `update` then say, and `revert` still works.

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use gettextrs::gettext;
use gio::prelude::*;
use glib::{Checksum, ChecksumType};

use crate::{
    confine::Info,
    desktop::{clean_text, make_id},
    error::Error,
    forge::{Offer, propose_origin, shown_version},
    net::Client,
    store::{ICON_FILE, MAX_KEPT_BYTES, Next, Previous, Record, Store, ctx, plain_file, write_atomic},
};

const NEW_FILE: &str = ".new.AppImage";
const PREVIOUS_FILE: &str = "app.AppImage.previous";
/// Free space wanted when the size is not announced.
const UNKNOWN_SIZE_SPACE: u64 = 256 * 1024 * 1024;
/// Leftovers of a finished download that nobody kept go after this long.
const STALE: Duration = Duration::from_secs(24 * 3600);

/// A finished download, in `Store::incoming()`: `keep_with(.., Placement::Move, ..)` takes it in.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub path: PathBuf,
    pub sha256: String,
    pub size: u64,
    /// The site these bytes came from, after the redirects (they are followed again at each request,
    /// so it may not be the one the offer said).
    pub site: String,
}

impl Store {
    /// Removes what a crash left in the downloads folder: partial files nobody is writing (each
    /// download holds a lock on its own file while it runs) and finished ones nobody kept for a day.
    pub fn clean_incoming(&self) {
        let Ok(entries) = fs::read_dir(self.incoming()) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                continue;
            }
            let part = path.extension().is_some_and(|e| e == "part");
            let free = !part || File::open(&path).is_ok_and(|f| f.try_lock().is_ok());
            let old = fs::metadata(&path)
                .and_then(|m| m.modified())
                .is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|d| d > STALE));
            if free && (part || old) {
                let _ = fs::remove_file(&path);
            }
        }
    }

    /// Puts the previous version back, as it was, and forgets the one that replaces it.
    pub fn revert(&self, id: &str) -> Result<Record, Error> {
        let _lock = self.lock(true)?;
        let mut record = self.load(id)?;
        let previous = record.previous.take().ok_or(Error::NoPrevious)?;
        let folder = self.folder(id);
        plain_file(&folder.join(&previous.file))?;
        let mut file = File::open(folder.join(&previous.file)).map_err(ctx(gettext("abrir o arquivo")))?;
        if crate::store::hash(&mut file, None)?.0 != previous.sha256 {
            return Err(Error::HashDiffers);
        }
        fs::rename(folder.join(&previous.file), folder.join(&record.file))
            .map_err(ctx(gettext("guardar o arquivo")))?;
        record.sha256 = previous.sha256;
        record.size = previous.size;
        record.version = previous.version;
        record.tag = previous.tag;
        record.published = previous.published;
        record.asset = previous.asset;
        self.write_record(id, &record)?;
        Ok(record)
    }
}

fn free_space(dir: &Path) -> Option<u64> {
    let info = gio::File::for_path(dir)
        .query_filesystem_info("filesystem::free", gio::Cancellable::NONE)
        .ok()?;
    Some(info.attribute_uint64("filesystem::free"))
}

impl Client {
    /// Downloads `offer` into the store's private folder: free space is checked first, the answer
    /// stops at the announced size (at `MAX_KEPT_BYTES` when none is), the SHA-256 the forge gave is
    /// compared, and `progress(received, total)` is called as the bytes come. Blocks: call it from a
    /// worker thread; `cancel` stops it from another.
    pub fn download(
        &self,
        store: &Store,
        offer: &Offer,
        progress: &dyn Fn(u64, Option<u64>),
        cancel: &gio::Cancellable,
    ) -> Result<Downloaded, Error> {
        store.clean_incoming();
        let dir = store.incoming_dir()?;
        let opened = self.open(&offer.url, None, cancel)?;
        let site = opened.site();
        let expected = offer.size.or(opened.length);
        if expected.is_some_and(|n| n > MAX_KEPT_BYTES) {
            return Err(Error::TooLarge);
        }
        if free_space(&dir).is_some_and(|free| free < expected.unwrap_or(UNKNOWN_SIZE_SPACE)) {
            return Err(Error::NoSpace);
        }
        let limit = expected.unwrap_or(MAX_KEPT_BYTES);
        let stem = make_id(&offer.file_name);
        let part = dir.join(format!(
            "{stem}-{}-{}.part",
            std::process::id(),
            glib::real_time()
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)
            .map_err(ctx(gettext("baixar o arquivo")))?;
        let _ = file.try_lock();
        let result = (|| {
            let mut sum = Checksum::new(ChecksumType::Sha256).expect("glib has SHA-256");
            let (mut stream, mut buf, mut total) = (opened.stream.into_read(), vec![0u8; 256 * 1024], 0u64);
            loop {
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                let n = match stream.read(&mut buf) {
                    Ok(n) => n,
                    Err(_) => {
                        return Err(if cancel.is_cancelled() {
                            Error::Cancelled
                        } else {
                            Error::Offline
                        });
                    }
                };
                if n == 0 {
                    break;
                }
                total += n as u64;
                if total > limit {
                    return Err(Error::BodyTooLong);
                }
                sum.update(&buf[..n]);
                file.write_all(&buf[..n]).map_err(|e| {
                    if e.raw_os_error() == Some(28) {
                        Error::NoSpace
                    } else {
                        Error::io(gettext("baixar o arquivo"), e)
                    }
                })?;
                progress(total, expected);
            }
            if expected.is_some_and(|n| total < n) {
                return Err(Error::BodyTooShort);
            }
            let sha256 = sum.string().unwrap_or_default().to_string();
            if offer.digest.as_deref().is_some_and(|d| d != sha256) {
                return Err(Error::DigestDiffers);
            }
            file.sync_all().map_err(ctx(gettext("baixar o arquivo")))?;
            Ok((sha256, total))
        })();
        match result {
            Ok((sha256, size)) => {
                let path = part.with_extension("ready");
                fs::rename(&part, &path).map_err(ctx(gettext("baixar o arquivo")))?;
                Ok(Downloaded { path, sha256, size, site })
            }
            Err(e) => {
                let _ = fs::remove_file(&part);
                Err(e)
            }
        }
    }

    /// Updates the app `id` to the newest stable release of its Origem: finds it, downloads it,
    /// checks it (size, digest, that it reads as an AppImage in the sandbox, that it does not say it
    /// belongs to another project, that it is newer) and swaps it in. The kept file must still be
    /// the one the record says: if its sum differs, nothing is touched.
    pub fn update(
        &self,
        store: &Store,
        id: &str,
        progress: &dyn Fn(u64, Option<u64>),
        cancel: &gio::Cancellable,
    ) -> Result<Record, Error> {
        self.update_with(store, id, progress, cancel, &crate::confine::read, None)
    }

    /// `update` with the reader given (the tests have no `koema-appimage-leitor` beside them) and,
    /// for the tests, a cut after step `crash_after` of the swap.
    #[doc(hidden)]
    pub fn update_with(
        &self,
        store: &Store,
        id: &str,
        progress: &dyn Fn(u64, Option<u64>),
        cancel: &gio::Cancellable,
        read: &dyn Fn(&Path) -> Info,
        crash_after: Option<u32>,
    ) -> Result<Record, Error> {
        let record = store.check(id)?;
        let origin = record.origin.clone().ok_or(Error::NoOrigin)?;
        let release = self.latest(&origin, cancel)?;
        let update = self.newer(&record, &origin, &release)?.0.ok_or(Error::NotNewer)?;
        let downloaded = self.download(store, &update.offer, progress, cancel)?;
        let swapped = (|| {
            let mut info = read(&downloaded.path);
            if let Some(why) = info.unread.take() {
                return Err(why);
            }
            // a project that moved still names its old owner in its files: what the installed file
            // proposed is as good as the Origem
            let installed = record
                .update_info
                .as_deref()
                .and_then(propose_origin)
                .map(|(o, _)| o);
            if let Some((proposed, _)) = info.update_info.as_deref().and_then(propose_origin)
                && proposed != origin
                && Some(&proposed) != installed.as_ref()
            {
                return Err(Error::ProjectDiffers);
            }
            self.swap(store, &record, &downloaded, &update.offer, &info, crash_after)
        })();
        if swapped.is_err() && downloaded.path.exists() && crash_after.is_none() {
            let _ = fs::remove_file(&downloaded.path);
        }
        swapped
    }

    fn swap(
        &self,
        store: &Store,
        seen: &Record,
        new: &Downloaded,
        offer: &Offer,
        info: &Info,
        crash_after: Option<u32>,
    ) -> Result<Record, Error> {
        let cut = |step: u32| {
            if crash_after == Some(step) {
                Err(Error::Interrupted)
            } else {
                Ok(())
            }
        };
        let _lock = store.lock(true)?;
        let mut record = store.load(&seen.id)?;
        if record.sha256 != seen.sha256 || record.file != seen.file {
            return Err(Error::RecordInvalid);
        }
        let folder = store.folder(&record.id);
        let (app, fresh, previous) = (
            folder.join(&record.file),
            folder.join(NEW_FILE),
            folder.join(PREVIOUS_FILE),
        );
        let _ = fs::remove_file(&fresh);
        // 1: the new file into the folder, with the mode the kept one has (the person already confirmed it)
        let mode = fs::metadata(&app)
            .map_err(ctx(gettext("examinar um arquivo do aplicativo")))?
            .permissions()
            .mode();
        fs::rename(&new.path, &fresh).map_err(ctx(gettext("guardar o arquivo")))?;
        fs::set_permissions(&fresh, fs::Permissions::from_mode(mode & 0o777))
            .map_err(ctx(gettext("guardar o arquivo")))?;
        cut(1)?;
        // 2: an older previous version that was never confirmed goes: the running one takes its place
        if fs::symlink_metadata(&previous).is_ok_and(|m| !m.is_dir()) {
            fs::remove_file(&previous).map_err(ctx(gettext("remover um arquivo do aplicativo")))?;
        }
        cut(2)?;
        // 3: the running file, linked as the previous one (a copy where the disk has no links)
        fs::hard_link(&app, &previous)
            .or_else(|_| fs::copy(&app, &previous).map(|_| ()))
            .map_err(ctx(gettext("guardar o arquivo")))?;
        cut(3)?;
        // 4: the record says there is a previous one, and is still true of the file that is there
        record.previous = Some(Previous {
            file: PREVIOUS_FILE.to_string(),
            sha256: record.sha256.clone(),
            size: record.size,
            version: record.version.clone(),
            tag: record.tag.clone(),
            published: record.published,
            asset: record.asset.clone(),
        });
        let version = shown_version(info.version.as_deref(), offer.tag.as_deref());
        record.next = Some(Next {
            sha256: new.sha256.clone(),
            size: new.size,
            version: version.clone(),
            tag: offer.tag.clone(),
            published: offer.published,
            asset: Some(offer.file_name.clone()),
            update_info: info.update_info.clone(),
        });
        store.write_record(&record.id, &record)?;
        cut(4)?;
        // 5: the new file over the name, in one rename
        fs::rename(&fresh, &app).map_err(ctx(gettext("guardar o arquivo")))?;
        cut(5)?;
        // 6: the icon if the new file brings one, then the record
        if let Some(png) = info.icon.as_deref().and_then(|p| crate::icon::clean_png(p).ok()) {
            write_atomic(&folder.join(ICON_FILE), &png, 0o644).map_err(ctx(gettext("guardar o ícone")))?;
            record.icon = Some(ICON_FILE.to_string());
        }
        record.sha256 = new.sha256.clone();
        record.size = new.size;
        record.version = info
            .version
            .clone()
            .or_else(|| offer.version.clone())
            .map(|v| clean_text(&v, 64));
        record.tag = offer.tag.clone();
        record.published = offer.published;
        record.asset = Some(offer.file_name.clone());
        record.update_info = info.update_info.clone().or(record.update_info);
        store.write_record(&record.id, &record)?;
        Ok(record)
    }
}
