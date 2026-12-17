//! The leitor de tela (Orca): started with the session, or with the login screen, while
//! `[accessibility] screen_reader` is on, ended when it is turned off, and started again when it
//! dies. As the Koema Shell's supervisor, it is a child of Koema Comp that the kernel ends with it.

use std::{
    ffi::OsString,
    os::unix::process::CommandExt,
    process::{Child, Command},
    time::{Duration, Instant},
};

use gettextrs::gettext;
use smithay::reexports::rustix::process::{
    Pid, Signal, getpid, getppid, kill_process, set_parent_process_death_signal,
};

use crate::shell::RestartPolicy;

/// How long the farewell is waited for before the reader is ended anyway.
const FAREWELL_WAIT: Duration = Duration::from_secs(6);

/// How long the reader is given, after SIGTERM, to clean up and leave before it is killed.
const TERM_WAIT: Duration = Duration::from_secs(1);

/// What starts and ends the reader, and when.
pub struct ScreenReader {
    program: OsString,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    /// A program that says (and waits for the speech to end) its arguments, run before the
    /// reader is ended: the reader's own voice stops with it, so the news that it is off is
    /// told by someone else.
    farewell: Option<(OsString, Vec<OsString>)>,
    policy: RestartPolicy,
    wanted: bool,
    start_at: Instant,
    child: Option<Child>,
    /// The farewell being spoken, and when the reader is ended whatever it does.
    ending: Option<(Child, Instant)>,
    /// The reader that was sent SIGTERM, and when it is killed if it is still there.
    terminating: Option<(Child, Instant)>,
    failures: Vec<Instant>,
    gave_up: bool,
}

impl ScreenReader {
    pub fn new(
        program: OsString,
        args: Vec<OsString>,
        env: Vec<(OsString, OsString)>,
        policy: RestartPolicy,
    ) -> Self {
        Self {
            program,
            args,
            env,
            farewell: None,
            policy,
            wanted: false,
            start_at: Instant::now(),
            child: None,
            ending: None,
            terminating: None,
            failures: Vec::new(),
            gave_up: false,
        }
    }

    pub fn with_farewell(mut self, program: OsString, args: Vec<OsString>) -> Self {
        self.farewell = Some((program, args));
        self
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// Turns the reader on or off. Off with `say_farewell` tells so aloud first, when there is
    /// a farewell program and the reader runs.
    pub fn set_wanted(&mut self, wanted: bool, now: Instant, say_farewell: bool) {
        if wanted == self.wanted {
            return;
        }
        self.wanted = wanted;
        if wanted {
            self.start_at = now;
            self.failures.clear();
            self.gave_up = false;
            // turned on again while the farewell is being said
            if let Some((mut farewell, _)) = self.ending.take() {
                let _ = farewell.kill();
                let _ = farewell.wait();
            }
        } else if self.child.is_some() && say_farewell {
            self.ending = self.farewell.as_ref().and_then(|(program, args)| {
                let mut command = Command::new(program);
                command.args(args).envs(self.env.iter().map(|(k, v)| (k, v)));
                crate::spawn::unblock_signals(&mut command)
                    .spawn()
                    .ok()
                    .map(|child| (child, now + FAREWELL_WAIT))
            });
            if self.ending.is_none() {
                self.end(now);
            }
        } else {
            self.end(now);
        }
    }

    /// Asks the reader to leave (SIGTERM, so that it can clean up); [`poll`](Self::poll) kills
    /// it if it is still there after [`TERM_WAIT`], and reaps it.
    fn end(&mut self, now: Instant) {
        if let Some(child) = self.child.take() {
            terminate(&child);
            self.terminating = Some((child, now + TERM_WAIT));
        }
    }

    /// Starts the reader when due, ends it when its farewell is said, and notices that it
    /// ended. Returns whether it was started now. `now` is passed in for the tests.
    pub fn poll(&mut self, now: Instant) -> bool {
        if let Some((farewell, deadline)) = &mut self.ending
            && (!matches!(farewell.try_wait(), Ok(None)) || now >= *deadline)
        {
            let _ = farewell.kill();
            let _ = farewell.wait();
            self.ending = None;
            self.end(now);
        }
        if let Some((child, deadline)) = &mut self.terminating
            && (!matches!(child.try_wait(), Ok(None)) || now >= *deadline)
        {
            // gone, or not leaving: killed, and reaped either way
            let _ = child.kill();
            let _ = child.wait();
            self.terminating = None;
        }
        if let Some(child) = &mut self.child {
            let reason = match child.try_wait() {
                Ok(None) => return false,
                Ok(Some(status)) => status.to_string(),
                Err(error) => error.to_string(),
            };
            self.child = None;
            if self.wanted {
                self.ended(now, reason);
            }
        }
        if !self.wanted
            || self.gave_up
            || self.child.is_some()
            || self.terminating.is_some()
            || now < self.start_at
        {
            return false;
        }
        match self.spawn() {
            Ok(child) => {
                self.child = Some(child);
                true
            }
            Err(error) => {
                self.ended(now, format!("{}: {error}", self.program.to_string_lossy()));
                false
            }
        }
    }

    fn ended(&mut self, now: Instant, reason: String) {
        let RestartPolicy {
            delay,
            max_failures,
            window,
        } = self.policy;
        self.failures.retain(|&t| now.duration_since(t) < window);
        self.failures.push(now);
        if self.failures.len() >= max_failures {
            self.gave_up = true;
            eprintln!(
                "{}",
                gettext(
                    "Koema Comp: o leitor de tela falhou {count} vezes em menos de {seconds} s e não \
                     será reiniciado de novo. Último motivo: {reason}"
                )
                .replace("{count}", &max_failures.to_string())
                .replace("{seconds}", &window.as_secs().to_string())
                .replace("{reason}", &reason)
            );
        } else {
            eprintln!(
                "{}",
                gettext("Koema Comp: o leitor de tela terminou ({reason}); reiniciando em {seconds} s")
                    .replace("{seconds}", &delay.as_secs_f32().to_string())
                    .replace("{reason}", &reason)
            );
            self.start_at = now + delay;
        }
    }

    /// Must run on Koema Comp's main thread: the kernel's parent-death signal fires when the
    /// thread that started the child ends.
    fn spawn(&self) -> std::io::Result<Child> {
        let mut command = Command::new(&self.program);
        command
            .args(&self.args)
            .envs(self.env.iter().map(|(k, v)| (k, v)));
        let koema_comp = getpid();
        // SAFETY: runs between fork and exec: async-signal-safe calls only, no allocation.
        unsafe {
            command.pre_exec(move || {
                set_parent_process_death_signal(Some(Signal::TERM))?;
                if getppid() != Some(koema_comp) {
                    return Err(std::io::Error::from_raw_os_error(3));
                }
                Ok(())
            });
        }
        crate::spawn::unblock_signals(&mut command).spawn()
    }
}

/// SIGTERM to `child`, which has not been waited for yet.
fn terminate(child: &Child) {
    if let Some(pid) = Pid::from_raw(child.id() as i32) {
        let _ = kill_process(pid, Signal::TERM);
    }
}

impl Drop for ScreenReader {
    /// Koema Comp is ending: end the reader too (given [`TERM_WAIT`] to leave) and reap it.
    fn drop(&mut self) {
        self.end(Instant::now());
        if let Some((mut farewell, _)) = self.ending.take() {
            let _ = farewell.kill();
            let _ = farewell.wait();
        }
        if let Some((mut child, deadline)) = self.terminating.take() {
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
