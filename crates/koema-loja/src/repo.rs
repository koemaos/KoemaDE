//! A request to install or remove a package of the repositories, as the Fila runs it: simulate,
//! judge, ask or wait when the judgement says so, then the one real call; a download that fails
//! because the local database is old renews it once and judges again.

use std::rc::Rc;

use gettextrs::{gettext, ngettext};

use crate::{
    install::{Kind, Protection, Verdict},
    packagekit::{Client, Control, Progress, Trouble, status_text},
    queue::{Ask, End, Handle, Run},
};

/// What is asked of the Fila.
pub struct Request {
    pub kind: Kind,
    /// The package's name, as the catalogue says it.
    pub name: String,
    /// What the person calls it.
    pub title: String,
    /// The id of the installed package, for a removal.
    pub installed_id: Option<String>,
    /// Whether a package was installed when the request was made.
    pub installed: Rc<dyn Fn(&str) -> bool>,
    pub protection: Protection,
    /// The other apps that come in the same package, and go with it.
    pub also: Vec<String>,
    /// More packages of the same installation (the AUR's dependencies): one transaction for all.
    pub more: Vec<String>,
}

fn failed(trouble: &Trouble) -> End {
    eprintln!("koema-loja: {} {trouble:?}", gettext("o serviço de pacotes disse:"));
    End::Failed { what: trouble.text(), todo: String::new() }
}

/// The work of `request` on `client`, for the Fila.
pub fn run(client: Client, request: Request) -> Run {
    Box::new(move |handle: Handle| Box::pin(go(client, request, handle)))
}

pub async fn go(client: Client, request: Request, handle: Handle) -> End {
    // PackageKit says when the updates or the installed list change; the changes of this client's own
    // transactions do not count
    let waker = handle.clone();
    let _changes = client.changes(move || waker.nudge());
    // PackageKit read the databases once: after a `pacman -Sy` its list is not the disk's. Quitting it
    // (it starts again by itself) makes it read them again, with no password and no download. One
    // recovery, one more try: a second failure is said.
    let mut recovered = false;
    loop {
        if handle.cancelled() {
            return End::Cancelled;
        }
        handle.running(None, Some(gettext("Vendo o que vai ser feito")), false);
        let plan = match request.kind {
            Kind::Install => match find_all(&client, &request).await {
                Ok(ids) => client.simulate_install_ids(ids, &*request.installed).await,
                Err(trouble) => Err(trouble),
            },
            Kind::Remove => match &request.installed_id {
                Some(id) => client.simulate_remove(id.clone(), &request.protection).await,
                None => Err(Trouble::Failed("not installed".to_owned())),
            },
        };
        let plan = match plan {
            Ok(plan) => plan,
            Err(Trouble::Said(13 | 20, _)) if request.kind == Kind::Remove => return needed(&client, &request).await,
            Err(trouble) if trouble.is_stale_list() && !recovered => {
                recovered = true;
                if let Err(trouble) = restart(&client, &handle).await {
                    return failed(&trouble);
                }
                continue;
            }
            Err(trouble) => return failed(&trouble),
        };
        handle.detail(detail(&plan));
        let approved = match plan.judge(&request.protection) {
            Verdict::Go(approved) => approved,
            Verdict::Updates(count) => {
                handle.waiting_for_updates(count);
                match handle.nudged().await {
                    true => continue,
                    false => return End::Cancelled,
                }
            }
            Verdict::Ask(question) => {
                let ask = question_of(&request, question.plan());
                if !handle.ask(ask).await {
                    return End::Cancelled;
                }
                question.yes()
            }
            Verdict::System(names) => {
                let what = ngettext(
                    "Não dá para fazer isso: {} teria de sair, e faz parte do sistema. Nada foi mudado.",
                    "Não dá para fazer isso: {} teriam de sair, e fazem parte do sistema. Nada foi mudado.",
                    names.len() as u32,
                );
                return End::Failed { what: what.replace("{}", &names.join(", ")), todo: String::new() };
            }
        };
        let control = Control::default();
        let (to_cancel, on) = (client.clone(), control.clone());
        handle.on_cancel(move || {
            let (client, control) = (to_cancel.clone(), on.clone());
            glib::spawn_future_local(async move { client.cancel(&control).await });
        });
        handle.running(None, Some(gettext("Começando")), true);
        let shown = handle.clone();
        let sink = Rc::new(move |progress: Progress| {
            shown.running(progress.percentage, status_text(progress.status), progress.allow_cancel);
        });
        match client.run(approved, control, sink).await {
            Ok(outcome) => return End::Done(done_text(request.kind, &outcome.unplanned)),
            // the download answered 404: the service reads a list that is not the disk's, or the database is old:
            // start it again, renew the database, and judge again
            Err(trouble) if trouble.is_old_database() && !recovered => {
                recovered = true;
                if let Err(trouble) = restart(&client, &handle).await {
                    return failed(&trouble);
                }
                handle.running(None, Some(gettext("Atualizando a lista de pacotes")), false);
                if let Err(trouble) = client.refresh().await {
                    return failed(&trouble);
                }
            }
            Err(Trouble::Cancelled) => return End::Cancelled,
            Err(trouble) => return failed(&trouble),
        }
    }
}

