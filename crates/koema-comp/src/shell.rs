//! Starts the Koema Shell with the session and starts it again when it ends.
//!
//! Each start hands the shell a fresh, already connected socket through `WAYLAND_SOCKET`. Its
//! server end is the only connection marked [`ClientState::is_koema_shell`], so Koema Comp knows
//! which client is the shell without trusting anything the client says, and a restarted shell
//! is recognised the same way.

use std::{
    ffi::OsString,
    os::{
        fd::{AsRawFd, BorrowedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Arc,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use smithay::reexports::{
    rustix::{
        io::{Errno, FdFlags, fcntl_setfd},
        process::{Signal, getpid, getppid, set_parent_process_death_signal},
    },
    wayland_server::{Client, DisplayHandle},
};

use crate::ClientState;

/// When a shell that ended is started again, and when Koema Comp stops trying.
#[derive(Debug, Clone, Copy)]
pub struct RestartPolicy {
    /// Wait between the shell ending and starting it again.
    pub delay: Duration,
    /// This many ends within `window` and Koema Comp gives up.
    pub max_failures: usize,
    pub window: Duration,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            delay: Duration::from_secs(1),
            max_failures: 5,
            window: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellStatus {
    /// Not running; it starts at the next poll after the restart delay.
    Starting,
    Running,
    /// It failed too often in a short time; this is the reason of the last failure.
    GaveUp(String),
}

pub struct ShellSupervisor {
    program: OsString,
    args: Vec<OsString>,
    policy: RestartPolicy,
    status: ShellStatus,
    start_at: Instant,
    child: Option<(Child, Client)>,
    /// When the shell ended, within the last `policy.window`.
    failures: Vec<Instant>,
}

impl ShellSupervisor {
    /// Starts nothing yet: the first [`poll`](Self::poll) starts `program`.
    pub fn new(program: OsString, args: Vec<OsString>, policy: RestartPolicy) -> Self {
        Self {
            program,
            args,
            policy,
            status: ShellStatus::Starting,
            start_at: Instant::now(),
            child: None,
            failures: Vec::new(),
        }
    }

    pub fn status(&self) -> &ShellStatus {
        &self.status
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|(child, _)| child.id())
    }

    /// The Wayland connection handed to the running shell.
    pub fn client(&self) -> Option<&Client> {
        self.child.as_ref().map(|(_, client)| client)
    }

    /// Notices that the shell ended and starts it when due. `now` is passed in so the tests
    /// control time.
    pub fn poll(&mut self, now: Instant, dh: &mut DisplayHandle) {
        if let Some((child, _)) = &mut self.child {
            let reason = match child.try_wait() {
                Ok(None) => return,
                Ok(Some(status)) => status.to_string(),
                Err(err) => err.to_string(),
            };
            self.child = None;
            self.ended(now, reason);
        }
        if self.status == ShellStatus::Starting && now >= self.start_at {
            match self.spawn(dh) {
                Ok(started) => {
                    self.child = Some(started);
                    self.status = ShellStatus::Running;
                }
                Err(err) => {
                    let reason = format!("{}: {err}", self.program.to_string_lossy());
                    self.ended(now, reason);
                }
            }
        }
    }

    /// The shell ended or could not start: start it again after the delay, or give up when
    /// this happened too often within the window.
    fn ended(&mut self, now: Instant, reason: String) {
        let RestartPolicy {
            delay,
            max_failures,
            window,
        } = self.policy;
        self.failures.retain(|&t| now.duration_since(t) < window);
        self.failures.push(now);
        if self.failures.len() >= max_failures {
            eprintln!(
                "{}",
                gettext(
                    "Koema Comp: o Koema Shell falhou {count} vezes em menos de {seconds} s e não \
                     será reiniciado de novo. Último motivo: {reason}"
                )
                .replace("{count}", &max_failures.to_string())
                .replace("{seconds}", &window.as_secs().to_string())
                .replace("{reason}", &reason)
            );
            self.status = ShellStatus::GaveUp(reason);
        } else {
            eprintln!(
                "{}",
                gettext("Koema Comp: o Koema Shell terminou ({reason}); reiniciando em {seconds} s")
                    .replace("{seconds}", &delay.as_secs_f32().to_string())
                    .replace("{reason}", &reason)
            );
            self.status = ShellStatus::Starting;
            self.start_at = now + delay;
        }
    }

    /// Must run on Koema Comp's main thread: the kernel's parent-death signal fires when the
    /// thread that started the child ends.
    fn spawn(&self, dh: &mut DisplayHandle) -> std::io::Result<(Child, Client)> {
        let (server_end, client_end) = UnixStream::pair()?;
        // if the start fails, `client_end` is dropped and this client disconnects by itself
        let client = dh
            .insert_client(
                server_end,
                Arc::new(ClientState {
                    is_koema_shell: true,
                    ..ClientState::default()
                }),
            )
            .map_err(std::io::Error::other)?;
        let fd = client_end.as_raw_fd();
        let koema_comp = getpid();
        let mut command = Command::new(&self.program);
        command.args(&self.args).env("WAYLAND_SOCKET", fd.to_string());
        // Runs in the child between fork and exec, so only async-signal-safe calls and no
        // allocation. The fd stays close-on-exec in Koema Comp, so no other child (such as the
        // `-c` app) can inherit it.
        unsafe {
            command.pre_exec(move || {
                fcntl_setfd(BorrowedFd::borrow_raw(fd), FdFlags::empty())?;
                // the kernel ends the shell even if Koema Comp dies without cleaning up
                set_parent_process_death_signal(Some(Signal::TERM))?;
                if getppid() != Some(koema_comp) {
                    // Koema Comp ended during the start
                    return Err(Errno::SRCH.into());
                }
                Ok(())
            });
        }
        let child = crate::spawn::unblock_signals(&mut command).spawn()?;
        Ok((child, client))
    }
}

impl Drop for ShellSupervisor {
    /// Koema Comp is ending: end the shell too and reap it.
    fn drop(&mut self) {
        if let Some((child, _)) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The `koema-shell` next to Koema Comp's own executable `exe` (as after `cargo build` or when
/// installed side by side). `PATH` is never searched: an unrelated program with that name
/// would get the shell's privileged connection.
pub fn find_shell(exe: &Path) -> Option<PathBuf> {
    Some(exe.with_file_name("koema-shell")).filter(|sibling| sibling.is_file())
}

/// Where the Arch package puts the screen-sharing portal: the one other program Koema Comp lets
/// capture the screen, after the user chooses a monitor in a Koema window.
pub const SCREENCAST_PORTAL: &str = "/usr/lib/xdg-desktop-portal-wlr";

/// Whether the process `pid` runs the executable at `portal` (see [`SCREENCAST_PORTAL`]; a
/// parameter so that a test can point it elsewhere). As [`runs_painel`], this keeps the other
/// programs out, not one of the same user posing as it.
pub fn runs_screencast_portal(pid: i32, portal: &Path) -> bool {
    let portal = std::fs::canonicalize(portal).ok();
    let running = std::fs::read_link(format!("/proc/{pid}/exe"));
    matches!((portal, running), (Some(portal), Ok(running)) if portal == running)
}

/// Whether the process `pid` runs the Painel de Configurações beside `koema-comp`, Koema Comp's own
/// executable, found as [`find_shell`] finds the shell: the other program Koema Comp trusts
/// (ADR 0001). A program of the same user could still pose as it; this keeps the others out.
pub fn runs_painel(pid: i32, koema_comp: &Path) -> bool {
    let painel = Some(koema_comp.with_file_name("koema-painel"))
        .filter(|sibling| sibling.is_file())
        .and_then(|sibling| std::fs::canonicalize(sibling).ok());
    let running = std::fs::read_link(format!("/proc/{pid}/exe"));
    matches!((painel, running), (Some(painel), Ok(running)) if painel == running)
}
