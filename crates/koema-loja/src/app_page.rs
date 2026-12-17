//! The page of an app: its pictures, its description, its size, licence, news and the Fonte it
//! comes from, and the Instalar button, which the installing work connects. Everything the catalogue says
//! is shown as plain text; the pictures are fetched only now, only over `https` (see `shots`), and
//! stop when the page is left.

use std::rc::Rc;

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_loja::{
    catalog::{App, Block, Release, Source},
    packagekit::{Failure, Package, Size},
    same_package,
};
use koema_painel::layout;

use crate::{
    icons::app_icon,
    loja::Loja,
    shots,
    views::{column, scrolled, status, tag, text},
};

impl Loja {
    pub fn app_page(self: &Rc<Self>, id: &str) -> gtk::Widget {
        let Some(loaded) = self.loaded() else {
            return status("dialog-warning-symbolic", &gettext("Sem aplicativos"), "");
        };
        let Some(app) = loaded.apps.iter().find(|app| app.id == id) else {
            return status(
                "dialog-question-symbolic",
                &gettext("Não achei esse aplicativo"),
                &gettext("Ele não está mais na lista de aplicativos. Volte e procure de novo."),
            );
        };
        let column = column();
        if let Some(back) = self.back_button() {
            column.append(&back);
        }
        // the source the page works with: Instalar, Remover and the facts are all of this one
        let at = self.chosen_source(app);
        let Some(chosen) = app.sources.get(at) else {
            return status("dialog-question-symbolic", &gettext("Não achei esse aplicativo"), &gettext("Ele não está mais na lista de aplicativos. Volte e procure de novo."));
        };
        let with: Vec<String> = match chosen.is_flatpak() {
            true => Vec::new(),
            false => same_package(&loaded.apps, app).iter().map(|other| other.name.clone()).collect(),
        };
        let (head, source) = self.app_head(app, chosen, with);
        column.append(&head);
        if let Some(strip) = self.screenshots(app) {
            column.append(&strip);
        }
        column.append(&Self::description(app));
        let chooser = self.source_chooser(app, at);
        if let Some(chooser) = &chooser {
            column.append(chooser);
        }
        let (info, size_label, version_label) = self.app_info(app, &loaded.apps, chosen, chooser.is_some());
        column.append(&info);
        if let Some(news) = Self::news(&app.releases) {
            column.append(&news);
        }
        column.append(&self.reviews_section(app, chosen));
        if let Some(notice) = self.packages_notice() {
            column.append(&notice);
        }
        if let Some(notice) = self.flatpak_notice(chosen) {
            column.append(&notice);
        }
        match chosen.bundle.as_ref() {
            Some(bundle) => self.fill_flatpak(bundle, &size_label, &version_label, chosen),
            None => self.fill_package(&chosen.package, &size_label, &version_label, Some(&source)),
        }
        scrolled(&column, crate::views::WIDE).upcast()
    }

    /// "Voltar", when there is a page to go back to.
    pub(crate) fn back_button(self: &Rc<Self>) -> Option<gtk::Button> {
        if !self.has_way_back() {
            return None;
        }
        let back = gtk::Button::builder().halign(gtk::Align::Start).build();
        let inside = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inside.append(&koema_painel::layout::icon("go-previous-symbolic"));
        inside.append(&gtk::Label::new(Some(&gettext("Voltar"))));
        back.set_child(Some(&inside));
        back.update_property(&[gtk::accessible::Property::Label(&gettext("Voltar"))]);
        back.add_css_class("flat");
        let weak = Rc::downgrade(self);
        back.connect_clicked(move |_| {
            if let Some(loja) = weak.upgrade() {
                loja.back();
            }
        });
        Some(back)
    }

    /// The top: the icon, the name over the summary, the Fonte and, at the end, what can be done.
    fn app_head(self: &Rc<Self>, app: &App, chosen: &Source, same_package_names: Vec<String>) -> (gtk::Widget, gtk::Label) {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        head.append(&app_icon(&self.textures, app, 96));
        let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        let title = text(&app.name, &["page-title"]);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        words.append(&title);
        words.append(&text(&app.summary, &["page-about"]));
        words.append(&self.stars_slot(app, 16));
        if let Some(developer) = &app.developer {
            words.append(&text(&gettext("de {}").replace("{}", developer), &["card-description"]));
        }
        let badges = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        badges.set_margin_top(8);
        // the Fonte: the repository the package comes from, said when PackageKit has said it
        let installed = self.installed_name(&chosen.package).filter(|_| !chosen.is_flatpak());
        let source = tag(&installed.as_ref().map(|p| source_name(p.repo())).unwrap_or_default(), &["card-badge"]);
        source.set_visible(installed.is_some());
        badges.append(&source);
        if chosen.is_flatpak() {
            badges.append(&tag(&chosen.badge.label(), &["card-badge"]));
        }
        // "Instalado", or what the Fila is doing with it, as it changes
        badges.append(&self.badge(&crate::flatpak_lists::key_of(chosen)));
        words.append(&badges);
        head.append(&words);

        // Instalar, or the progress in its place, or Abrir and Remover
        let (action, slot) = self.actions(crate::actions::Subject::of(app, chosen, same_package_names));
        head.append(&action);
        // under the head, as wide as the page
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.append(&head);
        page.append(&slot);
        (page.upcast(), source)
    }

