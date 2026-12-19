//! What pacman itself says of a dependency: whether the installed packages already satisfy it
//! (`pacman -T`), and which repository packages could (the sync databases, in `pacman-conf
//! --repo-list` order, with pacman's own pick put first, from `pacman -Sp`). Only these read-only
//! queries are ever run, as the person's user, with fixed arguments and the dependency after
//! validation as one argument; the runner is injected so the tests replace it.

use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
};

use gio::prelude::*;
use koema_aur::{deps::satisfies, rpc::valid_name};

/// Where the sync databases are.
const SYNC: &str = "/var/lib/pacman/sync";

/// Runs `pacman` or `pacman-conf` with `args`; the exit code and what it printed, or `None` when it
/// could not be run.
pub trait Runner: Send + Sync {
    fn run(&self, program: &str, args: &[&str]) -> Option<(i32, String)>;
}

/// The system's programs, in a fixed environment, never with a terminal. (A test names its own folder.)
pub struct System {
    folder: PathBuf,
}

impl System {
    /// The programs of `folder`.
    pub fn new(folder: PathBuf) -> System {
        System { folder }
    }
}

impl Runner for System {
    fn run(&self, program: &str, args: &[&str]) -> Option<(i32, String)> {
        let output = Command::new(self.folder.join(program))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin")
            .env("LC_ALL", "C.UTF-8")
            .current_dir("/")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        Some((output.status.code()?, String::from_utf8_lossy(&output.stdout).into_owned()))
    }
}

#[derive(Clone)]
pub struct Pacman {
    runner: Arc<dyn Runner>,
    sync: PathBuf,
}

/// One package of a sync database.
#[derive(Debug, Default)]
struct Entry {
    name: String,
    version: String,
    provides: Vec<String>,
}

/// What `Pacman::resolve` found for a set of dependencies.
#[derive(Debug, Default)]
pub struct Resolved {
    /// The dependencies (as written) that the installed packages satisfy.
    pub satisfied: HashSet<String>,
    /// For each of the others, the repository packages that answer it: pacman's pick first, then the
    /// rest in database order. Empty: no repository does.
    pub providers: HashMap<String, Vec<String>>,
}

/// A dependency as it is passed to pacman: the name valid, the constraint only what a version is made of.
pub fn valid_dependency(dep: &str) -> bool {
    let name = koema_aur::recipe::dep_name(dep);
    valid_name(name)
        && dep.len() <= 200
        && dep[name.len()..].bytes().all(|b| b.is_ascii_alphanumeric() || b"._+:~-<>=".contains(&b))
}

impl Pacman {
    /// The system's pacman and its databases (`KOEMA_LOJA_PACMAN_DIR` and `KOEMA_LOJA_PACMAN_SYNC` in the tests' build).
    pub fn system() -> Pacman {
        // a build for the tests never runs the machine's pacman: a folder with no programs when none is named
        #[cfg(feature = "test-server")]
        return Pacman::new(
            Arc::new(System { folder: std::env::var_os("KOEMA_LOJA_PACMAN_DIR").unwrap_or("/nonexistent".into()).into() }),
            std::env::var_os("KOEMA_LOJA_PACMAN_SYNC").unwrap_or("/nonexistent".into()).into(),
        );
        #[cfg(not(feature = "test-server"))]
        return Pacman::new(Arc::new(System { folder: "/usr/bin".into() }), SYNC.into());
    }

    pub fn new(runner: Arc<dyn Runner>, sync: PathBuf) -> Pacman {
        Pacman { runner, sync }
    }

    /// Asks pacman, for each dependency, whether what is installed satisfies it; for the rest, which
    /// repository packages do. A dependency that is not valid is never passed on and has no provider.
    /// Blocking: the databases are read.
    pub fn resolve(&self, deps: &[String]) -> Resolved {
        let mut resolved = Resolved::default();
        let deps: Vec<&str> = deps.iter().map(|d| d.split(": ").next().unwrap_or(d)).filter(|d| valid_dependency(d)).collect();
        if deps.is_empty() {
            return resolved;
        }
        // `pacman -T` prints the ones that are not satisfied; a failure to run says nothing: none is satisfied
        let mut args = vec!["-T", "--"];
        args.extend(&deps);
        let missing: HashSet<String> = match self.runner.run("pacman", &args) {
            Some((0 | 127, said)) => said.lines().map(|l| l.trim().to_owned()).collect(),
            _ => deps.iter().map(|d| d.to_string()).collect(),
        };
        let mut open: Vec<&str> = Vec::new();
        for dep in deps {
            if missing.contains(dep) {
                open.push(dep);
            } else {
                resolved.satisfied.insert(dep.to_owned());
            }
        }
        if open.is_empty() {
            return resolved;
        }
        let repos = self.repos();
        let wanted: HashSet<&str> = open.iter().map(|d| koema_aur::recipe::dep_name(d)).collect();
        let entries = self.read(&repos, &wanted);
        for dep in open {
            let mut names: Vec<String> = Vec::new();
            for entry in entries.iter().filter(|e| answers(e, dep)) {
                if !names.contains(&entry.name) {
                    names.push(entry.name.clone());
                }
            }
            if let Some(pick) = self.pick(dep).filter(|pick| valid_name(pick)) {
                // pacman's own answer wins: first, whether or not the list had it
                names.retain(|name| *name != pick);
                names.insert(0, pick);
            }
            resolved.providers.insert(dep.to_owned(), names);
        }
        resolved
    }

