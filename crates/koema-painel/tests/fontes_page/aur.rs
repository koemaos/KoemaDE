//! The AUR section of the Atualizações page: the packages built here with a newer recipe, each
//! with "Ver e atualizar" which opens the package in the Loja; the section is outside "Atualizar
//! tudo" and the page's count, fails by itself, asks nothing of the network with the AUR off, and
//! stops when the page is left. The AUR is a server of the test; pacman's database a folder of its
//! own; the Loja a script that notes what it is asked. Nothing is fetched, built or installed.

use super::*;

#[allow(dead_code)]
#[path = "../../../koema-aur/tests/common/mod.rs"]
mod aurcommon;
use aurcommon::{Resp, Server, TOY_PKGBUILD, simple};

const AUR_ON: &str = "[sources]\naur = true\n";
const INFO: &str = "/rpc/v5/info?arg%5B%5D=toyaur";

fn info(version: &str) -> Resp {
    Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [{
        "Name": "toyaur", "PackageBase": "toyaur", "Version": version, "Description": "a made-up package",
        "NumVotes": 1, "Popularity": 1.0, "Maintainer": "someone", "OutOfDate": null,
        "FirstSubmitted": 1_000_000_000, "LastModified": 1_700_000_000, "URLPath": "/x"}]}))
}

/// The package `toyaur` built here and installed at `installed`, the AUR having `listed`; the Loja
/// of this runtime folder is a script that writes what it is asked to `loja-asked`.
fn world(runtime_dir: &Path, server: &Server, installed: &str, listed: &str, toml: &str) {
    server.set(INFO, info(listed));
    // accepted as the Loja does it, in this runtime folder's own data folder
    let aur = aurcommon::aur(server, runtime_dir);
    aur.accept(&simple("toyaur", TOY_PKGBUILD), Some("someone"), 1_700_000_000).unwrap();
    aur.mark_installed("toyaur").unwrap();
    std::fs::create_dir_all(runtime_dir.join(format!("pacman-local/toyaur-{installed}"))).unwrap();
    std::fs::create_dir_all(runtime_dir.join("pacman-local/coreutils-9.0-1")).unwrap();
    std::fs::write(runtime_dir.join("aur-local"), server.host(1)).unwrap();
    let loja = runtime_dir.join("loja");
    std::fs::write(&loja, format!("#!/bin/sh\necho \"$@\" >> \"{}\"\n", runtime_dir.join("loja-asked").display())).unwrap();
    std::fs::set_permissions(&loja, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !toml.is_empty() {
        store_toml(runtime_dir, toml);
    }
}

fn asked(runtime_dir: &Path) -> Vec<String> {
    std::fs::read_to_string(runtime_dir.join("loja-asked")).unwrap_or_default().lines().map(str::to_owned).collect()
}

#[test]
fn a_package_with_a_newer_recipe_is_listed_with_its_versions_and_opens_in_the_loja_outside_the_count() {
    let server = Server::start();
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with("aur-secao", Some(two_updates()), |dir: &Path| world(dir, &server, "1-1", "2-1", AUR_ON));
    let runtime = runtime_of(&config);
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the AUR section", |page| page.says("Atualizações do AUR") && page.says("toyaur"));
    for text in ["1-1 → 2-1", "Há 1 pacote do AUR com versão nova", "Cada pacote do AUR é lido, montado e instalado na Loja: lá você vê o que mudou na receita e decide."] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    // the system's count and the system's button are as they were: the AUR is not in them
    assert!(page.says("2 atualizações · 120 MB") && page.find("button", "Atualizar tudo").is_some_and(|b| b.sensitive), "{}", page.dump());
    assert!(!page.says("Tudo de uma vez"), "no Fonte but the AUR: no \"Atualizar tudo\" of the Fontes: {}", page.dump());
    // only what the AUR's interface says was asked; no recipe was fetched
    assert!(server.hits().iter().all(|hit| hit.contains("/rpc/")), "{:?}", server.hits());
    assert!(asked(&runtime).is_empty());
    seen.click(page.find("button", "Ver e atualizar").unwrap());
    koema_comp.until(&mut painel, &seen, "the Loja asked", |_| !asked(&runtime).is_empty());
    assert_eq!(asked(&runtime), ["--aur toyaur"]);
    assert!(server.hits().iter().all(|hit| hit.contains("/rpc/")), "{:?}", server.hits());
    assert_eq!(painel.ended, None);
}

#[test]
fn a_recipe_only_accepted_is_not_an_update_and_the_aur_is_not_even_asked() {
    let server = Server::start();
    // the click recorded it (and the system has a `toyaur` too), but nothing was ever installed from it
    let (mut koema_comp, mut painel, _config, seen, _fake) = open_updates_with("aur-so-aceita", Some(vec![]), |dir: &Path| {
        world(dir, &server, "1-1", "2-1", AUR_ON);
        let record = dir.join("data/koema/aur/toyaur/record.json");
        let text = std::fs::read_to_string(&record).unwrap().replace("\"installed\": true", "\"installed\": false");
        std::fs::write(record, text).unwrap();
    });
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the system", |page| page.says("O sistema está atualizado"));
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(!page.says("Atualizações do AUR") && !page.says("Ver e atualizar"), "{}", page.dump());
    assert!(server.hits().is_empty(), "{:?}", server.hits());
}

#[test]
fn with_the_aur_off_nothing_is_asked_and_with_nothing_newer_there_is_no_section() {
    let server = Server::start();
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with("aur-desligado", Some(vec![]), |dir: &Path| world(dir, &server, "1-1", "2-1", ""));
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the system", |page| page.says("O sistema está atualizado"));
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert!(server.hits().is_empty(), "{:?}", server.hits());
    // turned on with nothing newer: nothing to say, no section
    server.set(INFO, info("1-1"));
    std::fs::write(config.join("store.toml"), AUR_ON).unwrap();
    koema_comp.until(&mut painel, &seen, "asked", |_| !server.hits().is_empty());
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(!page.says("Atualizações do AUR") && !page.says("Ver e atualizar"), "{}", page.dump());
    // newer now, and the page asked again (it is left and opened again): the section is there, and
    // turning the AUR off takes it away
    server.set(INFO, info("2-1"));
    koema_comp.go(&mut painel, &seen, "rede");
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the section", |page| page.says("Ver e atualizar"));
    std::fs::write(config.join("store.toml"), "").unwrap();
    koema_comp.until(&mut painel, &seen, "gone", |page| !page.says("Atualizações do AUR"));
    assert_eq!(painel.ended, None);
}

#[test]
fn a_package_that_left_the_aur_is_said_in_a_line_and_the_section_has_no_empty_line_above_it() {
    let server = Server::start();
    let (mut koema_comp, mut painel, _config, seen, _fake) = open_updates_with("aur-sumiu", Some(vec![]), |dir: &Path| {
        world(dir, &server, "1-1", "2-1", AUR_ON);
        // the AUR does not know the package any more
        server.set(INFO, Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 0, "results": []})));
    });
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the line", |page| page.says("toyaur não está mais no AUR."));
    // under the heading of the section the first thing is that sentence: no line with a title that is empty
    let nodes = page.nodes();
    let at = nodes.iter().position(|node| node.name == "Atualizações do AUR").expect("the section");
    let first = nodes[at + 1..].iter().find(|node| node.role == "label").expect("a label");
    assert_eq!(first.name, "toyaur não está mais no AUR.", "{}", page.dump());
    assert!(nodes[at + 1..].iter().all(|node| !(node.role == "label" && node.name.is_empty())), "{}", page.dump());
}

