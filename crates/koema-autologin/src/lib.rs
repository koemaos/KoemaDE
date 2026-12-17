//! The automatic login of the KoemaOS: the `[initial_session]` section of greetd's
//! `/etc/greetd/koemaos.toml`, which the Painel's Usuários page switches.
//!
//! The file is root's, so the change is made by a small helper the Painel runs through `pkexec`
//! (`koema-painel-autologin`, its own polkit action). The helper is a trust boundary: it takes
//! exactly `on <user>` or `off`, checks that the user is a normal account, edits only that one
//! section ([`edit`]) and writes the file atomically ([`apply`]). This library is also what the
//! page uses to read the state ([`current_user`]), which anyone may: the file is world-readable.

use std::{
    fmt,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

/// greetd's configuration for the KoemaOS, shipped by the `koemaos` package.
pub const GREETD_FILE: &str = "/etc/greetd/koemaos.toml";
/// What greetd runs for the automatic login: the real session.
pub const SESSION_COMMAND: &str = "koema-comp --real-session";
const SECTION: &str = "initial_session";

/// What the helper was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    On(String),
    Off,
}

/// Why the helper refused. Each has its own exit code, which the page turns into a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Not exactly `on <user>` or `off`.
    Usage,
    /// The name is not a login name's shape.
    BadName,
    /// No such account, or not a normal one (uid out of the login range, no real shell).
    NotNormal,
    /// The greetd file is not there.
    NoFile,
    /// The target is a symbolic link or not a regular file.
    NotRegular,
    /// The account's password is expired (the "set it on first login" mode): greetd cannot log it
    /// in by itself and, with it in `[initial_session]`, the machine would boot to no screen.
    Expired,
    /// Reading or writing failed.
    Io(String),
}

impl Error {
    pub fn code(&self) -> u8 {
        match self {
            Self::Usage => 2,
            Self::BadName => 3,
            Self::NotNormal => 4,
            Self::NoFile => 5,
            Self::NotRegular => 6,
            Self::Io(_) => 7,
            Self::Expired => 8,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => write!(out, "usage: koema-painel-autologin on <user> | off"),
            Self::BadName => write!(out, "not a login name"),
            Self::NotNormal => write!(out, "not a normal account"),
            Self::NoFile => write!(out, "the greetd file is not there"),
            Self::NotRegular => write!(out, "the greetd file is not a regular file"),
            Self::Expired => write!(out, "the account's password is expired"),
            Self::Io(what) => write!(out, "{what}"),
        }
    }
}

/// `on <user>` or `off`, and nothing else.
pub fn parse_args(args: &[String]) -> Result<Action, Error> {
    match args {
        [off] if off == "off" => Ok(Action::Off),
        [on, user] if on == "on" => valid_login(user)
            .then(|| Action::On(user.clone()))
            .ok_or(Error::BadName),
        _ => Err(Error::Usage),
    }
}

/// A login name as the system's tools take it: lower case letters, digits, `_` and `-`, not
/// starting with a digit or `-`, at most 32 long. Being this narrow also makes it safe to write
/// inside a TOML string without escaping.
pub fn valid_login(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// The files that say what a normal account is.
pub struct System {
    pub passwd: PathBuf,
    pub shells: PathBuf,
    pub login_defs: PathBuf,
    pub shadow: PathBuf,
}

impl System {
    pub fn real() -> Self {
        Self {
            passwd: "/etc/passwd".into(),
            shells: "/etc/shells".into(),
            login_defs: "/etc/login.defs".into(),
            shadow: "/etc/shadow".into(),
        }
    }

    /// Whether `user`'s password must be changed at the next login: `shadow`'s last-change field is
    /// `0`, which is what AccountsService's "set on first login" leaves. shortcut: password aging
    /// (a last change older than the maximum age) is not looked at; upgrade if it ever bites.
    pub fn password_expired(&self, user: &str) -> bool {
        fs::read_to_string(&self.shadow)
            .unwrap_or_default()
            .lines()
            .any(|line| {
                let mut fields = line.split(':');
                fields.next() == Some(user) && fields.nth(1) == Some("0")
            })
    }

    /// Whether `user` is a normal account: in `passwd` (shortcut: only the files, no NSS; the
    /// KoemaOS has local accounts), with a uid in `UID_MIN..=UID_MAX` of `login.defs` (1000 to
    /// 60000 when they are not said), and a shell that `shells` lists and that is no `nologin` or
    /// `false`.
    pub fn is_normal(&self, user: &str) -> bool {
        let read = |file: &Path| fs::read_to_string(file).unwrap_or_default();
        let defs = read(&self.login_defs);
        let limit = |key: &str, default: u32| {
            defs.lines()
                .filter(|line| !line.trim_start().starts_with('#'))
                .filter_map(|line| {
                    let mut words = line.split_whitespace();
                    (words.next() == Some(key))
                        .then(|| words.next()?.parse().ok())
                        .flatten()
                })
                .next_back()
                .unwrap_or(default)
        };
        let (min, max) = (limit("UID_MIN", 1000), limit("UID_MAX", 60000));
        let shells = read(&self.shells);
        read(&self.passwd).lines().any(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            let [name, _, uid, _, _, _, shell] = fields[..] else {
                return false;
            };
            let program = shell.rsplit('/').next().unwrap_or_default();
            name == user
                && uid.parse::<u32>().is_ok_and(|uid| (min..=max).contains(&uid))
                && !matches!(program, "nologin" | "false" | "")
                && shells
                    .lines()
                    .any(|listed| listed.trim() == shell && !listed.trim_start().starts_with('#'))
        })
    }
}

