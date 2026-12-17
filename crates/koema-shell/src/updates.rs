//! The system's updates: what the Painel's Atualizações page shows of PackageKit's `alpm` backend
//! ([`dbus`]), and what its two buttons ask. The system is only ever updated whole (a partial
//! upgrade is not supported on Arch, and the backend upgrades everything whatever ids it is
//! given), so there is no choosing a package. What the service says is shown as plain text, cut:
//! it comes from outside.
//!
//! The numbers below are PackageKit's own enums (`pk-enum.h`, read from the installed
//! `PackageKitGlib-1.0.typelib`, libpackagekit-glib2 1.4.1).

use gettextrs::{gettext, ngettext};

use crate::notifications::cut;

pub mod dbus;
pub mod notice;

/// The most letters of a package's name, of its version and of its repository: they come from
/// the service.
pub const MAX_NAME: usize = 100;
pub const MAX_VERSION: usize = 60;
pub const MAX_REPO: usize = 40;

/// `ErrorCode`'s `code` (PkErrorEnum) that have words of their own.
mod error {
    pub const NO_NETWORK: u32 = 2;
    pub const GPG_FAILURE: u32 = 5;
    pub const PACKAGE_DOWNLOAD_FAILED: u32 = 10;
    pub const TRANSACTION_CANCELLED: u32 = 17;
    pub const CANNOT_GET_LOCK: u32 = 26;
    pub const BAD_GPG_SIGNATURE: u32 = 30;
    pub const MISSING_GPG_SIGNATURE: u32 = 31;
    pub const PACKAGE_CORRUPT: u32 = 40;
    pub const NO_MORE_MIRRORS_TO_TRY: u32 = 43;
    pub const NO_SPACE_ON_DEVICE: u32 = 46;
    pub const NOT_AUTHORIZED: u32 = 48;
    pub const CANNOT_INSTALL_REPO_UNSIGNED: u32 = 50;
    pub const CANNOT_UPDATE_REPO_UNSIGNED: u32 = 51;
    pub const UNFINISHED_TRANSACTION: u32 = 66;
    pub const LOCK_REQUIRED: u32 = 67;
}

/// `Finished`'s `exit` (PkExitEnum).
pub mod exit {
    pub const SUCCESS: u32 = 1;
    pub const CANCELLED: u32 = 3;
    pub const NEED_UNTRUSTED: u32 = 8;
}

/// `PkStatusEnum`, the ones that say what an update is doing.
mod status {
    pub const DOWNLOAD: u32 = 8;
    pub const INSTALL: u32 = 9;
    pub const UPDATE: u32 = 10;
    pub const CLEANUP: u32 = 11;
    pub const TEST_COMMIT: u32 = 15;
    pub const COMMIT: u32 = 16;
    /// `DOWNLOAD_REPOSITORY` to `DOWNLOAD_UPDATEINFO`.
    pub const DOWNLOADS: std::ops::RangeInclusive<u32> = 20..=25;
    pub const RUN_HOOK: u32 = 36;
}

/// What the package list says of one update: its `package_id` is `name;version;arch;repo`, and
/// the id is what `UpdatePackages` must be given back, so it is kept as the service said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub id: String,
    pub name: String,
    pub version: String,
    pub repo: String,
    /// Bytes to download; `None` when the backend does not say.
    pub size: Option<u64>,
}

impl Update {
    /// The update `id` names, or `None` when it is not `name;version;arch;repo`.
    pub fn from_id(id: &str, size: Option<u64>) -> Option<Self> {
        let mut parts = id.split(';');
        let (name, version, _arch, repo) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if name.is_empty() || parts.next().is_some() {
            return None;
        }
        Some(Self {
            id: id.to_owned(),
            name: plain(name, MAX_NAME),
            version: plain(version, MAX_VERSION),
            repo: plain(repo, MAX_REPO),
            size,
        })
    }
}

/// The name of the package `id` is, for the line of what is happening.
pub fn package_name(id: &str) -> Option<String> {
    let name = id.split(';').next().filter(|name| !name.is_empty())?;
    Some(plain(name, MAX_NAME))
}

