//! Installing and removing against the fake PackageKit on a private bus: the plans of every kind,
//! what is judged of them, the one real call (always trusted, always after a simulation), the
//! Fila's flow (waiting for updates, asking, a stale database, a refused password, cancelling, the
//! service dying, somebody else's transaction in front). Never the machine's PackageKit.

#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_packagekit/mod.rs"]
mod private_packagekit;

use std::{cell::RefCell, rc::Rc, time::Duration};

use koema_loja::{
    install::{Kind, Protection, Verdict, hold_pkg},
    packagekit::{Client, Control, Progress, Trouble},
    queue::{Queue, Spec, State, Task},
    repo::{Request, run},
};
use private_packagekit::{Package, Packagekit};

const ONLY_TRUSTED: u64 = 1 << 1;
const SIMULATE: u64 = 1 << 2;

fn in_a_loop<T>(future: impl std::future::Future<Output = T>) -> T {
    let context = glib::MainContext::new();
    context.with_thread_default(|| context.block_on(future)).unwrap()
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        glib::timeout_future(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

fn id(name: &str) -> String {
    format!("{name};1.0-1;x86_64;extra")
}

/// A fake with `cantiga` available (and what the test adds).
fn start(name: &str) -> (private_bus::Bus, Rc<Packagekit>) {
    let bus = private_bus::Bus::start(name);
    let fake = Packagekit::start(&bus.address, vec![]);
    fake.script.lock().unwrap().packages = vec![
        Package::listed("cantiga", "1.0-1", 9_000_000, false),
        Package::listed("libfoo", "1.0-1", 3_000_000, false),
        Package::listed("git", "1.0-1", 30_000_000, true),
        Package::listed("orfao", "1.0-1", 1_000_000, true),
    ];
    (bus, Rc::new(fake))
}

fn request(kind: Kind, name: &str, installed: &[&str], protection: Protection) -> Request {
    let installed: Vec<String> = installed.iter().map(|name| (*name).to_owned()).collect();
    Request {
        kind,
        name: name.to_owned(),
        title: name.to_owned(),
        installed_id: (kind == Kind::Remove).then(|| format!("{name};1.0-1;x86_64;installed:extra")),
        installed: Rc::new(move |name| installed.iter().any(|have| have == name)),
        protection,
        also: Vec::new(),
        more: Vec::new(),
    }
}

fn task_of(queue: &Queue, client: &Client, request: Request) -> Rc<Task> {
    queue.add(Spec {
        title: request.title.clone(),
        icon: Default::default(),
        source: "Repositórios".to_owned(),
        key: request.name.clone(),
        removing: request.kind == Kind::Remove,
        from: koema_loja::queue::Origin::Repository,
        run: run(client.clone(), request),
    })
}

/// No install or removal was ever sent without `ONLY_TRUSTED`, and none real without a simulation
/// of the same ids before it.
fn only_trusted_and_simulated_first(fake: &Packagekit) {
    let asked = fake.asked();
    for (at, call) in asked.iter().enumerate().filter(|(_, c)| c.method == "InstallPackages" || c.method == "RemovePackages") {
        assert!(call.flags & ONLY_TRUSTED != 0, "{} without ONLY_TRUSTED: {call:?}", call.method);
        if call.flags & SIMULATE == 0 {
            assert!(
                asked[..at].iter().any(|before| before.method == call.method && before.flags & SIMULATE != 0 && before.ids == call.ids),
                "a real {} with no simulation of it before: {asked:?}",
                call.method
            );
            assert!(call.interactive, "the real call must allow the prompt of the password");
        }
    }
}

#[test]
fn a_plan_of_new_packages_goes_on_and_the_real_call_is_trusted_progresses_and_installs() {
    let (bus, fake) = start("loja-install-go");
    fake.script.lock().unwrap().plans.insert(id("cantiga"), vec![(12, id("libfoo"))]);
    let seen: Rc<RefCell<Vec<Progress>>> = Rc::default();
    let (steps, outcome) = in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let plan = client.simulate_install(id("cantiga"), &|_| false).await.unwrap();
        assert_eq!(plan.new.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["libfoo"]);
        assert_eq!(plan.asked[0].name, "cantiga");
        assert!(plan.updates.is_empty() && plan.goes.is_empty());
        // 9 MB + 3 MB of download
        assert_eq!(plan.download, Some(12_000_000));
        let Verdict::Go(approved) = plan.judge(&everything_may_go()) else { panic!("it goes on") };
        let driver = fake.clone();
        glib::spawn_future_local(async move {
            until("the install runs", || driver.updating()).await;
            driver.progress(8, 40, &id("cantiga"));
            driver.package(12, &id("cantiga"));
            driver.finish();
        });
        let sink = seen.clone();
        let outcome = client.run(approved, Control::default(), Rc::new(move |p| sink.borrow_mut().push(p))).await.unwrap();
        (seen.borrow().clone(), outcome)
    });
    assert!(steps.iter().any(|p| p.percentage == Some(40) && p.status == 8), "{steps:?}");
    assert!(outcome.unplanned.is_empty());
    only_trusted_and_simulated_first(&fake);
    // the simulation asked nothing of the password, the real call did; and the fake now has it installed
    let installs = fake.asked_of("InstallPackages");
    assert_eq!(installs.len(), 2);
    assert!(!installs[0].interactive && installs[1].interactive);
    assert!(fake.script.lock().unwrap().packages.iter().any(|p| p.id.starts_with("cantiga") && p.info == 1));
}

