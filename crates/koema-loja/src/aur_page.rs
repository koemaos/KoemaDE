//! The page of an AUR package: what the AUR says of it and, at the top where every package page has
//! it, the one button. The button opens one window of the Loja ("Receita da comunidade (AUR)"): what
//! the checker found, what changed since the recipe the person accepted, a "Ver a receita" that shows
//! every file as plain text (the hidden characters shown by the library's marks and never
//! interpreted), and the "Instalar" that accepts exactly what was seen. Then the dependencies' recipes
//! are shown the same way, one by one, and only then the Fila builds and installs.

use std::{cell::{Cell, RefCell}, collections::HashMap, rc::{Rc, Weak}};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, glib, prelude::*};
use koema_aur::{Choice, Error, Needs, Package as AurPackage, Recipe, Review, Severity, deps::Where, marks::visible};
use koema_loja::{
    aur_run::{self, Job, key, only_to_build},
    install::Kind,
    pacman::Pacman,
    queue::{End, Handle, Icon, Run, Spec, State},
    repo::{self, Request},
};
use koema_painel::layout;

use crate::{
    aur_source::{aur, source_on},
    loja::{Loja, Packages, Route},
    views::{column, scrolled, status, tag, text},
};

/// The longest line the text view is given: a longer one is shown in pieces (each starts with `↪`), so
/// that a file made of one huge line cannot freeze the window.
const CHUNK: usize = 300;

thread_local! {
    static FLOW: RefCell<Option<Flow>> = const { RefCell::new(None) };
    /// The package whose recipe changed while the person was reading: its page says so once.
    static CHANGED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What the person asked for and is being walked through: the recipes of the dependencies to see, and
/// the choices made on the way. It lives in the window's thread, and goes when another package is looked at.
struct Flow {
    name: String,
    base: String,
    answers: Vec<(String, String)>,
    /// The dependencies whose recipes are still to be seen, by package name.
    pending: Vec<String>,
}

/// What the worker brings: the AUR's word on the package, its recipe and what the checker says of it.
struct Reviewed {
    info: AurPackage,
    recipe: Recipe,
    review: Review,
    /// A repository has this name: it is the system's, and a recipe cannot take its place.
    system: bool,
}

/// What the handlers of the page share.
struct Ctx {
    loja: Weak<Loja>,
    info: AurPackage,
    recipe: Rc<Recipe>,
    review: Rc<Review>,
    system: bool,
    /// Where what went wrong is said.
    alerts: gtk::Box,
    /// What the recipe needs, as last seen; whoever shows it is in `watchers`.
    needs: RefCell<NeedsState>,
    watchers: RefCell<Vec<Box<dyn Fn(&Rc<Ctx>) -> bool>>>,
}

enum NeedsState {
    Waiting,
    Failed(String),
    Ready(Needs),
}

impl Loja {
    pub fn aur_page(self: &Rc<Self>, name: &str) -> gtk::Widget {
        let column = column();
        if let Some(back) = self.back_button() {
            column.append(&back);
        }
        if !source_on(&self.config_dir) {
            column.append(&status(
                "dialog-information-symbolic",
                &gettext("O AUR está desligado"),
                &gettext("Para ver pacotes do AUR, ligue o AUR em Configurações."),
            ));
            return scrolled(&column, crate::views::WIDE).upcast();
        }
        let body = gtk::Box::new(gtk::Orientation::Vertical, layout::SECTION_GAP);
        body.append(&status(
            "emblem-synchronizing-symbolic",
            &gettext("Buscando a receita de {}").replace("{}", &visible(name)),
            &gettext("Isso leva só alguns segundos."),
        ));
        column.append(&body);
        // another package than the one being walked through ends that walk
        FLOW.with(|flow| {
            let mut flow = flow.borrow_mut();
            if flow.as_ref().is_some_and(|f| f.name != name && !f.pending.iter().any(|p| p == name)) {
                *flow = None;
            }
        });
        let (cancel, weak, name) = (self.page.borrow().clone(), Rc::downgrade(self), name.to_owned());
        glib::spawn_future_local(async move {
            let (asked, stop) = (name.clone(), cancel.clone());
            let loaded = gio::spawn_blocking(move || load(&asked, &stop)).await;
            if cancel.is_cancelled() {
                return;
            }
            let (Some(loja), Some(body)) = (weak.upgrade(), body.downgrade().upgrade()) else { return };
            while let Some(child) = body.first_child() {
                body.remove(&child);
            }
            match loaded {
                Ok(Ok(reviewed)) => loja.render_aur(&body, reviewed),
                Ok(Err(why)) => body.append(&status("dialog-warning-symbolic", &gettext("Não consegui abrir a receita"), &why)),
                Err(_) => body.append(&status("dialog-warning-symbolic", &gettext("Não consegui abrir a receita"), &gettext("Tente de novo daqui a pouco."))),
            }
        });
        scrolled(&column, crate::views::WIDE).upcast()
    }

    fn render_aur(self: &Rc<Self>, body: &gtk::Box, reviewed: Reviewed) {
        let Reviewed { info, recipe, review, system } = reviewed;
        let system = system || self.protection.borrow().can_remove(&info.name) == Some(false);
        let recipe = Rc::new(recipe);
        let ctx = Rc::new(Ctx {
            loja: Rc::downgrade(self),
            info: info.clone(),
            recipe: recipe.clone(),
            review: Rc::new(review),
            system,
            alerts: gtk::Box::new(gtk::Orientation::Vertical, 8),
            needs: RefCell::new(NeedsState::Waiting),
            watchers: RefCell::default(),
        });
        clear(&ctx);
        // the button is at the head, where every package page has it; the Fila's line goes under it
        let (head, action) = self.aur_head(&info);
        body.append(&head);
        let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        if system {
            body.append(&text(
                &gettext("{} já está nos repositórios do sistema. Uma receita do AUR não pode tomar o lugar dele, e por isso a Loja não oferece instalar esta.")
                    .replace("{}", &visible(&info.name)),
                &["page-notice"],
            ));
        }
        body.append(&slot);
        body.append(&ctx.alerts);
        let changed = CHANGED.with(|changed| changed.borrow_mut().take()).is_some_and(|name| name == info.name);
        if changed {
            alert(&ctx, &gettext("A receita mudou enquanto você lia. Esta é a nova: leia outra vez antes de aceitar."));
        }
        if let Some(banner) = banner(&info.name) {
            body.append(&banner);
        }
        body.append(&facts(&info));
        let needs = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.append(&needs);
        self.fill_needs(&needs, &ctx);
        self.watch_actions(&ctx, &action, &slot);
        // the recipe changed under the person's eyes: the window comes back, saying so
        if changed && !system {
            let said = gettext("A receita mudou enquanto você lia. Esta é a nova: leia outra vez antes de aceitar.");
            self.open_recipe(&ctx, &gettext("Instalar"), Some(said));
        }
    }

    /// The top: the name and version, the badge of the Fonte and the state of the package, and the
    /// buttons (the second thing returned) at its right, as on the other pages.
    fn aur_head(self: &Rc<Self>, info: &AurPackage) -> (gtk::Widget, gtk::Box) {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        let title = text(&visible(&info.name), &["page-title"]);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        words.append(&title);
        words.append(&text(&info.description, &["page-about"]));
        let badges = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        badges.set_margin_top(8);
        badges.append(&tag(&gettext("AUR, receita da comunidade"), &["card-badge"]));
        badges.append(&tag(&info.version, &["card-badge"]));
        badges.append(&self.badge(&info.name));
        words.append(&badges);
        head.append(&words);
        let action = gtk::Box::new(gtk::Orientation::Vertical, 8);
        action.set_valign(gtk::Align::Center);
        head.append(&action);
        (head.upcast(), action)
    }

    /// The window of the recipe: the sentence of what accepting means, what the checker found, what
    /// changed, "Ver a receita" with the files, and Cancelar or `yes`. `yes` goes on as the accept
    /// button of the page did: the recipe is fetched again and must be exactly this one.
    fn open_recipe(self: &Rc<Self>, ctx: &Rc<Ctx>, yes: &str, notice: Option<String>) {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        if let Some(notice) = notice {
            content.append(&text(&notice, &["page-notice"]));
        }
        content.append(&text(
            &gettext("Ao aceitar, você diz que quer montar este programa neste computador. A senha de administrador será pedida na hora de instalar."),
            &["description-text"],
        ));
        // what the Loja picked where several packages serve, with "Trocar"
        let picks = Picks::new();
        content.append(&picks.holder());
        watch(ctx, {
            let picks = picks.clone();
            move |ctx| match &*ctx.needs.borrow() {
                _ if !picks.alive() => false,
                NeedsState::Ready(needs) => {
                    picks.show(ctx, &needs.choices);
                    true
                }
                _ => true,
            }
        });
        // the files are put together when first asked for, by the button or by a finding's line
        let files = Rc::new(RefCell::new(HashMap::new()));
        let recipe = gtk::Box::new(gtk::Orientation::Vertical, 0);
        recipe.set_visible(false);
        let reveal: Rc<dyn Fn()> = {
            let (recipe_box, files, ctx) = (recipe.clone(), files.clone(), ctx.clone());
            Rc::new(move || {
                if recipe_box.first_child().is_none() {
                    recipe_box.append(&recipe_files(&ctx.review, &ctx.recipe, &files));
                }
                recipe_box.set_visible(true);
            })
        };
        // an update: what changed comes first, it is what the person came to see
        if let Some(change) = changes(&ctx.review) {
            content.append(&change);
        }
        content.append(&findings(&ctx.review, &files, &reveal));
        let see = gtk::Button::with_label(&gettext("Ver a receita"));
        see.set_halign(gtk::Align::Start);
        see.update_property(&[gtk::accessible::Property::Description(&gettext("Mostra os arquivos da receita, um por um."))]);
        see.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
        {
            let (recipe, reveal) = (recipe.clone(), reveal.clone());
            see.connect_clicked(move |see| {
                let open = !recipe.is_visible();
                if open {
                    reveal();
                } else {
                    recipe.set_visible(false);
                }
                see.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
            });
        }
        content.append(&see);
        content.append(&recipe);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&content)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(480)
            .build();
        let go = {
            let ctx = ctx.clone();
            crate::sheet::Choice::yes(yes, move || {
                let ctx = ctx.clone();
                glib::spawn_future_local(async move { accept_and_go(ctx).await });
            })
        };
        let choices = vec![go, crate::sheet::Choice::new(&gettext("Cancelar"), || {})];
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&scroll);
        if let Some(card) = self.open_card(&gettext("Receita da comunidade (AUR)"), &body, choices) {
            card.ready();
        }
    }
}

