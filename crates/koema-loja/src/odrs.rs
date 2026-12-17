//! Ratings and reviews by ODRS, the Open Desktop Ratings service of GNOME and KDE
//! (`odrs.gnome.org`, source: `gitlab.gnome.org/Infrastructure/odrs-web`, `odrs/views_api.py`),
//! with no account.
//!
//! What each call sends (besides the address, the program's name `koema-loja` with no version, and
//! the IP address any server sees; ODRS writes the IP in its event log and with a review):
//!
//! | call | method and path | body |
//! |---|---|---|
//! | `Ratings::refresh` | `GET /ratings` | none (at most once a day) |
//! | `Odrs::reviews` | `POST /fetch` | `app_id`, `locale`, `distro` (`KoemaOS`), `version`, `limit`; **no `user_hash`**: a reader is anonymous |
//! | `Odrs::submit` | `POST /submit` | `app_id`, `locale`, `distro`, `version`, `rating` (20 to 100), `summary`, `description`, `user_hash`, `user_display` (the name typed, or `Unknown`, which ODRS stores as no name) |
//! | `Odrs::vote` | `POST /fetch` (limit 1, with `user_hash`, to get the `user_skey`), then `POST /upvote`, `/downvote` or `/report` | `review_id`, `app_id`, `user_hash`, `user_skey` |
//!
//! `user_hash` is ODRS's only notion of who writes: 40 characters the server uses to refuse a
//! second review of the same app by the same hash, to keep a karma per hash (too many downvotes
//! use it up), to refuse a vote twice, and to ban abuse. It is made once from the system's random
//! source, kept in the state folder (mode 0600), and never made from the name, the machine, or
//! anything else of the person. `user_skey` is the server's own answer (a SHA-1 of its secret, the
//! hash and the app) that proves the hash was introduced by it; it comes with a fetch that names the
//! hash and is not kept.
//!
//! Every text from ODRS is a stranger's: cut, without markup, controls, direction or invisible
//! characters (`web::line`, `web::lines`), and shown as plain text.

use std::{collections::HashMap, path::Path};

use koema_appimage::Client;

use crate::{
    catalog::key,
    web::{self, Error},
};

pub const BASE: &str = "https://odrs.gnome.org/1.0/reviews/api";
/// What the service is told the distribution is (it only uses it to rank near reviews first).
pub const DISTRO: &str = "KoemaOS";
/// Bytes of the ratings file (the service's has ~11 000 apps in ~1.5 MB) and of one reviews answer.
pub const MAX_RATINGS_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_ANSWER_BYTES: usize = 2 * 1024 * 1024;
/// Reviews asked for, and kept.
pub const LIMIT: usize = 20;
/// Counts above this in the ratings file are not believed.
const MAX_COUNT: u64 = 100_000_000;
const MAX_RATED_APPS: usize = 200_000;
/// Lengths ODRS accepts: the title (summary) and the text (description).
pub const MAX_SUMMARY: usize = 70;
pub const MAX_DESCRIPTION: usize = 3000;
/// The name a writer may give (ours; the service takes more).
pub const MAX_NAME: usize = 40;
/// A review reported this many times is hidden: the server's own number (`ODRS_REPORTED_CNT`), so that
/// one person alone cannot hide what another wrote.
pub const HIDE_REPORTED: u32 = 2;
const RATINGS_FILE: &str = "odrs-ratings.json";
const USER_FILE: &str = "odrs-user";

/// An app's stars: how many ratings, and their average from 1 to 5.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rating {
    pub average: f32,
    pub count: u32,
    /// How many gave 1, 2, 3, 4 and 5 stars (a rating of 1 to 19 of 100 counts as one).
    pub stars: [u32; 5],
}

/// The ratings of every app ODRS knows, by AppStream id (no `.desktop`).
#[derive(Debug, Default, Clone)]
pub struct Ratings(HashMap<String, Rating>);

