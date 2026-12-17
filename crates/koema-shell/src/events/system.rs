//! The one piece of the events that touches the machine: the calendar file, read, written and
//! watched. Everything it holds is [`Store`]'s; this keeps the store and the file the same.
//!
//! - Every change is made on a copy of the store, written to a temporary file next to the
//!   calendar (a link to a file elsewhere is followed) and renamed over it; only when that
//!   worked does the copy become the store. A failed write changes nothing, on disk or in memory.
//! - The file is looked at before each change and each time something moves it: a file another
//!   program or the user wrote is read again, and the store follows. A file that does not read
//!   (cut short, not a calendar) keeps what the store had, the reason is [`Calendar::problem`],
//!   and changes are refused until the file reads again, so a file the user can still mend is
//!   never written over. [`Calendar::set_aside`] moves it out of the way to start a new one.
//! - It is for the main thread, on GLib's main loop (the thread's own, when it has one).

use std::{
    cell::{Cell, Ref, RefCell},
    ffi::OsString,
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::Duration,
};

use gettextrs::gettext;
use gio::prelude::*;

use super::{
    event::EventError,
    ics::{ParseError, ParseErrorKind},
    store::{ImportReport, Store},
};

/// The name of the calendar file in the data folder.
pub const FILE_NAME: &str = "calendar.ics";

/// How long after the last sign of a change to the file it is read again: a program that writes
/// in pieces is waited for.
const SETTLE: Duration = Duration::from_millis(150);

/// Where the calendar is: `$XDG_DATA_HOME/koema/calendar.ics`, else
/// `~/.local/share/koema/calendar.ics`. None without a home.
pub fn default_path() -> Option<PathBuf> {
    path_in(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
}

/// [`default_path`] for the given `XDG_DATA_HOME` and `HOME`.
pub fn path_in(data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let data = data_home
        .filter(|data| !data.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".local/share")))?;
    Some(data.join("koema").join(FILE_NAME))
}

/// Why the file is not what the store holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// It could not be read.
    Unreadable(String),
    /// It is not a calendar, or is cut short.
    Invalid(ParseError),
}

impl Problem {
    pub fn text(&self) -> String {
        match self {
            Problem::Unreadable(why) => {
                gettext("Não foi possível ler o arquivo do calendário: {why}").replace("{why}", why)
            }
            Problem::Invalid(error) => {
                gettext("O arquivo do calendário não pôde ser lido: {why}").replace("{why}", &error.text())
            }
        }
    }
}

/// Why a change, an import or a move did not happen. Nothing changed.
#[derive(Debug)]
pub enum Error {
    /// The file could not be written, or the file to import could not be read.
    Io(io::Error),
    /// The file to import is not a calendar.
    Invalid(ParseError),
    /// The calendar file does not read ([`Calendar::problem`]), and is not written over.
    Blocked(Problem),
    /// The change itself is not allowed.
    Event(EventError),
}

