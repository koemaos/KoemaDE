//! The recipe, by the AUR's snapshot of the package base (no git). The archive is read by `bsdtar`
//! inside the sandbox, twice over the same bytes: once to list it (nothing writable; links, odd
//! entries and too many of them are refused before anything is written), once to unpack it into a
//! private folder with a cap on its size. Then the parent walks what came out and accepts only plain
//! files and folders within the limits. Nothing of the recipe is ever executed.

use std::{
    fs,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
};

use gettextrs::gettext;

use crate::{
    Aur,
    error::{Error, ctx},
    recipe::{self, MAX_FILES, Recipe},
    rpc::valid_name,
    sandbox::{ARCHIVE_LIMITS, Job, Limits, Work, run},
};

/// Bytes of the compressed snapshot.
pub const MAX_SNAPSHOT: usize = 4 * 1024 * 1024;
const BSDTAR: &str = "/usr/bin/bsdtar";

impl Aur {
    pub fn fetch(&self, base: &str, cancel: &gio::Cancellable) -> Result<Recipe, Error> {
        if !valid_name(base) {
            return Err(Error::BadName);
        }
        let bytes = self.get(&format!("/cgit/aur.git/snapshot/{base}.tar.gz"), MAX_SNAPSHOT, cancel)?;
        self.unpack(base, &bytes, cancel)
    }

    /// The bytes of a snapshot, read the way `fetch` reads them.
    pub fn unpack(&self, base: &str, bytes: &[u8], cancel: &gio::Cancellable) -> Result<Recipe, Error> {
        let work = Work::new(&self.work)?;
        let archive = work.dir.join("in.tgz");
        let tree = work.dir.join("tree");
        let when = || gettext("guardar a receita baixada");
        {
            use std::io::Write;
            let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&archive).map_err(ctx(when()))?;
            f.write_all(bytes).map_err(ctx(when()))?;
        }
        fs::DirBuilder::new().mode(0o700).create(&tree).map_err(ctx(when()))?;
        let job = |argv: Vec<&str>, writable: bool| Job {
            network: false,
            build_env: None,
            binds: if writable {
                vec![(archive.clone(), "/in.tgz".into(), false), (tree.clone(), "/out".into(), true)]
            } else {
                vec![(archive.clone(), "/in.tgz".into(), false)]
            },
            chdir: if writable { "/out".into() } else { "/".into() },
            env: Vec::new(),
            argv: argv.into_iter().map(String::from).collect(),
            watch: writable.then(|| tree.clone()),
        };
        // 1. the listing: its whole output must fit what the sandbox keeps
        let listing = Limits { flood: 60 * 1024, ..ARCHIVE_LIMITS };
        let said = run(&job(vec![BSDTAR, "-tvf", "/in.tgz"], false), &listing, cancel, &mut |_| {}).map_err(archive_error)?;
        let lines: Vec<&str> = said.tail.lines().collect();
        // bsdtar lists an answer cut short to nothing as an archive with nothing in it
        if !said.ok() || lines.is_empty() {
            return Err(Error::ArchiveUnreadable);
        }
        let refused = |l: &&str| {
            let name = listed_name(l).unwrap_or("/");
            !(l.starts_with('-') || l.starts_with('d'))
                || l.contains(" link to ")
                || !name.strip_prefix(base).is_some_and(|rest| rest.starts_with('/') || rest.is_empty())
                || name.split('/').any(|c| c == "..")
        };
        let sizes: Vec<u64> = lines.iter().filter_map(|l| l.split_whitespace().nth(4)?.parse().ok()).collect();
        if lines.len() > 2 * MAX_FILES
            || lines.iter().any(refused)
            || sizes.iter().any(|s| *s > recipe::MAX_FILE)
            || sizes.iter().sum::<u64>() > recipe::MAX_TOTAL
        {
            return Err(Error::ArchiveRefused);
        }
        // 2. the unpacking, into the folder the sandbox may write
        let said = run(
            &job(vec![BSDTAR, "-xf", "/in.tgz", "--no-same-owner", "--no-same-permissions", "-C", "/out"], true),
            &ARCHIVE_LIMITS,
            cancel,
            &mut |_| {},
        )
        .map_err(archive_error)?;
        if !said.ok() {
            return Err(if said.signal.is_some() { Error::ArchiveRefused } else { Error::ArchiveUnreadable });
        }
        // 3. what came out: one folder named like the base, plain files below it
        let mut top = fs::read_dir(&tree).map_err(ctx(gettext("ler a receita desempacotada")))?;
        let (first, second) = (top.next(), top.next());
        let only = match (first, second) {
            (Some(Ok(e)), None) if e.file_name() == base => e.path(),
            _ => return Err(Error::ArchiveRefused),
        };
        Recipe::new(base, recipe::read_tree(&only)?)
    }
}

/// The name in a line of `bsdtar -tv`: after mode, links, owner, group, size, month, day and time.
fn listed_name(line: &str) -> Option<&str> {
    let mut rest = line;
    for _ in 0..8 {
        rest = rest.trim_start().split_once(char::is_whitespace)?.1;
    }
    Some(rest.trim_start().trim_end_matches('/'))
}

/// A sandbox that was stopped for size or time while reading an archive: the archive is the reason.
fn archive_error(e: Error) -> Error {
    match e {
        Error::DiskFull | Error::TooMuchOutput | Error::Timeout | Error::OutOfMemory => Error::ArchiveRefused,
        e => e,
    }
}
