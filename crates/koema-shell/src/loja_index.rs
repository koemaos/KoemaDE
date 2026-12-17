//! The small index of the Loja's catalogue that the Menu Iniciar searches. The Loja
//! writes it (`koema-loja --escrever-indice`); the Shell only reads it, so it never reads the
//! catalogue (about 21 MB compressed) and never links the code that does.
//!
//! One file in the user's cache: a header line, then a line per app, fields apart by a tab. It is
//! data from disk: the reader caps the size and the number of records, skips what does not parse
//! and never panics.

use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use koema_config::fold;

const MAGIC: &str = "koema-loja-indice";
const VERSION: &str = "1";
/// No index is bigger than this, nor has more records: more is cut, never read whole.
pub const MAX_BYTES: u64 = 24 << 20;
pub const MAX_RECORDS: usize = 30_000;
const MAX_LINE: usize = 4096;
const MAX_WORDS: usize = 60;
const MAX_TEXT: usize = 300;
const SYSTEM_CATALOG: &str = "/usr/share/swcatalog";
const FLATHUB_CATALOG: &str = "/var/lib/flatpak/appstream/flathub";

/// One app of the catalogue, as much as the Menu needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// AppStream's id, as the catalogue writes it.
    pub id: String,
    pub package: String,
    pub name: String,
    pub summary: String,
    /// The folded words the search looks in: the name's, the keywords', the package's, the summary's.
    pub words: String,
    /// The icon file, relative to the catalogue's folder (`icons/<origin>/<size>/<file>`); empty with none.
    pub icon: String,
    /// The name of an icon of the icon theme; empty with none.
    pub icon_name: String,
    /// Every source of the app is Flatpak.
    pub flatpak: bool,
    /// OARS levels by section; `None` for an app with no rating at all.
    pub rating: Option<Vec<(String, String)>>,
    /// Its menu entry once installed, without `.desktop`: not always the id (`org.videolan.vlc` is
    /// `vlc`), and what tells an app that is already here.
    pub entry: String,
}

/// The age of an app that only Flathub's catalogue knows (or knows under its Flatpak id): the Menu
/// never offers it, it only hides the installed Flatpak by it. An app with no rating has no line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aged {
    /// The Flatpak id, without `.desktop`.
    pub id: String,
    pub levels: Vec<(String, String)>,
}

/// What the first line says of the index: for which language and which catalogue it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub languages: String,
    /// The newest modification time of the catalogue's files, in seconds.
    pub stamp: u64,
}

/// An AppStream id as the catalogue spells it: what an app's page is asked for by, so nothing else.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && !id.starts_with(['-', '.'])
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
}

/// `id` without the `.desktop` some catalogues add: what an installed app's id is compared by.
pub fn key(id: &str) -> &str {
    id.strip_suffix(".desktop").filter(|rest| !rest.is_empty()).unwrap_or(id)
}

/// A relative icon path under the catalogue's folder: plain segments, none that goes up or hides.
pub fn valid_icon(icon: &str) -> bool {
    icon.len() <= 200
        && icon.split('/').count() <= 6
        && icon.split('/').all(|part| {
            !part.is_empty() && !part.starts_with('.') && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
        })
}

fn cache_home() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"))
}

/// Where the index is: `$XDG_CACHE_HOME/koema/loja/indice.tsv` (`KOEMA_LOJA_INDICE` in a test).
pub fn path() -> PathBuf {
    if let Some(file) = std::env::var_os("KOEMA_LOJA_INDICE").map(PathBuf::from).filter(|file| file.is_absolute()) {
        return file;
    }
    cache_home().join("koema").join("loja").join("indice.tsv")
}

/// The folder of the AppStream catalogue the Loja reads (`KOEMA_LOJA_CATALOGO` in a test).
pub fn catalogue_dir() -> PathBuf {
    std::env::var_os("KOEMA_LOJA_CATALOGO").map(PathBuf::from).unwrap_or_else(|| SYSTEM_CATALOG.into())
}

/// The session's languages as the catalogue's texts are chosen by them.
pub fn languages() -> String {
    let mut seen: Vec<String> = Vec::new();
    for name in glib::language_names() {
        let name = name.split(['.', '@']).next().unwrap_or_default().to_owned();
        if name != "C" && name != "POSIX" && !name.is_empty() && !seen.contains(&name) {
            seen.push(name);
        }
    }
    seen.join(",")
}

