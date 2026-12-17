//! Where the Atualizações page gets its Flatpak, its AppImages and its forges. A release build has
//! the real ones and nothing else. The tests' build (`test-server`, which koema-appimage refuses in a
//! release build) takes them from the places the test names and, where it names none, from places
//! that lead nowhere: it can never reach this machine's flatpak, kept AppImages (those are in
//! `XDG_DATA_HOME`, which the tests give a folder of their own), processes or the real forges.

use std::path::{Path, PathBuf};

use koema_appimage::{Client, Info, Store};
use koema_flatpak::Flatpak;

#[cfg(feature = "test-server")]
fn test_var(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name)
}

pub fn flatpak() -> Flatpak {
    #[cfg(feature = "test-server")]
    {
        // a script of the test that speaks the helper's protocol; without one there is no helper
        let helper = test_var("KOEMA_PAINEL_FLATPAK").map_or_else(|| "/nonexistent/koema-flatpak-ajudante".into(), PathBuf::from);
        Flatpak::with(helper, Vec::new(), gtk4::glib::home_dir().join(".var").join("app"))
    }
    #[cfg(not(feature = "test-server"))]
    Flatpak::new()
}

pub fn store() -> Store {
    Store::user()
}

pub fn client() -> Client {
    #[cfg(feature = "test-server")]
    {
        // the port of the test's own server, standing in for the three forges; else a port nobody listens on
        let port = test_var("KOEMA_PAINEL_REDE_LOCAL").and_then(|p| p.into_string().ok()).unwrap_or_else(|| "1".into());
        let site = |n: u8, api: &str| (format!("127.0.0.{n}:{port}"), format!("http://127.0.0.{n}:{port}/api/{api}"));
        let (github, gitlab, codeberg) = (site(1, "gh"), site(2, "gl"), site(3, "cb"));
        Client::local([(&github.0, &github.1), (&gitlab.0, &gitlab.1), (&codeberg.0, &codeberg.1)].map(|(host, api)| (host.as_str(), api.as_str())))
    }
    #[cfg(not(feature = "test-server"))]
    Client::new()
}

/// Where the processes are: `/proc`, or the test's own folder.
pub fn proc_dir() -> PathBuf {
    #[cfg(feature = "test-server")]
    return test_var("KOEMA_PAINEL_PROC").map_or_else(|| "/nonexistent/proc".into(), PathBuf::from);
    #[cfg(not(feature = "test-server"))]
    "/proc".into()
}

/// What a downloaded AppImage says of itself: read in the sandbox, or (in the tests, which have no
/// sandbox beside them) a harmless AppImage that says nothing.
pub fn read(file: &Path) -> Info {
    #[cfg(feature = "test-server")]
    {
        let _ = file;
        Info {
            name: "Tool".into(),
            comment: None,
            categories: Vec::new(),
            terminal: false,
            version: None,
            wm_class: None,
            icon: None,
            update_info: None,
            unread: None,
            icon_note: None,
        }
    }
    #[cfg(not(feature = "test-server"))]
    koema_appimage::read(file)
}

/// The AUR the Atualizações page asks: the real one; in the tests' build, the server named by
/// `KOEMA_PAINEL_AUR` (`host:port`), else a port nobody listens on.
pub fn aur() -> koema_aur::Aur {
    #[cfg(feature = "test-server")]
    {
        let host = test_var("KOEMA_PAINEL_AUR").and_then(|h| h.into_string().ok()).unwrap_or_else(|| "127.0.0.1:1".into());
        let client = koema_aur::Client::local([(host.as_str(), "http://127.0.0.1:1"); 3]);
        return koema_aur::Aur::with(client, format!("http://{host}"), gtk4::glib::user_data_dir(), gtk4::glib::user_cache_dir().join("koema").join("aur-work"));
    }
    #[cfg(not(feature = "test-server"))]
    koema_aur::Aur::new()
}

/// Pacman's database of the installed packages: its folders are `name-version-release`.
pub fn pacman_local() -> PathBuf {
    #[cfg(feature = "test-server")]
    return test_var("KOEMA_PAINEL_PACMAN").map_or_else(|| "/nonexistent/pacman".into(), PathBuf::from);
    #[cfg(not(feature = "test-server"))]
    "/var/lib/pacman/local".into()
}

/// The program that shows a package of the AUR: the Loja, or in the tests' build the test's own.
pub fn loja() -> String {
    #[cfg(feature = "test-server")]
    return test_var("KOEMA_PAINEL_LOJA").and_then(|p| p.into_string().ok()).unwrap_or_else(|| "/nonexistent/koema-loja".into());
    #[cfg(not(feature = "test-server"))]
    "koema-loja".into()
}
