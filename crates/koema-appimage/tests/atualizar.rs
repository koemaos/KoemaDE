//! T6 and the rest of the update: what is new, what is refused, a cut at every step of the swap,
//! the way back, and the launcher. The "apps" are harmless scripts the test writes.

mod common;
// a made-up AccountsService on the test's own bus: the launcher is told which one to ask
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_accounts/mod.rs"]
mod private_accounts;

use std::{cell::RefCell, fs, os::unix::fs::PermissionsExt, process::Command, time::Duration};

use common::{server::Resp, world::*, *};
use koema_appimage::{Error, Forge, Origin, launch, propose_origin};
use serde_json::json;

fn quiet(_: u64, _: Option<u64>) {}

fn why(e: &Error) -> String {
    format!("{e:?}")
}

fn setup(name: &str) -> (World, String, Vec<u8>) {
    let w = World::new(name);
    let v1 = app("v1", "exit 0");
    w.gh_release(
        "o/tool",
        "v1.0",
        T1,
        &[("Tool-1.0-x86_64.AppImage", &v1)],
        json!({}),
    );
    let id = w.install("o/tool", "v1.0", &v1).id;
    (w, id, v1)
}

fn release_v2(w: &World, bytes: &[u8]) {
    w.gh_release(
        "o/tool",
        "v2.0",
        T2,
        &[
            ("Tool-2.0-x86_64.AppImage", bytes),
            ("Tool-2.0-aarch64.AppImage", b"arm"),
        ],
        json!({}),
    );
}

fn file_of(w: &World, id: &str) -> Vec<u8> {
    fs::read(w.store.folder(id).join("app.AppImage")).unwrap()
}

#[test]
fn updates_lists_what_is_new_with_one_request_per_project() {
    let (w, id, v1) = setup("upd-list");
    // a second app of the same project, one of another forge, one without an Origem
    let second = w
        .store
        .keep(
            &write(&w.dir, "s.AppImage", b"s"),
            &info("Second"),
            "disk",
            Some(Origin {
                forge: Forge::Github,
                project: "o/tool".into(),
            }),
        )
        .unwrap()
        .id;
    let gl = w
        .store
        .keep(
            &write(&w.dir, "g.AppImage", b"g"),
            &info("Third"),
            "disk",
            Some(Origin {
                forge: Forge::Gitlab,
                project: "g/p".into(),
            }),
        )
        .unwrap()
        .id;
    let gone = w
        .store
        .keep(
            &write(&w.dir, "x.AppImage", b"x"),
            &info("Gone"),
            "disk",
            Some(Origin {
                forge: Forge::Codeberg,
                project: "o/gone".into(),
            }),
        )
        .unwrap()
        .id;
    w.store
        .keep(
            &write(&w.dir, "n.AppImage", b"n"),
            &info("NoOrigin"),
            "disk",
            None,
        )
        .unwrap();
    // up to date first
    let result = w.client.updates(&w.store, &w.cancel).unwrap();
    assert_eq!(result.len(), 4, "the one without an Origem is not asked about");
    assert!(matches!(result.iter().find(|r| r.0 == id).unwrap().1, Ok(None)));
    // a new release: the same tag again is not new, a different tag published later is
    let v2 = app("v2", "exit 0");
    release_v2(&w, &v2);
    let url = w.serve("G-x86_64.AppImage", b"g2");
    w.server.set("/api/gl/projects/g%2Fp/releases?per_page=10", Resp::json(json!([{"tag_name": "v5", "released_at": "2099-01-01T00:00:00Z", "upcoming_release": false,
        "assets": {"links": [{"name": "G-x86_64.AppImage", "url": url}, {"name": "G-armhf.AppImage", "url": url}]}}])));
    let result = w.client.updates(&w.store, &w.cancel).unwrap();
    let by = |i: &str| &result.iter().find(|r| r.0 == i).unwrap().1;
    let update = by(&id).as_ref().unwrap().as_ref().unwrap();
    assert_eq!(
        (update.offer.tag.as_deref(), update.current_tag.as_deref()),
        (Some("v2.0"), Some("v1.0"))
    );
    assert_eq!(
        update.offer.file_name, "Tool-2.0-x86_64.AppImage",
        "found by the shape of the name installed"
    );
    assert!(
        matches!(by(&second), Ok(Some(u)) if u.offer.tag.as_deref() == Some("v2.0")),
        "kept from the disk with version 1.0: the numbers say 2.0 is new"
    );
    assert_eq!(
        w.server.count("/api/gh/repos/o/tool/releases/latest"),
        3,
        "two installs and then one request for two apps"
    );
    assert_eq!(
        by(&gl).as_ref().unwrap().as_ref().unwrap().offer.file_name,
        "G-x86_64.AppImage"
    );
    assert_eq!(why(by(&gone).as_ref().unwrap_err()), "ProjectGone");
    let _ = v1;
}

