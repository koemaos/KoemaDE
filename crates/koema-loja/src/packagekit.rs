//! What the system knows of its packages, asked of PackageKit on the bus the caller passes (the
//! system's, or a test's own): which are installed, which are called what is typed, and their
//! versions and sizes. Never alpm, never the pacman database. What changes the system (install,
//! remove, refresh) is in `install`, over the same transactions.
//!
//! A transaction as the Atualizações page opens them: `CreateTransaction`, `SetHints`, one
//! method, then its signals until `Finished`. The signals are subscribed to by the transaction's
//! path before the method is called, so none is missed.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use gettextrs::gettext;
use glib::{Variant, variant::ToVariant};

const PACKAGEKIT: &str = "org.freedesktop.PackageKit";
const ROOT: &str = "/org/freedesktop/PackageKit";
const TRANSACTION: &str = "org.freedesktop.PackageKit.Transaction";
/// PackageKit's filters are bits (`1 << PkFilterEnum`): installed is enum 2, newest 16.
const FILTER_INSTALLED: u64 = 1 << 2;
const FILTER_NEWEST: u64 = 1 << 16;
const CALL_TIMEOUT_MS: i32 = 60_000;
/// A real install waits for the password and the download: no call is cut short by the clock.
const LONG_CALL_TIMEOUT_MS: i32 = i32::MAX;
/// How long PackageKit is given to quit when asked to (it takes up to ten seconds).
const QUIT_WAIT_S: u32 = 30;
const BUS: &str = "org.freedesktop.DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// A package as PackageKit lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// `name;version;arch;data`, which the other calls take.
    pub id: String,
    pub name: String,
    pub version: String,
    pub summary: String,
    pub installed: bool,
    /// PackageKit's `Info` as the signal said it (what a simulation is going to do with it).
    pub info: u32,
}

impl Package {
    fn new(info: u32, id: String, summary: String) -> Self {
        let mut parts = id.split(';');
        let name = parts.next().unwrap_or_default().to_owned();
        let version = parts.next().unwrap_or_default().to_owned();
        // the data of an installed package starts with `installed`; `info` 1 is the same
        let installed = info == 1 || parts.nth(1).is_some_and(|data| data.starts_with("installed"));
        Self {
            id,
            name,
            version,
            summary,
            installed,
            info,
        }
    }
}

impl Package {
    /// The repository the package is in, as PackageKit's id says it: `core`, `extra` and
    /// `multilib` are Arch's, `koema` is the KoemaOS's own.
    pub fn repo(&self) -> &str {
        let data = self.id.split(';').nth(3).unwrap_or_default();
        data.strip_prefix("installed:").unwrap_or(data)
    }
}

/// The sizes of a package, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Size {
    /// What it takes on the disk once installed.
    pub installed: u64,
    /// What there is to download, when PackageKit says.
    pub download: Option<u64>,
}

/// Why PackageKit gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing provides it on the bus (or there is no bus): it is not installed or not running.
    Absent,
    /// It answered with an error, in its own words.
    Failed(String),
}

/// Why a transaction did not do what it was asked, in the cases the Loja tells apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// Nothing provides PackageKit (or it went in the middle).
    Absent,
    /// The password was refused, or its window closed.
    Refused,
    Cancelled,
    /// A download failed: the local database may be old.
    Download(String),
    /// PackageKit's `ErrorCode`, and its own words for it.
    Said(u32, String),
    /// A call that PackageKit answered with an error.
    Failed(String),
    /// What makes the system work: the Loja does not even ask.
    System,
    /// A package file that the build made is no longer what it was.
    FileChanged,
}

impl From<Trouble> for Failure {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Absent => Failure::Absent,
            Trouble::Download(details) | Trouble::Said(_, details) | Trouble::Failed(details) => Failure::Failed(details),
            Trouble::Refused | Trouble::System | Trouble::FileChanged => Failure::Failed("refused".to_owned()),
            Trouble::Cancelled => Failure::Failed("cancelled".to_owned()),
        }
    }
}

impl Trouble {
    fn from_code(code: u32, details: String) -> Self {
        match code {
            error::TRANSACTION_CANCELLED => Self::Cancelled,
            error::NOT_AUTHORIZED => Self::Refused,
            error::PACKAGE_DOWNLOAD_FAILED | error::NO_MORE_MIRRORS_TO_TRY | error::REPO_NOT_FOUND => Self::Download(details),
            _ => Self::Said(code, details),
        }
    }