/// The banner of a dependency's page: whose it is.
fn banner(name: &str) -> Option<gtk::Widget> {
    FLOW.with(|flow| {
        let flow = flow.borrow();
        let flow = flow.as_ref().filter(|f| f.pending.iter().any(|p| p == name))?;
        let left = flow.pending.len() - flow.pending.iter().position(|p| p == name).unwrap_or(0);
        Some(
            text(
                &ngettext(
                    "Este pacote é uma dependência de {name}. Falta ver só esta receita. Depois de aceitar, a Loja segue.",
                    "Este pacote é uma dependência de {name}. Faltam {n} receitas para ver, contando esta. Depois de aceitar, a Loja segue.",
                    left as u32,
                )
                .replace("{n}", &left.to_string())
                .replace("{name}", &visible(&flow.name)),
                &["page-notice"],
            )
            .upcast(),
        )
    })
}

fn paragraph(said: &str) -> gtk::Widget {
    let label = text(said, &["description-text"]);
    label.set_margin_top(8);
    label.set_margin_bottom(8);
    label.set_margin_start(16);
    label.set_margin_end(16);
    label.upcast()
}

fn date(seconds: i64) -> String {
    glib::DateTime::from_unix_local(seconds).ok().and_then(|when| when.format("%x").ok()).map(|s| s.to_string()).unwrap_or_default()
}

fn now() -> i64 {
    glib::real_time() / 1_000_000
}

