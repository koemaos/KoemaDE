//! The isolated build, from what the person accepted, in two sandboxed steps:
//!
//! a. WITH network: `makepkg --nobuild` (download, check the sums and the signatures, extract,
//!    `prepare()`). Signing keys come from `keys/pgp/` of the recipe, else from a key server, into a
//!    throwaway `GNUPGHOME`; `--skippgpcheck` is never used.
//! b. WITHOUT network (unless the person allowed it, `Network::AllowedInBuild`): `makepkg
//!    --noextract --holdver`, which builds and packs. Before this step the recipe folder is written
//!    again from the checked copy, because step a ran the PKGBUILD and may have changed the files.
//!
//! Both run from an exported copy of the accepted recipe whose digest is checked again inside the
//! private folder the sandbox gets, with a throwaway `HOME`, a made-up `/etc` (the machine's
//! `makepkg.conf` and `pacman.conf` are never read), `/usr` and `/var/lib/pacman/local` read-only, and
//! nothing of the person's folders, D-Bus or display sockets. What comes out is checked by name, by
//! kind, and by the `.PKGINFO` read inside the sandbox before it is handed over.

use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
};

use gettextrs::gettext;
use glib::{Checksum, ChecksumType};

use crate::{
    Aur,
    error::{Error, ctx},
    recipe::{self, Recipe, export},
    sandbox::{ARCHIVE_LIMITS, DNS, Job, LIMITS, Limits, Work, remove_tree, run},
    store::Accepted,
};

pub const KEYSERVER: &str = "hkps://keyserver.ubuntu.com";
/// PackageKit's pacman backend takes `.pkg.tar.gz` and `.pkg.tar.xz` by content type, and refuses
/// zstd (`pk_backend_get_mime_types`, v1.4.1): xz it is.
pub const EXTENSION: &str = ".pkg.tar.xz";
const MAX_PACKAGE: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Network {
    /// Step b has no network.
    #[default]
    DeniedInBuild,
    /// The person was asked, after a build that did not work without network, and allowed it.
    AllowedInBuild,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub network: Network,
    /// With the dot: `.pkg.tar.xz`, `.pkg.tar.gz` or `.pkg.tar.zst`.
    pub extension: String,
    pub keyserver: String,
    pub limits: Limits,
}