impl Error {
    pub fn text(&self) -> String {
        match self {
            Error::Io(error) => gettext("Erro no arquivo: {why}").replace("{why}", &error.to_string()),
            Error::Invalid(error) => {
                gettext("O arquivo não pôde ser lido: {why}").replace("{why}", &error.text())
            }
            Error::Blocked(problem) => {
                gettext("{why} Corrija o arquivo, ou ponha-o de lado para começar um calendário novo.")
                    .replace("{why}", &problem.text())
            }
            Error::Event(error) => error.text(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

impl std::error::Error for Error {}

/// The calendar file and the events in it.
pub struct Calendar {
    path: PathBuf,
    store: RefCell<Store>,
    problem: RefCell<Option<Problem>>,
    /// What the file held when it was last read or written; none before the first read.
    seen: RefCell<Option<Vec<u8>>>,
    changed: Box<dyn Fn()>,
    /// True while `changed` runs for a change made here ([`Calendar::change`]).
    edited: Cell<bool>,
    monitor: RefCell<Option<gio::FileMonitor>>,
    timer: RefCell<Option<glib::JoinHandle<()>>>,
}

impl Calendar {
    /// Reads the file (none is an empty calendar) and starts watching it. `changed` runs on the
    /// main loop each time the events or the problem change, whoever changed them: a change
    /// made here, or a file written by someone else.
    pub fn open(path: PathBuf, changed: impl Fn() + 'static) -> Rc<Calendar> {
        // the monitor needs the folder; making it is harmless and the first save needs it anyway
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let calendar = Rc::new(Calendar {
            path,
            store: RefCell::default(),
            problem: RefCell::default(),
            seen: RefCell::default(),
            changed: Box::new(changed),
            edited: Cell::new(false),
            monitor: RefCell::default(),
            timer: RefCell::default(),
        });
        calendar.refresh();
        calendar.watch();
        calendar
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The events.
    pub fn store(&self) -> Ref<'_, Store> {
        self.store.borrow()
    }

    /// Whether the change `changed` is being told of was written here, through [`Calendar::change`],
    /// and not brought in by an import or by a file somebody else wrote: whoever wrote it knows what
    /// it says.
    pub fn edited_here(&self) -> bool {
        self.edited.get()
    }

    /// Why the file is not read, when it is not; the events are then the last that were.
    pub fn problem(&self) -> Option<Problem> {
        self.problem.borrow().clone()
    }

    fn watch(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let monitor =
            gio::File::for_path(&self.path).monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE);
        match monitor {
            Ok(monitor) => {
                monitor.connect_changed(move |_, _, _, _| {
                    if let Some(calendar) = weak.upgrade() {
                        calendar.settle();
                    }
                });
                *self.monitor.borrow_mut() = Some(monitor);
            }
            Err(error) => eprintln!("koema-shell: the calendar file is not watched: {error}"),
        }
    }

    /// Something moved the file: read it again once it has been quiet for a moment.
    fn settle(self: &Rc<Self>) {
        if let Some(timer) = self.timer.borrow_mut().take() {
            timer.abort();
        }
        let weak: Weak<Calendar> = Rc::downgrade(self);
        let timer = glib::MainContext::ref_thread_default().spawn_local(async move {
            glib::timeout_future(SETTLE).await;
            if let Some(calendar) = weak.upgrade() {
                calendar.timer.borrow_mut().take();
                calendar.reload();
            }
        });
        *self.timer.borrow_mut() = Some(timer);
    }

    /// Reads the file again if it is not what was last read or written, and says so through
    /// `changed`. The monitor does this on its own; this is for a caller that wants it now.
    pub fn reload(&self) -> bool {
        let moved = self.refresh();
        if moved {
            (self.changed)();
        }
        moved
    }

    /// The file against what was last seen. True when the store or the problem changed.
    fn refresh(&self) -> bool {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                let problem = Some(Problem::Unreadable(error.to_string()));
                return self.problem.replace(problem.clone()) != problem;
            }
        };
        if self.seen.borrow().as_deref() == Some(&bytes[..]) && self.problem.borrow().is_none() {
            return false;
        }
        let parsed = Store::parse(&bytes);
        *self.seen.borrow_mut() = Some(bytes);
        match parsed {
            Ok(store) => {
                let moved = *self.store.borrow() != store || self.problem.borrow().is_some();
                *self.store.borrow_mut() = store;
                *self.problem.borrow_mut() = None;
                moved
            }
            Err(error) => {
                let problem = Some(Problem::Invalid(error));
                self.problem.replace(problem.clone()) != problem
            }
        }
    }

    /// Makes a change and saves it. `change` is given a copy of the events; what it returns is
    /// this call's result. If it says no, or the file cannot be written, nothing changed.
    pub fn change<R>(&self, change: impl FnOnce(&mut Store) -> Result<R, EventError>) -> Result<R, Error> {
        self.write(true, change)
    }

    /// [`Calendar::change`]; `written_here` says that the person wrote what changes (not what they
    /// brought in with an import), for [`Calendar::edited_here`].
    fn write<R>(
        &self,
        written_here: bool,
        change: impl FnOnce(&mut Store) -> Result<R, EventError>,
    ) -> Result<R, Error> {
        // first what is on disk now: a change goes on top of the file, not of an old copy of it
        self.reload();
        if let Some(problem) = self.problem() {
            return Err(Error::Blocked(problem));
        }
        let mut next = self.store.borrow().clone();
        let result = change(&mut next).map_err(Error::Event)?;
        let text = next.to_text();
        write_atomic(&self.path, text.as_bytes()).map_err(Error::Io)?;
        *self.seen.borrow_mut() = Some(text.into_bytes());
        let moved = *self.store.borrow() != next;
        *self.store.borrow_mut() = next;
        if moved {
            self.edited.set(written_here);
            (self.changed)();
            self.edited.set(false);
        }
        Ok(result)
    }

    /// Brings the events of the calendar file at `file` into this one ([`Store::import`]). A file
    /// that is not a calendar is an [`Error::Invalid`] and nothing changes.
    pub fn import(&self, file: &Path) -> Result<ImportReport, Error> {
        let bytes = fs::read(file).map_err(Error::Io)?;
        if bytes.trim_ascii().is_empty() {
            return Err(Error::Invalid(ParseError {
                line: 1,
                kind: ParseErrorKind::NotCalendar,
            }));
        }
        let incoming = Store::parse(&bytes).map_err(Error::Invalid)?;
        self.write(false, |store| Ok(store.import(incoming)))
    }

    /// Moves a calendar file that does not read out of the way (to `calendar.ics.invalid`, or
    /// `.invalid.2` and on), to start a new one; it is not deleted. Returns where it went; none
    /// when the file reads and there is nothing to set aside.
    pub fn set_aside(&self) -> Result<Option<PathBuf>, Error> {
        self.reload();
        if self.problem().is_none() {
            return Ok(None);
        }
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let aside = (1..)
            .map(|number| match number {
                1 => self.path.with_file_name(format!("{name}.invalid")),
                number => self.path.with_file_name(format!("{name}.invalid.{number}")),
            })
            .find(|aside| !aside.exists())
            .expect("a free name is found");
        fs::rename(&self.path, &aside).map_err(Error::Io)?;
        *self.store.borrow_mut() = Store::default();
        *self.problem.borrow_mut() = None;
        *self.seen.borrow_mut() = Some(Vec::new());
        (self.changed)();
        Ok(Some(aside))
    }
}

impl Drop for Calendar {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.get_mut().take() {
            timer.abort();
        }
        if let Some(monitor) = self.monitor.get_mut().take() {
            monitor.cancel();
        }
    }
}

/// Writes `bytes` to `path` all at once or not at all: a file next to it, flushed to disk, renamed
/// over it. Follows a link, so a calendar kept elsewhere and linked here stays a link. Keeps the
/// permissions the file had; a new one is for its owner only.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)?;
        if let Ok(existing) = fs::metadata(&target) {
            file.set_permissions(existing.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, &target)
    })();
    match written {
        Ok(()) => {
            // the rename is on disk too, when the folder can be opened
            if let Ok(folder) = fs::File::open(dir) {
                let _ = folder.sync_all();
            }
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}