/// Makes PackageKit start again, saying so.
async fn restart(client: &Client, handle: &Handle) -> Result<(), Trouble> {
    handle.running(None, Some(gettext("Reiniciando o serviço de pacotes")), false);
    client.restart_service().await
}

/// The ids of the newest available packages of the request: its name and the `more`.
async fn find_all(client: &Client, request: &Request) -> Result<Vec<String>, Trouble> {
    let mut ids = Vec::new();
    for name in std::iter::once(&request.name).chain(&request.more) {
        ids.push(find(client, name).await?);
    }
    Ok(ids)
}

/// The id of the newest available package called `name`.
pub async fn find(client: &Client, name: &str) -> Result<String, Trouble> {
    let found = client.search_names(name).await.map_err(|failure| match failure {
        crate::packagekit::Failure::Absent => Trouble::Absent,
        crate::packagekit::Failure::Failed(why) => Trouble::Failed(why),
    })?;
    found
        .into_iter()
        .find(|package| package.name == name && !package.installed)
        .map(|package| package.id)
        .ok_or_else(|| Trouble::Failed(format!("{name} is not in the repositories")))
}

/// A removal that cannot go: says by name what needs the package.
async fn needed(client: &Client, request: &Request) -> End {
    let by = match &request.installed_id {
        Some(id) => client.required_by(id).await.unwrap_or_default(),
        None => Vec::new(),
    };
    let what = match by.is_empty() {
        true => gettext("Outros programas precisam dele, e por isso ele não pode sair."),
        false => ngettext("Não dá para remover {}: {} precisa dele.", "Não dá para remover {}: {} precisam dele.", by.len() as u32)
            .replacen("{}", &request.title, 1)
            .replacen("{}", &by.join(", "), 1),
    };
    End::Failed { what, todo: gettext("Se quiser mesmo tirá-lo, remova antes o que precisa dele.") }
}

fn detail(plan: &crate::install::Plan) -> String {
    let along = plan.new.len();
    let size = plan.download.map(|bytes| glib::format_size(bytes).to_string());
    match (plan.kind(), along, size) {
        (Kind::Install, 0, None) => String::new(),
        (Kind::Install, 0, Some(size)) => gettext("Baixa {}.").replace("{}", &size),
        (Kind::Install, n, None) => ngettext("Vem junto mais {} pacote.", "Vêm junto mais {} pacotes.", n as u32).replace("{}", &n.to_string()),
        (Kind::Install, n, Some(size)) => ngettext("Vem junto mais {} pacote. Baixa {} no total.", "Vêm junto mais {} pacotes. Baixa {} no total.", n as u32)
            .replacen("{}", &n.to_string(), 1)
            .replacen("{}", &size, 1),
        (Kind::Remove, ..) => String::new(),
    }
}

fn question_of(request: &Request, plan: &crate::install::Plan) -> Ask {
    let mut goes: Vec<String> = request.also.clone();
    goes.extend(plan.goes.iter().map(|item| item.name.clone()));
    match request.kind {
        Kind::Remove => Ask {
            text: match goes.is_empty() {
                true => gettext("Remover {}? Os dados do aplicativo não são apagados.").replace("{}", &request.title),
                false => gettext("Remover {}? Estes também saem junto, porque ninguém mais os usa ou porque vêm no mesmo pacote:")
                    .replace("{}", &request.title),
            },
            goes,
            yes: gettext("Remover"),
        },
        Kind::Install => Ask {
            text: gettext("Para instalar {}, estes pacotes que já estão no computador seriam tirados ou trocados:").replace("{}", &request.title),
            goes,
            yes: gettext("Instalar mesmo assim"),
        },
    }
}

fn done_text(kind: Kind, unplanned: &[String]) -> String {
    let main = match kind {
        Kind::Install => gettext("Instalado."),
        Kind::Remove => gettext("Removido."),
    };
    match unplanned.is_empty() {
        true => main,
        false => format!("{main} {}", gettext("O sistema também mexeu em: {}. Isso não estava combinado.").replace("{}", &unplanned.join(", "))),
    }
}
