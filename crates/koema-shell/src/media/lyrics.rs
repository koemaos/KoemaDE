//! The lyrics of what plays: what the service answers and what a player announces, read with
//! the same limits, the rules that decide which song is asked for and which answer is the song,
//! and the sequence of requests. Everything here is text in and text out; the way to the network
//! is [`super::net`]'s, and the times are the caller's.
//!
//! What a player announces (`xesam:asText`) comes from any program of the session, so it is read
//! as the service's answer is: cut at the same limits, and kept as text, never read as markup.

use std::sync::Arc;

use koema_appimage::Client;

/// The most lines kept of one song.
pub const MAX_LINES: usize = 2000;
/// The most letters kept of one line.
pub const MAX_LINE: usize = 500;
/// The most bytes read of an answer, or of a text a player announces.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// The shortest and the longest song asked for, in seconds.
pub const SHORTEST: f64 = 45.0;
pub const LONGEST: f64 = 20.0 * 60.0;
/// How far the duration of an answer may be from the song's, in seconds.
const SLACK: f64 = 10.0;
/// How long a song's lyrics are looked up again after the service could not be reached.
pub const RETRY: std::time::Duration = std::time::Duration::from_secs(60);
/// How many songs the service's answers are kept for, in memory only.
pub const KEPT: usize = 12;
/// What the Painel de mídia says of where the lyrics come from.
pub const CREDIT: &str = "lrclib.net";

/// One line: when it is sung, in seconds, if the lyrics are synchronised.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: Option<f64>,
    pub text: String,
}

/// The lyrics of one song.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    pub synced: bool,
    pub instrumental: bool,
}

impl Lyrics {
    /// The index of the line sung at `seconds`, if the lyrics are synchronised and it has begun.
    pub fn line_at(&self, seconds: f64) -> Option<usize> {
        if !self.synced {
            return None;
        }
        self.lines
            .iter()
            .rposition(|line| line.at.is_some_and(|at| at <= seconds + 0.05))
    }
}

/// The text of a line: no control characters, not past [`MAX_LINE`] letters.
fn clean(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).take(MAX_LINE).collect();
    text.trim().to_owned()
}

/// Synchronised lyrics, `[mm:ss.xx]` before each line, a line with several times being sung at
/// each; sorted; times from 0 to 24 hours; lines without text kept as pauses. None when no line
/// has a valid time.
pub fn parse_synced(text: &str) -> Option<Vec<Line>> {
    let mut lines: Vec<Line> = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim_start();
        let mut times = Vec::new();
        while let Some(tag) = rest.strip_prefix('[') {
            let Some((inside, after)) = tag.split_once(']') else { break };
            match time(inside) {
                Some(at) => times.push(at),
                // a tag that is not a time (`[ar:...]`) is no line
                None => break,
            }
            rest = after;
        }
        let words = clean(rest);
        for at in times {
            if lines.len() >= MAX_LINES {
                break;
            }
            lines.push(Line { at: Some(at), text: words.clone() });
        }
    }
    lines.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    (!lines.is_empty()).then_some(lines)
}

fn time(tag: &str) -> Option<f64> {
    let (minutes, seconds) = tag.split_once(':')?;
    if minutes.is_empty() || !minutes.chars().all(|c| c.is_ascii_digit()) || minutes.len() > 4 {
        return None;
    }
    if !seconds.chars().all(|c| c.is_ascii_digit() || c == '.') || seconds.is_empty() {
        return None;
    }
    let at = minutes.parse::<f64>().ok()? * 60.0 + seconds.parse::<f64>().ok()?;
    (0.0..=24.0 * 3600.0).contains(&at).then_some(at)
}

/// Plain lyrics: one line for each line of the text, no times.
pub fn parse_plain(text: &str) -> Option<Vec<Line>> {
    let lines: Vec<Line> = text
        .lines()
        .take(MAX_LINES)
        .map(|line| Line { at: None, text: clean(line) })
        .collect();
    lines.iter().any(|line| !line.text.is_empty()).then_some(lines)
}

