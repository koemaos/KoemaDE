//! The plan of the files an AUR build made, before the root helper is asked to install them: what
//! `pacman -U --print` says (a fake one, which prints what a test tells it), the updates PackageKit
//! says wait (the fake one on a private bus), judged. It goes on only for exactly our files, each in
//! the file's version, and hands the helper the hash and the path of each, after one more look.
//! Never the machine's PackageKit nor pacman: the files are made up in the test's own folder.

#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_packagekit/mod.rs"]
mod private_packagekit;

use std::{os::unix::fs::PermissionsExt, path::{Path, PathBuf}, rc::Rc};

use koema_aur::BuiltFile;
use koema_loja::{
    install::{Change, Protection, Refusal},
    packagekit::Client,
};
use private_packagekit::{Package, Packagekit};

fn in_a_loop<T>(future: impl std::future::Future<Output = T>) -> T {
    let context = glib::MainContext::new();
    context.with_thread_default(|| context.block_on(future)).unwrap()
}

fn start(name: &str) -> (private_bus::Bus, Rc<Packagekit>) {
    let bus = private_bus::Bus::start(name);
    let fake = Packagekit::start(&bus.address, vec![]);
    fake.script.lock().unwrap().packages = vec![Package::listed("git", "1-1", 30_000_000, true), Package::listed("meu-antigo", "1-1", 1_000, true)];
    (bus, Rc::new(fake))
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("aur-files").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A package file as the build would hand it: in its own folder, with the sum it has.
fn built(dir: &Path, name: &str) -> BuiltFile {
    let file = format!("{name}-1-1-any.pkg.tar.xz");
    let path = dir.join(&file);
    std::fs::write(&path, format!("pretend this is {name}")).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    BuiltFile {
        sha256: koema_aur::recipe::sha256(&bytes),
        size: bytes.len() as u64,
        path,
        name: name.into(),
        version: "1-1".into(),
        arch: "any".into(),
        depends: vec![],
        conflicts: vec![],
        replaces: vec![],
        provides: vec![],
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| (*n).to_owned()).collect()
}

fn may_go() -> Protection {
    Protection::of(["glibc".to_owned()])
}

fn not_installed(_: &str) -> bool {
    false
}

/// A fake `pacman` in the test's folder: it keeps its arguments and prints the plan the test wrote,
/// or says the words of a failure, with the exit code the test wrote.
fn pacman(dir: &Path, plan: &str, exit: i32, said: &str) -> PathBuf {
    let program = dir.join("pacman");
    std::fs::write(dir.join("plan"), plan).unwrap();
    std::fs::write(dir.join("said"), said).unwrap();
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{d}/args'\ncat '{d}/plan'\ncat '{d}/said' >&2\nexit {exit}\n", d = dir.display());
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

fn ran(dir: &Path) -> bool {
    dir.join("args").exists()
}

fn nothing_installed(fake: &Packagekit) -> bool {
    fake.asked().iter().all(|call| call.method != "InstallFiles" && call.method != "InstallPackages" && call.method != "RemovePackages")
}

#[test]
fn exactly_our_file_is_approved_and_the_helper_gets_its_hash_and_path() {
    let (bus, fake) = start("aur-files-go");
    let dir = folder("go");
    let file = built(&dir, "toy");
    let program = pacman(&dir, "toy 1-1\n", 0, "");
    let pairs = in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let approved = client.simulate_files_of(std::slice::from_ref(&file), &names(&["toy"]), &not_installed, &may_go(), &program).await.unwrap().unwrap();
        assert_eq!(approved.names(), ["toy"]);
        approved.pairs().await.unwrap()
    });
    assert_eq!(pairs, [(file.sha256.clone(), file.path.clone())]);
    // the plan is asked as the plain program does, with nothing else on the line but the file
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert_eq!(args.lines().collect::<Vec<_>>(), ["-U", "--noconfirm", "--print", "--print-format", "%n %v", "--", &file.path.display().to_string()]);
    // PackageKit was asked for the updates only: it installed and removed nothing
    assert!(nothing_installed(&fake));
}

