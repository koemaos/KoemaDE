//! The Flatpak Fonte's work for the Fila, without GTK: turning it on, installing and removing, each
//! one Fila task that plans first, shows the plan and what the app may do, asks, and only then
//! changes anything. `koema_flatpak` does the work in its helper, which blocks: every call here goes
//! through `gio::spawn_blocking`, the progress coming back to the main loop as it is said.
//!
//! The Fila's key of a Flatpak task is `flatpak:<id>`: a package's name cannot hold a colon, so the
//! two cannot be taken for each other. "Instalado" of such a key is Flatpak's own word, never the
//! catalogue's guess.

use std::{
    future::{Future, poll_fn},
    path::{Path, PathBuf},
    pin::pin,
    rc::Rc,
    sync::{Arc, Mutex},
    task::{Poll, Waker},
    time::{Duration, SystemTime},
};

use gettextrs::{gettext, ngettext};
use gio::prelude::CancellableExt;
use koema_config::store::{Switch, save};
use koema_flatpak::{Error, FlathubState, Flatpak, Installed, Kind, Plan, Progress, Request, Review, Severity, State, flathub};

use crate::{
    install::{Kind as PackageKind, Protection},
    packagekit::Client,
    queue::{Ask, End, Handle, Run},
    repo,
};

/// What the Fila calls the Fonte.
pub fn source_name() -> String {
    gettext("Flatpak")
}

/// The Fila's key of the Flatpak `id`.
pub fn key(id: &str) -> String {
    format!("flatpak:{id}")
}

pub fn is_key(key: &str) -> bool {
    key.starts_with("flatpak:")
}

/// The system's Flatpak and the folder its apps keep their data in.
#[derive(Clone)]
pub struct Installation {
    pub flatpak: Flatpak,
    pub var_app: PathBuf,
}

impl Installation {
    /// The system installation. A test build never finds the machine's helper: it is the one the
    /// test names (`KOEMA_LOJA_FLATPAK_AJUDANTE`), or none (`test-server` cannot be in a release).
    pub fn system() -> Self {
        let var_app = glib::home_dir().join(".var").join("app");
        #[cfg(feature = "test-server")]
        {
            let helper = std::env::var_os("KOEMA_LOJA_FLATPAK_AJUDANTE").map(PathBuf::from).unwrap_or_else(|| "/nonexistent/koema-flatpak-ajudante".into());
            let var_app = std::env::var_os("KOEMA_LOJA_FLATPAK_DADOS").map(PathBuf::from).unwrap_or(var_app);
            Self { flatpak: Flatpak::with(helper, Vec::new(), var_app.clone()), var_app }
        }
        #[cfg(not(feature = "test-server"))]
        Self { flatpak: Flatpak::new(), var_app }
    }
}

impl Default for Installation {
    fn default() -> Self {
        Self::system()
    }
}

/// The statistics' client: the real one, or, in a test build, one that reaches only the address the
/// test names (`KOEMA_LOJA_FLATHUB_LOCAL`) and otherwise a closed port, never the internet.
pub fn stats() -> crate::stats::Stats {
    #[cfg(feature = "test-server")]
    {
        let base = std::env::var("KOEMA_LOJA_FLATHUB_LOCAL").unwrap_or_else(|_| "http://127.0.0.1:1".to_owned());
        let host = base.trim_start_matches("http://").to_owned();
        crate::stats::Stats::new(koema_appimage::Client::local([(host.as_str(), base.as_str()); 3])).at(&base)
    }
    #[cfg(not(feature = "test-server"))]
    crate::stats::Stats::new(koema_appimage::Client::new())
}

/// Where Flatpak keeps the catalogue of Flathub it fetched, when the installation is known.
pub fn catalogue_dir(state: &State) -> Option<PathBuf> {
    Some(state.path.as_ref()?.join("appstream").join(flathub::NAME).join(std::env::consts::ARCH).join("active"))
}

/// Whether the catalogue of Flathub on this machine may be read: flatpak is there and its
/// `flathub` is the real one.
pub fn flathub_ready(state: &State) -> bool {
    state.flatpak && state.flathub() == FlathubState::Real
}

/// The installed app `id` of `branch`.
pub fn installed_app<'a>(state: &'a State, id: &str, branch: &str) -> Option<&'a Installed> {
    state.installed.iter().find(|app| app.kind == Kind::App && app.id == id && app.branch == branch)
}

/// The installed app `id` of any branch (the one `stable` first): an app put in from another branch
/// is as installed as any, and what is done to it is done to the branch it has.
pub fn installed_any<'a>(state: &'a State, id: &str) -> Option<&'a Installed> {
    installed_app(state, id, "stable").or_else(|| state.installed.iter().find(|app| app.kind == Kind::App && app.id == id))
}

