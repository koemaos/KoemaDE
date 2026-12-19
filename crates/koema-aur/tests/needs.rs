//! Dependencies and updates.
mod common;

use common::*;
use koema_aur::{
    Installed,
    deps::{ANY_VERSION, Where},
    updates::UpdateKind,
};
use serde_json::json;

fn aur_pkg(name: &str, base: &str, version: &str) -> serde_json::Value {
    json!({"Name": name, "PackageBase": base, "Version": version, "NumVotes": 5, "Popularity": 1.0, "Maintainer": "m", "OutOfDate": null,
        "FirstSubmitted": 1, "LastModified": 2})
}

fn info_route(server: &Server, name: &str, found: Vec<serde_json::Value>) {
    server.set(&format!("/rpc/v5/info?arg%5B%5D={name}"), Resp::json(json!({"version": 5, "type": "multiinfo", "results": found})));
}

fn provides_route(server: &Server, name: &str, found: Vec<serde_json::Value>) {
    server.set(&format!("/rpc/v5/search/{name}?by=provides"), Resp::json(json!({"version": 5, "type": "search", "results": found})));
}

fn root(extra: &str) -> koema_aur::Recipe {
    recipe("app", &[("PKGBUILD", "pkgname=app\npkgver=1\npkgrel=1\n"), (".SRCINFO", &srcinfo("app", "1-1", extra))])
}

fn inst(name: &str, version: &str) -> Installed {
    Installed { name: name.into(), version: version.into() }
}

#[test]
fn repo_aur_missing_and_the_questions() {
    let (server, dir) = (Server::start(), scratch("needs-basic"));
    let aur = aur(&server, &dir);
    let r = root("\tdepends = glibc>=2.30\n\tdepends = glibc-old>=99\n\tdepends = zlib\n\tdepends = libfoo\n\tdepends = sound\n\tdepends = ghost\n\tmakedepends = cmake\n");
    // the provider names a repository has
    let repo = |name: &str| -> Vec<String> {
        match name {
            "zlib" => vec!["zlib".into()],
            "cmake" => vec!["cmake".into()],
            "sound" => vec!["pipewire-pulse".into(), "pulseaudio".into()],
            "glibc-old" => vec![],
            _ => vec![],
        }
    };
    info_route(&server, "libfoo", vec![aur_pkg("libfoo", "libfoo", "1-1")]);
    info_route(&server, "ghost", vec![]);
    provides_route(&server, "ghost", vec![]);
    info_route(&server, "glibc-old", vec![]);
    provides_route(&server, "glibc-old", vec![]);
    let installed = [inst("glibc", "2.40-1")];
    let n = aur.dependencies(&r, &installed, &repo, &[], &cancel()).unwrap();
    assert_eq!(n.repo, ["cmake", "zlib", "pipewire-pulse"]);
    assert_eq!(n.aur.len(), 1);
    assert_eq!((n.aur[0].base.as_str(), n.aur[0].accepted), ("libfoo", false));
    assert_eq!(n.missing.len(), 2, "{:?}", n.missing);
    // several repository providers: the first, as given, and the pick is recorded
    assert_eq!(n.choices.len(), 1);
    assert_eq!((n.choices[0].need.as_str(), n.choices[0].picked.as_str()), ("sound", "pipewire-pulse"));
    assert_eq!(n.choices[0].options.len(), 2);
    assert!(n.choices[0].options.iter().all(|c| c.from == Where::Repo));
    assert!(n.repo.contains(&"pipewire-pulse".to_string()) && !n.repo.contains(&"pulseaudio".to_string()));
    // answered: the answer wins
    let n = aur.dependencies(&r, &installed, &repo, &[("sound", "pulseaudio")], &cancel()).unwrap();
    assert_eq!(n.choices[0].picked, "pulseaudio");
    assert!(n.repo.contains(&"pulseaudio".to_string()) && !n.repo.contains(&"pipewire-pulse".to_string()));
}

