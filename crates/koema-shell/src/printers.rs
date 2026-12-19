//! The printers CUPS knows, as the Painel's Impressoras page shows them: the list with the state
//! each says of itself, the queue of each, the default, and the few things the page changes (cancel
//! a job, add a printer by its address, remove it, print a test page). CUPS is spoken to by IPP over
//! its local socket ([`ipp`]), not by its web interface. Calls block: the view runs them off the
//! main loop. What CUPS says is shown as plain text, cut: it comes from outside.
//!
//! The default is the user's own: a `Default` line of `~/.cups/lpoptions`, which CUPS' client
//! library (and so GTK's print dialog) reads before the server's default. The server's default
//! (`CUPS-Set-Default`) needs an administrator in CUPS' policy and is only read, as the fallback.
//! Add and remove are the calls CUPS' policy keeps for its `SystemGroup`: a refusal is
//! [`Error::NotAuthorized`].

use std::path::{Path, PathBuf};

use gettextrs::gettext;

use crate::notifications::cut;

pub mod helper;
pub mod ipp;
pub mod notice;
use ipp::{
    Failure, GROUP_JOB, GROUP_OPERATION, GROUP_PRINTER, Message, Request, TAG_ENUM, TAG_MIME, TAG_NAME,
    TAG_URI,
};

/// CUPS' local socket.
pub const SOCKET: &str = "/run/cups/cups.sock";
/// The most letters of a text from CUPS shown.
pub const MAX_TEXT: usize = 120;
/// The most printers and jobs read.
pub const MAX_ITEMS: usize = 200;

/// Why a call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// CUPS is not running (nothing on the socket).
    Absent,
    /// CUPS wants an administrator for this.
    NotAuthorized,
    /// CUPS answered no: its own words, cut.
    Refused(String),
    /// Anything else: the socket broke, the answer made no sense.
    Broken(String),
    /// The printing helper (`cups-pk-helper`, on the system bus) failed; not CUPS.
    Helper(String),
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Absent => Error::Absent,
            Failure::Unauthorized => Error::NotAuthorized,
            Failure::Broken(what) => Error::Broken(cut(&what, MAX_TEXT)),
        }
    }
}

