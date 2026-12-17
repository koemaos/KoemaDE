//! "Koema Comp sem tela" for the supervision of the Koema Shell: the compositor state runs in the
//! test thread with no display or GPU, and short-lived stand-in commands (`sleep`, `sh`) play
//! the shell, so no GTK process is ever started. Time is passed in by hand: only the stand-ins'
//! own start and exit take real time.

mod common;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use koema_comp::{
    ClientState,
    shell::{RestartPolicy, ShellStatus, ShellSupervisor, find_shell},
};
use smithay::reexports::rustix::process::{Pid, Signal, WaitOptions, kill_process, waitpid};

use common::Headless;

const POLICY: RestartPolicy = RestartPolicy {
    delay: Duration::from_secs(1),
    max_failures: 3,
    window: Duration::from_secs(30),
};

impl Headless {
    /// Polls `shell` at the fixed instant `now`, dispatching clients between polls, until
    /// `done` holds; only the stand-in process takes real time, for at most two seconds.
    fn poll_until(
        &mut self,
        shell: &mut ShellSupervisor,
        now: Instant,
        mut done: impl FnMut(&ShellSupervisor) -> bool,
    ) {
        for _ in 0..200 {
            shell.poll(now, &mut self.state.display_handle);
            self.dispatch();
            if done(shell) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("condition not reached; status {:?}", shell.status());
    }
}

fn supervisor(program: &str, args: &[&str], policy: RestartPolicy) -> ShellSupervisor {
    ShellSupervisor::new(program.into(), args.iter().map(OsString::from).collect(), policy)
}

fn is_koema_shell(koema_comp: &Headless, shell: &ShellSupervisor) -> bool {
    let client = shell.client().expect("the shell has a Wayland connection");
    client.get_credentials(&koema_comp.state.display_handle).is_ok()
        && client.get_data::<ClientState>().unwrap().is_koema_shell
}

#[test]
fn a_killed_shell_is_started_again_and_its_new_connection_is_the_koema_shell() {
    let mut koema_comp = Headless::new();
    let mut shell = supervisor("sleep", &["30"], POLICY);
    let t0 = Instant::now();

    shell.poll(t0, &mut koema_comp.state.display_handle);
    koema_comp.dispatch();
    let first = shell.pid().expect("the shell was started");
    assert_eq!(shell.status(), &ShellStatus::Running);
    assert!(
        is_koema_shell(&koema_comp, &shell),
        "the shell keeps the connection it was handed and is identified by it"
    );

    kill_process(Pid::from_raw(first as i32).unwrap(), Signal::KILL).unwrap();
    koema_comp.poll_until(&mut shell, t0, |s| s.status() == &ShellStatus::Starting);
    assert!(shell.client().is_none(), "the old connection is gone");

    shell.poll(t0 + POLICY.delay, &mut koema_comp.state.display_handle);
    koema_comp.dispatch();
    let second = shell.pid().expect("the shell was started again");
    assert_ne!(first, second);
    assert_eq!(shell.status(), &ShellStatus::Running);
    assert!(
        is_koema_shell(&koema_comp, &shell),
        "the restarted shell is identified as the Koema Shell too"
    );
}

#[test]
fn stopping_koema_comp_ends_the_shell_and_leaves_no_process_behind() {
    let mut koema_comp = Headless::new();
    let mut shell = supervisor("sleep", &["30"], POLICY);
    shell.poll(Instant::now(), &mut koema_comp.state.display_handle);
    let pid = shell.pid().expect("the shell was started");

    drop(shell); // what happens to it when Koema Comp's event loop ends

    // reaped, not a zombie: the pid no longer exists
    assert!(!PathBuf::from(format!("/proc/{pid}")).exists());
}

#[test]
fn a_shell_whose_koema_comp_dies_without_cleaning_up_is_ended_by_the_kernel() {
    let koema_comp = Headless::new();
    let mut dh = koema_comp.state.display_handle.clone();
    // The parent-death signal follows the thread that started the shell, so a thread that
    // ends without dropping the supervisor plays a Koema Comp killed with SIGKILL.
    let pid = thread::spawn(move || {
        let mut shell = supervisor("sleep", &["30"], POLICY);
        shell.poll(Instant::now(), &mut dh);
        let pid = shell.pid().expect("the shell was started");
        std::mem::forget(shell);
        pid
    })
    .join()
    .unwrap();

    let pid = Pid::from_raw(pid as i32).unwrap();
    let (_, status) = waitpid(Some(pid), WaitOptions::empty()).unwrap().unwrap();
    assert_eq!(status.terminating_signal(), Some(Signal::TERM.as_raw()));
}

#[test]
fn the_shell_next_to_koema_comp_is_used_and_path_is_never_searched() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("installed");
    std::fs::create_dir_all(&dir).unwrap();
    let koema_comp = dir.join("koema-comp");
    let _ = std::fs::remove_file(dir.join("koema-shell"));

