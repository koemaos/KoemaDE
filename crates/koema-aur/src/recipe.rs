//! A recipe: the files of a package base as the AUR keeps them, the `.SRCINFO` read as text (the
//! recipe is never run to be read), and a digest of the whole tree.

use std::{
    borrow::Cow,
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::Path,
};

use gettextrs::gettext;
use glib::{Checksum, ChecksumType};

use crate::{
    error::{Error, ctx},
    rpc::{valid_name, valid_version},
};

pub const MAX_FILES: usize = 200;
pub const MAX_DEPTH: usize = 6;
pub const MAX_FILE: u64 = 2 * 1024 * 1024;
pub const MAX_TOTAL: u64 = 8 * 1024 * 1024;
const MAX_NAME: usize = 200;
const MAX_SRCINFO_LINES: usize = 20_000;
const MAX_ARCHITECTURES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Relative, with `/`, no `..`, no control characters.
    pub name: String,
    /// Only this survives of the mode: run by anybody or not.
    pub exec: bool,
    pub data: Vec<u8>,
}

impl File {
    /// The bytes as text; what is not UTF-8 becomes U+FFFD. Show it through `marks::visible`.
    pub fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.data)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// As written: `name::address`, `git+https://...#tag=...`, a file of the recipe.
    pub spec: String,
    pub arch: Option<String>,
    /// `("sha256", "ab12...")`, one per kind of sum the recipe gives for this source.
    pub sums: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageInfo {
    pub name: String,
    pub depends: Vec<String>,
    pub optdepends: Vec<String>,
    pub provides: Vec<String>,
    pub conflicts: Vec<String>,
    pub replaces: Vec<String>,
    pub install: Option<String>,
    pub arch: Vec<String>,
}

/// The package base's `.SRCINFO`, as the recipe's own text says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SrcInfo {
    pub base: String,
    /// `[epoch:]pkgver-pkgrel`
    pub version: String,
    pub description: String,
    pub arch: Vec<String>,
    pub makedepends: Vec<String>,
    pub checkdepends: Vec<String>,
    pub sources: Vec<Source>,
    pub validpgpkeys: Vec<String>,
    pub packages: Vec<PackageInfo>,
    /// Every key and value, in order, per section (the base first), for what the fields above leave out.
    pub raw: Vec<(String, Vec<(String, String)>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    pub base: String,
    /// Sorted by name.
    pub files: Vec<File>,
    pub srcinfo: SrcInfo,
    /// SHA-256 of the names, modes and contents of the whole tree.
    pub digest: String,
}

/// `foo>=1.2: why` or `foo>=1.2` becomes `foo`.
pub fn dep_name(dep: &str) -> &str {
    dep.split(['<', '>', '=', ':', ' ']).next().unwrap_or(dep)
}

const SUMS: [(&str, &str); 8] = [
    ("md5sums", "md5"),
    ("sha1sums", "sha1"),
    ("sha224sums", "sha224"),
    ("sha256sums", "sha256"),
    ("sha384sums", "sha384"),
    ("sha512sums", "sha512"),
    ("b2sums", "b2"),
    ("cksums", "ck"),
];

fn split_arch(key: &str) -> (&str, Option<&str>) {
    match key.split_once('_') {
        Some((k, arch)) if !arch.is_empty() && !k.is_empty() => (k, Some(arch)),
        _ => (key, None),
    }
}

