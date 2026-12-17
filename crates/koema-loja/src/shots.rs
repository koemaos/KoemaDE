//! The screenshots of an app, asked for only by its page (T12): only `https`, no more than
//! [`MAX`] of them and [`MAX_BYTES`] each, the program called `koema-loja` with no version, no
//! cookie and no referrer. The address is followed and judged hop by hop by `koema_appimage`'s own
//! client (https only, no private address, the address never decoded and written again, which
//! breaks the signed addresses of the download sites). What was fetched is kept in the cache
//! folder by the hash of its address, so that a page seen once is seen again without the network,
//! and what is older than [`KEPT_DAYS`] days goes at the start. Leaving the page cancels what is on
//! its way.

use std::{io::Read, path::PathBuf, time::{Duration, Instant, SystemTime}};

use gtk4::{gio, gio::prelude::*, glib};
use koema_appimage::Client;

/// The most screenshots of a page.
pub const MAX: usize = 8;
/// The biggest picture read, in bytes.
pub const MAX_BYTES: usize = 4 << 20;
/// How long a picture may take, from the first request to its last byte.
pub const DEADLINE: Duration = Duration::from_secs(20);
/// How long a picture stays in the cache.
pub const KEPT_DAYS: u64 = 30;

/// Whether `url` may be asked for: `https` with a host, and nothing else.
pub fn allowed(url: &str) -> bool {
    glib::Uri::parse(url, glib::UriFlags::ENCODED).is_ok_and(|uri| uri.scheme() == "https" && uri.host().is_some_and(|h| !h.is_empty()))
}

fn folder() -> PathBuf {
    glib::user_cache_dir().join("koema-loja/screenshots")
}

/// Where the picture of `url` is kept.
pub fn cached(url: &str) -> PathBuf {
    let sum = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, url).unwrap_or_default();
    folder().join(sum.as_str())
}

/// The client: the real one. The tests' build lets a test point it at its own machine.
fn client() -> Client {
    #[cfg(feature = "test-server")]
    if std::env::var_os("KOEMA_LOJA_REDE_LOCAL").is_some() {
        return Client::local([("127.0.0.1:1", "http://127.0.0.1:1"); 3]);
    }
    Client::new()
}

/// Takes out of the cache what is older than [`KEPT_DAYS`] days. Blocks: call it off the main loop.
pub fn prune() {
    prune_in(&folder());
}

fn prune_in(folder: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let limit = Duration::from_secs(KEPT_DAYS * 24 * 3600);
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|when| SystemTime::now().duration_since(when).is_ok_and(|age| age > limit));
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The picture of `url`, read in a thread: at most [`MAX_BYTES`] and [`DEADLINE`], and what is
/// read goes to the cache.
fn fetch(url: &str, cancel: &gio::Cancellable) -> Option<PathBuf> {
    let opened = client().open(url, Some("image/*"), cancel).ok()?;
    let started = Instant::now();
    let mut body = Vec::new();
    let mut reader = opened.stream.into_read().take(MAX_BYTES as u64 + 1);
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if cancel.is_cancelled() || started.elapsed() > DEADLINE {
            return None;
        }
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    }
    if body.len() > MAX_BYTES {
        return None;
    }
    let target = cached(url);
    std::fs::create_dir_all(target.parent()?).ok()?;
    let partial = target.with_extension("part");
    std::fs::write(&partial, &body).ok()?;
    std::fs::rename(&partial, &target).ok()?;
    Some(target)
}

/// The file of `url`'s picture: the cache's, or fetched now. `None` when it is not allowed, did not
/// come, was too big or was cancelled.
pub async fn get(url: &str, cancel: &gio::Cancellable) -> Option<PathBuf> {
    if !allowed(url) {
        return None;
    }
    let file = cached(url);
    if file.is_file() {
        return Some(file);
    }
    let (url, cancel) = (url.to_owned(), cancel.clone());
    gio::spawn_blocking(move || fetch(&url, &cancel)).await.ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_with_a_host_is_asked_for() {
        assert!(allowed("https://example.invalid/a.png"));
        for url in ["http://example.invalid/a.png", "file:///etc/passwd", "ftp://example.invalid/a", "https://", "https:///a.png", "javascript:alert(1)", ""] {
            assert!(!allowed(url), "{url}");
        }
    }

    #[test]
    fn a_signed_address_is_not_decoded_on_the_way() {
        assert!(allowed("https://example.invalid/a%2Bb.png?sig=a%2Fb%3D"));
    }

    #[test]
    fn what_is_older_than_thirty_days_leaves_the_cache() {
        let dir = glib::mkdtemp("/tmp/koema-loja-prune-XXXXXX").unwrap();
        let day = Duration::from_secs(24 * 3600);
        for (name, age) in [("new", day), ("edge", 29 * day), ("old", 31 * day)] {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_modified(SystemTime::now() - age).unwrap();
        }
        prune_in(&dir);
        assert!(dir.join("new").exists() && dir.join("edge").exists() && !dir.join("old").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_picture_has_one_place_in_the_cache_by_its_address() {
        let (a, b) = (cached("https://example.invalid/a.png"), cached("https://example.invalid/b.png"));
        assert_ne!(a, b);
        assert_eq!(a, cached("https://example.invalid/a.png"));
        assert!(a.to_string_lossy().contains("koema-loja/screenshots/"));
    }
}