impl Default for Options {
    fn default() -> Self {
        Options { network: Network::default(), extension: EXTENSION.into(), keyserver: KEYSERVER.into(), limits: LIMITS }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Prepare,
    Build,
}

#[derive(Debug, Clone)]
pub struct Progress {
    pub step: Step,
    /// One line of what the build printed, through `marks::visible`.
    pub line: String,
}

/// One package file, as the installer must be sure it is.
#[derive(Debug, Clone)]
pub struct BuiltFile {
    pub path: PathBuf,
    pub name: String,
    /// `[epoch:]pkgver-pkgrel`
    pub version: String,
    pub arch: String,
    pub sha256: String,
    pub size: u64,
    /// What the package declares, which PackageKit acts on without asking (it removes what
    /// `conflicts` and `replaces` name): show them, and simulate before installing.
    pub depends: Vec<String>,
    pub conflicts: Vec<String>,
    pub replaces: Vec<String>,
    pub provides: Vec<String>,
}

/// The packages built. Their folder is deleted when this is dropped.
pub struct Built {
    pub files: Vec<BuiltFile>,
    /// The end of what the build printed.
    pub log: String,
    _work: Work,
}

fn makepkg_conf(extension: &str) -> String {
    format!(
        r#"DLAGENTS=('file::/usr/bin/curl -qgC - -o %o %u' 'http::/usr/bin/curl -qgb "" -fLC - --retry 3 --retry-delay 3 -o %o %u' 'https::/usr/bin/curl -qgb "" -fLC - --retry 3 --retry-delay 3 -o %o %u')
VCSCLIENTS=('git::git')
CARCH="x86_64"
CHOST="x86_64-pc-linux-gnu"
CFLAGS="-march=x86-64 -O2 -pipe -fno-plt -fexceptions -Wp,-D_FORTIFY_SOURCE=3 -Wformat -Werror=format-security -fstack-clash-protection -fcf-protection"
CXXFLAGS="$CFLAGS -Wp,-D_GLIBCXX_ASSERTIONS"
LDFLAGS="-Wl,-O1 -Wl,--sort-common -Wl,--as-needed -Wl,-z,relro -Wl,-z,now"
MAKEFLAGS="-j$(nproc)"
BUILDENV=(!distcc !color !ccache !check !sign)
OPTIONS=(strip docs !libtool !staticlibs emptydirs zipman purge !debug !lto)
INTEGRITY_CHECK=(sha256)
STRIP_BINARIES="--strip-all"
STRIP_SHARED="--strip-unneeded"
STRIP_STATIC="--strip-debug"
MAN_DIRS=({{usr{{,/local}}{{,/share}},opt/*}}/{{man,info}})
DOC_DIRS=(usr/{{,local/}}{{,share/}}{{doc,gtk-doc}} opt/*/{{doc,gtk-doc}})
PURGE_TARGETS=(usr/{{,share}}/info/dir .packlist *.pod)
LIB_DIRS=('lib:usr/lib')
COMPRESSGZ=(gzip -c -f -n)
COMPRESSXZ=(xz -c -z -)
COMPRESSZST=(zstd -c -T0 -3 -)
PKGEXT='{extension}'
SRCEXT='.src.tar.gz'
PACKAGER="KoemaOS Loja"
BUILDDIR=/work/build
SRCDEST=/work/srcdest
PKGDEST=/work/out
"#
    )
}

const PACMAN_CONF: &str = "[options]\nRootDir = /\nDBPath = /var/lib/pacman/\nArchitecture = x86_64\n";

fn write(path: PathBuf, text: &str) -> Result<(), Error> {
    use std::io::Write;
    let f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path);
    f.and_then(|mut f| f.write_all(text.as_bytes())).map_err(ctx(gettext("preparar a pasta privada da montagem")))
}

/// The recipe folder as it is now against the digest the person saw.
fn check_folder(dir: &std::path::Path, digest: &str) -> Result<(), Error> {
    match recipe::read_tree(dir) {
        Ok(files) if recipe::digest(&files) == digest => Ok(()),
        Ok(_) | Err(Error::ArchiveRefused) => Err(Error::RecipeChanged),
        Err(e) => Err(e),
    }
}

/// What tools print (the build runs with `LC_ALL=C`) when they could not reach the network, lowercase:
/// name resolution, routing, refused or timed-out connections, and git, curl, wget, cargo, npm, pip and go.
const NETWORK_FAILURES: &[&str] = &[
    "could not resolve host",
    "temporary failure in name resolution",
    "name or service not known",
    "no address associated with hostname",
    "unable to resolve host address",
    "network is unreachable",
    "no route to host",
    "connection refused",
    "connection timed out",
    "operation timed out",
    "failed to connect to",
    "couldn't connect to server",
    "could not read from remote repository",
    "unable to access 'http",
    "unable to update registry",
    "spurious network error",
    "eai_again",
    "enotfound",
    "econnrefused",
    "etimedout",
    "enetunreach",
    "failed to establish a new connection",
    "no matching distribution found",
    "no such host",
    "dial tcp",
];

/// Whether the build's own output shows that it could not reach the network.
pub fn prints_network_failure(output: &str) -> bool {
    let output = output.to_lowercase();
    NETWORK_FAILURES.iter().any(|n| output.contains(n))
}

fn hex_key(k: &str) -> bool {
    [8, 16, 40, 64].contains(&k.len()) && k.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Aur {
    /// Builds what the person accepted. `accepted` says which acceptance was shown; the copy kept on
    /// disk is read again, and if it is no longer that one, nothing is built.
    pub fn build(
        &self,
        accepted: &Accepted,
        options: &Options,
        progress: &mut dyn FnMut(Progress),
        cancel: &gio::Cancellable,
    ) -> Result<Built, Error> {
        let kept = self.accepted(&accepted.record.base)?.ok_or(Error::NotAccepted)?;
        if kept.record != accepted.record || kept.recipe.digest != accepted.record.digest {
            return Err(Error::RecipeChanged);
        }
        let recipe = &kept.recipe;
        let work = Work::new(&self.work)?;
        let dirs = ["recipe", "build", "srcdest", "out", "home", "etc"].map(|d| work.dir.join(d));
        for d in &dirs[1..] {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(d).map_err(ctx(gettext("preparar a pasta privada da montagem")))?;
        }
        let etc = work.dir.join("etc");
        let meta = fs::metadata("/proc/self").map_err(ctx(gettext("saber quem é o usuário")))?;
        write(etc.join("passwd"), &format!("build:x:{}:{}:build:/work/home:/bin/bash\n", meta.uid(), meta.gid()))?;
        write(etc.join("group"), &format!("build:x:{}:\n", meta.gid()))?;
        write(etc.join("nsswitch.conf"), "passwd: files\ngroup: files\nhosts: files dns\n")?;
        write(etc.join("hosts"), "127.0.0.1 localhost\n::1 localhost\n")?;
        write(etc.join("resolv.conf"), &format!("nameserver {DNS}\n"))?;
        write(etc.join("makepkg.conf"), &makepkg_conf(&options.extension))?;
        write(etc.join("pacman.conf"), PACMAN_CONF)?;

        let job = |network: bool, argv: Vec<String>| Job {
            network,
            build_env: Some(etc.clone()),
            binds: ["recipe", "build", "srcdest", "out", "home"].iter().map(|d| (work.dir.join(d), format!("/work/{d}"), true)).collect(),
            chdir: "/work/recipe".into(),
            // inside the box only the person's uid exists: fakeroot's `0:0` makes `cp -a` get EINVAL from chown
            env: [
                ("HOME", "/work/home"), ("GNUPGHOME", "/work/home/gnupg"), ("PATH", "/usr/bin"), ("LC_ALL", "C"),
                ("TMPDIR", "/tmp"), ("FAKEROOTDONTTRYCHOWN", "1"), ("USER", "build"), ("LOGNAME", "build"), ("SHELL", "/bin/bash"),
            ]
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .to_vec(),
            argv,
            watch: Some(work.dir.clone()),
        };
        let makepkg = |flags: &[&str]| -> Vec<String> {
            ["/usr/bin/makepkg", "--noconfirm", "--config", "/etc/makepkg.conf"].iter().chain(flags).map(|s| s.to_string()).collect()
        };

        // step a: the recipe in, its keys, then the sources
        export(&recipe.files, &dirs[0])?;
        check_folder(&dirs[0], &accepted.record.digest)?;
        if !recipe.srcinfo.validpgpkeys.is_empty() {
            let keys = &recipe.srcinfo.validpgpkeys;
            if !keys.iter().all(|k| hex_key(k)) {
                return Err(Error::SrcinfoInvalid);
            }
            let script = r#"set -e
mkdir -p -m 700 "$GNUPGHOME"
for f in /work/recipe/keys/pgp/*; do [ -f "$f" ] && gpg --batch --quiet --import "$f" >/dev/null 2>&1; done || true
ks="$1"; shift
for k in "$@"; do
  gpg --batch --list-keys "$k" >/dev/null 2>&1 || gpg --batch --quiet --keyserver "$ks" --recv-keys "$k" >/dev/null 2>&1 || exit 77
done"#;
            let mut argv: Vec<String> = ["/usr/bin/bash", "-c", script, "keys", &options.keyserver].map(String::from).to_vec();
            argv.extend(keys.iter().cloned());
            let said = run(&job(true, argv), &options.limits, cancel, &mut |_| {})?;
            if said.code == Some(77) {
                return Err(Error::KeysMissing);
            }
            if !said.ok() {
                return Err(Error::PrepareFailed(said.tail));
            }
        }
        let said = run(&job(true, makepkg(&["--nobuild"])), &options.limits, cancel, &mut |l| {
            progress(Progress { step: Step::Prepare, line: l.to_string() })
        })?;
        if !said.ok() {
            return Err(Error::PrepareFailed(said.tail));
        }

        // step b: the recipe again, from the checked copy, then the build without network
        remove_tree(&dirs[0]);
        fs::DirBuilder::new().create(&dirs[0]).map_err(ctx(gettext("preparar a pasta privada da montagem")))?;
        export(&recipe.files, &dirs[0])?;
        check_folder(&dirs[0], &accepted.record.digest)?;
        let allowed = options.network == Network::AllowedInBuild;
        let said = run(&job(allowed, makepkg(&["--noextract", "--holdver"])), &options.limits, cancel, &mut |l| {
            progress(Progress { step: Step::Build, line: l.to_string() })
        })?;
        if !said.ok() {
            // makepkg's 4 is a function of the recipe that failed; the network may be the cause only if the output says so
            let maybe_network = !allowed && said.code == Some(4) && prints_network_failure(&said.tail);
            return Err(if maybe_network { Error::BuildFailedOffline(said.tail) } else { Error::BuildFailed(said.tail) });
        }
        let log = said.tail;

        let files = self.collect(recipe, &work, options, cancel)?;
        for d in ["recipe", "build", "srcdest", "home", "etc"] {
            remove_tree(&work.dir.join(d));
        }
        Ok(Built { files, log, _work: work })
    }

    /// The files in `out/`: exactly the packages of this recipe, each read inside the sandbox.
    fn collect(&self, recipe: &Recipe, work: &Work, options: &Options, cancel: &gio::Cancellable) -> Result<Vec<BuiltFile>, Error> {
        let out = work.dir.join("out");
        let mut names: Vec<String> = Vec::new();
        for e in fs::read_dir(&out).map_err(ctx(gettext("ler os pacotes montados")))?.flatten() {
            names.push(e.file_name().into_string().map_err(|_| Error::BadPackage)?);
        }
        if names.is_empty() {
            return Err(Error::NoPackages);
        }
        let vcs = ["-git", "-svn", "-hg", "-bzr", "-cvs", "-fossil", "-darcs", "-nightly"];
        let mut built: Vec<BuiltFile> = Vec::new();
        for name in names {
            let path = out.join(&name);
            let meta = fs::symlink_metadata(&path).map_err(ctx(gettext("examinar um pacote montado")))?;
            if !meta.is_file() || meta.nlink() != 1 || meta.len() > MAX_PACKAGE || !name.ends_with(&options.extension) {
                return Err(Error::BadPackage);
            }
            let job = Job {
                network: false,
                build_env: None,
                binds: vec![(path.clone(), "/pkg".into(), false)],
                chdir: "/".into(),
                env: Vec::new(),
                argv: ["/usr/bin/bsdtar", "-xOf", "/pkg", ".PKGINFO"].map(String::from).to_vec(),
                watch: None,
            };
            let limits = Limits { flood: 60 * 1024, ..ARCHIVE_LIMITS };
            let said = run(&job, &limits, cancel, &mut |_| {}).map_err(|e| if matches!(e, Error::TooMuchOutput) { Error::BadPackage } else { e })?;
            if !said.ok() {
                return Err(Error::BadPackage);
            }
            let mut info: std::collections::HashMap<&str, Vec<&str>> = Default::default();
            for line in said.tail.lines().filter(|l| !l.starts_with('#')) {
                let (k, v) = line.split_once(" = ").ok_or(Error::BadPackage)?;
                info.entry(k).or_default().push(v);
            }
            let one = |k: &str| match info.get(k).map(Vec::as_slice) {
                Some([v]) => Ok(v.to_string()),
                _ => Err(Error::BadPackage),
            };
            let (pkgname, pkgver, arch) = (one("pkgname")?, one("pkgver")?, one("arch")?);
            let declared = recipe.srcinfo.packages.iter().find(|p| p.name == pkgname).ok_or(Error::BadPackage)?;
            let version_ok = pkgver == recipe.srcinfo.version || vcs.iter().any(|s| pkgname.ends_with(s) || recipe.base.ends_with(s));
            if !version_ok
                || one("pkgbase")? != recipe.base
                || !["any", "x86_64"].contains(&arch.as_str())
                || !declared.arch.contains(&arch)
                || name != format!("{pkgname}-{pkgver}-{arch}{}", options.extension)
                || built.iter().any(|b| b.name == pkgname)
            {
                return Err(Error::BadPackage);
            }
            // makepkg completes a library named bare with the version it finds: `libfoo.so=1-64`
            let bare = |s: &str| match s.split_once('=') {
                Some((lib, _)) if lib.ends_with(".so") => lib.to_string(),
                _ => s.to_string(),
            };
            let set = |k: &str| info.get(k).map(|v| v.iter().map(|s| bare(s)).collect::<BTreeSet<_>>()).unwrap_or_default();
            let declared_set = |v: &[String]| v.iter().map(|s| bare(s)).collect::<BTreeSet<_>>();
            if set("depend") != declared_set(&declared.depends)
                || set("conflict") != declared_set(&declared.conflicts)
                || set("replaces") != declared_set(&declared.replaces)
                || set("provides") != declared_set(&declared.provides)
            {
                return Err(Error::PackageDiffers);
            }
            let list = |k: &str| info.get(k).map(|v| v.iter().map(|s| s.to_string()).collect()).unwrap_or_default();
            built.push(BuiltFile {
                sha256: sha256_file(&path)?,
                size: meta.len(),
                path,
                name: pkgname,
                version: pkgver,
                arch,
                depends: list("depend"),
                conflicts: list("conflict"),
                replaces: list("replaces"),
                provides: list("provides"),
            });
        }
        built.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(built)
    }
}

fn sha256_file(path: &std::path::Path) -> Result<String, Error> {
    let when = || gettext("somar um pacote montado");
    let mut f = fs::File::open(path).map_err(ctx(when()))?;
    let mut sum = Checksum::new(ChecksumType::Sha256).expect("glib has SHA-256");
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(ctx(when()))?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
    }
    Ok(sum.string().unwrap_or_default().to_string())
}