#[test]
fn an_aur_dependency_walks_through_what_was_accepted_and_cycles_stop() {
    let (server, dir) = (Server::start(), scratch("needs-aur"));
    let aur = aur(&server, &dir);
    let none = |_: &str| -> Vec<String> { vec![] };
    // libfoo (accepted) needs libbar (accepted) which needs libfoo again; libbar also needs libbaz (not accepted)
    let foo = recipe("libfoo", &[("PKGBUILD", "pkgname=libfoo\npkgver=1\npkgrel=1\n"), (".SRCINFO", &srcinfo("libfoo", "1-1", "\tdepends = libbar\n"))]);
    let bar = recipe("libbar", &[("PKGBUILD", "pkgname=libbar\npkgver=1\npkgrel=1\n"), (".SRCINFO", &srcinfo("libbar", "1-1", "\tdepends = libfoo\n\tdepends = libbaz\n"))]);
    aur.accept(&foo, None, 1).unwrap();
    aur.accept(&bar, None, 1).unwrap();
    for (n, b) in [("libfoo", "libfoo"), ("libbar", "libbar"), ("libbaz", "libbaz")] {
        info_route(&server, n, vec![aur_pkg(n, b, "1-1")]);
    }
    let r = root("\tdepends = libfoo\n");
    let n = aur.dependencies(&r, &[], &none, &[], &cancel()).unwrap();
    let order: Vec<_> = n.aur.iter().map(|a| (a.base.as_str(), a.accepted)).collect();
    // what is needed first comes first
    assert_eq!(order, [("libbaz", false), ("libbar", true), ("libfoo", true)]);
    assert_eq!(n.cycles, vec![vec!["libfoo".to_string(), "libbar".to_string()]]);
    assert!(!n.truncated);
}

fn aur_voted(name: &str, votes: u32, popularity: f64, out_of_date: bool) -> serde_json::Value {
    let mut p = aur_pkg(name, name, "1-1");
    p["NumVotes"] = json!(votes);
    p["Popularity"] = json!(popularity);
    p["OutOfDate"] = if out_of_date { json!(5) } else { json!(null) };
    p
}

fn picked_among(found: Vec<serde_json::Value>, answers: &[(&str, &str)]) -> (String, Vec<String>, String) {
    let (server, dir) = (Server::start(), scratch("needs-pick"));
    let aur = aur(&server, &dir);
    let none = |_: &str| -> Vec<String> { vec![] };
    info_route(&server, "java-runtime", vec![]);
    provides_route(&server, "java-runtime", found);
    let n = aur.dependencies(&root("\tdepends = java-runtime\n"), &[], &none, answers, &cancel()).unwrap();
    let c = &n.choices[0];
    (c.picked.clone(), c.options.iter().map(|o| o.name.clone()).collect(), n.aur[0].name.clone())
}

#[test]
fn several_aur_providers_are_picked_by_votes_skipping_those_out_of_date_and_the_pick_is_recorded() {
    let (server, dir) = (Server::start(), scratch("needs-provider"));
    let aur = aur(&server, &dir);
    let none = |_: &str| -> Vec<String> { vec![] };
    info_route(&server, "java-runtime", vec![]);
    provides_route(&server, "java-runtime", vec![aur_voted("jre-a", 3, 1.0, false), aur_voted("jre-b", 90, 1.0, true), aur_voted("jre-c", 20, 1.0, false)]);
    let r = root("\tdepends = java-runtime\n");
    let n = aur.dependencies(&r, &[], &none, &[], &cancel()).unwrap();
    // a pick, not a stop: it is an AUR need like any other
    assert_eq!((n.aur[0].name.as_str(), n.aur[0].accepted), ("jre-c", false));
    let c = &n.choices[0];
    assert_eq!((c.need.as_str(), c.picked.as_str()), ("java-runtime", "jre-c"));
    // the options: the rule's order, each with where it comes from
    assert_eq!(c.options.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["jre-c", "jre-a", "jre-b"]);
    assert!(matches!(&c.options[2].from, Where::Aur { base, votes: 90, out_of_date: true } if base == "jre-b"));
    assert!(matches!(&c.options[0].from, Where::Aur { votes: 20, out_of_date: false, .. }));
    // an answer wins, even over an out-of-date one
    let n = aur.dependencies(&r, &[], &none, &[("java-runtime", "jre-b")], &cancel()).unwrap();
    assert_eq!((n.aur[0].base.as_str(), n.choices[0].picked.as_str()), ("jre-b", "jre-b"));
}

#[test]
fn the_aur_pick_breaks_ties_by_popularity_then_name_and_when_all_are_out_of_date_takes_the_most_voted() {
    let tie = picked_among(vec![aur_voted("jre-b", 5, 1.0, false), aur_voted("jre-a", 5, 2.0, false), aur_voted("jre-c", 5, 2.0, false)], &[]);
    assert_eq!((tie.0.as_str(), tie.2.as_str()), ("jre-a", "jre-a"));
    assert_eq!(tie.1, ["jre-a", "jre-c", "jre-b"]);
    let all = picked_among(vec![aur_voted("jre-a", 3, 9.0, true), aur_voted("jre-b", 40, 1.0, true)], &[]);
    assert_eq!(all.0, "jre-b");
    // an answer that is not among the options is ignored: the rule decides
    let stale = picked_among(vec![aur_voted("jre-a", 3, 9.0, false), aur_voted("jre-b", 40, 1.0, false)], &[("java-runtime", "gone")]);
    assert_eq!(stale.0, "jre-b");
}

