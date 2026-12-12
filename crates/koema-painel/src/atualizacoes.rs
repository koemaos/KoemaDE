//! The Atualizações page, in the Sistema group after Usuários: the system's updates, which are
//! PackageKit's (its `alpm` backend, on Arch). It has no option cards and no file: the model is
//! [`koema_shell::updates`], and the view of its own is `src/atualizacoes_view.rs`. What is of a
//! system service is read and changed in the service, nothing is written to `~/.config/koema/`
//! (ADR 0008).
//!
//! There is no choosing a package: the system is only updated whole, because a partial upgrade is
//! not supported on Arch (and the backend upgrades everything whatever it is given).

use gettextrs::gettext;

use crate::Page;

pub const ID: &str = "atualizacoes";

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "software-update-available-symbolic",
        name: gettext("Atualizações"),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}

/// The `pacman.conf` the page reads for the packages it holds back: `KOEMA_PACMAN_CONF` names
/// another (the tests' own), else the system's.
pub fn pacman_conf() -> std::path::PathBuf {
    std::env::var_os("KOEMA_PACMAN_CONF")
        .unwrap_or_else(|| koema_shell::updates::PACMAN_CONF.into())
        .into()
}
