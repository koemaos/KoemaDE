//! The pages of the lists: Início (in its two forms), a category, the results of the search and
//! Instalados, with the states each has when there is nothing to show yet or nothing at all.

use std::{cell::{Cell, RefCell}, collections::HashMap, rc::Rc, time::Duration};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, glib, prelude::*};
use koema_loja::{
    CATEGORIES, featured,
    catalog::App,
    packagekit::{Failure, Package, Size},
};
use koema_painel::layout::{self, Clamp};

use crate::{
    icons::app_icon,
    loja::{Catalog, Loaded, Loja, Packages, Route, category_name},
};

/// The widest a page of tiles goes; a page of text keeps the Painel's column.
pub const WIDE: i32 = 1000;
/// How many cards a category page puts up at a time.
const BATCH: usize = 90;
/// How many results the list shows: past it the person writes more.
const MOST_RESULTS: usize = 50;
/// How long the search of the other packages waits after the typing, in milliseconds.
const OTHERS_DELAY: u64 = 400;

pub fn column() -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, layout::SECTION_GAP);
    column.add_css_class("page");
    column
}

/// `column` in a page that scrolls, as wide as `max` allows.
pub fn scrolled(column: &gtk::Box, max: i32) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&Clamp::new(column, max + 2 * layout::MARGIN))
        .build()
}

