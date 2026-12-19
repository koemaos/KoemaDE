//! The AUR's way to installed, as the Fila runs it: the repository dependencies in a transaction of
//! their own (the judged plan of `install`, trusted), then for each recipe the person accepted the
//! isolated build and the installing of the built files (`install`'s local plan), and at the end a
//! question about the programs that were only needed to build. Nothing of a build stays behind: the
//! built files are erased when the step is over, whatever the way it ended.
//!
//! Everything that waits (the network, the build, the checksums) runs off the main thread; the main
//! thread only gets the lines the build printed, a few at a time.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
};

use gettextrs::{gettext, ngettext};
use gio::prelude::{CancellableExt, DataInputStreamExtManual, OutputStreamExt, OutputStreamExtManual};
use glib::thread_guard::ThreadGuard;
use koema_aur::{Aur, Built, Error, Installed, Needs, Network, Options, Recipe, Step, deps::ANY_VERSION, recipe::dep_name};

use crate::{
    install::{Kind, Protection, Verdict},
    pacman::Pacman,
    packagekit::{Client, Control, Progress, Trouble},
    queue::{Ask, End, Handle, Run},
    repo::{self, Request},
};

/// The Fila's key of an AUR package: it cannot be a package's name (a name has no colon).
pub fn key(name: &str) -> String {
    format!("aur:{name}")
}

/// The tools the build needs, as the source's switch installs them.
pub const TOOLS: [&str; 3] = ["base-devel", "git", "passt"];

/// What the person said yes to: each AUR base to build (the ones others need first) with the
/// packages of it to install, and the repository packages those need.
pub struct Job {
    pub aur: Aur,
    pub client: Client,
    pub title: String,
    pub protection: Protection,
    /// The repository packages to install first.
    pub repo: Vec<String>,
    /// `(base, packages to install)`, the last one is what was asked for.
    pub order: Vec<(String, Vec<String>)>,
    /// What was installed only to build: asked about at the end.
    pub build_only: Vec<String>,
}

const LOG_LINES: usize = 60;

/// The AUR package `name` of the base `base` and everything it needs, as the Fila runs it.
pub fn run(job: Job) -> Run {
    Box::new(move |handle: Handle| Box::pin(go(job, handle)))
}

fn failed(what: String, todo: String) -> End {
    End::Failed { what, todo }
}

fn trouble(trouble: &Trouble) -> End {
    eprintln!("koema-loja: {} {trouble:?}", gettext("o serviço de pacotes disse:"));
    match trouble {
        Trouble::Cancelled => End::Cancelled,
        other => failed(other.text(), String::new()),
    }
}

/// What the person is told of an error of the AUR's library; its log goes to the folded part.
fn error_end(handle: &Handle, error: &Error) -> End {
    if let Some(log) = error.log() {
        handle.log(log.to_owned());
    }
    match error {
        Error::Cancelled => End::Cancelled,
        other => failed(other.to_string(), gettext("O pacote não foi instalado, e o que foi montado pela metade foi apagado.")),
    }
}

/// The names installed now, asked of PackageKit.
async fn installed_now(client: &Client) -> Result<HashMap<String, crate::packagekit::Package>, Trouble> {
    match client.installed().await {
        Ok(list) => Ok(list.into_iter().map(|package| (package.name.clone(), package)).collect()),
        Err(crate::packagekit::Failure::Absent) => Err(Trouble::Absent),
        Err(crate::packagekit::Failure::Failed(why)) => Err(Trouble::Failed(why)),
    }
}

async fn go(job: Job, handle: Handle) -> End {
    let mut before = Vec::new();
    let end = walk(&job, &handle, &mut before).await;
    // what did not work, or was cancelled, says what is already on the computer
    if !before.is_empty() && !matches!(end, End::Done(_)) {
        handle.detail(gettext("O que veio antes ficou instalado: {}.").replace("{}", &before.join(", ")));
    }
    end
}

