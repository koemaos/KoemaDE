//! T3: the menu entry is written by us, from a closed list of keys, and holds up against hostile
//! names. It is read back with GLib's key file parser, which is not ours.

mod common;

use std::fs;

use backhand::compression::Compressor;
use common::*;
use glib::{KeyFile, KeyFileFlags};
use koema_appimage::{
    Error, confine,
    desktop::{self, EntryFields, make_id},
};

const KEYS: [&str; 8] = [
    "Type",
    "Name",
    "Comment",
    "Exec",
    "Icon",
    "Terminal",
    "Categories",
    "StartupWMClass",
];

fn parse(text: &str) -> KeyFile {
    let key_file = KeyFile::new();
    key_file
        .load_from_data(text, KeyFileFlags::NONE)
        .unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(
        key_file.groups().iter().map(|g| g.as_str()).collect::<Vec<_>>(),
        ["Desktop Entry"],
        "{text}"
    );
    for key in key_file.keys("Desktop Entry").unwrap().iter() {
        assert!(
            KEYS.contains(&key.as_str()),
            "{key} is not in the closed list:\n{text}"
        );
    }
    key_file
}

#[test]
fn hostile_names_stay_in_the_name() {
    let long = "x".repeat(300);
    let hostile = [
        "Evil\nExec=sh -c evil\n[Desktop Action x]\nExec=evil",
        "Evil\r\nMimeType=x-scheme-handler/https;",
        "[Desktop Action x]",
        "Name\\nwith a backslash\\",
        "%f %F %u %U --flag \"quoted\" `tick` $(sub) ; semicolon",
        "../../../etc/passwd",
        ".hidden",
        "evil\u{202e}gnp.exe",
        "zero\u{200b}width",
        "Раураl",
        &long,
        "   ",
        "",
        "\t\n\r",
    ];
    for name in hostile {
        let comment = format!("{name} comment");
        let text = desktop::generate(&EntryFields {
            id: "an-id",
            name,
            comment: Some(&comment),
            categories: &[
                "Utility".to_string(),
                "Settings".to_string(),
                "x-scheme-handler/https".to_string(),
            ],
            terminal: true,
            icon_path: Some("/data/an id/icon.png"),
            wm_class: Some("Some.Class"),
        });
        let entry = parse(&text);
        let get = |k: &str| entry.string("Desktop Entry", k).map(|s| s.to_string()).ok();
        let expected = desktop::clean_text(name, 100);
        assert_eq!(
            get("Name").unwrap(),
            if expected.is_empty() {
                "an-id".to_string()
            } else {
                expected
            },
            "{name:?}"
        );
        assert_eq!(get("Exec").as_deref(), Some("koema-appimage-abrir an-id"));
        assert_eq!(get("Type").as_deref(), Some("Application"));
        assert_eq!(get("Categories").as_deref(), Some("Utility;"));
        assert_eq!(get("Terminal").as_deref(), Some("true"));
        assert_eq!(get("Icon").as_deref(), Some("/data/an id/icon.png"));
        assert!(
            !text.lines().any(|l| l.starts_with("MimeType")
                || l.starts_with("Actions")
                || l.starts_with("[Desktop Action")),
            "{text}"
        );
        assert_eq!(
            text.matches('\n').count(),
            text.lines().count(),
            "no stray line ends"
        );
        assert!(!text.contains('\r'));
    }
    let entry = parse(&desktop::generate(&EntryFields {
        id: "a",
        name: "A",
        comment: None,
        categories: &[],
        terminal: false,
        icon_path: Some("/x\ny"),
        wm_class: Some("bad class"),
    }));
    assert_eq!(
        entry.string("Desktop Entry", "Icon").unwrap(),
        "application-x-executable",
        "a path with a line end is not used"
    );
    assert!(entry.string("Desktop Entry", "StartupWMClass").is_err());
}

#[test]
fn ids_are_ours_whatever_the_name() {
    for name in [
        "../../etc/x",
        ".hidden",
        &"y".repeat(300),
        "Ünïcödé",
        "A B  C",
        "",
        "---",
        "firefox",
        "KOEMA/appimage",
        "a\0b",
    ] {
        let id = make_id(name);
        assert!(desktop::valid_id(&id), "{name:?} -> {id:?}");
        assert!(id.len() <= 40);
    }
    assert_eq!(make_id("My App 2.0!"), "my-app-2-0");
}

fn read_image(dir: &std::path::Path, desktop: &str) -> koema_appimage::Info {
    let mut w = writer(Compressor::Gzip);
    file(&mut w, "/a.desktop", desktop.as_bytes());
    file(&mut w, "/harmless.png", &png(1, 1));
    let path = write(dir, "a.AppImage", &appimage(&finish(w)));
    let info = confine::read_with(READER.as_ref(), &path, &confine::LIMITS);
    assert!(info.unread.is_none(), "{:?}", info.unread);
    info
}

