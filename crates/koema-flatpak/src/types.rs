//! What the helper tells and the library hands on: all of it is plain data, and all of it is what
//! came out of the helper's mouth, so every text in it is checked again before it is shown.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Kind, flathub};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    pub name: String,
    pub title: String,
    pub url: String,
    pub gpg_verify: bool,
    pub disabled: bool,
    /// The address and the signing key are Flathub's own (`flathub.rs`), whatever the name.
    pub real_flathub: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub arch: String,
    pub branch: String,
    pub version: Option<String>,
    /// Bytes on disk.
    pub size: u64,
    pub remote: String,
    pub commit: String,
    /// The reason it is end of life, when it is.
    pub eol: Option<String>,
    /// The id that takes its place, when it is end of life with one.
    pub eol_rebase: Option<String>,
    /// `flatpak pin`: the runtime stays when nothing uses it.
    pub pinned: bool,
    /// `flatpak mask`: it is never updated.
    pub masked: bool,
}

/// Flathub in this installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlathubState {
    Absent,
    /// A remote called `flathub` with Flathub's address, signatures checked and Flathub's key.
    Real,
    /// A remote called `flathub` that is not that: another address, no key check, or another key.
    NotTheReal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// `flatpak` (its library) is on this machine.
    pub flatpak: bool,
    pub version: Option<String>,
    /// Where this installation keeps its files.
    pub path: Option<PathBuf>,
    /// Every remote, the person's own too, as they are.
    pub remotes: Vec<Remote>,
    pub installed: Vec<Installed>,
}

impl State {
    pub fn absent() -> State {
        State { flatpak: false, version: None, path: None, remotes: Vec::new(), installed: Vec::new() }
    }

    pub fn flathub(&self) -> FlathubState {
        match self.remotes.iter().find(|r| r.name == flathub::NAME) {
            None => FlathubState::Absent,
            Some(r) if r.real_flathub => FlathubState::Real,
            Some(_) => FlathubState::NotTheReal,
        }
    }
}

/// Where the AppStream files of a remote are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalogue {
    /// The files changed (or were not there).
    pub changed: bool,
    /// `<installation>/appstream/<remote>/<arch>/active`: `appstream.xml.gz` and `icons/<size>/`.
    pub dir: PathBuf,
}

impl Catalogue {
    pub fn xml(&self) -> PathBuf {
        self.dir.join("appstream.xml.gz")
    }
}

/// What a person may ask for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    Install { remote: String, id: String, branch: String },
    /// An app, and the runtimes nobody uses after it.
    Remove { id: String, branch: String },
    /// One app, or everything that has a newer version.
    Update { id: Option<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Install,
    Update,
    Remove,
}

/// What one step of a transaction does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub action: Action,
    pub kind: Kind,
    pub id: String,
    pub arch: String,
    pub branch: String,
    pub remote: String,
    pub commit: String,
    /// Bytes still to download.
    pub download: u64,
    /// Bytes the installed thing takes on disk.
    pub on_disk: u64,
    pub eol: Option<String>,
    pub eol_rebase: Option<String>,
    /// The `metadata` file of the new version (of what is installed, for a removal).
    pub metadata: String,
    /// The `metadata` file of what is installed now, for an update.
    pub old_metadata: String,
}

/// What an operation is, as far as "what was planned is what runs" goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpKey {
    pub action: Action,
    pub reference: String,
    pub remote: String,
    pub commit: String,
}

impl Operation {
    pub fn reference(&self) -> String {
        crate::validate::make_ref(self.kind, &self.id, &self.arch, &self.branch)
    }

    pub fn key(&self) -> OpKey {
        OpKey { action: self.action, reference: self.reference(), remote: self.remote.clone(), commit: self.commit.clone() }
    }

    /// What this operation asks for, for a person who has not seen it: the whole list for an
    /// install, and only what is new for an update.
    pub fn permissions(&self) -> crate::Review {
        crate::permissions::review(&self.metadata)
    }

    pub fn adds(&self) -> Vec<crate::Permission> {
        crate::permissions::update_adds(&self.old_metadata, &self.metadata)
    }
}

/// Everything a transaction would do, and nothing done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub request: Request,
    pub operations: Vec<Operation>,
    pub download: u64,
    pub on_disk: u64,
}

impl Plan {
    pub(crate) fn new(request: Request, operations: Vec<Operation>) -> Plan {
        let download = operations.iter().map(|o| o.download).fold(0u64, u64::saturating_add);
        let on_disk = operations.iter().map(|o| o.on_disk).fold(0u64, u64::saturating_add);
        Plan { request, operations, download, on_disk }
    }

    /// The app the request is about, when the plan has it.
    pub fn app(&self) -> Option<&Operation> {
        self.operations.iter().find(|o| o.kind == Kind::App)
    }

    pub fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Started,
    Working,
    Finished,
}

/// One step of what `run` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// Which operation of the plan, from 0.
    pub index: usize,
    pub count: usize,
    pub action: Action,
    pub id: String,
    pub phase: Phase,
    /// Of this operation, 0 to 100.
    pub percent: u8,
    /// Of all of them, 0 to 100, by the bytes each has to download.
    pub total: u8,
}

/// An update that is there to be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub operation: Operation,
    /// What the new version asks for that the old one did not.
    pub new_permissions: Vec<crate::Permission>,
    pub eol: Option<String>,
    pub pinned: bool,
    pub masked: bool,
}