#[test]
fn an_install_that_would_update_waits_and_goes_on_by_itself_when_the_updates_are_done() {
    let (bus, fake) = start("loja-install-waits");
    fake.script.lock().unwrap().updates = vec![Package::new("a", "2", None), Package::new("b", "2", None), Package::new("c", "2", None)];
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        until("it waits for the updates", || task.state() == State::WaitingForUpdates(3)).await;
        // nothing real was sent
        assert!(fake.asked_of("InstallPackages").iter().all(|c| c.flags & SIMULATE != 0));
        // another program finishes the updates: PackageKit says so
        fake.change_updates(vec![]);
        until("it runs", || fake.updating()).await;
        fake.finish();
        until("it is done", || matches!(task.state(), State::Done(_))).await;
    });
    only_trusted_and_simulated_first(&fake);
    // simulated twice (once with the updates, once without), really installed once
    let calls = fake.asked_of("InstallPackages");
    assert_eq!(calls.iter().filter(|c| c.flags & SIMULATE != 0).count(), 2);
    assert_eq!(calls.iter().filter(|c| c.flags & SIMULATE == 0).count(), 1);
}

#[test]
fn what_would_be_replaced_is_asked_with_cancelar_as_the_default_and_a_removal_is_always_asked() {
    let (bus, fake) = start("loja-install-asks");
    // installing cantiga would remove `git`, which is installed
    fake.script.lock().unwrap().plans.insert(id("cantiga"), vec![(13, "git;1.0-1;x86_64;installed:extra".to_owned())]);
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let plan = client.simulate_install(id("cantiga"), &|name| name == "git").await.unwrap();
        assert_eq!(plan.goes[0].name, "git");
        let Verdict::Ask(question) = plan.judge(&everything_may_go()) else { panic!("it asks") };
        drop(question);
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &["git"], everything_may_go()));
        until("it asks", || matches!(task.state(), State::Asking(_))).await;
        let State::Asking(ask) = task.state() else { unreachable!() };
        assert_eq!(ask.goes, ["git"]);
        // "Cancelar": nothing real was sent
        task.cancel();
        until("it is cancelled", || task.state() == State::Cancelled).await;
        assert!(fake.asked_of("InstallPackages").iter().all(|c| c.flags & SIMULATE != 0));
        // the removal of an app asks even when nothing goes along, and says what does
        let removal = task_of(&queue, &client, request(Kind::Remove, "orfao", &["orfao"], everything_may_go()));
        until("the removal asks", || matches!(removal.state(), State::Asking(_))).await;
        removal.cancel();
        until("the removal is cancelled", || removal.state() == State::Cancelled).await;
    });
    assert!(fake.asked_of("RemovePackages").iter().all(|c| c.flags & SIMULATE != 0));
    only_trusted_and_simulated_first(&fake);
}

/// A protection that knows, and finds nothing to protect.
fn everything_may_go() -> Protection {
    Protection::of([])
}