pub fn text(label: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// A short text that stays on one line, as a badge or a value at the end of a row.
pub fn tag(label: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder().label(label).build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// A line of the name of an app or of a package, cut with an ellipsis where it does not fit.
fn one_line(label: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// What a page says when it has nothing to show: what happened and what to do, in the middle of
/// the page.
pub fn status(icon: &str, title: &str, about: &str) -> gtk::Widget {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    page.set_valign(gtk::Align::Center);
    page.set_halign(gtk::Align::Center);
    page.set_vexpand(true);
    page.set_margin_start(32);
    page.set_margin_end(32);
    page.set_accessible_role(gtk::AccessibleRole::Group);
    let image = layout::icon(icon);
    image.set_pixel_size(64);
    image.add_css_class("status-icon");
    page.append(&image);
    let title = text(title, &["status-title"]);
    title.set_justify(gtk::Justification::Center);
    title.set_xalign(0.5);
    page.append(&title);
    let about = text(about, &["page-about"]);
    about.set_justify(gtk::Justification::Center);
    about.set_xalign(0.5);
    about.set_max_width_chars(56);
    page.append(&about);
    page.upcast()
}

fn count_text(n: usize) -> String {
    ngettext("{} aplicativo", "{} aplicativos", n as u32).replace("{}", &n.to_string())
}

impl Loja {
    /// The page that says why there is no catalogue to show, when there is none.
    pub fn catalog_notice(&self) -> Option<gtk::Widget> {
        match &*self.catalog.borrow() {
            Catalog::Ready(_) => None,
            Catalog::Loading => Some(status(
                "emblem-synchronizing-symbolic",
                &gettext("Carregando os aplicativos"),
                &gettext("A Loja está lendo a lista de aplicativos. Isso leva só alguns segundos."),
            )),
            Catalog::Missing => Some(status(
                "dialog-warning-symbolic",
                &gettext("A lista de aplicativos não está neste computador"),
                &gettext(
                    "Sem ela a Loja não tem o que mostrar. Ela vem no pacote archlinux-appstream-data: \
                     peça a quem cuida do computador para instalá-lo e abra a Loja de novo.",
                ),
            )),
            Catalog::Unreadable(_) => Some(status(
                "dialog-warning-symbolic",
                &gettext("Não consegui ler a lista de aplicativos"),
                &gettext(
                    "O arquivo dela está estragado ou incompleto. Feche e abra a Loja de novo; \
                     se continuar assim, atualize o sistema pelo Painel de Configurações.",
                ),
            )),
        }
    }

    /// The line that says PackageKit gave no answer, when that is so.
    pub fn packages_notice(&self) -> Option<gtk::Label> {
        let said = match &*self.packages.borrow() {
            Packages::Absent => gettext(
                "Não consegui saber o que está instalado: o serviço de pacotes do sistema não respondeu. \
                 Feche e abra a Loja de novo e tente outra vez.",
            ),
            Packages::Failed(_) => gettext(
                "Não consegui saber o que está instalado: o serviço de pacotes do sistema deu um erro. \
                 Tente de novo daqui a pouco.",
            ),
            _ => return None,
        };
        Some(text(&said, &["page-notice"]))
    }

    // the cards ---------------------------------------------------------------------------

    /// A tile of the form A: the icon over the name and the summary.
    pub(crate) fn tile(self: &Rc<Self>, app: &App) -> gtk::Widget {
        let tile = gtk::Box::new(gtk::Orientation::Vertical, 8);
        tile.add_css_class("tile");
        tile.set_size_request(136, -1);
        let icon = app_icon(&self.textures, app, 64);
        icon.set_halign(gtk::Align::Center);
        tile.append(&icon);
        let name = one_line(&app.name, &["tile-name"]);
        name.set_xalign(0.5);
        tile.append(&name);
        let summary = gtk::Label::builder()
            .label(&app.summary)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .justify(gtk::Justification::Center)
            .max_width_chars(14)
            .build();
        summary.add_css_class("tile-summary");
        tile.append(&summary);
        let stars = self.stars_slot(app, 12);
        stars.set_halign(gtk::Align::Center);
        tile.append(&stars);
        if let Some(sources) = self.card_sources(app, 0.5) {
            tile.append(&sources);
        }
        tile.upcast()
    }

    /// A small card: the icon at the left, the name over the summary.
    fn card(self: &Rc<Self>, app: &App) -> gtk::Widget {
        let card = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        card.add_css_class("app-card");
        card.append(&app_icon(&self.textures, app, 48));
        let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
        words.set_valign(gtk::Align::Center);
        words.set_hexpand(true);
        words.append(&one_line(&app.name, &["app-name"]));
        words.append(&one_line(&app.summary, &["app-summary"]));
        words.append(&self.stars_slot(app, 12));
        if let Some(sources) = self.card_sources(app, 0.0) {
            words.append(&sources);
        }
        card.append(&words);
        card.upcast()
    }

    /// A grid of the apps `picks` of `loaded`, each as `make` draws it; activating one opens its
    /// page. The arrows move over the grid, one Tab stop in all.
    fn grid(
        self: &Rc<Self>,
        loaded: &Rc<Loaded>,
        picks: &[usize],
        per_line: u32,
        make: fn(&Rc<Self>, &App) -> gtk::Widget,
    ) -> Grid {
        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .min_children_per_line(1)
            .max_children_per_line(per_line)
            .column_spacing(8)
            .row_spacing(8)
            .valign(gtk::Align::Start)
            .build();
        let ids: Rc<RefCell<Vec<String>>> = Rc::default();
        let weak = Rc::downgrade(self);
        let opened = ids.clone();
        flow.connect_child_activated(move |_, child| {
            if let (Some(loja), Some(id)) = (weak.upgrade(), opened.borrow().get(child.index() as usize).cloned().filter(|id| !id.is_empty())) {
                loja.go(Route::App(id));
            }
        });
        let grid = Grid { flow, ids };
        grid.push(self, loaded, picks, make);
        grid
    }

    // Início ------------------------------------------------------------------------------

    pub fn home_page(self: &Rc<Self>) -> gtk::Widget {
        let Some(loaded) = self.loaded() else {
            return status("dialog-warning-symbolic", &gettext("Sem aplicativos"), "");
        };
        // the Controle parental leaves nothing of the catalogue to this account
        if loaded.apps.is_empty() && self.loaded_all().is_some_and(|all| !all.apps.is_empty()) {
            return status(
                "changes-prevent-symbolic",
                &gettext("Nenhum aplicativo liberado para esta conta"),
                &gettext("Quem administra o computador escolheu o que esta conta pode ver na Loja."),
            );
        }
        let column = column();
        column.append(&layout::page_head(
            &gettext("Início"),
            &gettext("Aplicativos para o seu computador, escolhidos para você começar."),
        ));
        let mut rows = Vec::new();
        let list = koema_loja::destaques_list();
        // the three Destaques side by side: the first of the project's list not installed yet
        let installed = |app: &App| self.is_installed(app);
        let picks = featured(&loaded.apps, &list, &installed, 3);
        if !picks.is_empty() {
            let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
            section.add_css_class(layout::SECTION);
            section.set_accessible_role(gtk::AccessibleRole::Group);
            section.append(&self.row_head(&gettext("Destaques"), None));
            section.append(&self.fixed_row(&loaded, &picks, 3, Self::destaque, &mut rows).flow);
            column.append(&section);
        }
        // with the Flatpak Fonte on, the most installed apps of Flathub (the day's list)
        if let Some(popular) = self.popular_section(&loaded, &mut rows) {
            column.append(&popular);
        }
        for category in CATEGORIES {
            let picks = koema_loja::in_row(&loaded.apps, &list, category);
            if picks.is_empty() {
                continue;
            }
            let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
            section.add_css_class(layout::SECTION);
            section.set_accessible_role(gtk::AccessibleRole::Group);
            section.append(&self.row_head(&category_name(category), Some(category)));
            let shown: Vec<usize> = picks.into_iter().take(6).collect();
            section.append(&self.fixed_row(&loaded, &shown, 6, Self::tile, &mut rows).flow);
            column.append(&section);
        }
        let page = scrolled(&column, WIDE);
        // the rows are fitted when the page's width changes, once it is laid out
        let rows = Rc::new(rows);
        page.hadjustment().connect_page_size_notify(move |_| {
            let rows = rows.clone();
            glib::idle_add_local_once(move || rows.iter().for_each(|fit| fit()));
        });
        page.upcast()
    }

    /// The title of a row, and at its end "Ver tudo" of a category.
    pub(crate) fn row_head(self: &Rc<Self>, title: &str, category: Option<&'static str>) -> gtk::Box {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.add_css_class("section-head");
        let title_label = text(title, &["row-title"]);
        title_label.set_accessible_role(gtk::AccessibleRole::Heading);
        title_label.set_hexpand(true);
        head.append(&title_label);
        if let Some(category) = category {
            let all = gtk::Button::with_label(&gettext("Ver tudo"));
            all.add_css_class("flat");
            all.add_css_class("row-all");
            all.update_property(&[gtk::accessible::Property::Label(
                &gettext("Ver tudo em {}").replace("{}", &category_name(category)),
            )]);
            let weak = Rc::downgrade(self);
            all.connect_clicked(move |_| {
                if let Some(loja) = weak.upgrade() {
                    loja.go(Route::Category(category));
                }
            });
            head.append(&all);
        }
        head
    }

    /// One row of `slots` cards of the same width, whole: the cards of `picks`, then empty places
    /// up to `slots`, and no more of them than whole rows fit in the width (never half a card, and
    /// at least one), which what it adds to `rows` works out. Activating a card opens its page.
    pub(crate) fn fixed_row(
        self: &Rc<Self>,
        loaded: &Rc<Loaded>,
        picks: &[usize],
        slots: usize,
        make: fn(&Rc<Self>, &App) -> gtk::Widget,
        rows: &mut Vec<Box<dyn Fn()>>,
    ) -> Grid {
        let grid = self.grid(loaded, picks, slots as u32, make);
        let flow = &grid.flow;
        // the empty places keep a row of fewer apps as wide in each card as a full one
        for _ in picks.len()..slots {
            let empty = gtk::Box::new(gtk::Orientation::Vertical, 0);
            flow.append(&empty);
            if let Some(cell) = empty.parent().and_downcast::<gtk::FlowBoxChild>() {
                cell.set_focusable(false);
                cell.set_sensitive(false);
                cell.add_css_class("empty-place");
            }
            grid.ids.borrow_mut().push(String::new());
        }
        let limit = Rc::new(Cell::new(slots));
        let shown = limit.clone();
        flow.set_filter_func(move |child| (child.index() as usize) < shown.get());
        rows.push(Box::new(glib::clone!(
            #[weak]
            flow,
            move || {
                // as wide as the widest card: the row's cards are all of that width
                let mut nat = 1;
                let mut child = flow.first_child();
                while let Some(card) = child {
                    nat = nat.max(card.measure(gtk::Orientation::Horizontal, -1).1);
                    child = card.next_sibling();
                }
                let (width, space) = (flow.width(), flow.column_spacing() as i32);
                let columns = (((width + space) / (nat + space)).max(1) as usize).min(slots);
                let whole = columns * (slots / columns);
                if whole != limit.replace(whole) {
                    flow.invalidate_filter();
                }
            }
        )));
        grid
    }

    /// A Destaque: the whole card is the button; a big icon, the name and the summary on the
    /// accent's surface.
    fn destaque(self: &Rc<Self>, app: &App) -> gtk::Widget {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
        card.add_css_class("destaque");
        let icon = app_icon(&self.textures, app, 80);
        icon.set_halign(gtk::Align::Center);
        card.append(&icon);
        let name = one_line(&app.name, &["destaque-name"]);
        name.set_xalign(0.5);
        card.append(&name);
        let summary = one_line(&app.summary, &["destaque-summary"]);
        summary.set_xalign(0.5);
        card.append(&summary);
        if let Some(sources) = self.card_sources(app, 0.5) {
            card.append(&sources);
        }
        card.upcast()
    }

    // a category --------------------------------------------------------------------------

    pub fn category_page(self: &Rc<Self>, category: &'static str) -> gtk::Widget {
        let Some(loaded) = self.loaded() else {
            return status("dialog-warning-symbolic", &gettext("Sem aplicativos"), "");
        };
        let picks: Vec<usize> = (0..loaded.apps.len())
            .filter(|&at| koema_loja::in_category(&loaded.apps[at], category))
            .collect();
        let column = column();
        column.append(&layout::page_head(&category_name(category), &count_text(picks.len())));
        let grid = self.grid(&loaded, &picks[..picks.len().min(BATCH)], 3, Self::card);
        column.append(&grid.flow);
        if picks.len() > BATCH {
            let more = gtk::Button::with_label(&gettext("Mostrar mais"));
            more.set_halign(gtk::Align::Start);
            let (weak, loaded, shown) = (Rc::downgrade(self), loaded.clone(), Cell::new(BATCH));
            let (picks, grid, button) = (picks, grid, more.downgrade());
            more.connect_clicked(move |_| {
                let Some(loja) = weak.upgrade() else { return };
                let to = (shown.get() + BATCH).min(picks.len());
                grid.push(&loja, &loaded, &picks[shown.get()..to], Self::card);
                shown.set(to);
                if to == picks.len()
                    && let Some(button) = button.upgrade()
                {
                    button.set_visible(false);
                }
            });
            column.append(&more);
        }
        scrolled(&column, WIDE).upcast()
    }

    // the results -------------------------------------------------------------------------

    /// A row of a list of apps: the icon, the name over the summary, and at the end what `end`
    /// puts there.
    pub fn app_row(self: &Rc<Self>, app: &App, end: Option<&gtk::Widget>) -> gtk::ListBoxRow {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.add_css_class("app-row");
        row.append(&app_icon(&self.textures, app, 40));
        let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        words.append(&one_line(&app.name, &["card-name"]));
        words.append(&one_line(&app.summary, &["card-description"]));
        words.append(&self.stars_slot(app, 12));
        row.append(&words);
        if let Some(end) = end {
            end.set_valign(gtk::Align::Center);
            row.append(end);
        }
        let row = gtk::ListBoxRow::builder().child(&row).build();
        row.set_widget_name(&app.id);
        row.add_css_class("app-row-holder");
        row.update_property(&[
            gtk::accessible::Property::Label(&app.name),
            gtk::accessible::Property::Description(&app.summary),
        ]);
        row
    }

    /// A list in a card whose rows open the page of the app each stands for.
    pub fn app_list(self: &Rc<Self>, ids: Vec<String>) -> gtk::ListBox {
        let list = gtk::ListBox::new();
        list.add_css_class("results-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        // a hairline between two rows, as the cards of the Painel have
        list.set_header_func(|row, before| {
            let line = before.map(|_| {
                let line = gtk::Separator::new(gtk::Orientation::Horizontal);
                line.add_css_class("hairline");
                line
            });
            row.set_header(line.as_ref());
        });
        let weak = Rc::downgrade(self);
        list.connect_row_activated(move |_, row| {
            if let (Some(loja), Some(id)) = (weak.upgrade(), ids.get(row.index() as usize).filter(|id| !id.is_empty())) {
                loja.go(Route::App(id.clone()));
            }
        });
        list
    }

    pub fn results_page(self: &Rc<Self>, query: &str) -> gtk::Widget {
        let Some(loaded) = self.loaded() else {
            return status("dialog-warning-symbolic", &gettext("Sem aplicativos"), "");
        };
        let hits = loaded.index.search(query);
        let column = column();
        let title = gettext("Resultados para «{}»").replace("{}", query);
        let about = match hits.len() {
            0 => String::new(),
            n if n > MOST_RESULTS => gettext("{} aplicativos achados; aqui estão os {} primeiros. Escreva mais uma palavra para afinar.")
                .replacen("{}", &n.to_string(), 1)
                .replacen("{}", &MOST_RESULTS.to_string(), 1),
            n => count_text(n),
        };
        column.append(&layout::page_head(&title, &about));
        let mut nothing = None;
        if hits.is_empty() {
            let none = status(
                "edit-find-symbolic",
                &gettext("Não achei nenhum aplicativo assim"),
                &gettext(
                    "Confira se está escrito certo ou tente uma palavra mais simples, \
                     como o que o aplicativo faz (por exemplo, foto ou música).",
                ),
            );
            none.set_vexpand(false);
            column.append(&none);
            nothing = Some(none.upcast());
        } else {
            let ids: Vec<String> = hits.iter().take(MOST_RESULTS).map(|hit| loaded.apps[hit.app].id.clone()).collect();
            let list = self.app_list(ids);
            for hit in hits.iter().take(MOST_RESULTS) {
                let app = &loaded.apps[hit.app];
                list.append(&self.app_row(app, self.installed_badge(app).as_ref()));
            }
            let card = layout::Group::new();
            card.root.append(&list);
            column.append(&card.root);
        }
        if query.chars().count() >= 2 {
            column.append(&self.other_packages(query, &loaded));
        }
        if let Some(aur) = self.aur_results(query, &loaded, nothing) {
            column.append(&aur);
        }
        scrolled(&column, crate::views::WIDE).upcast()
    }

    /// "Instalado", or what the Fila is doing, at the end of the row of an app.
    pub fn installed_badge(&self, app: &App) -> Option<gtk::Widget> {
        Some(self.source_badges(app))
    }

    /// The group "Outros pacotes": packages with no entry in the catalogue (`git`, `htop`), asked of
    /// PackageKit a moment after the typing stops.
    fn other_packages(self: &Rc<Self>, query: &str, loaded: &Rc<Loaded>) -> gtk::Widget {
        let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
        section.add_css_class(layout::SECTION);
        section.set_accessible_role(gtk::AccessibleRole::Group);
        section.append(&text(&gettext("Outros pacotes"), &["section-title"]));
        let waiting = text(&gettext("Procurando outros pacotes…"), &["page-about"]);
        section.append(&waiting);
        let (cancel, pk, query) = (self.page.borrow().clone(), self.pk.clone(), query.to_owned());
        let (weak, section_ref, waiting) = (Rc::downgrade(self), section.downgrade(), waiting.downgrade());
        let loaded = loaded.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(OTHERS_DELAY)).await;
            if cancel.is_cancelled() {
                return;
            }
            let said = pk.search_names(&query).await;
            if cancel.is_cancelled() {
                return;
            }
            let (Some(loja), Some(section), Some(waiting)) = (weak.upgrade(), section_ref.upgrade(), waiting.upgrade()) else {
                return;
            };
            section.remove(&waiting);
            match said {
                Err(Failure::Absent) => {
                    section.append(&text(
                        &gettext(
                            "Não consegui procurar: o serviço de pacotes do sistema não respondeu. \
                             Tente de novo daqui a pouco.",
                        ),
                        &["page-about"],
                    ));
                }
                Err(Failure::Failed(_)) => {
                    section.append(&text(
                        &gettext("Não consegui procurar: o serviço de pacotes do sistema deu um erro."),
                        &["page-about"],
                    ));
                }
                Ok(packages) => {
                    // the packages of the apps are shown as apps, above
                    // (the packages of the apps this account may not see are theirs too)
                    let whole = loja.loaded_all().unwrap_or_else(|| loaded.clone());
                    let own: std::collections::HashSet<&str> = whole.apps.iter().map(|a| a.package.as_str()).collect();
                    // a package with no entry in the catalogue has no rating: it is for the account
                    // that may see what has none
                    // one that came from the AUR is in "Do AUR" (with the AUR on): one line each
                    let from_aur = if crate::aur_source::source_on(&loja.config_dir) { crate::aur_search::aur_names().await } else { Default::default() };
                    let others: Vec<&Package> = packages
                        .iter()
                        .filter(|p| !own.contains(p.name.as_str()) && !from_aur.contains(&p.name) && koema_loja::policy::shows_unrated())
                        .collect();
                    if others.is_empty() {
                        section.set_visible(false);
                        return;
                    }
                    // each opens the small page of the package
                    let names: Vec<String> = others.iter().take(20).map(|package| package.name.clone()).collect();
                    let list = gtk::ListBox::new();
                    list.add_css_class("results-list");
                    list.set_selection_mode(gtk::SelectionMode::None);
                    for package in others.iter().take(20) {
                        let row = gtk::ListBoxRow::builder().child(&loja.package_row(package)).build();
                        row.add_css_class("app-row-holder");
                        row.update_property(&[
                            gtk::accessible::Property::Label(&package.name),
                            gtk::accessible::Property::Description(&package.summary),
                        ]);
                        list.append(&row);
                    }
                    let weak = Rc::downgrade(&loja);
                    list.connect_row_activated(move |_, row| {
                        if let (Some(loja), Some(name)) = (weak.upgrade(), names.get(row.index() as usize)) {
                            loja.go(Route::Package(name.clone()));
                        }
                    });
                    let card = layout::Group::new();
                    card.root.append(&list);
                    section.append(&card.root);
                }
            }
        });
        section.upcast()
    }

    /// A package with no entry in the catalogue: its name and version over what it is.
    fn package_row(&self, package: &Package) -> gtk::Widget {
        let line = layout::line(None, &package.name, &package.summary);
        let version = tag(&package.version, &["card-description"]);
        line.heading.append(&version);
        line.end.append(&self.badge(&package.name));
        line.root.upcast()
    }

    // Instalados --------------------------------------------------------------------------

    pub fn installed_page(self: &Rc<Self>) -> gtk::Widget {
        // what is installed stays here whatever the account may see of the catalogue; what it may
        // not see says so
        let Some(loaded) = self.loaded_all() else {
            return status("dialog-warning-symbolic", &gettext("Sem aplicativos"), "");
        };
        let missing = match &*self.packages.borrow() {
            Packages::Loading => Some(status(
                "emblem-synchronizing-symbolic",
                &gettext("Procurando o que está instalado"),
                &gettext("A Loja está perguntando ao sistema. Isso leva só alguns segundos."),
            )),
            Packages::Absent => Some(status(
                "dialog-warning-symbolic",
                &gettext("O serviço de pacotes do sistema não respondeu"),
                &gettext(
                    "A Loja precisa dele para saber o que está instalado. \
                     Feche e abra a Loja de novo e tente outra vez.",
                ),
            )),
            Packages::Failed(_) => Some(status(
                "dialog-warning-symbolic",
                &gettext("O serviço de pacotes do sistema deu um erro"),
                &gettext("Tente de novo daqui a pouco."),
            )),
            Packages::Ready(_) => None,
        };
        if let Some(missing) = missing {
            return missing;
        }
        let aur_installed = self.aur_installed();
        let mut mine: Vec<(usize, Package)> = loaded
            .apps
            .iter()
            .enumerate()
            .filter_map(|(at, app)| Some((at, self.installed_package(app)?)))
            .collect();
        mine.sort_by_key(|(at, _)| *at);
        let flatpaks = self.flatpak_installed_section(&loaded);
        if mine.is_empty() && flatpaks.is_none() {
            let nothing = status(
                "folder-download-symbolic",
                &gettext("Nenhum aplicativo instalado por aqui ainda"),
                &gettext("Os aplicativos que você instalar pela Loja aparecem nesta página, com o espaço que cada um ocupa."),
            );
            if !self.has_foreign() {
                return nothing;
            }
            // a package no repository has may be the AUR's, which is known in a moment
            let column = column();
            column.append(&layout::page_head(&gettext("Instalados"), ""));
            column.append(&nothing);
            column.append(&aur_installed);
            aur_installed.bind_property("visible", &nothing, "visible").sync_create().invert_boolean().build();
            return scrolled(&column, crate::views::WIDE).upcast();
        }
        let column = column();
        column.append(&layout::page_head(&gettext("Instalados"), &count_text(mine.len() + flatpaks.as_ref().map_or(0, |(_, count, _)| *count))));
        if mine.is_empty() {
            // only Flatpaks or packages of the AUR are installed
            if let Some((flatpaks, ..)) = flatpaks {
                column.append(&flatpaks);
            }
            column.append(&aur_installed);
            return scrolled(&column, crate::views::WIDE).upcast();
        }
        // the order: by name, or by the space each takes
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        bar.append(&tag(&gettext("Ordenar por"), &["card-description"]));
        let order = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        order.add_css_class("linked");
        order.add_css_class("segmented");
        let by_name = gtk::ToggleButton::with_label(&gettext("Nome"));
        let by_size = gtk::ToggleButton::with_label(&gettext("Tamanho"));
        by_size.set_group(Some(&by_name));
        by_name.set_active(true);
        order.append(&by_name);
        order.append(&by_size);
        bar.append(&order);
        let total = tag("", &["card-description"]);
        total.set_hexpand(true);
        total.set_halign(gtk::Align::End);
        total.set_xalign(1.0);
        bar.append(&total);
        column.append(&bar);
        let card = layout::Group::new();
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.root.append(&holder);
        column.append(&card.root);
        let flatpak_bytes = flatpaks.as_ref().map_or(0, |(_, _, bytes)| *bytes);
        if let Some((flatpaks, ..)) = flatpaks {
            column.append(&flatpaks);
        }
        column.append(&aur_installed);

        let sizes: Rc<RefCell<HashMap<String, Size>>> = Rc::default();
        let mine = Rc::new(mine);
        let fill = Rc::new({
            let (weak, loaded, mine, sizes) = (Rc::downgrade(self), loaded.clone(), mine.clone(), sizes.clone());
            let (holder, total, by_size) = (holder.clone(), total.clone(), by_size.clone());
            move || {
                let Some(loja) = weak.upgrade() else { return };
                while let Some(child) = holder.first_child() {
                    holder.remove(&child);
                }
                let sizes = sizes.borrow();
                let size_of = |package: &Package| sizes.get(&package.id).map(|s| s.installed);
                let mut shown: Vec<&(usize, Package)> = mine.iter().collect();
                if by_size.is_active() {
                    shown.sort_by_key(|(_, package)| std::cmp::Reverse(size_of(package)));
                }
                let ids = shown.iter().map(|(at, _)| loaded.apps[*at].id.clone()).collect();
                let list = loja.app_list(ids);
                // the apps of one package are one package on the disk: its size is said once, and
                // the others say whom they come with, so that the total adds up
                let mut first_of: HashMap<&str, &str> = HashMap::new();
                for (at, package) in shown {
                    let app = &loaded.apps[*at];
                    let size = match (first_of.get(package.id.as_str()), size_of(package)) {
                        (Some(first), _) => gettext("junto com {}").replace("{}", first),
                        (None, Some(bytes)) => glib::format_size(bytes).to_string(),
                        (None, None) => gettext("calculando…"),
                    };
                    first_of.entry(package.id.as_str()).or_insert(app.name.as_str());
                    let end = tag(&size, &["card-description"]);
                    let end = limited_end(app, end.upcast());
                    list.append(&loja.app_row(app, Some(&end)));
                }
                holder.append(&list);
                let mut counted = std::collections::HashSet::new();
                // the Flatpaks' own sizes are in the total too
                let sum: u64 = flatpak_bytes + mine.iter().filter(|(_, p)| counted.insert(p.id.clone())).filter_map(|(_, p)| size_of(p)).sum::<u64>();
                total.set_label(&match sizes.len() {
                    0 => String::new(),
                    _ => gettext("Ocupam {} no total").replace("{}", &glib::format_size(sum)),
                });
            }
        });
        fill();
        for button in [&by_name, &by_size] {
            let fill = fill.clone();
            button.connect_toggled(move |button| {
                if button.is_active() {
                    fill();
                }
            });
        }
        // the sizes come when PackageKit has them
        let (cancel, pk, ids) = (
            self.page.borrow().clone(),
            self.pk.clone(),
            mine.iter().map(|(_, p)| p.id.clone()).collect::<Vec<_>>(),
        );
        glib::spawn_future_local(async move {
            let said = pk.sizes(ids).await;
            if cancel.is_cancelled() {
                return;
            }
            if let Ok(said) = said {
                *sizes.borrow_mut() = said;
                fill();
            }
        });
        scrolled(&column, crate::views::WIDE).upcast()
    }
}

/// The end of the row of an installed app: with "Limitado nesta conta" before it when the account's
/// Controle parental does not let the account see the app in the catalogue.
pub fn limited_end(app: &App, end: gtk::Widget) -> gtk::Widget {
    if koema_loja::policy::shows(&koema_loja::policy::control(), app) {
        return end;
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&tag(&gettext("Limitado nesta conta"), &["card-badge"]));
    row.append(&end);
    row.upcast()
}

/// A grid of cards and the id of the app each is, in order.
pub struct Grid {
    pub flow: gtk::FlowBox,
    ids: Rc<RefCell<Vec<String>>>,
}

impl Grid {
    fn push(&self, loja: &Rc<Loja>, loaded: &Rc<Loaded>, picks: &[usize], make: fn(&Rc<Loja>, &App) -> gtk::Widget) {
        for &at in picks {
            let app = &loaded.apps[at];
            self.ids.borrow_mut().push(app.id.clone());
            self.flow.append(&make(loja, app));
            if let Some(child) = self.flow.last_child().and_downcast::<gtk::FlowBoxChild>() {
                child.set_widget_name(&app.id);
                child.update_property(&[
                    gtk::accessible::Property::Label(&app.name),
                    gtk::accessible::Property::Description(&app.summary),
                ]);
            }
        }
    }
}

/// Space, Return and Enter turn a switch, as in the Painel.
pub fn switch_keys(switch: &gtk::Switch) {
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("space|Return|KP_Enter"),
        Some(gtk::ActivateAction::get()),
    ));
    switch.add_controller(keys);
}
