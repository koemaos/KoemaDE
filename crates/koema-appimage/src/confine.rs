//! Starting the reader. The AppImage is opened here, read-only, and handed over as the reader's
//! standard input: the sandbox never sees a path to it. The reader runs in `bwrap` with every
//! namespace unshared (so no network), no capabilities, an empty environment, `/usr` read-only, a
//! small `tmpfs` and nothing of `$HOME`, under `prlimit` for memory and CPU, with a wall-clock kill
//! and a cap on the bytes it may answer. Whatever goes wrong, the app is still an app, by the
//! file's name and a generic icon, and the file is never run in the reader's place.
//!
//! The reader is found beside the running program, else in `/usr/lib/koema/`. There is no
//! environment variable or setting that points elsewhere, in any build: a process of the same
//! session could set it. `read_with` takes the reader's path for the tests.

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use gettextrs::gettext;

use crate::{
    answer::*,
    desktop::{clean_text, known_categories, valid_class},
    error::Error,
    icon,
    reader::valid_update_info,
};

pub const BWRAP: &str = "/usr/bin/bwrap";
pub const PRLIMIT: &str = "/usr/bin/prlimit";
pub const READER: &str = "koema-appimage-leitor";
pub const SYSTEM_READER: &str = "/usr/lib/koema/koema-appimage-leitor";

#[derive(Debug, Clone)]
pub struct Limits {
    /// The reader is killed after this long, whatever it is doing.
    pub wall: Duration,
    /// Address space (`RLIMIT_AS`) of the reader and the sandbox around it.
    pub memory: u64,
    /// CPU seconds (`RLIMIT_CPU`).
    pub cpu: u64,
    /// Bytes accepted from its standard output.
    pub answer: usize,
    /// Size of the sandbox's `/tmp`.
    pub tmp: u64,
}

pub const LIMITS: Limits = Limits {
    wall: Duration::from_secs(30),
    memory: 2 * 1024 * 1024 * 1024,
    cpu: 20,
    answer: MAX_ANSWER_BYTES,
    tmp: 16 * 1024 * 1024,
};

/// What `read` makes of a file: what it says, or its name and a generic icon, and why.
#[derive(Debug)]
pub struct Info {
    pub name: String,
    pub comment: Option<String>,
    pub categories: Vec<String>,
    pub terminal: bool,
    pub version: Option<String>,
    pub wm_class: Option<String>,
    /// A PNG that went through `icon::clean_png`; `None` is the generic icon.
    pub icon: Option<Vec<u8>>,
    pub update_info: Option<String>,
    /// Why the file was not read (then everything above but `name` is empty).
    pub unread: Option<Error>,
    /// Why the icon is the generic one, when the file was read.
    pub icon_note: Option<Error>,
}

/// The sandboxed command: `inner` is the program (bound read-only as `/koema-inner`), `args` its
/// arguments. The tests run a probe through it to prove what the sandbox cannot reach.
pub fn command(inner: &Path, args: &[&str], limits: &Limits) -> Command {
    command_with(Path::new(PRLIMIT), Path::new(BWRAP), inner, args, limits)
}

fn command_with(prlimit: &Path, bwrap: &Path, inner: &Path, args: &[&str], limits: &Limits) -> Command {
    let mut command = Command::new(prlimit);
    command
        .env_clear()
        .arg(format!("--as={}", limits.memory))
        .arg(format!("--cpu={}", limits.cpu))
        .arg("--core=0")
        .arg(bwrap)
        .args([
            "--unshare-all",
            // `--unshare-all` only tries the user namespace: this one insists, and forbids new ones inside
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--clearenv",
        ])
        .args([
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib",
            "/lib64",
        ])
        .args(["--symlink", "usr/bin", "/bin"])
        .arg("--size")
        .arg(limits.tmp.to_string())
        .args(["--tmpfs", "/tmp", "--ro-bind"])
        .arg(inner)
        .args(["/koema-inner", "--", "/koema-inner"])
        .args(args);
    command
}

/// Runs the sandboxed command with `stdin` and returns what it wrote, at most `limits.answer` bytes.
pub fn run(inner: &Path, args: &[&str], stdin: File, limits: &Limits) -> Result<Vec<u8>, Error> {
    run_with(Path::new(PRLIMIT), Path::new(BWRAP), inner, args, stdin, limits)
}

fn run_with(
    prlimit: &Path,
    bwrap: &Path,
    inner: &Path,
    args: &[&str],
    stdin: File,
    limits: &Limits,
) -> Result<Vec<u8>, Error> {
    if !bwrap.exists() || !prlimit.exists() {
        return Err(Error::NoSandbox);
    }
    if !inner.exists() {
        return Err(Error::NoReader);
    }
    let deadline = Instant::now() + limits.wall;
    let mut child = command_with(prlimit, bwrap, inner, args, limits)
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::NoSandbox)?;
    let mut stdout = child.stdout.take().ok_or(Error::ReaderDied)?;
    let cap = limits.answer as u64;
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = send.send(stdout.by_ref().take(cap + 1).read_to_end(&mut buf).map(|_| buf));
    });
    let answer = match receive.recv_timeout(limits.wall) {
        Ok(Ok(buf)) if buf.len() as u64 <= cap => Ok(buf),
        Ok(Ok(_)) => Err(Error::AnswerTooBig),
        Ok(Err(_)) => Err(Error::ReaderDied),
        Err(_) => Err(Error::Timeout),
    };
    // bwrap's kill takes the whole sandbox with it (--die-with-parent, and the pid namespace)
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if answer.is_ok() && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let buf = answer?;
    match status {
        Some(status) if status.success() => Ok(buf),
        Some(_) => Err(Error::ReaderDied),
        None => Err(Error::Timeout),
    }
}