#[test]
fn what_is_part_of_the_system_never_goes_along_with_something_else() {
    let (bus, fake) = start("loja-install-system");
    // installing cantiga would take `git` away, and so would removing `orfao`
    let git = (13, "git;1.0-1;x86_64;installed:extra".to_owned());
    fake.script.lock().unwrap().plans.insert(id("cantiga"), vec![git.clone()]);
    fake.script.lock().unwrap().plans.insert("orfao;1.0-1;x86_64;installed:extra".to_owned(), vec![git]);
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let system = || Protection::of(["git".to_owned()]);
        // the last one: nobody knows yet what is part of the system, and the doubt is a no
        for request in [
            request(Kind::Install, "cantiga", &["git"], system()),
            request(Kind::Remove, "orfao", &["orfao", "git"], system()),
            request(Kind::Install, "cantiga", &["git"], Protection::default()),
        ] {
            let task = task_of(&queue, &client, request);
            until("it says no", || matches!(task.state(), State::Failed { .. })).await;
            let State::Failed { what, .. } = task.state() else { unreachable!() };
            assert!(what.contains("git") && what.contains("parte do sistema"), "{what}");
        }
    });
    for method in ["InstallPackages", "RemovePackages"] {
        let calls = fake.asked_of(method);
        assert!(!calls.is_empty() && calls.iter().all(|call| call.flags & SIMULATE != 0), "{calls:?}");
    }
}

#[test]
fn a_request_that_waits_for_the_updates_lets_the_others_go_on_and_then_takes_its_turn() {
    let (bus, fake) = start("loja-install-turns");
    fake.script.lock().unwrap().updates = vec![Package::new("a", "2", None)];
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let first = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        until("it waits for the updates", || first.state() == State::WaitingForUpdates(1)).await;
        let removal = task_of(&queue, &client, request(Kind::Remove, "orfao", &["orfao"], everything_may_go()));
        until("the removal behind it asks", || matches!(removal.state(), State::Asking(_))).await;
        // the updates are done while the removal has the turn: the first stays where it is
        fake.change_updates(vec![]);
        glib::timeout_future(Duration::from_millis(200)).await;
        assert_eq!(first.state(), State::WaitingForUpdates(1));
        removal.cancel();
        until("the first runs", || fake.updating()).await;
        fake.finish();
        until("it is done", || matches!(first.state(), State::Done(_))).await;
        // and one that waits can be cancelled without taking anybody's turn
        fake.script.lock().unwrap().updates = vec![Package::new("a", "2", None)];
        let waits = task_of(&queue, &client, request(Kind::Install, "libfoo", &[], Protection::default()));
        until("it waits", || waits.state() == State::WaitingForUpdates(1)).await;
        let behind = task_of(&queue, &client, request(Kind::Remove, "orfao", &["orfao"], everything_may_go()));
        until("the one behind asks", || matches!(behind.state(), State::Asking(_))).await;
        waits.cancel();
        until("it is cancelled", || waits.state() == State::Cancelled).await;
        let last = task_of(&queue, &client, request(Kind::Remove, "git", &["git"], everything_may_go()));
        glib::timeout_future(Duration::from_millis(100)).await;
        assert_eq!(last.state(), State::Waiting);
        behind.cancel();
        until("the last has its turn", || last.state() != State::Waiting).await;
    });
    only_trusted_and_simulated_first(&fake);
}

#[test]
fn an_old_database_restarts_the_service_and_is_refreshed_in_one_recovery_and_the_install_is_judged_again() {
    let (bus, fake) = start("loja-install-stale");
    {
        let mut script = fake.script.lock().unwrap();
        script.stale = true;
        // the renewed database says there are updates now
        script.on_refresh = Some(Box::new(|script| script.updates = vec![Package::new("a", "2", None)]));
    }
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        // the real call 404s, one recovery (the service starts again, the refresh renews), the
        // second judgement is "wait for the updates"
        until("it waits for the updates the refresh found", || task.state() == State::WaitingForUpdates(1)).await;
    });
    assert_eq!(fake.service.calls().iter().filter(|call| call.ends_with("SuggestDaemonQuit")).count(), 1);
    assert_eq!(fake.asked_of("RefreshCache").len(), 1);
    // two simulations, one real try that failed
    let calls = fake.asked_of("InstallPackages");
    assert_eq!(calls.len(), 3, "{calls:?}");
    only_trusted_and_simulated_first(&fake);
}

/// How many times the service was asked to quit.
fn quits(fake: &Packagekit) -> usize {
    fake.service.calls().iter().filter(|call| call.ends_with("SuggestDaemonQuit")).count()
}

