//! The catalogue: the AppStream collection files of a folder the caller gives (`xml/*.xml.gz`,
//! with the icons in `icons/<origin>/<size>/`), read as a stream and turned into the apps the
//! Loja shows. Every text of it is data, never markup: names, summaries and descriptions come out as
//! plain text with paragraphs and list items, bounded, and a link or an image of the catalogue is
//! only ever kept as a string for the page to decide on (`screenshots` are fetched only by the
//! app's page, only over `https`; the descriptions' links and images are dropped here).
//!
//! The texts are in the session's language (`languages`, best first) with the unlabelled text,
//! which is English, behind it.

use std::{
    collections::HashSet,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

use gettextrs::gettext;
use gio::prelude::*;
use quick_xml::{Reader, events::Event};

use crate::web::valid_id;

/// The most of each text the interface is ever given, in characters.
pub const MAX_NAME: usize = 120;
pub const MAX_SUMMARY: usize = 300;
pub const MAX_BLOCK: usize = 1200;
pub const MAX_BLOCKS: usize = 24;
pub const MAX_KEYWORDS: usize = 24;
pub const MAX_RELEASES: usize = 5;
pub const MAX_SCREENSHOTS: usize = 8;
/// Bytes of a text kept while it is read (a longer one is cut after: nothing grows with the file).
const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Apps taken from the files of one reading, and bytes of XML after gunzipping one file.
pub const MAX_APPS: usize = 100_000;
pub const MAX_XML_BYTES: u64 = 400 * 1024 * 1024;
/// Ids a component may claim to provide or replace.
const MAX_CLAIMS: usize = 16;

/// A paragraph or a list item of a description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(String),
    Item(String),
}

impl Block {
    pub fn text(&self) -> &str {
        match self {
            Self::Paragraph(text) | Self::Item(text) => text,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// Seconds since 1970, when the file says it.
    pub when: Option<i64>,
    pub notes: Vec<Block>,
}

/// The age rating of an app (OARS): what the catalogue says of each kind of content. The parental
/// control reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContentRating {
    /// `oars-1.0` or `oars-1.1`.
    pub kind: String,
    pub levels: Vec<(String, String)>,
}

/// Where an app comes from, as a person is told it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    Arch,
    KoemaOs,
    /// A repository the catalogue does not say more about.
    Repository,
    Flatpak,
    Aur,
}

impl Badge {
    pub fn label(self) -> String {
        match self {
            Self::Arch => gettext("Do Arch"),
            Self::KoemaOs => gettext("Do KoemaOS"),
            Self::Repository => gettext("Dos repositórios"),
            Self::Flatpak => gettext("Flatpak"),
            Self::Aur => gettext("AUR, receita da comunidade"),
        }
    }

    /// The badge of a repository by the `origin` of its AppStream file.
    pub fn of_origin(origin: &str) -> Self {
        if origin.starts_with("archlinux-") {
            Self::Arch
        } else if origin == "koema" || origin == "koemaos" || origin.starts_with("koema-") || origin.starts_with("koemaos-") {
            Self::KoemaOs
        } else {
            Self::Repository
        }
    }
}

/// What a `<bundle type="flatpak">` names: `app/<id>/<arch>/<branch>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bundle {
    pub reference: String,
    pub id: String,
    pub arch: String,
    pub branch: String,
}

/// Flathub's mark that the developer proved they own the app, and how.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verified {
    /// `website`, `login_provider` or `manual`.
    pub method: String,
    /// The site or the account that proved it, when the catalogue says.
    pub by: String,
}

/// How a source came to be in a card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Join {
    /// The card's first source, or the same AppStream id.
    #[default]
    Id,
    /// A rename a repository declared (`<provides>`/`<replaces>`), see `join`.
    Rename,
}

/// One place an app can be had from, with what only that place says. A card has one or more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub badge: Badge,
    /// The `origin` of the catalogue file.
    pub origin: String,
    /// The AppStream id as this source writes it (`.desktop` and all).
    pub id: String,
    /// The package of a repository.
    pub package: String,
    /// What Flatpak installs; `None` for a repository.
    pub bundle: Option<Bundle>,
    /// The newest release of this source.
    pub version: Option<String>,
    /// Bytes to install, when something knows (the catalogues do not say; PackageKit and the Flatpak
    /// plan do).
    pub size: Option<u64>,
    pub license: Option<String>,
    pub verified: Option<Verified>,
    pub rating: Option<ContentRating>,
    /// The ids this source's component says it provides or replaces.
    pub claims: Vec<String>,
    pub joined: Join,
}

