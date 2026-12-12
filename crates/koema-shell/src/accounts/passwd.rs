//! The password change: the system's own `passwd`, run in a pseudo-terminal with `LC_ALL=C` and
//! driven by what it says, as GNOME's `run-passwd.c` does: the questions and the results are
//! recognised by their English text, which is why no locale is given. What `passwd` says was
//! proved on Arch (shadow 4.20.4): the questions `Current password: `, `New password: `
//! and `Retype new password: `; `Authentication failure` for a wrong current password; `Sorry,
//! passwords do not match.`; `The password has not been changed.` for the same one (and then it
//! asks the new one again, so the driver ends it); `BAD PASSWORD: <why>` from `pam_pwquality`
//! when the system has it; `password updated successfully` with exit 0.
//!
//! [`hear`] is the recognising, plain text in and what it means out; [`change`] is the driver,
//! which blocks (the page runs it on a thread of GLib's pool). The passwords are given to it as
//! `String`s, which it zeroes, and go to the terminal and nowhere else: no log, no `Debug`, no
//! message. The pty is `rustix`'s (already in `Cargo.lock`), no `libc`.

use std::{
    ffi::OsStr,
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use gettextrs::gettext;
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{self, Mode, OFlags},
    io::{self, Errno},
    pty::{self, OpenptFlags},
    termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr},
    time::Timespec,
};

use super::MAX_ERROR;
use crate::notifications::cut;

/// The program the page runs, unless the test seam says another.
pub const PASSWD: &str = "/usr/bin/passwd";
/// How long `passwd` has to finish before it is ended: PAM may take a few seconds to say no.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// What a change of password came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Changed,
    /// The current password is not the one the account has.
    WrongCurrent,
    /// The new password and its confirmation differ.
    Mismatch,
    /// The new password is the current one.
    Unchanged,
    /// The system found the new password weak: its own words, from after `BAD PASSWORD:`.
    Weak(String),
    TimedOut,
    /// The program could not be run.
    NotRun,
    /// Anything else: the last line `passwd` said, if any.
    Failed(String),
}

impl Outcome {
    /// The outcome in plain words for the page. What `passwd` said is plain text, cut.
    pub fn text(&self) -> String {
        match self {
            Self::Changed => gettext("A senha foi trocada."),
            Self::WrongCurrent => gettext("A senha atual não está certa."),
            Self::Mismatch => gettext("A nova senha e a confirmação não são iguais."),
            Self::Unchanged => gettext("A nova senha precisa ser diferente da atual."),
            Self::Weak(why) => weak_text(why),
            Self::TimedOut => gettext("O sistema demorou demais e a senha não foi trocada."),
            Self::NotRun => gettext("Não foi possível trocar a senha: o programa do sistema não rodou."),
            Self::Failed(line) if line.is_empty() => gettext("Não foi possível trocar a senha."),
            Self::Failed(line) => gettext("Não foi possível trocar a senha. {line}").replace("{line}", line),
        }
    }
}