/// The three parts of the way; `before` is what each one that ended well installed.
async fn walk(job: &Job, handle: &Handle, before: &mut Vec<String>) -> End {
    handle.running(None, Some(gettext("Preparando")), false);
    // 1. the repositories' packages the build needs, in a transaction of their own
    let have = match installed_now(&job.client).await {
        Ok(have) => have,
        Err(failure) => return trouble(&failure),
    };
    let missing: Vec<String> = job.repo.iter().filter(|name| !have.contains_key(*name)).cloned().collect();
    if let Some((first, more)) = missing.split_first() {
        handle.detail(gettext("Primeiro vêm os programas dos repositórios que a montagem precisa: {}.").replace("{}", &missing.join(", ")));
        let request = Request {
            kind: Kind::Install,
            name: first.clone(),
            title: job.title.clone(),
            installed_id: None,
            installed: Rc::new({
                let have: HashSet<String> = have.keys().cloned().collect();
                move |name| have.contains(name)
            }),
            protection: job.protection.clone(),
            also: Vec::new(),
            more: more.to_vec(),
        };
        match repo::go(job.client.clone(), request, handle.clone()).await {
            End::Done(_) => before.extend(missing.iter().cloned()),
            other => return other,
        }
        handle.detail(String::new());
    }
    // 2. each recipe: build, then install the files
    let mut said = Vec::new();
    for (base, names) in &job.order {
        if handle.cancelled() {
            return End::Cancelled;
        }
        match step(job, handle, base, names).await {
            Ok(text) => {
                said.push(text);
                before.extend(names.iter().cloned());
            }
            Err(end) => return end,
        }
    }
    // 3. what only the build needed
    let mut text = said.join(" ");
    if let Some(note) = only_for_building(job, handle).await {
        text = format!("{text} {note}");
    }
    End::Done(text)
}

/// One base: the isolated build and the installing of what it made.
async fn step(job: &Job, handle: &Handle, base: &str, names: &[String]) -> Result<String, End> {
    let mut options = Options::default();
    let built = loop {
        match build(job, handle, base, options.clone()).await? {
            Ok(built) => break built,
            // some recipes download while they build: with the internet only after a yes
            Err(Error::BuildFailedOffline(log)) => {
                handle.log(log);
                let ask = Ask {
                    text: gettext("A montagem de {} não deu certo sem internet. Algumas receitas baixam arquivos enquanto montam, e a Loja não tem como mostrar antes o que vem. Quer montar de novo com internet?").replace("{}", base),
                    goes: Vec::new(),
                    yes: gettext("Montar com internet"),
                };
                if !handle.ask(ask).await {
                    return Err(End::Cancelled);
                }
                options.network = Network::AllowedInBuild;
            }
            Err(error) => return Err(error_end(handle, &error)),
        }
    };
    if handle.cancelled() {
        erase(built).await;
        return Err(End::Cancelled);
    }
    // b. the plan of the built files: simulated, judged, then the one real call
    let result = install(job, handle, &built, names).await;
    erase(built).await;
    // the recipe counts as the package's only now that it is installed
    if result.is_ok() {
        let (aur, base) = (job.aur.clone(), base.to_owned());
        let _ = gio::spawn_blocking(move || aur.mark_installed(&base)).await;
    }
    match result {
        Ok(()) => Ok(ngettext("{} foi instalado.", "{} foram instalados.", names.len() as u32).replace("{}", &names.join(", "))),
        Err(end) => Err(end),
    }
}