impl Source {
    pub fn is_flatpak(&self) -> bool {
        self.bundle.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct App {
    /// AppStream's id, which cards of other sources are joined by (never the name).
    pub id: String,
    /// The package that has it.
    pub package: String,
    pub name: String,
    pub summary: String,
    pub description: Vec<Block>,
    pub keywords: Vec<String>,
    /// AppStream's categories as the file gives them.
    pub categories: Vec<String>,
    /// The icon file of the catalogue, when it is there.
    pub icon: Option<PathBuf>,
    /// The name of an icon of the icon theme, when the file has one.
    pub icon_name: Option<String>,
    /// The addresses of the screenshots, in order, as the file gives them (any scheme).
    pub screenshots: Vec<String>,
    pub releases: Vec<Release>,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub developer: Option<String>,
    pub rating: Option<ContentRating>,
    /// The menu entry the file names (`<launchable type="desktop-id">`), when it does: Arch's
    /// catalogue has ids (`org.videolan.vlc`) that are not their file's name (`vlc.desktop`).
    pub launchable: Option<String>,
    /// Where it can be had, in the order repositories, Flatpak. One per source.
    pub sources: Vec<Source>,
}

impl App {
    /// The id that cards are joined by: AppStream's, without the `.desktop` some catalogues add.
    pub fn key(&self) -> &str {
        key(&self.id)
    }

    /// Flathub's verified mark, when the Flatpak source has it.
    pub fn verified(&self) -> Option<&Verified> {
        self.sources.iter().find_map(|s| s.verified.as_ref())
    }
}

/// `id` as cards are joined by: no `.desktop` suffix.
pub fn key(id: &str) -> &str {
    id.strip_suffix(".desktop").filter(|rest| !rest.is_empty()).unwrap_or(id)
}

impl App {
    /// The id of the app's menu entry: AppStream's id, which ends with `.desktop` in the files that
    /// name one.
    pub fn desktop_id(&self) -> String {
        if let Some(named) = &self.launchable {
            return named.clone();
        }
        match self.id.ends_with(".desktop") {
            true => self.id.clone(),
            false => format!("{}.desktop", self.id),
        }
    }
}

#[derive(Debug, Default)]
pub struct Catalog {
    pub apps: Vec<App>,
}

/// Why there is no catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No `xml/` folder with files: the package of the catalogue is not installed.
    Missing,
    /// There are files and none could be read.
    Unreadable(String),
}

/// The languages of the session, best first, as AppStream names them (`pt_BR`, `pt`): no `C`,
/// no encoding.
pub fn session_languages() -> Vec<String> {
    let mut languages: Vec<String> = Vec::new();
    for name in glib::language_names() {
        let name = name.split(['.', '@']).next().unwrap_or_default().to_owned();
        if name != "C" && name != "POSIX" && !name.is_empty() && !languages.contains(&name) {
            languages.push(name);
        }
    }
    languages
}

/// The apps of the catalogue in `dir`, the texts in `languages`. Reading is slow (a catalogue is
/// tens of megabytes of text): the window reads it away from its main loop.
pub fn read(dir: &Path, languages: &[String]) -> Result<Catalog, Error> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("xml"))
        .map_err(|_| Error::Missing)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.to_string_lossy().ends_with(".xml.gz"))
        .collect();
    if files.is_empty() {
        return Err(Error::Missing);
    }
    files.sort();
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    let mut last_error = None;
    let mut read_any = false;
    for file in &files {
        match read_file(file, dir, languages, false, &mut apps, &mut seen) {
            Ok(()) => read_any = true,
            Err(why) => last_error = Some(why),
        }
    }
    // by name, so that every list is in it and a tie in the search falls by it
    apps.sort_by_cached_key(|app| crate::search::fold(&app.name));
    match (read_any, last_error) {
        (false, Some(why)) => Err(Error::Unreadable(why)),
        _ => Ok(Catalog { apps }),
    }
}

