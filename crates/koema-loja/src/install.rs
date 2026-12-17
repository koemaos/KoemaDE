//! Installing and removing packages of the repositories through PackageKit: the simulation, the
//! judgement of what it lists, and the one real call that can follow it.
//!
//! The rules, from PackageKit 1.4.1's alpm backend: `InstallPackages` always queues a whole system
//! upgrade too, accepts replacements and removes conflicting packages without asking, and picks the
//! first provider by itself; without `ONLY_TRUSTED` it turns the signature checks off. So every call
//! here carries `ONLY_TRUSTED` (one function builds the flags), a real call takes an [`Approved`],
//! which only a simulation that was judged gives, and the Loja never updates: a plan that would
//! update anything installed is not approved.

use std::collections::{HashMap, HashSet};

use glib::variant::ToVariant;

use crate::packagekit::{Client, Control, Failure, Options, Package, Sink, Trouble};

/// `TransactionFlag`'s `ONLY_TRUSTED` and `SIMULATE` as the bits the methods take.
const ONLY_TRUSTED: u64 = 1 << 1;
const SIMULATE: u64 = 1 << 2;
const FILTER_INSTALLED: u64 = 1 << 2;

/// The flags of every install and removal, simulated or not: never without `ONLY_TRUSTED`.
fn flags(simulate: bool) -> u64 {
    ONLY_TRUSTED | if simulate { SIMULATE } else { 0 }
}

/// `PkInfoEnum`, as a simulation says what it would do with a package.
mod info {
    pub const UPDATING: u32 = 11;
    pub const INSTALLING: u32 = 12;
    pub const REMOVING: u32 = 13;
    pub const OBSOLETING: u32 = 15;
    pub const REINSTALLING: u32 = 19;
    pub const DOWNGRADING: u32 = 20;
    pub const INSTALL: u32 = 27;
    pub const REMOVE: u32 = 28;
    pub const DOWNGRADE: u32 = 30;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Install,
    Remove,
}

/// A package in a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub version: String,
    pub id: String,
}

impl From<&Package> for Item {
    fn from(package: &Package) -> Self {
        Self { name: package.name.clone(), version: package.version.clone(), id: package.id.clone() }
    }
}

/// What a simulation listed, sorted. Only a simulation makes one (`seal`), and it has no `Clone`.
#[derive(Debug)]
pub struct Plan {
    kind: Kind,
    /// What was asked for.
    pub asked: Vec<Item>,
    /// New packages that come along (the dependencies).
    pub new: Vec<Item>,
    /// Installed packages that would be updated: the Loja never does that.
    pub updates: Vec<Item>,
    /// Installed packages that would go (removed, replaced, or anything not understood), other
    /// than the ones asked to be removed.
    pub goes: Vec<Item>,
    /// What there is to download, when PackageKit says.
    pub download: Option<u64>,
    ids: Vec<String>,
    /// Keeps a plan from being made outside this module.
    #[allow(dead_code)]
    seal: (),
}

/// A plan that was judged and goes on: the only thing the real call takes. Nothing outside this
/// module can make one, or a plan:
///
/// ```compile_fail
/// let plan = koema_loja::install::Approved(todo!());
/// ```
///
/// ```compile_fail
/// let plan = koema_loja::install::Plan { asked: vec![], new: vec![], updates: vec![], goes: vec![], download: None };
/// ```
#[derive(Debug)]
pub struct Approved(Plan);

/// What the person is asked, with "Cancelar" as the default.
#[derive(Debug)]
pub struct Question(Plan);

impl Question {
    pub fn plan(&self) -> &Plan {
        &self.0
    }

    /// The person said yes.
    pub fn yes(self) -> Approved {
        Approved(self.0)
    }
}

#[derive(Debug)]
pub enum Verdict {
    /// Only new packages: goes on.
    Go(Approved),
    /// It would update this many packages; nothing is done until they are updated, by the Painel.
    Updates(usize),
    /// It would remove or replace something, or it is a removal: ask first.
    Ask(Question),
    /// It would take away these, which make the system work (or may: it is not known yet): never.
    System(Vec<String>),
}