#[test]
fn the_aur_failing_is_its_own_section_and_the_flatpak_one_goes_on() {
    let server = Server::start();
    let (mut koema_comp, mut painel, _config, seen, _fake) = open_updates_with("aur-falha", Some(vec![]), |dir: &Path| {
        flatpak_world(&Flatpak::new(dir));
        // the AUR's interface answers 500
        world(dir, &server, "1-1", "2-1", "[sources]\nflatpak = true\naur = true\n");
        server.set(INFO, Resp::status(500));
    });
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "both sections", |page| {
        page.says("Não foi possível procurar atualizações do AUR.") && page.says("2 atualizações · 115 MB")
    });
    assert!(page.says("Atualizações do Flatpak") && page.find("button", "Atualizar o Flatpak").is_some_and(|b| b.sensitive), "{}", page.dump());
    assert!(!page.says("Ver e atualizar"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the AUR section, `fontes-aur-<state>-<look>-<larga|estreita>`: a package
/// with a newer recipe next to a version-control one whose news cannot be known, among the system
/// and Flatpak sections; and the AUR failing. Run with the folder for the PNGs in `KOEMA_PICTURES`:
///
/// `KOEMA_PICTURES=<folder> cargo test -p koema-painel --test with_koema_comp pictures_of_the_aur -- --ignored`
fn pictures_of_the_aur(narrow: bool) {
    let Some(mut camera) = camera::Camera::new() else { return };
    let width = if narrow { "estreita" } else { "larga" };
    for failing in [false, true] {
        let state = if failing { "falha" } else { "versao-nova" };
        let server = Server::start();
        let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with(&format!("fotos-aur-{state}-{width}"), Some(two_updates()), |dir: &Path| {
            flatpak_world(&Flatpak::new(dir));
            world(dir, &server, "1-1", "2-1", "[sources]\nflatpak = true\naur = true\n");
            // a package of a project's own history: its news cannot be known from here
            let aur = aurcommon::aur(&server, dir);
            aur.accept(&simple("toygit-git", &TOY_PKGBUILD.replace("pkgname=toy", "pkgname=toygit-git")), Some("someone"), 1_700_000_000).unwrap();
            aur.mark_installed("toygit-git").unwrap();
            std::fs::create_dir_all(dir.join("pacman-local/toygit-git-r12.abc-1")).unwrap();
            if failing {
                server.set(INFO, Resp::status(500));
            }
        });
        koema_comp.atualizacoes(&mut painel, &seen);
        koema_comp.until(&mut painel, &seen, state, |page| {
            page.says("2 atualizações · 120 MB") && (page.says("Ver e atualizar") || page.says("Não foi possível procurar atualizações do AUR."))
        });
        if narrow {
            koema_comp.narrow(&mut painel);
        }
        shoot_looks(&mut koema_comp, &mut painel, &mut camera, &config, &format!("aur-{state}"), width);
    }
}

/// Not compared: the section of a package that left the AUR, `fontes-aur-sumiu-<look>-larga`.
#[test]
#[ignore]
fn pictures_of_a_package_that_left_the_aur() {
    let Some(mut camera) = camera::Camera::new() else { return };
    let server = Server::start();
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with("fotos-aur-sumiu", Some(vec![]), |dir: &Path| {
        world(dir, &server, "1-1", "2-1", AUR_ON);
        server.set(INFO, Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 0, "results": []})));
    });
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the line", |page| page.says("toyaur não está mais no AUR."));
    shoot_looks(&mut koema_comp, &mut painel, &mut camera, &config, "aur-sumiu", "larga");
}