fn find_reader() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok()?.parent()?.join(READER);
    [beside, PathBuf::from(SYSTEM_READER)]
        .into_iter()
        .find(|p| p.is_file())
}

fn file_name_of(file: &Path) -> String {
    let stem = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = match stem.rsplit_once('.') {
        Some((base, ext)) if ext.eq_ignore_ascii_case("appimage") => base,
        _ => &stem,
    };
    Some(clean_text(stem, MAX_NAME_CHARS))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "AppImage".to_string())
}

fn unread(file: &Path, why: Error) -> Info {
    Info {
        name: file_name_of(file),
        comment: None,
        categories: Vec::new(),
        terminal: false,
        version: None,
        wm_class: None,
        icon: None,
        update_info: None,
        unread: Some(why),
        icon_note: None,
    }
}

/// The answer is untrusted too: every text must already be what `clean_text` would make of it.
fn validate(reading: Reading) -> Result<Info, Error> {
    let text = |s: &str, max| clean_text(s, max) == s && !s.is_empty();
    let opt = |s: &Option<String>, max| s.as_deref().is_none_or(|s| text(s, max));
    let png = match &reading.icon {
        Some(b64) => {
            if b64.len() as u64 > MAX_ICON_BYTES * 2 {
                return Err(Error::AnswerInvalid);
            }
            let bytes = glib::base64_decode(b64);
            if icon::clean_png(&bytes).as_deref() != Ok(&bytes[..]) {
                return Err(Error::AnswerInvalid);
            }
            Some(bytes)
        }
        None => None,
    };
    let valid = text(&reading.name, MAX_NAME_CHARS)
        && opt(&reading.comment, MAX_COMMENT_CHARS)
        && opt(&reading.version, MAX_VERSION_CHARS)
        && reading.wm_class.as_deref().is_none_or(valid_class)
        && reading.categories.len() <= MAX_CATEGORIES
        && known_categories(&reading.categories.join(";")) == reading.categories
        && reading.update_info.as_deref().is_none_or(valid_update_info)
        && (reading.icon.is_some() != reading.icon_note.is_some());
    if !valid {
        return Err(Error::AnswerInvalid);
    }
    Ok(Info {
        name: reading.name,
        comment: reading.comment,
        categories: reading.categories,
        terminal: reading.terminal,
        version: reading.version,
        wm_class: reading.wm_class,
        icon: png,
        update_info: reading.update_info,
        unread: None,
        icon_note: reading.icon_note.map(Error::from),
    })
}

fn read_inner(reader: &Path, file: &Path, limits: &Limits) -> Result<Info, Error> {
    // before opening: opening a FIFO waits for a writer for ever
    if !std::fs::metadata(file)
        .map_err(|e| Error::io(gettext("abrir o arquivo"), e))?
        .is_file()
    {
        return Err(Error::NotAppImage);
    }
    let opened = File::open(file).map_err(|e| Error::io(gettext("abrir o arquivo"), e))?;
    let out = run(reader, &[], opened, limits)?;
    match serde_json::from_slice::<Answer>(&out) {
        Ok(Answer::Read(reading)) => validate(reading),
        Ok(Answer::Refused(reason)) => Err(reason.into()),
        Err(_) => Err(Error::AnswerInvalid),
    }
}

/// `read` with the reader's path and the limits given.
pub fn read_with(reader: &Path, file: &Path, limits: &Limits) -> Info {
    read_inner(reader, file, limits).unwrap_or_else(|why| unread(file, why))
}

/// What the file says it is, read by `koema-appimage-leitor` in the sandbox. Never runs the file.
pub fn read(file: &Path) -> Info {
    match find_reader() {
        Some(reader) => read_with(&reader, file, &LIMITS),
        None => unread(file, Error::NoReader),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_bwrap_or_prlimit_nothing_is_read() {
        let missing = Path::new("/nonexistent/bwrap");
        let stdin = File::open("/dev/null").unwrap();
        let reader = Path::new("/usr/bin/true");
        let out = run_with(
            Path::new(PRLIMIT),
            missing,
            reader,
            &[],
            stdin.try_clone().unwrap(),
            &LIMITS,
        );
        assert!(matches!(out, Err(Error::NoSandbox)));
        let out = run_with(missing, Path::new(BWRAP), reader, &[], stdin, &LIMITS);
        assert!(matches!(out, Err(Error::NoSandbox)));
    }
}
