//! `koema-flatpak-ajudante`: the only program of the Loja that links libflatpak. It reads one job as
//! a JSON line on its standard input, does it, and writes JSON lines on its standard output: the
//! progress of a run and, last, the answer or why not (`koema_flatpak::protocol`). Its standard input
//! stays open while it works, and the end of it is the cancel. It never prints anything else and
//! never asks anything: a password is polkit's to ask, through the session's authentication dialog.

mod sys;

use std::{
    cell::RefCell,
    io::{BufRead, Read, Write},
    path::Path,
    rc::Rc,
};

use gio::prelude::*;
use glib::KeyFile;
use koema_flatpak::{
    Action, Catalogue, Installed, Kind, OpKey, Operation, Phase, Remote, Request, State, flathub,
    protocol::{Command, Failure, Reply},
    text::plain,
    validate,
};

struct Fail(Failure, String);

fn other(detail: impl Into<String>) -> Fail {
    Fail(Failure::Other, detail.into())
}

fn emit(reply: &Reply) {
    let mut out = std::io::stdout().lock();
    if let Ok(line) = serde_json::to_vec(reply) {
        let _ = out.write_all(&line).and_then(|_| out.write_all(b"\n")).and_then(|_| out.flush());
    }
}

/// What the signals of a transaction noticed, for the one place that tells why it ended.
#[derive(Default)]
struct Notes {
    /// `(ref, reason, rebase)` of what is end of life.
    eol: Vec<(String, String, String)>,
    new_remote: Option<String>,
    mismatch: bool,
    /// What `ready-pre-auth` saw.
    captured: Option<Vec<sys::Op>>,
    failed: Option<String>,
}

fn classify(e: &glib::Error, notes: &Notes) -> Fail {
    use gio::IOErrorEnum as Io;
    let message = e.message().to_string();
    if e.matches(Io::Cancelled) {
        return Fail(Failure::Cancelled, message);
    }
    if notes.mismatch {
        return Fail(Failure::PlanChanged, message);
    }
    if let Some(url) = &notes.new_remote {
        return Fail(Failure::NeedsRemote(url.clone()), message);
    }
    // libflatpak's own errors: `FlatpakError`, in the order of flatpak-error.h
    if e.domain() == glib::Quark::from_str("flatpak-error-quark") {
        let failure = match e.code() {
            0 => Failure::AlreadyInstalled,
            1 => Failure::NotInstalled,
            7 => Failure::RemoteNotFound,
            8 => Failure::NeedsRemote(String::new()),
            10 | 21 => Failure::RefNotFound,
            12 => Failure::Untrusted,
            18 => Failure::NoSpace,
            22..=24 => Failure::NotAuthorized,
            _ => Failure::Other,
        };
        if failure != Failure::Other {
            return Fail(failure, message);
        }
    }
    let lower = message.to_lowercase();
    let failure = if e.matches(gio::DBusError::AuthFailed) || e.matches(gio::DBusError::AccessDenied) || lower.contains("not allowed for user") {
        // what flatpak's system service answers when polkit says no, or the password was refused
        Failure::NotAuthorized
    } else if e.matches(Io::NoSpace) || ["no space left", "not enough free space", "not enough disk space", "min-free-space"].iter().any(|s| lower.contains(s)) {
        Failure::NoSpace
    } else if lower.contains("not authorized") || lower.contains("authentication") {
        Failure::NotAuthorized
    } else if lower.contains("gpg") || lower.contains("signature") {
        Failure::Untrusted
    } else if [Io::NetworkUnreachable, Io::HostNotFound, Io::HostUnreachable, Io::TimedOut, Io::ConnectionRefused, Io::ProxyFailed, Io::ProxyAuthFailed, Io::ProxyNeedAuth, Io::ProxyNotAllowed]
        .into_iter()
        .any(|k| e.matches(k))
        || ["could not resolve", "failed to connect", "could not connect", "connection refused", "network is unreachable", "timed out", "couldn't connect", "name or service not known"]
            .iter()
            .any(|s| lower.contains(s))
    {
        Failure::Offline
    } else {
        Failure::Other
    };
    Fail(failure, message)
}

