//! Flathub's statistics (`https://flathub.org/api/v2`). The verified mark is not here:
//! it comes from the catalogue (`App::verified`), with no request.
//!
//! What each call sends, besides the program's name (`koema-loja`, no version) and the IP address:
//!
//! - `Stats::downloads`: `GET /stats/<app id>?days=1`, asked only when the page of an app that has
//!   the Flatpak source opens, and only with the source on. That is the app's id and nothing else.
//! - `Stats::popular`: `GET /collection/popular?page=1&per_page=<n>`, at most once a day (the
//!   answer is kept in the cache folder and read with no network), with the source on.

use std::path::Path;

use koema_appimage::Client;

use crate::web::{self, Error};

pub const BASE: &str = "https://flathub.org/api/v2";
/// Bytes of an answer: the one of an app has a line per country, the popular list a description per app.
pub const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;
/// Most apps asked for in the list of the most used.
pub const MAX_POPULAR: usize = 100;
const POPULAR_FILE: &str = "flathub-popular.json";
/// Counts above this are not believed.
const MAX_COUNT: u64 = 1_000_000_000_000;

/// How many times an app was installed from Flathub (by everybody on Flathub, not on this system).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Downloads {
    pub total: u64,
    pub last_month: u64,
    pub last_week: u64,
}

#[derive(Clone)]
pub struct Stats {
    client: Client,
    base: String,
}

impl Stats {
    pub fn new(client: Client) -> Self {
        Self { client, base: BASE.to_owned() }
    }

    /// For the tests only (the feature no program turns on): another address, which the client
    /// still judges.
    #[cfg(feature = "test-server")]
    pub fn at(mut self, base: &str) -> Self {
        self.base = base.to_owned();
        self
    }

    /// The downloads of one app (its Flatpak id, with no `.desktop`).
    pub fn downloads(&self, id: &str, cancel: &gio::Cancellable) -> Result<Downloads, Error> {
        let id = crate::catalog::key(id);
        if !web::valid_id(id) {
            return Err(Error::BadId);
        }
        let bytes = self.client.get_bytes(&format!("{}/stats/{id}?days=1", self.base), MAX_ANSWER_BYTES, cancel)?;
        parse_downloads(&bytes)
    }

    /// The most installed apps of the last month, most first, from the cache if it is a day old at
    /// most (`Ok` also then), else asked. An old cache stays when the asking fails and is what
    /// `popular_cached` gives.
    pub fn popular(&self, cache: &Path, count: usize, cancel: &gio::Cancellable) -> Result<Vec<String>, Error> {
        let file = cache.join(POPULAR_FILE);
        if web::is_fresh(&file)
            && let Some(ids) = popular_cached(cache)
        {
            return Ok(ids);
        }
        let count = count.clamp(1, MAX_POPULAR);
        let bytes = self.client.get_bytes(&format!("{}/collection/popular?page=1&per_page={count}", self.base), MAX_ANSWER_BYTES, cancel)?;
        let ids = parse_popular(&bytes)?;
        web::write(&file, serde_json::to_string(&ids).unwrap_or_default().as_bytes(), false)?;
        Ok(ids)
    }
}

/// The list kept by `Stats::popular`, with no network.
pub fn popular_cached(cache: &Path) -> Option<Vec<String>> {
    let ids: Vec<String> = serde_json::from_slice(&std::fs::read(cache.join(POPULAR_FILE)).ok()?).ok()?;
    Some(ids.into_iter().filter(|id| web::valid_id(id)).take(MAX_POPULAR).collect())
}

fn parse_downloads(bytes: &[u8]) -> Result<Downloads, Error> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::BadAnswer)?;
    let count = |name: &str| value.get(name).and_then(|v| v.as_u64()).filter(|n| *n <= MAX_COUNT);
    Ok(Downloads {
        total: count("installs_total").ok_or(Error::BadAnswer)?,
        last_month: count("installs_last_month").unwrap_or(0),
        last_week: count("installs_last_7_days").unwrap_or(0),
    })
}

/// The ids of `hits`, in the order Flathub gave (most installed first), the ones that are ids.
fn parse_popular(bytes: &[u8]) -> Result<Vec<String>, Error> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::BadAnswer)?;
    let hits = value.get("hits").and_then(|v| v.as_array()).ok_or(Error::BadAnswer)?;
    let mut ids: Vec<String> = Vec::new();
    for hit in hits.iter().take(MAX_POPULAR) {
        if let Some(id) = hit.get("app_id").and_then(|v| v.as_str()).filter(|id| web::valid_id(id))
            && !ids.iter().any(|seen| seen == id)
        {
            ids.push(id.to_owned());
        }
    }
    Ok(ids)
}
