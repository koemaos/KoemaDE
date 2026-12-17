//! The model of the Atualizações page for the Fontes of the Loja, without a window: the order of
//! "Atualizar tudo", a failure in the middle, cancelling, nothing to do, and the Flatpak updates that
//! ask for new permissions.

use std::collections::HashSet;

use koema_appimage::{Error, Forge, Offer, Origin, Previous, Record};
use koema_flatpak::{Action, Installed, Kind, Operation, Permission, Plan, Request, Severity, Update, Updates};
use koema_painel::atualizacoes::{AppImagePage, FlatpakPage, Fonte, Look, Sequence, Step, is_running, quiet_text};

#[test]
fn the_fontes_go_in_order_one_at_a_time_and_the_system_goes_first() {
    let mut run = Sequence::new([Fonte::AppImage, Fonte::Sistema, Fonte::Flatpak, Fonte::Sistema]);
    assert_eq!(run.next(), Some(Fonte::Sistema));
    // nobody else gets a turn while one runs
    assert_eq!(run.next(), None);
    run.finish(Fonte::Sistema, Ok(()));
    assert_eq!(run.next(), Some(Fonte::Flatpak));
    run.finish(Fonte::Flatpak, Ok(()));
    assert!(!run.is_over());
    assert_eq!(run.next(), Some(Fonte::AppImage));
    run.finish(Fonte::AppImage, Ok(()));
    assert!(run.is_over() && run.next().is_none());
    assert!(run.steps().iter().all(|(_, step)| *step == Step::Done));
}

#[test]
fn a_failure_in_the_middle_does_not_stop_the_others_and_is_said_at_the_end() {
    let mut run = Sequence::new([Fonte::Sistema, Fonte::Flatpak, Fonte::AppImage]);
    run.next();
    run.finish(Fonte::Sistema, Ok(()));
    run.next();
    run.finish(Fonte::Flatpak, Err("Sem conexão".into()));
    assert_eq!(run.next(), Some(Fonte::AppImage));
    run.finish(Fonte::AppImage, Ok(()));
    assert!(run.is_over());
    assert_eq!(
        run.summary(),
        ["Sistema: atualizado", "Flatpak: não foi atualizado (Sem conexão)", "AppImages: atualizado"]
    );
}

#[test]
fn cancelling_leaves_the_ones_that_did_not_start_and_nothing_to_do_ends_at_once() {
    let mut run = Sequence::new([Fonte::Sistema, Fonte::Flatpak, Fonte::AppImage]);
    run.next();
    run.cancel();
    // the one that runs ends in its own time
    assert!(!run.is_over());
    run.finish(Fonte::Sistema, Err("Cancelado.".into()));
    assert!(run.is_over() && run.next().is_none());
    assert_eq!(run.steps()[1].1, Step::NotRun);
    assert_eq!(run.summary()[2], "AppImages: não foi feito");
    // a Fonte finished twice, or one that never ran, changes nothing
    run.finish(Fonte::Flatpak, Ok(()));
    assert_eq!(run.steps()[1].1, Step::NotRun);

    let mut nothing = Sequence::new([]);
    assert!(nothing.is_over() && nothing.next().is_none() && nothing.summary().is_empty());
}

fn op(id: &str, kind: Kind, action: Action, commit: &str) -> Operation {
    Operation {
        action,
        kind,
        id: id.into(),
        arch: "x86_64".into(),
        branch: "stable".into(),
        remote: "flathub".into(),
        commit: commit.into(),
        download: 1_000,
        on_disk: 2_000,
        eol: None,
        eol_rebase: None,
        metadata: String::new(),
        old_metadata: String::new(),
    }
}

fn installed(id: &str, name: &str, kind: Kind) -> Installed {
    Installed {
        id: id.into(),
        name: name.into(),
        kind,
        arch: "x86_64".into(),
        branch: "stable".into(),
        version: Some("1.0".into()),
        size: 1,
        remote: "flathub".into(),
        commit: "00".into(),
        eol: None,
        eol_rebase: None,
        pinned: false,
        masked: false,
    }
}

fn update(operation: Operation, asks: &[&str]) -> Update {
    Update {
        new_permissions: asks
            .iter()
            .map(|sentence| Permission {
                key: (*sentence).into(),
                sentence: (*sentence).into(),
                severity: Severity::High,
                reason: String::new(),
            })
            .collect(),
        eol: None,
        pinned: false,
        masked: false,
        operation,
    }
}