    /// Whether a refresh of the local database may cure it.
    pub fn is_old_database(&self) -> bool {
        matches!(self, Self::Download(_))
    }

    /// Whether the service's own list is not what the disk has (a `pacman -Sy` ran after it read
    /// the databases): a plan that could not find a package of the list it just gave. Nothing was
    /// changed. Only the service starting again cures it.
    pub fn is_stale_list(&self) -> bool {
        matches!(self, Self::Said(error::PACKAGE_NOT_FOUND, _))
    }

    /// What it says to a person who never used Linux; the service's own words go to the log.
    pub fn text(&self) -> String {
        match self {
            Self::Absent => gettext(
                "O serviço de pacotes do sistema parou no meio do caminho. O que ele já tinha começado pode ter sido \
                 feito: confira em Instalados. Depois tente de novo.",
            ),
            Self::Refused => gettext(
                "A senha de administrador não foi aceita, ou a janela da senha foi fechada. Nada foi mudado. \
                 Tente de novo e digite a senha.",
            ),
            Self::Cancelled => gettext("Foi cancelado. Nada ficou pela metade."),
            Self::System => gettext("Faz parte do sistema, e por isso não pode ser removido."),
            Self::FileChanged => gettext("O arquivo montado mudou antes de ser instalado, e por isso o pacote não foi instalado. Tente de novo."),
            Self::Download(_) => gettext(
                "A conexão com a internet falhou durante o download, ou o endereço do repositório não respondeu. Nada foi mudado no computador. Confira a rede e tente de novo.",
            ),
            Self::Failed(_) => gettext("Não foi possível terminar. Tente de novo daqui a pouco."),
            Self::Said(code, _) => match *code {
                error::NO_NETWORK => gettext("Sem conexão com a internet. Confira a rede e tente de novo."),
                error::CANNOT_GET_LOCK | error::UNFINISHED_TRANSACTION | error::LOCK_REQUIRED => gettext(
                    "Outro programa está mexendo nos pacotes (o pacman, por exemplo). Espere ele terminar e tente de novo.",
                ),
                error::GPG_FAILURE
                | error::BAD_GPG_SIGNATURE
                | error::MISSING_GPG_SIGNATURE
                | error::PACKAGE_CORRUPT
                | error::CANNOT_INSTALL_REPO_UNSIGNED => {
                    gettext("Um pacote não tem uma assinatura confiável, e por isso nada foi mudado.")
                }
                error::PACKAGE_NOT_FOUND => gettext(
                    "A lista de pacotes do sistema mudou e o serviço de pacotes ainda não a leu. Nada foi mudado. Tente de novo daqui a um minuto.",
                ),
                error::NO_SPACE_ON_DEVICE => gettext("Não há espaço livre no disco. Apague alguma coisa e tente de novo."),
                error::DEP_RESOLUTION_FAILED | error::CANNOT_REMOVE_SYSTEM_PACKAGE => {
                    gettext("Outros programas precisam dele, e por isso ele não pode sair.")
                }
                error::FILE_CONFLICTS | error::PACKAGE_CONFLICTS => {
                    gettext("Este pacote briga com outro que já está instalado, e por isso nada foi mudado.")
                }
                _ => gettext("Não foi possível terminar. Tente de novo daqui a pouco."),
            },
        }
    }

    /// The service's own words, for the log.
    pub fn details(&self) -> &str {
        match self {
            Self::Download(details) | Self::Said(_, details) | Self::Failed(details) => details,
            _ => "",
        }
    }
}