impl SrcInfo {
    /// `asked` is the base the recipe was fetched for: another one is refused.
    pub fn parse(text: &str, asked: &str) -> Result<SrcInfo, Error> {
        let mut raw: Vec<(String, Vec<(String, String)>)> = Vec::new();
        // a file of the size the AUR allows has a few hundred lines; the sums below are counted per
        // line and per architecture, so both are bounded
        if text.lines().count() > MAX_SRCINFO_LINES {
            return Err(Error::SrcinfoInvalid);
        }
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once(" = ").ok_or(Error::SrcinfoInvalid)?;
            let (key, value) = (key.trim().to_string(), value.trim().to_string());
            match key.as_str() {
                "pkgbase" | "pkgname" => raw.push((value, Vec::new())),
                _ => raw.last_mut().ok_or(Error::SrcinfoInvalid)?.1.push((key, value)),
            }
        }
        // the first section must be the base; its own name line is what `pkgbase =` said
        let first = text.lines().find(|l| !l.trim().is_empty() && !l.trim().starts_with('#'));
        if !first.is_some_and(|l| l.starts_with("pkgbase = ")) || raw.len() < 2 || raw.len() > 100 {
            return Err(Error::SrcinfoInvalid);
        }
        let mut info = SrcInfo { base: raw[0].0.clone(), ..Default::default() };
        if info.base != asked || !raw.iter().all(|(n, _)| valid_name(n)) {
            return Err(Error::SrcinfoInvalid);
        }
        let get = |section: &[(String, String)], key: &str| -> Vec<String> {
            section.iter().filter(|(k, _)| k == key).map(|(_, v)| v.clone()).collect()
        };
        let base = &raw[0].1;
        let one = |key: &str| get(base, key).pop().unwrap_or_default();
        let (pkgver, pkgrel, epoch) = (one("pkgver"), one("pkgrel"), one("epoch"));
        info.version = format!(
            "{}{pkgver}-{pkgrel}",
            if epoch.is_empty() || epoch == "0" { String::new() } else { format!("{epoch}:") }
        );
        if pkgver.is_empty() || pkgrel.is_empty() || pkgver.contains(['-', ':']) || !valid_version(&info.version) {
            return Err(Error::SrcinfoInvalid);
        }
        info.description = one("pkgdesc");
        info.arch = get(base, "arch");
        if info.arch.len() > MAX_ARCHITECTURES {
            return Err(Error::SrcinfoInvalid);
        }
        info.makedepends = [get(base, "makedepends"), get(base, "makedepends_x86_64")].concat();
        info.checkdepends = [get(base, "checkdepends"), get(base, "checkdepends_x86_64")].concat();
        info.validpgpkeys = get(base, "validpgpkeys");
        // sources and their sums, per architecture
        let mut sources: Vec<Source> = Vec::new();
        for (key, value) in base {
            if let ("source", arch) = split_arch(key) {
                sources.push(Source { spec: value.clone(), arch: arch.map(String::from), sums: Vec::new() });
            }
        }
        for (kind, algo) in SUMS {
            for arch in std::iter::once(None).chain(info.arch.iter().map(|a| Some(a.as_str()))) {
                let key = arch.map_or(kind.to_string(), |a| format!("{kind}_{a}"));
                let sums = get(base, &key);
                let mine: Vec<&mut Source> = sources.iter_mut().filter(|s| s.arch.as_deref() == arch).collect();
                if !sums.is_empty() && sums.len() != mine.len() {
                    return Err(Error::SrcinfoInvalid);
                }
                for (source, sum) in mine.into_iter().zip(sums) {
                    source.sums.push((algo.to_string(), sum));
                }
            }
        }
        info.sources = sources;
        for (name, section) in &raw[1..] {
            // a package's own list replaces the base's; with none of its own it keeps the base's
            // entries of other processors do not apply to this machine (x86_64)
            let mine = |k: &str, key: &str| matches!(split_arch(k), (kk, a) if kk == key && a.is_none_or(|a| a == "x86_64"));
            let list = |key: &str| {
                let own: Vec<String> = section.iter().filter(|(k, _)| mine(k, key)).map(|(_, v)| v.clone()).collect();
                if own.is_empty() && !section.iter().any(|(k, _)| k == key) {
                    base.iter().filter(|(k, _)| mine(k, key)).map(|(_, v)| v.clone()).collect()
                } else {
                    own
                }
            };
            info.packages.push(PackageInfo {
                name: name.clone(),
                depends: list("depends"),
                optdepends: list("optdepends"),
                provides: list("provides"),
                conflicts: list("conflicts"),
                replaces: list("replaces"),
                install: get(section, "install").pop().or_else(|| get(base, "install").pop()),
                arch: if get(section, "arch").is_empty() { info.arch.clone() } else { get(section, "arch") },
            });
        }
        info.raw = raw;
        Ok(info)
    }

    /// Every install scriptlet any package of the base names.
    pub fn installs(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.packages.iter().filter_map(|p| p.install.as_deref()).collect();
        out.dedup();
        out
    }
}

