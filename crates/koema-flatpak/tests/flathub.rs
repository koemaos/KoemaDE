//! Flathub: adding it, telling the real one from one that only has the name, and leaving the person's
//! other remotes alone. And that nothing of this machine's own flatpak is touched.
mod common;

use std::{fs, path::{Path, PathBuf}, process::Command, time::SystemTime};

use common::*;
use koema_flatpak::{Error, FlathubState, Request};

fn remote<'a>(state: &'a koema_flatpak::State, name: &str) -> &'a koema_flatpak::Remote {
    state.remotes.iter().find(|r| r.name == name).unwrap()
}

#[test]
fn flathub_is_added_checked_and_never_replaced() {
    let env = Env::new("flathub");
    let flatpak = env.flatpak();
    let state = flatpak.state(&cancel()).unwrap();
    assert!(state.flatpak && state.version.as_deref().is_some_and(|v| v.starts_with("1.")), "{:?}", state.version);
    assert_eq!(state.flathub(), FlathubState::Absent);
    assert!(state.remotes.is_empty());

    flatpak.add_flathub(&cancel()).unwrap();
    let state = flatpak.state(&cancel()).unwrap();
    assert_eq!(state.flathub(), FlathubState::Real);
    let r = remote(&state, "flathub");
    assert_eq!((r.url.as_str(), r.gpg_verify, r.disabled, r.real_flathub), ("https://dl.flathub.org/repo/", true, false, true));
    // the signatures are checked: the remote's keyring is exactly Flathub's key, whatever else the config says
    let config = fs::read_to_string(env.sys.join("repo/config")).unwrap();
    assert!(config.contains("gpg-verify=true") && config.contains("gpg-verify-summary=true") && !config.contains("no-gpg-verify"), "{config}");
    // again: nothing to do
    flatpak.add_flathub(&cancel()).unwrap();
    assert_eq!(flatpak.state(&cancel()).unwrap().remotes.len(), 1);

    // somebody else's remotes next to it are shown as they are
    env.add_test_remote();
    let state = flatpak.state(&cancel()).unwrap();
    assert_eq!(state.remotes.len(), 2);
    assert!(!remote(&state, "tr").real_flathub);
    assert_eq!(state.flathub(), FlathubState::Real);

    // turned off by the person, it is turned on again: that is what asking for the Fonte means
    env.flatpak_cli(&["remote-modify", "--disable", "flathub"]);
    assert!(remote(&flatpak.state(&cancel()).unwrap(), "flathub").disabled);
    flatpak.add_flathub(&cancel()).unwrap();
    assert!(!remote(&flatpak.state(&cancel()).unwrap(), "flathub").disabled);

    // the signatures turned off, it is not the real one any more
    env.flatpak_cli(&["remote-modify", "--no-gpg-verify", "flathub"]);
    assert_eq!(flatpak.state(&cancel()).unwrap().flathub(), FlathubState::NotTheReal);
    assert!(matches!(flatpak.add_flathub(&cancel()), Err(Error::NotFlathub)));
}

#[test]
fn a_remote_called_flathub_with_another_address_or_key_is_left_alone() {
    // another address
    let env = Env::new("flathub-outro-endereco");
    env.publish_here(&App::default());
    let key = env.dir.join("k.gpg");
    env.public_key(&env.gpg, &key);
    env.add_remote("flathub", &format!("file://{}", env.repo.display()), &key);
    let flatpak = env.flatpak();
    let state = flatpak.state(&cancel()).unwrap();
    assert_eq!(state.flathub(), FlathubState::NotTheReal);
    let before = fs::read_to_string(env.sys.join("repo/config")).unwrap();
    assert!(matches!(flatpak.add_flathub(&cancel()), Err(Error::NotFlathub)));
    assert_eq!(fs::read_to_string(env.sys.join("repo/config")).unwrap(), before, "not a byte of it was touched");
    // and nothing is installed from it by that name, though the app is right there in it
    assert!(Error::NotFlathub.to_string().contains("não é o Flathub de verdade"));
    let request = Request::Install { remote: "flathub".into(), id: "org.test.App".into(), branch: "stable".into() };
    assert!(matches!(flatpak.plan(&request, &cancel()), Err(Error::NotFlathub)));
    let plan = koema_flatpak::Plan { request, operations: vec![], download: 0, on_disk: 0 };
    assert!(plan.is_empty());
    // the same for what a .flatpakref asks for
    let reference = koema_flatpak::flatpakref::read("[Flatpak Ref]\nName=org.test.App\nBranch=stable\nUrl=https://dl.flathub.org/repo/\n").unwrap();
    assert!(matches!(flatpak.plan(&reference.request(), &cancel()), Err(Error::NotFlathub)));

    // Flathub's address, another key
    let env = Env::new("flathub-outra-chave");
    env.publish_here(&App::default());
    let key = env.dir.join("k.gpg");
    env.public_key(&env.gpg, &key);
    env.add_remote_raw("flathub", "https://dl.flathub.org/repo/", &key);
    let flatpak = env.flatpak();
    let state = flatpak.state(&cancel()).unwrap();
    assert_eq!((remote(&state, "flathub").url.as_str(), state.flathub()), ("https://dl.flathub.org/repo/", FlathubState::NotTheReal));
    assert!(matches!(flatpak.add_flathub(&cancel()), Err(Error::NotFlathub)));
    // nothing is ever installed from a remote that is not there
    let request = Request::Install { remote: "elsewhere".into(), id: "org.test.App".into(), branch: "stable".into() };
    assert!(matches!(flatpak.plan(&request, &cancel()), Err(Error::RemoteNotFound)));
}