/// The isolated build of the recipe that was accepted: its lines come to the Fila while it runs.
async fn build(job: &Job, handle: &Handle, base: &str, options: Options) -> Result<Result<Built, Error>, End> {
    let aur = job.aur.clone();
    let wanted = base.to_owned();
    let accepted = match gio::spawn_blocking(move || aur.accepted(&wanted)).await {
        Ok(Ok(Some(accepted))) => accepted,
        Ok(Ok(None)) | Ok(Err(Error::RecipeChanged | Error::NotAccepted)) | Err(_) => {
            return Err(failed(
                gettext("A receita de {} não está aceita, ou mudou depois de aceita. O pacote não foi instalado.").replace("{}", base),
                gettext("Abra a página do pacote, leia a receita e aceite de novo."),
            ));
        }
        Ok(Err(error)) => return Err(error_end(handle, &error)),
    };
    // a. the build, in the sandbox: its lines come to the main thread a few at a time
    let cancel = gio::Cancellable::new();
    handle.on_cancel({
        let cancel = cancel.clone();
        move || cancel.cancel()
    });
    handle.log(String::new());
    handle.running(None, Some(step_text(Step::Prepare, base)), true);
    let shared = Arc::new(Mutex::new((Vec::<String>::new(), None::<Step>)));
    let pending = Arc::new(AtomicBool::new(false));
    let guard = Arc::new(ThreadGuard::new((handle.clone(), base.to_owned())));
    let context = glib::MainContext::ref_thread_default();
    let flush = {
        let (shared, pending, guard, context) = (shared.clone(), pending.clone(), guard.clone(), context.clone());
        move || {
            let (guard, shared, pending) = (guard.clone(), shared.clone(), pending.clone());
            pending.store(true, Ordering::SeqCst);
            context.invoke(move || {
                pending.store(false, Ordering::SeqCst);
                let (handle, base) = guard.get_ref();
                let (text, step) = {
                    let lines = shared.lock().unwrap();
                    (lines.0.join("\n"), lines.1)
                };
                handle.log(text);
                if let Some(step) = step {
                    handle.running(None, Some(step_text(step, base)), true);
                }
            });
        }
    };
    let (aur, recipe, worker_shared, worker_pending) = (job.aur.clone(), accepted, shared.clone(), pending.clone());
    let worker_flush = flush.clone();
    let worker_cancel = cancel.clone();
    let built = gio::spawn_blocking(move || {
        let mut last = None;
        let mut progress = |progress: koema_aur::Progress| {
            let changed = last != Some(progress.step);
            last = Some(progress.step);
            {
                let mut lines = worker_shared.lock().unwrap();
                lines.0.push(progress.line);
                if lines.0.len() > LOG_LINES {
                    lines.0.remove(0);
                }
                if changed {
                    lines.1 = Some(progress.step);
                }
            }
            // one flush in flight at a time: the lines that come meanwhile ride on the next
            if changed || !worker_pending.load(Ordering::SeqCst) {
                worker_flush();
            }
        };
        aur.build(&recipe, &options, &mut progress, &worker_cancel)
    })
    .await;
    // what the build printed last, whatever the way it ended
    {
        let text = shared.lock().unwrap().0.join("\n");
        handle.log(text);
    }
    match built {
        Ok(built) => Ok(built),
        Err(_) => Err(failed(gettext("A montagem parou de repente. O pacote não foi instalado."), String::new())),
    }
}

fn step_text(step: Step, base: &str) -> String {
    match step {
        Step::Prepare => gettext("Baixando e preparando os arquivos de {}").replace("{}", base),
        Step::Build => gettext("Montando {} neste computador. Isso pode demorar").replace("{}", base),
    }
}

/// The built files go in the folder of the build and are erased when it is dropped: off the main thread.
async fn erase(built: Built) {
    let _ = gio::spawn_blocking(move || drop(built)).await;
}

