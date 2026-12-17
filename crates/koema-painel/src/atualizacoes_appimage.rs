//! The AppImages section of the Atualizações page, there when the Loja has the AppImages on and the
//! Painel updates them (`[appimages] update_in_painel`): a row for each with a newer version (icon,
//! name, Origem, the versions, the size), the one that is open said, "Voltar à versão anterior"
//! where the library kept it, and the ones that do not update (no Origem) folded into one line.
//!
//! The library swaps the file at once, even for an app that is open (the open one goes on with its
//! old file, the new one is used from the next opening), keeps the old file until the new one has
//! opened once, and says the forges' limits in its own words ("tente de novo às 15:40").

use std::{cell::{Cell, RefCell}, rc::Rc};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, gio, prelude::*};
use koema_appimage::{Client, Error, Store};
use koema_painel::atualizacoes::{AppImagePage, Look, is_running};
use koema_shell::updates::{header_text, size_text};

use crate::{
    atualizacoes_doors,
    atualizacoes_fontes::{Block, work},
    layout, service,
};

type Done = Box<dyn FnOnce(Result<(), String>)>;
type Worker = std::sync::mpsc::Sender<(String, Option<f64>)>;

pub struct AppImages {
    block: Block,
    on: Cell<bool>,
    page: RefCell<Option<Rc<AppImagePage>>>,
    look: RefCell<Look>,
    looking: RefCell<Option<gio::Cancellable>>,
    generation: Cell<u64>,
    working: RefCell<Option<(String, Option<f64>)>>,
    stopping: RefCell<Option<gio::Cancellable>>,
    result: RefCell<Option<Result<String, String>>>,
    /// The buttons that change the files, off while anything runs.
    buttons: RefCell<Vec<gtk::Button>>,
    notify: Box<dyn Fn()>,
    start: RefCell<Option<Box<dyn Fn()>>>,
}

impl AppImages {
    pub fn new(notify: Box<dyn Fn()>) -> Rc<Self> {
        let block = Block::new(
            &gettext("Atualizações dos AppImages"),
            "application-x-executable-symbolic",
            &gettext("Atualizar os AppImages"),
            &gettext("Andamento dos AppImages"),
        );
        block.root.set_visible(false);
        Rc::new(Self {
            block,
            on: Cell::default(),
            page: RefCell::default(),
            look: RefCell::new(Look::Looking),
            looking: RefCell::default(),
            generation: Cell::default(),
            working: RefCell::default(),
            stopping: RefCell::default(),
            result: RefCell::default(),
            buttons: RefCell::default(),
            notify,
            start: RefCell::default(),
        })
    }

    pub fn root(&self) -> gtk::Box {
        self.block.root.clone()
    }

    pub fn connect(self: &Rc<Self>, start: Box<dyn Fn()>) {
        *self.start.borrow_mut() = Some(start);
        let this = Rc::downgrade(self);
        self.block.button.connect_clicked(move |_| {
            if let Some(this) = this.upgrade()
                && let Some(start) = this.start.borrow().as_ref()
            {
                start();
            }
        });
    }

    pub fn set_on(&self, on: bool) {
        self.on.set(on);
        if !on {
            self.cancel_look();
            self.page.replace(None);
            self.result.replace(None);
            self.look.replace(Look::Looking);
        }
    }

    pub fn look(&self) -> Look {
        self.look.borrow().clone()
    }

    pub fn has_updates(&self) -> bool {
        self.page.borrow().as_ref().is_some_and(|page| page.has_updates())
    }

    pub fn busy(&self) -> bool {
        self.working.borrow().is_some()
    }

    pub fn cancel_look(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(cancel) = self.looking.borrow_mut().take() {
            cancel.cancel();
        }
    }

    pub fn cancel_all(&self) {
        self.cancel_look();
        if let Some(cancel) = self.stopping.borrow().as_ref() {
            cancel.cancel();
        }
    }

    pub fn check(self: &Rc<Self>) {
        if !self.on.get() || self.busy() {
            return;
        }
        self.result.replace(None);
        self.look.replace(Look::Looking);
        self.refresh();
    }

    fn refresh(self: &Rc<Self>) {
        self.cancel_look();
        let (cancel, mine) = (gio::Cancellable::new(), self.generation.get());
        *self.looking.borrow_mut() = Some(cancel.clone());
        let this = Rc::downgrade(self);
        work(
            move |_: std::sync::mpsc::Sender<()>| look(&cancel),
            |()| {},
            move |answer| {
                let Some(this) = this.upgrade() else { return };
                if this.generation.get() != mine || !this.on.get() {
                    return;
                }
                match answer {
                    Some(Ok(page)) => {
                        this.look.replace(page.look());
                        this.set_page(Some(page));
                    }
                    Some(Err(Error::Cancelled)) => return,
                    Some(Err(error)) => {
                        this.look.replace(Look::Failed(error.to_string()));
                        this.set_page(None);
                    }
                    None => {
                        this.look.replace(Look::Failed(gettext("A procura parou no meio do trabalho.")));
                        this.set_page(None);
                    }
                }
                (this.notify)();
            },
        );
    }