    /// The repositories, in order.
    fn repos(&self) -> Vec<String> {
        let said = self.runner.run("pacman-conf", &["--repo-list"]);
        said.filter(|(code, _)| *code == 0).map(|(_, text)| text.lines().map(str::trim).filter(|r| valid_name(r)).map(str::to_owned).collect()).unwrap_or_default()
    }

    /// The package pacman would take for `dep`, when the databases have any that answers it.
    fn pick(&self, dep: &str) -> Option<String> {
        let (code, said) = self.runner.run("pacman", &["-Sp", "-dd", "--noconfirm", "--print-format", "%n", "--", dep])?;
        // a group would print all its members: only a single name is a pick
        let mut lines = said.lines().map(str::trim).filter(|l| !l.is_empty());
        let first = lines.next()?;
        (code == 0 && lines.next().is_none()).then(|| first.to_owned())
    }

    /// The packages of the databases, in the repositories' order, whose name or provides is one of `wanted`.
    fn read(&self, repos: &[String], wanted: &HashSet<&str>) -> Vec<Entry> {
        let mut found = Vec::new();
        for repo in repos {
            let Ok(file) = gio::File::for_path(self.sync.join(format!("{repo}.db"))).read(gio::Cancellable::NONE) else { continue };
            let gunzip = gio::ZlibDecompressor::new(gio::ZlibCompressorFormat::Gzip);
            let stream = gio::ConverterInputStream::new(&file, &gunzip);
            descriptions(stream.into_read(), &mut |text| {
                let entry = parse(&text);
                if wanted.contains(entry.name.as_str()) || entry.provides.iter().any(|p| wanted.contains(provided_name(p))) {
                    found.push(entry);
                }
            });
        }
        found
    }
}

fn provided_name(provided: &str) -> &str {
    provided.split('=').next().unwrap_or(provided)
}

/// Whether the package answers `dep`: its own name and version, or a provides entry that says the
/// name (and, when `dep` has a constraint, a version that satisfies it: pacman's rule is that a
/// provides entry with no version does not).
fn answers(entry: &Entry, dep: &str) -> bool {
    let name = koema_aur::recipe::dep_name(dep);
    (entry.name == name && satisfies(&entry.version, dep))
        || entry.provides.iter().any(|p| provided_name(p) == name && satisfies(p.split_once('=').map_or("", |(_, v)| v), dep))
}

fn parse(desc: &str) -> Entry {
    let mut entry = Entry::default();
    let mut section = "";
    for line in desc.lines() {
        match line {
            "" => section = "",
            l if l.starts_with('%') && l.ends_with('%') => section = l,
            l => match section {
                "%NAME%" => entry.name = l.to_owned(),
                "%VERSION%" => entry.version = l.to_owned(),
                "%PROVIDES%" => entry.provides.push(l.to_owned()),
                _ => {}
            },
        }
    }
    entry
}

/// Gives `each` the `desc` files of a tar (a sync database), one text each. shortcut: names are the header's 100
/// bytes (no GNU or pax long names), enough for `<package>-<version>/desc`; upgrade if a database
/// ever carries longer ones.
fn descriptions(mut tar: impl Read, each: &mut dyn FnMut(String)) {
    let mut header = [0u8; 512];
    while tar.read_exact(&mut header).is_ok() && header[0] != 0 {
        let name = String::from_utf8_lossy(&header[..100]).trim_end_matches('\0').to_owned();
        let size = std::str::from_utf8(&header[124..136]).ok().and_then(|s| usize::from_str_radix(s.trim_matches(['\0', ' ']), 8).ok()).unwrap_or(0);
        let padded = size.div_ceil(512) * 512;
        let mut data = vec![0u8; padded];
        if tar.read_exact(&mut data).is_err() {
            break;
        }
        if name.ends_with("/desc") {
            data.truncate(size);
            each(String::from_utf8_lossy(&data).into_owned());
        }
    }
}