/// The AUR's word on the package, one fact to a line.
fn facts(info: &AurPackage) -> gtk::Widget {
    let (section, group) = layout::section(&gettext("O que o AUR diz"));
    let put = |name: String, said: String| {
        let line = layout::line(None, &name, "");
        line.end.append(&tag(&said, &["card-description"]));
        group.append(&line.root);
    };
    put(
        gettext("Mantenedor"),
        info.maintainer.clone().unwrap_or_else(|| gettext("Ninguém: o pacote está sem dono")),
    );
    put(gettext("Votos"), info.votes.to_string());
    put(gettext("Última mudança"), date(info.last_modified));
    if let Some(when) = info.out_of_date {
        put(gettext("Desatualizado"), gettext("Marcado em {}").replace("{}", &date(when)));
    }
    section.upcast()
}

/// The files of the recipe: which ones run, where the sources come from, and each file folded.
fn recipe_files(review: &Review, recipe: &Recipe, files: &Rc<RefCell<HashMap<String, FileView>>>) -> gtk::Widget {
    let (section, group) = layout::section(&gettext("Os arquivos da receita"));
    let runs: Vec<String> = review.runs.iter().map(|name| visible(name)).collect();
    if !runs.is_empty() {
        group.append(&paragraph(&gettext("Estes arquivos rodam no computador: {}.").replace("{}", &runs.join(", "))));
    }
    if !review.hosts.is_empty() {
        let hosts: Vec<String> = review.hosts.iter().map(|host| visible(host)).collect();
        group.append(&paragraph(&gettext("Os arquivos do programa vêm de: {}.").replace("{}", &hosts.join(", "))));
    }
    for (at, file) in recipe.files.iter().enumerate() {
        group.append(&file_view(file, at < 2 || runs.contains(&visible(&file.name)), files));
    }
    section.upcast()
}

/// What the checker found, most serious first, with the caveat; each finding leads to its line.
fn findings(review: &Review, files: &Rc<RefCell<HashMap<String, FileView>>>, reveal: &Rc<dyn Fn()>) -> gtk::Widget {
    let (section, group) = layout::section(&gettext("O que a leitura automática achou"));
    let count = review.findings.len() as u32;
    let said = match count {
        0 => gettext("A leitura não achou nada."),
        n => ngettext("A leitura achou {} coisa para você olhar.", "A leitura achou {} coisas para você olhar.", n).replace("{}", &n.to_string()),
    };
    group.append(&paragraph(&format!("{said} {}", Review::caveat())));
    for finding in &review.findings {
        let place = match (finding.file.is_empty(), finding.line) {
            (true, _) => String::new(),
            (false, 0) => gettext("Em {}.").replace("{}", &visible(&finding.file)),
            (false, line) => gettext("Em {}, linha {}.").replacen("{}", &visible(&finding.file), 1).replacen("{}", &line.to_string(), 1),
        };
        let about = [finding.detail.clone(), place].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        let line = layout::line(None, &finding.title, &about);
        let (label, class) = match finding.severity {
            Severity::Danger => (gettext("Perigo"), "warning"),
            Severity::Warning => (gettext("Atenção"), "warning"),
            Severity::Info => (gettext("Aviso"), "card-description"),
        };
        line.heading.append(&tag(&label, &["card-badge", class]));
        // a screen reader enters the line and hears "Perigo: Acessa chaves…", then the explanation;
        // the code comes after, when it reads the line's text
        line.root.update_property(&[
            gtk::accessible::Property::Label(&gettext("{}: {}").replacen("{}", &label, 1).replacen("{}", &finding.title, 1)),
            gtk::accessible::Property::Description(&about),
        ]);
        if !finding.excerpt.is_empty() {
            let excerpt = text(&finding.excerpt, &["monospace", "card-description"]);
            excerpt.set_selectable(true);
            line.text.append(&excerpt);
        }
        if !finding.file.is_empty() && finding.line > 0 {
            let go = gtk::Button::with_label(&gettext("Ver a linha"));
            go.set_valign(gtk::Align::Center);
            go.update_property(&[gtk::accessible::Property::Label(&gettext("Ver a linha de: {}").replace("{}", &finding.title))]);
            let (files, reveal, file, number) = (files.clone(), reveal.clone(), finding.file.clone(), finding.line);
            go.connect_clicked(move |_| {
                reveal();
                // the files were just shown: the line is looked for once they are on the screen
                let (files, file) = (files.clone(), file.clone());
                glib::idle_add_local_once(move || {
                    if let Some(view) = files.borrow().get(&file) {
                        view.show_line(number);
                    }
                });
            });
            line.end.append(&go);
        }
        group.append(&line.root);
    }
    section.upcast()
}

/// What changed since the recipe the person accepted, as a difference.
fn changes(review: &Review) -> Option<gtk::Widget> {
    let change = review.change.as_ref()?;
    let (section, group) = layout::section(&gettext("O que mudou desde a receita que você aceitou"));
    let head = gettext("A receita aceita era da versão {}; esta é da {}.").replacen("{}", &change.from_version, 1).replacen("{}", &change.to_version, 1);
    group.append(&paragraph(&head));
    if change.maintainer_changed {
        group.append(&paragraph(&gettext("O mantenedor também mudou desde então.")));
    }
    if change.identical {
        group.append(&paragraph(&gettext("Os arquivos da receita são os mesmos.")));
    } else {
        group.append(&plain_view(&change.diff, &gettext("Diferença entre a receita aceita e esta")));
    }
    Some(section.upcast())
}

/// A box of text of fixed width that can be read, selected and scrolled, never edited.
fn plain_view(shown: &str, label: &str) -> gtk::Widget {
    let (_, scroll) = text_view(&cut_lines(shown).0, label);
    scroll.set_margin_start(16);
    scroll.set_margin_end(16);
    scroll.set_margin_bottom(8);
    scroll.upcast()
}

fn text_view(shown: &str, label: &str) -> (gtk::TextView, gtk::ScrolledWindow) {
    let view = gtk::TextView::new();
    view.set_editable(false);
    view.set_monospace(true);
    view.set_cursor_visible(true);
    view.set_wrap_mode(gtk::WrapMode::None);
    view.set_left_margin(10);
    view.set_top_margin(8);
    view.set_bottom_margin(8);
    view.update_property(&[gtk::accessible::Property::Label(label)]);
    view.buffer().set_text(shown);
    let scroll = gtk::ScrolledWindow::builder().child(&view).min_content_height(220).max_content_height(480).propagate_natural_height(true).build();
    (view, scroll)
}

