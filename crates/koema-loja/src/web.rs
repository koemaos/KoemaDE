//! What the services of the Loja (ODRS, Flathub's statistics) share: the error, the cache file a
//! daily download is kept in, and the cleaning of what a stranger's server says.

use std::{
    fmt,
    io::Write,
    path::Path,
    time::{Duration, SystemTime},
};

use gettextrs::gettext;

/// How old a cached answer may be before it is asked again.
pub const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug)]
pub enum Error {
    /// The client's: offline, cancelled, an address refused, too big, too slow.
    Net(koema_appimage::Error),
    /// The answer is not what the service gives.
    BadAnswer,
    /// The service said no, in these words (cleaned).
    Refused(String),
    /// The request was not sent: what the person wrote cannot be accepted.
    BadId,
    BadRating,
    BadSummary,
    BadDescription,
    /// The state or cache folder could not be written.
    Disk(String),
}

impl From<koema_appimage::Error> for Error {
    fn from(error: koema_appimage::Error) -> Self {
        Self::Net(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Net(error) => write!(f, "{error}"),
            Self::BadAnswer => f.write_str(&gettext("A resposta do serviço não é a esperada.")),
            Self::Refused(why) => write!(f, "{} {why}", gettext("O serviço recusou:")),
            Self::BadId => f.write_str(&gettext("Este aplicativo não tem um identificador que o serviço aceite.")),
            Self::BadRating => f.write_str(&gettext("A nota vai de 1 a 5 estrelas.")),
            Self::BadSummary => f.write_str(&gettext("O título da opinião precisa ter de 2 a 70 letras.")),
            Self::BadDescription => f.write_str(&gettext("A opinião precisa ter de 2 a 3000 letras.")),
            Self::Disk(why) => write!(f, "{} {why}", gettext("Não consegui guardar o arquivo:")),
        }
    }
}

/// An AppStream id as it may go into an address or a request: letters, digits and `._-`, not
/// starting with a dot, at most 128 bytes.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && !id.starts_with('.') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Whether `file` exists and is younger than `MAX_AGE` (a clock set back counts as old).
pub fn is_fresh(file: &Path) -> bool {
    file.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|when| SystemTime::now().duration_since(when).ok())
        .is_some_and(|age| age < MAX_AGE)
}

/// `bytes` into `file` by a temporary file and a rename, so that a reader never sees half of it.
pub fn write(file: &Path, bytes: &[u8], private: bool) -> Result<(), Error> {
    let disk = |e: std::io::Error| Error::Disk(e.to_string());
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(disk)?;
    }
    let temporary = file.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut out = options.open(&temporary).map_err(disk)?;
    out.write_all(bytes).and_then(|()| out.sync_all()).map_err(disk)?;
    std::fs::rename(&temporary, file).map_err(disk)
}

/// `text` without its tags. A `<` that opens none (`I <3 it`, `a < b`) is the writer's and stays: what
/// the services give is shown as plain words, never interpreted.
pub fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        let (before, tag) = rest.split_at(at);
        out.push_str(before);
        let opens = tag[1..].starts_with(|c: char| c.is_ascii_alphabetic() || "/!>".contains(c));
        rest = match tag.find('>').filter(|_| opens) {
            Some(end) => &tag[end + 1..],
            None => {
                out.push('<');
                &tag[1..]
            }
        };
    }
    out + rest
}

/// One line of plain words, cut at `max` characters: no tags, no controls, no direction or invisible
/// characters.
pub fn line(text: &str, max: usize) -> String {
    // what draws nothing goes first: it could split a tag; and a tag can be made by cutting another
    // (`<<b>b>`), so what is still a tag after one cut loses every `<` (once, not until it is clean:
    // a text of nested ones would take as many rounds as it has levels)
    let text = crate::catalog::plain(bounded(text), usize::MAX);
    let once = strip_tags(&text);
    let text = if strip_tags(&once) == once { once } else { once.replace('<', "") };
    crate::catalog::plain(&text, max).trim().to_owned()
}

/// Lines of plain words (a line break is kept, empty lines are not), cut at `max` characters.
pub fn lines(text: &str, max: usize) -> String {
    let mut out = String::new();
    for one in bounded(text).lines() {
        let one = line(one, max);
        if one.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&one);
        if out.chars().count() >= max {
            break;
        }
    }
    if out.chars().count() > max {
        out = out.chars().take(max.saturating_sub(1)).collect::<String>().trim_end().to_owned() + "…";
    }
    out
}

/// At most the first 100 000 bytes of a text a stranger wrote, cut at a character.
fn bounded(text: &str) -> &str {
    let mut end = text.len().min(100_000);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    #[test]
    fn tags_go_and_what_only_looks_like_one_stays() {
        for (said, shown) in [
            ("<b>Bom</b> e <a href=\"x\">leve</a>", "Bom e leve"),
            ("I <3 this app, it is great", "I <3 this app, it is great"),
            ("a < b e c > d", "a < b e c > d"),
            ("abre <b e não fecha", "abre <b e não fecha"),
            ("<<b>", "<"),
        ] {
            assert_eq!(super::strip_tags(said), shown);
        }
        // many openings and no end: still one pass over each
        assert_eq!(super::strip_tags(&"<".repeat(100_000)).len(), 100_000);
    }
}
