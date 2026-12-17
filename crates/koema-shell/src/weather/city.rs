//! Finding a city by its name: the question asked of the service that finds places, and the list
//! its answer makes. What goes out is the text the person typed, the language of the session
//! (two or three letters) and the number of answers wanted; nothing else.
//!
//! It runs only when the interface asks: the interface is the one that waits for the typing to
//! stop, and asks again for each text it wants a list for.

use glib::Uri;
use koema_config::weather::City;
use serde::Deserialize;

/// The fewest letters of a name that the service answers for.
pub const MIN_CHARS: usize = 2;

/// The most letters of a name that are sent; a longer text is cut here.
pub const MAX_CHARS: usize = 100;

/// How many cities are asked for.
pub const COUNT: usize = 10;

/// The name as it is sent: with the white space at the ends taken off and each run of it inside
/// made one space, and cut at [`MAX_CHARS`]; none when it has fewer than [`MIN_CHARS`] letters,
/// which the service would answer with nothing, so no question is made.
pub fn query(text: &str) -> Option<String> {
    let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(MAX_CHARS).collect();
    let name = name.trim_end().to_owned();
    (name.chars().count() >= MIN_CHARS).then_some(name)
}

/// The address of the question for `text` on the search address `base`, in `language` (the
/// two or three letters [`super::units::language_code`] gives); none when [`query`] has none.
pub fn url(base: &str, text: &str, language: &str) -> Option<String> {
    let name = query(text)?;
    Some(format!(
        "{base}?name={}&count={COUNT}&language={language}&format=json",
        Uri::escape_string(&name, None, false)
    ))
}

#[derive(Deserialize)]
struct RawAnswer {
    results: Option<Vec<RawCity>>,
}

#[derive(Deserialize)]
struct RawCity {
    name: Option<String>,
    admin1: Option<String>,
    country: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    timezone: Option<String>,
}

/// The cities an answer lists, in the order the service gives (the likeliest first); an answer
/// with none is an empty list. A place the service lists without a name or without real
/// coordinates is left out, as is what comes after [`COUNT`]. Not JSON of this shape is an error.
pub fn parse(bytes: &[u8]) -> Result<Vec<City>, String> {
    let raw: RawAnswer = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    Ok(raw
        .results
        .unwrap_or_default()
        .into_iter()
        .filter_map(|raw| {
            City {
                name: raw.name?,
                region: raw.admin1,
                country: raw.country,
                latitude: raw.latitude?,
                longitude: raw.longitude?,
                timezone: raw.timezone,
            }
            .cleaned()
        })
        .take(COUNT)
        .collect())
}