/// Two apps (one asks for the camera), a runtime that comes along, a masked one and a dead one.
fn world() -> (Updates, Vec<Installed>) {
    let ops = vec![
        op("org.a.Calm", Kind::App, Action::Update, "a1"),
        op("org.b.Camera", Kind::App, Action::Update, "b1"),
        op("org.freedesktop.Platform", Kind::Runtime, Action::Update, "c1"),
        op("org.freedesktop.Platform.GL", Kind::Runtime, Action::Install, "d1"),
    ];
    let mut dead = installed("org.d.Old", "Velho", Kind::App);
    dead.eol = Some("trocado".into());
    let mut masked = installed("org.m.Held", "Preso", Kind::App);
    masked.masked = true;
    let available = vec![
        update(ops[0].clone(), &[]),
        update(ops[1].clone(), &["Usar a câmera."]),
        update(ops[2].clone(), &[]),
    ];
    let all = vec![installed("org.a.Calm", "Calmo", Kind::App), installed("org.b.Camera", "Câmera", Kind::App)];
    let plan = Plan { request: Request::Update { id: None }, download: 3_000, on_disk: 6_000, operations: ops };
    (Updates { plan, available, masked: vec![masked], end_of_life: vec![dead] }, all)
}

#[test]
fn flatpak_shows_apps_says_what_is_held_and_folds_the_runtimes_into_a_count() {
    let (updates, all) = world();
    let page = FlatpakPage::new(&updates, &all);
    let rows: Vec<_> = page.rows.iter().map(|r| (r.name.as_str(), r.version.as_deref(), r.asks.len())).collect();
    assert_eq!(rows, [("Calmo", Some("1.0"), 0), ("Câmera", Some("1.0"), 1)]);
    // the runtime that is updated and the one that is installed with it: a count, not a row each
    assert_eq!(page.components, 2);
    assert_eq!(page.end_of_life, [("Velho".to_owned(), "trocado".to_owned())]);
    assert_eq!(page.masked, ["Preso"]);
    assert_eq!((page.look(), page.has_updates(), page.download()), (Look::Found, true, 3_000));
}

#[test]
fn flatpak_runs_the_whole_plan_unless_an_update_waits_for_its_confirmation() {
    let (mut updates, all) = world();
    // nothing asks for anything new: the plan that was shown, whole
    updates.available[1].new_permissions.clear();
    assert_eq!(FlatpakPage::new(&updates, &all).units(&HashSet::new()), None);

    let (updates, all) = world();
    let page = FlatpakPage::new(&updates, &all);
    // the one that asks waits; the others and the runtime go on, one by one
    let none = HashSet::new();
    assert_eq!(page.units(&none), Some(vec!["org.a.Calm".to_owned(), "org.freedesktop.Platform".to_owned()]));
    let yes = HashSet::from(["org.b.Camera".to_owned()]);
    // confirmed, and nothing else held: the plan that was shown, whole
    assert_eq!(page.units(&yes), None);
    // an app that is not maintained has an update the page does not make: the rest goes by parts
    let (mut updates, all) = world();
    let mut dead = update(op("org.d.Old", Kind::App, Action::Update, "e1"), &[]);
    dead.eol = Some("trocado".into());
    updates.available.push(dead);
    let page = FlatpakPage::new(&updates, &all);
    assert_eq!(page.units(&yes).map(|u| u.len()), Some(3));
}

#[test]
fn flatpak_only_runs_a_plan_that_was_shown_and_never_the_one_that_waits() {
    let (updates, all) = world();
    let page = FlatpakPage::new(&updates, &all);
    let none = HashSet::new();
    let calm = op("org.a.Calm", Kind::App, Action::Update, "a1");
    assert!(page.allowed(&[calm.clone()], &none));
    // the repository moved on since it was shown
    assert!(!page.allowed(&[op("org.a.Calm", Kind::App, Action::Update, "a2")], &none));
    // something that was never shown
    assert!(!page.allowed(&[op("org.x.New", Kind::App, Action::Install, "x1")], &none));
    // the one that asks is not run until it is confirmed, and then it is
    let camera = op("org.b.Camera", Kind::App, Action::Update, "b1");
    assert!(!page.allowed(&[camera.clone()], &none));
    assert!(page.allowed(&[camera], &HashSet::from(["org.b.Camera".to_owned()])));
}

#[test]
fn flatpak_with_nothing_is_up_to_date() {
    let (mut updates, all) = world();
    updates.available.clear();
    updates.masked.clear();
    updates.end_of_life.clear();
    updates.plan.operations.clear();
    let page = FlatpakPage::new(&updates, &all);
    assert_eq!((page.look(), page.has_updates()), (Look::UpToDate, false));
}