impl Ratings {
    /// Reads the ratings file. An entry that is not one (counts that are not numbers or are absurd,
    /// an id that is not an id) is left out; what is not an object at all is an error.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_RATINGS_BYTES {
            return Err(Error::BadAnswer);
        }
        let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::BadAnswer)?;
        let object = value.as_object().ok_or(Error::BadAnswer)?;
        let mut map = HashMap::new();
        for (id, stars) in object.iter().take(MAX_RATED_APPS) {
            let id = key(id);
            if !web::valid_id(id) {
                continue;
            }
            let count = |n: usize| stars.get(format!("star{n}")).and_then(|v| v.as_u64());
            let counts: Option<Vec<u64>> = (0..=5).map(|n| count(n).or(Some(0)).filter(|c| *c <= MAX_COUNT)).collect();
            let Some(counts) = counts else { continue };
            let total: u64 = counts.iter().sum();
            if total == 0 {
                continue;
            }
            // a rating of 1 to 19 of 100 is in `star0`: it is worth one star
            let weighted: u64 = counts.iter().enumerate().map(|(n, c)| n.max(1) as u64 * c).sum();
            let mut stars = [0u32; 5];
            for (n, slot) in stars.iter_mut().enumerate() {
                *slot = (counts[n + 1] + if n == 0 { counts[0] } else { 0 }).min(u32::MAX as u64) as u32;
            }
            map.insert(id.to_owned(), Rating { average: (weighted as f64 / total as f64) as f32, count: total.min(u32::MAX as u64) as u32, stars });
        }
        Ok(Self(map))
    }

    /// The rating of `id`, with or without the `.desktop` ODRS may have kept.
    pub fn of(&self, id: &str) -> Option<Rating> {
        self.0.get(key(id)).copied()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The file kept in `cache`, read with no network; none if there is no file or it is not one.
    pub fn cached(cache: &Path) -> Option<Self> {
        Self::parse(&std::fs::read(cache.join(RATINGS_FILE)).ok()?).ok()
    }

    /// Fetches the file if the cached one is older than a day, checks it and keeps it. `Ok(true)` if it
    /// was fetched; an old file stays when the fetch fails.
    pub fn refresh(odrs: &Odrs, cache: &Path, cancel: &gio::Cancellable) -> Result<bool, Error> {
        let file = cache.join(RATINGS_FILE);
        if web::is_fresh(&file) {
            return Ok(false);
        }
        let bytes = odrs.client.get_bytes(&format!("{}/ratings", odrs.base), MAX_RATINGS_BYTES, cancel)?;
        Self::parse(&bytes)?;
        web::write(&file, &bytes, false)?;
        Ok(true)
    }
}

/// One review, cleaned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub id: u64,
    /// 1 to 5.
    pub stars: u8,
    pub summary: String,
    pub text: String,
    /// The name the writer gave, if they gave one.
    pub author: Option<String>,
    pub version: String,
    /// The distribution the writer used, as the service has it.
    pub distro: String,
    /// Seconds since 1970.
    pub when: Option<i64>,
    pub useful: u32,
    pub not_useful: u32,
    /// Whether the person already voted on it (the service says so only to a known hash).
    pub voted: bool,
}

/// What a fetch brings: the reviews that may be shown, and the key the votes need.
#[derive(Debug, Default)]
pub struct Fetched {
    pub reviews: Vec<Review>,
    skey: Option<String>,
}