    /// The pictures, in a strip that scrolls sideways, fetched now; none when the catalogue gives
    /// none over `https`.
    fn screenshots(self: &Rc<Self>, app: &App) -> Option<gtk::Widget> {
        let urls: Vec<String> = app.screenshots.iter().filter(|url| shots::allowed(url)).take(shots::MAX).cloned().collect();
        if urls.is_empty() {
            return None;
        }
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let scroll = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&strip)
            .build();
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 8);
        holder.append(&scroll);
        let failed = text(
            &gettext("Não consegui trazer as fotos agora. Confira a conexão com a internet."),
            &["card-description"],
        );
        failed.set_visible(false);
        holder.append(&failed);
        let cancel = self.page.borrow().clone();
        let left = std::rc::Rc::new(std::cell::Cell::new(urls.len()));
        for (n, url) in urls.into_iter().enumerate() {
            let picture = gtk::Picture::builder()
                .width_request(360)
                .height_request(225)
                .content_fit(gtk::ContentFit::Cover)
                .can_shrink(true)
                .alternative_text(gettext("Foto {} de {}").replacen("{}", &(n + 1).to_string(), 1).replacen("{}", &app.name, 1))
                .build();
            picture.add_css_class("screenshot");
            picture.set_overflow(gtk::Overflow::Hidden);
            strip.append(&picture);
            let (cancel, picture, strip, failed, left) = (cancel.clone(), picture.downgrade(), strip.downgrade(), failed.downgrade(), left.clone());
            glib::spawn_future_local(async move {
                let file = shots::get(&url, &cancel).await;
                if cancel.is_cancelled() {
                    return;
                }
                let (Some(picture), Some(strip), Some(failed)) = (picture.upgrade(), strip.upgrade(), failed.upgrade()) else {
                    return;
                };
                match file.map(gio::File::for_path) {
                    Some(file) => picture.set_file(Some(&file)),
                    None => {
                        strip.remove(&picture);
                        left.set(left.get() - 1);
                        failed.set_visible(left.get() == 0);
                    }
                }
            });
        }
        Some(holder.upcast())
    }

    /// The description as paragraphs and list items; no markup ever.
    fn description(app: &App) -> gtk::Widget {
        let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
        section.add_css_class(layout::SECTION);
        section.set_accessible_role(gtk::AccessibleRole::Group);
        section.update_property(&[gtk::accessible::Property::Label(&gettext("Sobre este aplicativo"))]);
        section.append(&text(&gettext("Sobre este aplicativo"), &["section-title"]));
        if app.description.is_empty() {
            section.append(&text(&gettext("Este aplicativo não tem uma descrição."), &["card-description"]));
        }
        for block in &app.description {
            match block {
                Block::Paragraph(paragraph) => {
                    let paragraph = text(paragraph, &["description-text"]);
                    paragraph.set_max_width_chars(90);
                    section.append(&paragraph);
                }
                Block::Item(item) => section.append(&Self::item(item)),
            }
        }
        section.upcast()
    }

    fn item(item: &str) -> gtk::Widget {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_margin_start(12);
        let dot = gtk::Label::builder().label("•").valign(gtk::Align::Start).build();
        dot.set_accessible_role(gtk::AccessibleRole::Presentation);
        row.append(&dot);
        let item = text(item, &["description-text"]);
        item.set_max_width_chars(90);
        row.append(&item);
        row.upcast()
    }

    /// The card of facts; the size and the version are filled when PackageKit answers.
    fn app_info(self: &Rc<Self>, app: &App, apps: &[App], chosen: &Source, chooser: bool) -> (gtk::Widget, gtk::Label, gtk::Label) {
        let (section, group) = layout::section(&gettext("Informações"));
        let value = |text_: &str| {
            let label = text(text_, &["card-description"]);
            label.set_xalign(1.0);
            label.set_wrap(false);
            label
        };
        let version = value(&gettext("procurando…"));
        let version_line = layout::line(None, &gettext("Versão"), "");
        version_line.end.append(&version);
        let size = value(&gettext("procurando…"));
        let size_line = layout::line(None, &gettext("Tamanho"), "");
        size_line.end.append(&size);
        // with the chooser of the sources, each of them says its own version and size
        if !chooser {
            group.append(&version_line.root);
            group.append(&size_line.root);
        }
        let license = layout::line(None, &gettext("Licença"), "");
        license.end.append(&value(&crate::flatpak_page::license_of(app, chosen)));
        group.append(&license.root);
        if let Some(developer) = &app.developer {
            let line = layout::line(None, &gettext("Desenvolvedor"), "");
            line.end.append(&value(developer));
            group.append(&line.root);
        }
        let site = layout::line(None, &gettext("Site"), "");
        match app.homepage.as_deref().filter(|url| url.starts_with("https://") || url.starts_with("http://")) {
            Some(url) => {
                let open = gtk::Button::with_label(&gettext("Abrir o site"));
                let (url, window) = (url.to_owned(), self.window.clone());
                open.connect_clicked(move |_| {
                    gtk::UriLauncher::new(&url).launch(Some(&window), gio::Cancellable::NONE, |_| {});
                });
                site.end.append(&open);
            }
            None => site.end.append(&value(&gettext("Não informado"))),
        }
        group.append(&site.root);
        // the package, and the apps that come in it too; a Flatpak has no package
        if !chosen.is_flatpak() {
            let others = same_package(apps, app);
            let package = layout::line(None, &gettext("Pacote"), &match others.is_empty() {
                true => String::new(),
                false => gettext("Vem junto com {}. Instalar um deles instala todos.")
                    .replace("{}", &others.iter().map(|app| app.name.as_str()).collect::<Vec<_>>().join(", ")),
            });
            package.end.append(&value(&chosen.package));
            group.append(&package.root);
        }
        self.flatpak_info_lines(app, chosen, chooser, &group);
        (section.upcast(), size, version)
    }

    /// The news of the last versions.
    fn news(releases: &[Release]) -> Option<gtk::Widget> {
        if releases.is_empty() {
            return None;
        }
        let (section, group) = layout::section(&gettext("Novidades"));
        for release in releases {
            let when = release
                .when
                .and_then(|seconds| glib::DateTime::from_unix_utc(seconds).ok())
                .and_then(|date| date.format("%x").ok())
                .map(|date| date.to_string());
            let mut about = when.unwrap_or_default();
            for note in &release.notes {
                if !about.is_empty() {
                    about.push('\n');
                }
                match note {
                    Block::Item(item) => about.push_str(&format!("• {item}")),
                    Block::Paragraph(paragraph) => about.push_str(paragraph),
                }
            }
            let line = layout::line(None, &gettext("Versão {}").replace("{}", &release.version), &about);
            group.append(&line.root);
        }
        Some(section.upcast())
    }

    /// Asks PackageKit the version and the size of the app's package, and fills the two lines.
    pub(crate) fn fill_package(self: &Rc<Self>, package: &str, size: &gtk::Label, version: &gtk::Label, source: Option<&gtk::Label>) {
        let (cancel, pk, name) = (self.page.borrow().clone(), self.pk.clone(), package.to_owned());
        let installed = self.installed_name(package);
        let (size, version, source) = (size.downgrade(), version.downgrade(), source.map(|label| label.downgrade()));
        glib::spawn_future_local(async move {
            let package: Result<Option<Package>, Failure> = match installed {
                Some(package) => Ok(Some(package)),
                None => pk
                    .search_names(&name)
                    .await
                    .map(|found| found.into_iter().find(|package| package.name == name)),
            };
            let sizes: Result<Option<Size>, Failure> = match &package {
                Ok(Some(package)) => pk.sizes(vec![package.id.clone()]).await.map(|mut sizes| sizes.remove(&package.id)),
                Ok(None) => Ok(None),
                Err(error) => Err(error.clone()),
            };
            if cancel.is_cancelled() {
                return;
            }
            let (Some(size), Some(version)) = (size.upgrade(), version.upgrade()) else {
                return;
            };
            match (package, sizes) {
                (Ok(Some(package)), sizes) => {
                    if let Some(source) = source.and_then(|label| label.upgrade()) {
                        source.set_label(&source_name(package.repo()));
                        source.set_visible(true);
                    }
                    version.set_label(&package.version);
                    size.set_label(&match sizes {
                        Ok(Some(sizes)) if package.installed => glib::format_size(sizes.installed).to_string(),
                        Ok(Some(sizes)) => match sizes.download {
                            Some(download) => gettext("Baixa {} e ocupa {}")
                                .replacen("{}", &glib::format_size(download), 1)
                                .replacen("{}", &glib::format_size(sizes.installed), 1),
                            None => glib::format_size(sizes.installed).to_string(),
                        },
                        _ => gettext("não informado"),
                    });
                }
                (Ok(None), _) => {
                    version.set_label(&gettext("não informada"));
                    size.set_label(&gettext("não informado"));
                }
                (Err(_), _) => {
                    version.set_label(&gettext("indisponível"));
                    size.set_label(&gettext("indisponível"));
                }
            }
        });
    }
}

/// The Fonte a repository is, said to a person: Arch's own or the KoemaOS's.
pub(crate) fn source_name(repo: &str) -> String {
    match repo {
        "core" | "extra" | "multilib" => gettext("Do Arch"),
        "koema" => gettext("Do KoemaOS"),
        _ => gettext("Dos repositórios"),
    }
}
