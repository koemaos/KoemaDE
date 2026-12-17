//! The Aplicativos padrão page, in the Sistema group: the app that opens each kind of thing (the
//! browser, the e-mail, the files, ...). It has no option cards; the view of its own is
//! `src/aplicativos_view.rs`, and what it shows is made here.
//!
//! The choice goes to `$XDG_CONFIG_HOME/mimeapps.list` (`[Default Applications]`, the rest of the
//! file kept as it is), which `xdg-open`, the portal and the file manager read. The apps and the
//! files are read directly, not through gio's `AppInfo::all_for_type` and
//! `set_as_default_for_type`: GLib reads `XDG_DATA_DIRS`, `XDG_CONFIG_HOME` and the apps'
//! `mimeinfo.cache` once per process, so a test could not give each case a folder of its own.
//! gio only parses each app file ([`gio_unix::DesktopAppInfo::from_filename`]).
//!
//! Two kinds are not only the file's. There is no MIME type for the terminal: it is the
//! `[shortcuts] terminal` of `koema-comp.toml`, the same option the Atalhos page shows. The browser
//! the shortcut opens is the system's, unless the `[shortcuts] browser` of an older
//! `koema-comp.toml` names one: it is still shown as the choice until a browser is chosen here, which
//! writes the file and takes that key out, so there is one choice, not two.

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};
use koema_config::{Model, koema_comp::KoemaComp, toml_edit::value};

use crate::{App, Page};

pub const ID: &str = "aplicativos";

/// The kinds, in the page's order: id, icon, and the MIME types or URL schemes each stands for,
/// the first being the one that says which apps are candidates. The terminal has none.
pub const KINDS: [(&str, &str, &[&str]); 9] = [
    (
        "navegador",
        "web-browser-symbolic",
        &["x-scheme-handler/https", "x-scheme-handler/http", "text/html"],
    ),
    ("email", "mail-unread-symbolic", &["x-scheme-handler/mailto"]),
    ("arquivos", "system-file-manager-symbolic", &["inode/directory"]),
    ("texto", "text-x-generic-symbolic", &["text/plain"]),
    (
        "imagens",
        "image-x-generic-symbolic",
        &["image/png", "image/jpeg", "image/gif", "image/webp"],
    ),
    (
        "video",
        "video-x-generic-symbolic",
        &["video/mp4", "video/x-matroska", "video/webm"],
    ),
    (
        "musica",
        "audio-x-generic-symbolic",
        &["audio/mpeg", "audio/flac", "audio/ogg"],
    ),
    ("pdf", "x-office-document-symbolic", &["application/pdf"]),
    ("terminal", "utilities-terminal-symbolic", &[]),
];

fn kind_name(kind: &str) -> String {
    match kind {
        "navegador" => gettext("Navegador"),
        "email" => gettext("E-mail"),
        "arquivos" => gettext("Arquivos"),
        "texto" => gettext("Texto"),
        "imagens" => gettext("Imagens"),
        "video" => gettext("Vídeo"),
        "musica" => gettext("Música"),
        "pdf" => gettext("PDF"),
        _ => gettext("Terminal"),
    }
}

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "preferences-desktop-apps-symbolic",
        name: gettext("Aplicativos padrão"),
        about: gettext("Qual aplicativo abre cada tipo de coisa: navegador, e-mail, arquivos e mais."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}

/// The folders the files are read from and written to, as the XDG specifications name them.
#[derive(Debug, Clone)]
pub struct Env {
    pub config_home: PathBuf,
    pub config_dirs: Vec<PathBuf>,
    pub data_home: PathBuf,
    pub data_dirs: Vec<PathBuf>,
}

impl Env {
    /// From `XDG_CONFIG_HOME`, `XDG_CONFIG_DIRS`, `XDG_DATA_HOME` and `XDG_DATA_DIRS`.
    pub fn from_env() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let one = |name: &str, under_home: &str| match std::env::var_os(name) {
            Some(path) if !path.is_empty() => PathBuf::from(path),
            _ => home.join(under_home),
        };
        let many = |name: &str, default: &str| -> Vec<PathBuf> {
            let text = std::env::var(name).ok().filter(|text| !text.is_empty());
            std::env::split_paths(text.as_deref().unwrap_or(default)).collect()
        };
        Self {
            config_home: one("XDG_CONFIG_HOME", ".config"),
            config_dirs: many("XDG_CONFIG_DIRS", "/etc/xdg"),
            data_home: one("XDG_DATA_HOME", ".local/share"),
            data_dirs: many("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
        }
    }

