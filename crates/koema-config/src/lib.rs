//! The Koema configuration files, in `~/.config/koema/`: their model, reading, defaults and
//! writing, the same for Koema Comp, the Koema Shell and the Painel de Configurações, so that the
//! three agree on what a file means. No GTK and no Smithay.
//!
//! A settings file is a [`Model`]: a plain struct whose `Default` is every key's default, and the
//! list of its [`Key`]s, each with its place in the file, a one-line description and how it is
//! read and written. [`load`] reads it key by key, [`example`] writes the commented example file
//! and [`set`] changes one key on disk as the Painel de Configurações does. `pinned.toml` is
//! still read whole, with [`read`].

pub mod appearance;
pub mod island;
pub mod koema_comp;
pub mod language;
pub mod media;
pub mod layout_shapes;
pub mod movement;
pub mod shell;
pub mod shortcuts;
pub mod store;
pub mod timer;
pub mod weather;

use std::{
    fmt,
    io::Read as _,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use gettextrs::gettext;
use serde::de::DeserializeOwned;
pub use toml_edit;
use toml_edit::{DocumentMut, Item, TableLike};

/// Marks a text for translation without translating it where it stands: the one that shows it
/// calls `gettext` on it (the string extractor reads `noop("...")`, see `scripts/po.sh`).
pub const fn noop(text: &'static str) -> &'static str {
    text
}

/// No configuration file or Tema is bigger: a bigger one is an error, never read whole.
const MAX_SIZE: usize = 1 << 20;

/// `$XDG_CONFIG_HOME/koema`, `~/.config/koema` when unset.
pub fn dir() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    config.join("koema")
}

/// What is wrong with a configuration or Tema file, for its author.
#[derive(Debug, Clone, PartialEq)]
pub struct FileError {
    pub file: PathBuf,
    /// 1-based; `None` when the problem is the file as a whole.
    pub line: Option<usize>,
    pub reason: String,
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.file.display(), self.reason),
            None => write!(f, "{}: {}", self.file.display(), self.reason),
        }
    }
}

impl FileError {
    /// The error at byte `at` of `text`, the content of `file`.
    fn at(file: &Path, text: &str, at: Option<usize>, reason: String) -> Self {
        Self {
            file: file.to_owned(),
            line: at.map(|at| text[..at].matches('\n').count() + 1),
            reason,
        }
    }
}

/// Reads `file`; `None` when there is no such file. A file that is not text, or bigger than any
/// configuration needs, is an error.
pub fn read_text(file: &Path) -> Result<Option<String>, FileError> {
    let error = |reason: String| FileError {
        file: file.to_owned(),
        line: None,
        reason,
    };
    let mut bytes = Vec::new();
    match std::fs::File::open(file).and_then(|f| f.take(MAX_SIZE as u64 + 1).read_to_end(&mut bytes)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(error(format!(
            "{} {e}",
            gettext("não foi possível ler o arquivo:")
        ))),
        Ok(size) if size > MAX_SIZE => Err(error(gettext("o arquivo é grande demais (mais de 1 MiB)"))),
        Ok(_) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| error(gettext("o arquivo não é texto em UTF-8"))),
    }
}

/// Reads the TOML file `file` whole; `None` when there is no such file.
pub fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, FileError> {
    let Some(text) = read_text(file)? else {
        return Ok(None);
    };
    // the syntax first, in the words of [`load`]: serde's are English only
    toml_edit::Document::parse(text.as_str()).map_err(|error| syntax_error(file, &text, &error))?;
    toml::from_str(&text).map(Some).map_err(|error| {
        FileError::at(
            file,
            &text,
            error.span().map(|span| span.start),
            gettext("um valor não é do tipo esperado"),
        )
    })
}

/// One key of a [`Model`].
pub struct Key<C> {
    /// The tables it is in, then its name: `&["keyboard", "repeat_delay"]` is `repeat_delay`
    /// under `[keyboard]`.
    pub path: &'static [&'static str],
    /// One line in pt-BR, untranslated: the example file's comment, and what the Painel de
    /// Configurações shows through `gettext`.
    pub description: &'static str,
    /// The key's value in `config`, as the file writes it.
    pub get: fn(&C) -> Item,
    /// Puts the file's `item` in `config`; otherwise the reason, in pt-BR, why it is not a valid
    /// value of the key, leaving `config` as it was.
    pub set: fn(&mut C, &Item) -> Result<(), String>,
}