/// "No such ref" is what libflatpak says of an install when it could not read the remote's summary (no
/// network, a bad signature): fetching the summary says why.
fn explain(inst: &sys::Installation, request: &Request, fail: Fail, cancel: &gio::Cancellable) -> Fail {
    match (&fail, request) {
        (Fail(Failure::RefNotFound, _), Request::Install { remote, .. }) => explain_remote(inst, remote, fail, cancel),
        _ => fail,
    }
}

fn explain_remote(inst: &sys::Installation, remote: &str, fail: Fail, cancel: &gio::Cancellable) -> Fail {
    inst.why_missing(remote, cancel).map_or(fail, |e| classify(&e, &Notes::default()))
}

fn fail(e: glib::Error) -> Fail {
    classify(&e, &Notes::default())
}

/// `1.18.6` from the file name of the library that was loaded (`libflatpak.so.0.11806.0`).
fn version() -> Option<String> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    let name = maps.split_whitespace().find_map(|w| w.rsplit('/').next().filter(|n| n.starts_with("libflatpak.so.0.")))?;
    let n: u32 = name.strip_prefix("libflatpak.so.0.")?.split('.').next()?.parse().ok()?;
    Some(format!("{}.{}.{}", n / 10_000, n / 100 % 100, n % 100))
}

/// `xa.masked` and `xa.pinned` of the installation's `repo/config`, as lists of patterns.
fn patterns(config: &KeyFile, key: &str) -> Vec<String> {
    config.string("core", key).map(|v| v.split(';').map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect()).unwrap_or_default()
}

fn matches(patterns: &[String], id: &str, reference: &str) -> bool {
    patterns.iter().any(|p| {
        let target = if p.contains('/') { reference } else { id };
        p.strip_suffix('*').map_or(p == target, |prefix| target.starts_with(prefix))
    })
}

fn read_config(path: &Path) -> KeyFile {
    let config = KeyFile::new();
    let _ = config.load_from_file(path.join("repo").join("config"), glib::KeyFileFlags::NONE);
    config
}

fn state(inst: &sys::Installation, cancel: &gio::Cancellable) -> Result<State, Fail> {
    let path = inst.path();
    let config = read_config(&path);
    let (masked, pinned) = (patterns(&config, "xa.masked"), patterns(&config, "xa.pinned"));
    let remotes = inst
        .remotes(cancel)
        .map_err(fail)?
        .into_iter()
        .map(|r| {
            let group = format!("remote \"{}\"", r.name);
            let summary = config.boolean(&group, "gpg-verify-summary").unwrap_or(false);
            let key_path = config.has_key(&group, "gpgkeypath").unwrap_or(false);
            let keyring = std::fs::read(path.join("repo").join(format!("{}.trustedkeys.gpg", r.name))).unwrap_or_default();
            Remote {
                real_flathub: flathub::is_real(&r.url, r.gpg_verify && summary, &keyring) && !key_path,
                name: r.name,
                title: r.title,
                url: r.url,
                gpg_verify: r.gpg_verify,
                disabled: r.disabled,
            }
        })
        .collect();
    let installed = inst
        .installed(cancel)
        .map_err(fail)?
        .into_iter()
        .map(|r| {
            let kind = if r.app { Kind::App } else { Kind::Runtime };
            let reference = validate::make_ref(kind, &r.name, &r.arch, &r.branch);
            Installed {
                pinned: matches(&pinned, &r.name, &reference),
                masked: matches(&masked, &r.name, &reference),
                name: r.title.filter(|t| !t.is_empty()).unwrap_or_else(|| r.name.clone()),
                id: r.name,
                kind,
                arch: r.arch,
                branch: r.branch,
                version: r.version.filter(|v| !v.is_empty()),
                size: r.size,
                remote: r.origin,
                commit: r.commit,
                eol: r.eol.filter(|v| !v.is_empty()),
                eol_rebase: r.eol_rebase.filter(|v| !v.is_empty()),
            }
        })
        .collect();
    Ok(State { flatpak: true, version: version(), path: Some(path), remotes, installed })
}