#[test]
fn a_list_read_before_a_pacman_sy_is_read_again_by_quitting_the_service_and_the_install_goes_on() {
    let (bus, fake) = start("loja-install-unseen");
    fake.script.lock().unwrap().unseen = 1;
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        let driver = fake.clone();
        glib::spawn_future_local(async move {
            until("the install runs", || driver.updating()).await;
            driver.package(12, &id("cantiga"));
            driver.finish();
        });
        until("it is done", || matches!(task.state(), State::Done(_))).await;
    });
    // one quit, no refresh (nothing was downloaded), and the one real call came after a good simulation
    assert_eq!(quits(&fake), 1);
    assert!(fake.asked_of("RefreshCache").is_empty());
    let calls = fake.asked_of("InstallPackages");
    assert_eq!(calls.len(), 3, "{calls:?}");
    only_trusted_and_simulated_first(&fake);
}

#[test]
fn a_service_that_still_does_not_see_the_package_is_asked_to_quit_once_and_then_it_is_said_in_plain_words() {
    let (bus, fake) = start("loja-install-unseen-twice");
    fake.script.lock().unwrap().unseen = 2;
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        until("it fails", || matches!(task.state(), State::Failed { .. })).await;
        let State::Failed { what, .. } = task.state() else { unreachable!() };
        assert!(what.contains("lista de pacotes") && what.contains("Nada foi mudado"), "{what}");
    });
    assert_eq!(quits(&fake), 1);
    // nothing real was ever sent
    assert!(fake.asked_of("InstallPackages").iter().all(|call| call.flags & SIMULATE != 0));
}

#[test]
fn a_refused_password_says_so_and_changes_nothing() {
    let (bus, fake) = start("loja-install-refused");
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        until("a simulation", || !fake.asked_of("InstallPackages").is_empty()).await;
        fake.script.lock().unwrap().refused = Some("org.freedesktop.PackageKit.Transaction.RefusedByPolicy");
        // simulations are not refused: the first one is already through, the real one is
        until("it fails", || matches!(task.state(), State::Failed { .. })).await;
        let State::Failed { what, .. } = task.state() else { unreachable!() };
        assert!(what.contains("senha"), "{what}");
    });
    assert!(fake.script.lock().unwrap().packages.iter().all(|p| !(p.id.starts_with("cantiga") && p.info == 1)));
}

#[test]
fn cancelar_stops_what_runs_only_when_packagekit_allows_and_the_service_dying_is_said() {
    let (bus, fake) = start("loja-install-cancel");
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        until("it runs", || fake.updating()).await;
        fake.progress(8, 30, &id("cantiga"));
        until("it shows the progress", || matches!(task.state(), State::Running { percentage: Some(30), .. })).await;
        // past the point of no return: no Cancelar
        fake.allow_cancel(false);
        until("it cannot be cancelled", || !task.can_cancel()).await;
        fake.allow_cancel(true);
        until("it can be cancelled", || task.can_cancel()).await;
        task.cancel();
        until("it is cancelled", || task.state() == State::Cancelled).await;
        assert_eq!(fake.asked_of("Cancel").len(), 1);
        // a second, whose service dies in the middle
        let second = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        until("it runs again", || fake.updating()).await;
        fake.service.quit();
        until("it fails", || matches!(second.state(), State::Failed { .. })).await;
        let State::Failed { what, .. } = second.state() else { unreachable!() };
        assert!(what.contains("parou"), "{what}");
    });
}

#[test]
fn another_programs_transaction_in_front_is_said_and_then_ours_goes_on() {
    let (bus, fake) = start("loja-install-behind");
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        until("it runs", || fake.updating()).await;
        // PackageKit has ours in line behind another program's
        fake.progress(1, 101, "");
        until("it says it waits", || matches!(task.state(), State::Running { note: Some(note), .. } if note.contains("outro programa"))).await;
        fake.progress(8, 50, &id("cantiga"));
        until("it goes on", || matches!(task.state(), State::Running { percentage: Some(50), .. })).await;
        fake.finish();
        until("done", || matches!(task.state(), State::Done(_))).await;
    });
}

#[test]
fn what_the_real_transaction_did_that_the_plan_did_not_say_is_said_at_the_end() {
    let (bus, fake) = start("loja-install-unplanned");
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Install, "cantiga", &[], Protection::default()));
        until("it runs", || fake.updating()).await;
        // the world changed between the simulation and the call
        fake.package(13, "intruso;1.0-1;x86_64;installed:extra");
        fake.finish();
        until("done", || matches!(task.state(), State::Done(_))).await;
        let State::Done(text) = task.state() else { unreachable!() };
        assert!(text.contains("intruso") && text.contains("não estava combinado"), "{text}");
    });
}