/// A settings file: its `Default` is every key's default.
pub trait Model: Default + Clone + PartialEq + 'static {
    /// The file's name in the configuration directory.
    const FILE: &'static str;
    const KEYS: &'static [Key<Self>];
    /// Keys of older versions that a file may still have: read without a word, with any value,
    /// and deciding nothing. Not an unknown key, which is a warning.
    const IGNORED: &'static [&'static [&'static str]] = &[];

    /// What one key alone cannot check, run by [`load`] after every key is read: the entries of
    /// a list of tables, each an error on its own line (the arrangement of monitors), or two
    /// keys that clash. `document` is the file, and `line` gives the line of a byte offset in
    /// it. Puts back in `config`, from `in_force`, what it rejects, and gives each error's key
    /// (its `path` in [`Model::KEYS`]), line and reason; pushes onto `warnings` the line and
    /// reason of what it ignores, such as an unknown key inside an entry. Finds nothing by
    /// default.
    fn check(
        _config: &mut Self,
        _in_force: &Self,
        _document: &toml_edit::Table,
        _line: &dyn Fn(usize) -> usize,
        _warnings: &mut Vec<(Option<usize>, String)>,
    ) -> Vec<Rejected> {
        Vec::new()
    }

    /// The defaults [`example`] shows: those of the session the file is for.
    fn for_example() -> Self {
        Self::default()
    }
}

/// A key whose value in the file is not the one in force: its `path` in [`Model::KEYS`], the
/// line of the error and why, without the key's name.
pub type Rejected = (&'static [&'static str], Option<usize>, String);

/// A [`Model`] as [`load`] read it.
#[derive(Debug, PartialEq)]
pub struct Loaded<C> {
    pub config: C,
    /// Keys whose value is not valid, which kept the value in force; or the file as a whole,
    /// which changed nothing.
    pub errors: Vec<FileError>,
    /// Keys this version does not know, ignored.
    pub warnings: Vec<FileError>,
    /// Each key in error of `errors`, by its `path` in [`Model::KEYS`], and why: what the Painel
    /// de Configurações shows beside the option.
    pub rejected: Vec<(&'static [&'static str], String)>,
}

/// Where Koema Comp answers the programs it starts (the canal de consultas), or `None` outside it.
/// A session open since before the compositor changed its name tells it in the variable of then.
pub fn compositor_socket() -> Option<std::ffi::OsString> {
    std::env::var_os("KOEMA_COMP_SOCKET").or_else(|| std::env::var_os("KOEMAWM_SOCKET"))
}

/// The settings file `name` of `dir`. Koema Comp's is the one saved under its name of before
/// ([`koema_comp::OLD_FILE`]) while only that one exists: in a session open since before the update,
/// that is the file the compositor reads. Whoever writes the file writes the one this gives.
pub fn file_in(dir: &Path, name: &str) -> PathBuf {
    let (file, old) = (dir.join(name), dir.join(koema_comp::OLD_FILE));
    // a link to nowhere is a file all the same: writing makes what it points to
    let there = |file: &Path| file.symlink_metadata().is_ok();
    if name == koema_comp::KoemaComp::FILE && !there(&file) && there(&old) { old } else { file }
}

/// Reads `dir`'s file of the model `C`, with `in_force` the model in force until now: a key the
/// file leaves out is its default, a key with an invalid value keeps its value in force, and a
/// file that cannot be read or is not TOML changes nothing.
pub fn load<C: Model>(dir: &Path, in_force: &C) -> Loaded<C> {
    let file = file_in(dir, C::FILE);
    let unchanged = |error| Loaded {
        config: in_force.clone(),
        errors: vec![error],
        warnings: vec![],
        rejected: vec![],
    };
    let text = match read_text(&file) {
        Ok(text) => text.unwrap_or_default(),
        Err(error) => return unchanged(error),
    };
    let document = match toml_edit::Document::parse(text.as_str()) {
        Ok(document) => document,
        Err(error) => return unchanged(syntax_error(&file, &text, &error)),
    };
    let mut loaded = Loaded {
        config: C::default(),
        errors: vec![],
        warnings: vec![],
        rejected: vec![],
    };
    load_table(
        &file,
        &text,
        document.as_table(),
        &mut vec![],
        in_force,
        &mut loaded,
    );
    let line = |at: usize| text[..at].matches('\n').count() + 1;
    let mut warnings = Vec::new();
    let errors = C::check(
        &mut loaded.config,
        in_force,
        document.as_table(),
        &line,
        &mut warnings,
    );
    for (line, reason) in warnings {
        loaded.warnings.push(FileError {
            file: file.clone(),
            line,
            reason,
        });
    }
    for (key, line, reason) in errors {
        let name = key.last().expect("a key has a name");
        loaded.errors.push(FileError {
            file: file.clone(),
            line,
            reason: format!("{name}: {reason}"),
        });
        loaded.rejected.push((key, reason));
    }
    loaded
}