/// The text as lines no longer than `CHUNK`, and where each of its own lines starts in the result.
fn cut_lines(shown: &str) -> (String, Vec<i32>) {
    let mut out = String::with_capacity(shown.len() + shown.len() / CHUNK + 16);
    let mut starts = Vec::new();
    let mut display = 0;
    for (at, line) in shown.split('\n').enumerate() {
        if at > 0 {
            out.push('\n');
        }
        starts.push(display);
        let mut chars = line.chars().peekable();
        let mut first = true;
        loop {
            if !first {
                out.push_str("\n↪ ");
                display += 1;
            }
            first = false;
            out.extend(chars.by_ref().take(CHUNK));
            if chars.peek().is_none() {
                break;
            }
        }
        display += 1;
    }
    (out, starts)
}

/// One file of the recipe, folded; its text is put in the view only when it is opened.
struct FileView {
    expander: gtk::Expander,
    view: Rc<RefCell<Option<(gtk::TextView, Vec<i32>)>>>,
}

impl FileView {
    /// Opens the file and puts the cursor on `line`, which it also scrolls to.
    fn show_line(&self, line: u32) {
        self.expander.set_expanded(true);
        let Some((view, starts)) = &*self.view.borrow() else { return };
        let Some(at) = starts.get(line as usize - 1) else { return };
        let buffer = view.buffer();
        if let Some(start) = buffer.iter_at_line(*at) {
            let mut end = start;
            end.forward_to_line_end();
            buffer.select_range(&start, &end);
            let mark = buffer.create_mark(None, &start, true);
            view.scroll_mark_onscreen(&mark);
            buffer.delete_mark(&mark);
            view.grab_focus();
        }
    }
}

/// An expander named for the file, size and hint; the text of the file goes in when it is first opened.
fn file_view(file: &koema_aur::File, open: bool, files: &Rc<RefCell<HashMap<String, FileView>>>) -> gtk::Widget {
    let name = visible(&file.name);
    let size = glib::format_size(file.data.len() as u64);
    let mut title = format!("{name} · {size}");
    if file.exec {
        title = format!("{title} · {}", gettext("pode ser executado"));
    }
    let expander = gtk::Expander::new(Some(&title));
    expander.set_margin_start(16);
    expander.set_margin_end(16);
    expander.set_margin_top(4);
    expander.set_margin_bottom(4);
    let slot = Rc::new(RefCell::new(None));
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    expander.set_child(Some(&holder));
    let (bytes, label) = (file.data.clone(), gettext("Arquivo {}").replace("{}", &name));
    let (holder_ref, slot_ref) = (holder.clone(), slot.clone());
    let fill = move || {
        if slot_ref.borrow().is_some() {
            return;
        }
        let (shown, starts) = cut_lines(&koema_aur::marks::visible_bytes(&bytes));
        let (view, scroll) = text_view(&shown, &label);
        holder_ref.append(&scroll);
        *slot_ref.borrow_mut() = Some((view, starts));
    };
    let fill = Rc::new(fill);
    {
        let fill = fill.clone();
        expander.connect_expanded_notify(move |expander| {
            if expander.is_expanded() {
                fill();
            }
        });
    }
    expander.set_expanded(open);
    fill_if(&expander, &fill);
    files.borrow_mut().insert(file.name.clone(), FileView { expander: expander.clone(), view: slot });
    expander.upcast()
}

fn fill_if(expander: &gtk::Expander, fill: &Rc<impl Fn() + 'static>) {
    if expander.is_expanded() {
        fill();
    }
}

/// The worker: what the AUR says, the recipe, and what the checker makes of it.
fn load(name: &str, cancel: &gio::Cancellable) -> Result<Reviewed, String> {
    let aur = aur();
    let say = |e: Error| e.to_string();
    let info = aur.info(&[name], cancel).map_err(say)?.into_iter().find(|p| p.name == name);
    let Some(info) = info else {
        return Err(gettext("O AUR não tem um pacote chamado {}. Ele pode ter sido apagado.").replace("{}", &visible(name)));
    };
    let recipe = aur.fetch(&info.base, cancel).map_err(say)?;
    // a copy that no longer matches its record counts as none: the recipe is seen as a first one
    let previous = aur.accepted(&info.base).unwrap_or(None);
    let review = aur.review(&recipe, Some(&info), previous.as_ref(), now()).map_err(say)?;
    let system = koema_aur::updates::in_repositories(&info.name);
    Ok(Reviewed { info, recipe, review, system })
}

// the walk from the recipe to the Fila ---------------------------------------------------------

impl Loja {
    /// What the package needs, said before the person accepts anything.
    fn fill_needs(self: &Rc<Self>, holder: &gtk::Box, ctx: &Rc<Ctx>) {
        let (section, group) = layout::section(&gettext("O que ele precisa"));
        holder.append(&section);
        let picks = Picks::new();
        let (lines, marker) = (RefCell::new(Vec::<gtk::Widget>::new()), holder.downgrade());
        group.append(&picks.holder());
        watch(ctx, move |ctx| {
            if marker.upgrade().is_none() || !picks.alive() {
                return false;
            }
            for line in lines.take() {
                group.remove(&line);
            }
            let mut said = Vec::new();
            match &*ctx.needs.borrow() {
                NeedsState::Waiting => said.push(gettext("Vendo do que ele precisa…")),
                NeedsState::Failed(why) => said.push(gettext("Não consegui ver do que ele precisa: {}").replace("{}", why)),
                NeedsState::Ready(needs) => {
                    said = needs_lines(needs, &ctx.recipe);
                    picks.show(ctx, &needs.choices);
                }
            }
            // the picks come after what is said of the needs
            group.remove(&picks.holder());
            for line in said {
                let line = paragraph(&line);
                group.append(&line);
                lines.borrow_mut().push(line);
            }
            group.append(&picks.holder());
            true
        });
        load_needs(ctx);
    }

    fn installed_map(&self) -> HashMap<String, koema_loja::packagekit::Package> {
        match &*self.packages.borrow() {
            Packages::Ready(have) => have.clone(),
            _ => HashMap::new(),
        }
    }

