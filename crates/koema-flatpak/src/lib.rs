//! Flatpak for the Loja and the Painel, without an interface: what is installed and from where,
//! Flathub, the catalogue, what a transaction would do before it does it, the transaction, the
//! permissions in plain words, the updates and the removal. The pages and the Fila are built over it.
//!
//! Flatpak is not in the image (turning the Fonte on installs it), so nothing of the Loja links to
//! libflatpak. The work is done by `koema-flatpak-ajudante`, the only thing that does, started for
//! one job and speaking JSON lines (`protocol`); that it is missing, dies or lies is an error of its
//! own here. The rules the whole crate keeps: the SYSTEM installation, where polkit asks for what
//! needs it; Flathub is the only remote added, by its address and key in the code, never without
//! checking the signatures; the person's other remotes are shown as they are and never touched; what
//! runs is what was planned, or nothing runs; and "no permissions" never means an app is safe.

use std::path::PathBuf;

mod check;
pub mod data;
pub mod error;
pub mod flathub;
pub mod flatpakref;
pub mod helper;
pub mod permissions;
pub mod protocol;
pub mod text;
pub mod types;
pub mod validate;

pub use error::{Error, What};
pub use flatpakref::{FlatpakRef, RefError};
pub use permissions::{Permission, Review, Severity};
pub use types::*;
pub use validate::Kind;

use protocol::{Command, Reply};

/// Flatpak, as one installation, and the helper that talks to it.
#[derive(Clone)]
pub struct Flatpak {
    pub(crate) helper: PathBuf,
    /// Added to the helper's environment (the tests' own folders and bus).
    pub(crate) env: Vec<(String, String)>,
    /// `~/.var/app`: where the apps keep their data.
    pub(crate) var_app: PathBuf,
}

/// What the Painel's page shows: what has a newer version.
#[derive(Debug, Clone)]
pub struct Updates {
    /// The whole update, as `run` takes it ("Atualizar tudo").
    pub plan: Plan,
    /// What has a newer version, apps and runtimes, each with what the new version asks for.
    pub available: Vec<Update>,
    /// Never updated: the person masked them.
    pub masked: Vec<Installed>,
    /// Not maintained any more: there is no newer version to wait for.
    pub end_of_life: Vec<Installed>,
}

impl Flatpak {
    /// The system installation (`/var/lib/flatpak`) and the person's own folders; the helper where it should be.
    pub fn new() -> Flatpak {
        Flatpak::with(helper::find(), Vec::new(), glib::home_dir().join(".var").join("app"))
    }

    /// Any helper, environment and data folder. The environment is how the tests give flatpak an
    /// installation of their own (`FLATPAK_SYSTEM_DIR` and the rest): the code only ever asks for the
    /// system's.
    pub fn with(helper: PathBuf, env: Vec<(String, String)>, var_app: PathBuf) -> Flatpak {
        Flatpak { helper, env, var_app }
    }

    fn ask(&self, command: Command, cancel: &gio::Cancellable) -> Result<Reply, Error> {
        helper::call(self, &command, &mut |_, _, _| {}, cancel)
    }

    /// Whether flatpak is here, its version, Flathub, the remotes and what is installed. Without the
    /// Flatpak library it is `State::absent()`, and not an error.
    pub fn state(&self, cancel: &gio::Cancellable) -> Result<State, Error> {
        match self.ask(Command::State, cancel) {
            Ok(Reply::State(state)) => check::state(state),
            Ok(_) => Err(Error::HelperNonsense),
            Err(Error::FlatpakMissing) => Ok(State::absent()),
            Err(e) => Err(e),
        }
    }

    /// Adds Flathub (its address, its key, signatures checked), or turns the one that is there on.
    /// A remote called `flathub` that is not Flathub is an error, and is left as it is.
    pub fn add_flathub(&self, cancel: &gio::Cancellable) -> Result<(), Error> {
        match self.ask(Command::AddFlathub, cancel)? {
            Reply::Added(_) => Ok(()),
            _ => Err(Error::HelperNonsense),
        }
    }

    /// Downloads the AppStream files of a remote and says where they are (`Catalogue::dir`).
    pub fn refresh_catalogue(&self, remote: &str, cancel: &gio::Cancellable) -> Result<Catalogue, Error> {
        validate::check_remote(remote)?;
        match self.ask(Command::Refresh { remote: remote.into() }, cancel)? {
            Reply::Refreshed(c) => check::catalogue(c),
            _ => Err(Error::HelperNonsense),
        }
    }