#[test]
fn a_release_that_is_older_or_a_draft_or_a_pre_release_is_never_offered() {
    let (w, id, _) = setup("upd-old");
    let v2 = app("v2", "");
    let state = |w: &World| {
        w.client
            .updates(&w.store, &w.cancel)
            .unwrap()
            .into_iter()
            .find(|r| r.0 == id)
            .unwrap()
            .1
    };
    // another tag, but published before the one we have
    w.gh_release(
        "o/tool",
        "v0.9",
        "2025-06-01T00:00:00Z",
        &[("Tool-0.9-x86_64.AppImage", &v2)],
        json!({}),
    );
    assert!(matches!(state(&w), Ok(None)), "older");
    // a pre-release or a draft
    for extra in [json!({"prerelease": true}), json!({"draft": true})] {
        w.gh_release(
            "o/tool",
            "v3.0",
            "2026-03-01T00:00:00Z",
            &[("Tool-3.0-x86_64.AppImage", &v2)],
            extra,
        );
        assert_eq!(why(&state(&w).unwrap_err()), "ProjectGone");
    }
    // and the update itself says it is not newer
    w.gh_release(
        "o/tool",
        "v0.9",
        "2025-06-01T00:00:00Z",
        &[("Tool-0.9-x86_64.AppImage", &v2)],
        json!({}),
    );
    let e = w
        .client
        .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), None)
        .unwrap_err();
    assert_eq!(why(&e), "NotNewer");
}

#[test]
fn each_app_fails_with_its_own_reason() {
    let (w, id, _) = setup("upd-fail");
    let other = w
        .store
        .keep(
            &write(&w.dir, "s.AppImage", b"s"),
            &info("Other"),
            "disk",
            Some(Origin {
                forge: Forge::Codeberg,
                project: "o/limited".into(),
            }),
        )
        .unwrap()
        .id;
    let arm = w
        .store
        .keep(
            &write(&w.dir, "a.AppImage", b"a"),
            &info("Armonly"),
            "disk",
            Some(Origin {
                forge: Forge::Github,
                project: "o/arm".into(),
            }),
        )
        .unwrap()
        .id;
    let at = glib::real_time() / 1_000_000 + 600;
    w.server.set(
        "/api/cb/repos/o/limited/releases/latest",
        Resp::status(429).header("Retry-After", "600"),
    );
    w.gh_release(
        "o/arm",
        "v9",
        "2099-01-01T00:00:00Z",
        &[("A-aarch64.AppImage", b"x")],
        json!({}),
    );
    release_v2(&w, &app("v2", ""));
    let result = w.client.updates(&w.store, &w.cancel).unwrap();
    let by = |i: &str| result.iter().find(|r| r.0 == i).unwrap().1.as_ref();
    assert!(by(&id).unwrap().is_some());
    assert!(
        matches!(by(&other), Err(Error::RateLimited(Some(t))) if (*t - at).abs() < 5),
        "{:?}",
        by(&other)
    );
    assert_eq!(why(by(&arm).unwrap_err()), "NoFileForCpu");
    // offline: the forge's address points to a port nobody listens on
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let offline = koema_appimage::Client::local([
        ("127.0.0.1:1", &format!("http://127.0.0.1:{port}")),
        ("127.0.0.2:1", "http://127.0.0.2:1"),
        ("127.0.0.3:1", "http://127.0.0.3:1"),
    ]);
    let result = offline.updates(&w.store, &w.cancel).unwrap();
    assert!(
        result.iter().all(|r| matches!(r.1, Err(Error::Offline))),
        "{:?}",
        result.iter().map(|r| why_ref(&r.1)).collect::<Vec<_>>()
    );
}