fn add_flathub(inst: &sys::Installation, cancel: &gio::Cancellable) -> Result<Reply, Fail> {
    let state = state(inst, cancel)?;
    match state.remotes.iter().find(|r| r.name == flathub::NAME) {
        Some(r) if !r.real_flathub => Err(Fail(Failure::NotFlathub, String::new())),
        Some(r) => {
            if r.disabled {
                inst.enable_remote(flathub::NAME, cancel).map_err(fail)?;
            }
            Ok(Reply::Added(true))
        }
        None => {
            inst.add_remote(flathub::NAME, flathub::URL, flathub::TITLE, &flathub::key(), cancel).map_err(fail)?;
            Ok(Reply::Added(false))
        }
    }
}

/// What a request asks of a transaction. The refs are built here, from validated names.
fn fill(t: &sys::Transaction, inst: &sys::Installation, request: &Request, cancel: &gio::Cancellable, notes: &Notes) -> Result<(), Fail> {
    let arch = sys::default_arch();
    let add = |r: Result<(), glib::Error>| r.map_err(|e| classify(&e, notes));
    match request {
        Request::Install { remote, id, branch } => {
            // a remote that is called flathub and is not Flathub is never installed from by that name
            if remote == flathub::NAME && !state(inst, cancel)?.remotes.iter().any(|r| r.name == remote.as_str() && r.real_flathub) {
                return Err(Fail(Failure::NotFlathub, String::new()));
            }
            add(t.add_install(remote, &validate::make_ref(Kind::App, id, &arch, branch)))
        }
        Request::Remove { id, branch } => {
            let installed = state(inst, cancel)?.installed;
            let found = installed.iter().find(|i| i.kind == Kind::App && &i.id == id && &i.branch == branch);
            let Some(app) = found else { return Err(Fail(Failure::NotInstalled, String::new())) };
            let reference = validate::make_ref(Kind::App, &app.id, &app.arch, &app.branch);
            add(t.add_uninstall(&reference))?;
            // the runtimes and extensions nothing uses once it is gone go with it, and the plan names them
            for unused in inst.unused_after(&[reference], &arch, cancel).map_err(fail)? {
                add(t.add_uninstall(&unused))?;
            }
            Ok(())
        }
        Request::Update { id } => {
            let installed = state(inst, cancel)?.installed;
            let mut any = false;
            for i in installed.iter().filter(|i| !i.masked && id.as_ref().is_none_or(|want| want == &i.id)) {
                any = true;
                let r = t.add_update(&validate::make_ref(i.kind, &i.id, &i.arch, &i.branch));
                // one that cannot be asked about (its remote is gone) does not stop the others
                if id.is_some() {
                    add(r)?;
                }
            }
            if id.is_some() && !any {
                return Err(Fail(Failure::NotInstalled, String::new()));
            }
            Ok(())
        }
    }
}

fn operation(op: &sys::Op, eol: &[(String, String, String)]) -> Result<Operation, Fail> {
    let action = match op.kind {
        0 => Action::Install,
        1 => Action::Update,
        3 => Action::Remove,
        _ => return Err(other("operation of a kind this helper does not do")),
    };
    let (kind, id, arch, branch) = validate::parse_ref(&op.reference).ok_or_else(|| other("a ref that is not valid"))?;
    let eol = eol.iter().find(|(r, _, _)| r == &op.reference);
    Ok(Operation {
        action,
        kind,
        id: id.into(),
        arch: arch.into(),
        branch: branch.into(),
        remote: op.remote.clone(),
        commit: op.commit.clone(),
        download: op.download,
        on_disk: op.on_disk,
        eol: eol.map(|(_, reason, _)| plain(reason, 200)),
        eol_rebase: eol.map(|(_, _, rebase)| rebase.clone()).filter(|r| !r.is_empty()),
        metadata: op.metadata.clone(),
        old_metadata: op.old_metadata.clone(),
    })
}

fn live(ops: Vec<sys::Op>) -> Vec<sys::Op> {
    ops.into_iter().filter(|o| !o.skipped).collect()
}