pub(crate) fn syntax_error(file: &Path, text: &str, error: &toml_edit::TomlError) -> FileError {
    let reason = match syntax_detail(error) {
        Some(detail) => format!("{} {detail}", gettext("o arquivo não é TOML válido:")),
        None => gettext("o arquivo não é TOML válido"),
    };
    FileError::at(file, text, error.span().map(|span| span.start), reason)
}

/// What the TOML parser says is wrong, in Portuguese: it words it in English only. `None` for
/// what it rarely says, which the line alone then points at.
fn syntax_detail(error: &toml_edit::TomlError) -> Option<String> {
    let description = error.message().split(", expected").next()?;
    let nothing_found = error.span().is_some_and(|span| span.is_empty());
    Some(match description {
        "duplicate key" => gettext("chave repetida"),
        "unclosed table" | "unclosed array table" => gettext("falta o ] da tabela"),
        // the parser takes a missing value for an empty unquoted text
        "string values must be quoted" if nothing_found => gettext("chave sem valor"),
        "missing value" | "missing value for key" | "key with no value" => gettext("chave sem valor"),
        // also a number with letters, or two values with no comma between them
        "string values must be quoted" => gettext("valor inválido (um texto vai entre aspas)"),
        "invalid basic string" | "invalid literal string" => gettext("texto entre aspas inválido"),
        "extra `=`" | "extra assignment between key-value pairs" => gettext("um = a mais"),
        "missing assignment between key-value pairs" => gettext("falta o = entre a chave e o valor"),
        "missing comma between array elements" => gettext("falta uma vírgula entre os itens da lista"),
        "missing comma between key-value pairs" => gettext("falta uma vírgula entre as chaves"),
        "extra comma in array" | "extra comma in inline table" => gettext("uma vírgula a mais"),
        "unclosed array" => gettext("falta o ] da lista"),
        "unclosed inline table" => gettext("falta o } da tabela"),
        "invalid key" | "invalid unquoted key" | "unquoted keys cannot be empty" => {
            gettext("nome de chave inválido")
        }
        _ => return None,
    })
}

fn load_table<'a, C: Model>(
    file: &Path,
    text: &str,
    table: &'a dyn TableLike,
    path: &mut Vec<&'a str>,
    in_force: &C,
    loaded: &mut Loaded<C>,
) {
    for (name, item) in table.iter() {
        path.push(name);
        let at = table.key(name).and_then(|key| key.span()).map(|span| span.start);
        if let Some(key) = C::KEYS.iter().find(|key| key.path == path.as_slice()) {
            if let Err(reason) = (key.set)(&mut loaded.config, item) {
                loaded
                    .errors
                    .push(FileError::at(file, text, at, format!("{name}: {reason}")));
                loaded.rejected.push((key.path, reason));
                // a value in force always passes; if a key's get and set ever disagree, the key
                // falls back to its default rather than bringing its reader down
                let _ = (key.set)(&mut loaded.config, &(key.get)(in_force));
            }
        } else if let Some(inner) = item
            .as_table_like()
            .filter(|_| C::KEYS.iter().any(|key| key.path.starts_with(path)))
        {
            load_table(file, text, inner, path, in_force, loaded);
        } else if C::IGNORED.contains(&path.as_slice()) {
            // a key of an older version, which no longer decides anything
        } else {
            let reason = format!("{} {name}", gettext("chave desconhecida, ignorada:"));
            loaded.warnings.push(FileError::at(file, text, at, reason));
        }
        path.pop();
    }
}

