//! What the Menu Iniciar shows of the installed apps: the pinned ones, every one by letter, and
//! what a search finds. Its source, [`installed`], is the system's app files, those GIO says a menu
//! shows (not hidden, and for this desktop); tests pass a plain list. Also where the Menu goes and
//! how big it is.

use gio::prelude::*;
use koema_config::fold;

/// An app the Menu Iniciar lists, as its app file describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The app file's id, e.g. `org.gnome.Nautilus.desktop`.
    pub id: String,
    pub name: String,
    pub generic_name: Option<String>,
    pub keywords: Vec<String>,
    /// What the app file says the app is (its `Comment`, in the user's language), in a few words:
    /// a result shows it under the name, and a search looks in it last.
    pub description: Option<String>,
}

/// What the Menu shows for what is typed.
#[derive(Debug, PartialEq)]
pub enum Shown<'a> {
    /// Nothing typed: the pinned apps in a grid, then every app by letter.
    Browse,
    /// The apps found, the best first.
    Found(Vec<&'a Entry>),
    /// Something typed, and nothing matches it.
    NothingFound,
}

/// What the Menu shows for `text`.
pub fn shown<'a>(apps: &'a [Entry], text: &str) -> Shown<'a> {
    if text.trim().is_empty() {
        return Shown::Browse;
    }
    match search(apps, text) {
        found if found.is_empty() => Shown::NothingFound,
        found => Shown::Found(found),
    }
}

/// What Esc does with the Menu.
#[derive(Debug, PartialEq)]
pub enum Escape {
    /// Empties the search field.
    Clear,
    /// Closes the Menu.
    Close,
}

/// Esc empties the search; with nothing typed, it closes the Menu.
pub fn escape(typed: &str) -> Escape {
    if typed.is_empty() {
        Escape::Close
    } else {
        Escape::Clear
    }
}

/// The apps with the file ids `ids`, in their order, those not installed left out and an id that
/// comes twice shown once.
pub fn pinned_apps<'a>(apps: &'a [Entry], ids: &[String]) -> Vec<&'a Entry> {
    let mut found: Vec<&Entry> = Vec::new();
    for id in ids {
        let app = apps.iter().find(|app| &app.id == id);
        found.extend(app.filter(|app| !found.iter().any(|seen| seen.id == app.id)));
    }
    found
}

/// Every app by name, under the letter its name starts with, the letters in order: an accent is
/// ignored (É is under E), and a name that starts with a digit or a symbol is under `#`, first.
pub fn by_letter(apps: &[Entry]) -> Vec<(String, Vec<&Entry>)> {
    let mut groups: Vec<(String, Vec<&Entry>)> = Vec::new();
    for app in search(apps, "") {
        let letter = fold(app.name.trim())
            .chars()
            .next()
            .filter(|c| c.is_alphabetic())
            .map_or_else(|| "#".to_owned(), |c| c.to_uppercase().collect());
        match groups.iter_mut().find(|(of, _)| *of == letter) {
            Some((_, found)) => found.push(app),
            None => groups.push((letter, vec![app])),
        }
    }
    // `#` comes before the letters in the plain order of the strings
    groups.sort_by(|(a, _), (b, _)| a.cmp(b));
    groups
}

/// The first letter of `name`, upper case, for an avatar without a photo; `?` when it has none.
pub fn initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

/// How many pinned apps there are to a line of the grid.
pub const COLUMNS: usize = 6;
/// Between the Menu and the bar, and between the Menu and the monitor's edge at the left.
pub const GAP: i32 = 12;
/// The Menu's width on a monitor with room for it, and the most it is tall.
const WIDTH: i32 = 648;
const MAX_HEIGHT: i32 = 720;
/// The room between the Menu's edge and its content, at the sides of the grid.
const PADDING: i32 = 12;

/// The Menu's width on a monitor `monitor_width` wide: 648 px, or the monitor's width less
/// 24 px when it is not wider.
pub fn width(monitor_width: i32) -> i32 {
    WIDTH.min(monitor_width - 2 * GAP)
}

/// How far from the monitor's left edge a Menu `width` wide goes: in the middle of the monitor,
/// or, with the bar's items at the left, [`GAP`] from the edge.
pub fn left_margin(monitor_width: i32, width: i32, bar_at_left: bool) -> i32 {
    match bar_at_left {
        true => GAP,
        false => ((monitor_width - width) / 2).max(GAP),
    }
}

/// How tall the Menu may be on a monitor `monitor_height` high with a bar `bar_height` high and
/// the bars of the Ilha taking `island_height` at the top (none: 0): 720, or what is left of the
/// monitor once the bar, the [`GAP`] above it, the same at the top and the Ilha are taken.
pub fn max_height(monitor_height: i32, bar_height: i32, island_height: i32) -> i32 {
    MAX_HEIGHT.min(monitor_height - bar_height - 2 * GAP - island_height)
}