fn why_ref<T>(r: &Result<T, Error>) -> String {
    r.as_ref().err().map(why).unwrap_or_default()
}

#[test]
fn several_files_that_fit_are_not_told_as_none_that_fit() {
    let (w, id, _) = setup("two-fit");
    w.gh_release(
        "o/tool",
        "v2.0",
        T2,
        &[("Tool-2.0-x86_64.AppImage", b"a"), ("Tool-2.1-x86_64.AppImage", b"b")],
        json!({}),
    );
    let result = w.client.updates(&w.store, &w.cancel).unwrap();
    let by = result.iter().find(|r| r.0 == id).unwrap().1.as_ref();
    assert_eq!(why(by.unwrap_err()), "SeveralFiles");
}

#[test]
fn a_rebuild_beside_the_file_does_not_hide_the_one_named_as_the_kept_one() {
    // KeePassXC 2.8.0 published `-2.8.0-1-x86_64` and `-2.8.0-x86_64`
    let (w, id, _) = setup("rebuild");
    w.gh_release(
        "o/tool",
        "v2.0",
        T2,
        &[("Tool-2.0-1-x86_64.AppImage", b"b"), ("Tool-2.0-x86_64.AppImage", b"a")],
        json!({}),
    );
    let result = w.client.updates(&w.store, &w.cancel).unwrap();
    let offer = result.iter().find(|r| r.0 == id).unwrap().1.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(offer.offer.file_name, "Tool-2.0-x86_64.AppImage");
}

#[test]
fn the_update_swaps_the_file_keeps_the_previous_and_can_go_back() {
    let (w, id, v1) = setup("upd-swap");
    let v2 = app("v2", "exit 0");
    release_v2(&w, &v2);
    let before = w.store.record(&id).unwrap();
    let record = w
        .client
        .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), None)
        .unwrap();
    assert_eq!(file_of(&w, &id), v2);
    let folder = w.store.folder(&id);
    assert_eq!(fs::read(folder.join("app.AppImage.previous")).unwrap(), v1);
    assert_eq!(
        (record.tag.as_deref(), record.published, record.sha256.as_str()),
        (Some("v2.0"), Some(unix(T2)), sha256(&v2).as_str())
    );
    assert_eq!(record.previous.as_ref().unwrap().tag.as_deref(), Some("v1.0"));
    assert_eq!(
        record.origin, before.origin,
        "the Origem is not changed by an update"
    );
    let mode = |p: &str| fs::metadata(folder.join(p)).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode("app.AppImage") & 0o100,
        0o100,
        "the executable bit the person confirmed stays"
    );
    w.store.check(&id).unwrap();
    // nothing left in the downloads folder or as a temporary
    assert_eq!(fs::read_dir(w.store.incoming()).unwrap().count(), 0);
    assert!(!folder.join(".new.AppImage").exists());

    let back = w.store.revert(&id).unwrap();
    assert_eq!(file_of(&w, &id), v1);
    assert_eq!(
        (back.tag, back.sha256, back.previous),
        (before.tag, before.sha256, None)
    );
    assert!(!folder.join("app.AppImage.previous").exists());
    w.store.check(&id).unwrap();
    assert_eq!(why(&w.store.revert(&id).unwrap_err()), "NoPrevious");
    // and the removal knows the previous version
    w.client
        .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), None)
        .unwrap();
    let removal = w.store.remove(&id, koema_appimage::Data::Delete).unwrap();
    assert!(removal.left.is_empty(), "{removal:?}");
    assert!(!folder.exists());
}