/// The apps of Flathub's catalogue in `dir` (`appstream.xml.gz` and `icons/<size>/`, as the flatpak
/// keeps it: `koema_flatpak::Catalogue::dir`), each with its Flatpak source. A component whose
/// `<bundle>` is missing, is not an app of the component's own id, or is not shaped
/// `app/<id>/<arch>/<branch>` is left out: it could not be installed, or would install another app.
/// A file broken in the middle is `Unreadable` and gives no apps at all.
pub fn read_flatpak(dir: &Path, languages: &[String]) -> Result<Catalog, Error> {
    let file = dir.join("appstream.xml.gz");
    if !file.is_file() {
        return Err(Error::Missing);
    }
    let mut apps = Vec::new();
    read_file(&file, dir, languages, true, &mut apps, &mut HashSet::new()).map_err(Error::Unreadable)?;
    apps.retain(|app| app.sources.iter().any(Source::is_flatpak));
    apps.sort_by_cached_key(|app| crate::search::fold(&app.name));
    Ok(Catalog { apps })
}

/// One file, gunzipped as it is read with GIO's own converter. `flat`: Flathub's layout and marks.
fn read_file(
    file: &Path,
    dir: &Path,
    languages: &[String],
    flat: bool,
    apps: &mut Vec<App>,
    seen: &mut HashSet<String>,
) -> Result<(), String> {
    let stream = gio::File::for_path(file)
        .read(gio::Cancellable::NONE)
        .map_err(|error| error.to_string())?;
    let gunzip = gio::ZlibDecompressor::new(gio::ZlibCompressorFormat::Gzip);
    let stream = gio::ConverterInputStream::new(&stream, &gunzip);
    let reader = BufReader::with_capacity(1 << 16, std::io::Read::take(stream.into_read(), MAX_XML_BYTES));
    parse(reader, dir, languages, flat, apps, seen)
}

/// What an element's `xml:lang` makes of it: its place in the preferences (0 the best), or `None`
/// for a language nobody asked for. The unlabelled text and `en` come after every preference.
fn rank(lang: Option<&str>, languages: &[String]) -> Option<usize> {
    let Some(lang) = lang else {
        return Some(languages.len());
    };
    let lang = lang.replace('-', "_");
    let lang = lang.split(['.', '@']).next().unwrap_or_default();
    match languages.iter().position(|wanted| wanted == lang) {
        Some(at) => Some(at),
        None if lang == "en" => Some(languages.len() + 1),
        None => None,
    }
}

/// A text with its language's rank, the best kept.
#[derive(Default)]
struct Said {
    best: Option<(usize, String)>,
}

impl Said {
    fn offer(&mut self, rank: usize, text: String) {
        if !text.is_empty() && self.best.as_ref().is_none_or(|(best, _)| rank < *best) {
            self.best = Some((rank, text));
        }
    }

    fn take(&mut self) -> String {
        self.best.take().map(|(_, text)| text).unwrap_or_default()
    }
}

/// Blocks with their language's rank: those of the best rank are kept.
#[derive(Default)]
struct SaidBlocks(Vec<(usize, Block)>);

impl SaidBlocks {
    fn take(&mut self) -> Vec<Block> {
        let best = self.0.iter().map(|(rank, _)| *rank).min();
        let blocks = std::mem::take(&mut self.0)
            .into_iter()
            .filter(|(rank, _)| Some(*rank) == best)
            .map(|(_, block)| block)
            .filter(|block| !block.text().is_empty())
            .take(MAX_BLOCKS)
            .collect();
        blocks
    }
}

/// A character that draws nothing or turns the text around (zero-width spaces and joiners, the marks
/// and overrides of the direction, the byte-order mark): a name of an app could hide or reverse
/// with them what the person reads.
fn invisible(c: char) -> bool {
    matches!(c as u32, 0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0x3164 | 0xFEFF | 0xFFA0)
}

/// `text` as one line of plain words: blanks collapsed, control characters gone, cut at `max`
/// characters with an ellipsis.
pub fn plain(text: &str, max: usize) -> String {
    // what draws nothing goes first, so that the blanks around it collapse with the others
    let shown: String = text.chars().filter(|&c| c.is_whitespace() || !(c.is_control() || invisible(c))).collect();
    let mut line = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > max {
        line = line.chars().take(max.saturating_sub(1)).collect::<String>().trim_end().to_owned() + "…";
    }
    line
}