/// How wide an app of the grid is, six of them in a Menu `width` wide.
pub fn cell_width(width: i32) -> i32 {
    (width - 2 * PADDING) / COLUMNS as i32
}

/// How tall the list may be, `room` being what there is: up to the bottom of the last row that is
/// whole in it, one of `bottoms` (each row's bottom, from the top of what scrolls); `room` itself
/// when not even the first is.
pub fn snap(bottoms: &[i32], room: i32) -> i32 {
    bottoms
        .iter()
        .copied()
        .filter(|bottom| *bottom <= room)
        .max()
        .unwrap_or(room)
}

/// The place of the description among the fields a word may be found in, after the name (0), the
/// generic name (1) and the keywords (2).
const DESCRIPTION: u8 = 3;

/// The fewest letters a word needs to be looked for in the description too: a shorter one is a
/// piece of a word of nearly every description, and would find nearly every app.
const DESCRIPTION_FROM: usize = 3;

/// The apps that match `text`, in the order the Menu shows them. Case and accents do not
/// matter, and each word of `text` must be found, in any order, in the name, the generic name,
/// a keyword or, if the word has [`DESCRIPTION_FROM`] letters or more, the description. A match
/// in the description comes after every match in the others, whatever its place in the word;
/// then a match at the start of a word comes before one inside a word; of two alike, one in the
/// name before one in the generic name, before one in a keyword; an app counts as its
/// worst-matched word; then by name. With nothing typed, every app, by name.
pub fn search<'a>(apps: &'a [Entry], text: &str) -> Vec<&'a Entry> {
    let words: Vec<String> = text.split_whitespace().map(fold).collect();
    let mut found: Vec<_> = apps
        .iter()
        .filter_map(|app| {
            let fields: Vec<(String, u8)> = std::iter::once((fold(&app.name), 0))
                .chain(app.generic_name.iter().map(|name| (fold(name), 1)))
                .chain(app.keywords.iter().map(|keyword| (fold(keyword), 2)))
                .chain(app.description.iter().map(|text| (fold(text), DESCRIPTION)))
                .collect();
            let best = |word: &String| {
                let in_description = word.chars().count() >= DESCRIPTION_FROM;
                let found = fields
                    .iter()
                    .filter(|(_, rank)| *rank != DESCRIPTION || in_description)
                    .filter_map(|(field, rank)| Some((*rank == DESCRIPTION, inside(field, word)?, *rank)));
                found.min()
            };
            let quality = words.iter().map(best).collect::<Option<Vec<_>>>()?;
            Some((quality.into_iter().max(), fold(&app.name), app))
        })
        .collect();
    found.sort_by(|(q1, n1, _), (q2, n2, _)| (q1, n1).cmp(&(q2, n2)));
    found.into_iter().map(|(_, _, app)| app).collect()
}

/// Where `text` is in `field`, if it is: `false` at the start of a word, `true` only inside one.
fn inside(field: &str, text: &str) -> Option<bool> {
    let mut found = None;
    for (at, _) in field
        .char_indices()
        .filter(|(at, _)| field[*at..].starts_with(text))
    {
        let word_start = field[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        if word_start {
            return Some(false);
        }
        found = Some(true);
    }
    found
}

/// malcontent's own program, which the Painel's Usuários page replaces: not in the Menu Iniciar.
const MALCONTENT_PROGRAM: &str = "org.freedesktop.MalcontentControl.desktop";

/// The apps the Menu Iniciar lists, each with its app: those GIO finds in the app folders and
/// says a menu shows, and the Controle parental of the session's user allows.
pub fn installed() -> (Vec<Entry>, Vec<gio::AppInfo>) {
    let control = crate::accounts::parental::current();
    gio::AppInfo::all()
        .into_iter()
        .filter(|info| info.should_show() && info.id().as_deref() != Some(MALCONTENT_PROGRAM))
        .filter(|info| control.allows(info))
        .filter_map(|info| Some((entry(&info)?, info)))
        .unzip()
}

fn entry(info: &gio::AppInfo) -> Option<Entry> {
    let file = info.downcast_ref::<gio_unix::DesktopAppInfo>();
    Some(Entry {
        id: info.id()?.into(),
        name: info.display_name().into(),
        generic_name: file.and_then(|file| file.generic_name()).map(Into::into),
        keywords: file
            .map(|file| file.keywords().into_iter().map(Into::into).collect())
            .unwrap_or_default(),
        description: info.description().map(Into::into),
    })
}