    /// The buttons that follow the Fila and PackageKit: Instalar (which opens the window of the recipe),
    /// or the line of the Fila, or Atualizar and Remover.
    fn watch_actions(self: &Rc<Self>, ctx: &Rc<Ctx>, action: &gtk::Box, slot: &gtk::Box) {
        let built = Rc::new(RefCell::new(String::new()));
        let (ctx, action, slot) = (ctx.clone(), action.downgrade(), slot.downgrade());
        let fill = move || -> bool {
            let (Some(loja), Some(action), Some(slot)) = (ctx.loja.upgrade(), action.upgrade(), slot.upgrade()) else { return false };
            loja.fill_aur_actions(&ctx, &action, &slot, &built);
            true
        };
        fill();
        self.watch_page(fill);
    }

    fn fill_aur_actions(self: &Rc<Self>, ctx: &Rc<Ctx>, action: &gtk::Box, slot: &gtk::Box, built: &RefCell<String>) {
        let name = ctx.info.name.clone();
        let pending = self.queue.of(&key(&name)).filter(|task| task.state().active() || matches!(task.state(), State::Failed { .. }));
        let installed = match &*self.packages.borrow() {
            Packages::Ready(have) => Some(have.contains_key(&name)),
            _ => None,
        };
        // the installed version too: an update that ended leaves no offer behind
        let version = self.installed_name(&name).map(|package| package.version);
        // a request that ended badly stays in the Fila, but the page offers the button again
        let busy = pending.as_ref().is_some_and(|task| task.state().active());
        let state = format!("{:?}", (pending.as_ref().map(|task| task.id), busy, installed, self.protection.borrow().can_remove(&name), version));
        if *built.borrow() == state {
            return;
        }
        *built.borrow_mut() = state;
        let had_focus = action.focus_child().is_some() || slot.focus_child().is_some();
        for parent in [action, slot] {
            while let Some(child) = parent.first_child() {
                parent.remove(&child);
            }
        }
        slot.set_visible(pending.is_some());
        action.set_visible(!busy);
        if let Some(task) = pending {
            let card = layout::Group::new();
            card.append(&self.task_line(&task, had_focus));
            slot.append(&card.root);
            if busy {
                return;
            }
        }
        match installed {
            Some(true) => {
                // a newer recipe: the window shows what changed, then the yes
                if let Some(have) = self.installed_name(&name).filter(|_| !ctx.system) {
                    self.offer_update(ctx, action, have.version);
                }
                if self.protection.borrow().can_remove(&name) == Some(true) {
                    let remove = gtk::Button::with_label(&gettext("Remover"));
                    let ctx = ctx.clone();
                    remove.connect_clicked(move |_| {
                        if let Some(loja) = ctx.loja.upgrade() {
                            loja.aur_remove(&ctx.info.name);
                        }
                    });
                    action.append(&remove);
                }
            }
            // the name is the system's: nothing to accept
            Some(false) | None if ctx.system => {}
            Some(false) | None => {
                let go = gtk::Button::with_label(&gettext("Instalar"));
                go.add_css_class("primary");
                go.set_sensitive(installed.is_some());
                let ctx = ctx.clone();
                go.connect_clicked(move |button| {
                    // the keyboard is on the button, whatever pressed it: it comes back here
                    button.grab_focus();
                    if let Some(loja) = ctx.loja.upgrade() {
                        loja.open_recipe(&ctx, &gettext("Instalar"), None);
                    }
                });
                action.append(&go);
            }
        }
        if had_focus {
            let weak = action.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(action) = weak.upgrade() {
                    if let Some(button) = crate::sheet::last_button(action.upcast_ref()) {
                        button.grab_focus();
                    }
                }
            });
        }
    }

    /// When the recipe on the page has a newer version than the installed `have` (compared as pacman
    /// does, off the main loop), puts "Atualizar" first among the buttons: it opens the same window.
    fn offer_update(self: &Rc<Self>, ctx: &Rc<Ctx>, action: &gtk::Box, have: String) {
        let (version, cancel) = (ctx.info.version.clone(), self.page.borrow().clone());
        let (ctx, action) = (ctx.clone(), action.clone());
        glib::spawn_future_local(async move {
            let (new, old) = (version.clone(), have.clone());
            let order = gio::spawn_blocking(move || koema_aur::updates::vercmp(&new, &old)).await;
            if cancel.is_cancelled() || !matches!(order, Ok(Ok(std::cmp::Ordering::Greater))) {
                return;
            }
            let go = gtk::Button::with_label(&gettext("Atualizar"));
            go.add_css_class("primary");
            let note = gettext("Há uma versão nova no AUR: a instalada é {old} e a receita é {new}.").replace("{old}", &visible(&have)).replace("{new}", &visible(&version));
            go.update_property(&[gtk::accessible::Property::Description(&note)]);
            go.connect_clicked(move |button| {
                button.grab_focus();
                if let Some(loja) = ctx.loja.upgrade() {
                    loja.open_recipe(&ctx, &gettext("Atualizar"), None);
                }
            });
            action.prepend(&go);
            let note = text(&note, &["card-description"]);
            note.set_max_width_chars(30);
            note.set_xalign(0.5);
            note.set_justify(gtk::Justification::Center);
            action.insert_child_after(&note, Some(&go));
        });
    }

    /// Removing an AUR package is the repositories' removal, in the Fila with the AUR as its Fonte;
    /// when it is gone the library forgets what the person accepted.
    fn aur_remove(self: &Rc<Self>, name: &str) {
        let Some(package) = self.installed_name(name) else { return };
        let have: std::collections::HashSet<String> = self.installed_map().keys().cloned().collect();
        let request = Request {
            kind: Kind::Remove,
            name: name.to_owned(),
            title: name.to_owned(),
            installed_id: Some(package.id),
            installed: Rc::new(move |n| have.contains(n)),
            protection: self.protection.borrow().clone(),
            also: Vec::new(),
            more: Vec::new(),
        };
        let (client, owner) = (self.pk.clone(), name.to_owned());
        let run: Run = Box::new(move |handle: Handle| {
            Box::pin(async move {
                let end = repo::go(client.clone(), request, handle).await;
                if matches!(end, End::Done(_)) {
                    forget_when_gone(&client, &owner).await;
                }
                end
            })
        });
        self.queue.add(Spec {
            title: name.to_owned(),
            icon: Icon { file: None, name: Some("package-x-generic".to_owned()) },
            source: gettext("AUR"),
            key: key(name),
            removing: true,
            from: koema_loja::queue::Origin::Outside,
            run,
        });
    }
}

