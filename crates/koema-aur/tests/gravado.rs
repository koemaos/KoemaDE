//! "Aceita" is what was installed: a recipe only accepted, or whose build failed or was refused, is
//! never an update; an older record counts only for a name no repository has (by what pacman says,
//! here a script of the test's own). One test, because it sets the environment of the process.
mod common;

use std::os::unix::fs::PermissionsExt;

use common::*;
use koema_aur::{Installed, UpdateKind};
use serde_json::json;

fn make(name: &str) -> koema_aur::Recipe {
    recipe(name, &[("PKGBUILD", &format!("pkgname={name}\npkgver=1\npkgrel=1\n")), (".SRCINFO", &srcinfo(name, "1-1", ""))])
}

fn pkg(name: &str, version: &str) -> serde_json::Value {
    json!({"Name": name, "PackageBase": name, "Version": version, "NumVotes": 5, "Popularity": 1.0, "Maintainer": "m", "OutOfDate": null,
        "FirstSubmitted": 1, "LastModified": 2})
}

fn inst(name: &str) -> Installed {
    Installed { name: name.into(), version: "1-1".into() }
}

#[test]
fn only_what_was_installed_is_an_update() {
    let (server, dir) = (Server::start(), scratch("gravado"));
    let fake = dir.join("pacman");
    std::fs::write(&fake, "#!/bin/sh\n[ \"$3\" = bash ]\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: the only test of this process, set before anything runs
    unsafe { std::env::set_var("KOEMA_PACMAN", &fake) };
    let aur = aur(&server, &dir);
    let none = |_: &str| false;

    // the click records the recipe, but nothing was installed: not an update, not the AUR's
    for name in ["bash", "clicked", "mine"] {
        aur.accept(&make(name), None, 1).unwrap();
    }
    assert!(aur.built_here(&none).unwrap().is_empty());
    let installed = [inst("bash"), inst("clicked"), inst("mine")];
    assert!(aur.updates(&installed, &cancel()).unwrap().is_empty());

    // installed: it is, and it stays when the person accepts a newer recipe that then fails
    aur.mark_installed("mine").unwrap();
    aur.accept(&make("mine"), None, 2).unwrap();
    let bases: Vec<_> = aur.built_here(&none).unwrap().into_iter().map(|r| r.base).collect();
    assert_eq!(bases, ["mine"]);
    aur.mark_installed("nothing-accepted").unwrap();

    // records from before: the name a repository has is the system's, the other is the AUR's
    for name in ["bash", "foreign"] {
        aur.accept(&make(name), None, 1).unwrap();
        let path = dir.join("data/koema/aur").join(name).join("record.json");
        let mut record: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        record.as_object_mut().unwrap().remove("installed");
        std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
    }
    let by_pacman = koema_aur::updates::in_repositories;
    assert!(by_pacman("bash") && !by_pacman("foreign"));
    let bases: Vec<_> = aur.built_here(&by_pacman).unwrap().into_iter().map(|r| r.base).collect();
    assert_eq!(bases, ["foreign", "mine"]);
    server.set(
        "/rpc/v5/info?arg%5B%5D=foreign&arg%5B%5D=mine",
        Resp::json(json!({"version": 5, "type": "multiinfo", "results": [pkg("foreign", "2-1"), pkg("mine", "1-1")]})),
    );
    let installed = [inst("bash"), inst("foreign"), inst("mine")];
    let kinds: Vec<_> = aur.updates(&installed, &cancel()).unwrap().iter().map(|u| (u.name.clone(), u.kind)).collect();
    assert_eq!(kinds, [("foreign".to_string(), UpdateKind::Newer)]);
}