/// `text` on one line, cut: no control character from outside gets to the page.
fn plain(text: &str, most: usize) -> String {
    cut(&text.replace(|letter: char| letter.is_control(), " "), most)
}

/// What a transaction in progress is doing, in the three words the page uses, and the one for
/// what comes in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Searching,
    Downloading,
    Installing,
    Preparing,
}

impl Activity {
    /// What an update (`updating`) or a search for updates does at `Status` `status`.
    pub fn from_status(updating: bool, status: u32) -> Self {
        if !updating {
            return Self::Searching;
        }
        match status {
            status::DOWNLOAD => Self::Downloading,
            code if status::DOWNLOADS.contains(&code) => Self::Downloading,
            status::INSTALL
            | status::UPDATE
            | status::CLEANUP
            | status::TEST_COMMIT
            | status::COMMIT
            | status::RUN_HOOK => Self::Installing,
            _ => Self::Preparing,
        }
    }

    pub fn text(self) -> String {
        match self {
            Self::Searching => searching_text(),
            Self::Downloading => gettext("Baixando"),
            Self::Installing => gettext("Instalando"),
            Self::Preparing => gettext("Preparando"),
        }
    }
}

/// What a search or an update is doing now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub activity: Activity,
    /// 0 to 100; `None`: the service does not know (it says 101).
    pub percentage: Option<u32>,
    /// The package it is on, when it says.
    pub package: Option<String>,
}

/// The line over the progress bar: "Baixando · koema-a".
pub fn running_text(running: &Running) -> String {
    match &running.package {
        Some(package) => format!("{} · {package}", running.activity.text()),
        None => running.activity.text(),
    }
}

/// How an update or a search ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The system was updated; `restart` when a package asked for the computer to be restarted.
    Updated { restart: bool },
    /// What went wrong, in plain words.
    Failed(String),
}

/// What a finished update says.
pub fn outcome_text(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Updated { restart: false } => gettext("O sistema foi atualizado."),
        Outcome::Updated { restart: true } => {
            gettext("O sistema foi atualizado. Reinicie o computador para terminar.")
        }
        Outcome::Failed(text) => text.clone(),
    }
}

/// `RequireRestart`'s `type` (PkRestartEnum) that asks for the whole computer: `system`, and
/// `security-system`.
pub fn restarts_computer(kind: u32) -> bool {
    matches!(kind, 4 | 6)
}

/// What a transaction that ended badly says in plain words, from `ErrorCode`'s `code`: the
/// service's own details are for the log.
pub fn error_text(code: u32) -> String {
    match code {
        error::NO_NETWORK => gettext("Sem conexão com a internet. Confira a rede e tente de novo."),
        error::PACKAGE_DOWNLOAD_FAILED | error::NO_MORE_MIRRORS_TO_TRY => {
            gettext("Não foi possível baixar os pacotes. Confira a rede e tente de novo.")
        }
        error::NOT_AUTHORIZED => not_authorized_text(),
        error::CANNOT_GET_LOCK | error::UNFINISHED_TRANSACTION | error::LOCK_REQUIRED => gettext(
            "Outro programa está mexendo nos pacotes (o pacman, por exemplo). Espere ele terminar e \
             tente de novo.",
        ),
        error::GPG_FAILURE
        | error::BAD_GPG_SIGNATURE
        | error::MISSING_GPG_SIGNATURE
        | error::PACKAGE_CORRUPT
        | error::CANNOT_INSTALL_REPO_UNSIGNED
        | error::CANNOT_UPDATE_REPO_UNSIGNED => {
            gettext("Um pacote não tem uma assinatura confiável, e por isso nada foi instalado.")
        }
        error::NO_SPACE_ON_DEVICE => gettext("Não há espaço livre no disco para atualizar."),
        error::TRANSACTION_CANCELLED => cancelled_text(),
        _ => gettext("Não foi possível terminar. Tente de novo."),
    }
}

/// What a transaction that ended without an `ErrorCode` says, from `Finished`'s `exit`.
pub fn exit_text(exit: u32) -> String {
    match exit {
        exit::CANCELLED => cancelled_text(),
        exit::NEED_UNTRUSTED => error_text(error::BAD_GPG_SIGNATURE),
        _ => error_text(0),
    }
}