/// The lyrics in `text`, as the service or a player gave it: synchronised when it has times,
/// else plain. None for a text with nothing to sing, or one over [`MAX_BYTES`].
pub fn parse(text: &str) -> Option<Lyrics> {
    if text.len() > MAX_BYTES {
        return None;
    }
    match parse_synced(text) {
        Some(lines) => Some(Lyrics { lines, synced: true, instrumental: false }),
        None => parse_plain(text).map(|lines| Lyrics { lines, synced: false, instrumental: false }),
    }
}

/// Which song is asked about: what the player says, cut as the service wants it.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub title: String,
    /// The artist as the player says it.
    pub artist: String,
    /// Seconds; 0 when the player does not say.
    pub duration: f64,
}

/// The artist without the album some players put after it, or the " - Topic" of a video.
pub fn artist_of(artist: &str) -> String {
    let mut artist = artist;
    for cut in [" — ", " • "] {
        if let Some((before, _)) = artist.split_once(cut) {
            artist = before;
        }
    }
    artist.strip_suffix(" - Topic").unwrap_or(artist).trim().to_owned()
}

/// Why a song is not asked about, when it is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// No title or artist, the title is the artist or the player's name, or a length that no song has.
    NotMusic,
}

/// Whether the song looks like one: with an artist, a title that is not the artist's or the
/// application's name, and a duration, when known, from 45 s to 20 min.
pub fn looks_like_music(title: &str, artist: &str, app_name: &str, duration: f64) -> bool {
    let (title, artist) = (title.trim(), artist.trim());
    !(title.is_empty()
        || artist.is_empty()
        || title.eq_ignore_ascii_case(artist)
        || title.eq_ignore_ascii_case(app_name.trim())
        || (duration > 0.0 && !(SHORTEST..=LONGEST).contains(&duration)))
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The title without what songs add after it: " - ...", " (...", " [...", " feat.".
fn title_core(title: &str) -> &str {
    let mut end = title.len();
    let lower = title.to_lowercase();
    for cut in [" - ", " (", " [", " feat."] {
        if let Some(at) = lower.find(cut) {
            end = end.min(at);
        }
    }
    title.get(..end).unwrap_or(title)
}

/// The artists of a text such as "A feat. B & C".
fn artists_of(text: &str) -> Vec<String> {
    let mut text = text.to_lowercase();
    for separator in [" feat. ", " feat ", " ft. ", " ft ", " & ", " x ", " and ", ",", ";", "/"] {
        text = text.replace(separator, "\u{1}");
    }
    text.split('\u{1}').map(letters).filter(|name| !name.is_empty()).collect()
}

/// Whether an answer of a search is the song asked for: the title equal (also without extras),
/// and the artist equal or one of the artists, or the found artist empty, and the duration
/// within ten seconds, or one of the two unknown.
pub fn matches(found: &Found, request: &Request) -> bool {
    let (want, have) = (letters(&request.title), letters(&found.title));
    let title = have == want
        || letters(title_core(&found.title)) == letters(title_core(&request.title))
        || have == letters(title_core(&request.title));
    if !title || want.is_empty() {
        return false;
    }
    let found_artists = artists_of(&found.artist);
    let artist = found_artists.is_empty()
        || artists_of(&request.artist).iter().any(|wanted| {
            found_artists.iter().any(|have| {
                have == wanted
                    || (wanted.chars().count() >= 3 && have.contains(wanted.as_str()))
                    || (have.chars().count() >= 3 && wanted.contains(have.as_str()))
            })
        });
    let duration = request.duration <= 0.0 || found.duration <= 0.0 || (found.duration - request.duration).abs() <= SLACK;
    artist && duration
}

/// One answer of the service.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub title: String,
    pub artist: String,
    pub duration: f64,
    pub synced: Option<String>,
    pub plain: Option<String>,
    pub instrumental: bool,
}

fn found(value: &serde_json::Value) -> Option<Found> {
    let text = |key: &str| value.get(key).and_then(|v| v.as_str()).filter(|t| !t.is_empty()).map(str::to_owned);
    Some(Found {
        title: text("trackName").unwrap_or_default(),
        artist: text("artistName").unwrap_or_default(),
        duration: value.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0),
        synced: text("syncedLyrics"),
        plain: text("plainLyrics"),
        instrumental: value.get("instrumental").and_then(|v| v.as_bool()).unwrap_or(false),
    })
}

