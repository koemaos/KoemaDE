//! The AUR in the lists: the last group of the search, "Do AUR", and the installed packages that
//! came from the AUR. The group is asked of the AUR a moment after the typing stops, only with the
//! source on; a page that was left throws its answer away, and a failure is one quiet line.

use std::{collections::HashSet, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_loja::{
    packagekit::Package,
    search::{AUR_IDLE, AurHit, aur_group, aur_query},
};
use koema_painel::layout;

use crate::{
    aur_source::{aur, source_on},
    loja::{Loaded, Loja, Route},
    views::{tag, text},
};

/// The names of the packages built here from the AUR (what is on record as installed, and the older
/// records of names no repository has, by pacman), read off the main thread.
pub async fn aur_names() -> HashSet<String> {
    let found = gio::spawn_blocking(|| aur().built_here(&koema_aur::updates::in_repositories)).await;
    found.ok().and_then(Result::ok).into_iter().flatten().flat_map(|r| r.packages).collect()
}

impl Loja {
    /// The group "Do AUR" for the text typed, or nothing at all (the source is off, or the text is
    /// too short to ask about). `none` says that no app was found: it goes when the AUR has something.
    pub fn aur_results(self: &Rc<Self>, query: &str, loaded: &Rc<Loaded>, none: Option<gtk::Widget>) -> Option<gtk::Widget> {
        let asked = aur_query(query, source_on(&self.config_dir))?;
        let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
        section.add_css_class(layout::SECTION);
        section.set_accessible_role(gtk::AccessibleRole::Group);
        section.append(&text(&gettext("Do AUR"), &["section-title"]));
        let waiting = text(&gettext("Procurando no AUR…"), &["page-about"]);
        section.append(&waiting);
        let (cancel, loaded) = (self.page.borrow().clone(), loaded.clone());
        let (weak, section_ref, waiting) = (Rc::downgrade(self), section.downgrade(), waiting.downgrade());
        glib::spawn_future_local(async move {
            glib::timeout_future(AUR_IDLE).await;
            // the person typed on, or left the page: nothing is asked
            if cancel.is_cancelled() {
                return;
            }
            let (aur, asked_now, stop) = (aur(), asked, cancel.clone());
            let said = gio::spawn_blocking(move || aur.search(&asked_now, &stop)).await;
            if cancel.is_cancelled() {
                return;
            }
            let (Some(loja), Some(section), Some(waiting)) = (weak.upgrade(), section_ref.upgrade(), waiting.upgrade()) else {
                return;
            };
            section.remove(&waiting);
            let hits = match said {
                Ok(Ok(found)) => found,
                _ => {
                    section.append(&text(&gettext("Não consegui procurar no AUR agora. Tente de novo daqui a pouco."), &["page-about"]));
                    return;
                }
            };
            let hits = hits
                .into_iter()
                .map(|p| AurHit { name: p.name, version: p.version, description: p.description, votes: p.votes, popularity: p.popularity })
                .collect();
            let group = aur_group(hits, &loaded.apps);
            if group.is_empty() {
                section.set_visible(false);
                return;
            }
            if let Some(none) = none {
                none.set_visible(false);
            }
            let list = gtk::ListBox::new();
            list.add_css_class("results-list");
            list.set_selection_mode(gtk::SelectionMode::None);
            let names: Vec<String> = group.iter().map(|hit| hit.name.clone()).collect();
            for hit in &group {
                let line = layout::line(None, &hit.name, &hit.description);
                line.heading.append(&tag(&hit.version, &["card-description"]));
                line.end.append(&loja.badge(&hit.name));
                let row = gtk::ListBoxRow::builder().child(&line.root).build();
                row.add_css_class("app-row-holder");
                row.update_property(&[gtk::accessible::Property::Label(&hit.name), gtk::accessible::Property::Description(&hit.description)]);
                list.append(&row);
            }
            let weak = Rc::downgrade(&loja);
            list.connect_row_activated(move |_, row| {
                if let (Some(loja), Some(name)) = (weak.upgrade(), names.get(row.index() as usize)) {
                    loja.go(Route::Aur(name.clone()));
                }
            });
            let card = layout::Group::new();
            card.root.append(&list);
            section.append(&card.root);
        });
        Some(section.upcast())
    }

    /// The installed packages that came from the AUR: no repository has them and the library's records
    /// do. Read off the main thread; the section says nothing when there are none.
    pub fn aur_installed(self: &Rc<Self>) -> gtk::Widget {
        let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
        section.add_css_class(layout::SECTION);
        section.set_accessible_role(gtk::AccessibleRole::Group);
        section.set_visible(false);
        let mine = self.installed_without_repository();
        if mine.is_empty() {
            return section.upcast();
        }
        let weak = Rc::downgrade(self);
        let section_ref = section.downgrade();
        glib::spawn_future_local(async move {
            let names = aur_names().await;
            let (Some(loja), Some(section)) = (weak.upgrade(), section_ref.upgrade()) else { return };
            let ours: Vec<&Package> = mine.iter().filter(|p| names.contains(&p.name)).collect();
            if ours.is_empty() {
                return;
            }
            section.append(&text(&gettext("Do AUR"), &["section-title"]));
            let list = gtk::ListBox::new();
            list.add_css_class("results-list");
            list.set_selection_mode(gtk::SelectionMode::None);
            let names: Vec<String> = ours.iter().map(|p| p.name.clone()).collect();
            for package in &ours {
                let line = layout::line(None, &package.name, &package.summary);
                line.heading.append(&tag(&package.version, &["card-description"]));
                line.end.append(&loja.badge(&package.name));
                let row = gtk::ListBoxRow::builder().child(&line.root).build();
                row.add_css_class("app-row-holder");
                row.update_property(&[gtk::accessible::Property::Label(&package.name)]);
                list.append(&row);
            }
            let weak = Rc::downgrade(&loja);
            list.connect_row_activated(move |_, row| {
                if let (Some(loja), Some(name)) = (weak.upgrade(), names.get(row.index() as usize)) {
                    loja.go(Route::Aur(name.clone()));
                }
            });
            let card = layout::Group::new();
            card.root.append(&list);
            section.append(&card.root);
            section.set_visible(true);
        });
        section.upcast()
    }

    /// The installed packages that no repository has: what PackageKit says is installed with no
    /// repository in its id.
    fn installed_without_repository(&self) -> Vec<Package> {
        match &*self.packages.borrow() {
            crate::loja::Packages::Ready(have) => {
                let mut list: Vec<Package> = have.values().filter(|p| ["", "local", "installed"].contains(&p.repo())).cloned().collect();
                list.sort_by(|a, b| a.name.cmp(&b.name));
                list
            }
            _ => Vec::new(),
        }
    }

    /// Whether something is installed that no repository has (the AUR's section may be needed).
    pub fn has_foreign(&self) -> bool {
        !self.installed_without_repository().is_empty()
    }
}
