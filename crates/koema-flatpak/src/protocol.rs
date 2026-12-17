//! What the library and `koema-flatpak-ajudante` say to each other: one JSON line to the helper's
//! standard input (the command), then JSON lines from its standard output (progress, and one last line
//! that is the answer or the failure). The helper keeps its standard input open while it works:
//! closing it is the cancel. Not for the Loja's use: it is public so that the helper can use it.

use serde::{Deserialize, Serialize};

use crate::{Catalogue, OpKey, Operation, Phase, Request, State};

/// The most the library reads in one line from the helper.
pub const MAX_LINE: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    State,
    AddFlathub,
    Refresh { remote: String },
    Plan { request: Request },
    /// Does `request`, and stops before anything is done if what it would do is not `planned`.
    Run { request: Request, planned: Vec<OpKey> },
}

/// Why the helper did not do it, as far as it could tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    Offline,
    NoSpace,
    NotAuthorized,
    AlreadyInstalled,
    NotInstalled,
    RemoteNotFound,
    RefNotFound,
    EndOfLife(String),
    NeedsRemote(String),
    Untrusted,
    PlanChanged,
    Cancelled,
    NotFlathub,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Progress { index: usize, phase: Phase, percent: u8 },
    State(State),
    /// Flathub is there: `true` when it already was.
    Added(bool),
    Refreshed(Catalogue),
    Planned(Vec<Operation>),
    Ran,
    Failed { failure: Failure, detail: String },
}