impl Plan {
    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn judge(self, protection: &Protection) -> Verdict {
        // what goes along with a removal, or makes room for an install, is protected as what was asked is
        let system: Vec<String> =
            self.goes.iter().map(|item| item.name.clone()).filter(|name| protection.can_remove(name) != Some(true)).collect();
        match self.kind {
            _ if !system.is_empty() => Verdict::System(system),
            Kind::Install if !self.updates.is_empty() => Verdict::Updates(self.updates.len()),
            Kind::Install if self.goes.is_empty() => Verdict::Go(Approved(self)),
            _ => Verdict::Ask(Question(self)),
        }
    }

    /// The names of everything the plan said.
    fn names(&self) -> HashSet<&str> {
        [&self.asked, &self.new, &self.updates, &self.goes].into_iter().flatten().map(|item| item.name.as_str()).collect()
    }
}

/// Sorts what a simulation listed. Anything not clearly "new package, not installed" is not new:
/// the doubt goes to `goes` (and is asked), or to `updates` (and waits).
fn classify(kind: Kind, ids: Vec<String>, listed: Vec<Package>, installed: &dyn Fn(&str) -> bool) -> Option<Plan> {
    let wanted: HashSet<&str> = ids.iter().filter_map(|id| id.split(';').next()).collect();
    let (mut asked, mut new, mut updates, mut goes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for package in &listed {
        let item = Item::from(package);
        let is_asked = wanted.contains(package.name.as_str());
        match (kind, package.info) {
            (Kind::Install, info::INSTALLING | info::INSTALL) if is_asked && !installed(&package.name) => asked.push(item),
            (Kind::Install, info::INSTALLING | info::INSTALL) if !installed(&package.name) => new.push(item),
            (Kind::Remove, info::REMOVING | info::REMOVE) if is_asked => asked.push(item),
            (Kind::Install, info::UPDATING | info::REINSTALLING | info::DOWNGRADING | info::DOWNGRADE) => updates.push(item),
            // an installed package that "installs", a removal, a replacement or what is not understood
            _ => goes.push(item),
        }
    }
    // what was asked must be in the plan, or the simulation is not about it
    (asked.len() == wanted.len()).then_some(Plan { kind, asked, new, updates, goes, download: None, ids, seal: () })
}

/// What a real transaction did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The packages the transaction touched that the plan did not say.
    pub unplanned: Vec<String>,
}

impl Client {
    /// What installing the package `id` would do: nothing is done, nothing asked of the password.
    pub async fn simulate_install(&self, id: String, installed: &dyn Fn(&str) -> bool) -> Result<Plan, Trouble> {
        self.simulate_install_ids(vec![id], installed).await
    }

    /// [`Client::simulate_install`] of several packages in one transaction.
    pub async fn simulate_install_ids(&self, ids: Vec<String>, installed: &dyn Fn(&str) -> bool) -> Result<Plan, Trouble> {
        let said = self.transact("InstallPackages", (flags(true), ids.clone()).to_variant(), Options::default()).await?;
        let mut plan = classify(Kind::Install, ids, said.packages, installed)
            .ok_or_else(|| Trouble::Failed("the simulation does not list what was asked".to_owned()))?;
        // what there is to download: the new packages' sizes, when PackageKit has them all
        let new: Vec<String> = plan.asked.iter().chain(&plan.new).map(|item| item.id.clone()).collect();
        if let Ok(sizes) = self.sizes(new.clone()).await {
            plan.download = new.iter().map(|id| sizes.get(id).and_then(|size| size.download)).sum();
        }
        Ok(plan)
    }

    /// What removing the installed package `id` would do, with the dependencies nobody else uses.
    /// What makes the system work is refused before anything is asked.
    pub async fn simulate_remove(&self, id: String, protection: &Protection) -> Result<Plan, Trouble> {
        let name = id.split(';').next().unwrap_or_default();
        if protection.can_remove(name) != Some(true) {
            return Err(Trouble::System);
        }
        let ids = vec![id];
        let args = (flags(true), ids.clone(), false, true).to_variant();
        let said = self.transact("RemovePackages", args, Options::default()).await?;
        classify(Kind::Remove, ids, said.packages, &|_| true)
            .ok_or_else(|| Trouble::Failed("the simulation does not list what was asked".to_owned()))
    }

