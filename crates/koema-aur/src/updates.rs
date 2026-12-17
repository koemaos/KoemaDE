//! What the AUR has newer for the packages accepted here that are still installed. The caller says
//! what is installed (it asked PackageKit); versions are compared by `/usr/bin/vercmp`. A version
//! control package (`-git` and the like) has a new version at every commit of its project: it is
//! said to be "not known", and the project's host is never asked.

use std::{cmp::Ordering, process::{Command, Stdio}};

use crate::{Aur, Error, deps::Installed, rpc::valid_version};

const VERCMP: &str = "/usr/bin/vercmp";
pub const VCS_SUFFIXES: [&str; 8] = ["-git", "-svn", "-hg", "-bzr", "-cvs", "-fossil", "-darcs", "-nightly"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateKind {
    /// The AUR has a newer version.
    Newer,
    /// A VCS package: whether it has a new version is not known.
    NotKnown,
    /// The AUR does not have the package any more.
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub base: String,
    pub name: String,
    pub installed: String,
    /// The AUR's version (empty when `Gone`).
    pub available: String,
    pub kind: UpdateKind,
}

/// Compares two versions the way pacman does.
pub fn vercmp(a: &str, b: &str) -> Result<Ordering, Error> {
    if !valid_version(a) || !valid_version(b) {
        return Err(Error::BadAnswer);
    }
    let out = Command::new(VERCMP).env_clear().args([a, b]).output().map_err(|_| Error::NoTool("vercmp"))?;
    match String::from_utf8_lossy(&out.stdout).trim() {
        "-1" => Ok(Ordering::Less),
        "0" => Ok(Ordering::Equal),
        "1" => Ok(Ordering::Greater),
        _ => Err(Error::BadAnswer),
    }
}

const PACMAN: &str = "/usr/bin/pacman";

/// Whether a repository has the package, as pacman says it to the user (`-Si` reads the databases
/// and changes nothing). A pacman that cannot be run says yes: nothing is then offered.
pub fn in_repositories(name: &str) -> bool {
    #[cfg(feature = "test-server")]
    let program = std::env::var_os("KOEMA_PACMAN").unwrap_or_else(|| PACMAN.into());
    #[cfg(not(feature = "test-server"))]
    let program = PACMAN;
    Command::new(program).env_clear().args(["-Si", "--", name]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_or(true, |s| s.success())
}

impl Aur {
    pub fn updates(&self, installed: &[Installed], cancel: &gio::Cancellable) -> Result<Vec<Update>, Error> {
        let mut mine: Vec<(String, String, String)> = Vec::new();
        for r in self.built_here(&in_repositories)? {
            for name in &r.packages {
                if let Some(i) = installed.iter().find(|i| &i.name == name) {
                    mine.push((r.base.clone(), name.clone(), i.version.clone()));
                }
            }
        }
        let wanted: Vec<&str> = mine.iter().filter(|(_, n, _)| !VCS_SUFFIXES.iter().any(|s| n.ends_with(s))).map(|(_, n, _)| n.as_str()).collect();
        let found = if wanted.is_empty() { Vec::new() } else { self.info(&wanted, cancel)? };
        let mut out = Vec::new();
        for (base, name, have) in mine {
            if VCS_SUFFIXES.iter().any(|s| name.ends_with(s)) {
                out.push(Update { base, name, installed: have, available: String::new(), kind: UpdateKind::NotKnown });
                continue;
            }
            match found.iter().find(|p| p.name == name) {
                None => out.push(Update { base, name, installed: have, available: String::new(), kind: UpdateKind::Gone }),
                Some(p) if vercmp(&p.version, &have)? == Ordering::Greater => out.push(Update {
                    base,
                    name,
                    installed: have,
                    available: p.version.clone(),
                    kind: UpdateKind::Newer,
                }),
                Some(_) => {}
            }
        }
        Ok(out)
    }
}