/// An integer key's value, when it is in `range`.
pub fn integer(item: &Item, range: RangeInclusive<i64>) -> Result<i64, String> {
    item.as_integer().filter(|n| range.contains(n)).ok_or_else(|| {
        gettext("precisa ser um número inteiro de {min} a {max}")
            .replace("{min}", &range.start().to_string())
            .replace("{max}", &range.end().to_string())
    })
}

/// The example file of the model `C`: every key at its default, under its description.
pub fn example<C: Model>() -> String {
    let default = C::for_example();
    let mut document = DocumentMut::new();
    let mut trailing = String::new();
    // the descriptions of keys absent by default, for the next key written in their table
    let mut absent = String::new();
    for key in C::KEYS {
        let item = (key.get)(&default);
        if item.as_array_of_tables().is_some_and(|tables| tables.is_empty()) {
            // a list of tables empty by default is only described: `key = []` could not be
            // followed by the entries a user adds under it
            trailing.push_str(&format!("\n# {}\n", key.description));
            continue;
        }
        if item.is_none() {
            absent.push_str(&format!("\n# {}\n", key.description));
            continue;
        }
        let (name, tables) = key.path.split_last().expect("a key has a name");
        let mut table: &mut dyn TableLike = document.as_table_mut();
        for name in tables {
            table = table
                .entry(name)
                .or_insert(toml_edit::table())
                .as_table_like_mut()
                .expect("the model's tables are tables");
        }
        table.insert(name, item);
        let prefix = format!("{}\n# {}\n", std::mem::take(&mut absent), key.description);
        table
            .key_mut(name)
            .expect("just inserted")
            .leaf_decor_mut()
            .set_prefix(prefix);
    }
    document.set_trailing(absent + &trailing);
    format!(
        "# Exemplo de {}, com cada chave no valor padrão. Copie para ~/.config/koema/ e\n\
         # deixe só as chaves que quer mudar: uma chave ausente vale o padrão.\n\n{document}",
        C::FILE,
    )
}

/// How long after a file is saved a watcher reads it: saving may take more than one write, and
/// an editor may take the old file away before it puts the new one in place.
pub const SAVE_SETTLE: std::time::Duration = std::time::Duration::from_millis(100);

/// What a watcher of `file` watches: `file` and, when it is a link (dotfiles, GNU stow), the file
/// it points to, which is where it is saved, by hand or by [`set_all`].
pub fn watched(file: PathBuf) -> Vec<PathBuf> {
    let target = file
        .is_symlink()
        .then(|| std::fs::canonicalize(&file).ok())
        .flatten();
    std::iter::once(file).chain(target).collect()
}

/// Changes the key at `path` (its tables, then its name) of the TOML file `file` to `value`, or
/// takes it out with `None`, which brings back its default. The change is made on the file as
/// it is now on disk: its comments, order and the keys this version does not know are kept. The
/// file and its folder are made when there are none. A file that is not TOML is never
/// overwritten: its error is given instead. The old file is replaced in one step, so a write cut
/// short leaves it whole.
pub fn set(file: &Path, path: &[&str], value: Option<Item>) -> Result<(), FileError> {
    set_all(file, &[(path, value)])
}

/// [`set`] for several keys, in order, written in one step: no reader ever sees the file with
/// only some of them changed.
pub fn set_all(file: &Path, changes: &[(&[&str], Option<Item>)]) -> Result<(), FileError> {
    // a linked file stays linked: the file it points to is the one written
    let file = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let mut text = read_text(&file)?.unwrap_or_default();
    let mut changed = false;
    for (path, value) in changes {
        if let Some(new) = set_in(&file, &text, path, value.clone())? {
            text = new;
            changed = true;
        }
    }
    match changed {
        true => write(&file, &text),
        false => Ok(()),
    }
}

/// Changes the TOML file `file` by `change`, made on the document of the file as it is now on
/// disk, with what [`set`] promises: a file that is not TOML is never overwritten, nothing is
/// written when `change` gives an error, and the old file is replaced in one step.
pub fn edit(
    file: &Path,
    change: impl FnOnce(&mut DocumentMut) -> Result<(), FileError>,
) -> Result<(), FileError> {
    let file = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let text = read_text(&file)?.unwrap_or_default();
    let mut document: DocumentMut = text.parse().map_err(|error| syntax_error(&file, &text, &error))?;
    change(&mut document)?;
    let new = document.to_string();
    match new == text {
        true => Ok(()),
        false => write(&file, &new),
    }
}

