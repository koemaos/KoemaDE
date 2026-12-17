//! Plan, install, progress, update with a new permission, remove with and without data, cancel,
//! and what goes wrong: against an installation and a repository of the test's own (`common`).
mod common;

use std::{fs, os::unix::fs::symlink, path::PathBuf};

use common::*;
use gio::prelude::CancellableExt;
use koema_flatpak::{Action, Error, Kind, Phase, Plan, Progress, Request, Severity};

fn install(id: &str) -> Request {
    Request::Install { remote: "tr".into(), id: id.into(), branch: "stable".into() }
}

fn remove(id: &str) -> Request {
    Request::Remove { id: id.into(), branch: "stable".into() }
}

fn do_run(env: &Env, plan: &Plan) -> Vec<Progress> {
    let mut events = Vec::new();
    env.flatpak().run(plan, &mut |p| events.push(p), &cancel()).unwrap();
    events
}

fn installed(env: &Env, id: &str) -> Option<koema_flatpak::Installed> {
    env.flatpak().state(&cancel()).unwrap().installed.into_iter().find(|i| i.id == id)
}

#[test]
fn plan_then_install_with_progress() {
    let env = Env::new("instalar");
    env.publish_here(&App::default());
    env.add_test_remote();
    let flatpak = env.flatpak();

    let plan = flatpak.plan(&install("org.test.App"), &cancel()).unwrap();
    // nothing was done by planning
    assert!(flatpak.state(&cancel()).unwrap().installed.is_empty());
    assert!(!env.sys.join("app/org.test.App").exists());
    // the app and the runtime that comes along, with their sizes
    let ids: Vec<_> = plan.operations.iter().map(|o| (o.id.as_str(), o.kind, o.action)).collect();
    assert!(ids.contains(&("org.test.App", Kind::App, Action::Install)), "{ids:?}");
    assert!(ids.contains(&("org.test.Platform", Kind::Runtime, Action::Install)), "{ids:?}");
    assert!(plan.download > 0 && plan.on_disk > 0 && plan.download <= plan.on_disk * 4);
    // what it asks for, before installing
    let app = plan.app().unwrap();
    assert!(app.permissions().items.iter().any(|p| p.sentence == "Usa a internet"));

    let events = do_run(&env, &plan);
    // each operation starts and finishes, the percentages only go up, and the end is 100
    for index in 0..plan.operations.len() {
        let of: Vec<_> = events.iter().filter(|e| e.index == index).collect();
        assert_eq!(of.first().unwrap().phase, Phase::Started);
        assert_eq!(of.last().unwrap().phase, Phase::Finished);
        assert!(of.windows(2).all(|w| w[0].percent <= w[1].percent));
        assert!(of.iter().all(|e| e.count == plan.operations.len()));
    }
    assert!(events.windows(2).all(|w| w[0].total <= w[1].total), "{events:?}");
    assert_eq!(events.last().unwrap().total, 100);

    let app = installed(&env, "org.test.App").unwrap();
    assert_eq!((app.name.as_str(), app.version.as_deref(), app.remote.as_str(), app.kind), ("Test App", Some("1.0"), "tr", Kind::App));
    assert!(installed(&env, "org.test.Platform").is_some());
    // already there
    assert!(matches!(flatpak.plan(&install("org.test.App"), &cancel()), Err(Error::AlreadyInstalled)));
}

#[test]
fn an_update_that_asks_for_more_says_so_and_what_runs_is_what_was_planned() {
    let env = Env::new("atualizar");
    env.publish_here(&App::default());
    env.add_test_remote();
    let flatpak = env.flatpak();
    do_run(&env, &flatpak.plan(&install("org.test.App"), &cancel()).unwrap());
    let before = installed(&env, "org.test.App").unwrap();
    assert!(flatpak.updates(&cancel()).unwrap().available.is_empty());

    // version 2 asks for the old windowing system and the home folder, read only
    env.publish_here(&App { version: "2.0", finish: &["--share=network", "--socket=x11", "--filesystem=home:ro"], ..App::default() });
    let updates = flatpak.updates(&cancel()).unwrap();
    assert_eq!(updates.available.len(), 1, "{:?}", updates.available);
    let update = &updates.available[0];
    assert_eq!(update.operation.id, "org.test.App");
    let keys: Vec<_> = update.new_permissions.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["sockets=x11", "filesystems=home:ro"], "highest first, only what is new");
    assert!(update.new_permissions.iter().all(|p| p.severity == Severity::High));
    assert_eq!(installed(&env, "org.test.App").unwrap().commit, before.commit, "nothing is updated by looking");

    // the plan was made; the repository changes again before it runs: nothing runs
    let plan = updates.plan.clone();
    env.publish_here(&App { version: "3.0", finish: &["--share=network", "--socket=x11", "--filesystem=home:ro"], ..App::default() });
    assert!(matches!(flatpak.run(&plan, &mut |_| {}, &cancel()), Err(Error::PlanChanged)));
    assert_eq!(installed(&env, "org.test.App").unwrap().commit, before.commit);

    // planned again, it runs
    let plan = flatpak.plan(&Request::Update { id: Some("org.test.App".into()) }, &cancel()).unwrap();
    do_run(&env, &plan);
    let after = installed(&env, "org.test.App").unwrap();
    assert_ne!(after.commit, before.commit);
    assert_eq!(after.version.as_deref(), Some("3.0"));
    assert!(flatpak.updates(&cancel()).unwrap().available.is_empty());
}

