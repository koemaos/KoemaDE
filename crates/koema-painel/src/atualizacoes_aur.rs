//! The AUR section of the Atualizações page: the packages of the AUR built here that have a newer
//! recipe (name, the version installed and the new one), each with "Ver e atualizar", which opens
//! the package's page in the Loja (`koema-loja --aur <name>`). The AUR has its own button and is
//! never part of "Atualizar tudo" (decision P6): the recipe is read, the checker run, the build and
//! the install done in the Loja, after the person has seen what changed. Nothing here fetches a
//! recipe or builds anything.
//!
//! Looking is done when the page is shown, off the main loop, only with the AUR switched on and
//! allowed to this account; leaving the page cancels it.

use std::{cell::{Cell, RefCell}, path::Path, rc::Rc};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, gio, prelude::*};
use koema_aur::{Error, Installed, Update, UpdateKind};

use crate::{
    atualizacoes_doors,
    atualizacoes_fontes::{Block, said, work},
    service,
};

/// What the section knows.
enum Look {
    /// Asked, or not asked: nothing to say yet.
    None,
    Found(Vec<Update>),
    Failed(String),
}

pub struct Aurs {
    block: Block,
    on: Cell<bool>,
    look: RefCell<Look>,
    /// Stops the looking: leaving the page, or the next looking.
    looking: RefCell<Option<gio::Cancellable>>,
    /// A looking that comes back late (or after another was asked) is not heard.
    generation: Cell<u64>,
}

impl Aurs {
    pub fn new() -> Rc<Self> {
        let block = Block::new(
            &gettext("Atualizações do AUR"),
            "package-x-generic-symbolic",
            "",
            &gettext("Andamento do AUR"),
        );
        // the section has no button of its own: each line has its "Ver e atualizar"
        block.button.set_visible(false);
        block.root.set_visible(false);
        Rc::new(Self { block, on: Cell::default(), look: RefCell::new(Look::None), looking: RefCell::default(), generation: Cell::default() })
    }

    pub fn root(&self) -> gtk::Box {
        self.block.root.clone()
    }

    /// The AUR is switched on and this account may use it; off, nothing is asked and nothing shows.
    pub fn set_on(&self, on: bool) {
        self.on.set(on);
        if !on {
            self.cancel_look();
            self.look.replace(Look::None);
            self.show();
        }
    }

    pub fn cancel_look(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(cancel) = self.looking.borrow_mut().take() {
            cancel.cancel();
        }
    }

    /// Looks for newer recipes off the main loop, once at a time.
    pub fn check(self: &Rc<Self>) {
        if !self.on.get() {
            return;
        }
        self.cancel_look();
        let (cancel, mine) = (gio::Cancellable::new(), self.generation.get());
        *self.looking.borrow_mut() = Some(cancel.clone());
        let this = Rc::downgrade(self);
        work(
            move |_: std::sync::mpsc::Sender<()>| atualizacoes_doors::aur().updates(&installed(&atualizacoes_doors::pacman_local()), &cancel),
            |()| {},
            move |answer| {
                let Some(this) = this.upgrade() else { return };
                if this.generation.get() != mine || !this.on.get() {
                    return;
                }
                this.look.replace(match answer {
                    Some(Ok(updates)) => Look::Found(updates),
                    Some(Err(Error::Cancelled)) => return,
                    Some(Err(error)) => Look::Failed(error.to_string()),
                    None => Look::Failed(gettext("A procura parou no meio do trabalho.")),
                });
                this.show();
            },
        );
    }

    /// The section as it is now: there only when there is something to say.
    pub fn show(&self) {
        let look = self.look.borrow();
        let mut rows = Vec::new();
        let (head, failed) = match &*look {
            Look::None => (String::new(), None),
            Look::Failed(why) => (gettext("Não foi possível procurar atualizações do AUR."), Some(why.clone())),
            Look::Found(updates) => {
                let newer: Vec<&Update> = updates.iter().filter(|u| u.kind == UpdateKind::Newer).collect();
                if !newer.is_empty() {
                    rows.push(said(&gettext(
                        "Cada pacote do AUR é lido, montado e instalado na Loja: lá você vê o que mudou na receita e decide.",
                    )));
                }
                for update in &newer {
                    let versions = gettext("{} → {}").replacen("{}", &update.installed, 1).replacen("{}", &update.available, 1);
                    let line = service::item(Some("package-x-generic-symbolic"), &update.name, &versions);
                    let button = gtk::Button::with_label(&gettext("Ver e atualizar"));
                    button.set_valign(gtk::Align::Center);
                    button.update_property(&[gtk::accessible::Property::Description(
                        &gettext("Abre a página de {} na Loja").replacen("{}", &update.name, 1),
                    )]);
                    let name = update.name.clone();
                    button.connect_clicked(move |_| open_in_loja(&name));
                    line.end.append(&button);
                    rows.push(line.root);
                }
                for update in updates.iter().filter(|u| u.kind == UpdateKind::NotKnown) {
                    rows.push(said(&gettext("{} muda a cada alteração do projeto: a Loja não sabe dizer se há versão nova.").replacen("{}", &update.name, 1)));
                }
                for update in updates.iter().filter(|u| u.kind == UpdateKind::Gone) {
                    rows.push(said(&gettext("{} não está mais no AUR.").replacen("{}", &update.name, 1)));
                }
                let head = match newer.len() {
                    0 => String::new(),
                    n => ngettext("Há {} pacote do AUR com versão nova", "Há {} pacotes do AUR com versão nova", u32::try_from(n).unwrap_or(u32::MAX))
                        .replacen("{}", &n.to_string(), 1),
                };
                (head, None)
            }
        };
        self.block.head(&head, failed.map(Err));
        let visible = self.on.get() && (failed_or_rows(&look, &rows));
        self.block.rows(rows);
        self.block.root.set_visible(visible);
    }
}

fn failed_or_rows(look: &Look, rows: &[gtk::Box]) -> bool {
    matches!(look, Look::Failed(_)) || !rows.is_empty()
}

/// What pacman has installed, from its database's folders (`name-version-release`).
fn installed(local: &Path) -> Vec<Installed> {
    let Ok(entries) = std::fs::read_dir(local) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| {
            let entry = entry.file_name().into_string().ok()?;
            let mut parts = entry.rsplitn(3, '-');
            let (release, version) = (parts.next()?, parts.next()?);
            Some(Installed { name: parts.next()?.to_owned(), version: format!("{version}-{release}") })
        })
        .collect()
}

/// "Ver e atualizar": the package's page in the Loja, which does the rest. The name is checked.
fn open_in_loja(name: &str) {
    if !koema_aur::rpc::valid_name(name) {
        return;
    }
    let command = format!("{} --aur {name}", atualizacoes_doors::loja());
    if let Err(error) = koema_shell::accounts::parental::launch_command(&command) {
        eprintln!("{} {error}", gettext("koema-painel: não abriu a Loja:"));
    }
}
