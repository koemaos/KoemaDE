//! The Menu Iniciar's search over the installed apps. Its source, [`installed`], is the
//! system's app files, those GIO says a menu shows (not hidden, and for this desktop); tests pass
//! a plain list.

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
}

/// The apps that match `text`, in the order the Menu shows them. Case and accents do not
/// matter, and each word of `text` must be found, in any order, in the name, the generic name
/// or a keyword. A match at the start of a word comes before one inside a word; of two alike,
/// one in the name before one in the generic name, before one in a keyword; an app counts as
/// its worst-matched word; then by name. With nothing typed, every app, by name.
pub fn search<'a>(apps: &'a [Entry], text: &str) -> Vec<&'a Entry> {
    let words: Vec<String> = text.split_whitespace().map(fold).collect();
    let mut found: Vec<_> = apps
        .iter()
        .filter_map(|app| {
            let fields: Vec<(String, u8)> = std::iter::once((fold(&app.name), 0))
                .chain(app.generic_name.iter().map(|name| (fold(name), 1)))
                .chain(app.keywords.iter().map(|keyword| (fold(keyword), 2)))
                .collect();
            let best = |word: &String| {
                let found = fields
                    .iter()
                    .filter_map(|(field, rank)| Some((inside(field, word)?, *rank)));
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

/// The apps the Menu Iniciar lists, each with its app: those GIO finds in the app folders and
/// says a menu shows.
pub fn installed() -> (Vec<Entry>, Vec<gio::AppInfo>) {
    gio::AppInfo::all()
        .into_iter()
        .filter(|info| info.should_show())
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
    })
}