#[test]
fn what_is_calm_is_said_in_one_line() {
    let looks = [(Fonte::Flatpak, Look::UpToDate), (Fonte::AppImage, Look::UpToDate)];
    assert_eq!(quiet_text(&looks), "O Flatpak está atualizado. Os AppImages estão atualizados.");
    let looks = [(Fonte::Flatpak, Look::Looking), (Fonte::AppImage, Look::Found)];
    assert_eq!(quiet_text(&looks), "Procurando atualizações do Flatpak.");
}

#[test]
fn a_running_app_is_the_one_a_process_runs_the_file_of() {
    let proc = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("fontes-model-proc");
    let _ = std::fs::remove_dir_all(&proc);
    let file = proc.join("app/app.AppImage");
    std::fs::create_dir_all(proc.join("4242")).unwrap();
    std::fs::create_dir_all(proc.join("self")).unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    assert!(!is_running(&proc, &file));
    // `exe` of a process that runs it, and of one whose file was swapped for a newer one
    std::os::unix::fs::symlink(&file, proc.join("4242/exe")).unwrap();
    assert!(is_running(&proc, &file));
    std::fs::remove_file(proc.join("4242/exe")).unwrap();
    std::os::unix::fs::symlink(format!("{} (deleted)", file.display()), proc.join("4242/exe")).unwrap();
    assert!(is_running(&proc, &file));
    // what is not a process is not looked at
    std::fs::remove_file(proc.join("4242/exe")).unwrap();
    std::os::unix::fs::symlink(&file, proc.join("self/exe")).unwrap();
    assert!(!is_running(&proc, &file));
}

fn record(id: &str, origin: Option<(Forge, &str)>) -> Record {
    Record {
        format: 2,
        id: id.into(),
        name: id.to_uppercase(),
        version: Some("1.0".into()),
        sha256: "00".into(),
        size: 1,
        added: 0,
        came_from: String::new(),
        origin: origin.map(|(forge, project)| Origin { forge, project: project.into() }),
        update_info: None,
        file: "app.AppImage".into(),
        icon: None,
        entry: String::new(),
        tag: Some("v1.0".into()),
        published: Some(1),
        asset: None,
        previous: None,
        next: None,
    }
}

fn newer(id: &str) -> koema_appimage::Update {
    let offer = Offer {
        file_name: "app.AppImage".into(),
        url: String::new(),
        site: String::new(),
        size: Some(5_000_000),
        version: None,
        origin: None,
        digest: None,
        tag: Some("v2.0".into()),
        published: Some(2),
    };
    koema_appimage::Update { id: id.into(), current_tag: Some("v1.0".into()), offer }
}

#[test]
fn appimages_are_told_apart_by_what_the_origem_answers() {
    let mut fresh = record("fresh", Some((Forge::Codeberg, "dono/fresh")));
    fresh.previous = Some(Previous {
        file: "app.AppImage.previous".into(),
        sha256: "00".into(),
        size: 1,
        version: Some("0.9".into()),
        tag: None,
        published: None,
        asset: None,
    });
    let records = [
        record("old", Some((Forge::Github, "dono/old"))),
        record("loose", None),
        record("sound", Some((Forge::Gitlab, "dono/sound"))),
        record("limited", Some((Forge::Github, "dono/limited"))),
        fresh,
    ];
    let checked = vec![
        ("old".to_owned(), Ok(Some(newer("old")))),
        ("sound".to_owned(), Ok(None)),
        ("limited".to_owned(), Err(Error::RateLimited(None))),
        ("fresh".to_owned(), Ok(None)),
    ];
    let page = AppImagePage::new(&records, checked, &|r| r.id == "old", &|_| None);
    let rows: Vec<_> = page.rows.iter().map(|r| (r.id.as_str(), r.new_version.as_deref(), r.running, r.can_revert)).collect();
    // the one up to date is not a row; the one just updated is, to go back; the failure is told
    assert_eq!(rows, [("old", Some("2.0"), true, false), ("limited", None, false, false), ("fresh", None, false, true)]);
    assert_eq!(page.rows[0].origin, "GitHub · dono/old");
    assert_eq!(page.rows[0].size, Some(5_000_000));
    assert_eq!(page.rows[1].problem.as_deref(), Some("O site limitou os pedidos; tente mais tarde."));
    assert_eq!((page.without_origin.as_slice(), page.up_to_date), (["LOOSE".to_owned()].as_slice(), 1));
    assert_eq!(page.updatable().count(), 1);
    assert_eq!(page.look(), Look::Found);
    assert_eq!(AppImagePage::default().look(), Look::UpToDate);
}
