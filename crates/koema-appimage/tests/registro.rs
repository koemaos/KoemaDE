//! T7 (two programs writing at once; a record that was tampered with or points out of its folder is
//! refused) and T8 (removal never deletes what the Loja did not keep; the app's data only on request).

mod common;

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    thread,
};

use common::*;
use koema_appimage::{Data, Error, Forge, Origin, Store};

fn edit_record(store: &Store, id: &str, edit: impl FnOnce(&mut serde_json::Value)) {
    let path = store.folder(id).join("registro.json");
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    edit(&mut json);
    fs::write(path, serde_json::to_vec(&json).unwrap()).unwrap();
}

#[test]
fn a_kept_app_has_its_file_icon_record_and_entry_and_checks_out() {
    let (store, dir) = store("keep");
    let source = write(&dir, "s.AppImage", b"harmless bytes");
    let origin = Origin {
        forge: Forge::Github,
        project: "owner/repo".to_string(),
    };
    let record = store
        .keep(
            &source,
            &info("My App"),
            "https://example.org/s.AppImage",
            Some(origin.clone()),
        )
        .unwrap();
    assert_eq!(record.id, "my-app");
    assert_eq!(record.size, 14);
    assert_eq!(record.sha256, sha256(b"harmless bytes"));
    let folder = store.folder("my-app");
    assert_eq!(fs::read(folder.join("app.AppImage")).unwrap(), b"harmless bytes");
    assert!(fs::read(folder.join("icon.png")).unwrap().starts_with(b"\x89PNG"));
    assert_eq!(
        fs::metadata(folder.join("app.AppImage"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111,
        0,
        "not executable until confirmed"
    );
    assert_eq!(
        fs::metadata(&record.entry).unwrap().permissions().mode() & 0o777,
        0o644
    );
    assert_eq!(store.check("my-app").unwrap(), record);
    let listed = store.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].record.as_ref().unwrap().origin, Some(origin));
    // the same name again is another app, with an id of ours
    assert_eq!(keep(&store, &dir, "My App").id, "my-app-2");
    // no temporary file is left in the folder
    let names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        names
            .iter()
            .all(|n| ["app.AppImage", "icon.png", "registro.json"].contains(&n.as_str())),
        "{names:?}"
    );
}

fn sha256(bytes: &[u8]) -> String {
    let mut sum = glib::Checksum::new(glib::ChecksumType::Sha256).unwrap();
    sum.update(bytes);
    sum.string().unwrap().to_string()
}

#[test]
fn the_executable_bit_comes_only_with_the_confirmation_and_only_for_the_checked_file() {
    let (store, dir) = store("exec");
    let id = keep(&store, &dir, "Tool").id;
    let file = store.folder(&id).join("app.AppImage");
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&file) & 0o111, 0);
    fs::write(&file, b"swapped for something else").unwrap();
    assert!(matches!(
        store.confirm_executable(&id),
        Err(Error::SizeDiffers | Error::HashDiffers)
    ));
    assert_eq!(
        mode(&file) & 0o111,
        0,
        "a file that does not match the record is not made executable"
    );
    let id = keep(&store, &dir, "Other").id;
    store.confirm_executable(&id).unwrap();
    assert_eq!(mode(&store.folder(&id).join("app.AppImage")), 0o755);
}

#[test]
fn two_programs_writing_at_once_do_not_spoil_the_record() {
    let (store, dir) = store("concurrent");
    let source = write(&dir, "s.AppImage", &vec![7u8; 3 << 20]);
    let workers: Vec<_> = (0..8)
        .map(|n| {
            // each worker has its own handle and its own open files, as two programs would
            let (store, source) = (Store::new(store_home(&store), vec![]), source.clone());
            thread::spawn(move || {
                let mut ids = Vec::new();
                for i in 0..4 {
                    let name = if i % 2 == 0 {
                        "Shared Name".to_string()
                    } else {
                        format!("Worker {n} App {i}")
                    };
                    ids.push(store.keep(&source, &info(&name), "test", None).unwrap().id);
                    for listed in store.list().unwrap() {
                        // whatever a reader sees, it is a whole record
                        assert!(listed.record.is_ok(), "{}: {:?}", listed.id, listed.record);
                    }
                }
                ids
            })
        })
        .collect();
    let mut ids: Vec<String> = workers.into_iter().flat_map(|w| w.join().unwrap()).collect();
    assert_eq!(ids.len(), 32);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 32, "no two apps got the same id");
    let listed = store.list().unwrap();
    assert_eq!(listed.len(), 32);
    for id in ids {
        store.check(&id).unwrap();
    }
    let entries = fs::read_dir(dir.join("data/applications")).unwrap().count();
    assert_eq!(entries, 32);
}

