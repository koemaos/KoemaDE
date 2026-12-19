//! What the Loja asks of pacman for a dependency: a fake runner and small sync databases the test writes.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use koema_loja::pacman::{Pacman, Runner};

/// A pacman that knows `installed` (name, version), the provide names `picks` gives pacman's own
/// answer for, and the repositories `repos`; it logs every call.
struct Fake {
    installed: Vec<(&'static str, &'static str)>,
    picks: Vec<(&'static str, &'static str)>,
    repos: &'static str,
    log: Mutex<Vec<String>>,
}

fn name_of(dep: &str) -> &str {
    dep.split(['<', '>', '=']).next().unwrap()
}

impl Runner for Fake {
    fn run(&self, program: &str, args: &[&str]) -> Option<(i32, String)> {
        self.log.lock().unwrap().push(format!("{program} {}", args.join(" ")));
        match (program, args[0]) {
            ("pacman-conf", "--repo-list") => Some((0, self.repos.to_owned())),
            ("pacman", "-T") => {
                let deps = args[1..].iter().filter(|a| **a != "--");
                let missing: Vec<&str> = deps
                    .filter(|dep| {
                        !self.installed.iter().any(|(name, version)| {
                            // the constraint is only `>=`, `=` or none in these tests
                            *name == name_of(dep) && dep.split_once(">=").is_none_or(|(_, want)| version >= &want)
                        })
                    })
                    .copied()
                    .collect();
                Some((if missing.is_empty() { 0 } else { 127 }, missing.iter().map(|m| format!("{m}\n")).collect()))
            }
            ("pacman", "-Sp") => {
                let dep = args.last().unwrap();
                match self.picks.iter().find(|(name, _)| *name == name_of(dep)) {
                    Some((_, pick)) => Some((0, format!("{pick}\n"))),
                    None => Some((1, String::new())),
                }
            }
            _ => None,
        }
    }
}

/// A sync folder with a gzipped tar per repository: `(repository, [(package, version, provides)])`.
fn sync(name: &str, repos: &[(&str, &[(&str, &str, &[&str])])]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("sync-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (repo, packages) in repos {
        let stage = dir.join(format!("stage-{repo}"));
        for (package, version, provides) in *packages {
            std::fs::create_dir_all(stage.join(format!("{package}-{version}"))).unwrap();
            let desc = format!("%NAME%\n{package}\n\n%VERSION%\n{version}\n\n%PROVIDES%\n{}\n\n", provides.join("\n"));
            std::fs::write(stage.join(format!("{package}-{version}/desc")), desc).unwrap();
        }
        let status = std::process::Command::new("tar").args(["--sort=name", "-czf"]).arg(dir.join(format!("{repo}.db"))).arg("-C").arg(&stage).arg(".").status().unwrap();
        assert!(status.success());
    }
    dir
}

fn pacman(fake: Fake, dir: PathBuf) -> (Pacman, Arc<Fake>) {
    let fake = Arc::new(fake);
    (Pacman::new(fake.clone(), dir), fake)
}

fn deps(list: &[&str]) -> Vec<String> {
    list.iter().map(|d| d.to_string()).collect()
}

const JAVA: &[(&str, &str, &[&str])] = &[("jre-a", "1-1", &["java-runtime=21"]), ("jre-b", "1-1", &["java-runtime=27", "java-environment=27"]), ("jdk-c", "1-1", &["java-runtime"])];

#[test]
fn what_the_installed_packages_satisfy_is_asked_of_pacman_with_and_without_a_version() {
    let dir = sync("installed", &[("extra", JAVA)]);
    let fake = Fake { installed: vec![("sh", "5.2"), ("libgl", "1.7")], picks: vec![], repos: "extra\n", log: Mutex::default() };
    let (pacman, fake) = pacman(fake, dir);
    let said = pacman.resolve(&deps(&["sh", "libgl>=1.7", "libgl>=2.0"]));
    assert!(said.satisfied.contains("sh") && said.satisfied.contains("libgl>=1.7"), "{said:?}");
    assert!(!said.satisfied.contains("libgl>=2.0") && said.providers["libgl>=2.0"].is_empty(), "{said:?}");
    // one question for all of them, the dependencies after `--`
    assert_eq!(fake.log.lock().unwrap()[0], "pacman -T -- sh libgl>=1.7 libgl>=2.0");
}