#[test]
fn removing_takes_the_runtimes_nobody_uses_and_the_data_only_when_asked() {
    let env = Env::new("remover");
    env.publish_here(&App::default());
    env.publish_here(&App { id: "org.test.Other", ..App::default() });
    env.add_test_remote();
    let flatpak = env.flatpak();
    for id in ["org.test.App", "org.test.Other"] {
        do_run(&env, &flatpak.plan(&install(id), &cancel()).unwrap());
    }
    // a data folder with a link that leaves it
    let outside = env.dir.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("precious.txt"), "keep").unwrap();
    let data = env.var_app.join("org.test.App");
    fs::create_dir_all(data.join("config/sub")).unwrap();
    fs::write(data.join("config/sub/file"), "x").unwrap();
    symlink(&outside, data.join("config/link")).unwrap();
    symlink(outside.join("precious.txt"), data.join("link-to-file")).unwrap();
    fs::set_permissions(data.join("config/sub"), std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();

    // another app still uses the runtime: only the app goes
    let plan = flatpak.plan(&remove("org.test.App"), &cancel()).unwrap();
    assert_eq!(plan.operations.iter().map(|o| (o.id.as_str(), o.action)).collect::<Vec<_>>(), [("org.test.App", Action::Remove)]);
    flatpak.remove(&plan, false, &mut |_| {}, &cancel()).unwrap();
    assert!(installed(&env, "org.test.App").is_none() && installed(&env, "org.test.Platform").is_some());
    assert!(data.join("config").exists(), "the data stays when it was not asked for");

    // the last one takes the runtime with it, and the plan says so
    let plan = flatpak.plan(&remove("org.test.Other"), &cancel()).unwrap();
    let ops: Vec<_> = plan.operations.iter().map(|o| (o.id.as_str(), o.kind, o.action)).collect();
    assert!(ops.contains(&("org.test.Other", Kind::App, Action::Remove)) && ops.contains(&("org.test.Platform", Kind::Runtime, Action::Remove)), "{ops:?}");
    flatpak.remove(&plan, false, &mut |_| {}, &cancel()).unwrap();
    assert!(flatpak.state(&cancel()).unwrap().installed.is_empty());

    // reinstalled and removed with the data: the folder goes, the links go, what they pointed to stays
    do_run(&env, &flatpak.plan(&install("org.test.App"), &cancel()).unwrap());
    let plan = flatpak.plan(&remove("org.test.App"), &cancel()).unwrap();
    flatpak.remove(&plan, true, &mut |_| {}, &cancel()).unwrap();
    assert!(!data.exists());
    assert_eq!(fs::read_to_string(outside.join("precious.txt")).unwrap(), "keep");
    assert!(outside.exists());
    // an install plan is not a removal
    assert!(matches!(flatpak.remove(&Plan { request: install("org.test.App"), operations: vec![], download: 0, on_disk: 0 }, true, &mut |_| {}, &cancel()), Err(Error::WrongPlan)));
}

#[test]
fn cancelling_in_the_middle_leaves_the_app_not_installed() {
    let env = Env::new("cancelar");
    env.publish_here(&App { payload: 160 * 1024 * 1024, ..App::default() });
    env.add_test_remote();
    let flatpak = env.flatpak();
    let plan = flatpak.plan(&install("org.test.App"), &cancel()).unwrap();
    assert!(plan.download > 100 * 1024 * 1024, "the payload does not compress: {}", plan.download);
    let stop = cancel();
    let mut seen = 0;
    let result = flatpak.run(
        &plan,
        &mut |p| {
            seen += 1;
            if p.id == "org.test.App" && p.phase == Phase::Started {
                stop.cancel();
            }
        },
        &stop,
    );
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert!(seen > 0);
    assert!(installed(&env, "org.test.App").is_none());
    assert!(!env.sys.join("app/org.test.App").exists());
    // and it can be done again
    do_run(&env, &flatpak.plan(&install("org.test.App"), &cancel()).unwrap());
    assert!(installed(&env, "org.test.App").is_some());
}