    /// Renews the local database (`RefreshCache`): a download that answered 404 asks for it.
    pub async fn refresh(&self) -> Result<(), Trouble> {
        self.transact("RefreshCache", (false,).to_variant(), Options::default()).await.map(drop)
    }

    /// The one real call: what was judged, with the password asked by the session's prompt, and
    /// what it did that the plan did not say.
    pub async fn run(&self, approved: Approved, control: Control, sink: Sink) -> Result<Outcome, Trouble> {
        let Approved(plan) = approved;
        let (method, args) = match plan.kind {
            Kind::Install => ("InstallPackages", (flags(false), plan.ids.clone()).to_variant()),
            Kind::Remove => ("RemovePackages", (flags(false), plan.ids.clone(), false, true).to_variant()),
        };
        let options = Options { interactive: true, sink: Some(sink), control: Some(control) };
        let said = self.transact(method, args, options).await?;
        let planned = plan.names();
        let mut unplanned: Vec<String> = said
            .packages
            .iter()
            .filter(|package| matches!(package.info, info::UPDATING | info::INSTALLING | info::REMOVING | info::OBSOLETING))
            .map(|package| package.name.clone())
            .filter(|name| !planned.contains(name.as_str()))
            .collect();
        unplanned.sort();
        unplanned.dedup();
        Ok(Outcome { unplanned })
    }

    /// The installed packages that need `id`, by name (`RequiredBy`).
    pub async fn required_by(&self, id: &str) -> Result<Vec<String>, Failure> {
        let args = (FILTER_INSTALLED, vec![id.to_owned()], false).to_variant();
        let said = self.transact("RequiredBy", args, Options::default()).await?;
        Ok(said.packages.into_iter().map(|package| package.name).collect())
    }

    /// What makes the system work, asked of PackageKit: the packages the KoemaOS metapackage needs
    /// (all the way down), the Loja, the packages pacman holds, and whoever owns `files` (the
    /// kernel images, the boot loader's tools). `installed` is every installed package by name.
    pub async fn protection(&self, installed: &HashMap<String, Package>, hold: &[String], files: &[String]) -> Result<Protection, Failure> {
        let mut roots: HashSet<String> = SYSTEM.iter().map(|name| (*name).to_owned()).chain(hold.iter().cloned()).collect();
        if !files.is_empty() {
            let args = (FILTER_INSTALLED, files.to_vec()).to_variant();
            roots.extend(self.transact("SearchFiles", args, Options::default()).await?.packages.into_iter().map(|p| p.name));
        }
        let ids: Vec<String> = roots.iter().filter_map(|name| installed.get(name)).map(|package| package.id.clone()).collect();
        let mut names = roots;
        if !ids.is_empty() {
            let args = (FILTER_INSTALLED, ids, true).to_variant();
            names.extend(self.transact("DependsOn", args, Options::default()).await?.packages.into_iter().map(|p| p.name));
        }
        Ok(Protection(Some(names)))
    }
}

/// The roots of what makes the system work, by name: the KoemaOS metapackage, which needs the rest
/// of the Koema and the services (see `packaging/koemaos`), the Loja itself, and what a computer
/// needs to start and to reach its disks, which no package of ours needs (see `iso/packages.koema`).
const SYSTEM: [&str; 12] = [
    "koemaos",
    "koema-loja",
    "base",
    "linux-firmware",
    "amd-ucode",
    "intel-ucode",
    "efibootmgr",
    "cryptsetup",
    "lvm2",
    "btrfs-progs",
    "dosfstools",
    "e2fsprogs",
];

/// What the Loja never removes: until PackageKit has answered (or when it could not) nothing is
/// known, and the answer to "can it go" is none.
#[derive(Debug, Default, Clone)]
pub struct Protection(Option<HashSet<String>>);

impl Protection {
    /// What is known to be part of the system, by name.
    pub fn of(names: impl IntoIterator<Item = String>) -> Self {
        Self(Some(names.into_iter().collect()))
    }

