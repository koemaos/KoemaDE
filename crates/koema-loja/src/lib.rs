//! The Loja do KoemaOS: finds, installs and removes apps, from every Fonte. It never updates
//! anything: that is the Painel de Configurações' page Atualizações. Its models are here; the GTK
//! interface over them is in the binary.

pub mod address;
pub mod browsers;
pub mod aur_run;
pub mod catalog;
pub mod flatpak_source;
pub mod install;
pub mod join;
pub mod odrs;
pub mod pacman;
pub mod packagekit;
pub mod policy;
pub mod queue;
pub mod repo;
pub mod search;
pub mod stats;
pub mod web;

use catalog::App;

pub const APP_ID: &str = "org.koema.Loja";

/// The categories the sidebar has, in its order, with the AppStream main category each is. The
/// words (in Portuguese) are the interface's, which says them through `gettext`.
pub const CATEGORIES: [&str; 10] = [
    "AudioVideo",
    "Development",
    "Education",
    "Game",
    "Graphics",
    "Network",
    "Office",
    "Science",
    "System",
    "Utility",
];

/// Whether `app` is of the main category `category`.
pub fn in_category(app: &App, category: &str) -> bool {
    app.categories.iter().any(|own| own == category)
}

/// The other apps (other component ids) that come in the same package as `app`: installing one
/// brings every one of them.
pub fn same_package<'a>(apps: &'a [App], app: &App) -> Vec<&'a App> {
    apps.iter()
        .filter(|other| !app.package.is_empty() && other.package == app.package && other.id != app.id)
        .collect()
}

/// The project's list of Destaques (`data/destaques.toml`): package names in order, those of `first`
/// before the groups. Nothing in the code depends on which apps are in it.
pub fn destaques_list() -> Vec<String> {
    let text = include_str!("../data/destaques.toml");
    let Ok(document) = text.parse::<koema_config::toml_edit::DocumentMut>() else {
        return Vec::new();
    };
    let names = |item: Option<&koema_config::toml_edit::Item>| -> Vec<String> {
        item.and_then(|item| item.as_array())
            .map(|array| array.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect())
            .unwrap_or_default()
    };
    let mut list = names(document.get("first"));
    if let Some(groups) = document.get("categories").and_then(|item| item.as_table()) {
        for (_, group) in groups.iter() {
            list.extend(names(Some(group)));
        }
    }
    list
}

/// Where the app is in `list`, by its package.
fn rank(list: &[String], app: &App) -> Option<usize> {
    list.iter().position(|name| *name == app.package)
}

/// The Destaques to show, as positions in `apps`: the first `limit` of the list that are not
/// installed yet (`installed` says); when fewer are left, the installed ones fill in; of a package
/// with several apps, the first by name. None of the list in the catalogue, none.
pub fn featured(apps: &[App], list: &[String], installed: &dyn Fn(&App) -> bool, limit: usize) -> Vec<usize> {
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (at, app) in apps.iter().enumerate() {
        if let Some(rank) = rank(list, app)
            && !found.iter().any(|(_, other)| apps[*other].package == app.package)
        {
            found.push((rank, at));
        }
    }
    found.sort();
    let (fresh, kept): (Vec<_>, Vec<_>) = found.into_iter().partition(|(_, at)| !installed(&apps[*at]));
    fresh.into_iter().chain(kept).take(limit).map(|(_, at)| at).collect()
}

/// The apps of `category` for its row: those of the list first, in its order, then the others by
/// name (`apps` is by name).
pub fn in_row(apps: &[App], list: &[String], category: &str) -> Vec<usize> {
    let mut listed: Vec<(usize, usize)> = Vec::new();
    let mut others = Vec::new();
    for (at, app) in apps.iter().enumerate().filter(|(_, app)| in_category(app, category)) {
        match rank(list, app) {
            Some(rank) => listed.push((rank, at)),
            None => others.push(at),
        }
    }
    listed.sort();
    listed.into_iter().map(|(_, at)| at).chain(others).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_menu_entry_has_the_icon_that_comes_with_the_loja() {
        let entry = include_str!("../data/org.koema.Loja.desktop");
        assert!(entry.lines().any(|line| line == format!("Icon={}", super::APP_ID)));
        for icon in [include_str!("../data/org.koema.Loja.svg"), include_str!("../data/org.koema.Loja-symbolic.svg")] {
            assert!(icon.starts_with("<svg"));
        }
    }
}