#[test]
fn a_name_only_a_provides_answers_is_satisfied_by_an_installed_provider_and_repository_providers_come_in_order_with_no_aur_search() {
    let (server, dir) = (Server::start(), scratch("needs-provides"));
    // no route is set: any search of the AUR fails the walk
    let aur = aur(&server, &dir);
    let r = root("\tdepends = sh\n\tdepends = java-runtime>=11\n\tdepends = libgl\n");
    // `repo` is asked with the dependency as written
    let repo = |dep: &str| -> Vec<String> {
        match koema_aur::recipe::dep_name(dep) {
            "java-runtime" => vec!["jre-z".into(), "jre-a".into()],
            "libgl" => vec!["mesa".into()],
            _ => vec![],
        }
    };
    // `sh` is provided by an installed package, version not known: satisfied; with a version
    // constraint the same kind of provider is not enough (the safe side), and the repositories answer
    let installed = [inst("sh", ""), inst("java-runtime", "")];
    let n = aur.dependencies(&r, &installed, &repo, &[], &cancel()).unwrap();
    assert_eq!(n.repo, ["jre-z", "mesa"]);
    assert_eq!((n.choices.len(), n.choices[0].picked.as_str()), (1, "jre-z"));
    assert!(n.missing.is_empty() && n.aur.is_empty());
    // a provider that states its version is compared as any other
    let n = aur.dependencies(&r, &[inst("sh", ""), inst("java-runtime", "17"), inst("libgl", "")], &repo, &[], &cancel()).unwrap();
    assert!(n.repo.is_empty() && n.choices.is_empty());
    // pacman itself said the installed packages satisfy the need as written, whatever its constraint
    let n = aur.dependencies(&r, &[inst("sh", ANY_VERSION), inst("java-runtime", ANY_VERSION), inst("libgl", ANY_VERSION)], &repo, &[], &cancel()).unwrap();
    assert!(n.repo.is_empty() && n.choices.is_empty() && n.missing.is_empty());
}

#[test]
fn depth_and_count_are_bounded() {
    let (server, dir) = (Server::start(), scratch("needs-bounds"));
    let aur = aur(&server, &dir);
    let none = |_: &str| -> Vec<String> { vec![] };
    // a chain of accepted recipes longer than the depth bound
    for i in 0..12 {
        let name = format!("chain{i}");
        let dep = format!("\tdepends = chain{}\n", i + 1);
        let rc = recipe(&name, &[("PKGBUILD", &format!("pkgname={name}\npkgver=1\npkgrel=1\n")), (".SRCINFO", &srcinfo(&name, "1-1", &dep))]);
        aur.accept(&rc, None, 1).unwrap();
        info_route(&server, &name, vec![aur_pkg(&name, &name, "1-1")]);
    }
    let n = aur.dependencies(&root("\tdepends = chain0\n"), &[], &none, &[], &cancel()).unwrap();
    assert!(n.truncated);
    assert!(n.aur.len() <= koema_aur::deps::MAX_DEPTH);
}

#[test]
fn updates_by_vercmp_and_vcs_is_not_known() {
    let (server, dir) = (Server::start(), scratch("needs-updates"));
    let aur = aur(&server, &dir);
    for name in ["toy", "toy-git", "gone", "same", "removed-from-the-machine"] {
        aur.accept(&recipe(name, &[("PKGBUILD", &format!("pkgname={name}\npkgver=1\npkgrel=1\n")), (".SRCINFO", &srcinfo(name, "1-1", ""))]), None, 1).unwrap();
        aur.mark_installed(name).unwrap();
    }
    let installed = [inst("toy", "1.0-1"), inst("toy-git", "r5-1"), inst("gone", "1-1"), inst("same", "2-1"), inst("unrelated", "1-1")];
    server.set(
        "/rpc/v5/info?arg%5B%5D=gone&arg%5B%5D=same&arg%5B%5D=toy",
        Resp::json(json!({"version": 5, "type": "multiinfo", "results": [aur_pkg("toy", "toy", "1.0-2"), aur_pkg("same", "same", "2-1")]})),
    );
    let u = aur.updates(&installed, &cancel()).unwrap();
    let kinds: Vec<_> = u.iter().map(|u| (u.name.as_str(), u.kind)).collect();
    assert_eq!(kinds, [("gone", UpdateKind::Gone), ("toy", UpdateKind::Newer), ("toy-git", UpdateKind::NotKnown)]);
    assert_eq!(u.iter().find(|u| u.name == "toy").unwrap().available, "1.0-2");
    // the host of the VCS package was never asked, and the AUR was asked once
    assert_eq!(server.hits().len(), 1);
    assert!(koema_aur::updates::vercmp("1.0-1", "1.0-2").unwrap().is_lt());
    assert!(koema_aur::updates::vercmp("--help", "1").is_err());
}