/// The reason `pam_pwquality` gave (English, `LC_ALL=C`) in plain Portuguese, numbers kept. The
/// words are those of libpwquality 1.4.5 `error.c` and cracklib; any other reason gets a generic
/// sentence with the original in parentheses, so nothing is lost.
pub fn weak_text(why: &str) -> String {
    // The text between `before` and `after` of `why`: the number a message carries.
    let number = |before: &str, after: &str| {
        let n = why.strip_prefix(before)?.strip_suffix(after)?;
        (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(n)
    };
    let counted =
        |before: &str, after: &str, text: String| number(before, after).map(|n| text.replace("{n}", n));
    let why = why.trim();
    let why = why
        .strip_prefix("The password fails the dictionary check - ")
        .unwrap_or(why);
    let known = match why {
        "The password is the same as the old one" => Some(gettext("A nova senha é igual à atual.")),
        "The password is a palindrome" => Some(gettext("A senha é igual lida de trás para frente.")),
        "The password differs with case changes only" => Some(gettext(
            "A senha só muda de maiúsculas para minúsculas em relação à atual.",
        )),
        "The password is too similar to the old one" | "The password is just rotated old one" => {
            Some(gettext("A senha é parecida demais com a atual."))
        }
        "The password contains the user name in some form" => Some(gettext("A senha tem o nome do usuário.")),
        "The password contains words from the real name of the user in some form" => {
            Some(gettext("A senha tem partes do nome da pessoa."))
        }
        "The password contains forbidden words in some form" => {
            Some(gettext("A senha tem palavras proibidas."))
        }
        "The password contains too few digits" => Some(gettext("A senha tem poucos números.")),
        "The password contains too few uppercase letters" => {
            Some(gettext("A senha tem poucas letras maiúsculas."))
        }
        "The password contains too few lowercase letters" => {
            Some(gettext("A senha tem poucas letras minúsculas."))
        }
        "The password contains too few non-alphanumeric characters" => {
            Some(gettext("A senha tem poucos símbolos (como ! ou #)."))
        }
        "The password is too short" => Some(gettext("A senha é curta demais.")),
        "The password does not contain enough character classes" => Some(gettext(
            "A senha precisa misturar mais tipos de caractere (letras, números e símbolos).",
        )),
        "The password contains too long of a monotonic character sequence" => Some(gettext(
            "A senha tem uma sequência longa demais (como abcd ou 1234).",
        )),
        "The password contains too many characters of the same class consecutively" => Some(gettext(
            "A senha tem tipos de caractere iguais demais em seguida.",
        )),
        "The password contains too many same characters consecutively" => Some(gettext(
            "A senha tem o mesmo caractere repetido demais em seguida.",
        )),
        "The password fails the dictionary check" => {
            Some(gettext("A senha foi recusada pelo dicionário de senhas fracas."))
        }
        "No password supplied" => Some(gettext("Nenhuma senha foi informada.")),
        "it is based on a dictionary word" => Some(gettext(
            "A senha é parecida demais com uma palavra do dicionário.",
        )),
        "it is based on a (reversed) dictionary word" => Some(gettext(
            "A senha é uma palavra do dicionário escrita de trás para frente.",
        )),
        "it is based on your username" => Some(gettext("A senha é parecida demais com o nome do usuário.")),
        "it is too short" | "it is WAY too short" => Some(gettext("A senha é curta demais.")),
        "it is too simplistic/systematic" => Some(gettext("A senha é simples demais ou segue um padrão.")),
        "it is all whitespace" => Some(gettext("A senha só tem espaços.")),
        "it does not contain enough DIFFERENT characters" => {
            Some(gettext("A senha tem poucos caracteres diferentes."))
        }
        "it is based upon your password entry"
        | "it is derivable from your password entry"
        | "it is derived from your password entry" => {
            Some(gettext("A senha é parecida demais com os dados do usuário."))
        }
        _ => None,
    };
    known
        .or_else(|| {
            counted(
                "The password is shorter than ",
                " characters",
                gettext("A senha tem menos de {n} caracteres."),
            )
        })
        .or_else(|| {
            counted(
                "The password contains less than ",
                " digits",
                gettext("A senha tem menos de {n} números."),
            )
        })
        .or_else(|| {
            counted(
                "The password contains less than ",
                " uppercase letters",
                gettext("A senha tem menos de {n} letras maiúsculas."),
            )
        })
        .or_else(|| {
            counted(
                "The password contains less than ",
                " lowercase letters",
                gettext("A senha tem menos de {n} letras minúsculas."),
            )
        })
        .or_else(|| {
            counted(
                "The password contains less than ",
                " non-alphanumeric characters",
                gettext("A senha tem menos de {n} símbolos (como ! ou #)."),
            )
        })
        .or_else(|| {
            counted(
                "The password contains less than ",
                " character classes",
                gettext("A senha mistura menos de {n} tipos de caractere (letras, números, símbolos)."),
            )
        })
        .or_else(|| {
            counted(
                "The password contains monotonic sequence longer than ",
                " characters",
                gettext("A senha tem uma sequência de mais de {n} caracteres (como abcd ou 1234)."),
            )
        })
        .or_else(|| {
            counted(
                "The password contains more than ",
                " characters of the same class consecutively",
                gettext("A senha tem mais de {n} caracteres do mesmo tipo em seguida."),
            )
        })
        .or_else(|| {
            counted(
                "The password contains more than ",
                " same characters consecutively",
                gettext("A senha tem o mesmo caractere mais de {n} vezes em seguida."),
            )
        })
        .unwrap_or_else(|| gettext("A senha foi recusada por ser fraca. ({why})").replace("{why}", why))
}

/// What `passwd` asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    Current,
    New,
    Retype,
}

/// What the text `passwd` said since the last answer means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// Nothing recognised yet: more may come.
    Nothing,
    Prompt(Prompt),
    /// A result: the success only counts once `passwd` exits with 0.
    Done(Outcome),
}

/// Recognises what `text` (what `passwd` printed since the last answer) means. The results are
/// those of its complete lines, the question that of what ends the text; a result wins over a
/// question that follows it (`passwd` asks the new password again after the same one).
pub fn hear(text: &str) -> Heard {
    let text = text.replace('\r', "");
    let (lines, last) = text.rsplit_once('\n').unwrap_or(("", &text));
    for line in lines.lines().map(str::trim) {
        if let Some((_, why)) = line.split_once("BAD PASSWORD:") {
            return Heard::Done(Outcome::Weak(plain(why)));
        }
        if line.contains("Authentication failure") {
            return Heard::Done(Outcome::WrongCurrent);
        }
        if line.starts_with("Sorry, passwords do not match") {
            return Heard::Done(Outcome::Mismatch);
        }
        if line.contains("The password has not been changed") {
            return Heard::Done(Outcome::Unchanged);
        }
        if line.contains("password updated successfully") {
            return Heard::Done(Outcome::Changed);
        }
    }
    if !last.trim_end().ends_with("assword:") {
        return Heard::Nothing;
    }
    let asked = last.to_lowercase();
    Heard::Prompt(if asked.contains("retype") {
        Prompt::Retype
    } else if asked.contains("new") {
        Prompt::New
    } else if asked.contains("current") || asked.contains("old") {
        Prompt::Current
    } else {
        return Heard::Done(Outcome::Failed(plain(last)));
    })
}