#[test]
fn a_plan_that_is_not_exactly_the_files_is_refused() {
    // (what pacman prints, what the system has waiting, what it says)
    type Case = (&'static str, &'static str, Option<(&'static str, &'static str)>, Refusal);
    let cases: [Case; 6] = [
        ("installs", "toy 1-1\nlibfoo 1-1\n", None, Refusal::More(vec![("libfoo".into(), Change::Install)])),
        ("update that waits", "toy 1-1\ngit 2-1\n", Some(("git", "2-1")), Refusal::More(vec![("git".into(), Change::Update)])),
        ("installed, not waiting", "toy 1-1\nmeu-antigo 2-1\n", None, Refusal::More(vec![("meu-antigo".into(), Change::Other)])),
        ("another version", "toy 9-9\n", None, Refusal::Other("toy".into())),
        ("twice", "toy 1-1\ntoy 1-1\n", None, Refusal::Other("toy".into())),
        ("nothing", "", None, Refusal::Missing("toy".into())),
    ];
    for (what, printed, waiting, expected) in cases {
        let (bus, fake) = start(&format!("aur-files-more-{what}").replace(' ', "-").replace(',', ""));
        let dir = folder(&format!("more-{}", what.replace(' ', "-").replace(',', "")));
        let file = built(&dir, "toy");
        let program = pacman(&dir, printed, 0, "");
        if let Some((name, version)) = waiting {
            fake.script.lock().unwrap().updates = vec![Package::new(name, version, None)];
        }
        let refusal = in_a_loop(async {
            let client = Client::new(Some(bus.connect()));
            let have = |name: &str| name == "git" || name == "meu-antigo";
            client.simulate_files_of(std::slice::from_ref(&file), &names(&["toy"]), &have, &may_go(), &program).await.unwrap().unwrap_err()
        });
        assert_eq!(refusal, expected, "{what}");
        assert!(nothing_installed(&fake), "{what}");
    }
}

#[test]
fn a_plan_pacman_cannot_make_is_refused_in_its_cleaned_words() {
    let (bus, _fake) = start("aur-files-cannot");
    let dir = folder("cannot");
    let file = built(&dir, "toy");
    let program = pacman(&dir, "", 1, "\n  error: \u{1b}[31mfailed\u{1b}[0m to prepare transaction (could not satisfy dependencies)\nsecond line\n");
    let refusal = in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        client.simulate_files_of(&[file], &names(&["toy"]), &not_installed, &may_go(), &program).await.unwrap().unwrap_err()
    });
    assert_eq!(refusal, Refusal::Cannot("  error: [31mfailed[0m to prepare transaction (could not satisfy dependencies)".into()));
    assert!(refusal.text().contains("could not satisfy dependencies") && refusal.text().contains("O pacote não foi instalado."));
}

#[test]
fn updates_that_wait_do_not_stop_a_plan_that_is_exactly_the_file() {
    // decided: the wait is for an update the plan itself would pull in, not for every update
    let (bus, fake) = start("aur-files-updates");
    fake.script.lock().unwrap().updates = vec![Package::new("a", "2", None)];
    let dir = folder("updates");
    let file = built(&dir, "toy");
    let program = pacman(&dir, "toy 1-1\n", 0, "");
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        client.simulate_files_of(&[file], &names(&["toy"]), &not_installed, &may_go(), &program).await.unwrap().unwrap();
    });
    assert!(Refusal::More(vec![("a".into(), Change::Update)]).text().contains("Painel de Configurações"));
}