async fn install(job: &Job, handle: &Handle, built: &Built, names: &[String]) -> Result<(), End> {
    let waker = handle.clone();
    let _changes = job.client.changes(move || waker.nudge());
    let approved = loop {
        if handle.cancelled() {
            return Err(End::Cancelled);
        }
        handle.running(None, Some(gettext("Vendo o que vai ser feito")), false);
        let have = installed_now(&job.client).await.map_err(|failure| trouble(&failure))?;
        let refusal = match job.client.simulate_files(built, names, &|name| have.contains_key(name), &job.protection).await {
            Err(failure) => return Err(trouble(&failure)),
            Ok(Ok(approved)) => break approved,
            Ok(Err(refusal)) => refusal,
        };
        // updates of the system that wait are the person's, in the Painel; what was built waits for them
        let Some(count) = refusal.only_updates() else { return Err(failed(refusal.text(), String::new())) };
        handle.waiting_for_updates(count);
        if !handle.nudged().await {
            return Err(End::Cancelled);
        }
    };
    if handle.cancelled() {
        return Err(End::Cancelled);
    }
    // the files as the build left them, looked at once more: a changed one never gets a password asked
    let pairs = match approved.pairs().await {
        Ok(pairs) => pairs,
        Err(refusal) => return Err(failed(refusal.text(), String::new())),
    };
    run_helper(handle, &pairs).await
}

/// What runs as root: `pkexec` with the helper (`koema-aur-instalar`), or the program a test names.
fn helper_argv() -> Vec<String> {
    #[cfg(feature = "test-server")]
    if let Ok(program) = std::env::var("KOEMA_LOJA_AUR_AJUDANTE") {
        return vec![program];
    }
    vec!["pkexec".to_owned(), "/usr/lib/koema/koema-aur-instalar".to_owned()]
}

/// The helper, with the password asked by the session's window; its lines come to the log. Cancelar
/// ends `pkexec` while the password is asked. After it the helper is root's and deaf to us, so it
/// says `start` and waits for our `go`, which a cancelled request never gives; from then on pacman is
/// running and is not stopped.
async fn run_helper(handle: &Handle, pairs: &[(String, std::path::PathBuf)]) -> Result<(), End> {
    let mut argv = helper_argv();
    argv.extend(pairs.iter().flat_map(|(hash, path)| [hash.clone(), path.display().to_string()]));
    handle.running(None, Some(gettext("Esperando a senha de administrador")), true);
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_MERGE);
    launcher.set_cwd("/");
    let argv: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    let Ok(process) = launcher.spawn(&argv) else {
        return Err(failed(gettext("Não foi possível pedir a senha de administrador. O pacote não foi instalado."), String::new()));
    };
    let started = Rc::new(std::cell::Cell::new(false));
    handle.on_cancel({
        let (process, started) = (process.clone(), started.clone());
        move || {
            if !started.get() {
                process.send_signal(15);
            }
        }
    });
    let mut lines: Vec<String> = Vec::new();
    if let Some(pipe) = process.stdout_pipe() {
        let reader = gio::DataInputStream::new(&pipe);
        while let Ok(Some(line)) = reader.read_line_future(glib::Priority::DEFAULT).await {
            // what the helper says is a stranger's text as far as the page goes: cleaned, never markup
            let line: String = String::from_utf8_lossy(&line).chars().filter(|c| !c.is_control()).take(400).collect();
            if line == "start" && !started.get() {
                let Some(answer) = process.stdin_pipe() else { continue };
                if handle.cancelled() {
                    let _ = answer.close(gio::Cancellable::NONE);
                    continue;
                }
                started.set(true);
                let _ = answer.write_all(b"go\n", gio::Cancellable::NONE);
                handle.running(None, Some(gettext("Instalando o pacote")), false);
                continue;
            }
            lines.push(line);
            if lines.len() > LOG_LINES {
                lines.remove(0);
            }
            handle.log(lines.join("\n"));
        }
    }
    let _ = process.wait_future().await;
    let code = process.has_exited().then(|| process.exit_status());
    match code {
        Some(0) => Ok(()),
        _ if handle.cancelled() && !started.get() => Err(End::Cancelled),
        Some(code) => Err(helper_failed(code)),
        None => Err(failed(gettext("Não foi possível terminar. Tente de novo daqui a pouco."), String::new())),
    }
}

