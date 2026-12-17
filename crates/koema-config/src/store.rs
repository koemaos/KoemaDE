//! `store.toml`: what the Loja do KoemaOS is set to. Every key is off when the file is missing,
//! empty or lacks it.
//!
//! ```toml
//! [sources]
//! flatpak = false    # offer the apps of Flathub
//! appimage = false   # offer AppImages
//! aur = false        # offer the packages of the AUR
//!
//! [appimages]
//! update_in_painel = false   # the Painel de Configurações updates the AppImages too
//! ```
//!
//! The Loja writes one key at a time, and only a key that is on: a key put back to off is taken
//! out of the file. What the file already holds (comments, order, unknown keys) is kept.

use std::path::Path;

use toml_edit::value;

use crate::{FileError, Key, Model, koema_comp::boolean, set};

/// What `store.toml` says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Store {
    pub flatpak: bool,
    pub appimage: bool,
    pub aur: bool,
    pub appimages_update_in_painel: bool,
}

/// The four switches of the file, for [`save`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Flatpak,
    Appimage,
    Aur,
    AppimagesUpdateInPainel,
}

impl Switch {
    fn path(self) -> &'static [&'static str] {
        match self {
            Self::Flatpak => &["sources", "flatpak"],
            Self::Appimage => &["sources", "appimage"],
            Self::Aur => &["sources", "aur"],
            Self::AppimagesUpdateInPainel => &["appimages", "update_in_painel"],
        }
    }
}

impl Store {
    /// The file's name in the configuration directory.
    pub const FILE_NAME: &'static str = "store.toml";

    /// Whether `switch` is on.
    pub fn get(&self, switch: Switch) -> bool {
        match switch {
            Switch::Flatpak => self.flatpak,
            Switch::Appimage => self.appimage,
            Switch::Aur => self.aur,
            Switch::AppimagesUpdateInPainel => self.appimages_update_in_painel,
        }
    }
}

/// Puts `switch` at `on` in `file`, touching no other key; off takes the key out.
pub fn save(file: &Path, switch: Switch, on: bool) -> Result<(), FileError> {
    set(file, switch.path(), on.then(|| value(true)))
}

impl Model for Store {
    const FILE: &'static str = Self::FILE_NAME;
    const KEYS: &'static [Key<Self>] = &[
        Key {
            path: &["sources", "flatpak"],
            description: "Se a Loja oferece os aplicativos do Flathub (desligado sem a chave).",
            get: |c| value(c.flatpak),
            set: |c, item| {
                c.flatpak = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["sources", "appimage"],
            description: "Se a Loja oferece AppImages (desligado sem a chave).",
            get: |c| value(c.appimage),
            set: |c, item| {
                c.appimage = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["sources", "aur"],
            description: "Se a Loja oferece os pacotes do AUR, que ninguém revisou (desligado sem a chave).",
            get: |c| value(c.aur),
            set: |c, item| {
                c.aur = boolean(item)?;
                Ok(())
            },
        },
        Key {
            path: &["appimages", "update_in_painel"],
            description: "Se o Painel de Configurações também atualiza os AppImages (desligado sem a chave).",
            get: |c| value(c.appimages_update_in_painel),
            set: |c, item| {
                c.appimages_update_in_painel = boolean(item)?;
                Ok(())
            },
        },
    ];
}