/// The record of a base is forgotten when none of the packages it made is installed any more.
async fn forget_when_gone(client: &koema_loja::packagekit::Client, name: &str) {
    let Ok(have) = client.installed().await else { return };
    let (aur, name) = (aur(), name.to_owned());
    let _ = gio::spawn_blocking(move || {
        let Ok(records) = aur.accepted_records() else { return };
        for record in records.iter().filter(|r| r.packages.contains(&name)) {
            if !record.packages.iter().any(|p| have.iter().any(|h| &h.name == p)) {
                let _ = aur.forget(&record.base);
            }
        }
    })
    .await;
}

/// What is said of the needs before anything is accepted: how many recipes are to be seen, what comes
/// from the repositories, what is only for building, and what stops it.
fn needs_lines(needs: &Needs, recipe: &Recipe) -> Vec<String> {
    let mut lines = Vec::new();
    let to_see: Vec<&str> = needs.aur.iter().filter(|n| !n.accepted).map(|n| n.name.as_str()).collect();
    let seen = needs.aur.iter().filter(|n| n.accepted).count();
    match (to_see.len(), seen) {
        (0, 0) => lines.push(gettext("Não precisa de nada de outras receitas do AUR.")),
        (0, _) => lines.push(gettext("Precisa de pacotes do AUR, e você já aceitou as receitas deles.")),
        (n, _) => lines.push(
            ngettext(
                "Precisa de {} pacote do AUR além deste: {}. A Loja vai mostrar a receita dele para você ler e aceitar antes de montar qualquer coisa. Pode haver outras depois dessa.",
                "Precisa de {} pacotes do AUR além deste: {}. A Loja vai mostrar a receita de cada um para você ler e aceitar antes de montar qualquer coisa. Pode haver outras depois dessas.",
                n as u32,
            )
            .replacen("{}", &n.to_string(), 1)
            .replacen("{}", &to_see.join(", "), 1),
        ),
    }
    if !needs.repo.is_empty() {
        let building = only_to_build(recipe, &needs.repo);
        let mut said = gettext("Dos repositórios, a Loja vai instalar antes: {}.").replace("{}", &needs.repo.join(", "));
        if !building.is_empty() {
            said = format!("{said} {}", gettext("Só servem para montar: {}. No fim a Loja pergunta se você quer removê-los.").replace("{}", &building.join(", ")));
        }
        lines.push(said);
    }
    if !needs.missing.is_empty() {
        lines.push(gettext("Não achei em lugar nenhum: {}. Sem isso o pacote não monta.").replace("{}", &needs.missing.join(", ")));
    }
    if !needs.cycles.is_empty() {
        lines.push(gettext("As receitas precisam umas das outras em círculo, e por isso a Loja não monta."));
    }
    if needs.truncated {
        lines.push(gettext("A lista de dependências é grande demais para a Loja seguir."));
    }
    lines
}

/// What the Loja picked (or the person answered) for `choice.need`, in one line.
fn pick_text(choice: &Choice) -> String {
    let from = match choice.options.iter().find(|o| o.name == choice.picked).map(|o| &o.from) {
        Some(Where::Aur { .. }) => gettext("do AUR"),
        _ => gettext("dos repositórios"),
    };
    gettext("Para {}: {} ({})").replacen("{}", &visible(&choice.need), 1).replacen("{}", &visible(&choice.picked), 1).replacen("{}", &from, 1)
}

/// One option of the list "Trocar" opens: the name and where it comes from, and for the AUR the votes
/// and whether it was flagged out of date.
fn option_text(option: &koema_aur::deps::Candidate) -> String {
    match &option.from {
        Where::Repo => gettext("{}, dos repositórios").replace("{}", &visible(&option.name)),
        Where::Aur { votes, out_of_date, .. } => {
            let mut said = ngettext("{}, do AUR, {} voto", "{}, do AUR, {} votos", *votes)
                .replacen("{}", &visible(&option.name), 1)
                .replacen("{}", &votes.to_string(), 1);
            if *out_of_date {
                said = format!("{said}, {}", gettext("marcado como desatualizado"));
            }
            said
        }
    }
}

// the needs, shown by the page and by the window, and the picks with "Trocar" -------------------

/// `show` runs now, and again whenever the needs change, until it says `false`.
fn watch(ctx: &Rc<Ctx>, show: impl Fn(&Rc<Ctx>) -> bool + 'static) {
    if show(ctx) {
        ctx.watchers.borrow_mut().push(Box::new(show));
    }
}

fn publish(ctx: &Rc<Ctx>, state: NeedsState) {
    *ctx.needs.borrow_mut() = state;
    notify(ctx);
}

fn notify(ctx: &Rc<Ctx>) {
    let watchers = ctx.watchers.take();
    let kept: Vec<_> = watchers.into_iter().filter(|show| show(ctx)).collect();
    ctx.watchers.borrow_mut().splice(0..0, kept);
}

/// What the answers of the walk are so far (the same for the window of every recipe of it).
fn answers_now() -> Vec<(String, String)> {
    FLOW.with(|flow| flow.borrow().as_ref().map(|f| f.answers.clone()).unwrap_or_default())
}

/// Asks what the recipe needs, with the answers so far, and tells whoever shows it.
fn load_needs(ctx: &Rc<Ctx>) {
    let Some(loja) = ctx.loja.upgrade() else { return };
    let (recipe, cancel, have, answers) = (ctx.recipe.clone(), loja.page.borrow().clone(), loja.installed_map(), answers_now());
    let ctx = ctx.clone();
    glib::spawn_future_local(async move {
        let said = aur_run::needs(&aur(), &Pacman::system(), &recipe, &have, &answers, &cancel).await;
        if cancel.is_cancelled() {
            return;
        }
        publish(&ctx, match said {
            Ok(needs) => NeedsState::Ready(needs),
            Err(error) => NeedsState::Failed(error.to_string()),
        });
    });
}