    /// The user's `mimeapps.list`.
    pub fn user_list(&self) -> PathBuf {
        self.config_home.join("mimeapps.list")
    }

    /// The files that name defaults, the user's first, as the MIME applications specification
    /// orders them.
    fn lists(&self) -> Vec<PathBuf> {
        let mut lists = vec![self.user_list()];
        lists.extend(self.config_dirs.iter().map(|dir| dir.join("mimeapps.list")));
        let data = std::iter::once(&self.data_home).chain(&self.data_dirs);
        lists.extend(data.map(|dir| dir.join("applications/mimeapps.list")));
        lists
    }
}

/// An installed app: its app file id, what it shows, what it opens, and whether it is a terminal.
struct Installed {
    app: App,
    types: Vec<String>,
    terminal: bool,
}

/// The apps of `applications/` in the data folders, by id, the first folder's winning, the ones
/// that are hidden left out.
fn installed(env: &Env) -> Vec<Installed> {
    let mut found: Vec<Installed> = Vec::new();
    for dir in std::iter::once(&env.data_home).chain(&env.data_dirs) {
        let Ok(entries) = std::fs::read_dir(dir.join("applications")) else {
            continue;
        };
        for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
            let id = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if !id.ends_with(".desktop") || found.iter().any(|one| one.app.id == id) {
                continue;
            }
            let Some(file) = gio_unix::DesktopAppInfo::from_filename(&path) else {
                continue;
            };
            if !file.should_show() {
                continue;
            }
            found.push(Installed {
                app: crate::App {
                    id: id.to_owned(),
                    name: file.display_name().into(),
                    icon: file
                        .icon()
                        .and_then(|icon| gio::prelude::IconExt::to_string(&icon))
                        .map(String::from),
                },
                types: file
                    .supported_types()
                    .iter()
                    .map(|kind| kind.to_string())
                    .collect(),
                terminal: file
                    .categories()
                    .is_some_and(|c| c.split(';').any(|c| c == "TerminalEmulator")),
            });
        }
    }
    found.sort_by_cached_key(|one| (koema_config::fold(&one.app.name), one.app.id.clone()));
    found
}

/// The ids `list` puts first for `mime` under `[Default Applications]`, in its order.
fn defaults_in(list: &Path, mime: &str) -> Vec<String> {
    let file = glib::KeyFile::new();
    if file.load_from_file(list, glib::KeyFileFlags::NONE).is_err() {
        return Vec::new();
    }
    let ids = file.string_list("Default Applications", mime).unwrap_or_default();
    ids.iter()
        .map(|id| id.to_string())
        .filter(|id| !id.is_empty())
        .collect()
}

/// One row of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub kind: &'static str,
    pub name: String,
    pub icon: &'static str,
    /// What can be chosen, by name. Empty: nothing installed serves this kind.
    pub apps: Vec<App>,
    /// The id of the app in force, one of `apps`; `None`: none is chosen.
    pub chosen: Option<String>,
    /// An app the file names that is no longer installed, so that it is not the one in force.
    pub missing: Option<String>,
}

/// The rows, in the page's order, as `dir` (the Koema configuration) and `env` have them.
pub fn rows(dir: &Path, env: &Env) -> Vec<Row> {
    let installed = installed(env);
    let shortcuts = koema_config::load(dir, &KoemaComp::default()).config.shortcuts;
    let present = |id: &str| installed.iter().any(|one| one.app.id == id);
    KINDS
        .iter()
        .map(|&(kind, icon, mimes)| {
            let mut missing = None;
            let (apps, chosen) = if kind == "terminal" {
                let mut apps = vec![App {
                    id: String::new(),
                    name: gettext("Padrão: $TERMINAL, foot ou outro"),
                    icon: None,
                }];
                apps.extend((installed.iter().filter(|one| one.terminal)).map(|one| one.app.clone()));
                let terminal = shortcuts.terminal.as_str();
                if !terminal.is_empty() && !present(terminal) {
                    missing = Some(terminal.to_owned());
                }
                let chosen = if missing.is_some() { "" } else { terminal };
                (apps, Some(chosen.to_owned()))
            } else {
                let apps: Vec<App> = (installed.iter())
                    .filter(|one| one.types.iter().any(|kind| kind == mimes[0]))
                    .map(|one| one.app.clone())
                    .collect();
                // the id the user's file names first, and the first one named anywhere that is
                // installed, as the specification reads them
                let named = defaults_in(&env.user_list(), mimes[0]);
                missing = named.first().filter(|id| !present(id)).cloned();
                let mut chosen = (env.lists().iter())
                    .flat_map(|list| defaults_in(list, mimes[0]))
                    .find(|id| present(id));
                if kind == "navegador" && !shortcuts.browser.is_empty() {
                    // the older choice of the shortcuts, which Koema Comp still follows
                    if present(&shortcuts.browser) {
                        chosen = Some(shortcuts.browser.clone());
                        missing = None;
                    } else {
                        missing = Some(shortcuts.browser.clone());
                    }
                }
                (apps, chosen)
            };
            // an app in force that does not declare the type, still shown as the choice
            let mut apps = apps;
            if let Some(id) = &chosen
                && !apps.iter().any(|app| &app.id == id)
                && let Some(one) = installed.iter().find(|one| &one.app.id == id)
            {
                apps.push(one.app.clone());
            }
            Row {
                kind,
                name: kind_name(kind),
                icon,
                apps,
                chosen,
                missing,
            }
        })
        .collect()
}

