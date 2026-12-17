//! The root helper behind the Loja's AUR: it installs the packages the user's build made, with no
//! change to the system's signature rules (a package built here has no signature, and a third
//! party's repository added later must not lose its own check).
//!
//! `pkexec` runs it (policy `org.koema.loja.aur`, the password asked each time). It is a trust
//! boundary: what it is given is a user's. So it takes pairs `<sha256> <absolute path>` and nothing
//! else, opens each file once without following a link, checks it is a plain file of the caller,
//! copies it into a folder of root's while hashing it (nothing of the user's is read again), and
//! refuses everything if one hash differs. Then it asks `pacman -U --print` what would be installed
//! and goes on only if that is exactly the files; only then `pacman -U --noconfirm`.
//!
//! The paths and the owner of the folders are a [`Paths`], so that a test can run all of this as a
//! plain user against a fake `pacman`; the program (`src/main.rs`) builds it from constants, and
//! nothing in the environment or the arguments changes it.

mod sha256;

use std::{
    fmt,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, BufRead, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        process::ExitStatusExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};

use rustix::fs::OFlags;
use sha256::Sha256;

pub const MAX_FILES: usize = 40;
const MAX_FILE: u64 = 4 << 30;
const MAX_TOTAL: u64 = 8 << 30;
const MAX_LINES: usize = 5000;
const MAX_LINE: usize = 400;
const OLD: Duration = Duration::from_secs(24 * 3600);

/// Where things are, and who owns the folders. Real values in `src/main.rs`.
#[derive(Debug, Clone)]
pub struct Paths {
    /// `/var/cache/koema-aur`: the copies live in a folder of their own under it.
    pub cache: PathBuf,
    /// The first folder of the chain down to `cache` that is checked (`/`).
    pub check_from: PathBuf,
    /// The uid that has to own the folders (0).
    pub owner: u32,
    pub pacman: PathBuf,
    /// pacman's lock (`/var/lib/pacman/db.lck`).
    pub lock: PathBuf,
    /// Ignore SIGHUP, SIGINT, SIGTERM and SIGPIPE once pacman starts (the program does).
    pub ignore_signals: bool,
}

/// Why the helper refused. Each has its own exit code, which the Loja turns into a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The arguments are not one to 40 pairs of a hash and an absolute path.
    Usage,
    /// `PKEXEC_UID` is missing, is not a number, or is root.
    NotPkexec,
    /// A file is not one we take: a link, not a plain file, not the caller's, too big, a bad name.
    BadFile(String),
    /// A file is not the bytes the hash said.
    Changed(String),
    /// What pacman would install is not exactly the files.
    Plan(String),
    /// pacman's lock is taken.
    Locked,
    /// pacman ran and failed.
    PacmanFailed,
    /// A folder is not safe, or something could not be read or written.
    Io(String),
    /// Whoever started the helper cancelled or went away before pacman started.
    Closed,
}

impl Error {
    pub fn code(&self) -> u8 {
        match self {
            Self::Usage => 2,
            Self::NotPkexec => 3,
            Self::BadFile(_) => 4,
            Self::Changed(_) => 5,
            Self::Plan(_) => 6,
            Self::Locked => 7,
            Self::PacmanFailed => 8,
            Self::Io(_) => 9,
            Self::Closed => 10,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => write!(out, "usage: koema-aur-instalar <sha256> <file> [<sha256> <file> ...] (1 to {MAX_FILES} pairs)"),
            Self::NotPkexec => write!(out, "this runs only through pkexec"),
            Self::BadFile(what) => write!(out, "not taken: {what}"),
            Self::Changed(name) => write!(out, "{name} is not what was hashed"),
            Self::Plan(what) => write!(out, "pacman would not install exactly these files: {what}"),
            Self::Locked => write!(out, "pacman is busy"),
            Self::PacmanFailed => write!(out, "pacman failed"),
            Self::Io(what) => write!(out, "{what}"),
            Self::Closed => write!(out, "cancelled before pacman started"),
        }
    }
}

fn io_error(what: &'static str) -> impl Fn(io::Error) -> Error {
    move |error| Error::Io(format!("{what}: {error}"))
}

/// `PKEXEC_UID`, the user who asked: a number other than 0.
pub fn caller(var: Option<&str>) -> Result<u32, Error> {
    var.and_then(|text| text.parse::<u32>().ok()).filter(|uid| *uid != 0).ok_or(Error::NotPkexec)
}

/// `name` and `version` of a package file `name-pkgver-pkgrel-arch.pkg.tar.zst`, when its name is
/// one we take: the letters pacman allows, not starting with `-` or `.`.
pub fn parse_file_name(file: &str) -> Option<(String, String)> {
    let stem = file.strip_suffix(".zst").or_else(|| file.strip_suffix(".xz")).or_else(|| file.strip_suffix(".gz"))?.strip_suffix(".pkg.tar")?;
    let allowed = |c: char| c.is_ascii_alphanumeric() || "@._+:-".contains(c);
    if file.len() > 255 || stem.is_empty() || stem.starts_with(['-', '.']) || !stem.chars().all(allowed) {
        return None;
    }
    let mut parts = stem.rsplitn(4, '-');
    let (_arch, release, version, name) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (!name.is_empty() && !version.is_empty() && !release.is_empty()).then(|| (name.to_owned(), format!("{version}-{release}")))
}

fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The pairs `(sha256, path)`: nothing else is an argument, so nothing is an option of pacman.
pub fn parse_args(args: &[String]) -> Result<Vec<(String, PathBuf)>, Error> {
    if args.is_empty() || !args.len().is_multiple_of(2) || args.len() > 2 * MAX_FILES {
        return Err(Error::Usage);
    }
    let mut pairs: Vec<(String, PathBuf)> = Vec::new();
    for pair in args.chunks(2) {
        let path = PathBuf::from(&pair[1]);
        let file = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        if !is_hash(&pair[0]) || !path.is_absolute() || parse_file_name(file).is_none() {
            return Err(Error::Usage);
        }
        // two files of one name could not both be copied under it
        if pairs.iter().any(|(_, other)| other.file_name() == path.file_name()) {
            return Err(Error::Usage);
        }
        pairs.push((pair[0].clone(), path));
    }
    Ok(pairs)
}

/// The folders from `check_from` down to `cache`: real directories (no link), owned by `owner`, which
/// nobody else may write to. `cache` is made (0700) if it is not there.
fn check_folders(paths: &Paths) -> Result<(), Error> {
    let below = paths.cache.strip_prefix(&paths.check_from).map_err(|_| Error::Io("the cache is not under the checked folder".into()))?;
    let mut here = paths.check_from.clone();
    let mut chain = vec![here.clone()];
    for part in below.components() {
        here.push(part);
        chain.push(here.clone());
    }
    for (n, folder) in chain.iter().enumerate() {
        if n + 1 == chain.len() && fs::symlink_metadata(folder).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            DirBuilder::new().mode(0o700).create(folder).map_err(io_error("making the cache folder"))?;
        }
        let meta = fs::symlink_metadata(folder).map_err(io_error("looking at a folder"))?;
        if !meta.is_dir() || meta.uid() != paths.owner || meta.mode() & 0o022 != 0 {
            return Err(Error::Io(format!("{} is not a folder of the owner that nobody else can write to", folder.display())));
        }
    }
    Ok(())
}

/// A folder of ours (its name is `run-` and 32 hex digits) that is older than a day: a power cut left it.
fn erase_old(paths: &Paths) {
    let old = |meta: &fs::Metadata| meta.modified().ok().and_then(|at| SystemTime::now().duration_since(at).ok()).is_some_and(|age| age > OLD);
    for entry in fs::read_dir(&paths.cache).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let ours = name.to_str().and_then(|n| n.strip_prefix("run-")).is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
        if let Ok(meta) = fs::symlink_metadata(entry.path())
            && ours
            && meta.is_dir()
            && meta.uid() == paths.owner
            && old(&meta)
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The folder of this run, erased when it is dropped, whatever the way the run ended.
struct Work(PathBuf);

impl Work {
    fn make(paths: &Paths) -> Result<Self, Error> {
        let mut random = [0u8; 16];
        fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut random)).map_err(io_error("reading random bytes"))?;
        let folder = paths.cache.join(format!("run-{}", random.iter().map(|b| format!("{b:02x}")).collect::<String>()));
        DirBuilder::new().mode(0o700).create(&folder).map_err(io_error("making the work folder"))?;
        Ok(Self(folder))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One file: opened once, checked on the descriptor, copied while hashed. Returns the copy.
fn take(hash: &str, path: &Path, caller: u32, work: &Path, total: &mut u64) -> Result<PathBuf, Error> {
    let file = path.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_owned();
    let bad = |why: &str| Error::BadFile(format!("{file}: {why}"));
    let flags = (OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK).bits() as i32;
    let mut source = OpenOptions::new().read(true).custom_flags(flags).open(path).map_err(|e| bad(&e.to_string()))?;
    let meta = source.metadata().map_err(io_error("looking at a file"))?;
    if !meta.is_file() {
        return Err(bad("not a plain file"));
    }
    if meta.uid() != caller {
        return Err(bad("not the caller's"));
    }
    if meta.nlink() != 1 {
        return Err(bad("has more than one link"));
    }
    if meta.len() > MAX_FILE || *total + meta.len() > MAX_TOTAL {
        return Err(bad("too big"));
    }
    let copy = work.join(&file);
    let mut target = OpenOptions::new().write(true).create_new(true).mode(0o644).open(&copy).map_err(io_error("making a copy"))?;
    let (mut sum, mut buffer, mut size) = (Sha256::new(), vec![0u8; 256 * 1024], 0u64);
    loop {
        let n = source.read(&mut buffer).map_err(io_error("reading a file"))?;
        if n == 0 {
            break;
        }
        // a file that grows while it is read is read only up to the limit
        size += n as u64;
        if size > MAX_FILE || *total + size > MAX_TOTAL {
            return Err(bad("too big"));
        }
        sum.update(&buffer[..n]);
        target.write_all(&buffer[..n]).map_err(io_error("writing a copy"))?;
    }
    target.flush().map_err(io_error("writing a copy"))?;
    *total += size;
    match sum.finish() == hash {
        true => Ok(copy),
        false => Err(Error::Changed(file)),
    }
}

fn pacman(paths: &Paths, args: &[&str], copies: &[PathBuf]) -> Command {
    let mut command = Command::new(&paths.pacman);
    command.args(args).arg("--").args(copies).env_clear();
    command.env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/bin").env("LC_ALL", "C.UTF-8");
    command.current_dir("/").stdin(Stdio::null());
    command
}

/// What `pacman -U --print` says it would install, against the files: exactly them.
fn check_plan(paths: &Paths, copies: &[PathBuf]) -> Result<(), Error> {
    let said = pacman(paths, &["-U", "--noconfirm", "--print", "--print-format", "%n %v"], copies)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(io_error("running pacman"))?;
    if !said.status.success() {
        return Err(Error::Plan("pacman could not plan it".into()));
    }
    let mut listed: Vec<String> = String::from_utf8_lossy(&said.stdout).lines().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect();
    let mut files: Vec<String> = copies
        .iter()
        .filter_map(|copy| parse_file_name(copy.file_name()?.to_str()?))
        .map(|(name, version)| format!("{name} {version}"))
        .collect();
    listed.sort();
    files.sort();
    match listed == files {
        true => Ok(()),
        false => Err(Error::Plan(clean(&format!("it lists {} and the files are {}", listed.join(", "), files.join(", ")), 300))),
    }
}

/// Printable characters only, and not too long: a stranger's text, as pacman's output can be.
fn clean(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(most).collect()
}

// shortcut: SIGPIPE is already ignored by Rust's runtime; the three others are set by `signal`, which
// is in the C library every Rust program links. rustix has no safe call for it.
unsafe extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
}

