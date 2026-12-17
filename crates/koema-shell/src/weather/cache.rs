//! The last answer, kept in a file in the user's cache folder (`$XDG_CACHE_HOME/koema/weather.json`)
//! with the place it is for and when it was got, so a restart of the Shell shows something at
//! once and asks only if it is old. It is the only thing the weather writes besides
//! `weather.toml`, and it is only a cache: a file that is missing, cut short, of another version,
//! for another place, from the future or not sane is read as no file at all, never as an error.
//!
//! The bytes are [`encode`]d and [`decode`]d with the time the caller says is now (seconds since
//! 1970); the folder and the file are [`system`](super::system)'s.

use std::{ffi::OsString, path::PathBuf, time::Duration};

use serde::{Deserialize, Serialize};

use super::{forecast::Forecast, place::Place};

/// The version of the file's form. A file of another version is not read: the next answer
/// replaces it.
pub const VERSION: u32 = 1;

/// The name of the file in the cache folder.
pub const FILE_NAME: &str = "weather.json";

/// No cache file is bigger: a forecast is a few kilobytes.
pub const MAX_SIZE: usize = 256 * 1024;

#[derive(Serialize, Deserialize)]
struct Header {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    /// When the answer was got, in seconds since 1970 UTC.
    fetched_at: i64,
    place: Place,
    forecast: Forecast,
}

/// What a cache file holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Cached {
    pub place: Place,
    pub forecast: Forecast,
    /// How long ago it was got, by the clock of the machine now.
    pub age: Duration,
}

/// The file's text for `forecast` of `place`, got at `now` (seconds since 1970).
pub fn encode(place: Place, forecast: &Forecast, now: i64) -> String {
    serde_json::to_string(&Stored {
        version: VERSION,
        fetched_at: now,
        place,
        forecast: forecast.clone(),
    })
    .expect("a forecast is JSON")
}

/// What the file `bytes` holds, at `now` (seconds since 1970); none for anything that is not a
/// cache file of this version with a sane forecast got no later than `now`: a clock that was set
/// back leaves no way to tell how old the forecast is, so it is not used.
pub fn decode(bytes: &[u8], now: i64) -> Option<Cached> {
    if bytes.len() > MAX_SIZE {
        return None;
    }
    let header: Header = serde_json::from_slice(bytes).ok()?;
    if header.version != VERSION {
        return None;
    }
    let stored: Stored = serde_json::from_slice(bytes).ok()?;
    let age = now.checked_sub(stored.fetched_at).filter(|age| *age >= 0)?;
    (stored.place.is_valid() && stored.forecast.is_sane()).then(|| Cached {
        place: stored.place,
        forecast: stored.forecast,
        age: Duration::from_secs(age as u64),
    })
}

/// Where the cache file is: `$XDG_CACHE_HOME/koema/weather.json`, else
/// `~/.cache/koema/weather.json`. None without a home.
pub fn default_path() -> Option<PathBuf> {
    path_in(std::env::var_os("XDG_CACHE_HOME"), std::env::var_os("HOME"))
}

/// [`default_path`] for the given `XDG_CACHE_HOME` and `HOME`; a relative `XDG_CACHE_HOME` is no
/// folder to keep anything in.
pub fn path_in(cache_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let cache = cache_home
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| {
            home.filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".cache"))
        })?;
    Some(cache.join("koema").join(FILE_NAME))
}
