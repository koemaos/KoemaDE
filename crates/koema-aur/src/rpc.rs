//! The AUR's interface (RPC v5): search and info. Every answer is read with a size cap and a
//! deadline, parsed as untrusted (names must be names, texts are cut and shown through
//! `marks::visible`), and capped in count.

use std::{
    io::Read,
    time::{Duration, Instant},
};

use gio::prelude::*;
use serde::Deserialize;

use crate::{Aur, Error, marks::visible};

/// Bytes of one answer.
pub const MAX_ANSWER: usize = 4 * 1024 * 1024;
/// Packages kept from one answer.
pub const MAX_RESULTS: usize = 200;
pub const DEADLINE: Duration = Duration::from_secs(30);
/// Names asked in one `info` request.
const NAMES_PER_REQUEST: usize = 100;
const MAX_TEXT: usize = 500;

/// What the AUR says about a package. The maintainer is `None` for an orphan.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub name: String,
    pub base: String,
    pub version: String,
    pub description: String,
    pub votes: u32,
    pub popularity: f64,
    pub maintainer: Option<String>,
    /// When it was flagged out of date (seconds since 1970).
    pub out_of_date: Option<i64>,
    pub first_submitted: i64,
    pub last_modified: i64,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    results: Vec<Raw>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Raw {
    name: String,
    package_base: String,
    version: String,
    description: Option<String>,
    #[serde(default)]
    num_votes: u32,
    #[serde(default)]
    popularity: f64,
    maintainer: Option<String>,
    out_of_date: Option<i64>,
    #[serde(default)]
    first_submitted: i64,
    #[serde(default)]
    last_modified: i64,
}

/// A name of a package or a base: what the AUR allows, and nothing that starts like an option or
/// walks out of a folder.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
}

/// A version as pacman writes it: `[epoch:]pkgver-pkgrel`, no spaces or slashes.
pub fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 100
        && !version.starts_with('-')
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+~:-".contains(&b))
}

impl Raw {
    fn check(self) -> Option<Package> {
        if !valid_name(&self.name) || !valid_name(&self.package_base) || !valid_version(&self.version) {
            return None;
        }
        let text = |s: &str| visible(&s.chars().take(MAX_TEXT).collect::<String>());
        Some(Package {
            name: self.name,
            base: self.package_base,
            version: self.version,
            description: self.description.as_deref().map(text).unwrap_or_default(),
            votes: self.num_votes,
            popularity: self.popularity.max(0.0),
            maintainer: self.maintainer.filter(|m| !m.is_empty()).map(|m| text(&m)),
            out_of_date: self.out_of_date,
            first_submitted: self.first_submitted,
            last_modified: self.last_modified,
        })
    }
}

fn escape(s: &str) -> String {
    // glib's own string conversion panics on a NUL, and the words are whatever the person typed
    glib::Uri::escape_string(&s.replace('\0', ""), None, false).to_string()
}

impl Aur {
    /// Words of the name or the description (at least two characters).
    pub fn search(&self, words: &str, cancel: &gio::Cancellable) -> Result<Vec<Package>, Error> {
        let words = words.trim();
        if words.chars().count() < 2 || words.len() > 100 {
            return Ok(Vec::new());
        }
        self.rpc(&format!("/rpc/v5/search/{}?by=name-desc", escape(words)), cancel)
    }

    /// Packages that declare they provide `name` (for a dependency no repository has).
    pub fn providers(&self, name: &str, cancel: &gio::Cancellable) -> Result<Vec<Package>, Error> {
        if !valid_name(name) {
            return Err(Error::BadName);
        }
        self.rpc(&format!("/rpc/v5/search/{}?by=provides", escape(name)), cancel)
    }

    /// The packages of these names that exist (the others are left out), in as many requests as
    /// the length of the addresses needs. Names that are not valid are an error: the caller made them.
    pub fn info(&self, names: &[&str], cancel: &gio::Cancellable) -> Result<Vec<Package>, Error> {
        if names.iter().any(|n| !valid_name(n)) {
            return Err(Error::BadName);
        }
        let mut found = Vec::new();
        for chunk in names.chunks(NAMES_PER_REQUEST) {
            let query: Vec<String> = chunk.iter().map(|n| format!("arg%5B%5D={}", escape(n))).collect();
            found.extend(self.rpc(&format!("/rpc/v5/info?{}", query.join("&")), cancel)?);
        }
        Ok(found)
    }

    fn rpc(&self, path: &str, cancel: &gio::Cancellable) -> Result<Vec<Package>, Error> {
        let body = self.get(path, MAX_ANSWER, cancel)?;
        let answer: Answer = serde_json::from_slice(&body).map_err(|_| Error::BadAnswer)?;
        if !matches!(answer.kind.as_str(), "search" | "multiinfo") {
            return Err(Error::BadAnswer);
        }
        Ok(answer.results.into_iter().take(MAX_RESULTS).filter_map(Raw::check).collect())
    }

    /// The body of `site + path`, at most `cap` bytes, within `DEADLINE` (more bytes are an error).
    pub(crate) fn get(&self, path: &str, cap: usize, cancel: &gio::Cancellable) -> Result<Vec<u8>, Error> {
        let opened = self
            .client
            .open(&format!("{}{path}", self.site), Some("application/json"), cancel)
            .map_err(Error::net)?;
        if opened.length.is_some_and(|n| n > cap as u64) {
            return Err(Error::BadAnswer);
        }
        let deadline = Instant::now() + DEADLINE;
        let (mut body, mut chunk) = (Vec::new(), [0u8; 16 * 1024]);
        let mut reader = opened.stream.into_read().take(cap as u64 + 1);
        loop {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if Instant::now() > deadline {
                return Err(Error::Offline);
            }
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => body.extend_from_slice(&chunk[..n]),
                Err(_) => return Err(if cancel.is_cancelled() { Error::Cancelled } else { Error::Offline }),
            }
        }
        if body.len() > cap {
            return Err(Error::BadAnswer);
        }
        Ok(body)
    }
}