/// What a call that PackageKit answered with a D-Bus error says, from the error's name: a
/// refusal by the policy (or by the password prompt) is the only one with words of its own.
pub fn call_failure_text(name: &str) -> String {
    if ["RefusedByPolicy", "Denied", "AccessDenied"]
        .into_iter()
        .any(|refusal| name.ends_with(refusal))
    {
        return not_authorized_text();
    }
    error_text(0)
}

fn not_authorized_text() -> String {
    gettext("O sistema não autorizou.")
}

fn cancelled_text() -> String {
    gettext("Foi cancelado.")
}

/// Where pacman's configuration is.
pub const PACMAN_CONF: &str = "/etc/pacman.conf";

/// The packages and groups `pacman.conf` holds back (`IgnorePkg` and `IgnoreGroup` of its
/// `[options]`). PackageKit does not know them: it lists and upgrades them all the same (seen on
/// an Arch VM), where `pacman -Syu` would leave them.
/// shortcut: an `Include` inside `[options]` is not followed; read it if anyone holds packages that way.
pub fn held(pacman_conf: &str) -> Vec<String> {
    let mut options = false;
    let mut held = Vec::new();
    for line in pacman_conf.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.starts_with('[') {
            options = line == "[options]";
        } else if options
            && let Some((key, value)) = line.split_once('=')
            && matches!(key.trim(), "IgnorePkg" | "IgnoreGroup")
        {
            held.extend(value.split_whitespace().map(str::to_owned));
        }
    }
    held
}

/// Why there is no "Atualizar tudo" while `held` (from [`held`], not empty) are held back.
pub fn held_text(held: &[String]) -> String {
    gettext(
        "O pacman.conf bloqueia {} e o serviço de atualizações não respeita esse bloqueio. \
         Atualize pelo terminal, com sudo pacman -Syu.",
    )
    .replace("{}", &cut(&held.join(", "), MAX_NAME))
}

/// What the page says while it looks for updates.
pub fn searching_text() -> String {
    gettext("Procurando atualizações")
}

/// Why the page is dimmed when PackageKit is not there.
pub fn absent_text() -> String {
    gettext("O serviço de atualizações não está instalado ou não está rodando.")
}

/// `bytes` as "950 B", "1,5 kB", "112 MB" or "2,3 GB": decimal units, one decimal under 10.
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "kB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    let number = if value < 10.0 {
        format!("{value:.1}").replace('.', ",")
    } else {
        format!("{value:.0}")
    };
    format!("{number} {}", UNITS[unit])
}

/// The page's header line: "O sistema está atualizado", or "3 atualizações · 112 MB".
pub fn header_text(count: usize, total: Option<u64>) -> String {
    if count == 0 {
        return gettext("O sistema está atualizado");
    }
    let how_many = count_text(count);
    match total {
        Some(total) => format!("{how_many} · {}", size_text(total)),
        None => how_many,
    }
}

/// The header line after a search that failed with no update known: not that all is up to date.
pub fn unknown_text() -> String {
    gettext("Não foi possível saber se há atualizações")
}

/// Why a search failed when PackageKit gives no reason of its own: it says only "unexpected error"
/// for a repository it cannot read or whose key the system does not know, and pacman names it.
pub fn unread_text() -> String {
    gettext("Um dos repositórios não pôde ser lido. Para ver o motivo, rode no terminal: sudo pacman -Syu")
}

/// "1 atualização", "3 atualizações".
pub fn count_text(count: usize) -> String {
    let number = u32::try_from(count).unwrap_or(u32::MAX);
    ngettext("{count} atualização", "{count} atualizações", number).replace("{count}", &count.to_string())
}

/// The aviso's title and body for `count` updates waiting.
pub fn notice_texts(count: usize) -> (String, String) {
    (gettext("Atualizações disponíveis"), count_text(count))
}

/// The sum of the sizes the backend gave, or `None` when it gave none.
pub fn total_size(updates: &[Update]) -> Option<u64> {
    updates
        .iter()
        .filter_map(|update| update.size)
        .reduce(u64::saturating_add)
}