    // an unrelated `koema-shell` in PATH must never get the shell's privileged connection
    assert_eq!(
        find_shell(&koema_comp),
        None,
        "no shell next to Koema Comp: none at all"
    );

    std::fs::write(dir.join("koema-shell"), "").unwrap();
    assert_eq!(find_shell(&koema_comp), Some(dir.join("koema-shell")));
}

/// A file in the test scratch dir, emptied.
fn scratch_file(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("shell-{name}"));
    let _ = std::fs::remove_file(&path);
    path
}

fn starts(record: &Path) -> usize {
    std::fs::read_to_string(record).map_or(0, |s| s.lines().count())
}

/// A stand-in shell that notes each start in `record`, then fails at once with status 3.
fn failing_shell(record: &Path, policy: RestartPolicy) -> ShellSupervisor {
    let record = record.to_str().unwrap();
    supervisor("sh", &["-c", "echo started >> \"$0\"; exit 3", record], policy)
}

#[test]
fn a_shell_failing_repeatedly_in_a_short_time_is_given_up_with_the_reason() {
    let mut koema_comp = Headless::new();
    let record = scratch_file("quick-failures");
    let mut shell = failing_shell(&record, POLICY);
    let t0 = Instant::now();

    for attempt in 0..POLICY.max_failures as u32 {
        let now = t0 + POLICY.delay * attempt; // each start comes right after the delay
        koema_comp.poll_until(&mut shell, now, |s| s.status() != &ShellStatus::Running);
    }

    let ShellStatus::GaveUp(reason) = shell.status().clone() else {
        panic!("expected to give up, got {:?}", shell.status());
    };
    assert!(reason.contains("exit status: 3"), "reason: {reason}");
    shell.poll(
        t0 + Duration::from_secs(3600),
        &mut koema_comp.state.display_handle,
    );
    assert_eq!(shell.status(), &ShellStatus::GaveUp(reason));
    assert_eq!(starts(&record), POLICY.max_failures, "no start after giving up");
}

#[test]
fn a_shell_failing_now_and_then_keeps_being_started() {
    let mut koema_comp = Headless::new();
    let record = scratch_file("spread-failures");
    let mut shell = failing_shell(&record, POLICY);
    let t0 = Instant::now();

    let attempts = POLICY.max_failures as u32 * 2;
    for attempt in 0..attempts {
        let now = t0 + POLICY.window * attempt; // one failure per window
        koema_comp.poll_until(&mut shell, now, |s| s.status() != &ShellStatus::Running);
        assert_eq!(shell.status(), &ShellStatus::Starting);
    }
    assert_eq!(starts(&record), attempts as usize);
}

#[test]
fn a_shell_that_cannot_be_found_is_given_up_with_its_path_in_the_reason() {
    let mut koema_comp = Headless::new();
    let mut shell = supervisor("/nonexistent/koema-shell", &[], POLICY);
    let t0 = Instant::now();

    for attempt in 0..POLICY.max_failures as u32 {
        shell.poll(t0 + POLICY.delay * attempt, &mut koema_comp.state.display_handle);
    }

    let ShellStatus::GaveUp(reason) = shell.status() else {
        panic!("expected to give up, got {:?}", shell.status());
    };
    assert!(reason.contains("/nonexistent/koema-shell"), "reason: {reason}");
}
