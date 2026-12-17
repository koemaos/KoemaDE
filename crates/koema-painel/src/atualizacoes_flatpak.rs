//! The Flatpak section of the Atualizações page: the apps with a newer version (name, the version
//! installed, how much to download), the runtimes that come along as one quiet line, what is not
//! maintained or was masked said and left alone, and an app whose update asks for NEW permissions
//! waiting for the person's yes on its own line while the others go on.
//!
//! What runs is the plan that was shown (`FlatpakPage`): the whole of it when nothing waits, else
//! each app with a plan of its own that must be a part of what was shown. flatpak asks for the
//! administrator's password by the session's own prompt; the page asks nothing.

use std::{cell::{Cell, RefCell}, collections::HashSet, rc::Rc};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, gio, prelude::*};
use koema_flatpak::{Error, Flatpak, Request};
use koema_painel::atualizacoes::{FlatpakPage, Look};
use koema_shell::updates::{header_text, size_text};

use crate::{
    atualizacoes_doors,
    atualizacoes_fontes::{Block, said, work},
    service,
};

type Done = Box<dyn FnOnce(Result<(), String>)>;

pub struct Flatpaks {
    block: Block,
    flatpak: Flatpak,
    on: Cell<bool>,
    page: RefCell<Option<std::sync::Arc<FlatpakPage>>>,
    look: RefCell<Look>,
    /// Stops the looking: leaving the page, or the next looking.
    looking: RefCell<Option<gio::Cancellable>>,
    /// A looking that comes back late (or after another was asked) is not heard.
    generation: Cell<u64>,
    /// What an update is doing and how far; `None` when none runs.
    working: RefCell<Option<(String, Option<f64>)>>,
    stopping: RefCell<Option<gio::Cancellable>>,
    result: RefCell<Option<Result<String, String>>>,
    /// The buttons of the lines that wait for a yes.
    confirms: RefCell<Vec<gtk::Button>>,
    notify: Box<dyn Fn()>,
    start: RefCell<Option<Box<dyn Fn(Option<String>)>>>,
}

impl Flatpaks {
    pub fn new(notify: Box<dyn Fn()>) -> Rc<Self> {
        let block = Block::new(
            &gettext("Atualizações do Flatpak"),
            "package-x-generic-symbolic",
            &gettext("Atualizar o Flatpak"),
            &gettext("Andamento do Flatpak"),
        );
        block.root.set_visible(false);
        Rc::new(Self {
            block,
            flatpak: atualizacoes_doors::flatpak(),
            on: Cell::default(),
            page: RefCell::default(),
            look: RefCell::new(Look::Looking),
            looking: RefCell::default(),
            generation: Cell::default(),
            working: RefCell::default(),
            stopping: RefCell::default(),
            result: RefCell::default(),
            confirms: RefCell::default(),
            notify,
            start: RefCell::default(),
        })
    }

    pub fn root(&self) -> gtk::Box {
        self.block.root.clone()
    }

