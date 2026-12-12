//! The apps pinned to the Barra de Tarefas: `pinned.toml` in the configuration directory lists
//! their app file ids in the bar's order, as `apps = ["firefox.desktop", ...]`. Without the file
//! or the key, the [`default`] apps are pinned.

use std::path::Path;

use gio::prelude::*;
use koema_config::toml_edit;
use serde::Deserialize;

use koema_config::FileError;

pub const FILE: &str = "pinned.toml";

#[derive(Deserialize)]
struct Pinned {
    apps: Option<Vec<String>>,
}

/// The pinned apps' file ids, as `dir`'s pinned file lists them; `None` when there is no file or
/// it has no `apps`, which pins the [`default`] apps.
pub fn read(dir: &Path) -> Result<Option<Vec<String>>, FileError> {
    Ok(koema_config::read::<Pinned>(&dir.join(FILE))?.and_then(|pinned| pinned.apps))
}

/// Whether `info` is a terminal: an app of the `TerminalEmulator` category.
pub fn is_terminal(info: &gio::AppInfo) -> bool {
    let categories = (info.downcast_ref::<gio_unix::DesktopAppInfo>()).and_then(|file| file.categories());
    categories.is_some_and(|c| c.split(';').any(|c| c == "TerminalEmulator"))
}

/// What is pinned without the key: the web browser, the file manager and a terminal, of the
/// `installed` apps.
pub fn default(installed: &[gio::AppInfo]) -> Vec<String> {
    let default_for = |kind: &str| gio::AppInfo::default_for_type(kind, false);
    // foot first, as koemaWM's shortcut takes it: the icon and the shortcut open the same terminal
    let mut terminals = (installed.iter()).filter(|info| info.should_show() && is_terminal(info));
    let foot = |info: &&gio::AppInfo| info.id().is_some_and(|id| id == "foot.desktop");
    let terminal = terminals.clone().find(foot).or_else(|| terminals.next());
    [
        default_for("x-scheme-handler/https"),
        default_for("inode/directory"),
        terminal.cloned(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|info| info.id().map(String::from))
    .collect()
}

/// Pins the app with file id `app`, after those pinned already, or unpins it, in `dir`'s pinned
/// file as it is now on disk, edits made outside the shell included; `shown`, the apps the bar
/// shows, stand for the file when there is none. Gives the apps now pinned. A file that does not
/// read is left as it is, never overwritten, and its error given instead.
pub fn set(dir: &Path, app: &str, pin: bool, shown: &[String]) -> Result<Vec<String>, FileError> {
    let mut apps = read(dir)?.unwrap_or_else(|| shown.to_vec());
    toggle(&mut apps, app, pin);
    write(dir, &apps)?;
    Ok(apps)
}

/// Pins `app` after those in `apps`, or unpins it.
pub fn toggle(apps: &mut Vec<String>, app: &str, pin: bool) {
    if !pin {
        apps.retain(|id| id != app);
    } else if !apps.iter().any(|id| id == app) {
        apps.push(app.to_owned());
    }
}

/// Writes `apps` as `dir`'s pinned file, making `dir` if needed and keeping the file's comments
/// (see [`koema_config::set`]).
pub fn write(dir: &Path, apps: &[String]) -> Result<(), FileError> {
    let apps = toml_edit::value(apps.iter().collect::<toml_edit::Array>());
    koema_config::set(&dir.join(FILE), &["apps"], Some(apps))
}