fn seconds(time: std::io::Result<std::time::SystemTime>) -> Option<u64> {
    Some(time.ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

/// The newest modification time (seconds) of the catalogue's files in `dir`, plus Flathub's file's
/// (a sum, so that either one changing, or one appearing, changes it); 0 with no catalogue in `dir`.
/// A stat of each file, never a read.
pub fn stamp(dir: &Path) -> u64 {
    stamp_of(dir, flatpak_catalogue_dir().as_deref())
}

/// [`stamp`] for Flathub's catalogue in `flatpak` (none when it is not there).
pub fn stamp_of(dir: &Path, flatpak: Option<&Path>) -> u64 {
    let Ok(files) = std::fs::read_dir(dir.join("xml")) else { return 0 };
    let system = files
        .flatten()
        .filter(|file| file.file_name().to_string_lossy().ends_with(".xml.gz"))
        .filter_map(|file| seconds(file.metadata().ok()?.modified()))
        .max()
        .unwrap_or(0);
    let flatpak = flatpak
        .and_then(|dir| seconds(std::fs::metadata(dir.join("appstream.xml.gz")).ok()?.modified()))
        .unwrap_or(0);
    // 0 stays 0: there is nothing to index without the system's catalogue
    if system == 0 { 0 } else { system + flatpak }
}

/// What the index of this session and this catalogue says in its first line.
pub fn expected(dir: &Path) -> Header {
    Header { languages: languages(), stamp: stamp(dir) }
}

fn clean(text: &str, max: usize) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// The folder of Flathub's AppStream catalogue as flatpak keeps it for the system installation
/// (`KOEMA_LOJA_CATALOGO_FLATPAK` in a test; empty says there is none). With `KOEMA_LOJA_CATALOGO`
/// set and this not, a test never reads this machine's own.
pub fn flatpak_catalogue_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("KOEMA_LOJA_CATALOGO_FLATPAK") {
        return Some(PathBuf::from(dir)).filter(|dir| dir.is_absolute());
    }
    if std::env::var_os("KOEMA_LOJA_CATALOGO").is_some() {
        return None;
    }
    Some(PathBuf::from(FLATHUB_CATALOG).join(std::env::consts::ARCH).join("active"))
}

/// The folded words of the texts: each once, the first `MAX_WORDS`.
pub fn words_of<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut words: Vec<String> = Vec::new();
    for text in texts {
        for word in fold(text).split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
            if words.len() < MAX_WORDS && !words.iter().any(|seen| seen == word) {
                words.push(word.to_owned());
            }
        }
    }
    words.join(" ")
}

fn rating_text(rating: &Option<Vec<(String, String)>>) -> String {
    match rating {
        None => "-".to_owned(),
        Some(levels) => {
            let pairs: Vec<String> = levels.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("+{}", pairs.join(","))
        }
    }
}

fn parse_rating(rating: &str) -> Option<Vec<(String, String)>> {
    rating.strip_prefix('+').map(|pairs| {
        pairs
            .split(',')
            .filter_map(|pair| pair.split_once('='))
            .map(|(k, v)| (clean(k, 60), clean(v, 20)))
            .take(40)
            .collect()
    })
}

impl Aged {
    fn line(&self) -> String {
        format!("{}\t{}", clean(&self.id, 200), clean(&rating_text(&Some(self.levels.clone())), MAX_LINE / 4))
    }

    /// Two fields, where a record has ten: a reader that knows no ages skips the line.
    fn parse(line: &str) -> Option<Self> {
        let (id, rating) = line.split_once('\t')?;
        (line.len() <= MAX_LINE && valid_id(id) && !rating.contains('\t')).then_some(())?;
        Some(Self { id: id.to_owned(), levels: parse_rating(rating)? })
    }
}

impl Record {
    fn line(&self) -> String {
        let rating = rating_text(&self.rating);
        let flatpak = if self.flatpak { "1" } else { "0" };
        let fields = [&self.id, &self.package, &self.name, &self.summary, &self.words, &self.icon, &self.icon_name, flatpak, &rating, &self.entry];
        fields.iter().map(|f| clean(f, MAX_LINE / 4).replace('\t', " ")).collect::<Vec<_>>().join("\t")
    }