fn stamp() -> PathBuf {
    glib::user_cache_dir().join("koema-loja").join("flathub-refreshed")
}

/// Whether the catalogue of Flathub was last refreshed more than a day ago (or never by us).
pub fn refresh_is_due() -> bool {
    std::fs::metadata(stamp())
        .and_then(|meta| meta.modified())
        .map(|when| SystemTime::now().duration_since(when).map(|age| age > Duration::from_secs(24 * 3600)).unwrap_or(true))
        .unwrap_or(true)
}

/// Notes that the catalogue was refreshed now.
pub fn touch_stamp() {
    let file = stamp();
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(file, b"");
}

/// The bytes of the files under `folder`, links never followed; 0 when it is not there.
pub fn data_size(folder: &Path) -> u64 {
    fn walk(path: &Path, count: &mut u32) -> u64 {
        *count += 1;
        let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
        if meta.is_dir() && *count < 1_000_000 {
            std::fs::read_dir(path).map(|entries| entries.flatten().map(|entry| walk(&entry.path(), count)).sum()).unwrap_or(0)
        } else {
            meta.len()
        }
    }
    walk(folder, &mut 0)
}

/// What a person is told of how much an app may do, one word before the sentence. An access the
/// Loja does not know has no word: its sentence already says so, once.
pub fn severity_word(severity: Severity) -> Option<String> {
    match severity {
        Severity::High => Some(gettext("Acesso amplo")),
        Severity::Medium => Some(gettext("Acesso médio")),
        Severity::Unknown => None,
        Severity::Low => Some(gettext("Acesso limitado")),
    }
}

/// The permissions as lines, the strongest first (the library's order and words).
pub fn permission_lines(review: &Review) -> Vec<String> {
    let line = |item: &koema_flatpak::Permission| match severity_word(item.severity) {
        Some(word) => format!("{word}: {}", item.sentence),
        None => item.sentence.clone(),
    };
    review.items.iter().map(line).collect()
}

// the bridge to the blocking library ---------------------------------------------------------

#[derive(Default)]
struct Shared {
    latest: Option<Progress>,
    waker: Option<Waker>,
}

/// Runs `work` in a thread; what it says of its progress reaches `on_progress` here, on the main
/// loop, as it comes. A thread that panics is the helper dying.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce(&mut dyn FnMut(Progress)) -> Result<T, Error> + Send + 'static,
    mut on_progress: impl FnMut(Progress),
) -> Result<T, Error> {
    enum Heard<T> {
        Progress(Progress),
        Done(T),
    }
    let shared = Arc::new(Mutex::new(Shared::default()));
    let worker = shared.clone();
    let mut join = pin!(gio::spawn_blocking(move || {
        work(&mut |progress| {
            let mut shared = worker.lock().unwrap();
            shared.latest = Some(progress);
            if let Some(waker) = shared.waker.take() {
                waker.wake();
            }
        })
    }));
    loop {
        let heard = poll_fn(|context| {
            {
                let mut shared = shared.lock().unwrap();
                if let Some(progress) = shared.latest.take() {
                    return Poll::Ready(Heard::Progress(progress));
                }
                shared.waker = Some(context.waker().clone());
            }
            match join.as_mut().poll(context) {
                Poll::Ready(done) => Poll::Ready(Heard::Done(done)),
                Poll::Pending => Poll::Pending,
            }
        })
        .await;
        match heard {
            Heard::Progress(progress) => on_progress(progress),
            Heard::Done(done) => return done.unwrap_or(Err(Error::HelperDied(None))),
        }
    }
}

fn end_of(error: &Error) -> End {
    if matches!(error, Error::Cancelled) {
        return End::Cancelled;
    }
    eprintln!("koema-loja: {} {error:?}", gettext("o Flatpak disse:"));
    let todo = match error {
        Error::NotAuthorized => gettext("Tente de novo e, quando pedir a senha, digite a de quem cuida do computador."),
        _ => String::new(),
    };
    End::Failed { what: error.to_string(), todo }
}

async fn plan_of(flat: &Installation, request: &Request, cancel: &gio::Cancellable) -> Result<Plan, Error> {
    let (flatpak, request, cancel) = (flat.flatpak.clone(), request.clone(), cancel.clone());
    blocking(move |_| flatpak.plan(&request, &cancel), |_| {}).await
}

fn size(bytes: u64) -> String {
    glib::format_size(bytes).to_string()
}