fn transaction(
    inst: &sys::Installation,
    request: &Request,
    cancel: &gio::Cancellable,
    notes: &Rc<RefCell<Notes>>,
) -> Result<sys::Transaction, Fail> {
    let t = sys::Transaction::new(inst, cancel).map_err(fail)?;
    {
        let n = notes.clone();
        t.on_end_of_life(move |r, reason, rebase| n.borrow_mut().eol.push((r.into(), reason.into(), rebase.into())));
        let n = notes.clone();
        t.on_new_remote(move |url| n.borrow_mut().new_remote = Some(url.into()));
        let n = notes.clone();
        t.on_operation_error(move |_, e, non_fatal| {
            n.borrow_mut().failed.get_or_insert_with(|| e.message().to_string());
            non_fatal
        });
    }
    // a runtime several remotes have comes from the app's own remote, else from Flathub, else from none
    let preferred = match request {
        Request::Install { remote, .. } => vec![remote.clone(), flathub::NAME.to_owned()],
        _ => vec![flathub::NAME.to_owned()],
    };
    t.on_choose_remote(move |_, remotes| preferred.iter().find_map(|p| remotes.iter().position(|r| r == p)).map_or(-1, |i| i as i32));
    fill(&t, inst, request, cancel, &notes.borrow())?;
    Ok(t)
}

fn plan(inst: &sys::Installation, request: &Request, cancel: &gio::Cancellable) -> Result<Reply, Fail> {
    let notes = Rc::new(RefCell::new(Notes::default()));
    let t = transaction(inst, request, cancel, &notes).map_err(|f| explain(inst, request, f, cancel))?;
    {
        let notes = notes.clone();
        // the plan stops here, before the password is asked and before anything is downloaded
        t.on_ready(true, move |t| {
            notes.borrow_mut().captured = Some(live(t.operations()));
            false
        });
    }
    let result = t.run(cancel);
    let notes = notes.borrow();
    let ops = match (&notes.captured, result) {
        (Some(ops), _) => ops.clone(),
        (None, Ok(())) => Vec::new(),
        (None, Err(e)) => return Err(explain(inst, request, classify(&e, &notes), cancel)),
    };
    // what the remote says of what would be installed or updated, where the transaction said nothing
    let mut eol = notes.eol.clone();
    for o in ops.iter().filter(|o| o.kind < 2) {
        if eol.iter().any(|(r, _, _)| r == &o.reference) {
            continue;
        }
        if let Some((kind, id, arch, branch)) = validate::parse_ref(&o.reference)
            && let Some((reason, rebase)) = inst.remote_eol(&o.remote, kind == Kind::App, id, arch, branch, cancel)
        {
            eol.push((o.reference.clone(), reason, rebase));
        }
    }
    if let Request::Install { id, branch, .. } = request {
        let wanted = validate::make_ref(Kind::App, id, &sys::default_arch(), branch);
        if let Some((_, reason, _)) = eol.iter().find(|(r, _, _)| r == &wanted) {
            return Err(Fail(Failure::EndOfLife(plain(reason, 200)), String::new()));
        }
    }
    Ok(Reply::Planned(ops.iter().map(|o| operation(o, &eol)).collect::<Result<_, _>>()?))
}

fn sorted(mut keys: Vec<OpKey>) -> Vec<(String, String, String, String)> {
    let mut out: Vec<_> = keys.drain(..).map(|k| (k.reference, format!("{:?}", k.action), k.remote, k.commit)).collect();
    out.sort();
    out
}