/// The answer of `/fetch`: a review of a stranger is dropped if it is reported (`HIDE_REPORTED`), has more
/// "not useful" than "useful" votes, has no id, has a rating that is not 1 to 100, or says nothing.
pub fn parse_reviews(bytes: &[u8]) -> Result<Fetched, Error> {
    if bytes.len() > MAX_ANSWER_BYTES {
        return Err(Error::BadAnswer);
    }
    let list: Vec<serde_json::Value> = serde_json::from_slice(bytes).map_err(|_| Error::BadAnswer)?;
    let mut fetched = Fetched::default();
    for item in list.iter().take(4 * LIMIT) {
        let text = |name: &str| item.get(name).and_then(|v| v.as_str());
        let number = |name: &str| item.get(name).and_then(|v| v.as_u64()).unwrap_or(0);
        if fetched.skey.is_none() {
            fetched.skey = text("user_skey").filter(|k| k.len() == 40 && k.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_owned);
        }
        let (Some(id), Some(rating)) = (item.get("review_id").and_then(|v| v.as_u64()).filter(|id| *id > 0), item.get("rating").and_then(|v| v.as_u64())) else {
            continue;
        };
        let useful = number("karma_up").min(u32::MAX as u64) as u32;
        let not_useful = number("karma_down").min(u32::MAX as u64) as u32;
        if !(1..=100).contains(&rating) || number("reported") >= u64::from(HIDE_REPORTED) || not_useful > useful {
            continue;
        }
        let summary = web::line(text("summary").unwrap_or_default(), MAX_SUMMARY);
        let body = web::lines(text("description").unwrap_or_default(), MAX_DESCRIPTION);
        if summary.is_empty() && body.is_empty() {
            continue;
        }
        let author = web::line(text("user_display").unwrap_or_default(), 60);
        fetched.reviews.push(Review {
            id,
            stars: ((rating + 10) / 20).clamp(1, 5) as u8,
            summary,
            text: body,
            author: Some(author).filter(|a| !a.is_empty() && a != "Unknown"),
            version: web::line(text("version").unwrap_or_default(), 40),
            distro: web::line(text("distro").unwrap_or_default(), 40),
            when: item.get("date_created").and_then(|v| v.as_f64()).filter(|t| t.is_finite() && *t >= 0.0 && *t < 1e12).map(|t| t as i64),
            useful,
            not_useful,
            voted: item.get("vote_id").is_some(),
        });
        if fetched.reviews.len() == LIMIT {
            break;
        }
    }
    Ok(fetched)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vote {
    Useful,
    NotUseful,
    /// For abuse.
    Report,
}

/// A review the person writes.
#[derive(Debug, Clone)]
pub struct Draft {
    /// 1 to 5.
    pub stars: u8,
    pub summary: String,
    pub text: String,
    /// The name the person typed; empty goes as `Unknown`, which the service stores as no name.
    pub name: String,
}

/// The client of ODRS: where it is, and the language it asks in.
#[derive(Clone)]
pub struct Odrs {
    client: Client,
    base: String,
    locale: String,
}

impl Odrs {
    /// `locale` as `pt_BR` (the first of `catalog::session_languages()`); one that is not a locale
    /// becomes `en`.
    pub fn new(client: Client, locale: &str) -> Self {
        let ok = (2..=12).contains(&locale.len()) && locale.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_');
        Self { client, base: BASE.to_owned(), locale: if ok { locale.to_owned() } else { "en".to_owned() } }
    }

    /// For the tests only (the feature no program turns on): another address, which the client
    /// still judges.
    #[cfg(feature = "test-server")]
    pub fn at(mut self, base: &str) -> Self {
        self.base = base.to_owned();
        self
    }

    /// The reviews of an app, asked when its page opens. Sends no `user_hash`.
    pub fn reviews(&self, id: &str, version: &str, cancel: &gio::Cancellable) -> Result<Vec<Review>, Error> {
        Ok(self.fetch(id, version, None, LIMIT, cancel)?.reviews)
    }

    fn fetch(&self, id: &str, version: &str, user: Option<&str>, limit: usize, cancel: &gio::Cancellable) -> Result<Fetched, Error> {
        let id = key(id);
        if !web::valid_id(id) {
            return Err(Error::BadId);
        }
        let mut body = serde_json::json!({
            "app_id": id,
            "locale": self.locale,
            "distro": DISTRO,
            "version": clean_version(version),
            "limit": limit,
        });
        if let Some(user) = user {
            body["user_hash"] = user.into();
        }
        let (status, bytes) = self.client.post_json(&format!("{}/fetch", self.base), &body, MAX_ANSWER_BYTES, cancel)?;
        if status != 200 {
            return Err(succeeded(status, &bytes).err().unwrap_or(Error::BadAnswer));
        }
        parse_reviews(&bytes)
    }

    /// Sends the person's review. `state` is the folder of the `user_hash`.
    pub fn submit(&self, id: &str, version: &str, draft: &Draft, state: &Path, cancel: &gio::Cancellable) -> Result<u64, Error> {
        let id = key(id);
        if !web::valid_id(id) {
            return Err(Error::BadId);
        }
        if !(1..=5).contains(&draft.stars) {
            return Err(Error::BadRating);
        }
        // ODRS refuses `<`, a title over 70 and a text over 3000 characters or under 2
        // the `<` that is no tag goes after the tags, and the text is cleaned again so that a line it
        // leaves empty is dropped like any other
        let line = |text: &str, max: usize| web::line(&web::line(text, usize::MAX).replace('<', ""), max);
        let summary = line(&draft.summary, usize::MAX);
        let text = web::lines(&web::lines(&draft.text, usize::MAX).replace('<', ""), usize::MAX);
        if !(2..=MAX_SUMMARY).contains(&summary.chars().count()) {
            return Err(Error::BadSummary);
        }
        if !(2..=MAX_DESCRIPTION).contains(&text.chars().count()) {
            return Err(Error::BadDescription);
        }
        let name = line(&draft.name, MAX_NAME);
        let body = serde_json::json!({
            "app_id": id,
            "locale": self.locale,
            "distro": DISTRO,
            "version": clean_version(version),
            "rating": u32::from(draft.stars) * 20,
            "summary": summary,
            "description": text,
            "user_hash": user_hash(state)?,
            "user_display": if name.is_empty() { "Unknown" } else { name.as_str() },
        });
        let (status, bytes) = self.client.post_json(&format!("{}/submit", self.base), &body, MAX_ANSWER_BYTES, cancel)?;
        let answer = succeeded(status, &bytes)?;
        Ok(answer.get("review_id").and_then(|v| v.as_u64()).unwrap_or(0))
    }

    /// Votes on a review (useful, not useful, or a report). `version` is the app's, for the fetch
    /// that gets the key.
    pub fn vote(&self, id: &str, version: &str, review: u64, vote: Vote, state: &Path, cancel: &gio::Cancellable) -> Result<(), Error> {
        let user = user_hash(state)?;
        let skey = self.fetch(id, version, Some(&user), 1, cancel)?.skey.ok_or(Error::BadAnswer)?;
        let path = match vote {
            Vote::Useful => "upvote",
            Vote::NotUseful => "downvote",
            Vote::Report => "report",
        };
        let body = serde_json::json!({"review_id": review, "app_id": key(id), "user_hash": user, "user_skey": skey});
        let (status, bytes) = self.client.post_json(&format!("{}/{path}", self.base), &body, MAX_ANSWER_BYTES, cancel)?;
        succeeded(status, &bytes).map(|_| ())
    }
}

/// The version as the service takes it: plain, short, not empty (it refuses an empty one).
fn clean_version(version: &str) -> String {
    let version = web::line(version, 40);
    if version.is_empty() { "unknown".to_owned() } else { version }
}

/// The answer of a call that changes something: `{"success": true, ..}`, or `{"msg": why}`.
fn succeeded(status: u32, bytes: &[u8]) -> Result<serde_json::Value, Error> {
    let answer: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::BadAnswer)?;
    if status == 200 && answer.get("success").and_then(|v| v.as_bool()) == Some(true) {
        return Ok(answer);
    }
    match answer.get("msg").and_then(|v| v.as_str()) {
        Some(why) => Err(Error::Refused(web::line(why, 200))),
        None => Err(Error::BadAnswer),
    }
}

/// The person's `user_hash`: made once, here, from the system's random source, and kept in `state`.
/// Nothing of the person or the machine goes into it.
pub fn user_hash(state: &Path) -> Result<String, Error> {
    let file = state.join(USER_FILE);
    if let Ok(text) = std::fs::read_to_string(&file) {
        let text = text.trim();
        if text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(text.to_ascii_lowercase());
        }
    }
    let mut random = [0u8; 20];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").map_err(|e| Error::Disk(e.to_string()))?, &mut random)
        .map_err(|e| Error::Disk(e.to_string()))?;
    let hash: String = random.iter().map(|b| format!("{b:02x}")).collect();
    web::write(&file, hash.as_bytes(), true)?;
    Ok(hash)
}