/// The person's answer for `need`: it joins the answers of the walk, and the line says it at once.
fn answer(ctx: &Rc<Ctx>, need: &str, picked: &str) {
    FLOW.with(|flow| {
        let mut flow = flow.borrow_mut();
        let flow = flow.get_or_insert_with(|| Flow { name: ctx.info.name.clone(), base: ctx.info.base.clone(), answers: Vec::new(), pending: Vec::new() });
        flow.answers.retain(|(n, _)| n != need);
        flow.answers.push((need.to_owned(), picked.to_owned()));
    });
    if let NeedsState::Ready(needs) = &mut *ctx.needs.borrow_mut() {
        for choice in needs.choices.iter_mut().filter(|c| c.need == need) {
            choice.picked = picked.to_owned();
        }
    }
    notify(ctx);
    // what the answer brings with it (another package's needs) is asked again
    load_needs(ctx);
}

/// The lines "Para {need}: {picked}" with a "Trocar" each, in a box that is part of a page or window.
struct Picks {
    holder: gtk::Box,
    rows: RefCell<Vec<PickRow>>,
}

struct PickRow {
    need: String,
    options: Vec<koema_aur::deps::Candidate>,
    line: gtk::Label,
    radios: Vec<gtk::ToggleButton>,
    /// The radios are being set by the code, not by the person.
    quiet: Rc<Cell<bool>>,
}

impl Picks {
    fn new() -> Rc<Self> {
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 8);
        holder.set_visible(false);
        Rc::new(Self { holder, rows: RefCell::default() })
    }

    fn holder(&self) -> gtk::Box {
        self.holder.clone()
    }

    fn alive(&self) -> bool {
        self.holder.parent().is_some()
    }

    /// The rows for `choices`: made again when the options changed, else only said again (so that the
    /// keyboard stays where it is).
    fn show(&self, ctx: &Rc<Ctx>, choices: &[Choice]) {
        let same = {
            let rows = self.rows.borrow();
            rows.len() == choices.len() && rows.iter().zip(choices).all(|(row, choice)| row.need == choice.need && row.options == choice.options)
        };
        if same {
            for (row, choice) in self.rows.borrow().iter().zip(choices) {
                row.line.set_label(&pick_text(choice));
                row.quiet.set(true);
                for (radio, option) in row.radios.iter().zip(&row.options) {
                    radio.set_active(option.name == choice.picked);
                }
                row.quiet.set(false);
            }
            return;
        }
        while let Some(child) = self.holder.first_child() {
            self.holder.remove(&child);
        }
        self.rows.borrow_mut().clear();
        self.holder.set_visible(!choices.is_empty());
        if choices.is_empty() {
            return;
        }
        let said = text(
            &gettext("Mais de um pacote serve para o que este programa precisa. A Loja escolheu um de cada; você pode trocar."),
            &["description-text"],
        );
        said.set_margin_top(8);
        said.set_margin_start(16);
        said.set_margin_end(16);
        self.holder.append(&said);
        for choice in choices {
            let (widget, row) = pick_row(ctx, choice);
            self.holder.append(&widget);
            self.rows.borrow_mut().push(row);
        }
    }
}

fn pick_row(ctx: &Rc<Ctx>, choice: &Choice) -> (gtk::Box, PickRow) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.set_margin_start(16);
    column.set_margin_end(16);
    column.set_margin_bottom(8);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let line = text(&pick_text(choice), &["description-text"]);
    line.set_hexpand(true);
    top.append(&line);
    let change = gtk::Button::with_label(&gettext("Trocar"));
    change.set_valign(gtk::Align::Center);
    change.update_property(&[gtk::accessible::Property::Description(&gettext("Trocar o pacote para {}").replace("{}", &visible(&choice.need)))]);
    change.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
    top.append(&change);
    column.append(&top);
    // the list: one toggle to each package that serves, the current one marked
    let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    list.set_accessible_role(gtk::AccessibleRole::RadioGroup);
    list.update_property(&[gtk::accessible::Property::Label(&gettext("Pacotes que servem para {}").replace("{}", &visible(&choice.need)))]);
    list.set_margin_start(12);
    list.set_visible(false);
    list.add_css_class("closes-on-esc");
    let quiet = Rc::new(Cell::new(false));
    let mut radios: Vec<gtk::ToggleButton> = Vec::new();
    let weak = Rc::downgrade(ctx);
    let close = {
        let (list, change) = (list.clone(), change.clone());
        Rc::new(move || {
            list.set_visible(false);
            change.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
            change.grab_focus();
        })
    };
    for option in &choice.options {
        // a toggle button of a group is radio-like, and each one is reached with Tab
        let radio = gtk::ToggleButton::new();
        let (mark, name) = (gtk::Image::from_icon_name("object-select-symbolic"), gtk::Label::new(Some(&option_text(option))));
        let inside = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inside.append(&mark);
        inside.append(&name);
        radio.set_child(Some(&inside));
        radio.update_property(&[gtk::accessible::Property::Label(&option_text(option))]);
        radio.add_css_class("flat");
        radio.set_halign(gtk::Align::Start);
        mark.set_opacity(0.0);
        // the current one is marked in the picture too, not only for the screen reader
        radio.connect_toggled(move |radio| mark.set_opacity(if radio.is_active() { 1.0 } else { 0.0 }));
        if let Some(first) = radios.first() {
            radio.set_group(Some(first));
        }
        radio.set_active(option.name == choice.picked);
        let (weak, need, name, quiet, close) = (weak.clone(), choice.need.clone(), option.name.clone(), quiet.clone(), close.clone());
        radio.connect_toggled(move |radio| {
            if !radio.is_active() || quiet.get() {
                return;
            }
            let Some(ctx) = weak.upgrade() else { return };
            close();
            answer(&ctx, &need, &name);
        });
        list.append(&radio);
        radios.push(radio);
    }
    // Esc closes the list and not the window (the window asks the list first)
    let actions = gio::SimpleActionGroup::new();
    let closer = gio::SimpleAction::new("close", None);
    {
        let close = close.clone();
        closer.connect_activate(move |_, _| close());
    }
    actions.add_action(&closer);
    list.insert_action_group("pick", Some(&actions));
    {
        let (list, radios) = (list.clone(), radios.clone());
        change.connect_clicked(move |change| {
            let open = !list.is_visible();
            list.set_visible(open);
            change.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
            if open {
                if let Some(radio) = radios.iter().find(|r| r.is_active()).or(radios.first()) {
                    radio.grab_focus();
                }
            }
        });
    }
    column.append(&list);
    (column, PickRow { need: choice.need.clone(), options: choice.options.clone(), line, radios, quiet })
}

