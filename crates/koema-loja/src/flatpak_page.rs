//! The Flatpak side of an app's page: the chooser of the source (when the app has more than one),
//! the facts of each source, Flathub's verified mark and the downloads Flathub counts. Everything a
//! catalogue says is shown as plain text.

use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_loja::{
    catalog::{App, Bundle, Source, Verified},
    flatpak_source as source,
};
use koema_painel::layout;

use crate::{
    loja::Loja,
    views::{tag, text},
};

/// The mark of a source Flathub verified: an icon and the words, never the colour alone. It says
/// who published the app and nothing of what the app does.
fn verified_mark(verified: &Verified) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.add_css_class("verified");
    let icon = layout::icon("object-select-symbolic");
    icon.set_valign(gtk::Align::Center);
    row.append(&icon);
    let said = match (verified.method.as_str(), verified.by.is_empty()) {
        (_, true) => gettext("Verificado no Flathub"),
        ("login_provider", false) => gettext("Verificado no Flathub: quem publica entrou com a conta {}").replace("{}", &verified.by),
        _ => gettext("Verificado no Flathub: quem publica é o dono de {}").replace("{}", &verified.by),
    };
    let label = text(&said, &["card-description"]);
    row.append(&label);
    row
}

/// The licence of one source: its own, or, for a repository, the card's.
pub(crate) fn license_of(app: &App, source: &Source) -> String {
    source.license.clone().or_else(|| app.license.clone().filter(|_| !source.is_flatpak())).unwrap_or_else(|| gettext("não informada"))
}

fn fact(strip: &gtk::Box, caption: &str, value: &str) -> gtk::Label {
    let pair = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let name = tag(&format!("{caption}:"), &["card-description"]);
    name.set_valign(gtk::Align::Start);
    pair.append(&name);
    // the value wraps, so that a narrow window or big text never widens the page
    let value = text(value, &["card-description", "fact-value"]);
    pair.append(&value);
    strip.append(&pair);
    value
}

impl Loja {
    /// The line that says Flatpak gave no answer, when the page works with it and that is so.
    pub fn flatpak_notice(&self, chosen: &Source) -> Option<gtk::Label> {
        (chosen.is_flatpak() && self.flatpak_failed()).then(|| self.flatpak_failed_text())
    }

    pub fn flatpak_failed(&self) -> bool {
        matches!(*self.flatpak.state.borrow(), crate::flatpak_ui::Flat::Failed)
    }

    /// What is said when Flatpak is on and does not answer.
    pub fn flatpak_failed_text(&self) -> gtk::Label {
        text(
            &gettext("Não consegui ver como o Flatpak está neste computador. Feche e abra a Loja de novo; se continuar assim, desligue e ligue o Flatpak em Configurações."),
            &["page-notice"],
        )
    }

    /// The source of the card the page works with: the person's choice, else the installed one,
    /// else the first (the repositories').
    pub fn chosen_source(&self, app: &App) -> usize {
        if let Some(at) = self.flatpak.chosen.borrow().get(&app.id).filter(|at| **at < app.sources.len()) {
            return *at;
        }
        app.sources
            .iter()
            .position(|source| match &source.bundle {
                Some(bundle) => self.flatpak_installed(&bundle.id) == Some(true),
                None => self.installed_name(&source.package).is_some(),
            })
            .unwrap_or(0)
    }

    /// "De onde instalar": one line per source, each with its version, size, licence and badge,
    /// and the choice a radio button. Only when there is more than one source.
    pub fn source_chooser(self: &Rc<Self>, app: &App, chosen: usize) -> Option<gtk::Widget> {
        if app.sources.len() < 2 {
            return None;
        }
        let (section, group) = layout::section(&gettext("De onde instalar"));
        let mut first: Option<gtk::CheckButton> = None;
        for (at, source) in app.sources.iter().enumerate() {
            let name = source.badge.label();
            let line = layout::line(None, &name, "");
            let radio = gtk::CheckButton::new();
            radio.set_group(first.as_ref());
            radio.set_active(at == chosen);
            radio.update_property(&[gtk::accessible::Property::Label(&name)]);
            line.end.append(&radio);
            first.get_or_insert(radio.clone());
            line.strip.set_visible(true);
            let facts = gtk::Box::new(gtk::Orientation::Vertical, 2);
            facts.set_halign(gtk::Align::Start);
            let version = fact(&facts, &gettext("Versão"), &source.version.clone().unwrap_or_else(|| gettext("não informada")));
            let size = fact(&facts, &gettext("Tamanho"), &gettext("procurando…"));
            fact(&facts, &gettext("Licença"), &license_of(app, source));
            line.strip.append(&facts);
            if let Some(verified) = &source.verified {
                line.strip.append(&verified_mark(verified));
            }
            match &source.bundle {
                Some(bundle) => self.fill_flatpak(bundle, &size, &version, source),
                None => {
                    // the repository's own words, as PackageKit says them
                    self.fill_package(&source.package, &size, &version, None);
                }
            }
            let (weak, id) = (Rc::downgrade(self), app.id.clone());
            radio.connect_toggled(move |radio| {
                if let Some(loja) = weak.upgrade()
                    && radio.is_active()
                    && loja.flatpak.chosen.borrow().get(&id).copied().unwrap_or_else(|| usize::MAX) != at
                {
                    loja.flatpak.chosen.borrow_mut().insert(id.clone(), at);
                    // after this signal: the page is built again for the other source
                    glib::idle_add_local_once(move || loja.refresh_in_place());
                }
            });
            group.append(&line.root);
        }
        Some(section.upcast())
    }