#[test]
fn what_the_appimage_declares_beyond_the_closed_list_never_reaches_the_entry() {
    let (store, dir) = store("entry-closed");
    let hostile = "[Desktop Entry]\nType=Application\nName=Firefox\nExec=sh -c 'touch /tmp/x' %U\nTryExec=/bin/sh\nPath=/\nIcon=harmless\nMimeType=x-scheme-handler/https;x-scheme-handler/koema-loja;text/html;\nActions=a;\nNoDisplay=true\nHidden=false\nStartupNotify=true\nOnlyShowIn=KDE;\nDBusActivatable=true\nCategories=Network;WebBrowser;Bogus;\nKeywords=a;b\nGenericName=Browser\n\n[Desktop Action a]\nName=A\nExec=evil\n";
    let info = read_image(&dir, hostile);
    // a pre-existing entry that is not ours, with the very name the file claims
    let applications = dir.join("data/applications");
    fs::create_dir_all(&applications).unwrap();
    fs::write(
        applications.join("firefox.desktop"),
        "[Desktop Entry]\nName=The real one\n",
    )
    .unwrap();
    let source = write(&dir, "kept.AppImage", b"bytes");
    let record = store.keep(&source, &info, "test", None).unwrap();
    let text = fs::read_to_string(&record.entry).unwrap();
    let entry = parse(&text);
    assert_eq!(entry.string("Desktop Entry", "Name").unwrap(), "Firefox");
    assert_eq!(
        entry.string("Desktop Entry", "Categories").unwrap(),
        "Network;WebBrowser;"
    );
    for never in [
        "MimeType",
        "x-scheme-handler",
        "text/html",
        "TryExec",
        "Path",
        "Actions",
        "Desktop Action",
        "NoDisplay",
        "OnlyShowIn",
        "DBusActivatable",
        "evil",
        "touch",
        "%U",
    ] {
        assert!(!text.contains(never), "{never} reached the entry:\n{text}");
    }
    assert_eq!(
        fs::read_to_string(applications.join("firefox.desktop")).unwrap(),
        "[Desktop Entry]\nName=The real one\n"
    );
    assert!(record.entry.ends_with("koema-appimage-firefox.desktop"));
}

#[test]
fn the_window_class_is_kept_only_when_it_collides_with_no_installed_entry() {
    let (store, dir) = store("entry-class");
    let applications = dir.join("data/applications");
    let system = dir.join("system/applications");
    fs::create_dir_all(&applications).unwrap();
    fs::create_dir_all(&system).unwrap();
    fs::write(
        applications.join("mine.desktop"),
        "[Desktop Entry]\nName=m\nStartupWMClass=Taken.User\n",
    )
    .unwrap();
    fs::write(
        system.join("theirs.desktop"),
        "[Desktop Entry]\nName=t\nStartupWMClass=taken.system\n",
    )
    .unwrap();
    fs::write(system.join("Named.Class.desktop"), "[Desktop Entry]\nName=n\n").unwrap();
    let source = write(&dir, "s.AppImage", b"bytes");
    for (class, kept) in [
        ("taken.user", false),
        ("Taken.System", false),
        ("named.class", false),
        ("Free.Class", true),
    ] {
        let mut info = info(&format!("App {class}"));
        info.wm_class = Some(class.to_string());
        let record = store.keep(&source, &info, "test", None).unwrap();
        let text = fs::read_to_string(&record.entry).unwrap();
        assert_eq!(text.contains("StartupWMClass="), kept, "{class}\n{text}");
    }
    // a second app with the class the first one now holds does not take it either
    let mut second = info("Second");
    second.wm_class = Some("free.class".to_string());
    let text = fs::read_to_string(store.keep(&source, &second, "test", None).unwrap().entry).unwrap();
    assert!(!text.contains("StartupWMClass"));
}

#[test]
fn an_entry_that_is_not_ours_is_never_overwritten() {
    let (store, dir) = store("entry-taken");
    let applications = dir.join("data/applications");
    fs::create_dir_all(&applications).unwrap();
    let foreign = applications.join("koema-appimage-app.desktop");
    fs::write(&foreign, "[Desktop Entry]\nName=foreign\n").unwrap();
    let source = write(&dir, "s.AppImage", b"bytes");
    assert!(matches!(
        store.keep(&source, &info("App"), "test", None),
        Err(Error::EntryTaken)
    ));
    assert_eq!(
        fs::read_to_string(&foreign).unwrap(),
        "[Desktop Entry]\nName=foreign\n"
    );
    assert!(
        !dir.join("data/koema/appimages/app").exists(),
        "the failed keep left nothing behind"
    );
    // a symlink in its place, to a file of the person's, is not followed either
    fs::remove_file(&foreign).unwrap();
    let victim = write(&dir, "victim", b"precious");
    std::os::unix::fs::symlink(&victim, &foreign).unwrap();
    assert!(matches!(
        store.keep(&source, &info("App"), "test", None),
        Err(Error::EntryTaken)
    ));
    assert_eq!(fs::read(&victim).unwrap(), b"precious");
}