/// The accept button: the recipe is fetched once more, and only if it is still exactly what was seen
/// (by digest) is it recorded as accepted; then the walk goes on.
async fn accept_and_go(ctx: Rc<Ctx>) {
    let Some(loja) = ctx.loja.upgrade() else { return };
    let cancel = loja.page.borrow().clone();
    let (base, seen_digest) = (ctx.info.base.clone(), ctx.recipe.digest.clone());
    let (recipe, info) = ((*ctx.recipe).clone(), ctx.info.clone());
    let accepted = gio::spawn_blocking(move || {
        let aur = aur();
        let again = aur.fetch(&base, &gio::Cancellable::new()).map_err(|e| e.to_string())?;
        if again.digest != seen_digest {
            return Ok(false);
        }
        // exactly what was seen: the copy of the page, not a new one
        aur.accept(&recipe, info.maintainer.as_deref(), now()).map(|_| true).map_err(|e| e.to_string())
    })
    .await;
    if cancel.is_cancelled() {
        return;
    }
    match accepted {
        Ok(Ok(true)) => {
            FLOW.with(|flow| {
                let mut flow = flow.borrow_mut();
                // what the person answered before accepting stays
                let kept = flow.as_ref().filter(|f| f.name == ctx.info.name).map(|f| f.answers.clone()).unwrap_or_default();
                match flow.as_mut().filter(|f| f.pending.iter().any(|p| p == &ctx.info.name)) {
                    Some(flow) => flow.pending.retain(|p| p != &ctx.info.name),
                    None => *flow = Some(Flow { name: ctx.info.name.clone(), base: ctx.info.base.clone(), answers: kept, pending: Vec::new() }),
                }
            });
            continue_walk(&loja, &ctx).await;
        }
        Ok(Ok(false)) => {
            CHANGED.with(|changed| *changed.borrow_mut() = Some(ctx.info.name.clone()));
            loja.show(Route::Aur(ctx.info.name.clone()));
        }
        Ok(Err(why)) => alert(&ctx, &gettext("Não consegui guardar o que você aceitou: {} Nada foi instalado.").replace("{}", &why)),
        Err(_) => alert(&ctx, &gettext("Não consegui guardar o que você aceitou. Nada foi instalado.")),
    }
}

/// Nothing is said, and no space is kept for it.
fn clear(ctx: &Ctx) {
    while let Some(child) = ctx.alerts.first_child() {
        ctx.alerts.remove(&child);
    }
    ctx.alerts.set_visible(false);
}

fn alert(ctx: &Ctx, said: &str) {
    clear(ctx);
    ctx.alerts.append(&text(said, &["page-notice"]));
    ctx.alerts.set_visible(true);
}

/// After an acceptance: what is still to be seen or chosen, or the Fila.
async fn continue_walk(loja: &Rc<Loja>, ctx: &Rc<Ctx>) {
    let Some((name, base, answers)) = FLOW.with(|f| f.borrow().as_ref().map(|f| (f.name.clone(), f.base.clone(), f.answers.clone()))) else { return };
    let aur = aur();
    let root = {
        let (aur, base) = (aur.clone(), base.clone());
        gio::spawn_blocking(move || aur.accepted(&base)).await
    };
    let Ok(Ok(Some(root))) = root else {
        return alert(ctx, &gettext("A receita aceita não pôde ser lida de volta. Nada foi instalado."));
    };
    let cancel = loja.page.borrow().clone();
    let have = loja.installed_map();
    let needs = match aur_run::needs(&aur, &Pacman::system(), &root.recipe, &have, &answers, &cancel).await {
        Ok(needs) => needs,
        Err(error) => return alert(ctx, &gettext("Não consegui ver do que ele precisa: {} Nada foi instalado.").replace("{}", &error.to_string())),
    };
    if !needs.missing.is_empty() || !needs.cycles.is_empty() || needs.truncated {
        return alert(ctx, &format!("{} {}", needs_lines(&needs, &root.recipe).join(" "), gettext("Nada foi instalado.")));
    }
    let unseen: Vec<String> = needs.aur.iter().filter(|n| !n.accepted).map(|n| n.name.clone()).collect();
    if let Some(first) = unseen.first() {
        FLOW.with(|f| {
            if let Some(flow) = f.borrow_mut().as_mut() {
                flow.pending = unseen.clone();
            }
        });
        loja.go(Route::Aur(first.clone()));
        return;
    }
    // everything was seen: the Fila gets the job, the dependencies first
    let mut order: Vec<(String, Vec<String>)> = Vec::new();
    for need in &needs.aur {
        match order.iter_mut().find(|(base, _)| *base == need.base) {
            Some((_, names)) => names.push(need.name.clone()),
            None => order.push((need.base.clone(), vec![need.name.clone()])),
        }
    }
    order.push((base, vec![name.clone()]));
    let mut among = needs.repo.clone();
    among.extend(needs.aur.iter().map(|n| n.name.clone()));
    let job = Job {
        aur,
        client: loja.pk.clone(),
        title: name.clone(),
        protection: loja.protection.borrow().clone(),
        repo: needs.repo.clone(),
        order,
        build_only: only_to_build(&root.recipe, &among),
    };
    let run = aur_run::run(job);
    FLOW.with(|f| *f.borrow_mut() = None);
    loja.queue.add(Spec {
        title: name.clone(),
        icon: Icon { file: None, name: Some("package-x-generic".to_owned()) },
        source: gettext("AUR"),
        key: key(&name),
        removing: false,
        from: koema_loja::queue::Origin::Outside,
        run,
    });
    // back to the package asked for, whose page shows the Fila's line
    if *loja.route.borrow() != Route::Aur(name.clone()) {
        loja.go(Route::Aur(name));
    }
}