    /// `Some(true)` it may go, `Some(false)` it is part of the system, `None` not known (yet).
    pub fn can_remove(&self, name: &str) -> Option<bool> {
        self.0.as_ref().map(|names| !names.contains(name))
    }
}

/// The names `HoldPkg` holds in the text of `pacman.conf`, or pacman's own default.
pub fn hold_pkg(pacman_conf: Option<&str>) -> Vec<String> {
    let Some(text) = pacman_conf else {
        return ["pacman", "glibc"].map(str::to_owned).to_vec();
    };
    text.lines()
        .filter_map(|line| line.split('#').next()?.trim().strip_prefix("HoldPkg"))
        .filter_map(|rest| rest.trim_start().strip_prefix('='))
        .flat_map(|names| names.split_whitespace().map(str::to_owned))
        .collect()
}

/// The files whose owners are never removed: the kernel images installed under `modules_dir`
/// (`/usr/lib/modules`) and the boot loaders' tools.
pub fn system_files(modules_dir: &std::path::Path) -> Vec<String> {
    let kernels = std::fs::read_dir(modules_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|version| version.path().join("vmlinuz"))
        .filter(|image| image.exists())
        .map(|image| image.display().to_string());
    let loaders = ["/usr/bin/grub-install", "/usr/bin/bootctl", "/usr/bin/refind-install", "/usr/bin/limine"];
    kernels.chain(loaders.map(str::to_owned)).collect()
}

// Local package files: what the AUR's build made -------------------------------------------------
//
// What the AUR's build made is installed by our own root helper (`koema-aur-instalar`), not by
// PackageKit (it refuses every unsigned file, and loosening the system's signature rules would
// open it to any repository added later). So these types are stricter than the rest: they take only
// what `koema_aur::Built` gives, check the files again right before, and go on only when
// `pacman -U --print` (run as the user, nothing changes) lists exactly our files, each in the version
// of the file. Anything else it lists (a package pulled from a repository, an update) stops it, and
// the person is told what.

use std::path::{Path, PathBuf};

use gettextrs::gettext;
use koema_aur::{Built, BuiltFile, recipe::dep_name};

/// A built file as it was checked: the facts the checks are made against again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalFile {
    path: PathBuf,
    name: String,
    version: String,
    arch: String,
    sha256: String,
    size: u64,
    /// What the package says it would take away from the system.
    conflicts: Vec<String>,
}

impl From<&BuiltFile> for LocalFile {
    fn from(file: &BuiltFile) -> Self {
        Self {
            path: file.path.clone(),
            name: file.name.clone(),
            version: file.version.clone(),
            arch: file.arch.clone(),
            sha256: file.sha256.clone(),
            size: file.size,
            conflicts: file.conflicts.iter().chain(&file.replaces).cloned().collect(),
        }
    }
}

/// Why the Loja does not install the built files, in what the person is told. Nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The simulation lists more than our files: these packages (installed, updated, removed or
    /// replaced), each with what would happen to it.
    More(Vec<(String, Change)>),
    /// A listed package of ours is not the file's version or architecture, or is some other change.
    Other(String),
    /// The simulation does not list one of our files.
    Missing(String),
    /// A file of ours is a package that is part of the system.
    Protected(String),
    /// The package says it conflicts with, or replaces, an installed package: PackageKit would remove
    /// it without asking. The flag says whether the other is part of the system.
    Conflict { ours: String, theirs: String, system: bool },
    /// What is not known yet (what is part of the system) is a no.
    Unknown,
    /// The file is not what the build gave, or is no longer.
    Changed(String),
    /// `pacman -U --print` could not make a plan (a missing dependency, say): its first line, cleaned.
    Cannot(String),
}

/// What a simulation said it would do to a package that is not ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    Install,
    Update,
    Remove,
    Other,
}

impl Refusal {
    /// How many updates of the system wait, when they are all that stands in the way.
    pub fn only_updates(&self) -> Option<usize> {
        match self {
            Refusal::More(items) if items.iter().all(|(_, change)| *change == Change::Update) => Some(items.len()),
            _ => None,
        }
    }

