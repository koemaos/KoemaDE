//! Dependencies and updates.
mod common;

use common::*;
use koema_aur::{
    Installed,
    deps::Where,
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
    assert_eq!(n.repo, ["cmake", "zlib"]);
    assert_eq!(n.aur.len(), 1);
    assert_eq!((n.aur[0].base.as_str(), n.aur[0].accepted), ("libfoo", false));
    assert_eq!(n.missing.len(), 2, "{:?}", n.missing);
    // several repository providers: a question, nothing decided
    assert_eq!(n.choices.len(), 1);
    assert_eq!(n.choices[0].need, "sound");
    assert_eq!(n.choices[0].options.len(), 2);
    assert!(n.choices[0].options.iter().all(|c| c.from == Where::Repo));
    assert!(!n.repo.contains(&"pipewire-pulse".to_string()) && !n.repo.contains(&"pulseaudio".to_string()));
    // answered
    let n = aur.dependencies(&r, &installed, &repo, &[("sound", "pipewire-pulse")], &cancel()).unwrap();
    assert!(n.choices.is_empty() && n.repo.contains(&"pipewire-pulse".to_string()));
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

#[test]
fn a_provider_in_the_aur_is_a_question_when_there_are_several() {
    let (server, dir) = (Server::start(), scratch("needs-provider"));
    let aur = aur(&server, &dir);
    let none = |_: &str| -> Vec<String> { vec![] };
    info_route(&server, "java-runtime", vec![]);
    provides_route(&server, "java-runtime", vec![aur_pkg("jre-a", "jre-a", "1-1"), aur_pkg("jre-b", "jre-b", "1-1")]);
    let r = root("\tdepends = java-runtime\n");
    let n = aur.dependencies(&r, &[], &none, &[], &cancel()).unwrap();
    assert!(n.aur.is_empty());
    assert_eq!(n.choices[0].options.len(), 2);
    assert!(matches!(&n.choices[0].options[0].from, Where::Aur { base } if base == "jre-a"));
    let n = aur.dependencies(&r, &[], &none, &[("java-runtime", "jre-b")], &cancel()).unwrap();
    assert_eq!(n.aur[0].base, "jre-b");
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