#[test]
fn what_does_not_check_out_changes_nothing() {
    let (w, id, v1) = setup("upd-refuse");
    let v2 = app("v2", "");
    let untouched = |w: &World| {
        assert_eq!(file_of(w, &id), v1);
        assert!(w.store.record(&id).unwrap().previous.is_none());
        assert_eq!(
            fs::read_dir(w.store.incoming()).unwrap().count(),
            0,
            "the download is removed"
        );
    };
    // a wrong digest, and a body longer than the API said
    release_v2(&w, &v2);
    w.server
        .set("/dl/Tool-2.0-x86_64.AppImage", Resp::ok(app("other", "")));
    let e = w
        .client
        .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), None)
        .unwrap_err();
    assert!(
        matches!(why(&e).as_str(), "DigestDiffers" | "BodyTooLong" | "BodyTooShort"),
        "{e:?}"
    );
    untouched(&w);
    // a file that says it belongs to another project
    release_v2(&w, &v2);
    let e = w
        .client
        .update_with(
            &w.store,
            &id,
            &quiet,
            &w.cancel,
            &reader(Some("gh-releases-zsync|evil|tool|latest|*.zsync")),
            None,
        )
        .unwrap_err();
    assert_eq!(why(&e), "ProjectDiffers");
    untouched(&w);
    // the same project is fine for the file to say
    let ok = w.client.update_with(
        &w.store,
        &id,
        &quiet,
        &w.cancel,
        &reader(Some(
            "gh-releases-zsync|o|tool|latest|Tool-*-x86_64.AppImage.zsync",
        )),
        None,
    );
    assert!(ok.is_ok(), "{ok:?}");
    w.store.revert(&id).unwrap();
    // a file the sandbox cannot read as an AppImage
    let unread = |_: &std::path::Path| {
        let mut i = info("x");
        i.unread = Some(Error::NotAppImage);
        i
    };
    let e = w
        .client
        .update_with(&w.store, &id, &quiet, &w.cancel, &unread, None)
        .unwrap_err();
    assert_eq!(why(&e), "NotAppImage");
    untouched(&w);
    // the kept file no longer is what the record says: nothing is touched and it is said
    fs::write(w.store.folder(&id).join("app.AppImage"), b"tampered").unwrap();
    let e = w
        .client
        .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), None)
        .unwrap_err();
    assert!(matches!(why(&e).as_str(), "HashDiffers" | "SizeDiffers"), "{e:?}");
    assert_eq!(file_of(&w, &id), b"tampered");
    assert!(w.store.record(&id).unwrap().previous.is_none());
    // an app with no Origem
    let n = w
        .store
        .keep(
            &write(&w.dir, "n.AppImage", b"n"),
            &info("NoOrigin"),
            "disk",
            None,
        )
        .unwrap()
        .id;
    assert_eq!(
        why(&w
            .client
            .update_with(&w.store, &n, &quiet, &w.cancel, &reader(None), None)
            .unwrap_err()),
        "NoOrigin"
    );
}

#[test]
fn a_cut_between_any_two_steps_of_the_swap_leaves_an_app_that_opens() {
    for step in 1..=5u32 {
        let (w, id, v1) = setup(&format!("upd-cut-{step}"));
        let v2 = app("v2", "exit 0");
        release_v2(&w, &v2);
        let e = w
            .client
            .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), Some(step))
            .unwrap_err();
        assert_eq!(why(&e), "Interrupted");
        let current = file_of(&w, &id);
        assert!(
            current == v1 || current == v2,
            "step {step}: a whole file, old or new"
        );
        assert_eq!(current == v2, step >= 5, "step {step}");
        // the record loads and the launcher can find the file
        let target = launch::target(&w.store, &id).unwrap();
        assert!(target.program.is_file());
        assert!(w.store.list().unwrap().iter().all(|l| l.record.is_ok()));
        // the next call that reads the record heals it
        if step <= 4 {
            let record = w.store.check(&id).unwrap();
            assert!(
                record.next.is_none() && record.previous.is_none(),
                "step {step}: the swap is undone"
            );
            assert_eq!(
                (file_of(&w, &id), record.tag.as_deref()),
                (v1.clone(), Some("v1.0"))
            );
            // and the next try works, cleaning after the cut
            let record = w
                .client
                .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), None)
                .unwrap();
            assert_eq!(record.tag.as_deref(), Some("v2.0"), "step {step}");
            assert_eq!(file_of(&w, &id), v2);
            assert!(!w.store.folder(&id).join(".new.AppImage").exists());
        } else {
            let record = w.store.check(&id).unwrap();
            assert!(record.next.is_none(), "step {step}: the swap is finished");
            assert_eq!(
                (record.tag.as_deref(), record.sha256.as_str()),
                (Some("v2.0"), sha256(&v2).as_str())
            );
            assert_eq!(file_of(&w, &id), v2);
            // and the way back still works
            w.store.revert(&id).unwrap();
            assert_eq!(file_of(&w, &id), v1);
            w.store.check(&id).unwrap();
        }
    }
}