    /// What the person reads: what the Loja found, and that nothing was changed.
    pub fn text(&self) -> String {
        let nothing = gettext("O pacote não foi instalado.");
        match self {
            Refusal::More(items) => {
                let list = |change: Change| items.iter().filter(|(_, c)| *c == change).map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
                let mut said = vec![gettext("Instalar este pacote mexeria em outros programas do computador, e a Loja só instala o que montou.")];
                for (change, what) in [
                    (Change::Update, gettext("Seriam atualizados: {}.")),
                    (Change::Install, gettext("Seriam instalados também: {}.")),
                    (Change::Remove, gettext("Sairiam do computador: {}.")),
                    (Change::Other, gettext("Seriam trocados ou mudados: {}.")),
                ] {
                    let names = list(change);
                    if !names.is_empty() {
                        said.push(what.replace("{}", &names));
                    }
                }
                if items.iter().any(|(_, c)| *c == Change::Update) {
                    said.push(gettext("Atualize o sistema pelo Painel de Configurações e tente de novo."));
                }
                said.push(nothing);
                said.join(" ")
            }
            Refusal::Other(name) => {
                gettext("O sistema faria com {} algo diferente do que foi montado (outra versão ou outra arquitetura). {}").replacen("{}", name, 1).replacen("{}", &nothing, 1)
            }
            Refusal::Missing(name) => {
                gettext("A conferência do sistema não falou de {}, e por isso a Loja não instala. {}").replacen("{}", name, 1).replacen("{}", &nothing, 1)
            }
            Refusal::Protected(name) => {
                gettext("{} tem o nome de um pacote que faz parte do sistema, e a Loja nunca troca esses. {}").replacen("{}", name, 1).replacen("{}", &nothing, 1)
            }
            Refusal::Conflict { ours, theirs, system } => {
                let base = gettext("{} diz que não convive com {}, que já está instalado. O sistema o tiraria sem perguntar, e por isso a Loja não instala. {}")
                    .replacen("{}", ours, 1)
                    .replacen("{}", theirs, 1)
                    .replacen("{}", &nothing, 1);
                match system {
                    true => format!("{base} {}", gettext("{} faz parte do sistema.").replace("{}", theirs)),
                    false => format!("{base} {}", gettext("Se quiser mesmo trocar, remova {} antes, pela Loja.").replace("{}", theirs)),
                }
            }
            Refusal::Unknown => gettext(
                "A Loja ainda não sabe o que faz parte do sistema, e por isso não instala. Feche e abra a Loja de novo e tente outra vez. O pacote não foi instalado.",
            ),
            Refusal::Changed(name) => {
                gettext("O arquivo de {} mudou depois de montado, e por isso não foi instalado. {} Tente de novo.").replacen("{}", name, 1).replacen("{}", &nothing, 1)
            }
            Refusal::Cannot(why) => {
                gettext("O sistema não conseguiu fazer o plano da instalação ({}). {}").replacen("{}", why, 1).replacen("{}", &nothing, 1)
            }
        }
    }
}

/// Our files, simulated and judged: only `judge` makes a [`LocalApproved`] of one, and it has no
/// `Clone`.
#[derive(Debug)]
pub struct LocalPlan {
    files: Vec<LocalFile>,
    /// How much the packages weigh.
    pub size: u64,
    #[allow(dead_code)]
    seal: (),
}

/// A plan of local files that was judged: the only thing [`Client::install_files`] takes.
///
/// ```compile_fail
/// let plan = koema_loja::install::LocalApproved(todo!());
/// ```
#[derive(Debug)]
pub struct LocalApproved(LocalPlan);

impl LocalApproved {
    /// The packages this installs, by name.
    pub fn names(&self) -> Vec<&str> {
        self.0.files.iter().map(|file| file.name.as_str()).collect()
    }
}