/// The name of a section header line (`[name]`, or `[[name]]`), or `None` for any other line.
/// shortcut: a line inside a multi-line value that looks like a header is taken for one; greetd's
/// own file has none, and a file that does is not this helper's to edit more cleverly.
fn header(line: &str) -> Option<&str> {
    let line = line.trim();
    let inside = line.strip_prefix('[')?;
    let end = inside.find(']')?;
    Some(inside[..end].trim_matches(['[', ' ', '\t']))
}

/// `text` with the `[initial_session]` section made for `user` (put where the old one was, or at
/// the end), or without it when `user` is `None`. Everything else is kept byte for byte, comments
/// and blank lines of the section included.
pub fn edit(text: &str, user: Option<&str>) -> String {
    let block = user.map(|user| format!("[{SECTION}]\ncommand = \"{SESSION_COMMAND}\"\nuser = \"{user}\"\n"));
    let mut out = String::with_capacity(text.len() + 96);
    let mut placed = false;
    let mut inside = false;
    for line in text.split_inclusive('\n') {
        match header(line) {
            Some(name) => {
                inside = name == SECTION;
                if !inside {
                    out.push_str(line);
                } else if !placed {
                    placed = true;
                    out.extend(block.as_deref());
                }
                // off: the blank line `edit` put before the section goes with it, and only that one
                if inside && block.is_none() && out.ends_with("\n\n") {
                    out.pop();
                }
            }
            // the section's keys go; what is only a comment or a blank line stays
            None if inside => {
                let line_text = line.trim();
                if line_text.is_empty() || line_text.starts_with('#') {
                    out.push_str(line);
                }
            }
            None => out.push_str(line),
        }
    }
    if let (Some(block), false) = (&block, placed) {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(block);
    }
    out
}

/// The user the file's `[initial_session]` logs in, if it has one.
pub fn current_user(text: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        if let Some(name) = header(line) {
            inside = name == SECTION;
        } else if inside
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "user"
        {
            let value = value.trim().strip_prefix('"')?;
            return Some(value[..value.find('"')?].to_owned());
        }
    }
    None
}

/// Makes `action` happen in the file `target`: refuses a link or anything but a regular file,
/// reads it, and puts the edited text back by a temporary file in the same folder with the same
/// mode and owner, renamed over it. The file is left as it was if anything fails.
/// shortcut: only the last part of the path is checked for a link; `/etc/greetd` is root's.
pub fn apply(target: &Path, action: &Action, system: &System) -> Result<(), Error> {
    let io = |error: std::io::Error| Error::Io(error.to_string());
    let user = match action {
        Action::On(user) => {
            if !valid_login(user) {
                return Err(Error::BadName);
            }
            if !system.is_normal(user) {
                return Err(Error::NotNormal);
            }
            if system.password_expired(user) {
                return Err(Error::Expired);
            }
            Some(user.as_str())
        }
        Action::Off => None,
    };
    match fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => return Err(Error::NotRegular),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(Error::NoFile),
        Err(error) => return Err(io(error)),
    }
    // opened without following a link, and the answers below are of this very file
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(target)
        .map_err(|error| match error.raw_os_error() {
            Some(code) if code == rustix::io::Errno::LOOP.raw_os_error() => Error::NotRegular,
            _ => io(error),
        })?;
    let meta = file.metadata().map_err(io)?;
    if !meta.is_file() {
        return Err(Error::NotRegular);
    }
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(io)?;
    let edited = edit(&text, user);
    if edited == text {
        return Ok(());
    }
    let folder = target.parent().unwrap_or(Path::new("."));
    let temporary = folder.join(format!(
        ".{}.{}.tmp",
        target
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("koemaos"),
        std::process::id()
    ));
    let written = (|| {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        out.write_all(edited.as_bytes())?;
        out.set_permissions(fs::Permissions::from_mode(meta.mode() & 0o7777))?;
        std::os::unix::fs::fchown(&out, Some(meta.uid()), Some(meta.gid()))?;
        out.sync_all()?;
        fs::rename(&temporary, target)
    })();
    written.map_err(|error| {
        let _ = fs::remove_file(&temporary);
        io(error)
    })
}