impl Error {
    /// What the page says of it.
    pub fn text(&self) -> String {
        match self {
            Error::Absent => gettext("O serviço de impressão (CUPS) não está rodando."),
            Error::NotAuthorized => gettext("O CUPS pede permissão de administrador para isto."),
            Error::Refused(why) => format!("{} {why}", gettext("O CUPS recusou:")),
            Error::Broken(why) => format!("{} {why}", gettext("Falha ao falar com o CUPS:")),
            Error::Helper(why) => format!("{} {why}", gettext("Falha ao falar com o auxiliar de impressão:")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Processing,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Printer {
    pub name: String,
    /// What the queue says of itself (`printer-info`), the name when empty.
    pub info: String,
    pub device_uri: String,
    pub state: State,
    /// The keywords of `printer-state-reasons`, `none` left out.
    pub reasons: Vec<String>,
    pub accepting: bool,
    /// A queue CUPS made by itself for a printer announced on the network, which is not removed.
    pub temporary: bool,
    /// A queue `cups-browsed` keeps for a printer announced on the network (its `implicitclass`
    /// device): it makes the queue again within seconds of its being removed (seen in the VM).
    pub browsed: bool,
}

impl Printer {
    /// Whether the user can remove it: not a temporary queue, and not one `cups-browsed` brings back.
    pub fn removable(&self) -> bool {
        !self.temporary && !self.browsed
    }

    /// The state in words, with what the printer says is wrong when it does.
    pub fn status_text(&self) -> String {
        let problem = |reason: &str| {
            reason
                .rsplit_once('-')
                .map_or(reason, |(base, _)| base)
                .to_owned()
        };
        let has = |base: &str| self.reasons.iter().any(|r| problem(r) == base);
        if has("media-empty") || has("media-needed") {
            return gettext("Sem papel");
        }
        if has("toner-empty") || has("marker-supply-empty") {
            return gettext("Sem tinta ou toner");
        }
        if has("toner-low") || has("marker-supply-low") {
            return gettext("Pouca tinta ou toner");
        }
        if has("media-jam") {
            return gettext("Papel preso");
        }
        if has("offline") || has("connecting-to-device") {
            return gettext("Desligada ou fora de alcance");
        }
        match self.state {
            State::Stopped => gettext("Parada"),
            State::Processing => gettext("Imprimindo"),
            State::Idle if !self.accepting => gettext("Não aceita trabalhos"),
            State::Idle => gettext("Pronta"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Pending,
    Held,
    Processing,
    Stopped,
    Canceled,
    Aborted,
    Completed,
}

impl JobState {
    pub fn text(self) -> String {
        match self {
            JobState::Pending => gettext("Na fila"),
            JobState::Held => gettext("Retido"),
            JobState::Processing => gettext("Imprimindo"),
            JobState::Stopped => gettext("Parado"),
            JobState::Canceled => gettext("Cancelado"),
            JobState::Aborted => gettext("Falhou"),
            JobState::Completed => gettext("Concluído"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: i32,
    /// The queue it is on.
    pub printer: String,
    pub name: String,
    pub user: String,
    pub state: JobState,
    /// The keywords of `job-state-reasons`, `none` left out.
    pub reasons: Vec<String>,
}

/// The address the user typed as the URI of a queue and the name to give it: a `ipp://` or
/// `ipps://` address as it is, a host or IP (with a port maybe) as `ipp://host/ipp/print`, the path
/// every IPP Everywhere printer answers on.
pub fn parse_address(text: &str) -> Result<(String, String), String> {
    let text = text.trim();
    let (scheme, rest) = match text.split_once("://") {
        Some((scheme @ ("ipp" | "ipps"), rest)) => (scheme, rest),
        Some(_) => return Err(gettext("Use um endereço ipp://… ou o nome ou IP da impressora.")),
        None => ("ipp", text),
    };
    let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    let host = authority
        .rsplit_once(':')
        .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
        .map_or(authority, |(h, _)| h);
    let valid = !host.is_empty()
        && host.len() <= 253
        && authority
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c))
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/-_.%".contains(c));
    if !valid {
        return Err(gettext("Endereço inválido."));
    }
    let path = if path.is_empty() { "ipp/print" } else { path };
    let name: String = (host.chars())
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let name: String = name.trim_matches('_').chars().take(MAX_NAME).collect();
    Ok((format!("{scheme}://{authority}/{path}"), name))
}

/// The most characters of a queue's name CUPS takes.
pub const MAX_NAME: usize = 127;

/// `base`, or `base_2`, `base_3`… the first not in `taken` (whatever the case: CUPS' names are
/// not case sensitive), within [`MAX_NAME`].
pub fn free_name<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let base: String = base.chars().take(MAX_NAME).collect();
    let used = |name: &str| taken.clone().any(|t| t.eq_ignore_ascii_case(name));
    let mut name = base.clone();
    let mut n = 2;
    while used(&name) {
        let suffix = format!("_{n}");
        name = format!(
            "{}{suffix}",
            base.chars().take(MAX_NAME - suffix.len()).collect::<String>()
        );
        n += 1;
    }
    name
}

/// The user running this: the one place that says who, for the Shell's watch and the Painel's page.
pub fn user_name() -> String {
    glib::user_name().to_string_lossy().into_owned()
}

/// A talker to CUPS over `socket`, asking as `user`.
pub struct Client {
    socket: PathBuf,
    user: String,
}

/// `name` as a part of a URI: every byte but the unreserved ones escaped.
fn escape(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn printer_uri(name: &str) -> String {
    format!("ipp://localhost/printers/{}", escape(name))
}

/// The HTTP path of a queue.
fn queue_path(name: &str) -> String {
    format!("/printers/{}", escape(name))
}

fn check(message: Message) -> Result<Message, Error> {
    match message.code {
        0x0000..=0x00ff => Ok(message),
        0x0401..=0x0403 => Err(Error::NotAuthorized),
        code => {
            let said = message
                .find(GROUP_OPERATION, "status-message")
                .and_then(|a| a.str());
            Err(Error::Refused(cut(
                said.unwrap_or(&format!("0x{code:04x}")),
                MAX_TEXT,
            )))
        }
    }
}

impl Client {
    pub fn new(socket: impl Into<PathBuf>, user: impl Into<String>) -> Self {
        Client {
            socket: socket.into(),
            user: user.into(),
        }
    }

    /// CUPS on its own socket (`KOEMA_CUPS_SOCKET` names another: the tests' own), as the user
    /// running this.
    pub fn system() -> Self {
        Client::new(
            std::env::var_os("KOEMA_CUPS_SOCKET").unwrap_or_else(|| SOCKET.into()),
            user_name(),
        )
    }

    /// The user the calls are made as.
    pub fn user(&self) -> &str {
        &self.user
    }

    /// Whether CUPS' socket is there. Without it nothing is asked: connecting to the socket is what
    /// starts `cupsd` (socket activation).
    pub fn socket_present(&self) -> bool {
        self.socket.exists()
    }

    fn call(&self, request: Request, path: &str, document: &[u8]) -> Result<Message, Error> {
        check(self.exchange(request, path, document)?)
    }

    /// The answer as it came, whatever its status.
    fn exchange(&self, request: Request, path: &str, document: &[u8]) -> Result<Message, Error> {
        let body = request.finish(document).map_err(Error::Broken)?;
        let answer = ipp::post(&self.socket, path, &body, &self.user)?;
        let (message, _) = ipp::decode(&answer).map_err(|e| Error::Broken(cut(&e, MAX_TEXT)))?;
        Ok(message)
    }

    fn request(&self, operation: u16) -> Request {
        let mut request = Request::new(operation, 1);
        request.string(TAG_NAME, "requesting-user-name", &self.user);
        request
    }

    /// Every printer, the temporary ones too.
    pub fn printers(&self) -> Result<Vec<Printer>, Error> {
        let mut request = Request::new(ipp::OP_GET_PRINTERS, 1);
        request.string(TAG_NAME, "requesting-user-name", &self.user);
        request.keywords(
            "requested-attributes",
            &[
                "printer-name",
                "printer-info",
                "device-uri",
                "printer-state",
                "printer-state-reasons",
                "printer-is-accepting-jobs",
                "printer-is-temporary",
            ],
        );
        let answer = self.exchange(request, "/", &[])?;
        // CUPS answers "not found" (No destinations added.) when there is no queue: an empty list
        if answer.code == 0x0406 {
            return Ok(Vec::new());
        }
        let answer = check(answer)?;
        let mut printers = Vec::new();
        for group in answer
            .groups
            .iter()
            .filter(|g| g.tag == GROUP_PRINTER)
            .take(MAX_ITEMS)
        {
            let get = |name: &str| group.attributes.iter().find(|a| a.name == name);
            let Some(name) = get("printer-name").and_then(|a| a.str()) else {
                continue;
            };
            // identifiers are not cut: they go back to CUPS in URIs
            let name = name.to_owned();
            let info = get("printer-info")
                .and_then(|a| a.str())
                .filter(|s| !s.is_empty());
            let device_uri = get("device-uri")
                .and_then(|a| a.str())
                .map(str::to_owned)
                .unwrap_or_default();
            printers.push(Printer {
                info: info.map_or_else(|| name.clone(), |s| cut(s, MAX_TEXT)),
                name,
                browsed: device_uri.starts_with("implicitclass:"),
                device_uri,
                state: match get("printer-state").and_then(|a| a.int()) {
                    Some(4) => State::Processing,
                    Some(5) => State::Stopped,
                    _ => State::Idle,
                },
                reasons: (get("printer-state-reasons")
                    .map(|a| a.strs())
                    .unwrap_or_default()
                    .into_iter())
                .filter(|r| *r != "none")
                .map(|r| cut(r, MAX_TEXT))
                .collect(),
                accepting: get("printer-is-accepting-jobs")
                    .and_then(|a| a.bool())
                    .unwrap_or(true),
                temporary: get("printer-is-temporary")
                    .and_then(|a| a.bool())
                    .unwrap_or(false),
            });
        }
        Ok(printers)
    }

    /// The server's default printer, if it has one.
    pub fn server_default(&self) -> Result<Option<String>, Error> {
        let mut request = Request::new(ipp::OP_GET_DEFAULT, 1);
        request.string(TAG_NAME, "requesting-user-name", &self.user);
        request.keywords("requested-attributes", &["printer-name"]);
        match self.call(request, "/", &[]) {
            Ok(answer) => Ok(answer
                .find(GROUP_PRINTER, "printer-name")
                .and_then(|a| a.str())
                .map(str::to_owned)),
            // 0x0406: no default is set
            Err(Error::Refused(_)) => Ok(None),
            Err(other) => Err(other),
        }
    }

    /// The jobs of `printer` not yet done, oldest first.
    pub fn jobs(&self, printer: &str) -> Result<Vec<Job>, Error> {
        let mut request = self.request(ipp::OP_GET_JOBS);
        request.string(TAG_URI, "printer-uri", &printer_uri(printer));
        request.string(ipp::TAG_KEYWORD, "which-jobs", "not-completed");
        request.keywords("requested-attributes", JOB_ATTRIBUTES);
        let answer = self.call(request, &queue_path(printer), &[])?;
        Ok(read_jobs(&answer, printer))
    }

    /// The user's own jobs of every queue, of the history (`which`: `completed`) or the ones not done
    /// (`not-completed`), the newest `limit` of them, oldest first.
    pub fn user_jobs(&self, which: &str, limit: i32) -> Result<Vec<Job>, Error> {
        let mut request = self.request(ipp::OP_GET_JOBS);
        request.string(TAG_URI, "printer-uri", "ipp://localhost/");
        request.string(ipp::TAG_KEYWORD, "which-jobs", which);
        request.bool("my-jobs", true);
        request.int(ipp::TAG_INTEGER, "limit", limit);
        request.keywords("requested-attributes", JOB_ATTRIBUTES);
        let answer = self.call(request, "/", &[])?;
        Ok(read_jobs(&answer, ""))
    }

    /// The name of job `id` on `printer`, asked of the job itself: a list of jobs answers a job
    /// that CUPS no longer has in memory from a lighter record, which can lack the name.
    pub fn job_name(&self, printer: &str, id: i32) -> Result<String, Error> {
        let mut request = self.request(ipp::OP_GET_JOB_ATTRIBUTES);
        request.string(TAG_URI, "printer-uri", &printer_uri(printer));
        request.int(ipp::TAG_INTEGER, "job-id", id);
        request.keywords("requested-attributes", &["job-name"]);
        let answer = self.call(request, &queue_path(printer), &[])?;
        Ok(answer
            .find(GROUP_JOB, "job-name")
            .and_then(|name| name.str())
            .map(|name| cut(name, MAX_TEXT))
            .unwrap_or_default())
    }

    /// Cancels job `id`: CUPS lets the owner do it without asking anyone.
    pub fn cancel(&self, printer: &str, id: i32) -> Result<(), Error> {
        let mut request = self.request(ipp::OP_CANCEL_JOB);
        request.string(TAG_URI, "printer-uri", &printer_uri(printer));
        request.int(ipp::TAG_INTEGER, "job-id", id);
        self.call(request, &queue_path(printer), &[]).map(|_| ())
    }

    /// Adds a queue for the printer at `address` (see [`parse_address`]) that CUPS makes by asking
    /// the printer what it can do (IPP Everywhere); returns the queue's name. Needs an administrator.
    pub fn add(&self, address: &str) -> Result<String, Error> {
        let plan = self.plan_add(address)?;
        plan.ipp(self)?;
        Ok(plan.name().to_owned())
    }

    /// What adding the printer at `address` is: the queue's name and its device URI, read from what
    /// CUPS has now, so as never to take the name of a queue that exists (CUPS-Add-Modify-Printer
    /// would modify it) or add the same printer twice.
    pub fn plan_add(&self, address: &str) -> Result<Admin, Error> {
        let (uri, name) = parse_address(address).map_err(Error::Refused)?;
        if name.is_empty() {
            return Err(Error::Refused(gettext("Endereço inválido.")));
        }
        let existing = self.printers()?;
        if let Some(same) = existing.iter().find(|p| p.device_uri == uri) {
            return Err(Error::Refused(format!(
                "{} {}",
                gettext("Esta impressora já existe:"),
                same.info
            )));
        }
        let name = free_name(&name, existing.iter().map(|p| p.name.as_str()));
        Ok(Admin::Add { name, uri })
    }

    /// Removes the queue `name`. Needs an administrator.
    pub fn remove(&self, name: &str) -> Result<(), Error> {
        Admin::Remove {
            name: name.to_owned(),
        }
        .ipp(self)
    }

    /// Prints CUPS' own test page (a PDF), a plain text one when the file is not there; returns the job.
    pub fn test_page(&self, name: &str, test_file: &Path) -> Result<i32, Error> {
        let (document, format) = match std::fs::read(test_file) {
            Ok(bytes) => (bytes, "application/pdf"),
            Err(_) => (gettext("Página de teste do Koema\n").into_bytes(), "text/plain"),
        };
        let mut request = self.request(ipp::OP_PRINT_JOB);
        request.string(TAG_URI, "printer-uri", &printer_uri(name));
        request.string(TAG_NAME, "job-name", &gettext("Página de teste"));
        request.string(TAG_MIME, "document-format", format);
        let answer = self.call(request, &queue_path(name), &document)?;
        answer
            .find(GROUP_JOB, "job-id")
            .and_then(|a| a.int())
            .ok_or_else(|| Error::Broken("no job id".into()))
    }
}

/// What a Get-Jobs asks for.
const JOB_ATTRIBUTES: &[&str] = &[
    "job-id",
    "job-name",
    "job-state",
    "job-state-reasons",
    "job-originating-user-name",
    "job-printer-uri",
];

/// The jobs of a Get-Jobs answer, oldest first; a job with no queue of its own in the answer is on
/// `printer`.
fn read_jobs(answer: &Message, printer: &str) -> Vec<Job> {
    let mut jobs = Vec::new();
    for group in answer
        .groups
        .iter()
        .filter(|g| g.tag == GROUP_JOB)
        .take(MAX_ITEMS)
    {
        let get = |name: &str| group.attributes.iter().find(|a| a.name == name);
        let Some(id) = get("job-id").and_then(|a| a.int()) else {
            continue;
        };
        jobs.push(Job {
            id,
            printer: get("job-printer-uri")
                .and_then(|a| a.str())
                .and_then(|uri| uri.rsplit('/').next())
                .map_or_else(|| printer.to_owned(), unescape),
            name: get("job-name")
                .and_then(|a| a.str())
                .map(|s| cut(s, MAX_TEXT))
                .unwrap_or_default(),
            user: get("job-originating-user-name")
                .and_then(|a| a.str())
                .map(|s| cut(s, MAX_TEXT))
                .unwrap_or_default(),
            state: match get("job-state").and_then(|a| a.int()) {
                Some(4) => JobState::Held,
                Some(5) => JobState::Processing,
                Some(6) => JobState::Stopped,
                Some(7) => JobState::Canceled,
                Some(8) => JobState::Aborted,
                Some(9) => JobState::Completed,
                _ => JobState::Pending,
            },
            reasons: (get("job-state-reasons")
                .map(|a| a.strs())
                .unwrap_or_default()
                .into_iter())
            .filter(|r| *r != "none")
            .map(|r| cut(r, MAX_TEXT))
            .collect(),
        });
    }
    jobs.sort_by_key(|job| job.id);
    jobs
}

/// A name out of a URI's path: the percent-escapes undone.
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A change of the printers that CUPS keeps for its administrators. Asked of CUPS' own socket first:
/// a user of the `wheel` group is let through there (CUPS knows the caller by the socket), anyone else
/// is refused ([`Error::NotAuthorized`]); the refused ones go through `cups-pk-helper`
/// ([`helper`]), which asks an administrator's password at the session's polkit agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admin {
    Add { name: String, uri: String },
    Remove { name: String },
}

impl Admin {
    /// The queue it is about.
    pub fn name(&self) -> &str {
        match self {
            Admin::Add { name, .. } | Admin::Remove { name } => name,
        }
    }

    /// Asks CUPS for it on its socket.
    pub fn ipp(&self, client: &Client) -> Result<(), Error> {
        let request = match self {
            Admin::Add { name, uri } => {
                let mut request = client.request(ipp::OP_ADD_MODIFY_PRINTER);
                request.string(TAG_URI, "printer-uri", &printer_uri(name));
                request.string(TAG_NAME, "ppd-name", "everywhere");
                request.group(GROUP_PRINTER);
                request.string(TAG_URI, "device-uri", uri);
                request.int(TAG_ENUM, "printer-state", 3);
                request.bool("printer-is-accepting-jobs", true);
                request
            }
            Admin::Remove { name } => {
                let mut request = client.request(ipp::OP_DELETE_PRINTER);
                request.string(TAG_URI, "printer-uri", &printer_uri(name));
                request
            }
        };
        client.call(request, "/admin/", &[]).map(|_| ())
    }
}

/// All the page shows at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub printers: Vec<Printer>,
    /// The jobs not done of each printer, by its name, only the ones that have any.
    pub jobs: Vec<(String, Vec<Job>)>,
    /// The name of the default printer ([`effective_default`]); none when there is none.
    pub default: Option<String>,
}

impl Client {
    /// The printers, their queues and the default, as CUPS has them now; the user's own default is
    /// read from `lpoptions`.
    pub fn snapshot(&self, lpoptions: &Path) -> Result<Snapshot, Error> {
        let printers = self.printers()?;
        let mut jobs = Vec::new();
        for printer in &printers {
            // a queue that went away between the two calls is no reason to fail
            match self.jobs(&printer.name) {
                Ok(list) if !list.is_empty() => jobs.push((printer.name.clone(), list)),
                Err(Error::Absent) => return Err(Error::Absent),
                _ => {}
            }
        }
        let server = self.server_default().unwrap_or(None);
        let user = user_default(lpoptions);
        let default = effective_default(&printers, user.as_deref(), server.as_deref()).map(str::to_owned);
        Ok(Snapshot {
            printers,
            jobs,
            default,
        })
    }
}

/// CUPS' test page. Not `testprint` beside it: in CUPS 2.4 that is a `#PDF-BANNER` template, which
/// a queue's filters refuse as PostScript (`gstopdf` could not read it).
pub const TEST_PAGE: &str = "/usr/share/cups/data/default-testpage.pdf";

/// The user's `lpoptions` file: CUPS' client library reads it, and so does GTK's print dialog.
pub fn lpoptions_path(home: &Path) -> PathBuf {
    home.join(".cups").join("lpoptions")
}

/// The user's own default printer, from a `Default <name> …` line.
pub fn user_default(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    (text.lines()).find_map(
        |line| match line.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["Default", name, ..] => Some((*name).to_owned()),
            _ => None,
        },
    )
}

/// Makes `name` the user's default, leaving the options of every other line as they are.
pub fn set_user_default(file: &Path, name: &str) -> std::io::Result<()> {
    let old = std::fs::read_to_string(file).unwrap_or_default();
    let mut lines = Vec::new();
    let mut kept = false;
    for line in old.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            // the old default stays as a plain `Dest` line, with its options
            ["Default" | "Dest", dest, rest @ ..] if *dest == name => {
                lines.push(format!("Default {name} {}", rest.join(" ")).trim_end().to_owned());
                kept = true;
            }
            ["Default", dest, rest @ ..] => {
                lines.push(format!("Dest {dest} {}", rest.join(" ")).trim_end().to_owned())
            }
            _ => lines.push(line.to_owned()),
        }
    }
    if !kept {
        lines.insert(0, format!("Default {name}"));
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // a temporary file beside it, then a rename: a crash never leaves half a file
    let temporary = file.with_extension("koema-tmp");
    std::fs::write(&temporary, lines.join("\n") + "\n")?;
    std::fs::rename(&temporary, file).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

/// The printer that is the default: the user's own choice if the queue still exists, else the
/// server's, else none. CUPS with no default says so (`lpstat -d`: "no system default
/// destination"), and a queue is not the default only for being the first.
pub fn effective_default<'a>(
    printers: &'a [Printer],
    user: Option<&str>,
    server: Option<&str>,
) -> Option<&'a str> {
    [user, server]
        .into_iter()
        .flatten()
        .find_map(|name| printers.iter().find(|p| p.name == name))
        .map(|p| p.name.as_str())
}