/// What is known before PackageKit is asked: a name that is part of the system, or a package that says
/// it takes away one that is installed (PackageKit would remove it without asking).
fn precheck(files: &[LocalFile], installed: &dyn Fn(&str) -> bool, protection: &Protection) -> Result<(), Refusal> {
    for file in files {
        // what the package says it takes away, and is installed: PackageKit would remove it by itself
        let conflicts = file.conflicts.iter().map(|name| dep_name(name));
        if let Some(theirs) = conflicts.into_iter().find(|name| installed(name) && *name != file.name) {
            return Err(Refusal::Conflict { ours: file.name.clone(), theirs: theirs.to_owned(), system: protection.can_remove(theirs) != Some(true) });
        }
        match protection.can_remove(&file.name) {
            None => return Err(Refusal::Unknown),
            Some(false) => return Err(Refusal::Protected(file.name.clone())),
            Some(true) => {}
        }
    }
    Ok(())
}

/// What `pacman -U --print` listed against our files: `Ok` only when it is exactly them, in their
/// versions. `pending` are the system's updates PackageKit knows of: an extra package that is one of
/// them is a wait for the updates, any other extra is a refusal.
fn judge_local(
    files: &[LocalFile],
    listed: &[(String, String)],
    pending: &HashSet<String>,
    installed: &dyn Fn(&str) -> bool,
    protection: &Protection,
) -> Result<(), Refusal> {
    precheck(files, installed, protection)?;
    let mut more: Vec<(String, Change)> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut odd: Option<String> = None;
    for (name, version) in listed {
        match files.iter().find(|file| &file.name == name) {
            None => more.push((name.clone(), if pending.contains(name) { Change::Update } else if installed(name) { Change::Other } else { Change::Install })),
            Some(file) => {
                if *version != file.version || !seen.insert(file.name.as_str()) {
                    odd.get_or_insert_with(|| file.name.clone());
                }
            }
        }
    }
    if !more.is_empty() {
        more.sort();
        more.dedup();
        return Err(Refusal::More(more));
    }
    if let Some(name) = odd {
        return Err(Refusal::Other(name));
    }
    match files.iter().find(|file| !seen.contains(file.name.as_str())) {
        Some(file) => Err(Refusal::Missing(file.name.clone())),
        None => Ok(()),
    }
}

/// The file is what the build gave: in one folder with the others, a plain file with one name, the
/// size and the SHA-256 it had, and named for its package. Reads the whole file: not on the main thread.
fn check_file(file: &LocalFile, folder: &Path) -> Result<(), Refusal> {
    use std::{io::Read, os::unix::fs::MetadataExt};
    let changed = || Refusal::Changed(file.name.clone());
    let name = file.path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let named = name
        .strip_prefix(&format!("{}-{}-{}.pkg.tar.", file.name, file.version, file.arch))
        .is_some_and(|ext| ext == "xz" || ext == "gz");
    if !file.path.is_absolute() || file.path.parent() != Some(folder) || !named {
        return Err(changed());
    }
    let meta = std::fs::symlink_metadata(&file.path).map_err(|_| changed())?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() != file.size {
        return Err(changed());
    }
    let mut sum = glib::Checksum::new(glib::ChecksumType::Sha256).ok_or_else(changed)?;
    let mut read = std::fs::File::open(&file.path).map_err(|_| changed())?;
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        match read.read(&mut buffer).map_err(|_| changed())? {
            0 => break,
            n => sum.update(&buffer[..n]),
        }
    }
    match sum.string().as_deref() == Some(file.sha256.as_str()) {
        true => Ok(()),
        false => Err(changed()),
    }
}

/// Every file of `files` against what the build gave, off the main thread.
async fn check_files(files: Vec<LocalFile>) -> Result<(), Refusal> {
    let folder = files.first().and_then(|file| file.path.parent().map(Path::to_path_buf)).unwrap_or_default();
    let name = files.first().map(|file| file.name.clone()).unwrap_or_default();
    gio::spawn_blocking(move || files.iter().try_for_each(|file| check_file(file, &folder)))
        .await
        .unwrap_or(Err(Refusal::Changed(name)))
}

/// `pacman`, as the user runs it for the plan: the system's, or the one a test names.
pub fn pacman_program() -> PathBuf {
    #[cfg(feature = "test-server")]
    if let Some(program) = std::env::var_os("KOEMA_LOJA_AUR_PACMAN") {
        return program.into();
    }
    "/usr/bin/pacman".into()
}