#[test]
fn an_origem_from_the_file_is_a_proposal_until_it_is_accepted() {
    let proposal = |s: &str| propose_origin(s);
    assert_eq!(
        proposal("gh-releases-zsync|owner|repo|latest|Tool-*-x86_64.AppImage.zsync"),
        Some((
            Origin {
                forge: Forge::Github,
                project: "owner/repo".into()
            },
            "Tool-*-x86_64.AppImage".into()
        ))
    );
    assert_eq!(
        proposal("gl-releases-zsync|grp|proj|latest|*.zsync")
            .unwrap()
            .0
            .forge,
        Forge::Gitlab
    );
    for none in [
        "zsync|https://example.org/a.zsync",
        "gh-releases-zsync|o|r|v1.0|*.zsync",
        "gh-releases-zsync|o|..|latest|*",
        "gh-releases-zsync|o|latest",
        "bad|x",
    ] {
        assert_eq!(proposal(none), None, "{none}");
    }
    let (w, _, _) = setup("upd-propose");
    let mut from_disk = info("FromDisk");
    from_disk.update_info = Some("gh-releases-zsync|owner|repo|latest|*.zsync".into());
    let record = w
        .store
        .keep(&write(&w.dir, "d.AppImage", b"d"), &from_disk, "disk", None)
        .unwrap();
    assert!(record.origin.is_none(), "keeping does not accept it");
    let (origin, _) = propose_origin(record.update_info.as_deref().unwrap()).unwrap();
    assert!(w.store.record(&record.id).unwrap().origin.is_none());
    let accepted = w.store.set_origin(&record.id, origin.clone()).unwrap();
    assert_eq!(accepted.origin, Some(origin));
    assert_eq!(w.store.record(&record.id).unwrap().origin, accepted.origin);
}

fn with_previous(name: &str, v2_body: &str) -> (World, String) {
    let (w, id, _) = setup(name);
    release_v2(&w, &app("v2", v2_body));
    w.client
        .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), None)
        .unwrap();
    assert!(w.store.record(&id).unwrap().previous.is_some());
    (w, id)
}

#[test]
fn the_launcher_runs_the_app_with_its_arguments_when_there_is_no_previous() {
    let (w, id, _) = setup("launch-plain");
    let out = w.dir.join("args");
    let script = app("v1", &format!("echo \"$@\" > '{}'", out.display()));
    fs::write(w.store.folder(&id).join("app.AppImage"), &script).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_koema-appimage-abrir"))
        .env_clear()
        .env("XDG_DATA_HOME", w.dir.join("data"))
        // no system bus of this machine: its AccountsService is never asked
        .env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent")
        .args([&id, "--flag", "two words"])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read_to_string(out).unwrap(), "--flag two words\n");
    // refusals: a bad id, an app that is not there, a link in place of the file
    for bad in ["../x", "Tool", "nothing", ""] {
        let status = Command::new(env!("CARGO_BIN_EXE_koema-appimage-abrir"))
            .env_clear()
            .env("XDG_DATA_HOME", w.dir.join("data"))
            .env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent")
            .arg(bad)
            .status()
            .unwrap();
        assert!(!status.success(), "{bad:?}");
    }
    let file = w.store.folder(&id).join("app.AppImage");
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink("/usr/bin/true", &file).unwrap();
    assert!(matches!(launch::target(&w.store, &id), Err(Error::NotRegular)));
    let status = Command::new(env!("CARGO_BIN_EXE_koema-appimage-abrir"))
        .env_clear()
        .env("XDG_DATA_HOME", w.dir.join("data"))
        // no system bus of this machine: its AccountsService is never asked
        .env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent")
        .arg(&id)
        .status()
        .unwrap();
    assert!(!status.success());
}

