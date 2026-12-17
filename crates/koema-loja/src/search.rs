//! The search over the catalogue: blind to case and accents, name before keywords before summary
//! before description, forgiving one wrong letter in words of 4 to 7 letters and two in longer ones.
//! Every word the person types has to be found (in a prefix too, as it is typed), and what is
//! found ranks by where and how well. The index is made once; a search is a pass over it.

use crate::catalog::App;

/// Where a word was found, best first; the weights of [`Index::search`] follow it.
#[derive(Clone, Copy)]
enum Field {
    Name = 0,
    Keyword = 1,
    Summary = 2,
    Description = 3,
}

const WEIGHT: [u32; 4] = [1000, 300, 100, 20];
/// How many words of a description are looked in: the first ones say what an app is.
const DESCRIPTION_WORDS: usize = 60;

/// `text` without case, accents or marks: what is compared.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'ß' => out.push_str("ss"),
            'æ' | 'Æ' => out.push_str("ae"),
            'œ' | 'Œ' => out.push_str("oe"),
            _ => out.push(base(c)),
        }
    }
    out
}

/// The unaccented lower-case letter of `c`; any other character is itself, lower-cased.
fn base(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ĩ' | 'į' | 'ı' => 'i',
        'ł' | 'ĺ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ŕ' | 'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ũ' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ž' | 'ż' => 'z',
        _ => c,
    }
}

/// The words of a folded text: runs of letters and digits.
fn words(folded: &str) -> impl Iterator<Item = &str> {
    folded.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty())
}

/// How many letters a word of `len` letters may have wrong.
fn forgiven(len: usize) -> usize {
    match len {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// Whether `a` and `b` are at most `max` edits apart (a letter put, left out or changed, or two
/// next to each other swapped).
fn near(a: &[char], b: &[char], max: usize) -> bool {
    if a.len().abs_diff(b.len()) > max {
        return false;
    }
    // Damerau-Levenshtein by rows, only as wide as the edits allowed; words are short
    let mut before: Vec<usize> = Vec::new();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut next = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            next[j] = (row[j] + 1).min(next[j - 1] + 1).min(row[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                next[j] = next[j].min(before[j - 2] + 1);
            }
        }
        if next.iter().all(|&distance| distance > max) {
            return false;
        }
        before = row;
        row = next;
    }
    row[b.len()] <= max
}

/// How well the typed `word` matches `found`: 3 the same, 2 it starts it, 1 a few letters off
/// (in the whole word or in its beginning, as far as the typing has got), 0 no.
fn matches(word: &[char], chars: &[char]) -> u8 {
    if word == chars {
        return 3;
    }
    if chars.starts_with(word) {
        return 2;
    }
    let max = forgiven(word.len());
    if max == 0 {
        return 0;
    }
    if near(word, chars, max) {
        return 1;
    }
    // typed so far, with a wrong letter: compared with the same length of the word
    if chars.len() > word.len() && near(word, &chars[..word.len().min(chars.len())], max) {
        return 1;
    }
    0
}

/// One app's words: each folded, with where it was.
struct Entry {
    words: Vec<(Field, Vec<char>)>,
    /// The folded name, whole.
    name: String,
}

/// The index of a list of apps: [`Index::search`] answers with positions in that list.
pub struct Index {
    entries: Vec<Entry>,
}

/// One answer: the app's position in the list the index was made from, and its score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub app: usize,
    pub score: u32,
}

impl Index {
    pub fn new(apps: &[App]) -> Self {
        let entries = apps
            .iter()
            .map(|app| {
                let mut found: Vec<(Field, Vec<char>)> = Vec::new();
                let mut add = |field: Field, text: &str, limit: usize| {
                    for word in words(&fold(text)).take(limit) {
                        let chars: Vec<char> = word.chars().collect();
                        if !found.iter().any(|(f, c)| (*f as u8) <= (field as u8) && *c == chars) {
                            found.push((field, chars));
                        }
                    }
                };
                add(Field::Name, &app.name, 12);
                for keyword in &app.keywords {
                    add(Field::Keyword, keyword, 4);
                }
                add(Field::Summary, &app.summary, 20);
                for block in &app.description {
                    add(Field::Description, block.text(), DESCRIPTION_WORDS);
                }
                // the package's name finds the app by what the person may know it as
                add(Field::Keyword, &app.package, 3);
                for source in app.sources.iter().filter(|s| s.package != app.package) {
                    add(Field::Keyword, &source.package, 3);
                }
                Entry {
                    words: found,
                    name: fold(&app.name),
                }
            })
            .collect();
        Self { entries }
    }

