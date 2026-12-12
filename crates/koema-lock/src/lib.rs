//! The Koema's own lock screen. `ui::run` takes the [`authenticator::Authenticator`] it checks
//! the password with: the shipped binary hands it [`pam::Pam`], and the tests' fake lives in
//! test code (`examples/fake_lock.rs`), never behind a flag or a variable of the binary.

pub mod authenticator;
pub mod pam;
pub mod ui;