#[test]
fn the_previous_version_goes_when_the_new_one_stays_up_or_ends_well() {
    for (name, body, expect_code) in [("stays", "sleep 3", 0), ("ends-well", "exit 0", 0)] {
        let (w, id) = with_previous(&format!("launch-{name}"), body);
        let told = RefCell::new(Vec::new());
        let code = launch::watch(&w.store, &id, &[], Duration::from_secs(1), &|t| {
            told.borrow_mut().push(t.to_string())
        })
        .unwrap();
        assert_eq!(code, expect_code, "{name}");
        assert!(told.borrow().is_empty());
        assert!(w.store.record(&id).unwrap().previous.is_none(), "{name}");
        assert!(
            !w.store.folder(&id).join("app.AppImage.previous").exists(),
            "{name}"
        );
    }
}

#[test]
fn an_app_that_does_not_start_after_an_update_keeps_the_previous_and_says_how_to_go_back() {
    let (w, id) = with_previous("launch-fails", "exit 3");
    let told = RefCell::new(Vec::new());
    let code = launch::watch(&w.store, &id, &[], Duration::from_secs(5), &|t| {
        told.borrow_mut().push(t.to_string())
    })
    .unwrap();
    assert_eq!(code, 3);
    let told = told.into_inner();
    assert_eq!(told.len(), 1);
    assert!(
        told[0].contains("voltar à versão anterior") && told[0].contains("Tool"),
        "{told:?}"
    );
    assert!(w.store.record(&id).unwrap().previous.is_some());
    assert!(w.store.folder(&id).join("app.AppImage.previous").exists());
    w.store.revert(&id).unwrap();
}

#[test]
fn a_cut_is_also_healed_by_list_and_by_updates() {
    let (w, id, _) = setup("upd-heal-list");
    release_v2(&w, &app("v2", ""));
    w.client
        .update_with(&w.store, &id, &quiet, &w.cancel, &reader(None), Some(5))
        .unwrap_err();
    assert!(w.store.record(&id).unwrap().next.is_some());
    let listed = w.store.list().unwrap();
    assert_eq!(listed[0].record.as_ref().unwrap().tag.as_deref(), Some("v2.0"));
    assert!(listed[0].record.as_ref().unwrap().next.is_none());
}