/// `PkErrorEnum`, the ones the Loja words.
mod error {
    pub const NO_NETWORK: u32 = 2;
    pub const GPG_FAILURE: u32 = 5;
    pub const PACKAGE_NOT_FOUND: u32 = 8;
    pub const PACKAGE_DOWNLOAD_FAILED: u32 = 10;
    pub const DEP_RESOLUTION_FAILED: u32 = 13;
    pub const REPO_NOT_FOUND: u32 = 19;
    pub const TRANSACTION_CANCELLED: u32 = 17;
    pub const CANNOT_REMOVE_SYSTEM_PACKAGE: u32 = 20;
    pub const CANNOT_GET_LOCK: u32 = 26;
    pub const BAD_GPG_SIGNATURE: u32 = 30;
    pub const MISSING_GPG_SIGNATURE: u32 = 31;
    pub const FILE_CONFLICTS: u32 = 35;
    pub const PACKAGE_CONFLICTS: u32 = 36;
    pub const PACKAGE_CORRUPT: u32 = 40;
    pub const NO_MORE_MIRRORS_TO_TRY: u32 = 43;
    pub const NO_SPACE_ON_DEVICE: u32 = 46;
    pub const NOT_AUTHORIZED: u32 = 48;
    pub const CANNOT_INSTALL_REPO_UNSIGNED: u32 = 50;
    pub const UNFINISHED_TRANSACTION: u32 = 66;
    pub const LOCK_REQUIRED: u32 = 67;
}

/// `PkExitEnum`, the ones that matter here.
const EXIT_SUCCESS: u32 = 1;
const EXIT_CANCELLED: u32 = 3;

/// How far a running transaction is, as its properties say (`Percentage`, `Status`, `AllowCancel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// 0 to 100, none while PackageKit does not know (it says 101).
    pub percentage: Option<u32>,
    /// `PkStatusEnum`.
    pub status: u32,
    pub allow_cancel: bool,
}

impl Default for Progress {
    fn default() -> Self {
        Self { percentage: None, status: 0, allow_cancel: true }
    }
}

/// `PkStatusEnum`'s words for what a transaction is doing, in plain Portuguese; none for the
/// ones that say nothing useful.
pub fn status_text(status: u32) -> Option<String> {
    Some(match status {
        1 | 30 => gettext("Esperando outro programa de pacotes terminar"),
        31 => gettext("Esperando a senha de administrador"),
        13 | 14 | 15 => gettext("Conferindo os pacotes"),
        8 | 20..=25 => gettext("Baixando"),
        9 | 16 => gettext("Instalando"),
        6 => gettext("Removendo"),
        11 | 36 => gettext("Terminando"),
        _ => return None,
    })
}

/// Keeps the transaction a running operation is on, so that something else can cancel it.
#[derive(Clone, Default)]
pub struct Control(Rc<ControlState>);

#[derive(Default)]
struct ControlState {
    path: RefCell<Option<String>>,
    cancel_asked: Cell<bool>,
}

impl Control {
    /// Whether `Cancel` was asked.
    pub fn cancelled(&self) -> bool {
        self.0.cancel_asked.get()
    }
}

/// What a running transaction can tell: how far it is.
pub type Sink = Rc<dyn Fn(Progress)>;

/// What the transaction subscribed to: dropped, it unsubscribes, however the transaction ends.
type Subscriptions = Vec<gio::SignalSubscription>;

/// How a transaction is run.
#[derive(Default)]
pub(crate) struct Options {
    /// The call may ask the administrator's password by the session's own prompt.
    pub interactive: bool,
    pub sink: Option<Sink>,
    pub control: Option<Control>,
}

/// PackageKit on a bus.
#[derive(Clone)]
pub struct Client {
    connection: Option<gio::DBusConnection>,
    /// The transactions this client opened: what the others say is not its own.
    own: Rc<RefCell<HashSet<String>>>,
}

/// What PackageKit says of a package besides its sizes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Details {
    pub license: Option<String>,
    pub description: String,
}

#[derive(Default)]
pub(crate) struct Said {
    pub packages: Vec<Package>,
    pub sizes: HashMap<String, Size>,
    pub details: HashMap<String, Details>,
    pub error: Option<(u32, String)>,
    pub exit: u32,
}