/// `text`, the file `file`, with [`set`]'s change; `None` when there is nothing to change.
fn set_in(file: &Path, text: &str, path: &[&str], value: Option<Item>) -> Result<Option<String>, FileError> {
    if value.is_none()
        && let Some(text) = without_lines_of(text, path)
    {
        return Ok(Some(text));
    }
    let mut document: DocumentMut = text.parse().map_err(|error| syntax_error(file, text, &error))?;
    let (name, tables) = path.split_last().expect("a key has a name");
    let not_a_table = |name: &str| FileError {
        file: file.to_owned(),
        line: None,
        reason: format!("{} {name}", gettext("não é uma tabela:")),
    };
    let mut table: &mut dyn TableLike = document.as_table_mut();
    for name in tables {
        table = match (value.is_some(), table.contains_key(name)) {
            // nothing to take out
            (false, false) => return Ok(None),
            (true, false) => table.entry(name).or_insert(toml_edit::table()),
            (_, true) => table.get_mut(name).expect("contains the key"),
        }
        .as_table_like_mut()
        .ok_or_else(|| not_a_table(name))?;
    }
    replace(table, name, value);
    Ok(Some(document.to_string()))
}

/// Puts `value` as `name` in `table`, or takes `name` out with `None`.
pub(crate) fn replace(table: &mut dyn TableLike, name: &str, value: Option<Item>) {
    match (table.get_mut(name), value) {
        // the comment after the old value stays after the new one
        (Some(Item::Value(old)), Some(Item::Value(mut new))) => {
            *new.decor_mut() = old.decor().clone();
            *old = new;
        }
        (_, Some(new)) => drop(table.insert(name, new)),
        (_, None) => drop(table.remove(name)),
    }
}

/// `text` without the lines of the key at `path`, when the key and its value have lines of
/// their own: the comments above it stay, where taking it out of the document would take them
/// along (the file's first comment is the first key's). `None` otherwise: not TOML, no such
/// key, or a key sharing a line, as in an inline table.
fn without_lines_of(text: &str, path: &[&str]) -> Option<String> {
    let document = toml_edit::Document::parse(text).ok()?;
    let (name, tables) = path.split_last()?;
    let mut table: &dyn TableLike = document.as_table();
    for name in tables {
        table = table.get(name)?.as_table_like()?;
    }
    let start = table.key(name)?.span()?.start;
    let end = table.get(name)?.as_value()?.span()?.end;
    let line_start = text[..start].rfind('\n').map_or(0, |at| at + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |at| end + at + 1);
    // before the key, blanks or the tables of a dotted key; after its value, blanks or a comment
    let after = text[end..line_end].trim_start();
    let alone = !text[line_start..start].contains(['=', '{', ',', '['])
        && (after.is_empty() || after.starts_with('#'));
    alone.then(|| format!("{}{}", &text[..line_start], &text[line_end..]))
}

/// The TOML file `file` as it is now on disk, ready for [`set`] to change, or empty when there
/// is none. A file that cannot be read or is not TOML is the error [`set`] gives instead of
/// writing: the Painel de Configurações dims its options with it.
pub fn document(file: &Path) -> Result<DocumentMut, FileError> {
    let text = read_text(file)?.unwrap_or_default();
    text.parse().map_err(|error| syntax_error(file, &text, &error))
}

/// `text` in lower case and without accents, each letter apart from its marks and the marks
/// dropped: what the Menu Iniciar and the Painel de Configurações compare when searching.
pub fn fold(text: &str) -> String {
    glib::normalize(text, glib::NormalizeMode::All)
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Writes `text` as `file`, making its folder if needed: through `<file>.new`, renamed over the
/// old file once it is on disk.
fn write(file: &Path, text: &str) -> Result<(), FileError> {
    let new = file.with_file_name(format!(
        "{}.new",
        file.file_name().unwrap_or_default().to_string_lossy()
    ));
    file.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&new, text))
        .and_then(|()| std::fs::File::open(&new)?.sync_all())
        .and_then(|()| std::fs::rename(&new, file))
        .map_err(|error| {
            let _ = std::fs::remove_file(&new);
            FileError {
                file: file.to_owned(),
                line: None,
                reason: format!("{} {error}", gettext("não foi possível gravar o arquivo:")),
            }
        })
}
