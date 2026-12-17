//! The AppImages of the user, for the Loja and the Painel de Configurações: what a file says it is,
//! read without ever running it; the record of the installed ones; their menu entries; and where
//! their new versions come from. Neither program touches an AppImage but through here.

// The test door of `net::Client` (plain http, loopback) must not be in a release build.
#[cfg(all(feature = "test-server", not(debug_assertions)))]
compile_error!("the `test-server` feature is for tests only: it cannot go in a release build");

pub mod account;
pub mod answer;
pub mod confine;
pub mod desktop;
pub mod error;
pub mod forge;
pub mod icon;
pub mod launch;
pub mod net;
pub mod reader;
pub mod store;
pub mod update;

pub use confine::{Info, read, read_with};
pub use error::Error;
pub use forge::{Looked, Offer, Update, propose_origin, shown_version, version_numbers};
pub use net::{Client, own_site};
pub use store::{Data, Forge, Listed, Next, Origin, Placement, Previous, Provenance, Record, Removal, Store};
pub use update::Downloaded;

/// The start of a program of this crate: the locale from the environment, and the texts of the Loja
/// (`koema-loja`, the gettext domain `scripts/po.sh` puts this crate's texts in) looked up in `dir`.
///
/// # Safety
///
/// `setlocale` is not thread safe: call it first in `main`, before any thread exists.
pub unsafe fn bind_texts(dir: &str) {
    use gettextrs::{LocaleCategory, bind_textdomain_codeset, bindtextdomain, setlocale, textdomain};
    // SAFETY: the caller promised that no other thread exists.
    unsafe { setlocale(LocaleCategory::LcAll, "") };
    let _ = bindtextdomain("koema-loja", dir);
    let _ = bind_textdomain_codeset("koema-loja", "UTF-8");
    let _ = textdomain("koema-loja");
}
