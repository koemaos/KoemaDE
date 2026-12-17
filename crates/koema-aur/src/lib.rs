//! The AUR for the Loja, without an interface: search, the recipe, what is in it and what is
//! dangerous, what the person accepted, the dependencies, an isolated build, and the updates. The
//! pages of the Loja and of the Painel are built over this, and the installing is PackageKit's.
//!
//! The rules the whole crate keeps: a recipe is text until the person accepts it, and is never run
//! to be read; what is built is what the person saw (digest checked again inside the folder the
//! sandbox gets); the build never sees the person's folders; and an empty list of findings never
//! means a recipe is safe.

use std::path::PathBuf;

pub mod build;
pub mod deps;
pub mod error;
pub mod fetch;
pub mod marks;
pub mod recipe;
pub mod review;
pub mod rpc;
pub mod sandbox;
pub mod scan;
pub mod store;
pub mod updates;

pub use build::{Built, BuiltFile, Network, Options, Progress, Step};
pub use deps::{Choice, Installed, Needs};
pub use error::Error;
pub use koema_appimage::Client;
pub use recipe::{File, Recipe, SrcInfo};
pub use review::{Change, Review, Severity};
pub use scan::Finding;
pub use rpc::Package;
pub use store::{Accepted, Record};
pub use updates::{Update, UpdateKind};

/// The AUR and the folders this crate uses.
#[derive(Clone)]
pub struct Aur {
    pub(crate) client: Client,
    /// `https://aur.archlinux.org`
    pub(crate) site: String,
    /// `$XDG_DATA_HOME`: the accepted recipes live in `koema/aur/<base>/`.
    pub(crate) data_home: PathBuf,
    /// Private folders of the jobs (unpacking, building): `$XDG_CACHE_HOME/koema/aur-work`.
    pub(crate) work: PathBuf,
}

impl Aur {
    /// The real AUR and the person's own folders. Folders a crash left behind are deleted.
    pub fn new() -> Aur {
        Aur::with(
            Client::new(),
            "https://aur.archlinux.org".into(),
            glib::user_data_dir(),
            glib::user_cache_dir().join("koema").join("aur-work"),
        )
    }

    /// Any site (the tests' own server), data folder and work folder.
    pub fn with(client: Client, site: String, data_home: PathBuf, work: PathBuf) -> Aur {
        sandbox::clean_leftovers(&work);
        Aur { client, site, data_home, work }
    }
}

impl Default for Aur {
    fn default() -> Self {
        Aur::new()
    }
}

/// The start of a program that uses this crate: see `koema_appimage::bind_texts`, whose texts domain
/// (`koema-loja`) this crate's texts are in too.
pub use koema_appimage::bind_texts;