/// Says when what the lists hold may have changed: the updates, the installed packages, or a
/// transaction of somebody else that ended. Dropped, it stops.
pub struct Changes(#[allow(dead_code)] Subscriptions);

impl Client {
    pub fn new(connection: Option<gio::DBusConnection>) -> Self {
        Self { connection, own: Rc::default() }
    }

    /// The packages installed.
    pub async fn installed(&self) -> Result<Vec<Package>, Failure> {
        Ok(self.ask("GetPackages", (FILTER_INSTALLED,).to_variant()).await?.packages)
    }

    /// Asks PackageKit to quit (`SuggestDaemonQuit`, which any user may call, with no password) and
    /// waits until it has, so that the next call starts it again and it reads the databases as
    /// they are on the disk now. A service that is not running has nothing to read again. One that
    /// does not quit in `QUIT_WAIT_S` seconds is left: the next try says what happens.
    pub async fn restart_service(&self) -> Result<(), Trouble> {
        let Some(connection) = &self.connection else {
            return Err(Trouble::Absent);
        };
        let bus = |method: &str, args: Variant| connection.call_future(Some(BUS), "/org/freedesktop/DBus", BUS, method, Some(&args), None, gio::DBusCallFlags::NONE, CALL_TIMEOUT_MS);
        let running = bus("NameHasOwner", (PACKAGEKIT,).to_variant()).await.map_err(trouble)?;
        if running.get::<(bool,)>() != Some((true,)) {
            return Ok(());
        }
        let gone = Rc::new(Cell::new(false));
        let flag = gone.clone();
        // the old owner leaving is the quit, even if a new one takes the name in the same breath
        let _watch = connection.subscribe_to_signal(
            Some(BUS),
            Some(BUS),
            Some("NameOwnerChanged"),
            None,
            Some(PACKAGEKIT),
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if signal.parameters.get::<(String, String, String)>().is_some_and(|(_, old, _)| !old.is_empty()) {
                    flag.set(true);
                }
            },
        );
        connection
            .call_future(Some(PACKAGEKIT), ROOT, PACKAGEKIT, "SuggestDaemonQuit", None, None, gio::DBusCallFlags::NONE, CALL_TIMEOUT_MS)
            .await
            .map_err(trouble)?;
        for _ in 0..QUIT_WAIT_S * 10 {
            if gone.get() {
                break;
            }
            glib::timeout_future(std::time::Duration::from_millis(100)).await;
        }
        Ok(())
    }

    /// The updates of the system that wait.
    pub async fn updates(&self) -> Result<Vec<Package>, Failure> {
        Ok(self.ask("GetUpdates", (0u64,).to_variant()).await?.packages)
    }

    /// The packages whose name has `query`, the newest of each, installed or not.
    pub async fn search_names(&self, query: &str) -> Result<Vec<Package>, Failure> {
        let args = (FILTER_NEWEST, vec![query.to_owned()]).to_variant();
        Ok(self.ask("SearchNames", args).await?.packages)
    }

    /// The sizes of the packages `ids`, by id; one PackageKit does not know is left out.
    pub async fn sizes(&self, ids: Vec<String>) -> Result<HashMap<String, Size>, Failure> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(self.ask("GetDetails", (ids,).to_variant()).await?.sizes)
    }

    /// The sizes and the other details of the package `id`.
    pub async fn details(&self, id: &str) -> Result<(Option<Size>, Details), Failure> {
        let mut said = self.ask("GetDetails", (vec![id.to_owned()],).to_variant()).await?;
        Ok((said.sizes.remove(id), said.details.remove(id).unwrap_or_default()))
    }

    /// `callback` runs whenever PackageKit says the updates or the installed packages changed, or a
    /// transaction that is not this client's ended: no polling, and none of this client's own
    /// transactions answer it.
    pub fn changes(&self, callback: impl Fn() + 'static) -> Option<Changes> {
        let connection = self.connection.clone()?;
        let callback = Rc::new(callback);
        let mut ids = Vec::new();
        for member in ["UpdatesChanged", "InstalledChanged"] {
            let callback = callback.clone();
            ids.push(connection.subscribe_to_signal(
                Some(PACKAGEKIT),
                Some(PACKAGEKIT),
                Some(member),
                Some(ROOT),
                None,
                gio::DBusSignalFlags::NONE,
                move |_| callback(),
            ));
        }
        let own = self.own.clone();
        ids.push(connection.subscribe_to_signal(
            Some(PACKAGEKIT),
            Some(TRANSACTION),
            Some("Finished"),
            None,
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if !own.borrow().contains(signal.object_path) {
                    callback();
                }
            },
        ));
        Some(Changes(ids))
    }

    /// One transaction of reading: `method` with `args`, and what it said.
    async fn ask(&self, method: &str, args: Variant) -> Result<Said, Failure> {
        Ok(self.transact(method, args, Options::default()).await?)
    }

    /// One transaction: `method` with `args`, and what it said, until `Finished`.
    pub(crate) async fn transact(&self, method: &str, args: Variant, options: Options) -> Result<Said, Trouble> {
        let Some(connection) = &self.connection else {
            return Err(Trouble::Absent);
        };
        let (flags, timeout) = match options.interactive {
            true => (gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, LONG_CALL_TIMEOUT_MS),
            false => (gio::DBusCallFlags::NONE, CALL_TIMEOUT_MS),
        };
        let call = |path: &str, interface: &str, method: &str, args: Option<&Variant>| {
            connection.call_future(Some(PACKAGEKIT), path, interface, method, args, None, flags, timeout)
        };
        let created = call(ROOT, PACKAGEKIT, "CreateTransaction", None).await.map_err(trouble)?;
        let path = created
            .get::<(glib::variant::ObjectPath,)>()
            .map(|(path,)| path.to_string())
            .ok_or_else(|| Trouble::Failed(String::new()))?;
        self.own.borrow_mut().insert(path.clone());
        if let Some(control) = &options.control {
            *control.0.path.borrow_mut() = Some(path.clone());
        }
        let said = Rc::new(RefCell::new(Said::default()));
        // `Finished`, with the waker of whoever waits for it
        let finished: Rc<RefCell<(bool, Option<std::task::Waker>)>> = Rc::default();
        let signalled = finished.clone();
        // PackageKit going away in the middle: its name loses its owner, and nobody will say
        // `Finished` (the way `updates/dbus.rs` finds out too)
        let gone = Rc::new(Cell::new(false));
        let (went, waiting) = (gone.clone(), finished.clone());
        let mut subscriptions: Subscriptions = Vec::new();
        subscriptions.push(connection.subscribe_to_signal(
            Some(BUS),
            Some(BUS),
            Some("NameOwnerChanged"),
            None,
            Some(PACKAGEKIT),
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if signal.parameters.get::<(String, String, String)>().is_some_and(|(_, _, new)| new.is_empty()) {
                    went.set(true);
                    let mut waiting = waiting.borrow_mut();
                    waiting.0 = true;
                    if let Some(waker) = waiting.1.take() {
                        waker.wake();
                    }
                }
            },
        ));
        let collected = said.clone();
        subscriptions.push(connection.subscribe_to_signal(
            Some(PACKAGEKIT),
            Some(TRANSACTION),
            None,
            Some(&path),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let mut said = collected.borrow_mut();
                match signal.signal_name {
                    "Package" => {
                        if let Some((info, id, summary)) = signal.parameters.get::<(u32, String, String)>() {
                            said.packages.push(Package::new(info, id, summary));
                        }
                    }
                    "Details" => {
                        if let Some((values,)) = signal.parameters.get::<(HashMap<String, Variant>,)>() {
                            let text = |key: &str| values.get(key).and_then(Variant::get::<String>);
                            let number = |key: &str| values.get(key).and_then(Variant::get::<u64>);
                            if let Some(id) = text("package-id").or_else(|| text("package_id")) {
                                said.details.insert(
                                    id.clone(),
                                    Details {
                                        license: text("license").filter(|license| !license.is_empty()),
                                        description: text("description").unwrap_or_default(),
                                    },
                                );
                                said.sizes.insert(
                                    id,
                                    Size {
                                        installed: number("size").unwrap_or_default(),
                                        download: number("download-size"),
                                    },
                                );
                            }
                        }
                    }
                    "ErrorCode" => {
                        if let Some((code, details)) = signal.parameters.get::<(u32, String)>() {
                            said.error = Some((code, details));
                        }
                    }
                    "Finished" => {
                        said.exit = signal.parameters.get::<(u32, u32)>().map_or(0, |(exit, _)| exit);
                        drop(said);
                        let mut finished = signalled.borrow_mut();
                        finished.0 = true;
                        if let Some(waker) = finished.1.take() {
                            waker.wake();
                        }
                    }
                    _ => {}
                }
            },
        ));
        if let Some(sink) = options.sink.clone() {
            let state = Rc::new(Cell::new(Progress::default()));
            subscriptions.push(connection.subscribe_to_signal(
                Some(PACKAGEKIT),
                Some(PROPERTIES),
                Some("PropertiesChanged"),
                Some(&path),
                Some(TRANSACTION),
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    let Some((_, values, _)) = signal.parameters.get::<(String, HashMap<String, Variant>, Vec<String>)>() else {
                        return;
                    };
                    let mut now = state.get();
                    if let Some(percentage) = values.get("Percentage").and_then(Variant::get::<u32>) {
                        now.percentage = (percentage <= 100).then_some(percentage);
                    }
                    if let Some(status) = values.get("Status").and_then(Variant::get::<u32>) {
                        now.status = status;
                    }
                    if let Some(allow) = values.get("AllowCancel").and_then(Variant::get::<bool>) {
                        now.allow_cancel = allow;
                    }
                    if now != state.get() {
                        state.set(now);
                        sink(now);
                    }
                },
            ));
        }
        // the hints: the session's language and, for what asks the password, that a person is there
        let _held = subscriptions;
        let hints = (vec![format!("locale={}", locale()), format!("interactive={}", options.interactive)],).to_variant();
        call(&path, TRANSACTION, "SetHints", Some(&hints)).await.map_err(trouble)?;
        call(&path, TRANSACTION, method, Some(&args)).await.map_err(trouble)?;
        std::future::poll_fn(|context| {
            let mut finished = finished.borrow_mut();
            match finished.0 {
                true => std::task::Poll::Ready(()),
                false => {
                    finished.1 = Some(context.waker().clone());
                    std::task::Poll::Pending
                }
            }
        })
        .await;
        if gone.get() {
            return Err(Trouble::Absent);
        }
        let said = said.take();
        match (&said.error, said.exit) {
            (Some((code, details)), _) => Err(Trouble::from_code(*code, details.clone())),
            (None, EXIT_SUCCESS) => Ok(said),
            (None, EXIT_CANCELLED) => Err(Trouble::Cancelled),
            (None, exit) => Err(Trouble::Failed(format!("it ended with exit {exit} and no reason"))),
        }
    }

    /// Asks the transaction `control` is on to stop (`Cancel`); PackageKit says by its own
    /// `ErrorCode` and `Finished` how it ended.
    pub async fn cancel(&self, control: &Control) {
        let Some(connection) = &self.connection else { return };
        let Some(path) = control.0.path.borrow().clone() else { return };
        control.0.cancel_asked.set(true);
        let _ = connection
            .call_future(Some(PACKAGEKIT), &path, TRANSACTION, "Cancel", None, None, gio::DBusCallFlags::NONE, CALL_TIMEOUT_MS)
            .await;
    }
}

