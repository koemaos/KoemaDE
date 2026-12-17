//! The Koema's own login screen, a greeter of greetd: Koema Comp in its login mode (`koema-comp --login
//! -c koema-login`) hosts it, whole on every monitor. It talks to greetd as `man 7 greetd-ipc`
//! says, shows what PAM asks and says in the Koema's words, and starts the Koema's session when
//! the login is done.

pub mod greetd;
pub mod pam;
pub mod theme;
pub mod ui;