#[test]
fn a_repository_signed_with_another_key_installs_nothing() {
    let env = Env::new("assinatura");
    let other_home = env.dir.join("gpg-other");
    fs::create_dir_all(&other_home).unwrap();
    std::process::Command::new("chmod").arg("700").arg(&other_home).status().unwrap();
    let other_key = env.make_key_in(&other_home);
    let bad_repo = env.dir.join("bad-repo");
    // the repository is signed with the other key; the remote trusts the test's key
    env.publish(&bad_repo, &other_key, &other_home, &App::default());
    let trusted = env.dir.join("trusted.gpg");
    env.public_key(&env.gpg, &trusted);
    env.add_remote_raw("bad", &format!("file://{}", bad_repo.display()), &trusted);
    let flatpak = env.flatpak();
    let request = Request::Install { remote: "bad".into(), id: "org.test.App".into(), branch: "stable".into() };
    let result = flatpak.plan(&request, &cancel());
    stop_key_daemon(&other_home);
    assert!(matches!(result, Err(Error::Untrusted)), "{result:?}");
    assert!(flatpak.state(&cancel()).unwrap().installed.is_empty());
}

#[test]
fn an_app_whose_runtime_no_remote_has_needs_another_remote() {
    let env = Env::new("sem-runtime");
    env.publish_here(&App { runtime: false, ..App::default() });
    env.add_test_remote();
    let result = env.flatpak().plan(&install("org.test.App"), &cancel());
    assert!(matches!(result, Err(Error::NeedsRemote(_))), "{result:?}");
}

#[test]
fn end_of_life_is_refused_to_install_and_said_for_what_is_installed() {
    let env = Env::new("eol");
    env.publish_here(&App { end_of_life: Some("Replaced by something else"), ..App::default() });
    env.add_test_remote();
    let flatpak = env.flatpak();
    match flatpak.plan(&install("org.test.App"), &cancel()) {
        Err(Error::EndOfLife(reason)) => assert_eq!(reason, "Replaced by something else"),
        other => panic!("{other:?}"),
    }
    // installed while it was maintained; the next version is the last
    env.publish_here(&App { end_of_life: None, ..App::default() });
    do_run(&env, &flatpak.plan(&install("org.test.App"), &cancel()).unwrap());
    env.publish_here(&App { version: "2.0", end_of_life: Some("No longer maintained"), ..App::default() });
    let updates = flatpak.updates(&cancel()).unwrap();
    assert_eq!(updates.available[0].eol.as_deref(), Some("No longer maintained"));
    do_run(&env, &updates.plan);
    let updates = flatpak.updates(&cancel()).unwrap();
    assert_eq!(updates.end_of_life.len(), 1);
    assert_eq!(updates.end_of_life[0].eol.as_deref(), Some("No longer maintained"));
}

#[test]
fn a_masked_app_is_never_updated_and_is_said() {
    let env = Env::new("mascarado");
    env.publish_here(&App::default());
    env.add_test_remote();
    let flatpak = env.flatpak();
    do_run(&env, &flatpak.plan(&install("org.test.App"), &cancel()).unwrap());
    env.flatpak_cli(&["mask", "org.test.App"]);
    env.publish_here(&App { version: "2.0", ..App::default() });
    let updates = flatpak.updates(&cancel()).unwrap();
    assert!(updates.available.is_empty());
    assert_eq!(updates.masked.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["org.test.App"]);
    assert!(installed(&env, "org.test.App").unwrap().masked);
}

#[test]
fn names_are_checked_before_anything_and_the_missing_is_told() {
    let env = Env::new("nomes");
    env.publish_here(&App::default());
    env.add_test_remote();
    let flatpak = env.flatpak();
    for (remote, id, branch) in [("tr", "--help", "stable"), ("tr", "org.test.App", "-x"), ("--remote", "org.test.App", "stable"), ("tr", "../x.y", "stable"), ("tr", "org.test.App/x", "stable")] {
        let request = Request::Install { remote: remote.into(), id: id.into(), branch: branch.into() };
        assert!(matches!(flatpak.plan(&request, &cancel()), Err(Error::BadName(_))), "{remote} {id} {branch}");
    }
    assert!(matches!(flatpak.plan(&install("org.test.Nothing"), &cancel()), Err(Error::RefNotFound)));
    assert!(matches!(flatpak.plan(&remove("org.test.App"), &cancel()), Err(Error::NotInstalled)));
    let missing = Request::Install { remote: "nowhere".into(), id: "org.test.App".into(), branch: "stable".into() };
    assert!(matches!(flatpak.plan(&missing, &cancel()), Err(Error::RemoteNotFound)));
    assert!(matches!(flatpak.refresh_catalogue("--x", &cancel()), Err(Error::BadName(_))));
}

