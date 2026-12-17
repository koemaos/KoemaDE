//! The small page of a package that has no entry in the catalogue (`git`, `htop`): its name,
//! version, what it is, licence, size, where it comes from, and Instalar or Remover.

use std::rc::Rc;

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_loja::packagekit::Failure;
use koema_painel::layout;

use crate::{
    actions::Subject,
    app_page::source_name,
    icons::icon_of,
    loja::Loja,
    views::{column, scrolled, tag, text},
};

impl Loja {
    pub fn package_page(self: &Rc<Self>, name: &str) -> gtk::Widget {
        let column = column();
        if let Some(back) = self.back_button() {
            column.append(&back);
        }
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        head.append(&icon_of(&self.textures, None, Some("package-x-generic"), 64));
        let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        let title = text(name, &["page-title"]);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        words.append(&title);
        let summary = text("", &["page-about"]);
        words.append(&summary);
        let badges = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        badges.set_margin_top(8);
        let source = tag("", &["card-badge"]);
        source.set_visible(false);
        badges.append(&source);
        badges.append(&self.badge(name));
        words.append(&badges);
        head.append(&words);
        let (action, slot) = self.actions(Subject::package(name));
        head.append(&action);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.append(&head);
        page.append(&slot);
        column.append(&page);

        let (section, group) = layout::section(&gettext("Informações"));
        let value = |text_: &str| {
            let label = text(text_, &["card-description"]);
            label.set_xalign(1.0);
            label.set_wrap(false);
            label
        };
        let mut lines = Vec::new();
        for name in [gettext("Versão"), gettext("O que é"), gettext("Licença"), gettext("Tamanho")] {
            let line = layout::line(None, &name, "");
            let label = value(&gettext("procurando…"));
            line.end.append(&label);
            group.append(&line.root);
            lines.push(label);
        }
        column.append(&section);

        let (cancel, pk, name) = (self.page.borrow().clone(), self.pk.clone(), name.to_owned());
        let installed = self.installed_name(&name);
        let (summary, source, lines) = (summary.downgrade(), source.downgrade(), lines.iter().map(|l| l.downgrade()).collect::<Vec<_>>());
        glib::spawn_future_local(async move {
            let package = match installed {
                Some(package) => Ok(Some(package)),
                None => pk.search_names(&name).await.map(|found| found.into_iter().find(|p| p.name == name)),
            };
            let details = match &package {
                Ok(Some(package)) => Some(pk.details(&package.id).await),
                _ => None,
            };
            // one built here from the AUR is not "Dos repositórios", with the AUR on or off
            let from_aur = matches!(&package, Ok(Some(p)) if p.installed) && crate::aur_search::aur_names().await.contains(&name);
            if cancel.is_cancelled() {
                return;
            }
            let (Some(summary), Some(source)) = (summary.upgrade(), source.upgrade()) else { return };
            let lines: Vec<gtk::Label> = lines.iter().filter_map(|l| l.upgrade()).collect();
            if lines.len() != 4 {
                return;
            }
            let none = |text_: String| lines.iter().for_each(|l| l.set_label(&text_));
            match (package, details) {
                (Ok(Some(package)), Some(Ok((size, details)))) => {
                    summary.set_label(&package.summary);
                    source.set_label(&if from_aur { gettext("Do AUR") } else { source_name(package.repo()) });
                    source.set_visible(true);
                    lines[0].set_label(&package.version);
                    lines[1].set_label(&package.summary);
                    lines[2].set_label(&details.license.unwrap_or_else(|| gettext("não informada")));
                    lines[3].set_label(&match size {
                        Some(size) if package.installed => glib::format_size(size.installed).to_string(),
                        Some(size) => match size.download {
                            Some(download) => gettext("Baixa {} e ocupa {}")
                                .replacen("{}", &glib::format_size(download), 1)
                                .replacen("{}", &glib::format_size(size.installed), 1),
                            None => glib::format_size(size.installed).to_string(),
                        },
                        None => gettext("não informado"),
                    });
                }
                (Ok(None), _) => none(gettext("não encontrado")),
                (Err(Failure::Absent), _) => none(gettext("indisponível")),
                _ => none(gettext("indisponível")),
            }
        });
        scrolled(&column, crate::views::WIDE).upcast()
    }
}