    /// Updates each AppImage that has a newer version, one after the other; one that fails does not
    /// stop the others, and says why on the line it ends with.
    pub fn update(self: &Rc<Self>, done: Done) {
        let Some(page) = self.page.borrow().clone() else {
            return done(Ok(()));
        };
        let apps: Vec<(String, String)> = page.updatable().map(|row| (row.id.clone(), row.name.clone())).collect();
        self.run(
            move |tx, cancel| {
                let (store, client) = (atualizacoes_doors::store(), atualizacoes_doors::client());
                let count = apps.len().max(1) as f64;
                let mut failed = Vec::new();
                for (index, (id, name)) in apps.iter().enumerate() {
                    let say = |got: u64, total: Option<u64>| {
                        let fraction = total.filter(|t| *t > 0).map(|t| (index as f64 + got as f64 / t as f64) / count);
                        let _ = tx.send((gettext("Baixando · {}").replacen("{}", name, 1), fraction));
                    };
                    if let Err(error) = client.update_with(&store, id, &say, cancel, &atualizacoes_doors::read, None) {
                        failed.push(format!("{name}: {error}"));
                    }
                }
                if failed.is_empty() { Ok(()) } else { Err(failed.join(" ")) }
            },
            gettext("Atualizado."),
            done,
        );
    }

    /// Puts the previous version of `id` back.
    fn revert(self: &Rc<Self>, id: String) {
        self.run(
            move |_, _| {
                let store = atualizacoes_doors::store();
                store.revert(&id).map(|_| ()).map_err(|e| e.to_string())
            },
            gettext("Voltou à versão anterior."),
            Box::new(|_| {}),
        );
    }

    fn run(self: &Rc<Self>, job: impl FnOnce(&Worker, &gio::Cancellable) -> Result<(), String> + Send + 'static, said: String, done: Done) {
        self.cancel_look();
        self.result.replace(None);
        let cancel = gio::Cancellable::new();
        *self.stopping.borrow_mut() = Some(cancel.clone());
        self.working.replace(Some((gettext("Preparando"), None)));
        (self.notify)();
        let (this, then) = (Rc::downgrade(self), Rc::downgrade(self));
        work(
            move |tx| job(&tx, &cancel),
            move |(text, fraction)| {
                if let Some(this) = this.upgrade() {
                    this.working.replace(Some((text, fraction)));
                    (this.notify)();
                }
            },
            move |answer| {
                let Some(this) = then.upgrade() else { return };
                this.working.replace(None);
                this.stopping.replace(None);
                let result = answer.unwrap_or_else(|| Err(gettext("O trabalho parou no meio.")));
                this.result.replace(Some(result.clone().map(|()| said)));
                this.refresh();
                done(result);
            },
        );
    }

    fn set_page(self: &Rc<Self>, page: Option<AppImagePage>) {
        let page = page.map(Rc::new);
        self.page.replace(page.clone());
        let (mut rows, mut buttons) = (Vec::new(), Vec::new());
        if let Some(page) = &page {
            for row in &page.rows {
                let versions = match (&row.version, &row.new_version) {
                    (Some(old), Some(new)) => gettext("Versão {} → {}").replacen("{}", old, 1).replacen("{}", new, 1),
                    (None, Some(new)) => gettext("Versão nova: {}").replacen("{}", new, 1),
                    (Some(old), None) => gettext("Versão {}").replacen("{}", old, 1),
                    (None, None) => String::new(),
                };
                let size = row.size.map(|n| gettext("{} para baixar").replacen("{}", &size_text(n), 1));
                let details = [Some(versions), size].into_iter().flatten().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
                let line = service::item(Some("application-x-executable-symbolic"), &row.name, &row.origin);
                if let (Some(image), Some(file)) = (&line.icon, &row.icon) {
                    image.set_from_file(Some(file));
                    image.set_pixel_size(28);
                }
                let mut notes = vec![(details, false)];
                if row.running {
                    notes.push((gettext("Está aberto agora. A versão nova já fica no lugar, mas o aplicativo só passa a usá-la quando você fechá-lo e abri-lo de novo."), false));
                }
                if row.can_revert && row.new_version.is_none() {
                    notes.push((gettext("A versão anterior fica guardada até a nova abrir uma vez."), false));
                }
                if let Some(problem) = &row.problem {
                    notes.push((problem.clone(), true));
                }
                for (text, error) in notes.into_iter().filter(|(t, _)| !t.is_empty()) {
                    let label = gtk::Label::builder().xalign(0.0).wrap(true).label(text).build();
                    // a failure is told as the system's own failures are
                    label.add_css_class(if error { "card-why" } else { "card-description" });
                    if error {
                        label.add_css_class("error");
                    }
                    line.text.append(&label);
                }
                if row.can_revert {
                    let back = gtk::Button::with_label(&gettext("Voltar à versão anterior"));
                    back.set_valign(gtk::Align::Center);
                    let (this, id) = (Rc::downgrade(self), row.id.clone());
                    back.connect_clicked(move |_| {
                        if let Some(this) = this.upgrade() {
                            this.revert(id.clone());
                        }
                    });
                    line.end.append(&back);
                    buttons.push(back);
                }
                rows.push(line.root);
            }
            if !page.without_origin.is_empty() {
                rows.push(folded(&page.without_origin));
            }
        }
        *self.buttons.borrow_mut() = buttons;
        self.block.rows(rows);
    }