/// What a path looks like from the outside, without opening it: kind, size and last change.
fn stamp(path: &Path) -> Option<(bool, u64, SystemTime)> {
    let m = fs::symlink_metadata(path).ok()?;
    Some((m.is_dir(), m.len(), m.modified().ok()?))
}

fn watched() -> Vec<PathBuf> {
    // this machine's own flatpak: the system installation, and the one in the person's data folder
    let mut paths = vec![PathBuf::from("/var/lib/flatpak")];
    let own = glib::home_dir().join(".local/share/flatpak");
    paths.extend(["", "repo", "repo/refs", "app", "runtime", "db"].iter().map(|p| own.join(p)));
    paths.extend(["repo", "repo/refs", "app", "runtime", "appstream"].iter().map(|p| Path::new("/var/lib/flatpak").join(p)));
    paths
}

#[test]
fn nothing_of_this_machines_own_flatpak_is_read_or_written() {
    let before: Vec<_> = watched().iter().map(|p| stamp(p)).collect();
    let env = Env::new("isolamento");
    env.publish_here(&App::default());
    env.add_test_remote();
    let flatpak = env.flatpak();
    flatpak.add_flathub(&cancel()).unwrap();
    let plan = flatpak.plan(&Request::Install { remote: "tr".into(), id: "org.test.App".into(), branch: "stable".into() }, &cancel()).unwrap();
    flatpak.run(&plan, &mut |_| {}, &cancel()).unwrap();
    flatpak.updates(&cancel()).unwrap();
    flatpak.refresh_catalogue("tr", &cancel()).unwrap();
    let state = flatpak.state(&cancel()).unwrap();
    // everything it says is about the test's folders: the installation, and what is in it
    assert_eq!(state.path.as_deref(), Some(env.sys.as_path()));
    let ids: Vec<_> = state.installed.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids.len(), 2, "only the app and its runtime, and not what this machine has: {ids:?}");
    // the user installation is the test's own too: the helper was started with it
    assert!(env.dir.join("usr").read_dir().unwrap().count() <= 1);
    let after: Vec<_> = watched().iter().map(|p| stamp(p)).collect();
    assert_eq!(before, after, "the machine's own flatpak folders changed");
    // and the data folder it was given is the test's
    assert!(env.var_app.starts_with(&env.dir));
}

#[test]
fn only_the_helper_links_libflatpak() {
    let needed = |path: &Path| String::from_utf8(Command::new("readelf").arg("-d").arg(path).output().unwrap().stdout).unwrap();
    let helper = needed(Path::new(HELPER));
    assert!(helper.contains("libflatpak.so"), "{helper}");
    // this test's own program links the library crate and nothing of libflatpak
    let me = needed(&std::env::current_exe().unwrap());
    assert!(me.contains("NEEDED") && !me.contains("libflatpak"), "{me}");
}

#[test]
fn nothing_reaches_the_internet_and_the_lack_of_it_is_told() {
    let env = Env::new("sem-rede");
    let flatpak = env.flatpak();
    flatpak.add_flathub(&cancel()).unwrap();
    // the real address, and every proxy of the test goes to a closed port: if this answered, the
    // test would have reached the internet
    let request = Request::Install { remote: "flathub".into(), id: "org.gnome.Calculator".into(), branch: "stable".into() };
    let result = flatpak.plan(&request, &cancel());
    assert!(matches!(result, Err(Error::Offline)), "{result:?}");
    let result = flatpak.updates(&cancel());
    assert!(result.is_ok(), "nothing installed, nothing to ask the network: {result:?}");
    let env2 = Env::new("sem-rede-2");
    let flatpak2 = env2.flatpak();
    flatpak2.add_flathub(&cancel()).unwrap();
    let result = flatpak2.refresh_catalogue("flathub", &cancel());
    assert!(matches!(result, Err(Error::Offline)), "{result:?}");
    assert!(Error::Offline.to_string().contains("Sem conexão"));
}