/// The error of a call, in the cases the Loja tells apart.
fn trouble(mut error: glib::Error) -> Trouble {
    let name = gio::DBusError::remote_error(&error).unwrap_or_default().to_string();
    if ["ServiceUnknown", "NameHasNoOwner", "NoReply"].iter().any(|absent| name.ends_with(absent)) {
        return Trouble::Absent;
    }
    // a refusal by the policy, or by the prompt of the password
    if ["RefusedByPolicy", "Denied", "AccessDenied"].iter().any(|refusal| name.ends_with(refusal)) {
        return Trouble::Refused;
    }
    gio::DBusError::strip_remote_error(&mut error);
    Trouble::Failed(error.message().to_owned())
}

/// The locale the service words its messages in: the session's own.
fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .filter(|value| value != "C" && value != "POSIX")
        .unwrap_or_else(|| "pt_BR.UTF-8".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_connection_is_the_connection_and_no_text_guesses_a_restart() {
        // the download failed, no mirror answered, the repository's address was not found
        for code in [10, 43, 19] {
            let trouble = Trouble::from_code(code, "x".into());
            assert!(matches!(trouble, Trouble::Download(_)), "{code}");
            let text = trouble.text();
            assert!(text.contains("conexão") && text.contains("Nada foi mudado"), "{text}");
        }
        let all = [Trouble::Absent, Trouble::Refused, Trouble::Cancelled, Trouble::Download(String::new()), Trouble::Failed(String::new()), Trouble::System, Trouble::FileChanged]
            .into_iter()
            .chain([0, 2, 26, 5, 46, 13, 35, 99].map(|code| Trouble::from_code(code, String::new())));
        for trouble in all {
            assert!(!trouble.text().to_lowercase().contains("reinicie"), "{trouble:?}");
        }
    }
}