#[test]
fn repository_providers_come_in_the_order_of_the_repositories_with_pacmans_pick_first() {
    let first: &[(&str, &str, &[&str])] = &[("jre-z", "1-1", &["java-runtime=17"])];
    let dir = sync("order", &[("koemaos", first), ("extra", JAVA)]);
    let fake = Fake { installed: vec![], picks: vec![("java-runtime", "jre-z")], repos: "koemaos\nextra\n", log: Mutex::default() };
    let (pacman, fake) = pacman(fake, dir);
    let said = pacman.resolve(&deps(&["java-runtime"]));
    assert_eq!(said.providers["java-runtime"], ["jre-z", "jdk-c", "jre-a", "jre-b"]);
    let log = fake.log.lock().unwrap().join("\n");
    assert!(log.contains("pacman-conf --repo-list") && log.contains("pacman -Sp -dd --noconfirm --print-format %n -- java-runtime"), "{log}");
}

#[test]
fn when_pacman_and_the_list_disagree_pacmans_answer_wins_and_the_rest_follow() {
    let dir = sync("disagree", &[("extra", JAVA)]);
    // pacman takes jdk-c, which the databases list last; and a pick no database lists is still first
    let fake = Fake { installed: vec![], picks: vec![("java-runtime", "jdk-c"), ("java-environment", "jdk-x")], repos: "extra\n", log: Mutex::default() };
    let (pacman, _) = pacman(fake, dir);
    let said = pacman.resolve(&deps(&["java-runtime", "java-environment"]));
    assert_eq!(said.providers["java-runtime"], ["jdk-c", "jre-a", "jre-b"]);
    assert_eq!(said.providers["java-environment"], ["jdk-x", "jre-b"]);
}

#[test]
fn a_version_constraint_keeps_only_the_providers_whose_provided_version_satisfies_it() {
    let dir = sync("version", &[("extra", JAVA)]);
    let fake = Fake { installed: vec![], picks: vec![], repos: "extra\n", log: Mutex::default() };
    let (pacman, _) = pacman(fake, dir);
    // jre-a provides 21, jre-b 27, jdk-c states no version (pacman: it does not satisfy a constraint)
    let said = pacman.resolve(&deps(&["java-runtime>=25", "java-runtime>=11", "java-runtime"]));
    assert_eq!(said.providers["java-runtime>=25"], ["jre-b"]);
    assert_eq!(said.providers["java-runtime>=11"], ["jre-a", "jre-b"]);
    assert_eq!(said.providers["java-runtime"], ["jdk-c", "jre-a", "jre-b"]);
}

#[test]
fn a_name_nobody_provides_has_no_candidate_and_so_goes_to_the_aur() {
    let dir = sync("nobody", &[("extra", JAVA)]);
    let fake = Fake { installed: vec![], picks: vec![], repos: "extra\n", log: Mutex::default() };
    let (pacman, _) = pacman(fake, dir);
    let said = pacman.resolve(&deps(&["nome-inventado"]));
    assert!(said.satisfied.is_empty() && said.providers["nome-inventado"].is_empty(), "{said:?}");
}

#[test]
fn a_bad_name_is_never_passed_to_pacman() {
    let dir = sync("bad", &[("extra", JAVA)]);
    let fake = Fake { installed: vec![], picks: vec![], repos: "extra\n", log: Mutex::default() };
    let (pacman, fake) = pacman(fake, dir);
    let said = pacman.resolve(&deps(&["--root=/tmp", "-Syu", "a b", "x;rm", "../x", "libfoo>=1;2", "$(id)"]));
    assert!(said.satisfied.is_empty() && said.providers.is_empty(), "{said:?}");
    assert!(fake.log.lock().unwrap().is_empty(), "{:?}", fake.log.lock().unwrap());
}
