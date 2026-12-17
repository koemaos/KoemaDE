//! Starts the lock screen (`koema-lock`) when the session is to be locked: by the shortcut, the
//! Koema Shell's button, logind's `Lock`, the idle time and the sleep. Nobody else can lock the
//! session: Koema Comp hands the lock screen a connection it made itself (`WAYLAND_SOCKET`) and
//! marks it [`ClientState::is_locker`], and only that connection is offered `ext-session-lock`.
//! A lock screen that died leaves the session locked; the next request starts another.

use std::{
    ffi::OsString,
    os::{
        fd::{AsRawFd, BorrowedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Arc,
};

use gettextrs::gettext;
use smithay::reexports::{
    rustix::{
        io::{Errno, FdFlags, fcntl_setfd},
        process::{Signal, getpid, getppid, set_parent_process_death_signal},
    },
    wayland_server::DisplayHandle,
    wayland_server::Resource,
};

use crate::{ClientState, State};

#[derive(Default)]
pub(crate) struct Locker {
    program: Option<PathBuf>,
    child: Option<Child>,
}

impl Drop for Locker {
    /// Koema Comp is ending: so is the lock screen.
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Where the PAM service of `koema-lock` is configured (as `koema-lock` itself looks).
pub const PAM_FILES: [&str; 2] = ["/etc/pam.d/koema-lock", "/usr/lib/pam.d/koema-lock"];

/// The `koema-lock` next to Koema Comp's own executable `exe`, else the first in `path`. Whatever
/// is found is safe to start: it gets the lock because Koema Comp starts it, not by its name. But
/// none is found unless one of `pam_files` exists: a lock screen that cannot check a password
/// (PAM falls back to denying everything) would lock the session for good.
pub fn find_locker(exe: &Path, path: Option<OsString>, pam_files: &[&Path]) -> Option<PathBuf> {
    if !pam_files.iter().any(|file| file.is_file()) {
        return None;
    }
    let beside = exe.with_file_name("koema-lock");
    if beside.is_file() {
        return Some(beside);
    }
    std::env::split_paths(&path?)
        .map(|dir| dir.join("koema-lock"))
        .find(|candidate| candidate.is_file())
}

impl State {
    /// Names the program that is the lock screen, or takes it back. With none, the shortcut and
    /// the Koema Shell's button lock nothing (see [`can_lock`](Self::can_lock)). A test names
    /// `fake_lock` here, and a window of another session names nothing.
    pub fn set_locker(&mut self, program: Option<PathBuf>) {
        self.lock.locker.program = program;
    }

    /// Whether a lock asked for will be answered.
    pub fn can_lock(&self) -> bool {
        self.lock.ask.is_some() || self.lock.locker.program.is_some()
    }

    /// The process of the lock screen Koema Comp started, until it is reaped (see
    /// [`tick_session`](Self::tick_session)).
    pub fn locker_pid(&self) -> Option<u32> {
        self.lock.locker.child.as_ref().map(Child::id)
    }

    /// Notices that the lock screen ended, and reaps it.
    pub(crate) fn reap_locker(&mut self) {
        let locker = &mut self.lock.locker;
        let ended = locker
            .child
            .as_mut()
            .is_some_and(|child| child.try_wait().is_ok_and(|status| status.is_some()));
        if ended {
            locker.child = None;
        }
    }

    /// The lock is asked for: the lock screen is started, unless one lives or is starting.
    pub(crate) fn ask_for_lock(&mut self) {
        if let Some(ask) = &mut self.lock.ask {
            return ask();
        }
        let Some(program) = self.lock.locker.program.clone() else {
            return;
        };
        self.reap_locker();
        let alive = self.lock.object.as_ref().is_some_and(|held| held.is_alive());
        if self.lock.locker.child.is_some() || alive {
            return;
        }
        match spawn(&program, &mut self.display_handle) {
            Ok(child) => self.lock.locker.child = Some(child),
            Err(error) => eprintln!(
                "{}",
                gettext("Koema Comp: não foi possível iniciar a tela de bloqueio {program}: {error}")
                    .replace("{program}", &program.to_string_lossy())
                    .replace("{error}", &error.to_string())
            ),
        }
    }
}

/// Must run on Koema Comp's main thread: the kernel's parent-death signal fires when the thread
/// that started the child ends.
fn spawn(program: &Path, dh: &mut DisplayHandle) -> std::io::Result<Child> {
    let (server_end, client_end) = UnixStream::pair()?;
    // if the start fails, `client_end` is dropped and this client disconnects by itself
    dh.insert_client(
        server_end,
        Arc::new(ClientState {
            is_locker: true,
            ..ClientState::default()
        }),
    )
    .map_err(std::io::Error::other)?;
    let fd = client_end.as_raw_fd();
    let koema_comp = getpid();
    let mut command = Command::new(program);
    command
        .env("WAYLAND_SOCKET", fd.to_string())
        .env_remove("WAYLAND_DISPLAY");
    // Between fork and exec: only async-signal-safe calls. The fd stays close-on-exec in
    // Koema Comp, so no other child can inherit it.
    unsafe {
        command.pre_exec(move || {
            fcntl_setfd(BorrowedFd::borrow_raw(fd), FdFlags::empty())?;
            set_parent_process_death_signal(Some(Signal::TERM))?;
            if getppid() != Some(koema_comp) {
                return Err(Errno::SRCH.into());
            }
            Ok(())
        });
    }
    crate::spawn::unblock_signals(&mut command).spawn()
}