/// What `pacman -U --print` would install for `files`, as `(name, version)`: run as the user, in a
/// fixed environment; nothing is changed. Its words are a stranger's: only a cleaned first line is kept.
fn print_plan(pacman: &Path, files: &[LocalFile]) -> Result<Vec<(String, String)>, String> {
    let clean = |text: &str| text.chars().filter(|c| !c.is_control()).take(200).collect::<String>();
    let output = std::process::Command::new(pacman)
        .args(["-U", "--noconfirm", "--print", "--print-format", "%n %v", "--"])
        .args(files.iter().map(|file| &file.path))
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("LC_ALL", "C.UTF-8")
        .current_dir("/")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| clean(&error.to_string()))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(clean(said.lines().find(|line| !line.trim().is_empty()).unwrap_or("sem resposta")));
    }
    Ok(String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| line.trim().split_once(' ')).map(|(name, version)| (name.to_owned(), version.to_owned())).collect())
}

impl Client {
    /// What installing `names` of what `built` made would do, judged. Nothing is done and no password
    /// is asked. `installed` says whether a package is installed now.
    pub async fn simulate_files(
        &self,
        built: &Built,
        names: &[String],
        installed: &dyn Fn(&str) -> bool,
        protection: &Protection,
    ) -> Result<Result<LocalApproved, Refusal>, Trouble> {
        self.simulate_local(&built.files, names, installed, protection, &pacman_program()).await
    }

    /// [`Client::simulate_files`] over files a test made up (a `Built` only comes from a real build),
    /// with the `pacman` a test names.
    #[cfg(feature = "test-server")]
    pub async fn simulate_files_of(
        &self,
        files: &[BuiltFile],
        names: &[String],
        installed: &dyn Fn(&str) -> bool,
        protection: &Protection,
        pacman: &Path,
    ) -> Result<Result<LocalApproved, Refusal>, Trouble> {
        self.simulate_local(files, names, installed, protection, pacman).await
    }

    async fn simulate_local(
        &self,
        built: &[BuiltFile],
        names: &[String],
        installed: &dyn Fn(&str) -> bool,
        protection: &Protection,
        pacman: &Path,
    ) -> Result<Result<LocalApproved, Refusal>, Trouble> {
        let files: Vec<LocalFile> = built.iter().filter(|file| names.contains(&file.name)).map(LocalFile::from).collect();
        // a name asked for that the build did not make is not ours to install
        if files.len() != names.len() || files.is_empty() {
            return Ok(Err(Refusal::Missing(names.iter().find(|n| !files.iter().any(|f| &f.name == *n)).cloned().unwrap_or_default())));
        }
        if let Err(refusal) = check_files(files.clone()).await {
            return Ok(Err(refusal));
        }
        if let Err(refusal) = precheck(&files, installed, protection) {
            return Ok(Err(refusal));
        }
        let (program, listed_files) = (pacman.to_path_buf(), files.clone());
        let listed = match gio::spawn_blocking(move || print_plan(&program, &listed_files)).await {
            Ok(Ok(listed)) => listed,
            Ok(Err(why)) => return Ok(Err(Refusal::Cannot(why))),
            Err(_) => return Ok(Err(Refusal::Cannot(String::new()))),
        };
        // the updates that wait are PackageKit's to say, not the plan's
        let updates = self.updates().await.map_err(|failure| match failure {
            Failure::Absent => Trouble::Absent,
            Failure::Failed(why) => Trouble::Failed(why),
        })?;
        let pending: HashSet<String> = updates.into_iter().map(|package| package.name).collect();
        let size = files.iter().map(|file| file.size).sum();
        Ok(judge_local(&files, &listed, &pending, installed, protection).map(|()| LocalApproved(LocalPlan { files, size, seal: () })))
    }
}

impl LocalApproved {
    /// What the helper is given: `(sha256, path)` of each file, after one more look at the files (a
    /// file that changed is never offered, and no password is asked for it). Off the main thread.
    pub async fn pairs(self) -> Result<Vec<(String, PathBuf)>, Refusal> {
        let files = self.0.files;
        check_files(files.clone()).await?;
        Ok(files.into_iter().map(|file| (file.sha256, file.path)).collect())
    }
}