fn ignore_signals() {
    const SIG_IGN: usize = 1;
    for signum in [1, 2, 13, 15] {
        // SAFETY: SIG_IGN is a valid disposition, and `signal` is called before any thread of ours reads from a pipe.
        unsafe { signal(signum, SIG_IGN) };
    }
}

/// The whole job. `out` gets `start` when pacman is about to run, which waits for a `go` in `answer`;
/// then come pacman's lines, each as `> line`. A write that fails is not an error once pacman runs.
pub fn run(args: &[String], pkexec_uid: Option<&str>, paths: &Paths, answer: &mut dyn Read, out: &mut dyn Write) -> Result<(), Error> {
    let caller = caller(pkexec_uid)?;
    let pairs = parse_args(args)?;
    check_folders(paths)?;
    erase_old(paths);
    let work = Work::make(paths)?;
    let (mut copies, mut total) = (Vec::new(), 0u64);
    for (hash, path) in &pairs {
        copies.push(take(hash, path, caller, &work.0, &mut total)?);
    }
    check_plan(paths, &copies)?;
    if fs::symlink_metadata(&paths.lock).is_ok() {
        return Err(Error::Locked);
    }
    // the last point where the one who asked can still stop it. After the password this process is
    // root's and the Loja cannot signal it: cancelled or gone, it closes its end and nothing is installed
    let mut said = [0u8; 3];
    writeln!(out, "start").and_then(|()| out.flush()).and_then(|()| answer.read_exact(&mut said)).map_err(|_| Error::Closed)?;
    if &said != b"go\n" {
        return Err(Error::Closed);
    }
    if paths.ignore_signals {
        ignore_signals();
    }
    install(paths, &copies, out)
}

fn install(paths: &Paths, copies: &[PathBuf], out: &mut dyn Write) -> Result<(), Error> {
    let (reader, writer) = io::pipe().map_err(io_error("making a pipe"))?;
    let mut child = {
        let mut command = pacman(paths, &["-U", "--noconfirm"], copies);
        command.stdout(writer.try_clone().map_err(io_error("making a pipe"))?).stderr(writer);
        command.spawn().map_err(io_error("running pacman"))?
    };
    let (mut reader, mut lines, mut buffer) = (io::BufReader::new(reader), 0, Vec::new());
    loop {
        buffer.clear();
        match reader.by_ref().take(4096).read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // pacman is read to its end even when nobody takes the lines: it must never block or break
        lines += 1;
        if lines <= MAX_LINES {
            let _ = writeln!(out, "> {}", clean(&String::from_utf8_lossy(&buffer), MAX_LINE)).and_then(|()| out.flush());
        }
    }
    match child.wait().map_err(io_error("waiting for pacman"))? {
        status if status.success() => Ok(()),
        status => {
            let _ = writeln!(out, "> (pacman ended with {})", status.code().map_or_else(|| format!("signal {:?}", status.signal()), |code| code.to_string()));
            Err(Error::PacmanFailed)
        }
    }
}