fn run(inst: &sys::Installation, request: &Request, planned: Vec<OpKey>, cancel: &gio::Cancellable) -> Result<Reply, Fail> {
    let notes = Rc::new(RefCell::new(Notes::default()));
    let t = transaction(inst, request, cancel, &notes).map_err(|f| explain(inst, request, f, cancel))?;
    let index = {
        let planned = planned.clone();
        move |reference: &str| planned.iter().position(|k| k.reference == reference)
    };
    {
        let notes = notes.clone();
        let planned = planned.clone();
        // what would run must be what was planned, before the password is asked and before anything is done
        t.on_ready(true, move |t| {
            let mut now = Vec::new();
            for op in live(t.operations()) {
                match operation(&op, &[]) {
                    Ok(o) => now.push(o.key()),
                    Err(_) => {
                        notes.borrow_mut().mismatch = true;
                        return false;
                    }
                }
            }
            let same = sorted(now) == sorted(planned.clone());
            notes.borrow_mut().mismatch = !same;
            same
        });
    }
    {
        let i1 = index.clone();
        let i2 = index.clone();
        let i3 = index;
        t.on_new_operation(
            move |op| {
                if let Some(index) = i1(&op.reference) {
                    emit(&Reply::Progress { index, phase: Phase::Started, percent: 0 });
                }
            },
            move |op, percent| {
                if let Some(index) = i2(&op.reference) {
                    emit(&Reply::Progress { index, phase: Phase::Working, percent });
                }
            },
        );
        t.on_done(move |op| {
            if let Some(index) = i3(&op.reference) {
                emit(&Reply::Progress { index, phase: Phase::Finished, percent: 100 });
            }
        });
    }
    match t.run(cancel) {
        Ok(()) => Ok(Reply::Ran),
        Err(e) => Err(explain(inst, request, classify(&e, &notes.borrow()), cancel)),
    }
}

fn work(command: Command, cancel: &gio::Cancellable) -> Result<Reply, Fail> {
    let inst = sys::Installation::system(cancel).map_err(fail)?;
    match command {
        Command::State => state(&inst, cancel).map(Reply::State),
        Command::AddFlathub => add_flathub(&inst, cancel),
        Command::Refresh { remote } => {
            let (changed, dir) = inst.refresh(&remote, cancel).map_err(|e| match fail(e) {
                f @ Fail(Failure::RefNotFound, _) => explain_remote(&inst, &remote, f, cancel),
                f => f,
            })?;
            Ok(Reply::Refreshed(Catalogue { changed, dir }))
        }
        Command::Plan { request } => plan(&inst, &request, cancel),
        Command::Run { request, planned } => run(&inst, &request, planned, cancel),
    }
}

fn main() {
    let mut input = std::io::BufReader::new(std::io::stdin());
    let mut line = String::new();
    let job: Command = match input.read_line(&mut line).ok().and_then(|_| serde_json::from_str(&line).ok()) {
        Some(job) => job,
        None => {
            emit(&Reply::Failed { failure: Failure::Other, detail: "no job".into() });
            std::process::exit(2);
        }
    };
    let cancel = gio::Cancellable::new();
    // the end of the standard input is the cancel
    let stop = cancel.clone();
    std::thread::spawn(move || {
        let mut sink = [0u8; 256];
        while input.read(&mut sink).is_ok_and(|n| n > 0) {}
        stop.cancel();
    });
    let reply = match work(job, &cancel) {
        Ok(reply) => reply,
        Err(Fail(failure, detail)) => Reply::Failed { failure, detail },
    };
    emit(&reply);
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(e: glib::Error) -> Failure {
        classify(&e, &Notes::default()).0
    }

    #[test]
    fn a_refused_password_is_not_authorized() {
        // what the system service sends back over D-Bus when polkit refuses
        let denied = glib::Error::new(gio::DBusError::AuthFailed, "Flatpak system operation Deploy not allowed for user");
        assert_eq!(failure(denied), Failure::NotAuthorized);
        assert_eq!(failure(glib::Error::new(gio::DBusError::AccessDenied, "x")), Failure::NotAuthorized);
        assert_eq!(failure(glib::Error::new(gio::IOErrorEnum::Failed, "Flatpak system operation ConfigureRemote not allowed for user")), Failure::NotAuthorized);
        assert_eq!(failure(glib::Error::new(gio::IOErrorEnum::Cancelled, "Operation was cancelled")), Failure::Cancelled);
        assert_eq!(failure(glib::Error::new(gio::IOErrorEnum::NoSpace, "x")), Failure::NoSpace);
        assert_eq!(failure(glib::Error::new(gio::IOErrorEnum::Failed, "While fetching https://x: [6] Could not resolve host: x")), Failure::Offline);
        assert_eq!(failure(glib::Error::new(gio::IOErrorEnum::Failed, "something nobody expected")), Failure::Other);
    }
}