    fn parse(line: &str) -> Option<Self> {
        if line.len() > MAX_LINE {
            return None;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let [id, package, name, summary, words, icon, icon_name, flatpak, rating, entry] = f[..] else { return None };
        if !valid_id(id) || name.is_empty() || (!icon.is_empty() && !valid_icon(icon)) {
            return None;
        }
        let rating = parse_rating(rating);
        Some(Self {
            id: id.to_owned(),
            package: clean(package, 100),
            name: clean(name, 120),
            summary: clean(summary, MAX_TEXT),
            words: clean(words, MAX_LINE / 2),
            icon: icon.to_owned(),
            icon_name: clean(icon_name, 100),
            flatpak: flatpak == "1",
            rating,
            entry: clean(entry, 200),
        })
    }

    /// The ratings as the parental control reads them; `None` for an app with none.
    pub fn levels(&self) -> Option<HashMap<String, String>> {
        self.rating.as_ref().map(|levels| levels.iter().cloned().collect())
    }
}

/// Writes the index whole, through a file of its own renamed into place: a reader never sees half.
pub fn write(file: &Path, header: &Header, records: &[Record]) -> std::io::Result<()> {
    write_with_ages(file, header, records, &[])
}

/// [`write`], and after the records the ages of what only Flathub's catalogue knows.
pub fn write_with_ages(file: &Path, header: &Header, records: &[Record], ages: &[Aged]) -> std::io::Result<()> {
    let folder = file.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(folder)?;
    let new = file.with_extension(format!("tsv.{}.new", std::process::id()));
    let mut out = std::io::BufWriter::new(std::fs::File::create(&new)?);
    let mut total = 0u64;
    writeln!(out, "{MAGIC}\t{VERSION}\t{}\t{}", clean(&header.languages, 200), header.stamp)?;
    for record in records.iter().take(MAX_RECORDS) {
        let line = record.line();
        total += line.len() as u64 + 1;
        if total > MAX_BYTES {
            break;
        }
        writeln!(out, "{line}")?;
    }
    for age in ages.iter().take(MAX_RECORDS) {
        let line = age.line();
        total += line.len() as u64 + 1;
        if total > MAX_BYTES {
            break;
        }
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    drop(out);
    std::fs::rename(&new, file).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

fn parse_header(line: &str) -> Option<Header> {
    let f: Vec<&str> = line.trim_end_matches(['\n', '\r']).split('\t').collect();
    let [MAGIC, VERSION, languages, stamp] = f[..] else { return None };
    Some(Header { languages: languages.to_owned(), stamp: stamp.parse().ok()? })
}

/// The first line of the index in `file`, if it has a good one.
pub fn read_header(file: &Path) -> Option<Header> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(file).ok()?.take(MAX_LINE as u64)).read_line(&mut line).ok()?;
    parse_header(&line)
}

/// Whether the Loja has to write the index again: there is none, or it is of another language or
/// of another catalogue than the one there is now. A stat of the catalogue's files and a line read.
pub fn is_stale(file: &Path, dir: &Path) -> bool {
    read_header(file) != Some(expected(dir))
}

/// What the writers of this process are doing: one at a time, and not again for a catalogue it
/// could not make an index of.
static WRITING: std::sync::Mutex<(bool, Option<Header>)> = std::sync::Mutex::new((false, None));

/// Makes the index again when `file` is stale for the catalogue `dir`: runs `program` with
/// `--escrever-indice` at the lowest priority and waits for it, so it belongs on a thread of its
/// own. `false` when there was nothing to do (current, or a writer of ours is at work, or it failed
/// already for this catalogue), or it did not work.
pub fn write_again(file: &Path, dir: &Path, program: &str) -> bool {
    let wanted = expected(dir);
    // no catalogue, nothing to index; an index that is current is left alone
    if wanted.stamp == 0 || read_header(file).as_ref() == Some(&wanted) {
        return false;
    }
    {
        let mut state = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if state.0 || state.1.as_ref() == Some(&wanted) {
            return false;
        }
        state.0 = true;
    }
    let ended = std::process::Command::new("nice")
        .args(["-n", "19", program, "--escrever-indice"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let worked = ended.is_ok_and(|status| status.success()) && read_header(file).is_some();
    let mut state = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    state.0 = false;
    state.1 = (!worked).then_some(wanted);
    worked
}

/// Reads the index: at most [`MAX_BYTES`] and [`MAX_RECORDS`], each line that does not parse left
/// out. `None` when the file is not there or its first line is not an index's.
pub fn read(file: &Path) -> Option<(Header, Vec<Record>)> {
    let (header, records, _) = read_with_ages(file)?;
    Some((header, records))
}

/// [`read`], and the ages of Flathub's apps (at most [`MAX_RECORDS`] too).
pub fn read_with_ages(file: &Path) -> Option<(Header, Vec<Record>, Vec<Aged>)> {
    let mut input = BufReader::new(std::fs::File::open(file).ok()?.take(MAX_BYTES));
    let mut line = String::new();
    input.read_line(&mut line).ok()?;
    let header = parse_header(&line)?;
    let mut records = Vec::new();
    let mut ages: Vec<Aged> = Vec::new();
    let mut seen = HashSet::new();
    let mut seen_ages = HashSet::new();
    let mut bytes = Vec::new();
    while records.len() < MAX_RECORDS && ages.len() < MAX_RECORDS {
        bytes.clear();
        // a line of any length is read up to its end, and dropped when it is too long
        match input.by_ref().take(MAX_LINE as u64 * 4).read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if bytes.last() != Some(&b'\n') {
            // too long, or cut by the cap: what is left of it is not a line
            let mut rest = Vec::new();
            if input.read_until(b'\n', &mut rest).unwrap_or(0) == 0 {
                break;
            }
            continue;
        }
        let Ok(text) = std::str::from_utf8(&bytes) else { continue };
        let text = text.trim_end_matches(['\n', '\r']);
        if let Some(record) = Record::parse(text) {
            if seen.insert(record.id.clone()) {
                records.push(record);
            }
        } else if let Some(age) = Aged::parse(text)
            && seen_ages.insert(age.id.clone())
        {
            ages.push(age);
        }
    }
    Some((header, records, ages))
}

/// The records and, for each, its folded name: made once when the index is read (off the main
/// loop), so that a search only compares.
pub struct Index {
    pub records: Vec<Record>,
    folded: Vec<String>,
}

impl Index {
    pub fn new(records: Vec<Record>) -> Self {
        let folded = records.iter().map(|record| fold(&record.name)).collect();
        Self { records, folded }
    }
}

/// How an app of the index ranks for what is typed: 0 when every word is the start of one of the
/// name's words, 1 when the other words say it.
fn rank(record: &Record, folded_name: &str, typed: &[String]) -> Option<u8> {
    let starts = |haystack: &str, word: &String| haystack.split(' ').any(|have| have.starts_with(word.as_str()));
    let mut best = 0;
    for word in typed {
        if starts(folded_name, word) {
            continue;
        }
        if !starts(&record.words, word) {
            return None;
        }
        best = 1;
    }
    Some(best)
}

/// What the Menu offers for `text` (two letters at least): the apps of the index that are not
/// installed (`installed`, their menu entries as [`key`] gives them), that Flatpak's switch (`flatpak_on`) and
/// the parental control (`rating_ok`) allow, the best first, at most `limit`.
pub fn search<'a>(
    index: &'a Index,
    text: &str,
    installed: &HashSet<String>,
    flatpak_on: bool,
    rating_ok: &dyn Fn(Option<&HashMap<String, String>>) -> bool,
    limit: usize,
) -> Vec<&'a Record> {
    let typed: Vec<String> = text.split_whitespace().map(fold).collect();
    if typed.iter().map(|word| word.chars().count()).sum::<usize>() < 2 {
        return Vec::new();
    }
    let mut found: Vec<(u8, &str, &Record)> = index
        .records
        .iter()
        .zip(&index.folded)
        .filter(|(record, _)| (flatpak_on || !record.flatpak) && !installed.contains(&record.entry))
        .filter_map(|(record, name)| Some((rank(record, name, &typed)?, name.as_str(), record)))
        .filter(|(_, _, record)| rating_ok(record.levels().as_ref()))
        .collect();
    found.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    found.into_iter().map(|(_, _, record)| record).take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, name: &str, summary: &str) -> Record {
        Record {
            id: id.into(),
            package: id.to_lowercase(),
            name: name.into(),
            summary: summary.into(),
            words: words_of([name, summary, id]),
            icon: String::new(),
            icon_name: String::new(),
            flatpak: false,
            rating: None,
            entry: key(id).into(),
        }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("koema-loja-indice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// By hand, on indexes written from the real catalogues (read only): `KOEMA_LOJA_MEDIDA` names
    /// the file. Says the time of the Menu's reading, and the memory the reading leaves.
    #[test]
    #[ignore = "a measurement by hand"]
    fn measure_the_reading_of_a_real_index() {
        let Some(file) = std::env::var_os("KOEMA_LOJA_MEDIDA").map(PathBuf::from) else { return };
        let rss = || std::fs::read_to_string("/proc/self/statm").unwrap().split(' ').nth(1).unwrap().parse::<u64>().unwrap() * 4;
        let before = rss();
        let started = std::time::Instant::now();
        let (_, records, ages) = read_with_ages(&file).unwrap();
        let took = started.elapsed();
        let index = Index::new(records);
        eprintln!("MEASURE read {took:?}, {} records, {} ages, +{} KB with ages kept", index.records.len(), ages.len(), rss() - before);
        let kept: HashMap<String, HashMap<String, String>> = ages.iter().map(|a| (a.id.clone(), a.levels.iter().cloned().collect())).collect();
        eprintln!("MEASURE parental map: {} entries, +{} KB", kept.len(), rss() - before);
    }

    #[test]
    fn the_ages_of_flathub_come_back_and_a_reader_with_no_ages_skips_them() {
        let dir = folder("ages");
        let file = dir.join("i.tsv");
        let header = Header { languages: "pt".into(), stamp: 7 };
        let ages = [
            Aged { id: "com.play0ad.zeroad".into(), levels: vec![("violence-realistic".into(), "moderate".into())] },
            Aged { id: "org.example.Livre".into(), levels: vec![] },
            Aged { id: "../ruim".into(), levels: vec![] },
        ];
        write_with_ages(&file, &header, &[record("org.example.Um", "Um", "x")], &ages).unwrap();
        let (_, records, read_ages) = read_with_ages(&file).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(read_ages, ages[..2]);
        assert_eq!(read(&file).unwrap().1, records);
        // two fields where a record has ten: no record is made of it
        assert!(Record::parse("com.play0ad.zeroad\t+a=b").is_none());
    }

    #[test]
    fn what_is_written_is_read_and_a_bad_line_or_a_bad_file_is_not() {
        let dir = folder("roundtrip");
        let file = dir.join("i.tsv");
        let mut a = record("org.example.Um", "Um Editor", "Edita textos");
        a.rating = Some(vec![("violence-cartoon".into(), "mild".into())]);
        a.icon = "icons/archlinux-arch-extra/64x64/um.png".into();
        let header = Header { languages: "pt_BR,pt".into(), stamp: 7 };
        write(&file, &header, &[a.clone(), record("org.example.Dois", "Dois", "x")]).unwrap();
        let (read_header, records) = read(&file).unwrap();
        assert_eq!((read_header, records.len(), &records[0]), (header, 2, &a));
        // lines that are not records, or have a bad id or icon, are skipped; the rest is read
        let mut text = std::fs::read_to_string(&file).unwrap();
        text.push_str("lixo\n../x\ta\tb\tc\td\te\tf\t0\t-\tx\n");
        text.push_str("org.ok.Tres\tp\tTres\ts\ttres\t../../etc/passwd\t\t0\t-\tx\n");
        text.push_str("org.ok.Quatro\tp\tQuatro\ts\tquatro\t\t\t0\t-\torg.ok.Quatro\n");
        std::fs::write(&file, text).unwrap();
        let ids: Vec<_> = read(&file).unwrap().1.into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["org.example.Um", "org.example.Dois", "org.ok.Quatro"]);
        // a file that is not an index, or binary, is none
        std::fs::write(&file, b"\xff\xfe\x00 nada").unwrap();
        assert!(read(&file).is_none() && read(&dir.join("missing")).is_none());
        // a line of a megabyte is dropped, the next one read
        let long = "x".repeat(1 << 20);
        std::fs::write(&file, format!("{MAGIC}\t{VERSION}\tpt\t1\n{long}\torg.ok.Cinco\tp\tCinco\ts\tcinco\t\t\t0\t-\tx\n")).unwrap();
        assert!(read(&file).unwrap().1.is_empty());
        std::fs::write(&file, format!("{MAGIC}\t{VERSION}\tpt\t1\n{long}\norg.ok.Cinco\tp\tCinco\ts\tcinco\t\t\t0\t-\tx\n")).unwrap();
        assert_eq!(read(&file).unwrap().1.len(), 1);
    }

    #[test]
    fn the_number_of_records_and_the_size_are_capped() {
        let dir = folder("caps");
        let file = dir.join("i.tsv");
        let many: Vec<Record> = (0..MAX_RECORDS + 50).map(|n| record(&format!("org.example.A{n}"), "A", "b")).collect();
        write(&file, &Header { languages: String::new(), stamp: 1 }, &many).unwrap();
        assert_eq!(read(&file).unwrap().1.len(), MAX_RECORDS);
    }

    #[test]
    fn stale_means_missing_other_language_or_another_catalogue() {
        let dir = folder("stale");
        let catalogue = dir.join("cat");
        std::fs::create_dir_all(catalogue.join("xml")).unwrap();
        std::fs::write(catalogue.join("xml").join("a.xml.gz"), b"x").unwrap();
        let file = dir.join("i.tsv");
        assert!(is_stale(&file, &catalogue));
        write(&file, &expected(&catalogue), &[]).unwrap();
        assert!(!is_stale(&file, &catalogue));
        write(&file, &Header { languages: "xx".into(), ..expected(&catalogue) }, &[]).unwrap();
        assert!(is_stale(&file, &catalogue));
        write(&file, &Header { stamp: stamp(&catalogue) + 1, ..expected(&catalogue) }, &[]).unwrap();
        assert!(is_stale(&file, &catalogue));
    }

    #[test]
    fn the_search_wants_two_letters_skips_what_is_installed_and_asks_the_switch_and_the_control() {
        let mut flat = record("org.example.Flat", "Editor Plano", "Edita textos");
        flat.flatpak = true;
        let mut rated = record("org.example.Jogo", "Editor de Jogos", "Edita jogos");
        rated.rating = Some(vec![]);
        // installed under a name that is not its id
        let mut other = record("org.example.Outro", "Editor Outro", "Edita");
        other.entry = "outro".into();
        let records = vec![
            record("org.example.Instalado.desktop", "Editor Instalado", "Edita"),
            other,
            flat,
            rated,
            record("org.example.Resumo", "Zeta", "um editor de imagens"),
            record("org.example.Editor", "Editor", "Edita"),
        ];
        let records = Index::new(records);
        let installed: HashSet<String> = ["org.example.Instalado".to_owned(), "outro".to_owned()].into();
        let all = |_: Option<&HashMap<String, String>>| true;
        let names = |found: Vec<&Record>| found.into_iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert!(search(&records, "e", &installed, true, &all, 3).is_empty());
        // the name before the summary; ties by name; at most `limit`
        assert_eq!(names(search(&records, "EDITÓR", &installed, true, &all, 3)), ["Editor", "Editor de Jogos", "Editor Plano"]);
        assert_eq!(names(search(&records, "editor", &installed, true, &all, 4))[3], "Zeta");
        // Flatpak's switch off hides the Flatpak apps
        assert!(!names(search(&records, "editor", &installed, false, &all, 9)).contains(&"Editor Plano".to_owned()));
        // an app the control does not allow is not offered, an unrated one is asked as `None`
        let only_unrated = |rating: Option<&HashMap<String, String>>| rating.is_none();
        assert!(!names(search(&records, "editor", &installed, true, &only_unrated, 9)).contains(&"Editor de Jogos".to_owned()));
        assert!(search(&records, "inexistente", &installed, true, &all, 3).is_empty());
    }
}
