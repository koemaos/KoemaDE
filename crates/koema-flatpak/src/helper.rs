//! Starting `koema-flatpak-ajudante` for one job and listening to it. The helper is found beside the
//! running program, else in `/usr/lib/koema/`; there is no environment variable that points
//! elsewhere (`Flatpak::with` takes the path, for the tests). It is bounded line by line, every line
//! is parsed as the protocol or the helper is stopped, and cancelling closes its standard input and,
//! if it has not ended after a grace time, kills it. Whatever it does, it is an `Error` here.

use std::{
    io::{BufRead, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gio::prelude::CancellableExt;

use crate::{
    Error, Flatpak, Phase,
    protocol::{Command as Job, Failure, MAX_LINE, Reply},
};

pub const HELPER: &str = "koema-flatpak-ajudante";
pub const SYSTEM_HELPER: &str = "/usr/lib/koema/koema-flatpak-ajudante";
/// After a cancel the helper has this long to end by itself before it is killed.
pub const GRACE: Duration = Duration::from_secs(20);

pub(crate) fn find() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(HELPER)))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| SYSTEM_HELPER.into())
}

/// The child, killed and waited for when this goes out of scope, however it goes.
struct Guard(Child);

impl Guard {
    /// Waits for the end, killing it after `wait`.
    fn finish(&mut self, wait: Duration) -> Option<std::process::ExitStatus> {
        let start = Instant::now();
        loop {
            match self.0.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if start.elapsed() < wait => thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = self.0.kill();
                    return self.0.wait().ok();
                }
            }
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

enum Line {
    Text(Vec<u8>),
    /// A line over `MAX_LINE`.
    TooBig,
    End,
}

fn reader(mut out: impl Read + Send + 'static, tx: mpsc::Sender<Line>) {
    thread::spawn(move || {
        let mut out = std::io::BufReader::new(&mut out);
        loop {
            let mut buf = Vec::new();
            let n = (&mut out).take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf);
            let msg = match n {
                Ok(0) | Err(_) => Line::End,
                Ok(_) if buf.last() == Some(&b'\n') => Line::Text(buf),
                // no newline: too long, or the helper ended in the middle of a line
                Ok(_) if buf.len() > MAX_LINE => Line::TooBig,
                Ok(_) => Line::End,
            };
            let last = !matches!(msg, Line::Text(_));
            if tx.send(msg).is_err() || last {
                return;
            }
        }
    });
}

/// Runs one job. `progress` gets what the helper says while it works; the last thing it says is the
/// answer, which is returned (a failure is an `Err`).
pub(crate) fn call(
    flatpak: &Flatpak,
    job: &Job,
    progress: &mut dyn FnMut(usize, Phase, u8),
    cancel: &gio::Cancellable,
) -> Result<Reply, Error> {
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let mut command = Command::new(&flatpak.helper);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // libflatpak's words are told apart by their English text, whatever the person's language
    command.env("LC_ALL", "C.UTF-8").env_remove("LANGUAGE");
    for (key, value) in &flatpak.env {
        command.env(key, value);
    }
    let mut tries = 0;
    let mut child = loop {
        match command.spawn() {
            Ok(child) => break child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Error::HelperMissing),
            // a file another thread of this process has just written and not yet closed in its forked copy
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 5 => {
                tries += 1;
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(Error::io(gettext("iniciar o programa auxiliar do Flatpak"), e)),
        }
    };
    let mut stdin = child.stdin.take();
    let stdout = child.stdout.take().ok_or(Error::HelperNonsense)?;
    let mut guard = Guard(child);
    let (tx, rx) = mpsc::channel();
    reader(stdout, tx);
    let mut line = serde_json::to_vec(job).map_err(|_| Error::HelperNonsense)?;
    line.push(b'\n');
    // a helper that is already dead is told by its missing answer, not here
    if let Some(input) = stdin.as_mut() {
        let _ = input.write_all(&line).and_then(|_| input.flush());
    }
    let mut cancelled_at: Option<Instant> = None;
    let answer = loop {
        if cancel.is_cancelled() && cancelled_at.is_none() {
            cancelled_at = Some(Instant::now());
            stdin = None;
        }
        if cancelled_at.is_some_and(|at| at.elapsed() > GRACE) {
            let _ = guard.0.kill();
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Line::Text(bytes)) => match serde_json::from_slice::<Reply>(&bytes) {
                Ok(Reply::Progress { index, phase, percent }) => progress(index, phase, percent.min(100)),
                Ok(Reply::Failed { failure, detail }) => break Err(failure_error(failure, detail, cancel)),
                Ok(other) => break Ok(other),
                Err(_) => break Err(Error::HelperNonsense),
            },
            Ok(Line::TooBig) => break Err(Error::HelperNonsense),
            Ok(Line::End) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = guard.finish(Duration::from_secs(2));
                break Err(if cancel.is_cancelled() {
                    Error::Cancelled
                // the dynamic loader's exit code when libflatpak is not there
                } else if status.and_then(|s| s.code()) == Some(127) {
                    Error::FlatpakMissing
                } else {
                    Error::HelperDied(status.and_then(|s| s.code()))
                });
            }
        }
    };
    drop(stdin);
    guard.finish(Duration::from_secs(5));
    answer
}

fn failure_error(failure: Failure, detail: String, cancel: &gio::Cancellable) -> Error {
    if cancel.is_cancelled() {
        return Error::Cancelled;
    }
    match failure {
        Failure::Offline => Error::Offline,
        Failure::NoSpace => Error::NoSpace,
        Failure::NotAuthorized => Error::NotAuthorized,
        Failure::AlreadyInstalled => Error::AlreadyInstalled,
        Failure::NotInstalled => Error::NotInstalled,
        Failure::RemoteNotFound => Error::RemoteNotFound,
        Failure::RefNotFound => Error::RefNotFound,
        Failure::EndOfLife(reason) => Error::EndOfLife(reason),
        Failure::NeedsRemote(url) => Error::NeedsRemote(url),
        Failure::Untrusted => Error::Untrusted,
        Failure::PlanChanged => Error::PlanChanged,
        Failure::Cancelled => Error::Cancelled,
        Failure::NotFlathub => Error::NotFlathub,
        Failure::Other => Error::Other(detail),
    }
}