/// What the person is told of the helper's exit code (`pkexec`'s own are 126 and 127).
fn helper_failed(code: i32) -> End {
    let nothing = gettext("Nada foi mudado.");
    match code {
        126 | 127 => trouble(&Trouble::Refused),
        4 => failed(gettext("O instalador do sistema não aceitou um dos arquivos montados. {}").replace("{}", &nothing), gettext("Tente de novo.")),
        5 => trouble(&Trouble::FileChanged),
        6 => failed(
            gettext("O instalador do sistema viu que instalar o pacote mexeria em mais do que ele mesmo, e por isso não instalou. {}").replace("{}", &nothing),
            String::new(),
        ),
        7 => failed(gettext("Outro programa está mexendo nos pacotes (o pacman, por exemplo). Espere ele terminar e tente de novo."), String::new()),
        8 => failed(
            gettext("O pacman não conseguiu terminar a instalação. O que ele disse está em «Ver o que a montagem escreveu»."),
            gettext("Confira em Instalados se o pacote ficou no computador."),
        ),
        10 => End::Cancelled,
        _ => failed(gettext("O instalador do sistema recusou o pedido. {}").replace("{}", &nothing), String::new()),
    }
}

/// Offers to remove what was installed only to build, when nothing else needs it. A question, never
/// by itself; what it says is added to the end of the request, which has already worked.
async fn only_for_building(job: &Job, handle: &Handle) -> Option<String> {
    if job.build_only.is_empty() {
        return None;
    }
    let have = installed_now(&job.client).await.ok()?;
    let mut free: Vec<(String, String)> = Vec::new();
    for name in &job.build_only {
        let Some(package) = have.get(name) else { continue };
        if job.protection.can_remove(name) != Some(true) {
            continue;
        }
        if job.client.required_by(&package.id).await.is_ok_and(|by| by.is_empty()) {
            free.push((name.clone(), package.id.clone()));
        }
    }
    if free.is_empty() {
        return None;
    }
    let names = free.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ");
    let ask = Ask {
        text: ngettext(
            "{names} só serviu para montar {title}, e nenhum outro programa precisa dele. Quer remover?",
            "{names} só serviram para montar {title}, e nenhum outro programa precisa deles. Quer remover?",
            free.len() as u32,
        )
        .replace("{names}", &names)
        .replace("{title}", &job.title),
        goes: free.iter().map(|(name, _)| name.clone()).collect(),
        yes: gettext("Remover"),
    };
    if !handle.ask(ask).await {
        return Some(gettext("Os programas só da montagem ficaram no computador."));
    }
    handle.running(None, Some(gettext("Removendo o que só serviu para montar")), false);
    let mut removed = 0;
    for (_, id) in &free {
        let Ok(plan) = job.client.simulate_remove(id.clone(), &job.protection).await else { continue };
        let approved = match plan.judge(&job.protection) {
            Verdict::Ask(question) => question.yes(),
            Verdict::Go(approved) => approved,
            Verdict::Updates(_) | Verdict::System(_) => continue,
        };
        let sink = Rc::new(|_: Progress| {});
        if job.client.run(approved, Control::default(), sink).await.is_ok() {
            removed += 1;
        }
    }
    Some(match removed == free.len() {
        true => gettext("O que só serviu para montar foi removido."),
        false => gettext("Nem tudo que só serviu para montar pôde ser removido."),
    })
}

// What the page needs to know before it asks -------------------------------------------------

/// Which packages the recipes need that are only for building: named by the recipe's `makedepends`
/// and by none of the packages' `depends`.
pub fn only_to_build(recipe: &Recipe, among: &[String]) -> Vec<String> {
    let info = &recipe.srcinfo;
    let runtime: HashSet<&str> = info.packages.iter().flat_map(|p| p.depends.iter()).map(|d| dep_name(d)).collect();
    let building: HashSet<&str> = info.makedepends.iter().chain(&info.checkdepends).map(|d| dep_name(d)).collect();
    among.iter().filter(|name| building.contains(name.as_str()) && !runtime.contains(name.as_str())).cloned().collect()
}