fn store_home(store: &Store) -> std::path::PathBuf {
    // the data home is the folder two levels above the store's root
    store
        .folder("x")
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn a_record_that_was_tampered_with_or_points_out_of_its_folder_is_refused() {
    type Case = (
        &'static str,
        Box<dyn Fn(&mut serde_json::Value)>,
        fn(&Error) -> bool,
    );
    let tampered: Vec<Case> = vec![
        ("sha256", Box::new(|j| j["sha256"] = "0".repeat(64).into()), |e| {
            matches!(e, Error::HashDiffers)
        }),
        (
            "sha256-shape",
            Box::new(|j| j["sha256"] = "../../etc".into()),
            |e| matches!(e, Error::RecordInvalid),
        ),
        ("size", Box::new(|j| j["size"] = 5.into()), |e| {
            matches!(e, Error::SizeDiffers)
        }),
        (
            "file-up",
            Box::new(|j| j["file"] = "../other/app.AppImage".into()),
            |e| matches!(e, Error::RecordOutside),
        ),
        (
            "file-absolute",
            Box::new(|j| j["file"] = "/etc/passwd".into()),
            |e| matches!(e, Error::RecordOutside),
        ),
        ("file-dotdot", Box::new(|j| j["file"] = "..".into()), |e| {
            matches!(e, Error::RecordOutside)
        }),
        (
            "file-record",
            Box::new(|j| j["file"] = "registro.json".into()),
            |e| matches!(e, Error::RecordOutside),
        ),
        ("icon-up", Box::new(|j| j["icon"] = "../../x.png".into()), |e| {
            matches!(e, Error::RecordOutside)
        }),
        (
            "entry-elsewhere",
            Box::new(|j| j["entry"] = "/home/x/.config/autostart/evil.desktop".into()),
            |e| matches!(e, Error::RecordOutside),
        ),
        ("id", Box::new(|j| j["id"] = "other".into()), |e| {
            matches!(e, Error::RecordInvalid)
        }),
        ("extra-key", Box::new(|j| j["exec"] = "sh -c evil".into()), |e| {
            matches!(e, Error::RecordInvalid)
        }),
        (
            "origin-project",
            Box::new(|j| j["origin"] = serde_json::json!({"forge": "github", "project": "a/../b"})),
            |e| matches!(e, Error::RecordInvalid),
        ),
        (
            "origin-forge",
            Box::new(|j| j["origin"] = serde_json::json!({"forge": "evil", "project": "a/b"})),
            |e| matches!(e, Error::RecordInvalid),
        ),
        (
            "update-info",
            Box::new(|j| j["update_info"] = "sh -c evil".into()),
            |e| matches!(e, Error::RecordInvalid),
        ),
        ("name", Box::new(|j| j["name"] = "a\nb".into()), |e| {
            matches!(e, Error::RecordInvalid)
        }),
        ("format", Box::new(|j| j["format"] = 9.into()), |e| {
            matches!(e, Error::RecordInvalid)
        }),
    ];
    for (name, edit, expected) in tampered {
        let (store, dir) = store(&format!("tamper-{name}"));
        let id = keep(&store, &dir, "Tool").id;
        edit_record(&store, &id, edit);
        let why = store.check(&id).expect_err(name);
        assert!(expected(&why), "{name}: {why:?}");
        assert!(
            store.list().unwrap()[0].record.is_err() || name == "sha256" || name == "size",
            "{name}"
        );
    }
}

#[test]
fn a_record_or_file_that_is_a_link_or_not_what_it_should_be_is_refused() {
    let (store, dir) = store("links");
    let id = keep(&store, &dir, "Tool").id;
    let folder = store.folder(&id);
    let victim = write(&dir, "victim", b"harmless bytes of Tool");

    // the file replaced by a link to a file with the very same bytes: refused all the same
    fs::remove_file(folder.join("app.AppImage")).unwrap();
    symlink(&victim, folder.join("app.AppImage")).unwrap();
    assert!(matches!(store.check(&id), Err(Error::NotRegular)));
    assert!(matches!(store.confirm_executable(&id), Err(Error::NotRegular)));
    fs::remove_file(folder.join("app.AppImage")).unwrap();
    fs::copy(&victim, folder.join("app.AppImage")).unwrap();
    store.check(&id).unwrap();

    // the icon, the record
    fs::remove_file(folder.join("icon.png")).unwrap();
    symlink(&victim, folder.join("icon.png")).unwrap();
    assert!(matches!(store.check(&id), Err(Error::NotRegular)));
    let record = fs::read(folder.join("registro.json")).unwrap();
    fs::remove_file(folder.join("registro.json")).unwrap();
    let real = write(&dir, "registro-real.json", &record);
    symlink(&real, folder.join("registro.json")).unwrap();
    assert!(matches!(store.check(&id), Err(Error::NotRegular)));

    // the whole folder a link to another one; and ids that are not ours
    let (store, _dir) = store_with_folder_link("folder-link-check");
    assert!(matches!(store.check("tool"), Err(Error::NotRegular)));
    assert!(matches!(store.check("../x"), Err(Error::BadId)));
    assert!(matches!(store.check("Tool"), Err(Error::BadId)));
    assert!(matches!(store.check("nothing"), Err(Error::NotKept)));

    // a record too big, and one that is not JSON
    let (store, dir) = common::store("big-record");
    let id = keep(&store, &dir, "Tool").id;
    fs::write(store.folder(&id).join("registro.json"), vec![b' '; 100_000]).unwrap();
    assert!(matches!(store.check(&id), Err(Error::RecordInvalid)));
    fs::write(store.folder(&id).join("registro.json"), b"not json").unwrap();
    assert!(matches!(store.check(&id), Err(Error::RecordInvalid)));
}

fn store_with_folder_link(name: &str) -> (Store, std::path::PathBuf) {
    let (store, dir) = common::store(name);
    let real = dir.join("elsewhere");
    fs::create_dir_all(&real).unwrap();
    fs::create_dir_all(store.folder("x").parent().unwrap()).unwrap();
    symlink(&real, store.folder("tool")).unwrap();
    (store, dir)
}

#[test]
fn removal_takes_what_was_kept_and_only_that() {
    let (store, dir) = store("remove");
    let victim = write(&dir, "victim", b"not ours");
    let id = keep(&store, &dir, "Tool").id;
    let other = keep(&store, &dir, "Other").id;
    let folder = store.folder(&id);
    // the person's own files in the neighbourhood, and a file someone put in the app's folder
    fs::create_dir_all(dir.join("home/.config/tool")).unwrap();
    fs::write(dir.join("home/.config/tool/settings"), b"keep me").unwrap();
    fs::write(folder.join("notes.txt"), b"not ours").unwrap();
    let record = store.check(&id).unwrap();
    let removal = store.remove(&id, Data::Delete).unwrap();
    assert_eq!(
        removal.left,
        ["notes.txt"],
        "the folder stays with what is not ours"
    );
    assert!(!Path::new(&record.entry).exists());
    assert!(
        !folder.join("app.AppImage").exists()
            && !folder.join("icon.png").exists()
            && !folder.join("registro.json").exists()
    );
    assert_eq!(fs::read(folder.join("notes.txt")).unwrap(), b"not ours");
    assert_eq!(fs::read(&victim).unwrap(), b"not ours");
    assert_eq!(
        fs::read(dir.join("home/.config/tool/settings")).unwrap(),
        b"keep me"
    );
    store.check(&other).unwrap();
    // an empty folder goes away with the app
    let removal = store.remove(&other, Data::Keep).unwrap();
    assert_eq!(removal, Default::default());
    assert!(!store.folder(&other).exists());
    assert!(matches!(store.remove(&other, Data::Keep), Err(Error::NotKept)));
}

#[test]
fn a_record_that_names_a_file_the_loja_did_not_keep_deletes_nothing_of_it() {
    let (store, dir) = store("remove-record");
    let victim = write(&dir, "victim", b"not ours");
    let id = keep(&store, &dir, "Tool").id;
    for (field, value) in [
        ("file", "../../../victim"),
        ("icon", "../../../victim"),
        ("entry", victim.to_str().unwrap()),
        ("file", victim.to_str().unwrap()),
    ] {
        edit_record(&store, &id, |j| j[field] = value.into());
        let _ = store.remove(&id, Data::Delete);
        assert_eq!(fs::read(&victim).unwrap(), b"not ours", "{field}={value}");
        // put the app back for the next round
        let _ = fs::remove_dir_all(store.folder(&id));
        let _ = fs::remove_file(store.entry_path(&id));
        assert_eq!(keep(&store, &dir, "Tool").id, id);
    }
}

#[test]
fn links_in_the_way_are_removed_as_links_never_followed() {
    let (store, dir) = store("remove-links");
    let victim_dir = dir.join("victim-dir");
    fs::create_dir_all(&victim_dir).unwrap();
    fs::write(victim_dir.join("precious"), b"not ours").unwrap();
    let victim = write(&dir, "victim", b"not ours");
    let id = keep(&store, &dir, "Tool").id;
    let folder = store.folder(&id);
    let entry = store.entry_path(&id);
    // swapped after the person confirmed: the file, the icon and the entry are links, and the
    // portable data folder is a link to a folder of the person's
    for name in ["app.AppImage", "icon.png"] {
        fs::remove_file(folder.join(name)).unwrap();
        symlink(&victim, folder.join(name)).unwrap();
    }
    fs::remove_file(&entry).unwrap();
    symlink(&victim, &entry).unwrap();
    symlink(&victim_dir, folder.join("app.AppImage.home")).unwrap();
    store.remove(&id, Data::Delete).unwrap();
    assert_eq!(fs::read(&victim).unwrap(), b"not ours");
    assert_eq!(fs::read(victim_dir.join("precious")).unwrap(), b"not ours");
    assert!(
        fs::symlink_metadata(&entry).is_ok(),
        "an entry that is a link is not ours to delete"
    );

    // the app's folder itself a link to a folder of the person's
    let (store, dir) = store_with_folder_link("folder-link-remove");
    fs::write(dir.join("elsewhere/precious"), b"not ours").unwrap();
    assert!(matches!(store.remove("tool", Data::Delete), Err(Error::NotKept)));
    assert_eq!(fs::read(dir.join("elsewhere/precious")).unwrap(), b"not ours");
    assert!(matches!(store.remove("../x", Data::Delete), Err(Error::BadId)));
}

#[test]
fn the_apps_data_goes_only_when_asked_and_only_what_the_loja_can_account_for() {
    for (data, survives) in [(Data::Keep, true), (Data::Delete, false)] {
        let (store, dir) = store(&format!("remove-data-{survives}"));
        let id = keep(&store, &dir, "Tool").id;
        let folder = store.folder(&id);
        for sub in ["app.AppImage.home", "app.AppImage.config"] {
            fs::create_dir_all(folder.join(sub).join("deep")).unwrap();
            fs::write(folder.join(sub).join("deep/data"), b"the app's").unwrap();
        }
        // the app's data in the person's home is outside what the file or the record say
        fs::create_dir_all(dir.join("home/.config/tool")).unwrap();
        fs::write(dir.join("home/.config/tool/settings"), b"outside").unwrap();
        let removal = store.remove(&id, data).unwrap();
        assert_eq!(folder.join("app.AppImage.home/deep/data").exists(), survives);
        assert_eq!(folder.join("app.AppImage.config").exists(), survives);
        assert_eq!(removal.kept_data.len(), if survives { 2 } else { 0 });
        assert_eq!(
            fs::read(dir.join("home/.config/tool/settings")).unwrap(),
            b"outside"
        );
        assert!(!folder.join("app.AppImage").exists());
    }
}
