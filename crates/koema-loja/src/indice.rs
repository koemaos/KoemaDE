//! `koema-loja --escrever-indice`: reads the catalogue the way the window does and writes the small
//! index the Menu Iniciar searches (`koema_shell::loja_index`), then ends. No window, no bus. The
//! Shell starts it at a low priority; the file is written whole and renamed into place.

use std::path::Path;

use koema_shell::loja_index::{self, Aged, Record};

use koema_loja::catalog::{self, App};

/// The index record of `app`: the icon as a path under the catalogue's folder `dir`.
fn record(app: &App, dir: &Path) -> Record {
    let icon = app.icon.as_deref().and_then(|icon| icon.strip_prefix(dir).ok()).and_then(|rel| rel.to_str()).unwrap_or_default();
    // what the Loja's own search looks in, but the description: the name, the keywords, the packages
    // of every source, the summary
    let texts = std::iter::once(app.name.as_str())
        .chain(app.keywords.iter().map(String::as_str))
        .chain(std::iter::once(app.package.as_str()))
        .chain(app.sources.iter().map(|source| source.package.as_str()))
        .chain(std::iter::once(app.summary.as_str()));
    // what the window takes for a rating, and no other: the Menu and the Loja hide the same apps
    let rating = app.rating.as_ref().filter(|r| koema_loja::policy::is_oars(r)).map(|r| r.levels.clone());
    Record {
        id: app.id.clone(),
        package: app.package.clone(),
        name: app.name.clone(),
        summary: app.summary.clone(),
        words: loja_index::words_of(texts),
        icon: Some(icon).filter(|icon| loja_index::valid_icon(icon)).unwrap_or_default().to_owned(),
        icon_name: app.icon_name.clone().unwrap_or_default(),
        flatpak: !app.sources.is_empty() && app.sources.iter().all(|s| s.is_flatpak()),
        rating,
        entry: loja_index::key(&app.desktop_id()).to_owned(),
    }
}

/// The ages Flathub's catalogue says, when it is on this machine and can be read: only the apps
/// that have a rating, by Flatpak id. A catalogue that is not there or is broken gives none.
fn flathub_ages() -> Vec<Aged> {
    let Some(dir) = loja_index::flatpak_catalogue_dir() else { return Vec::new() };
    let Ok(catalogue) = catalog::read_flatpak(&dir, &catalog::session_languages()) else { return Vec::new() };
    catalogue
        .apps
        .iter()
        .filter_map(|app| {
            let levels = app.rating.as_ref().filter(|r| koema_loja::policy::is_oars(r))?.levels.clone();
            Some(Aged { id: loja_index::key(&app.id).to_owned(), levels })
        })
        .collect()
}

/// Writes the index of the catalogue in `dir` to `file`; the reason in a sentence when it cannot.
pub fn write(dir: &Path, file: &Path) -> Result<usize, String> {
    // read as the window reads it, the texts in the session's languages
    let before = loja_index::expected(dir);
    let apps = catalog::read(dir, &catalog::session_languages()).map_err(|why| format!("{why:?}"))?.apps;
    let records: Vec<Record> = apps.iter().map(|app| record(app, dir)).collect();
    // the stamp from before the reading: a catalogue changed meanwhile makes the index stale at once
    loja_index::write_with_ages(file, &before, &records, &flathub_ages()).map_err(|why| why.to_string())?;
    Ok(records.len())
}