impl Recipe {
    /// `files` of one base, as read from the archive or from the record; the `.SRCINFO` is among them.
    pub fn new(base: &str, mut files: Vec<File>) -> Result<Recipe, Error> {
        files.sort_by(|a, b| a.name.cmp(&b.name));
        if !files.iter().any(|f| f.name == "PKGBUILD") {
            return Err(Error::NoPkgbuild);
        }
        let srcinfo = files.iter().find(|f| f.name == ".SRCINFO").ok_or(Error::NoSrcinfo)?;
        let srcinfo = SrcInfo::parse(&String::from_utf8(srcinfo.data.clone()).map_err(|_| Error::SrcinfoInvalid)?, base)?;
        let digest = digest(&files);
        Ok(Recipe { base: base.to_string(), files, srcinfo, digest })
    }

    pub fn file(&self, name: &str) -> Option<&File> {
        self.files.iter().find(|f| f.name == name)
    }
}

/// Names, modes and contents, in name order: a file swapped for a link, renamed, made executable or
/// changed by one byte gives another digest.
pub fn digest(files: &[File]) -> String {
    let mut sorted: Vec<&File> = files.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut sum = Checksum::new(ChecksumType::Sha256).expect("glib has SHA-256");
    for f in sorted {
        sum.update(format!("{}\0{}\0{}\0", f.name, if f.exec { "755" } else { "644" }, f.data.len()).as_bytes());
        sum.update(&f.data);
    }
    sum.string().unwrap_or_default().to_string()
}

pub fn sha256(bytes: &[u8]) -> String {
    let mut sum = Checksum::new(ChecksumType::Sha256).expect("glib has SHA-256");
    sum.update(bytes);
    sum.string().unwrap_or_default().to_string()
}

fn plain_component(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && name != "." && name != ".." && !name.chars().any(|c| c.is_control() || c == '\\')
}

/// Reads a folder as the files of a recipe: only plain files and folders, no link of any kind,
/// within the limits. The folder is not trusted: something may have run in it.
pub fn read_tree(dir: &Path) -> Result<Vec<File>, Error> {
    fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<File>, total: &mut u64) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Error::ArchiveRefused);
        }
        let entries = fs::read_dir(dir).map_err(ctx(gettext("ler a pasta da receita")))?;
        for entry in entries {
            let entry = entry.map_err(ctx(gettext("ler a pasta da receita")))?;
            let name = entry.file_name().into_string().map_err(|_| Error::ArchiveRefused)?;
            if !plain_component(&name) {
                return Err(Error::ArchiveRefused);
            }
            let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            let meta = fs::symlink_metadata(entry.path()).map_err(ctx(gettext("examinar um arquivo da receita")))?;
            if meta.is_dir() {
                walk(&entry.path(), &rel, depth + 1, out, total)?;
            } else if meta.is_file() && meta.nlink() == 1 && meta.len() <= MAX_FILE {
                *total += meta.len();
                if out.len() >= MAX_FILES || *total > MAX_TOTAL {
                    return Err(Error::ArchiveRefused);
                }
                let data = fs::read(entry.path()).map_err(ctx(gettext("ler um arquivo da receita")))?;
                out.push(File { name: rel, exec: meta.mode() & 0o111 != 0, data });
            } else {
                return Err(Error::ArchiveRefused);
            }
        }
        Ok(())
    }
    let (mut out, mut total) = (Vec::new(), 0);
    walk(dir, "", 1, &mut out, &mut total)?;
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Writes the files into an empty `dir` (created 0700), the way the sandbox gets them.
pub fn export(files: &[File], dir: &Path) -> Result<(), Error> {
    let when = || gettext("copiar a receita para a pasta privada");
    // a name that is not a relative path of plain parts would write outside `dir`
    if !files.iter().all(|f| f.name.split('/').all(plain_component)) {
        return Err(Error::ArchiveRefused);
    }
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(ctx(when()))?;
    for f in files {
        let path = dir.join(&f.name);
        if let Some(parent) = path.parent() {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(parent).map_err(ctx(when()))?;
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if f.exec { 0o700 } else { 0o600 })
            .open(&path)
            .map_err(ctx(when()))?;
        file.write_all(&f.data).map_err(ctx(when()))?;
    }
    Ok(())
}
