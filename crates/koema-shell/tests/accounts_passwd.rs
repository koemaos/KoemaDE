//! The password change's driver against a fake `passwd` (`fake_passwd`), never the real one: the
//! pseudo-terminal, the questions answered from what is said, each result, the program ended and
//! reaped when it asks again or hangs. The fake runs in a folder of Cargo's test directory.

#[allow(dead_code)]
mod fake_passwd;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use fake_passwd::{CURRENT, changed_to, gone, install};
use koema_shell::accounts::passwd::{Outcome, change};

const TIMEOUT: Duration = Duration::from_secs(10);

fn fake(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("passwd-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    install(&dir)
}

fn run(program: &Path, current: &str, new: &str, retype: &str, timeout: Duration) -> Outcome {
    change(
        program.as_os_str(),
        current.to_owned(),
        new.to_owned(),
        retype.to_owned(),
        timeout,
    )
}

#[test]
fn the_right_current_password_and_a_matching_new_one_change_it() {
    let program = fake("success");
    assert_eq!(
        run(&program, CURRENT, "novasenha", "novasenha", TIMEOUT),
        Outcome::Changed
    );
    assert_eq!(
        changed_to(&program).as_deref(),
        Some("novasenha"),
        "exactly what was given"
    );
    assert!(gone(&program));
}

#[test]
fn a_wrong_current_password_is_said() {
    let program = fake("wrong");
    assert_eq!(
        run(&program, "errada", "novasenha", "novasenha", TIMEOUT),
        Outcome::WrongCurrent
    );
    assert_eq!(changed_to(&program), None);
    assert!(gone(&program));
}

#[test]
fn a_confirmation_that_differs_is_said() {
    let program = fake("mismatch");
    assert_eq!(
        run(&program, CURRENT, "novasenha", "outrasenha", TIMEOUT),
        Outcome::Mismatch
    );
    assert_eq!(changed_to(&program), None);
    assert!(gone(&program));
}

#[test]
fn the_same_password_is_said_and_passwd_is_ended_when_it_asks_again() {
    let program = fake("same");
    let started = Instant::now();
    assert_eq!(
        run(&program, CURRENT, CURRENT, CURRENT, TIMEOUT),
        Outcome::Unchanged
    );
    assert!(started.elapsed() < TIMEOUT, "ended at once, not by the timeout");
    assert!(gone(&program), "killed and reaped");
}

#[test]
fn a_weak_password_says_why_in_the_systems_words() {
    let program = fake("weak");
    assert_eq!(
        run(&program, CURRENT, "fraca", "fraca", TIMEOUT),
        Outcome::Weak("The password is shorter than 8 characters".to_owned())
    );
    assert!(gone(&program));
}

#[test]
fn what_passwd_says_that_nobody_foresaw_is_a_plain_failure_with_its_last_line() {
    let program = fake("unknown");
    assert_eq!(
        run(&program, CURRENT, "estranha", "estranha", TIMEOUT),
        Outcome::Failed("something nobody foresaw".to_owned())
    );
    assert!(gone(&program));
}

#[test]
fn a_passwd_that_hangs_is_ended_by_the_timeout() {
    let program = fake("hangs");
    let started = Instant::now();
    assert_eq!(
        run(&program, CURRENT, "dorme", "dorme", Duration::from_secs(1)),
        Outcome::TimedOut
    );
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "{:?}",
        started.elapsed()
    );
    assert!(gone(&program), "killed and reaped");
}

#[test]
fn a_program_that_is_not_there_is_not_run() {
    let missing = Path::new(env!("CARGO_TARGET_TMPDIR")).join("passwd-missing/passwd");
    assert_eq!(run(&missing, CURRENT, "a", "a", TIMEOUT), Outcome::NotRun);
}