#[test]
fn a_file_that_changes_after_the_plan_is_never_handed_to_the_helper() {
    let (bus, _fake) = start("aur-files-changes");
    let dir = folder("changes");
    let file = built(&dir, "toy");
    let program = pacman(&dir, "toy 1-1\n", 0, "");
    let result = in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let approved = client.simulate_files_of(std::slice::from_ref(&file), &names(&["toy"]), &not_installed, &may_go(), &program).await.unwrap().unwrap();
        // the same size, another content
        std::fs::write(&file.path, "pretend this is tox").unwrap();
        approved.pairs().await
    });
    assert_eq!(result.unwrap_err(), Refusal::Changed("toy".into()));
}

#[test]
fn a_file_that_is_not_what_the_build_gave_is_refused_before_pacman_is_asked() {
    let (bus, _fake) = start("aur-files-wrong");
    let dir = folder("wrong");
    let program = pacman(&dir, "toy 1-1\nsecond 1-1\n", 0, "");
    let good = built(&dir, "toy");
    let other = folder("elsewhere");
    let mut bad: Vec<(&str, BuiltFile)> = Vec::new();
    // another sum, another size, a link instead of a file, named for another package, in another folder
    let mut sum = good.clone();
    sum.sha256 = "0".repeat(64);
    bad.push(("sum", sum));
    let mut size = good.clone();
    size.size += 1;
    bad.push(("size", size));
    let mut named = good.clone();
    named.version = "9-9".into();
    bad.push(("name", named));
    let link = built(&dir, "ln");
    std::fs::remove_file(&link.path).unwrap();
    std::os::unix::fs::symlink(&good.path, &link.path).unwrap();
    bad.push(("link", link));
    let mut moved = good.clone();
    moved.path = other.join(good.path.file_name().unwrap());
    std::fs::write(&moved.path, "pretend this is toy").unwrap();
    bad.push(("folder", moved));
    for (what, file) in bad {
        let name = file.name.clone();
        let two = [file, built(&dir, "second")];
        let refusal = in_a_loop(async {
            let client = Client::new(Some(bus.connect()));
            client.simulate_files_of(&two, &names(&[&name, "second"]), &not_installed, &may_go(), &program).await.unwrap().unwrap_err()
        });
        // `folder` is the one the first file is in: the second then is the odd one
        assert!(matches!(refusal, Refusal::Changed(_)), "{what}: {refusal:?}");
    }
    assert!(!ran(&dir));
}

#[test]
fn a_name_the_build_did_not_make_a_protected_name_and_a_conflict_are_refused_before_pacman_is_asked() {
    let (bus, fake) = start("aur-files-names");
    let dir = folder("names");
    let file = built(&dir, "toy");
    let program = pacman(&dir, "toy 1-1\n", 0, "");
    let mut conflicting = file.clone();
    conflicting.conflicts = vec!["meu-antigo<2".into()];
    in_a_loop(async {
        let client = Client::new(Some(bus.connect()));
        let missing = client.simulate_files_of(std::slice::from_ref(&file), &names(&["toy", "other"]), &not_installed, &may_go(), &program).await.unwrap();
        assert_eq!(missing.unwrap_err(), Refusal::Missing("other".into()));
        let protected = Protection::of(["toy".to_owned()]);
        let refused = client.simulate_files_of(std::slice::from_ref(&file), &names(&["toy"]), &not_installed, &protected, &program).await.unwrap();
        assert_eq!(refused.unwrap_err(), Refusal::Protected("toy".into()));
        let unknown = client.simulate_files_of(&[file], &names(&["toy"]), &not_installed, &Protection::default(), &program).await.unwrap();
        assert_eq!(unknown.unwrap_err(), Refusal::Unknown);
        let theirs = client.simulate_files_of(&[conflicting], &names(&["toy"]), &|name| name == "meu-antigo", &may_go(), &program).await.unwrap();
        assert!(matches!(theirs.unwrap_err(), Refusal::Conflict { system: false, .. }));
    });
    assert!(!ran(&dir) && nothing_installed(&fake));
}