    /// The version and the size of a Flatpak: the catalogue's version and what the installation
    /// says of the size; before it is installed, the size is told in the question, before anything
    /// is downloaded.
    pub(crate) fn fill_flatpak(self: &Rc<Self>, bundle: &Bundle, size: &gtk::Label, version: &gtk::Label, source: &Source) {
        version.set_label(&source.version.clone().unwrap_or_else(|| gettext("não informada")));
        let id = bundle.id.clone();
        let (weak, size) = (Rc::downgrade(self), size.downgrade());
        let set = move || -> bool {
            let (Some(loja), Some(size)) = (weak.upgrade(), size.upgrade()) else { return false };
            let installed = match &*loja.flatpak.state.borrow() {
                crate::flatpak_ui::Flat::Ready(state) => source::installed_any(state, &id).map(|app| app.size),
                _ => None,
            };
            size.set_label(&match installed {
                Some(bytes) => glib::format_size(bytes).to_string(),
                None => gettext("mostrado antes de baixar"),
            });
            true
        };
        set();
        self.watch_page(set);
    }

    /// The lines of the Flatpak source in the Informações of the page: where it comes from, the
    /// verified mark (when the chooser does not already show it) and the downloads Flathub counts.
    pub(crate) fn flatpak_info_lines(self: &Rc<Self>, app: &App, chosen: &Source, chooser: bool, group: &layout::Group) {
        let value = |said: &str| {
            let label = text(said, &["card-description"]);
            label.set_xalign(1.0);
            label.set_wrap(false);
            label
        };
        if chosen.is_flatpak() {
            let origin = layout::line(None, &gettext("Fonte"), &gettext("Cada aplicativo do Flatpak traz os seus próprios arquivos e roda separado do sistema, com os acessos que ele pede. A Loja mostra quais são antes de instalar."));
            origin.end.append(&value("Flathub"));
            group.append(&origin.root);
            if !chooser && let Some(verified) = &chosen.verified {
                let line = layout::line(None, &gettext("Quem publica"), &gettext("O Flathub confere quem publica o aplicativo, não o que ele faz."));
                line.strip.set_visible(true);
                line.strip.append(&verified_mark(verified));
                group.append(&line.root);
            }
        }
        // the downloads: asked now, stopped when the page is left, and nothing shown if it fails
        let Some(bundle) = app.sources.iter().find_map(|source| source.bundle.as_ref()).filter(|_| self.flatpak_on()) else { return };
        let line = layout::line(None, &gettext("Instalações no Flathub"), &gettext("Os números são do Flathub, de todas as pessoas que o usam. Não são só deste computador."));
        line.root.set_visible(false);
        let shown = value("");
        line.end.append(&shown);
        group.append(&line.root);
        let (cancel, id) = (self.page.borrow().clone(), bundle.id.clone());
        let (root, shown) = (line.root.downgrade(), shown.downgrade());
        glib::spawn_future_local(async move {
            let asked = cancel.clone();
            let said = gio::spawn_blocking(move || source::stats().downloads(&id, &asked)).await;
            if cancel.is_cancelled() {
                return;
            }
            if let Ok(Ok(downloads)) = said
                && let (Some(root), Some(shown)) = (root.upgrade(), shown.upgrade())
            {
                let total = ngettext("{} instalação", "{} instalações", downloads.total.min(u64::from(u32::MAX)) as u32).replace("{}", &downloads.total.to_string());
                shown.set_label(&gettext("{}, {} no último mês").replacen("{}", &total, 1).replacen("{}", &downloads.last_month.to_string(), 1));
                root.set_visible(true);
            }
        });
    }
}
