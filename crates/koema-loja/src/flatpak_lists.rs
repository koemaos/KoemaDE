//! What the lists say of Flatpak: the badge of each source on a card, the Flatpaks in Instalados and
//! the row of the most installed apps of Flathub in the Início (only with the Fonte on).

use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, prelude::*};
use koema_flatpak::{Installed, Kind};
use koema_loja::{
    catalog::{self, App, Badge, Source},
    flatpak_source as source,
};
use koema_painel::layout;

use crate::{
    flatpak_ui::Flat,
    loja::{Loaded, Loja},
    views::{tag, text},
};

/// The word of a badge in a list: the short one for Flatpak.
pub fn short_label(badge: Badge) -> String {
    match badge {
        Badge::Flatpak => gettext("Flatpak"),
        other => other.label(),
    }
}

/// What the Fila and the badges know a source by: the package, or `flatpak:<id>`.
pub fn key_of(source: &Source) -> String {
    match &source.bundle {
        Some(bundle) => source::key(&bundle.id),
        None => source.package.clone(),
    }
}

impl Loja {
    /// The apps of Flathub's most installed list that the catalogue has, in its order.
    pub fn popular_picks(&self, loaded: &Loaded) -> Vec<usize> {
        let popular = self.flatpak.popular.borrow();
        let Some(ids) = popular.as_ref().filter(|_| self.flatpak_on()) else { return Vec::new() };
        let mut picks: Vec<usize> = Vec::new();
        for id in ids {
            let found = loaded.apps.iter().position(|app| app.sources.iter().filter_map(|s| s.bundle.as_ref()).any(|bundle| catalog::key(&bundle.id) == id));
            if let Some(at) = found.filter(|at| !picks.contains(at)) {
                picks.push(at);
            }
            if picks.len() == 6 {
                break;
            }
        }
        picks
    }

    /// "Mais baixados no Flathub": a row of tiles, only with the Fonte on and the list at hand.
    pub fn popular_section(self: &Rc<Self>, loaded: &Rc<Loaded>, rows: &mut Vec<Box<dyn Fn()>>) -> Option<gtk::Widget> {
        let picks = self.popular_picks(loaded);
        if picks.is_empty() {
            return None;
        }
        let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
        section.add_css_class(layout::SECTION);
        section.set_accessible_role(gtk::AccessibleRole::Group);
        section.append(&self.row_head(&gettext("Mais baixados no Flathub"), None));
        section.append(&text(&gettext("A ordem é a do Flathub, de todas as pessoas que o usam, no último mês. Não é só deste computador."), &["card-description"]));
        section.append(&self.fixed_row(loaded, &picks, 6, Self::tile, rows).flow);
        Some(section.upcast())
    }

    /// The badges at the end of a row of a list: where each source is from (when Flatpak is on, for
    /// the card then has more than one place) and "Instalado" or what the Fila does, of each one.
    pub fn source_badges(&self, app: &App) -> gtk::Widget {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        for source in &app.sources {
            if self.flatpak_on() {
                row.append(&tag(&short_label(source.badge), &["card-badge"]));
            }
            row.append(&self.badge(&key_of(source)));
        }
        row.upcast()
    }

    /// Under the summary of a card (a tile, a Destaque, a card of a category): where the app can come
    /// from, when Flatpak is one of the ways.
    pub fn card_sources(&self, app: &App, xalign: f32) -> Option<gtk::Widget> {
        // an app of the repositories alone says nothing new: it is what the Loja always showed
        if !self.flatpak_on() || !app.sources.iter().any(|source| source.is_flatpak()) {
            return None;
        }
        let words: Vec<String> = app.sources.iter().map(|s| short_label(s.badge)).collect();
        let label = tag(&words.join(" · "), &["card-description"]);
        label.set_xalign(xalign);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        Some(label.upcast())
    }

    /// The Flatpak apps in Instalados: name, source, size, and what is end of life said. None with
    /// the Fonte off, or while Flatpak has not said.
    pub fn flatpak_installed_section(self: &Rc<Self>, loaded: &Rc<Loaded>) -> Option<(gtk::Widget, usize, u64)> {
        let Flat::Ready(state) = &*self.flatpak.state.borrow() else { return None };
        if !self.flatpak_on() {
            return None;
        }
        let mut mine: Vec<&Installed> = state.installed.iter().filter(|app| app.kind == Kind::App).collect();
        if mine.is_empty() {
            return None;
        }
        mine.sort_by_key(|app| app.name.to_lowercase());
        let (section, group) = layout::section(&gettext("Do Flatpak"));
        // the card of the catalogue when it has one, else a plain one made of what Flatpak says
        let cards: Vec<App> = mine
            .iter()
            .map(|app| {
                loaded
                    .apps
                    .iter()
                    .find(|card| card.sources.iter().filter_map(|s| s.bundle.as_ref()).any(|b| b.id == app.id))
                    .cloned()
                    .map(|mut card| {
                        card.name = app.name.clone();
                        card
                    })
                    .unwrap_or_else(|| App { id: app.id.clone(), name: app.name.clone(), ..App::default() })
            })
            .collect();
        // a row opens the page of its card, when the catalogue has one
        let known: Vec<String> = cards.iter().map(|card| if loaded.apps.iter().any(|a| a.id == card.id) { card.id.clone() } else { String::new() }).collect();
        let list = self.app_list(known);
        let mut total = 0u64;
        for (card, app) in cards.iter().zip(&mine) {
            total += app.size;
            let end = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            end.append(&tag(&gettext("Flatpak"), &["card-badge"]));
            end.append(&tag(&glib::format_size(app.size), &["card-description"]));
            // an app that is not maintained any more says so where its summary was (a long reason
            // is cut there, and never widens the row)
            let mut card = card.clone();
            if let Some(why) = &app.eol {
                card.summary = match why.is_empty() {
                    true => gettext("Não é mais mantido"),
                    false => gettext("Não é mais mantido: {}").replace("{}", why),
                };
            }
            let end = crate::views::limited_end(&card, end.upcast());
            list.append(&self.app_row(&card, Some(&end)));
        }
        group.root.append(&list);
        let count = ngettext("{} aplicativo, {} no total", "{} aplicativos, {} no total", mine.len() as u32)
            .replacen("{}", &mine.len().to_string(), 1)
            .replacen("{}", &glib::format_size(total), 1);
        let total_label = tag(&count, &["card-description"]);
        total_label.set_xalign(0.0);
        section.append(&total_label);
        Some((section.upcast(), mine.len(), total))
    }
}