    /// The apps that have every word of `query`, best first (ties by name).
    pub fn search(&self, query: &str) -> Vec<Hit> {
        let typed: Vec<Vec<char>> = words(&fold(query)).map(|w| w.chars().collect()).collect();
        if typed.is_empty() {
            return Vec::new();
        }
        let whole: String = typed.iter().map(|w| w.iter().collect::<String>()).collect::<Vec<_>>().join(" ");
        let mut hits: Vec<Hit> = Vec::new();
        'apps: for (app, entry) in self.entries.iter().enumerate() {
            let mut score = 0u32;
            for word in &typed {
                // the best the word did in this app
                let mut best = 0u32;
                for (field, chars) in &entry.words {
                    let quality = matches(word, chars);
                    if quality > 0 {
                        // an exact word is worth all of the field's weight, a prefix less, a
                        // wrong letter least
                        let worth = WEIGHT[*field as usize] * u32::from(quality) / 3;
                        best = best.max(worth);
                    }
                }
                if best == 0 {
                    continue 'apps;
                }
                score += best;
            }
            if entry.name == whole {
                score += 2000;
            } else if entry.name.starts_with(&whole) {
                score += 500;
            }
            hits.push(Hit { app, score });
        }
        hits.sort_by(|a, b| b.score.cmp(&a.score).then(a.app.cmp(&b.app)));
        hits
    }
}

/// The fewest letters the AUR is asked about: shorter words would bring the AUR's thousands of
/// near-empty matches and cost a request for every key.
pub const AUR_MIN_CHARS: usize = 3;
/// How long the typing has to stop before the AUR is asked.
pub const AUR_IDLE: std::time::Duration = std::time::Duration::from_millis(600);
/// The most AUR packages shown.
pub const AUR_MOST: usize = 20;

/// What to ask the AUR for the `typed` text, or `None`: the AUR is off, or the text has fewer than
/// three letters (the whole text trimmed counts), or it is absurdly long.
pub fn aur_query(typed: &str, aur_on: bool) -> Option<String> {
    let text = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    (aur_on && (AUR_MIN_CHARS..=100).contains(&text.chars().count())).then_some(text)
}

/// A package the AUR answered with: what the window takes from `koema_aur::Package`.
#[derive(Debug, Clone, PartialEq)]
pub struct AurHit {
    pub name: String,
    pub version: String,
    pub description: String,
    pub votes: u32,
    pub popularity: f64,
}

/// The AUR's group of results: those that are already an app in another source are left out (the
/// package is a source's package, or the name is the app's id, the id's last word or the
/// app's name, folded), the rest by popularity then votes then name, at most `AUR_MOST`.
pub fn aur_group(hits: Vec<AurHit>, apps: &[App]) -> Vec<AurHit> {
    let mut known = std::collections::HashSet::new();
    for app in apps {
        let mut own = vec![fold(&app.name), fold(crate::catalog::key(&app.id))];
        own.extend(app.sources.iter().flat_map(|s| [fold(&s.package), fold(crate::catalog::key(&s.id))]));
        own.extend(app.sources.iter().filter(|s| s.is_flatpak()).filter_map(|s| s.id.rsplit('.').next().map(fold)));
        own.push(fold(&app.package));
        known.extend(own.into_iter().filter(|n| !n.is_empty()));
    }
    let mut seen = std::collections::HashSet::new();
    let mut group: Vec<AurHit> = hits
        .into_iter()
        .filter(|hit| !known.contains(&fold(&hit.name)) && seen.insert(hit.name.clone()))
        .collect();
    group.sort_by(|a, b| {
        b.popularity
            .total_cmp(&a.popularity)
            .then(b.votes.cmp(&a.votes))
            .then(a.name.cmp(&b.name))
    });
    group.truncate(AUR_MOST);
    group
}

/// Numbers each typing, so that an answer that comes late (for a text the person has since
/// changed) is known and thrown away.
#[derive(Debug, Default)]
pub struct Latest(std::sync::atomic::AtomicU64);

impl Latest {
    /// A new number: every earlier one is stale.
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
    }

    pub fn is_current(&self, number: u64) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst) == number
    }
}