/// What comes along, one per thing: two of the same id on different branches say their branch
/// ("org.freedesktop.Platform.GL.default 24.08 (147,8 MB)"), one alone is as it was.
fn along(plan: &Plan) -> Vec<String> {
    let others: Vec<_> = plan.operations.iter().filter(|op| op.kind != Kind::App).collect();
    others
        .iter()
        .map(|op| {
            let name = match others.iter().filter(|other| other.id == op.id).count() {
                1 => op.id.clone(),
                _ => format!("{} {}", op.id, op.branch),
            };
            match op.download {
                0 => name,
                bytes => format!("{name} ({})", size(bytes)),
            }
        })
        .collect()
}

fn note(title: &str, app: &str, progress: &Progress) -> String {
    let what = match progress.action {
        koema_flatpak::Action::Install => gettext("Instalando"),
        koema_flatpak::Action::Update => gettext("Atualizando"),
        koema_flatpak::Action::Remove => gettext("Removendo"),
    };
    let name = if progress.id == app { title } else { progress.id.as_str() };
    format!("{what} {name} {}", gettext("({} de {})").replacen("{}", &(progress.index + 1).to_string(), 1).replacen("{}", &progress.count.to_string(), 1))
}

// installing ---------------------------------------------------------------------------------

/// The Flatpak to put in: its id and branch (from the catalogue's bundle), and what it is called.
pub struct Job {
    pub id: String,
    pub branch: String,
    pub title: String,
}

pub fn install(flat: Installation, job: Job) -> Run {
    Box::new(move |handle| Box::pin(go_install(flat, job, handle)))
}

/// The question before anything is downloaded: the sizes, what comes along and what the app may do.
fn install_question(title: &str, plan: &Plan) -> Ask {
    let review = plan.app().map(|op| op.permissions());
    let mut goes: Vec<String> = along(plan).into_iter().map(|what| format!("{}: {what}", gettext("Vem junto"))).collect();
    // the sizes are on the task's line, from `detail`
    let mut about = gettext("Instalar {} do Flathub?").replacen("{}", title, 1);
    if let Some(review) = &review {
        goes.extend(permission_lines(review));
        about += &format!(
            " {} {}",
            review.overall,
            gettext("Abaixo, o que vem junto e o que o aplicativo poderá fazer, do mais forte ao mais fraco. Isso pode mudar quando o aplicativo for atualizado.")
        );
    }
    Ask { text: about, goes, yes: gettext("Instalar") }
}

async fn go_install(flat: Installation, job: Job, handle: Handle) -> End {
    let cancel = gio::Cancellable::new();
    let stop = cancel.clone();
    handle.on_cancel(move || stop.cancel());
    let request = Request::Install { remote: flathub::NAME.to_owned(), id: job.id.clone(), branch: job.branch.clone() };
    let mut changed = 0;
    loop {
        if handle.cancelled() {
            return End::Cancelled;
        }
        handle.running(None, Some(gettext("Vendo o que vai ser instalado")), true);
        let plan = match plan_of(&flat, &request, &cancel).await {
            Ok(plan) => plan,
            Err(error) => return end_of(&error),
        };
        if plan.is_empty() {
            return End::Done(gettext("Instalado."));
        }
        handle.detail(gettext("Baixa {} e ocupa {}.").replacen("{}", &size(plan.download), 1).replacen("{}", &size(plan.on_disk), 1));
        // what is shown is what runs: the library stops if the repository changed in between, and
        // the new plan is shown and asked again
        if !handle.ask(install_question(&job.title, &plan)).await {
            return End::Cancelled;
        }
        handle.running(Some(0), Some(gettext("Começando")), true);
        let (flatpak, planned, stop) = (flat.flatpak.clone(), plan.clone(), cancel.clone());
        let (shown, title, app) = (handle.clone(), job.title.clone(), job.id.clone());
        let done = blocking(move |on| flatpak.run(&planned, on, &stop), move |progress| {
            shown.running(Some(u32::from(progress.total)), Some(note(&title, &app, &progress)), true);
        })
        .await;
        match done {
            Ok(()) => return End::Done(gettext("Instalado.")),
            Err(Error::PlanChanged) if changed < 2 => changed += 1,
            Err(error) => return end_of(&error),
        }
    }
}

// removing -----------------------------------------------------------------------------------

pub fn remove(flat: Installation, job: Job) -> Run {
    Box::new(move |handle| Box::pin(go_remove(flat, job, handle)))
}