/// What `recipe` needs, asked of pacman itself (`Pacman::resolve`): a dependency that the installed
/// packages satisfy (`pacman -T`, with its version constraint) is neither picked nor installed; for
/// the others the repository packages that answer it are the candidates, pacman's own pick first,
/// the rest in the databases' order. Only a name nothing installed or in the repositories answers
/// goes to the AUR. Walks the recipes already accepted too.
pub async fn needs(
    aur: &Aur,
    pacman: &Pacman,
    recipe: &Recipe,
    have: &HashMap<String, crate::packagekit::Package>,
    answers: &[(String, String)],
    cancel: &gio::Cancellable,
) -> Result<Needs, Error> {
    let mut installed: Vec<Installed> = have.values().map(|p| Installed { name: p.name.clone(), version: p.version.clone() }).collect();
    let mut known: HashMap<String, Vec<String>> = HashMap::new();
    let mut satisfied: HashSet<String> = HashSet::new();
    let mut recipes = vec![recipe.clone()];
    let mut done = 0;
    let mut round = 0;
    loop {
        round += 1;
        // the dependencies the recipes ask for that no installed package of that name answers: ask pacman
        let mut asked: Vec<String> = Vec::new();
        for recipe in &recipes[done..] {
            let info = &recipe.srcinfo;
            let all = info.makedepends.iter().chain(info.packages.iter().flat_map(|p| p.depends.iter()));
            asked.extend(all.filter(|d| !have.contains_key(dep_name(d))).map(|d| d.split(": ").next().unwrap_or(d).to_owned()).filter(|d| !known.contains_key(d)));
        }
        done = recipes.len();
        asked.sort();
        asked.dedup();
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let (pacman2, asked2) = (pacman.clone(), asked.clone());
        let said = gio::spawn_blocking(move || pacman2.resolve(&asked2)).await.map_err(|_| Error::Cancelled)?;
        satisfied.extend(said.satisfied);
        for dep in asked {
            known.insert(dep.clone(), said.providers.get(&dep).cloned().unwrap_or_default());
        }
        // a name counts as installed only when pacman said so of every way the recipes wrote it
        let names: HashSet<&str> = known.keys().chain(&satisfied).map(|d| dep_name(d)).collect();
        for name in names {
            let written: Vec<&String> = known.keys().chain(&satisfied).filter(|d| dep_name(d) == name).collect();
            let all_satisfied = written.iter().all(|d| satisfied.contains(*d));
            if all_satisfied && !installed.iter().any(|i| i.name == name && i.version == ANY_VERSION) {
                installed.push(Installed { name: name.to_owned(), version: ANY_VERSION.to_owned() });
            }
        }
        let (aur2, root, installed2, known_now, answers) = (aur.clone(), recipe.clone(), installed.clone(), known.clone(), answers.to_vec());
        let cancel2 = cancel.clone();
        let needs = gio::spawn_blocking(move || {
            let answers: Vec<(&str, &str)> = answers.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            aur2.dependencies(&root, &installed2, &|dep| known_now.get(dep).cloned().unwrap_or_default(), &answers, &cancel2)
        })
        .await
        .map_err(|_| Error::Cancelled)??;
        // the accepted recipes it walked into may need more from the repositories: ask again with those too
        let fresh: Vec<Recipe> = aur_accepted(&needs.aur, aur).await.into_iter().filter(|r| !recipes.iter().any(|seen| seen.base == r.base)).collect();
        if fresh.is_empty() || round == 4 {
            return Ok(needs);
        }
        recipes.extend(fresh);
    }
}

async fn aur_accepted(needs: &[koema_aur::deps::AurNeed], aur: &Aur) -> Vec<Recipe> {
    let (bases, aur): (Vec<String>, Aur) = (needs.iter().filter(|n| n.accepted).map(|n| n.base.clone()).collect(), aur.clone());
    gio::spawn_blocking(move || bases.iter().filter_map(|base| aur.accepted(base).ok().flatten()).map(|a| a.recipe).collect())
        .await
        .unwrap_or_default()
}