#[derive(Default)]
struct Draft {
    id: String,
    package: String,
    name: Said,
    summary: Said,
    description: SaidBlocks,
    keywords: Vec<(usize, String)>,
    categories: Vec<String>,
    /// `(width, file)` of the cached icons.
    icons: Vec<(u32, String)>,
    icon_name: Option<String>,
    shots: Vec<(bool, String)>,
    releases: Vec<Release>,
    release_notes: SaidBlocks,
    license: Option<String>,
    homepage: Option<String>,
    developer: Said,
    developer_legacy: Said,
    rating: Option<ContentRating>,
    bundle: Option<String>,
    launchable: Option<String>,
    /// `(key, value)` of `<custom>` that Flathub's verification wrote.
    custom: Vec<(String, String)>,
    claims: Vec<String>,
}

fn attribute(element: &quick_xml::events::BytesStart<'_>, name: &str) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name.as_bytes())
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))
}

fn parse(
    source: impl BufRead,
    dir: &Path,
    languages: &[String],
    flat: bool,
    apps: &mut Vec<App>,
    seen: &mut HashSet<String>,
) -> Result<(), String> {
    let mut reader = Reader::from_reader(source);
    // an empty element is a start and an end, so that both are read the same way
    reader.config_mut().expand_empty_elements = true;
    let mut buffer = Vec::new();
    // the open elements, by name
    let mut path: Vec<String> = Vec::new();
    let mut origin = String::new();
    let mut draft: Option<Draft> = None;
    // the text collected for the element being read, if it is one that is wanted
    let mut text = String::new();
    let mut collecting = false;
    // how deep the element being read is
    let mut collect_at: Option<usize> = None;
    // what the element being read is for: the rank of its language
    let mut lang_rank: Option<usize> = None;
    let mut extra: Option<String> = None;
    // `(rank, in a list)` of the description being read: a `<p>` or `<li>` takes its own `xml:lang`
    // or its description's
    let mut description_rank: Option<usize> = None;
    let mut skip_component = false;
    loop {
        buffer.clear();
        let event = reader.read_event_into(&mut buffer).map_err(|error| error.to_string())?;
        match event {
            Event::Start(element) => {
                let name = String::from_utf8_lossy(element.local_name().as_ref()).into_owned();
                let parent = path.last().cloned().unwrap_or_default();
                let depth = path.len();
                let lang = attribute(&element, "xml:lang");
                match (name.as_str(), depth) {
                    ("components", 0) => origin = attribute(&element, "origin").unwrap_or_default(),
                    ("component", 1) => {
                        skip_component = !matches!(attribute(&element, "type").as_deref(), Some("desktop-application" | "desktop"))
                            || attribute(&element, "merge").is_some();
                        draft = (!skip_component).then(Draft::default);
                    }
                    _ if skip_component || draft.is_none() => {}
                    // `<em>`, `<code>` and the like inside a text: their text is the text's
                    _ if collecting => {}
                    _ => {
                        let draft = draft.as_mut().unwrap();
                        collecting = false;
                        text.clear();
                        extra = None;
                        lang_rank = rank(lang.as_deref(), languages);
                        match (parent.as_str(), name.as_str()) {
                            ("component", "id" | "pkgname" | "project_license" | "name" | "summary") => {
                                collecting = true;
                            }
                            ("component", "description") => description_rank = lang_rank,
                            ("description", "p") | ("ul" | "ol", "li") => {
                                // its own language, or the description's
                                lang_rank = lang.as_deref().map_or(description_rank, |_| lang_rank);
                                collecting = true;
                            }
                            ("keywords", "keyword") | ("categories", "category") => collecting = true,
                            ("component", "icon") => {
                                let kind = attribute(&element, "type").unwrap_or_default();
                                if kind == "cached" || kind == "stock" {
                                    let width = attribute(&element, "width").unwrap_or_default();
                                    extra = Some(format!("{kind}:{width}"));
                                    collecting = true;
                                }
                            }
                            ("screenshot", "image") => {
                                if attribute(&element, "type").as_deref().is_none_or(|kind| kind == "source") {
                                    collecting = true;
                                    extra = Some(String::new());
                                }
                            }
                            ("screenshots", "screenshot") => {
                                // `default` first: marked here, put in front when it closes
                                extra = Some(attribute(&element, "type").unwrap_or_default());
                                draft.shots.push((extra.as_deref() == Some("default"), String::new()));
                            }
                            ("releases", "release") => {
                                draft.releases.push(Release {
                                    version: plain(&attribute(&element, "version").unwrap_or_default(), MAX_NAME),
                                    when: attribute(&element, "timestamp")
                                        .and_then(|t| t.parse().ok())
                                        .or_else(|| attribute(&element, "date").and_then(|d| date_seconds(&d))),
                                    notes: Vec::new(),
                                });
                            }
                            ("release", "description") => description_rank = lang_rank,
                            ("component", "url") => {
                                if attribute(&element, "type").as_deref() == Some("homepage") {
                                    collecting = true;
                                }
                            }
                            ("component", "developer") => {}
                            ("component", "launchable") => collecting = attribute(&element, "type").as_deref() == Some("desktop-id"),
                            ("component", "bundle") => collecting = attribute(&element, "type").as_deref() == Some("flatpak"),
                            ("custom", "value") => {
                                extra = attribute(&element, "key").filter(|key| key.starts_with("flathub::verification::"));
                                collecting = extra.is_some();
                            }
                            ("provides" | "replaces", "id") => collecting = true,
                            ("developer", "name") | ("component", "developer_name") => collecting = true,
                            ("component", "content_rating") => {
                                draft.rating = Some(ContentRating {
                                    kind: plain(&attribute(&element, "type").unwrap_or_default(), 16),
                                    levels: Vec::new(),
                                });
                            }
                            ("content_rating", "content_attribute") => {
                                extra = Some(plain(&attribute(&element, "id").unwrap_or_default(), 48));
                                collecting = true;
                            }
                            _ => {}
                        }
                    }
                }
                if collecting && collect_at.is_none() {
                    collect_at = Some(depth);
                }
                path.push(name);
            }
            Event::Text(t) if collecting => {
                let said = t.decode().map_err(|error| error.to_string())?;
                if text.len() < MAX_TEXT_BYTES {
                    text.push_str(&said);
                }
            }
            Event::GeneralRef(reference) if collecting => {
                if let Ok(Some(c)) = reference.resolve_char_ref() {
                    text.push(c);
                } else {
                    text.push_str(match &*reference.decode().map_err(|error| error.to_string())? {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    });
                }
            }
            Event::End(element) => {
                let name = String::from_utf8_lossy(element.local_name().as_ref()).into_owned();
                path.pop();
                let parent = path.last().cloned().unwrap_or_default();
                // the end of an element inside a text that is being read
                if collecting && collect_at.is_some_and(|at| path.len() > at) {
                    continue;
                }
                if name == "component" && path.len() == 1 {
                    if let Some(draft) = draft.take()
                        && valid_id(&draft.id)
                        && (draft.package.is_empty() || valid_package(&draft.package))
                        && apps.len() < MAX_APPS
                        && seen.insert(draft.id.clone())
                    {
                        apps.push(finish(draft, &origin, dir, flat));
                    }
                    skip_component = false;
                } else if let Some(draft) = draft.as_mut().filter(|_| !skip_component) {
                    close(
                        &name,
                        &parent,
                        &mut text,
                        &mut collecting,
                        lang_rank,
                        &mut extra,
                        path.iter().any(|open| open == "release"),
                        Some(draft),
                    );
                    collect_at = None;
                }
            }
            Event::Eof if !path.is_empty() => return Err("unexpected end of the file".to_owned()),
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

fn date_seconds(date: &str) -> Option<i64> {
    let (y, rest) = date.split_once('-')?;
    let (m, d) = rest.split_once('-')?;
    let day = glib::DateTime::from_utc(y.parse().ok()?, m.parse().ok()?, d.get(..2)?.parse().ok()?, 0, 0, 0.0).ok()?;
    Some(day.to_unix())
}

/// An element ended: its text goes where it belongs.
#[allow(clippy::too_many_arguments)]
fn close(
    name: &str,
    parent: &str,
    text: &mut String,
    collecting: &mut bool,
    lang_rank: Option<usize>,
    extra: &mut Option<String>,
    in_release: bool,
    draft: Option<&mut Draft>,
) {
    let Some(draft) = draft else { return };
    if !*collecting {
        // an element that only holds others
        if name == "release" {
            let notes = draft.release_notes.take();
            if let Some(release) = draft.releases.last_mut() {
                release.notes = notes;
            }
        }
        if name == "screenshot" {
            // the `default` one first: those marked go before the others
            let shots = std::mem::take(&mut draft.shots);
            let (mut first, rest): (Vec<_>, Vec<_>) = shots.into_iter().partition(|(default, _)| *default);
            first.extend(rest);
            draft.shots = first;
        }
        return;
    }
    *collecting = false;
    let said = std::mem::take(text);
    let line = |max| plain(&said, max);
    match (parent, name) {
        // as they were written: `valid_id` and `valid_package` judge them at the end of the component
        ("component", "id") => draft.id = said.trim().to_owned(),
        ("component", "pkgname") => draft.package = said.trim().to_owned(),
        ("component", "launchable") => {
            // a file name of the menu, never a path
            let named = line(MAX_NAME);
            draft.launchable = named.strip_suffix(".desktop").filter(|stem| safe_part(stem)).map(|_| named.clone());
        }
        ("component", "bundle") => draft.bundle = Some(said.trim().to_owned()),
        ("custom", "value") => {
            if let Some(key) = extra.take()
                && draft.custom.len() < MAX_CLAIMS
            {
                draft.custom.push((key, line(MAX_NAME)));
            }
        }
        ("provides" | "replaces", "id") => {
            if valid_id(key(said.trim())) && draft.claims.len() < MAX_CLAIMS {
                draft.claims.push(said.trim().to_owned());
            }
        }
        ("component", "project_license") => draft.license = Some(line(MAX_NAME)).filter(|l| !l.is_empty()),
        ("component", "name") => {
            if let Some(rank) = lang_rank {
                draft.name.offer(rank, line(MAX_NAME));
            }
        }
        ("component", "summary") => {
            if let Some(rank) = lang_rank {
                draft.summary.offer(rank, line(MAX_SUMMARY));
            }
        }
        ("description", "p") | ("ul" | "ol", "li") => {
            if let Some(rank) = lang_rank {
                let block = line(MAX_BLOCK);
                let block = if name == "li" { Block::Item(block) } else { Block::Paragraph(block) };
                match in_release {
                    true => draft.release_notes.0.push((rank, block)),
                    false => draft.description.0.push((rank, block)),
                }
            }
        }
        ("keywords", "keyword") => {
            if let Some(rank) = lang_rank {
                draft.keywords.push((rank, line(MAX_NAME)));
            }
        }
        ("categories", "category") => draft.categories.push(line(MAX_NAME)),
        ("component", "icon") => {
            let kind = extra.take().unwrap_or_default();
            match kind.split_once(':') {
                Some(("cached", width)) => draft.icons.push((width.parse().unwrap_or(0), said.trim().to_owned())),
                // a theme's name, never a path nor a word with blanks: GTK looks a name up in the theme's folders
                Some(("stock", _)) => draft.icon_name = Some(line(MAX_NAME)).filter(|n| !n.is_empty() && !n.starts_with('.') && !n.contains(|c: char| c == '/' || c == '\\' || c.is_whitespace())),
                _ => {}
            }
        }
        ("screenshot", "image") => {
            let url = said.trim().to_owned();
            if let Some(last) = draft.shots.last_mut().filter(|(_, last)| last.is_empty()) {
                last.1 = url;
            }
        }
        ("component", "url") => draft.homepage = Some(said.trim().to_owned()).filter(|u| !u.is_empty()),
        ("developer", "name") => {
            if let Some(rank) = lang_rank {
                draft.developer.offer(rank, line(MAX_NAME));
            }
        }
        ("component", "developer_name") => {
            if let Some(rank) = lang_rank {
                draft.developer_legacy.offer(rank, line(MAX_NAME));
            }
        }
        ("content_rating", "content_attribute") => {
            if let Some(rating) = draft.rating.as_mut() {
                rating.levels.push((extra.take().unwrap_or_default(), line(16)));
            }
        }
        _ => {}
    }
}

/// A package's name, with the letters pacman allows. An id and a package go to D-Bus, to addresses and
/// to commands as they are: a component with any other letter in them is left out whole, never
/// mended (mended, it could become the id of another app).
fn valid_package(name: &str) -> bool {
    name.len() <= 255 && !name.starts_with(['-', '.']) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
}

/// The apps' drafts become apps; what a draft does not have stays empty.
fn finish(mut draft: Draft, origin: &str, dir: &Path, flat: bool) -> App {
    let origin = if valid_id(origin) { origin } else { "" };
    // the biggest cached icon the folder has: `icons/<origin>/<size>/` of the repositories,
    // `icons/<size>/` of Flathub's
    draft.icons.sort_by_key(|(width, _)| std::cmp::Reverse(*width));
    let icon = draft.icons.iter().find_map(|(width, file)| {
        let safe = !file.is_empty() && !file.contains('/') && file != ".." && (flat || !origin.is_empty());
        let size = format!("{width}x{width}");
        let base = dir.join("icons");
        let path = if flat { base.join(size) } else { base.join(origin).join(size) }.join(file);
        (safe && path.is_file()).then_some(path)
    });
    draft.keywords.sort_by_key(|(rank, _)| *rank);
    let best = draft.keywords.first().map(|(rank, _)| *rank);
    let keywords = draft
        .keywords
        .into_iter()
        .filter(|(rank, _)| Some(*rank) == best)
        .map(|(_, keyword)| keyword)
        .filter(|keyword| !keyword.is_empty())
        .take(MAX_KEYWORDS)
        .collect();
    let mut releases = draft.releases;
    releases.sort_by_key(|release| std::cmp::Reverse(release.when));
    releases.truncate(MAX_RELEASES);
    let mut developer = draft.developer.take();
    if developer.is_empty() {
        developer = draft.developer_legacy.take();
    }
    let mut name = draft.name.take();
    if name.is_empty() {
        name = draft.id.clone();
    }
    let flatpak = flat.then(|| bundle(draft.bundle.as_deref(), &draft.id)).flatten();
    let source = Source {
        badge: if flat { Badge::Flatpak } else { Badge::of_origin(origin) },
        origin: origin.to_owned(),
        id: draft.id.clone(),
        package: draft.package.clone(),
        bundle: flatpak,
        version: releases.first().map(|r| r.version.clone()).filter(|v| !v.is_empty()),
        size: None,
        license: draft.license.clone(),
        verified: if flat { verified(&draft.custom) } else { None },
        rating: draft.rating.clone(),
        claims: draft.claims.iter().map(|c| key(c).to_owned()).filter(|c| c != key(&draft.id)).collect(),
        joined: Join::Id,
    };
    App {
        id: draft.id,
        package: draft.package,
        name,
        summary: draft.summary.take(),
        description: draft.description.take(),
        keywords,
        categories: draft.categories,
        icon,
        icon_name: draft.icon_name,
        screenshots: draft
            .shots
            .into_iter()
            .map(|(_, url)| url)
            .filter(|url| !url.is_empty())
            .take(MAX_SCREENSHOTS)
            .collect(),
        releases,
        license: draft.license,
        homepage: draft.homepage,
        developer: Some(developer).filter(|d| !d.is_empty()),
        rating: draft.rating,
        launchable: draft.launchable,
        sources: vec![source],
    }
}

fn safe_part(part: &str) -> bool {
    !part.is_empty() && part.len() <= 64 && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && !part.starts_with('.')
}

/// The Flatpak a component names, if it is shaped `app/<id>/<arch>/<branch>` and is the component's own
/// id: a component must not point at another app's bundle.
fn bundle(text: Option<&str>, id: &str) -> Option<Bundle> {
    let mut parts = text?.split('/');
    let (kind, app, arch, branch) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || kind != "app" || ![app, arch, branch].into_iter().all(safe_part) || app != key(id) {
        return None;
    }
    Some(Bundle { reference: format!("app/{app}/{arch}/{branch}"), id: app.to_owned(), arch: arch.to_owned(), branch: branch.to_owned() })
}

/// The mark, from the values Flathub wrote in `<custom>`.
fn verified(custom: &[(String, String)]) -> Option<Verified> {
    let get = |name: &str| {
        custom.iter().find(|(key, _)| key.strip_prefix("flathub::verification::") == Some(name)).map(|(_, v)| v.as_str()).unwrap_or_default()
    };
    if get("verified") != "true" {
        return None;
    }
    let method = get("method").to_owned();
    let by = match method.as_str() {
        "website" => get("website").to_owned(),
        "login_provider" => format!("{} ({})", get("login_name"), get("login_provider")).replace(" ()", ""),
        _ => String::new(),
    };
    Some(Verified { method, by })
}