/// Makes `id` the app of `kind`, at once: the terminal in `koema-comp.toml`, the rest in the
/// user's `mimeapps.list`, for every type the kind stands for and, for the file kinds, every other
/// type of the same subject (`image/*`...) the app declares.
pub fn choose(dir: &Path, env: &Env, kind: &str, id: &str) -> Result<(), String> {
    let Some(&(_, _, mimes)) = KINDS.iter().find(|(one, ..)| *one == kind) else {
        return Err(format!("{kind}: not a kind"));
    };
    let file = koema_config::file_in(dir, KoemaComp::FILE);
    if kind == "terminal" {
        let item = (!id.is_empty()).then(|| value(id));
        return koema_config::set(&file, &["shortcuts", "terminal"], item).map_err(|e| e.to_string());
    }
    let list = env.user_list();
    let keys = glib::KeyFile::new();
    // a file that cannot be read is never overwritten; one that is not there is made
    if list.exists() {
        keys.load_from_file(
            &list,
            glib::KeyFileFlags::KEEP_COMMENTS | glib::KeyFileFlags::KEEP_TRANSLATIONS,
        )
        .map_err(|e| format!("{}: {e}", list.display()))?;
    }
    // the rest of the subject's types (bmp, svg...) that the app itself declares
    let family = match kind {
        "texto" | "imagens" | "video" | "musica" => mimes[0].split('/').next().map(|top| format!("{top}/")),
        _ => None,
    };
    let all = installed(env);
    let declared = all
        .iter()
        .find(|one| one.app.id == id)
        .map_or(&[][..], |one| one.types.as_slice());
    let more = declared
        .iter()
        .filter(|t| family.as_ref().is_some_and(|f| t.starts_with(f.as_str())))
        // never a type another row decides (`text/html` is the browser's)
        .filter(|t| !KINDS.iter().any(|(_, _, theirs)| theirs.contains(&t.as_str())));
    let more: Vec<&str> = more.map(String::as_str).collect();
    // Lines this Painel may have written for a previous app of the row: same subject, a single app
    // that declares the kind's main type, not declared by the new one, not another row's type.
    if let Some(f) = &family {
        let theirs = |t: &str| KINDS.iter().any(|(_, _, mimes)| mimes.contains(&t));
        for mime in keys
            .keys("Default Applications")
            .map(|k| k.to_vec())
            .unwrap_or_default()
        {
            let mime = mime.as_str();
            let value = keys.string_list("Default Applications", mime).unwrap_or_default();
            let (true, [old]) = (mime.starts_with(f.as_str()), value.as_slice()) else {
                continue;
            };
            let wrote = all
                .iter()
                .any(|one| one.app.id == old.as_str() && one.types.iter().any(|t| t == mimes[0]));
            if wrote && !theirs(mime) && !more.contains(&mime) {
                let _ = keys.remove_key("Default Applications", mime);
            }
        }
    }
    for mime in mimes.iter().copied().chain(more) {
        keys.set_string("Default Applications", mime, &format!("{id};"));
    }
    if let Some(parent) = list.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    keys.save_to_file(&list)
        .map_err(|e| format!("{}: {e}", list.display()))?;
    if kind == "navegador" {
        // the shortcut follows the system's browser: one choice, not two
        koema_config::set(&file, &["shortcuts", "browser"], None).map_err(|e| e.to_string())?;
    }
    Ok(())
}