/// The lyrics an answer holds: the synchronised ones, else the plain, else "instrumental".
fn lyrics_of(found: &Found, synced_only: bool) -> Option<Lyrics> {
    if let Some(lyrics) = found.synced.as_deref().and_then(parse_synced) {
        return Some(Lyrics { lines: lyrics, synced: true, instrumental: false });
    }
    if synced_only {
        return None;
    }
    if let Some(lines) = found.plain.as_deref().filter(|t| t.len() <= MAX_BYTES).and_then(parse_plain) {
        return Some(Lyrics { lines, synced: false, instrumental: false });
    }
    found.instrumental.then(|| Lyrics { instrumental: true, ..Lyrics::default() })
}

/// What the search came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Found(Arc<Lyrics>),
    /// The service answered and has nothing for this song.
    NotFound,
    /// The service could not be reached, or answered nonsense.
    Failed,
}

fn encode(text: &str) -> String {
    glib::Uri::escape_string(text, None, true).to_string()
}

/// The addresses a request asks, in order: the exact one when the duration is known, the search
/// by artist and title, the loose search. Only the title, the artist and the duration are in them.
pub fn addresses(base: &str, request: &Request) -> [Option<String>; 3] {
    let (title, artist) = (encode(&request.title), encode(&artist_of(&request.artist)));
    let exact = (request.duration > 0.0).then(|| {
        format!(
            "{base}/api/get?artist_name={artist}&track_name={title}&duration={}",
            request.duration.round() as u64
        )
    });
    let first_artist = artists_of_first(&artist_of(&request.artist));
    let loose = format!(
        "{base}/api/search?q={}",
        encode(&format!("{} {first_artist}", title_core(&request.title)))
    );
    [exact, Some(format!("{base}/api/search?artist_name={artist}&track_name={title}")), Some(loose)]
}

/// The first artist of "A feat. B, C", as it is written.
fn artists_of_first(artist: &str) -> String {
    let mut end = artist.len();
    let lower = artist.to_lowercase();
    for cut in [" feat. ", " feat ", " ft. ", " ft ", " & ", " x ", " and ", ",", ";", "/"] {
        if let Some(at) = lower.find(cut) {
            end = end.min(at);
        }
    }
    artist.get(..end).unwrap_or(artist).trim().to_owned()
}

fn ask(client: &Client, address: &str, cancel: &gio::Cancellable) -> Option<serde_json::Value> {
    let (_, body) = client.get(address, "application/json", MAX_BYTES, cancel).ok()?;
    serde_json::from_slice(&body).ok()
}

/// Looks the song up, blocking: the exact address, then the two searches. The first answers
/// accepted by [`matches`] win; a search is read twice, first for answers with times, then any.
pub fn search(client: &Client, base: &str, request: &Request, cancel: &gio::Cancellable) -> Outcome {
    let [exact, search, loose] = addresses(base, request);
    if let Some(address) = exact
        && let Some(value) = ask(client, &address, cancel)
        && let Some(lyrics) = found(&value).and_then(|f| lyrics_of(&f, false))
    {
        // taken as it comes, without looking at the title
        return Outcome::Found(Arc::new(lyrics));
    }
    let pick = |value: &serde_json::Value| -> Option<Lyrics> {
        let list: Vec<Found> = value.as_array()?.iter().filter_map(found).filter(|f| matches(f, request)).collect();
        [true, false].into_iter().find_map(|synced_only| list.iter().find_map(|f| lyrics_of(f, synced_only)))
    };
    let Some(answer) = ask(client, &search.expect("always"), cancel).filter(|v| v.is_array()) else {
        return Outcome::Failed;
    };
    if let Some(lyrics) = pick(&answer) {
        return Outcome::Found(Arc::new(lyrics));
    }
    match ask(client, &loose.expect("always"), cancel).as_ref().and_then(pick) {
        Some(lyrics) => Outcome::Found(Arc::new(lyrics)),
        None => Outcome::NotFound,
    }
}
