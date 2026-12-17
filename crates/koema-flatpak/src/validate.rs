//! What an id, a ref, a remote, a branch or an architecture may look like. Everything that comes from
//! a catalogue, a file or a person is checked here before it goes anywhere, so that nothing that
//! begins like an option, holds a slash where it does not belong or is a path ever reaches the
//! helper, a folder name or a command line.

use crate::{Error, What};

/// A kind of ref.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    App,
    Runtime,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::App => "app",
            Kind::Runtime => "runtime",
        }
    }
}

/// `org.gnome.Calculator`: two or more elements of letters, digits and `_` (and `-` after the first
/// element), the first of each not a digit, 255 bytes at most.
pub fn id(text: &str) -> bool {
    if text.len() > 255 {
        return false;
    }
    let elements: Vec<&str> = text.split('.').collect();
    elements.len() >= 2
        && elements.iter().enumerate().all(|(at, e)| {
            let mut chars = e.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || (c == '-' && at > 0))
        })
}

/// `stable`, `23.08`, `master`, `beta+1`: starts with a letter, a digit or `_`.
pub fn branch(text: &str) -> bool {
    text.len() <= 128
        && text.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// `x86_64`, `aarch64`.
pub fn arch(text: &str) -> bool {
    !text.is_empty() && text.len() <= 32 && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A remote's name: `flathub`, `my-remote`.
pub fn remote(text: &str) -> bool {
    text.len() <= 64
        && text.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// `app/<id>/<arch>/<branch>` or `runtime/...`.
pub fn parse_ref(text: &str) -> Option<(Kind, &str, &str, &str)> {
    let mut parts = text.split('/');
    let kind = match parts.next()? {
        "app" => Kind::App,
        "runtime" => Kind::Runtime,
        _ => return None,
    };
    let (name, architecture, br) = (parts.next()?, parts.next()?, parts.next()?);
    (parts.next().is_none() && id(name) && arch(architecture) && branch(br)).then_some((kind, name, architecture, br))
}

pub fn make_ref(kind: Kind, id: &str, arch: &str, branch: &str) -> String {
    format!("{}/{id}/{arch}/{branch}", kind.word())
}

pub(crate) fn check_id(text: &str) -> Result<(), Error> {
    id(text).then_some(()).ok_or(Error::BadName(What::Id))
}

pub(crate) fn check_branch(text: &str) -> Result<(), Error> {
    branch(text).then_some(()).ok_or(Error::BadName(What::Branch))
}

pub(crate) fn check_remote(text: &str) -> Result<(), Error> {
    remote(text).then_some(()).ok_or(Error::BadName(What::Remote))
}