/// `text` as one plain, trimmed, cut line.
fn plain(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cut(line.trim(), MAX_ERROR)
}

/// Zeroes what it holds when it goes, whichever way the driver ends.
struct Wiped(Vec<String>);

impl Drop for Wiped {
    fn drop(&mut self) {
        self.0.drain(..).for_each(wipe);
    }
}

fn wipe(secret: String) {
    let mut bytes = secret.into_bytes();
    bytes.fill(0);
    std::hint::black_box(&bytes);
}

/// Changes the password with `program` (`passwd`): gives it `current`, then `new`, then `retype`
/// as it asks for them, and says what it came to. Blocks until it is done or `timeout` has gone,
/// when it is killed. The three are zeroed.
pub fn change(program: &OsStr, current: String, new: String, retype: String, timeout: Duration) -> Outcome {
    let secrets = Wiped(vec![current, new, retype]);
    run(program, &secrets.0, timeout)
}

/// A `passwd` that is ended and reaped whatever happens to the driver.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run(program: &OsStr, secrets: &[String], timeout: Duration) -> Outcome {
    let Ok((master, slave)) = open_pty() else {
        return Outcome::NotRun;
    };
    let mut command = Command::new(program);
    let ends = || slave.try_clone().map(Stdio::from);
    let (Ok(stdin), Ok(stdout), Ok(stderr)) = (ends(), ends(), ends()) else {
        return Outcome::NotRun;
    };
    command
        .env("LC_ALL", "C")
        .env_remove("LANGUAGE")
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr);
    // SAFETY: only system calls (setsid, ioctl) run between fork and exec, which is allowed
    unsafe {
        command.pre_exec(|| {
            // its own session, with the pty as the terminal it asks on, as `forkpty` gives
            rustix::process::setsid()?;
            rustix::process::ioctl_tiocsctty(rustix::stdio::stdin())?;
            Ok(())
        });
    }
    let Ok(child) = command.spawn() else {
        return Outcome::NotRun;
    };
    let mut running = Running(child);
    // the parent's ends of the pty are gone, so the end of `passwd` is the end of what it says
    drop((command, slave));

    let deadline = Instant::now() + timeout;
    let (mut heard, mut last_line) = (String::new(), String::new());
    let mut answered = [false; 3];
    let mut buffer = [0u8; 512];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Outcome::TimedOut;
        }
        let wait = Timespec {
            tv_sec: left.as_secs().try_into().unwrap_or(i64::MAX),
            tv_nsec: left.subsec_nanos().into(),
        };
        let mut fds = [PollFd::new(&master, PollFlags::IN)];
        match poll(&mut fds, Some(&wait)) {
            Ok(0) => return Outcome::TimedOut,
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            Err(_) => return Outcome::NotRun,
        }
        match io::read(&master, &mut buffer) {
            Ok(0) | Err(Errno::IO) => break,
            Ok(count) => heard.push_str(&String::from_utf8_lossy(&buffer[..count])),
            Err(Errno::INTR | Errno::AGAIN) => continue,
            Err(_) => break,
        }
        if let Some(line) = heard.lines().map(str::trim).rfind(|line| !line.is_empty()) {
            last_line = plain(line.strip_prefix("passwd: ").unwrap_or(line));
        }
        match hear(&heard) {
            Heard::Nothing => {}
            Heard::Done(Outcome::Changed) => {
                // only the exit status has the last word on a success
                heard.clear();
            }
            Heard::Done(outcome) => return outcome,
            Heard::Prompt(prompt) => {
                let which = prompt as usize;
                // the same question twice: it will not take what it was given
                if std::mem::replace(&mut answered[which], true) {
                    return Outcome::Failed(last_line);
                }
                let mut line = secrets[which].clone().into_bytes();
                line.push(b'\n');
                let written = write_all(&master, &line);
                line.fill(0);
                std::hint::black_box(&line);
                if written.is_err() {
                    return Outcome::Failed(last_line);
                }
                heard.clear();
            }
        }
    }
    match running.0.wait() {
        Ok(status) if status.success() => Outcome::Changed,
        _ => Outcome::Failed(last_line),
    }
}

/// A pty: the master the driver talks on and the slave `passwd` takes for its terminal, with the
/// echo off so that what is typed to it is never read back.
fn open_pty() -> io::Result<(std::os::fd::OwnedFd, std::os::fd::OwnedFd)> {
    let master = pty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
    pty::grantpt(&master)?;
    pty::unlockpt(&master)?;
    let name = pty::ptsname(&master, Vec::new())?;
    let slave = fs::open(
        name.as_c_str(),
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let mut modes = tcgetattr(&slave)?;
    modes.local_modes.remove(LocalModes::ECHO);
    tcsetattr(&slave, OptionalActions::Now, &modes)?;
    Ok((master, slave))
}

fn write_all(fd: &std::os::fd::OwnedFd, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        match io::write(fd, bytes) {
            Ok(count) => bytes = &bytes[count..],
            Err(Errno::INTR) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