    pub fn show(&self, busy: bool) {
        let page = self.page.borrow();
        let look = self.look.borrow();
        let working = self.working.borrow();
        let (head, failed) = match &*look {
            Look::Looking => (gettext("Procurando atualizações dos AppImages."), None),
            Look::Failed(why) => (gettext("Não foi possível procurar atualizações dos AppImages."), Some(why.clone())),
            Look::UpToDate => (gettext("Os AppImages estão atualizados."), None),
            Look::Found => match page.as_ref().filter(|page| page.has_updates()) {
                Some(page) => {
                    let total = page.updatable().filter_map(|row| row.size).reduce(u64::saturating_add);
                    (header_text(page.updatable().count(), total), None)
                }
                None => (gettext("Os AppImages estão atualizados."), None),
            },
        };
        self.block.head(&head, failed.map(Err).or(self.result.borrow().clone()));
        self.block.progress(working.as_ref().map(|(text, fraction)| (text.as_str(), *fraction)));
        self.block.button.set_visible(page.as_ref().is_some_and(|page| page.has_updates()));
        self.block.button.set_sensitive(!busy);
        for button in self.buttons.borrow().iter() {
            button.set_sensitive(!busy);
        }
        let calm = matches!(*look, Look::Looking | Look::UpToDate) && self.result.borrow().is_none() && working.is_none();
        self.block.root.set_visible(self.on.get() && !calm);
    }
}

/// The one line for the ones that do not update, with their names a click away.
fn folded(names: &[String]) -> gtk::Box {
    let count = u32::try_from(names.len()).unwrap_or(u32::MAX);
    let title = ngettext("{count} AppImage não se atualiza", "{count} AppImages não se atualizam", count).replace("{count}", &names.len().to_string());
    let line = layout::line(
        Some("dialog-information-symbolic"),
        &title,
        &gettext("Não vêm de um projeto no GitHub, no GitLab ou no Codeberg, e por isso não há de onde buscar versões novas."),
    );
    line.root.add_css_class(layout::ITEM);
    let list = gtk::Label::builder().xalign(0.0).wrap(true).label(names.join(", ")).build();
    list.add_css_class("card-description");
    line.strip.append(&list);
    list.set_margin_start(36);
    let toggle = gtk::ToggleButton::with_label(&gettext("Mostrar quais"));
    toggle.set_valign(gtk::Align::Center);
    let strip = line.strip.clone();
    toggle.connect_toggled(move |toggle| {
        strip.set_visible(toggle.is_active());
        toggle.set_label(&if toggle.is_active() { gettext("Esconder") } else { gettext("Mostrar quais") });
    });
    line.end.append(&toggle);
    line.root
}

/// The work of a looking, off the main loop.
fn look(cancel: &gio::Cancellable) -> Result<AppImagePage, Error> {
    let (store, client): (Store, Client) = (atualizacoes_doors::store(), atualizacoes_doors::client());
    // no AppImage was ever kept: no folder, and nothing to look for
    let listed = match store.list() {
        Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => return Ok(AppImagePage::default()),
        other => other?,
    };
    let records: Vec<_> = listed.into_iter().filter_map(|listed| listed.record.ok()).collect();
    let checked = client.updates(&store, cancel)?;
    let proc = atualizacoes_doors::proc_dir();
    let file = |id: &str, name: &str| store.folder(id).join(name);
    Ok(AppImagePage::new(
        &records,
        checked,
        &|record| is_running(&proc, &file(&record.id, &record.file)),
        &|record| record.icon.as_deref().map(|icon| file(&record.id, icon)),
    ))
}