#[test]
fn a_project_that_moved_is_not_refused_when_the_installed_file_said_the_same() {
    let (w, id, _) = setup("upd-moved");
    // the installed file says its releases are at the old owner's
    let mut installed = info("Tool");
    installed.update_info = Some("gh-releases-zsync|oldowner|tool|latest|*.zsync".into());
    let kept = w
        .store
        .keep(
            &write(&w.dir, "m.AppImage", &app("m1", "")),
            &installed,
            "disk",
            Some(Origin {
                forge: Forge::Github,
                project: "o/tool".into(),
            }),
        )
        .unwrap();
    let _ = id;
    w.gh_release(
        "o/tool",
        "v2.0",
        T2,
        &[("Tool-2.0-x86_64.AppImage", &app("v2", ""))],
        json!({}),
    );
    // published after the kept one: give the record a date so the release counts as new
    let moved = |i: &'static str| reader(Some(i));
    let mut record = w.store.record(&kept.id).unwrap();
    record.published = Some(unix("2025-01-01T00:00:00Z"));
    record.tag = Some("v0.1".into());
    fs::write(
        w.store.folder(&kept.id).join("registro.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    let e = w
        .client
        .update_with(
            &w.store,
            &kept.id,
            &quiet,
            &w.cancel,
            &moved("gh-releases-zsync|third|tool|latest|*.zsync"),
            None,
        )
        .unwrap_err();
    assert_eq!(why(&e), "ProjectDiffers");
    let ok = w.client.update_with(
        &w.store,
        &kept.id,
        &quiet,
        &w.cancel,
        &moved("gh-releases-zsync|oldowner|tool|latest|*.zsync"),
        None,
    );
    assert!(ok.is_ok(), "{ok:?}");
}

#[test]
fn a_file_from_the_disk_is_compared_by_the_numbers_of_its_version() {
    use koema_appimage::version_numbers;
    assert_eq!(version_numbers("v1.10.2-beta+7"), Some(vec![1, 10, 2]));
    assert_eq!(version_numbers("nightly"), None);
    assert_eq!(version_numbers("2024.x"), None);
    assert_eq!(version_numbers(""), None);
    // what the person sees: the file's numbers, else the release's tag, else the file's word
    let shown = |file, tag| koema_appimage::shown_version(file, tag);
    assert_eq!(shown(Some("1.7.0"), Some("v1.7")).as_deref(), Some("1.7.0"));
    assert_eq!(shown(Some("latest"), Some("v1.17.0")).as_deref(), Some("1.17.0"));
    assert_eq!(shown(None, Some("v1.17.0")).as_deref(), Some("1.17.0"));
    assert_eq!(shown(Some("latest"), None).as_deref(), Some("latest"));
    assert_eq!(shown(None, None), None);
    let kept = |version: Option<&str>| {
        let (w, _, _) = setup("upd-numbers");
        let mut i = info("FromDisk");
        i.version = version.map(str::to_string);
        let id = w
            .store
            .keep(
                &write(&w.dir, "d.AppImage", b"d"),
                &i,
                "disk",
                Some(Origin {
                    forge: Forge::Github,
                    project: "o/disk".into(),
                }),
            )
            .unwrap()
            .id;
        (w, id)
    };
    // the release is published long before the file was kept: only the numbers can say
    let state = |version: Option<&str>, tag: &str| {
        let (w, id) = kept(version);
        w.gh_release(
            "o/disk",
            tag,
            "2020-01-01T00:00:00Z",
            &[("Disk-x86_64.AppImage", &app("d", ""))],
            json!({}),
        );
        let r = w
            .client
            .updates(&w.store, &w.cancel)
            .unwrap()
            .into_iter()
            .find(|r| r.0 == id)
            .unwrap()
            .1
            .unwrap();
        (r.is_some(), w.store.record(&id).unwrap())
    };
    assert!(state(Some("1.9"), "v1.10").0, "1.10 is greater than 1.9");
    assert!(!state(Some("1.10"), "v1.9").0, "older");
    assert!(!state(Some("2.0.0"), "v2.0").0, "equal");
    let (new, record) = state(Some("2.0"), "v2.0");
    assert!(!new);
    assert_eq!(
        (record.tag.as_deref(), record.published),
        (Some("v2.0"), Some(unix("2020-01-01T00:00:00Z"))),
        "equal: the release is adopted"
    );
    // not numbers: the date against the day it was kept (2020 is before), and an unknown version too
    assert!(!state(Some("nightly"), "v9.0").0);
    assert!(!state(None, "v9.0").0);
}

#[test]
fn the_launcher_refuses_an_installed_app_to_an_account_with_a_parental_control() {
    use std::os::unix::fs::MetadataExt;
    let (w, id, _) = setup("launch-parental");
    let marker = w.dir.join("started");
    let script = app("v1", &format!("echo started > '{}'", marker.display()));
    fs::write(w.store.folder(&id).join("app.AppImage"), &script).unwrap();
    let uid = fs::metadata("/proc/self").unwrap().uid();
    let bus = private_bus::Bus::start("launch-parental");
    let icons = w.dir.join("icons");
    fs::create_dir_all(&icons).unwrap();
    let accounts = private_accounts::Accounts::start(&bus.address, uid, "maria", "Maria", false, &icons);
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_koema-appimage-abrir"))
            .env_clear()
            .env("XDG_DATA_HOME", w.dir.join("data"))
            .env("DBUS_SYSTEM_BUS_ADDRESS", &bus.address)
            .env("LC_ALL", "C")
            .arg(&id)
            .output()
            .unwrap()
    };
    // malcontent's files are there and limit nothing: the app starts
    accounts.enable_parental(uid);
    assert!(run().status.success() && marker.exists());
    fs::remove_file(&marker).unwrap();
    // an age limit: it does not start, and says why in words
    let oars = ("oars-1.1", std::collections::HashMap::from([("violence-cartoon".to_owned(), "none".to_owned())]));
    accounts.set_parental_elsewhere(uid, "OarsFilter", glib::variant::ToVariant::to_variant(&oars));
    let out = run();
    assert!(!out.status.success() && !marker.exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("não usa AppImage nem AUR"), "{}", String::from_utf8_lossy(&out.stderr));
}