async fn go_remove(flat: Installation, job: Job, handle: Handle) -> End {
    let cancel = gio::Cancellable::new();
    let stop = cancel.clone();
    handle.on_cancel(move || stop.cancel());
    let request = Request::Remove { id: job.id.clone(), branch: job.branch.clone() };
    let mut changed = 0;
    loop {
        if handle.cancelled() {
            return End::Cancelled;
        }
        handle.running(None, Some(gettext("Vendo o que vai sair")), true);
        let plan = match plan_of(&flat, &request, &cancel).await {
            Ok(plan) => plan,
            Err(error) => return end_of(&error),
        };
        let goes = along(&plan);
        let text = match goes.is_empty() {
            true => gettext("Remover {}?"),
            false => gettext("Remover {}? Estes componentes também saem, porque nenhum outro aplicativo os usa:"),
        }
        .replace("{}", &job.title);
        let folder = flat.var_app.join(&job.id);
        let kept = gio::spawn_blocking({
            let folder = folder.clone();
            move || data_size(&folder)
        })
        .await
        .unwrap_or(0);
        let ask = Ask { text, goes, yes: gettext("Remover") };
        // the tick is offered only when the app keeps data, and always starts unticked
        let data = match folder.is_dir() {
            true => {
                let label = gettext("Apagar também os dados deste aplicativo ({})").replace("{}", &size(kept));
                match handle.ask_with_tick(ask, label).await {
                    Some(ticked) => ticked,
                    None => return End::Cancelled,
                }
            }
            false => match handle.ask(ask).await {
                true => false,
                false => return End::Cancelled,
            },
        };
        handle.running(Some(0), Some(gettext("Começando")), true);
        let (flatpak, stop) = (flat.flatpak.clone(), cancel.clone());
        let (shown, title, app) = (handle.clone(), job.title.clone(), job.id.clone());
        let done = blocking(move |on| flatpak.remove(&plan, data, on, &stop), move |progress| {
            shown.running(Some(u32::from(progress.total)), Some(note(&title, &app, &progress)), true);
        })
        .await;
        match done {
            Ok(()) => {
                return End::Done(match data {
                    true => gettext("Removido, com os dados."),
                    false => gettext("Removido. Os dados do aplicativo ficaram guardados."),
                });
            }
            // the repository changed in between: the new plan is shown and asked again
            Err(Error::PlanChanged) if changed < 2 => changed += 1,
            Err(error) => return end_of(&error),
        }
    }
}

// turning the Fonte on -----------------------------------------------------------------------

/// What turning the Fonte on needs.
pub struct Enable {
    pub installation: Installation,
    pub pk: Client,
    pub config_file: PathBuf,
    pub installed: Rc<dyn Fn(&str) -> bool>,
    pub protection: Protection,
}

pub fn enable(enable: Enable) -> Run {
    Box::new(move |handle| Box::pin(go_enable(enable, handle)))
}

fn failed_at(what: String, error: &Error, todo: String) -> End {
    match error {
        Error::Cancelled => End::Cancelled,
        _ => {
            eprintln!("koema-loja: {} {error:?}", gettext("o Flatpak disse:"));
            End::Failed { what: format!("{what} {error}"), todo }
        }
    }
}

async fn state_of(flat: &Installation, cancel: &gio::Cancellable) -> Result<State, Error> {
    let (flatpak, cancel) = (flat.flatpak.clone(), cancel.clone());
    blocking(move |_| flatpak.state(&cancel), |_| {}).await
}

/// What the `flatpak` package would cost: its download and what comes along. `None` when the
/// repositories do not have it.
async fn cost(pk: &Client, installed: &dyn Fn(&str) -> bool) -> Result<Option<(Option<u64>, Vec<String>)>, String> {
    let found = pk.search_names("flatpak").await.map_err(|_| gettext("o serviço de pacotes do sistema não respondeu"))?;
    let Some(package) = found.into_iter().find(|package| package.name == "flatpak" && !package.installed) else {
        return Ok(None);
    };
    let plan = pk.simulate_install(package.id, installed).await.map_err(|trouble| trouble.text())?;
    Ok(Some((plan.download, plan.new.iter().map(|item| item.name.clone()).collect())))
}

