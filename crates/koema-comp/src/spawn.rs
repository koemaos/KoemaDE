//! Starting other programs from Koema Comp.

use std::{
    os::unix::process::CommandExt,
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

/// Makes `command` start with no signal blocked. Koema Comp blocks SIGTERM, SIGINT and SIGHUP to
/// read them from its event loop, and a child inherits the block: without this the Koema Shell
/// and every app started by Koema Comp could not be ended by `kill`, nor by Ctrl + C.
pub fn unblock_signals(command: &mut Command) -> &mut Command {
    // SAFETY: runs between fork and exec; both calls are async-signal-safe and allocate nothing
    unsafe {
        command.pre_exec(|| {
            let mut none = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            if libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut()) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    }
}

/// The signals Koema Comp blocks to read them from its event loop.
const SIGNALS: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// Runs `start` with Koema Comp's signals unblocked on this thread, so a program it starts does
/// not inherit the block: for one started by a library, out of reach of [`unblock_signals`], as
/// XWayland by Smithay. One that arrives meanwhile is held by a handler and raised again once
/// blocked, so the event loop still reads it.
pub fn with_signals_unblocked<T>(start: impl FnOnce() -> T) -> T {
    static ARRIVED: AtomicU64 = AtomicU64::new(0);
    // one at a time: a second one would take the first one's handler for the previous one
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    extern "C" fn hold(signal: libc::c_int) {
        ARRIVED.fetch_or(1 << signal, Ordering::SeqCst);
    }
    let _one = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // SAFETY: plain libc calls on values on this stack; the handler only touches an atomic, and
    // exec puts the default action back in the child
    unsafe {
        let mut signals = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = hold as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::sigemptyset(&mut action.sa_mask);
        let mut previous: [libc::sigaction; 3] = std::mem::zeroed();
        for (&signal, previous) in SIGNALS.iter().zip(&mut previous) {
            libc::sigaddset(&mut signals, signal);
            libc::sigaction(signal, &action, previous);
        }
        let mut mask = std::mem::zeroed();
        libc::pthread_sigmask(libc::SIG_UNBLOCK, &signals, &mut mask);
        let started = start();
        libc::pthread_sigmask(libc::SIG_SETMASK, &mask, std::ptr::null_mut());
        for (&signal, previous) in SIGNALS.iter().zip(&previous) {
            libc::sigaction(signal, previous, std::ptr::null_mut());
        }
        let arrived = ARRIVED.swap(0, Ordering::SeqCst);
        for signal in SIGNALS.into_iter().filter(|signal| arrived & 1 << signal != 0) {
            // to this thread, which blocks it again: pending for the event loop
            libc::raise(signal);
        }
        started
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    #[test]
    fn a_signal_that_arrives_while_unblocked_is_pending_again_once_blocked() {
        unsafe {
            let mut hup = std::mem::zeroed();
            libc::sigemptyset(&mut hup);
            libc::sigaddset(&mut hup, libc::SIGHUP);
            libc::pthread_sigmask(libc::SIG_BLOCK, &hup, std::ptr::null_mut());
            with_signals_unblocked(|| libc::raise(libc::SIGHUP));
            let none = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            assert_eq!(
                libc::sigtimedwait(&hup, std::ptr::null_mut(), &none),
                libc::SIGHUP,
                "pending, for the event loop to read"
            );
        }
    }

    #[test]
    fn a_program_started_while_sigterm_is_blocked_can_still_be_ended_by_it() {
        // as Koema Comp's main thread does; a test runs on its own thread, so nothing else is hit
        unsafe {
            let mut term = std::mem::zeroed();
            libc::sigemptyset(&mut term);
            libc::sigaddset(&mut term, libc::SIGTERM);
            libc::pthread_sigmask(libc::SIG_BLOCK, &term, std::ptr::null_mut());
        }
        let ended = |command: &mut Command| command.args(["-c", "kill -TERM $$; exit 7"]).status().unwrap();
        assert_eq!(
            ended(&mut Command::new("sh")).code(),
            Some(7),
            "the block is inherited"
        );
        assert_eq!(
            ended(unblock_signals(&mut Command::new("sh"))).signal(),
            Some(libc::SIGTERM)
        );
    }
}