#[test]
#[ignore]
fn pictures_of_the_aur_wide() {
    pictures_of_the_aur(false);
}

#[test]
#[ignore]
fn pictures_of_the_aur_narrow() {
    pictures_of_the_aur(true);
}

/// An account with a Controle parental has no use of the AUR nor of AppImages: the sections are not
/// there and neither is asked, not even in the moment before the service has answered (the Painel is opened
/// straight on this page here).
#[test]
fn an_account_with_a_controle_parental_has_no_aur_and_no_appimages_section_and_asks_nothing_of_them() {
    use glib::prelude::ToVariant;
    let server = Server::start();
    let (mut kept, mut apps) = (None, None);
    let (mut koema_comp, mut painel, _config, seen) = open_seen("aur-parental", |dir: &Path| {
        world(dir, &server, "1-1", "2-1", "[sources]\naur = true\nappimage = true\n[appimages]\nupdate_in_painel = true\n");
        // an AppImage kept before the limit, with a newer release
        let mine = AppImages::new(dir);
        mine.keep(dir, "Tool", Some("dono/tool"), "v1.0", T1);
        mine.release("dono/tool", "Tool", "v2.0", T2, 3_000_000);
        apps = Some(mine);
        // the system's bus of the test: PackageKit, and the fake AccountsService with this user limited
        let bus = seen::private_bus::Bus::system(dir);
        let packagekit = private_packagekit::Packagekit::start(&bus.address, two_updates());
        let icons = dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let accounts = private_accounts::Accounts::start(&bus.address, own_uid(), "maria", "Maria Souza", false, &icons);
        accounts.enable_parental(own_uid());
        accounts.set_parental_elsewhere(own_uid(), "AllowUserInstallation", false.to_variant());
        // the bus is last: it outlives what is on it
        kept = Some((packagekit, accounts, bus));
    });
    let _ = &kept;
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the system", |page| page.says("2 atualizações · 120 MB"));
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(!page.says("Atualizações do AUR") && !page.says("Ver e atualizar"), "{}", page.dump());
    assert!(!page.says("Atualizações dos AppImages") && !page.says("Tool"), "{}", page.dump());
    assert!(server.hits().is_empty(), "{:?}", server.hits());
    let apps = apps.unwrap().server.hits();
    assert!(apps.is_empty(), "{apps:?}");
    assert_eq!(painel.ended, None);
}