/// Ends, when dropped, the `revokefs-fuse` the killed helper leaves running: only a process whose
/// command line has this test's own folder.
struct EndRevokefs(PathBuf);

impl Drop for EndRevokefs {
    fn drop(&mut self) {
        let dir = self.0.to_string_lossy().into_owned();
        for entry in fs::read_dir("/proc").unwrap().flatten() {
            let Ok(line) = fs::read(entry.path().join("cmdline")) else { continue };
            let line = String::from_utf8_lossy(&line).replace('\0', " ");
            if line.contains("revokefs-fuse") && line.contains(&dir) {
                let _ = std::process::Command::new("kill").arg(entry.file_name()).status();
            }
        }
    }
}

#[test]
fn the_helper_killed_while_it_installs_leaves_nothing_half_done() {
    let env = Env::new("helper-morto");
    let _revokefs = EndRevokefs(env.dir.clone());
    env.publish_here(&App { payload: 160 * 1024 * 1024, ..App::default() });
    env.add_test_remote();
    let (script, pid_file) = pid_helper(&env.dir, "helper-com-pid");
    let flatpak = env.flatpak_with(&script);
    let plan = flatpak.plan(&install("org.test.App"), &cancel()).unwrap();
    let mut killed = false;
    let result = flatpak.run(
        &plan,
        &mut |p| {
            if p.id == "org.test.App" && p.phase == Phase::Started && !killed {
                killed = true;
                let pid = fs::read_to_string(&pid_file).unwrap().trim().to_owned();
                assert!(std::process::Command::new("kill").args(["-9", &pid]).status().unwrap().success());
            }
        },
        &cancel(),
    );
    assert!(killed && matches!(result, Err(Error::HelperDied(None))), "{result:?}");
    // the app is not installed, no deployment of it is there, and no mount of flatpak is left in the test's folders
    assert!(installed(&env, "org.test.App").is_none());
    assert!(!env.sys.join("app/org.test.App/stable").exists() || fs::read_dir(env.sys.join("app/org.test.App/stable")).unwrap().next().is_none());
    let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap();
    assert!(!mounts.contains(env.dir.to_str().unwrap()), "a mount was left behind");
    // and it can be done
    do_run(&env, &flatpak.plan(&install("org.test.App"), &cancel()).unwrap());
    assert!(installed(&env, "org.test.App").is_some());
}

#[test]
fn no_free_space_is_told() {
    let env = Env::new("sem-espaco");
    env.publish_here(&App { payload: 1024 * 1024, ..App::default() });
    env.add_test_remote();
    // the installation asks for more free space than a disk has
    run_ostree_config(&env, "core.min-free-space-size", "900GB");
    let flatpak = env.flatpak();
    let plan = flatpak.plan(&install("org.test.App"), &cancel());
    let result = match plan {
        Ok(plan) => flatpak.run(&plan, &mut |_| {}, &cancel()),
        Err(e) => Err(e),
    };
    assert!(matches!(result, Err(Error::NoSpace)), "{result:?}");
    assert!(installed(&env, "org.test.App").is_none());
}

fn run_ostree_config(env: &Env, key: &str, value: &str) {
    let repo = format!("--repo={}", env.sys.join("repo").display());
    let status = env.cmd("ostree").arg(repo).args(["config", "set", key, value]).status().unwrap();
    assert!(status.success());
}

#[test]
fn the_data_of_an_app_that_is_still_installed_is_not_deleted() {
    let env = Env::new("dados-ainda");
    env.publish_here(&App::default());
    env.publish_here(&App { branch: "beta", version: "2.0-beta", ..App::default() });
    env.add_test_remote();
    let flatpak = env.flatpak();
    for branch in ["stable", "beta"] {
        let request = Request::Install { remote: "tr".into(), id: "org.test.App".into(), branch: branch.into() };
        do_run(&env, &flatpak.plan(&request, &cancel()).unwrap());
    }
    let data = env.var_app.join("org.test.App");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("file"), "x").unwrap();
    let plan = flatpak.plan(&remove("org.test.App"), &cancel()).unwrap();
    flatpak.remove(&plan, true, &mut |_| {}, &cancel()).unwrap();
    assert!(installed(&env, "org.test.App").is_some(), "the beta is still there");
    assert!(data.join("file").exists(), "and so is its data");
}