    /// `start(None)` for the section's button, `start(Some(id))` for an app whose new permissions
    /// were accepted.
    pub fn connect(self: &Rc<Self>, start: Box<dyn Fn(Option<String>)>) {
        *self.start.borrow_mut() = Some(start);
        let this = Rc::downgrade(self);
        self.block.button.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.go(None);
            }
        });
    }

    fn go(&self, only: Option<String>) {
        if let Some(start) = self.start.borrow().as_ref() {
            start(only);
        }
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

    /// Whether the section's button, or "Atualizar tudo", has something to do here.
    pub fn ready(&self) -> bool {
        self.page.borrow().as_ref().is_some_and(|page| page.ready())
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

    /// The window is closing: a run in progress is told to stop too.
    pub fn cancel_all(&self) {
        self.cancel_look();
        if let Some(cancel) = self.stopping.borrow().as_ref() {
            cancel.cancel();
        }
    }

    /// Looks for updates off the main loop, once at a time.
    pub fn check(self: &Rc<Self>) {
        if !self.on.get() || self.busy() {
            return;
        }
        self.cancel_look();
        self.result.replace(None);
        self.look.replace(Look::Looking);
        self.refresh();
    }

    fn refresh(self: &Rc<Self>) {
        self.cancel_look();
        let (cancel, mine) = (gio::Cancellable::new(), self.generation.get());
        *self.looking.borrow_mut() = Some(cancel.clone());
        let flatpak = self.flatpak.clone();
        let this = Rc::downgrade(self);
        work(
            move |_: std::sync::mpsc::Sender<()>| -> Result<FlatpakPage, Error> {
                let state = flatpak.state(&cancel)?;
                if !state.flatpak {
                    return Err(Error::FlatpakMissing);
                }
                Ok(FlatpakPage::new(&flatpak.updates(&cancel)?, &state.installed))
            },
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

    /// Updates: the plan that was shown, or only the app whose new permissions were accepted.
    pub fn update(self: &Rc<Self>, only: Option<String>, done: Done) {
        let Some(page) = self.page.borrow().clone() else {
            return done(Ok(()));
        };
        self.cancel_look();
        self.result.replace(None);
        let (cancel, flatpak) = (gio::Cancellable::new(), self.flatpak.clone());
        let said = match only.is_none() && page.waits() {
            true => gettext("Atualizado, menos o que pede permissões novas: esse espera a sua resposta."),
            false => gettext("Atualizado."),
        };
        *self.stopping.borrow_mut() = Some(cancel.clone());
        self.working.replace(Some((gettext("Preparando"), None)));
        (self.notify)();
        let (this, then) = (Rc::downgrade(self), Rc::downgrade(self));
        work(
            move |tx| run(&flatpak, &page, only, &cancel, &tx),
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
                let result = match answer {
                    Some(Ok(())) => Ok(()),
                    Some(Err(error)) => Err(error.to_string()),
                    None => Err(gettext("O trabalho parou no meio.")),
                };
                this.result.replace(Some(match &result {
                    Ok(()) => Ok(said),
                    Err(text) => Err(text.clone()),
                }));
                // what is left after it (an app that waits for its yes) is looked at again
                this.refresh();
                done(result);
            },
        );
    }

    fn set_page(self: &Rc<Self>, page: Option<FlatpakPage>) {
        let page = page.map(std::sync::Arc::new);
        self.page.replace(page.clone());
        let mut rows = Vec::new();
        let mut confirms = Vec::new();
        if let Some(page) = &page {
            for row in &page.rows {
                let mut description = String::new();
                if let Some(version) = &row.version {
                    description = gettext("Versão instalada: {}").replacen("{}", version, 1);
                }
                if row.download > 0 {
                    let size = gettext("{} para baixar").replacen("{}", &size_text(row.download), 1);
                    description = if description.is_empty() { size } else { format!("{description} · {size}") };
                }
                let line = service::item(Some("package-x-generic-symbolic"), &row.name, &description);
                if !row.asks.is_empty() {
                    let asks = gtk::Label::builder().xalign(0.0).wrap(true).label(
                        gettext("Pede permissões novas: {}.").replacen("{}", &row.asks.join("; "), 1),
                    ).build();
                    asks.add_css_class("card-description");
                    line.text.append(&asks);
                    let accept = gtk::Button::with_label(&gettext("Aceitar e atualizar"));
                    accept.set_valign(gtk::Align::Center);
                    let (this, id) = (Rc::downgrade(self), row.id.clone());
                    accept.connect_clicked(move |_| {
                        if let Some(this) = this.upgrade() {
                            this.go(Some(id.clone()));
                        }
                    });
                    line.end.append(&accept);
                    confirms.push(accept);
                }
                rows.push(line.root);
            }
            if page.components > 0 {
                let text = ngettext(
                    "E mais {count} componente que os aplicativos usam, atualizado junto.",
                    "E mais {count} componentes que os aplicativos usam, atualizados junto.",
                    u32::try_from(page.components).unwrap_or(u32::MAX),
                );
                rows.push(said(&text.replace("{count}", &page.components.to_string())));
            }
            for (name, reason) in &page.end_of_life {
                let why = if reason.is_empty() { String::new() } else { format!(" ({reason})") };
                rows.push(said(&gettext("{} não é mais mantido e não recebe atualizações{}.").replacen("{}", name, 1).replacen("{}", &why, 1)));
            }
            for name in &page.masked {
                rows.push(said(&gettext("{} está travado e não se atualiza.").replacen("{}", name, 1)));
            }
        }
        *self.confirms.borrow_mut() = confirms;
        self.block.rows(rows);
    }

    /// The section as it is now; `busy` when anything of the page runs.
    pub fn show(&self, busy: bool) {
        let page = self.page.borrow();
        let look = self.look.borrow();
        let working = self.working.borrow();
        let result = self.result.borrow().clone();
        let (head, failed) = match &*look {
            Look::Looking => (gettext("Procurando atualizações do Flatpak."), None),
            Look::Failed(why) => (gettext("Não foi possível procurar atualizações do Flatpak."), Some(why.clone())),
            Look::UpToDate => (gettext("O Flatpak está atualizado."), None),
            Look::Found => match page.as_ref().filter(|page| page.has_updates()) {
                Some(page) if !page.rows.is_empty() => (header_text(page.rows.len(), Some(page.download()).filter(|n| *n > 0)), None),
                Some(page) => (gettext("Há componentes do Flatpak para atualizar ({})").replacen("{}", &size_text(page.download()), 1), None),
                None => (gettext("O Flatpak está atualizado."), None),
            },
        };
        self.block.head(&head, failed.map(Err).or(result));
        self.block.progress(working.as_ref().map(|(text, fraction)| (text.as_str(), *fraction)));
        self.block.button.set_visible(page.as_ref().is_some_and(|page| page.ready()));
        self.block.button.set_sensitive(!busy);
        for button in self.confirms.borrow().iter() {
            button.set_sensitive(!busy);
        }
        // calm: a section for what has something to say, and a line for the rest
        let calm = matches!(*look, Look::Looking | Look::UpToDate) && self.result.borrow().is_none() && working.is_none();
        self.block.root.set_visible(self.on.get() && !calm);
    }
}

/// The work of an update, off the main loop: the whole plan that was shown, or each app with a
/// plan of its own that is a part of it.
fn run(
    flatpak: &Flatpak,
    page: &FlatpakPage,
    only: Option<String>,
    cancel: &gio::Cancellable,
    tx: &std::sync::mpsc::Sender<(String, Option<f64>)>,
) -> Result<(), Error> {
    let say = |text: String, fraction: f64| {
        let _ = tx.send((text, Some(fraction)));
    };
    let name = |id: &str| page.rows.iter().find(|row| row.id == id).map_or(id, |row| &row.name).to_owned();
    let (confirmed, units) = match only {
        Some(id) => (HashSet::from([id.clone()]), Some(vec![id])),
        None => (HashSet::new(), page.units(&HashSet::new())),
    };
    let Some(units) = units else {
        return flatpak.run(
            page.plan(),
            &mut |p| say(progress_text(&name(&p.id), p.phase), f64::from(p.total) / 100.0),
            cancel,
        );
    };
    let count = units.len().max(1) as f64;
    for (index, id) in units.iter().enumerate() {
        let plan = flatpak.plan(&Request::Update { id: Some(id.clone()) }, cancel)?;
        if !page.allowed(&plan.operations, &confirmed) {
            return Err(Error::PlanChanged);
        }
        flatpak.run(
            &plan,
            &mut |p| say(progress_text(&name(&p.id), p.phase), (index as f64 + f64::from(p.total) / 100.0) / count),
            cancel,
        )?;
    }
    Ok(())
}

fn progress_text(name: &str, phase: koema_flatpak::Phase) -> String {
    match phase {
        koema_flatpak::Phase::Finished => gettext("Pronto · {}").replacen("{}", name, 1),
        _ => gettext("Atualizando · {}").replacen("{}", name, 1),
    }
}