    /// Everything the request would do: the app, the runtimes and extensions that come along (or go),
    /// the sizes, and what it asks for. Nothing is done.
    pub fn plan(&self, request: &Request, cancel: &gio::Cancellable) -> Result<Plan, Error> {
        check_request(request)?;
        match self.ask(Command::Plan { request: request.clone() }, cancel)? {
            Reply::Planned(ops) => Ok(Plan::new(request.clone(), check::operations(ops)?)),
            _ => Err(Error::HelperNonsense),
        }
    }

    /// Does what the plan says, each step and all of it with its progress. If what the transaction
    /// would do now is not what was planned, it stops before doing anything (`PlanChanged`).
    pub fn run(&self, plan: &Plan, progress: &mut dyn FnMut(Progress), cancel: &gio::Cancellable) -> Result<(), Error> {
        check_request(&plan.request)?;
        if plan.is_empty() {
            return Ok(());
        }
        let weights: Vec<u128> = plan.operations.iter().map(|o| o.download as u128 + 65_536).collect();
        let sum: u128 = weights.iter().sum();
        let mut percent = vec![0u8; plan.operations.len()];
        let mut bad = false;
        let job = Command::Run { request: plan.request.clone(), planned: plan.operations.iter().map(Operation::key).collect() };
        let mut on = |index: usize, phase: Phase, pct: u8| {
            let Some(op) = plan.operations.get(index) else {
                bad = true;
                return;
            };
            percent[index] = if phase == Phase::Finished { 100 } else { pct };
            let total = weights.iter().zip(&percent).map(|(w, p)| w * *p as u128).sum::<u128>() / sum;
            progress(Progress {
                index,
                count: plan.operations.len(),
                action: op.action,
                id: op.id.clone(),
                phase,
                percent: percent[index],
                total: total as u8,
            });
        };
        match helper::call(self, &job, &mut on, cancel)? {
            Reply::Ran if !bad => Ok(()),
            _ => Err(Error::HelperNonsense),
        }
    }

    /// Removes what the plan says (a `Request::Remove`) and, only if `data`, only after the app is gone
    /// and only if no other branch of it is installed, the app's own data folder (`~/.var/app/<id>`).
    pub fn remove(&self, plan: &Plan, data: bool, progress: &mut dyn FnMut(Progress), cancel: &gio::Cancellable) -> Result<(), Error> {
        let Request::Remove { id, .. } = &plan.request else { return Err(Error::WrongPlan) };
        validate::check_id(id)?;
        self.run(plan, progress, cancel)?;
        // the data of an app that is still there (another branch of it) is not touched
        if data && !self.state(cancel)?.installed.iter().any(|i| i.kind == Kind::App && &i.id == id) {
            data::remove(&self.var_app, id)
        } else {
            Ok(())
        }
    }

    /// What has a newer version, and what is held back.
    pub fn updates(&self, cancel: &gio::Cancellable) -> Result<Updates, Error> {
        let state = self.state(cancel)?;
        let request = Request::Update { id: None };
        if !state.flatpak {
            return Ok(Updates { plan: Plan::new(request, Vec::new()), available: Vec::new(), masked: Vec::new(), end_of_life: Vec::new() });
        }
        let plan = self.plan(&request, cancel)?;
        let find = |o: &Operation| state.installed.iter().find(|i| i.id == o.id && i.branch == o.branch && i.kind == o.kind);
        let available = plan
            .operations
            .iter()
            .filter(|o| o.action == Action::Update)
            .map(|o| Update {
                new_permissions: o.adds(),
                eol: o.eol.clone().or_else(|| find(o).and_then(|i| i.eol.clone())),
                pinned: find(o).is_some_and(|i| i.pinned),
                masked: find(o).is_some_and(|i| i.masked),
                operation: o.clone(),
            })
            .collect();
        Ok(Updates {
            plan,
            available,
            masked: state.installed.iter().filter(|i| i.masked).cloned().collect(),
            end_of_life: state.installed.iter().filter(|i| i.eol.is_some()).cloned().collect(),
        })
    }
}

impl Default for Flatpak {
    fn default() -> Self {
        Flatpak::new()
    }
}

fn check_request(request: &Request) -> Result<(), Error> {
    match request {
        Request::Install { remote, id, branch } => {
            validate::check_remote(remote)?;
            validate::check_id(id)?;
            validate::check_branch(branch)
        }
        Request::Remove { id, branch } => {
            validate::check_id(id)?;
            validate::check_branch(branch)
        }
        Request::Update { id: Some(id) } => validate::check_id(id),
        Request::Update { id: None } => Ok(()),
    }
}