async fn go_enable(enable: Enable, handle: Handle) -> End {
    let cancel = gio::Cancellable::new();
    let stop = cancel.clone();
    handle.on_cancel(move || stop.cancel());
    let flat = &enable.installation;
    handle.running(None, Some(gettext("Vendo como o Flatpak está neste computador")), true);
    let state = match state_of(flat, &cancel).await {
        Ok(state) => state,
        Err(error) => return failed_at(gettext("Não consegui ver como o Flatpak está neste computador."), &error, gettext("Nada foi mudado. Tente de novo.")),
    };
    if state.flathub() == FlathubState::NotTheReal {
        return End::Failed { what: Error::NotFlathub.to_string(), todo: gettext("Nada foi mudado.") };
    }
    // what it costs, from PackageKit's simulation, before anything is done
    let price = match state.flatpak {
        true => None,
        false => match cost(&enable.pk, &*enable.installed).await {
            Ok(Some(price)) => Some(price),
            Ok(None) => {
                return End::Failed {
                    what: gettext("O programa Flatpak não está nos repositórios deste computador."),
                    todo: gettext("Nada foi mudado. Atualize a lista de pacotes pela página Atualizações do Painel de Configurações e tente de novo."),
                };
            }
            Err(why) => return End::Failed { what: gettext("Não consegui ver quanto o Flatpak ocupa: {}.").replace("{}", &why), todo: gettext("Nada foi mudado. Tente de novo daqui a pouco.") },
        },
    };
    let mut text = match &price {
        Some((Some(bytes), _)) => gettext("Ligar o Flatpak instala o programa flatpak, que baixa {}, acrescenta o Flathub (uma loja de aplicativos na internet) para todas as contas deste computador e baixa a lista dos aplicativos dele.")
            .replace("{}", &size(*bytes)),
        Some((None, _)) => gettext("Ligar o Flatpak instala o programa flatpak, acrescenta o Flathub (uma loja de aplicativos na internet) para todas as contas deste computador e baixa a lista dos aplicativos dele."),
        None => gettext("O programa flatpak já está aqui. Ligar o Flatpak acrescenta o Flathub (uma loja de aplicativos na internet) para todas as contas deste computador e baixa a lista dos aplicativos dele."),
    };
    text += &format!(" {}", gettext("Cada aplicativo do Flatpak traz os seus próprios arquivos, por isso ocupa mais espaço do que um aplicativo comum."));
    let goes = price.map(|(_, goes)| goes).unwrap_or_default();
    if !goes.is_empty() {
        text += &format!(" {}", gettext("Estes pacotes também entram:"));
    }
    if !handle.ask(Ask { text, goes, yes: gettext("Ligar o Flatpak") }).await {
        return End::Cancelled;
    }
    if !state.flatpak {
        let request = repo::Request {
            kind: PackageKind::Install,
            name: "flatpak".to_owned(),
            title: gettext("Flatpak"),
            installed_id: None,
            installed: enable.installed.clone(),
            protection: enable.protection.clone(),
            also: Vec::new(),
            more: Vec::new(),
        };
        match repo::run(enable.pk.clone(), request)(handle.clone()).await {
            End::Done(_) => {}
            End::Cancelled => return End::Cancelled,
            End::Failed { what, .. } => {
                return End::Failed {
                    what: format!("{} {what}", gettext("Não consegui instalar o programa Flatpak.")),
                    todo: gettext("Nada mais foi mudado. Confira a conexão com a internet e tente de novo."),
                };
            }
        }
        let stop = cancel.clone();
        handle.on_cancel(move || stop.cancel());
    }
    handle.running(None, Some(gettext("Acrescentando o Flathub")), true);
    let (flatpak, stop) = (flat.flatpak.clone(), cancel.clone());
    if let Err(error) = blocking(move |_| flatpak.add_flathub(&stop), |_| {}).await {
        return failed_at(gettext("Não consegui acrescentar o Flathub."), &error, gettext("O programa flatpak já está instalado. Tente ligar o Flatpak de novo."));
    }
    handle.running(None, Some(gettext("Baixando a lista de aplicativos do Flathub")), true);
    let (flatpak, stop) = (flat.flatpak.clone(), cancel.clone());
    if let Err(error) = blocking(move |_| flatpak.refresh_catalogue(flathub::NAME, &stop), |_| {}).await {
        return failed_at(
            gettext("Não consegui baixar a lista de aplicativos do Flathub."),
            &error,
            gettext("O Flathub já foi acrescentado. Confira a conexão com a internet e tente ligar o Flatpak de novo: o que já foi feito não é refeito."),
        );
    }
    touch_stamp();
    // only now it counts as on
    if let Err(error) = save(&enable.config_file, Switch::Flatpak, true) {
        return End::Failed { what: gettext("Não consegui gravar a escolha: {}").replace("{}", &error.to_string()), todo: gettext("Tente ligar o Flatpak de novo.") };
    }
    End::Done(gettext("Flatpak ligado. A Loja já mostra os aplicativos do Flathub."))
}

/// "N aplicativos" for the sentence of the switch turned off.
pub fn count_apps(count: usize) -> String {
    ngettext("{} aplicativo", "{} aplicativos", count as u32).replace("{}", &count.to_string())
}