#[test]
fn what_makes_the_system_work_is_found_by_asking_packagekit_and_is_never_removed() {
    let (bus, fake) = start("loja-install-protected");
    {
        let mut script = fake.script.lock().unwrap();
        for name in ["koemaos", "firefox", "linux", "grub", "glibc", "koema-comp"] {
            script.packages.push(Package::listed(name, "1.0-1", 1_000_000, true));
        }
        script.depends.insert("koemaos".to_owned(), vec!["koema-comp".to_owned(), "firefox".to_owned()]);
        script.depends.insert("firefox".to_owned(), vec!["glibc".to_owned()]);
        script.files.insert("/usr/lib/modules/6.1/vmlinuz".to_owned(), "linux".to_owned());
        script.files.insert("/usr/bin/grub-install".to_owned(), "grub".to_owned());
        script.required_by.insert("git".to_owned(), vec!["orfao".to_owned()]);
    }
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let installed: std::collections::HashMap<String, koema_loja::packagekit::Package> =
            client.installed().await.unwrap().into_iter().map(|p| (p.name.clone(), p)).collect();
        assert_eq!(Protection::default().can_remove("git"), None);
        let files = vec!["/usr/lib/modules/6.1/vmlinuz".to_owned(), "/usr/bin/grub-install".to_owned()];
        let protection = client.protection(&installed, &hold_pkg(Some("HoldPkg = pacman glibc\n")), &files).await.unwrap();
        for system in ["koemaos", "koema-comp", "firefox", "glibc", "linux", "grub"] {
            assert_eq!(protection.can_remove(system), Some(false), "{system}");
        }
        assert_eq!(protection.can_remove("orfao"), Some(true));
        // the one that is protected is refused before anything is asked of PackageKit
        let before = fake.asked_of("RemovePackages").len();
        let refused = client.simulate_remove(installed["firefox"].id.clone(), &protection).await;
        assert!(matches!(refused, Err(Trouble::System)));
        assert_eq!(fake.asked_of("RemovePackages").len(), before);
        // what needs a package is said by name when it cannot go, by `RequiredBy` (git: orfao)
        let cannot = client.simulate_remove(installed["git"].id.clone(), &protection).await;
        assert!(matches!(cannot, Err(Trouble::Said(13, _))), "{cannot:?}");
        assert_eq!(client.required_by(&installed["git"].id).await.unwrap(), ["orfao"]);
        let queue = Queue::default();
        let mut remove = request(Kind::Remove, "git", &["git"], protection);
        remove.installed_id = Some(installed["git"].id.clone());
        let task = task_of(&queue, &client, remove);
        until("it says what needs it", || matches!(task.state(), State::Failed { .. })).await;
        let State::Failed { what, .. } = task.state() else { unreachable!() };
        assert!(what.contains("orfao"), "{what}");
    });
    assert_eq!(hold_pkg(Some("# HoldPkg = no\nHoldPkg     = pacman glibc linux\n")), ["pacman", "glibc", "linux"]);
    assert_eq!(hold_pkg(None), ["pacman", "glibc"]);
}

#[test]
fn a_removal_lists_the_dependencies_nobody_uses_asks_and_removes_with_autoremove_and_never_allow_deps() {
    let (bus, fake) = start("loja-remove");
    fake.script.lock().unwrap().plans.insert("orfao;1.0-1;x86_64;installed:extra".to_owned(), vec![(13, "git;1.0-1;x86_64;installed:extra".to_owned())]);
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let queue = Queue::default();
        let task = task_of(&queue, &client, request(Kind::Remove, "orfao", &["orfao", "git"], everything_may_go()));
        until("it asks", || matches!(task.state(), State::Asking(_))).await;
        let State::Asking(ask) = task.state() else { unreachable!() };
        assert_eq!(ask.goes, ["git"]);
        task.answer(true);
        until("it runs", || fake.updating()).await;
        fake.finish();
        until("done", || matches!(task.state(), State::Done(_))).await;
    });
    for call in fake.asked_of("RemovePackages") {
        assert!(!call.allow_deps && call.autoremove, "{call:?}");
    }
    assert!(fake.script.lock().unwrap().packages.iter().filter(|p| p.id.starts_with("orfao") || p.id.starts_with("git")).all(|p| p.info == 2));
    only_trusted_and_simulated_first(&fake);
}
