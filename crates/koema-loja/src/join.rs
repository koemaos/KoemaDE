//! One card per app: the repositories' catalogue and Flathub's become a single list, an app that is
//! in both being one `App` with two sources, in the order repositories, Flatpak.
//!
//! The rules that keep a person from installing one thing believing it is another:
//!
//! 1. **Only the AppStream id joins** (`.desktop` suffix aside), never the name or the package.
//! 2. **A rename joins only if a repository declares it.** A repository component that lists an id
//!    in `<provides><id>` or `<replaces><id>` (Arch's packagers answer for it) joins the Flathub app of
//!    that id. What a Flathub component claims about other ids is never used: anybody can publish
//!    there, and an app that says "I am `org.gnome.Calculator`" must not take the system
//!    calculator's card.
//! 3. **An exact id always beats a rename**, and a rename joins only if it is unambiguous: one
//!    repository component claims the id, the Flathub app is claimed by no other, and the repository
//!    component gets no other Flathub app. Two ids claiming each other, or each other's apps, end up
//!    as two cards.
//! 4. **Every source keeps its own id and what installs it** (the package, or the `app/<id>/..`
//!    reference, which `catalog` only accepts when it is the component's own id): the card's choice
//!    of source decides what is installed, never the card's id.
//!
//! The card's texts and pictures are the first source's (the repository's: it is what is
//! installed by default and the one the person's system describes); what it lacks is filled from the
//! next one, field by field. Version, size, licence, age rating, mark and badge stay with the source.

use std::collections::{HashMap, HashSet};

use crate::{
    catalog::{App, Catalog, Join},
    search::fold,
};

/// The joined catalogue and how it came to be.
#[derive(Debug, Default)]
pub struct Joined {
    pub catalog: Catalog,
    /// Flathub apps joined to a repository app by the same id.
    pub by_id: usize,
    /// Flathub apps joined by a rename a repository declared.
    pub by_rename: usize,
    /// Renames not used because they were ambiguous.
    pub ambiguous: usize,
}

/// `repos` and `flatpak` as one catalogue by name. Either may be empty.
pub fn join(repos: Catalog, flatpak: Catalog) -> Joined {
    let mut cards: Vec<App> = Vec::with_capacity(repos.apps.len() + flatpak.apps.len());
    let mut at: HashMap<String, usize> = HashMap::new();
    for app in repos.apps {
        // a repository's id twice (`foo` and `foo.desktop`): the first is the card
        if !at.contains_key(app.key()) {
            at.insert(app.key().to_owned(), cards.len());
            cards.push(app);
        }
    }
    let repos_len = cards.len();
    let mut out = Joined::default();
    let mut seen = HashSet::new();
    let mut pending = Vec::new();
    for app in flatpak.apps {
        if !seen.insert(app.key().to_owned()) {
            continue;
        }
        match at.get(app.key()) {
            Some(&card) => {
                add(&mut cards[card], app, Join::Id);
                out.by_id += 1;
            }
            None => pending.push(app),
        }
    }
    // who claims each id: only the repositories' components count
    let mut claimed: HashMap<String, Vec<usize>> = HashMap::new();
    for (card, app) in cards[..repos_len].iter().enumerate() {
        for source in app.sources.iter().filter(|s| !s.is_flatpak()) {
            for claim in &source.claims {
                let list = claimed.entry(claim.clone()).or_default();
                if !list.contains(&card) {
                    list.push(card);
                }
            }
        }
    }
    // the repository card each pending Flathub app would join, and how many want each card
    let target: Vec<Option<usize>> = pending
        .iter()
        .map(|app| match claimed.get(app.key()).map(Vec::as_slice) {
            Some(&[card]) if !cards[card].sources.iter().any(|s| s.is_flatpak()) => Some(card),
            Some(_) => {
                out.ambiguous += 1;
                None
            }
            None => None,
        })
        .collect();
    let mut wanted: HashMap<usize, usize> = HashMap::new();
    for card in target.iter().flatten() {
        *wanted.entry(*card).or_default() += 1;
    }
    let mut alone = Vec::new();
    for (app, card) in pending.into_iter().zip(target) {
        match card {
            Some(card) if wanted[&card] == 1 => {
                add(&mut cards[card], app, Join::Rename);
                out.by_rename += 1;
            }
            Some(_) => {
                out.ambiguous += 1;
                alone.push(app);
            }
            None => alone.push(app),
        }
    }
    cards.extend(alone);
    cards.sort_by_cached_key(|app| (fold(&app.name), app.key().to_owned()));
    out.catalog = Catalog { apps: cards };
    out
}

/// `app`'s source goes into `card`, and what the card lacks is taken from `app`.
fn add(card: &mut App, mut app: App, joined: Join) {
    if let Some(mut source) = app.sources.pop() {
        source.joined = joined;
        card.sources.push(source);
    }
    if card.name == card.id && app.name != app.id {
        card.name = app.name;
    }
    if card.summary.is_empty() {
        card.summary = app.summary;
    }
    if card.description.is_empty() {
        card.description = app.description;
    }
    if card.icon.is_none() {
        card.icon = app.icon;
        if card.icon_name.is_none() {
            card.icon_name = app.icon_name;
        }
    }
    if card.keywords.is_empty() {
        card.keywords = app.keywords;
    }
    if card.categories.is_empty() {
        card.categories = app.categories;
    }
    if card.screenshots.is_empty() {
        card.screenshots = app.screenshots;
    }
    if card.releases.is_empty() {
        card.releases = app.releases;
    }
    card.license = card.license.take().or(app.license);
    card.homepage = card.homepage.take().or(app.homepage);
    card.developer = card.developer.take().or(app.developer);
    card.rating = card.rating.take().or(app.rating);
}
