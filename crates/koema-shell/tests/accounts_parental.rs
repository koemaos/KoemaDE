//! The Controle parental of an account, against a fake AccountsService with malcontent's interface
//! on a private D-Bus bus that each test starts and stops, and against the real `libmalcontent`
//! (through its Python binding, when it is there) reading what was written. Nothing here reads
//! `DBUS_SYSTEM_BUS_ADDRESS`: the accounts of whoever runs the tests are never asked anything,
//! and never changed.

#[allow(dead_code)]
mod private_accounts;
#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;

use std::{
    cell::Cell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use gio::prelude::*;
use glib::variant::ToVariant;
use koema_shell::accounts::parental::{AGES, Control, Limits, SHOW_UNRATED, Source};
use private_accounts::{Accounts, PARENTAL};
use private_bus::Bus;

const ADMIN: u32 = 1000;
const CHILD: u32 = 1001;

fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn icons(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("icons-parental-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The service with maria (1000, administrator) and joao (1001, common) who has malcontent's
/// interface, and a source following joao.
fn open(name: &str) -> (Bus, Accounts, Source, Rc<Cell<u32>>) {
    let bus = Bus::start(name);
    let accounts = Accounts::start(&bus.address, ADMIN, "maria", "Maria Souza", true, &icons(name));
    accounts.add_user(CHILD, "joao", "Joao Lima", false);
    accounts.enable_parental(CHILD);
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let source = Source::start(Some(&bus.connect()), CHILD, move |_| count.set(count.get() + 1));
    (bus, accounts, source, notified)
}

fn limits(source: &Source) -> Limits {
    match source.control() {
        Control::Limits(limits) => limits,
        other => panic!("limits expected, got {other:?}"),
    }
}

fn ready(context: &glib::MainContext, source: &Source) {
    until(context, "the first answer", || {
        source.ready() && source.control() != Control::Unreadable
    });
}

fn desktop(name: &str, lines: &str) -> gio::AppInfo {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("apps-parental");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{name}.desktop"));
    std::fs::write(
        &file,
        format!("[Desktop Entry]\nType=Application\nName={name}\n{lines}\n"),
    )
    .unwrap();
    gio_unix::DesktopAppInfo::from_filename(&file).unwrap().upcast()
}

fn ratings(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn an_account_nobody_limited_has_no_limit() {
    in_own_context(|context| {
        let (_bus, _accounts, source, _) = open("parental-default");
        assert!(!source.ready());
        ready(context, &source);
        let free = limits(&source);
        assert_eq!(free, Limits::default());
        assert!(!free.controlled());
        assert_eq!((free.age(), free.may_install()), (None, true));
        let control = source.control();
        assert!(control.allows_outside_sources() && control.may_install());
        assert!(control.allows_rating(None) && control.allows(&desktop("free", "Exec=sh")));
    });
}

#[test]
fn every_age_is_written_as_the_oars_values_malcontent_itself_writes_and_read_back() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("parental-ages");
        ready(context, &source);
        for age in AGES {
            let mut wanted = limits(&source);
            wanted.set_age(Some(age));
            assert_eq!(wanted.age(), Some(age));
            source.set(&wanted);
            until(context, "the age kept", || limits(&source).age() == Some(age));
            let (kind, oars) = accounts
                .parental(CHILD, "OarsFilter")
                .and_then(|value| value.get::<(String, HashMap<String, String>)>())
                .unwrap();
            // libappstream's table has 28 sections, and the values follow it
            assert_eq!((kind.as_str(), oars.len()), ("oars-1.1", 28));
            let at = |section: &str| oars[section].as_str();
            match age {
                // libappstream's table lets social-info be mild at any age
                0 => assert!(
                    oars.iter()
                        .all(|(id, value)| value == if id == "social-info" { "mild" } else { "none" })
                ),
                12 => assert_eq!(
                    (
                        at("violence-cartoon"),
                        at("sex-nudity"),
                        at("sex-themes"),
                        at("social-info")
                    ),
                    ("intense", "mild", "none", "mild")
                ),
                18 => assert!(oars.values().all(|value| value == "intense")),
                _ => {}
            }
        }
        // no age: the dictionary is empty, which is "no filtering"
        let mut wanted = limits(&source);
        wanted.set_age(None);
        source.set(&wanted);
        until(context, "no age", || limits(&source).age().is_none());
        assert_eq!(
            accounts.script.lock().unwrap().interactive.len(),
            0,
            "no account change here"
        );
    });
}

#[test]
fn what_is_written_is_only_what_differs_the_filter_last_and_with_the_password_allowed() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("parental-write");
        ready(context, &source);
        let mut wanted = limits(&source);
        wanted.set_age(Some(10));
        wanted.install = false;
        wanted.list = vec!["/usr/bin/sh".into()];
        wanted.show_unrated = true;
        source.set(&wanted);
        until(context, "everything kept", || limits(&source) == wanted);
        let sets = accounts.script.lock().unwrap().sets.clone();
        let names: Vec<&str> = sets.iter().map(|(_, name, _)| name.as_str()).collect();
        assert_eq!(names, ["OarsFilter", "AllowUserInstallation", "AppFilter"]);
        assert!(
            sets.iter()
                .all(|(path, _, interactive)| path.ends_with("User1001") && *interactive)
        );
        // the unrated switch is the list's last entry, where the other readers pass it by
        let (allow, list) = accounts
            .parental(CHILD, "AppFilter")
            .and_then(|v| v.get::<(bool, Vec<String>)>())
            .unwrap();
        assert_eq!(
            (allow, list),
            (false, vec!["/usr/bin/sh".to_owned(), SHOW_UNRATED.to_owned()])
        );
        // writing the same again asks nothing
        source.set(&wanted);
        until(context, "settled", || true);
        assert_eq!(accounts.script.lock().unwrap().sets.len(), 3);
    });
}

#[test]
fn the_unrated_marker_is_written_only_with_an_age() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("parental-marker");
        ready(context, &source);
        let mut wanted = limits(&source);
        wanted.list = vec!["/usr/bin/sh".into()];
        wanted.show_unrated = true;
        source.set(&wanted);
        until(context, "the list kept", || {
            limits(&source).list == ["/usr/bin/sh"]
        });
        // alone it would make malcontent's `is_enabled` and ours disagree: not written
        let (_, list) = accounts
            .parental(CHILD, "AppFilter")
            .and_then(|v| v.get::<(bool, Vec<String>)>())
            .unwrap();
        assert_eq!(list, ["/usr/bin/sh"]);
        assert!(!limits(&source).show_unrated);
        // with an age it is
        wanted.set_age(Some(10));
        source.set(&wanted);
        until(context, "the marker kept", || limits(&source).show_unrated);
    });
}

#[test]
fn a_refused_password_changes_nothing_and_says_so() {
    in_own_context(|context| {
        let (_bus, accounts, source, notified) = open("parental-refused");
        ready(context, &source);
        accounts.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
        let mut wanted = limits(&source);
        wanted.set_age(Some(10));
        source.set(&wanted);
        until(context, "the refusal said", || source.error().is_some());
        assert!(source.error().unwrap().contains("não autorizou"));
        assert_eq!(limits(&source), Limits::default());
        assert_eq!(
            accounts.script.lock().unwrap().sets.len(),
            1,
            "the first refusal stops the rest"
        );
        // the next try clears the sentence
        accounts.script.lock().unwrap().refused = None;
        let before = notified.get();
        source.set(&wanted);
        until(context, "kept", || limits(&source).age() == Some(10));
        assert!(source.error().is_none() && notified.get() > before);
    });
}

#[test]
fn the_values_of_the_service_are_read_as_libmalcontent_reads_them() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("parental-values");
        ready(context, &source);
        let list = vec![
            "/usr/bin/sh".to_owned(),
            "app/org.example.Game/x86_64/stable".to_owned(),
            SHOW_UNRATED.to_owned(),
        ];
        accounts.set_parental_elsewhere(CHILD, "AppFilter", (false, list).to_variant());
        accounts.set_parental_elsewhere(CHILD, "AllowUserInstallation", false.to_variant());
        accounts.set_parental_elsewhere(CHILD, "AllowSystemInstallation", false.to_variant());
        let oars: HashMap<String, String> = [("violence-cartoon".to_owned(), "mild".to_owned())]
            .into_iter()
            .collect();
        accounts.set_parental_elsewhere(CHILD, "OarsFilter", ("oars-1.0", oars).to_variant());
        until(context, "followed", || limits(&source).controlled());
        let read = limits(&source);
        assert_eq!(read.list, ["/usr/bin/sh", "app/org.example.Game/x86_64/stable"]);
        assert!(read.show_unrated && !read.install && !read.install_system && !read.allowlist);
        // a dictionary that is stricter than every age is "L"
        assert_eq!(read.age(), Some(0));
        assert!(!source.control().may_install() && !source.control().allows_outside_sources());
        // malcontent's own program may set an allowlist
        accounts.set_parental_elsewhere(
            CHILD,
            "AppFilter",
            (true, vec!["/usr/bin/sh".to_owned()]).to_variant(),
        );
        until(context, "the allowlist", || limits(&source).allowlist);
        assert!(source.control().allows(&desktop("sh-app", "Exec=sh")));
        assert!(!source.control().allows(&desktop("cat-app", "Exec=cat")));
    });
}

#[test]
fn an_administrator_cannot_be_controlled_and_the_change_is_followed() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("parental-admin");
        ready(context, &source);
        let mut wanted = limits(&source);
        wanted.set_age(Some(0));
        wanted.install = false;
        source.set(&wanted);
        until(context, "controlled", || source.control().controlled());
        accounts.promote_user_elsewhere(CHILD, true);
        until(context, "free as an administrator", || {
            !source.control().controlled()
        });
        assert!(source.control().may_install());
        accounts.promote_user_elsewhere(CHILD, false);
        until(context, "controlled again", || source.control().controlled());
    });
}

#[test]
fn no_service_no_interface_and_unreadable_answers_are_told_apart() {
    in_own_context(|context| {
        // no bus: no service, no control
        let none = Source::start(None, CHILD, |_| {});
        assert!(none.ready());
        assert_eq!(none.control(), Control::NoService);
        assert!(none.control().allows_outside_sources());

        // a service with no such account: the same
        let (bus, accounts, _, _) = open("parental-absent");
        let other = Source::start(Some(&bus.connect()), 4242, |_| {});
        until(context, "the answer", || other.ready());
        assert_eq!(other.control(), Control::NoService);

        // the account has no interface files: no control, and it says which
        accounts.add_user(1002, "ana", "Ana", false);
        let bare = Source::start(Some(&bus.connect()), 1002, |_| {});
        until(context, "the answer", || {
            bare.ready() && bare.control() != Control::Unreadable
        });
        assert_eq!(bare.control(), Control::NoInterface);
        assert!(bare.control().allows_outside_sources() && bare.control().may_install());

        // the answers of a service that is hostile or broken: the strictest, never none
        let child = Source::start(Some(&bus.connect()), CHILD, |_| {});
        let hostile = |body: glib::Variant| {
            accounts.script.lock().unwrap().answer = Some(body);
            child.refresh();
            until(context, "the hostile answer", || {
                child.control() == Control::Unreadable
            });
        };
        let mut script = |error: &'static str| {
            let mut script = accounts.script.lock().unwrap();
            script.answer = None;
            script.get_error = Some(error);
        };
        let one = |name: &str, value: glib::Variant| {
            glib::Variant::tuple_from_iter([HashMap::from([(
                name.to_owned(),
                glib::Variant::from_variant(&value),
            )])
            .to_variant()])
        };
        ready(context, &child);
        assert_eq!(child.control(), Control::Limits(Limits::default()));
        // another type; a property of another shape; an unknown rating kind; a flag that is no flag
        hostile(one("AppFilter", "no list".to_variant()));
        hostile(one("AppFilter", (true, 7u32).to_variant()));
        hostile(glib::Variant::tuple_from_iter([
            glib::VariantDict::new(None).end()
        ]));
        hostile(glib::Variant::tuple_from_iter([
            HashMap::<String, glib::Variant>::from([
                (
                    "AppFilter".to_owned(),
                    (false, Vec::<String>::new()).to_variant().to_variant(),
                ),
                (
                    "OarsFilter".to_owned(),
                    ("oars-9.9", HashMap::<String, String>::new())
                        .to_variant()
                        .to_variant(),
                ),
            ])
            .to_variant(),
        ]));
        hostile(glib::Variant::tuple_from_iter([
            HashMap::<String, glib::Variant>::from([
                (
                    "AppFilter".to_owned(),
                    (false, Vec::<String>::new()).to_variant().to_variant(),
                ),
                (
                    "AllowUserInstallation".to_owned(),
                    "yes".to_variant().to_variant(),
                ),
            ])
            .to_variant(),
        ]));
        let strict = child.control();
        assert!(!strict.may_install() && !strict.allows_outside_sources());
        assert!(!strict.allows_rating(None));
        assert!(!strict.allows_rating(Some(&ratings(&[("violence-cartoon", "mild")]))));
        assert!(
            strict.allows_rating(Some(&ratings(&[]))),
            "an app rated clean passes even the strictest"
        );
        assert!(!strict.allows(&desktop("any", "Exec=sh")));
        // the reading denied, or the service failing, is as strict; "no such interface" is no control
        script("org.freedesktop.DBus.Error.AccessDenied");
        child.refresh();
        until(context, "denied", || child.control() == Control::Unreadable);
        script("org.freedesktop.DBus.Error.InvalidArgs");
        child.refresh();
        until(context, "no interface", || {
            child.control() == Control::NoInterface
        });
        script("org.freedesktop.DBus.Error.UnknownInterface");
        child.refresh();
        until(context, "no interface", || {
            child.control() == Control::NoInterface
        });
        script("org.freedesktop.Accounts.User.UnknownInterface");
        child.refresh();
        until(context, "no interface", || {
            child.control() == Control::NoInterface
        });
        script("org.freedesktop.DBus.Error.NoMemory");
        child.refresh();
        until(context, "failing", || child.control() == Control::Unreadable);
        // but for an administrator, whom nothing controls
        accounts.promote_user_elsewhere(CHILD, true);
        until(context, "free as an administrator", || child.control() == Control::Limits(Limits::default()));
    });
}

#[test]
fn the_service_leaving_is_followed() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("parental-service");
        ready(context, &source);
        let mut wanted = limits(&source);
        wanted.set_age(Some(10));
        source.set(&wanted);
        until(context, "controlled", || source.control().controlled());
        accounts.service.quit();
        until(context, "the service gone", || {
            source.control() == Control::NoService
        });
    });
}

#[test]
fn an_app_is_blocked_by_its_program_and_by_its_flatpak_id_and_let_go_again() {
    let plain = desktop("plain", "Exec=sh -c true");
    let flatpak = desktop(
        "flatpak",
        "Exec=sh -c true\nX-Flatpak=org.example.Game\nX-Flatpak-RenamedFrom=old.example.Game.desktop;",
    );
    let other = desktop("other", "Exec=cat");
    let mut free = Limits::default();
    assert!(free.allows(&plain) && free.allows(&flatpak));
    // a program is blocked by its path
    free.block(&plain);
    assert!(!free.allows(&plain) && free.allows(&other));
    let path = free.list[0].clone();
    assert!(path.starts_with('/') && path.ends_with("/sh") && !path.contains(".."));
    free.unblock(&plain);
    assert!(free.list.is_empty() && free.allows(&plain));
    // a Flatpak app is blocked by its ref alone: its program is `flatpak run`, which every Flatpak
    // app shares, and a path in the list would block all of them (and the plain ones that use it)
    let second = desktop("flatpak2", "Exec=sh -c true\nX-Flatpak=org.example.Other");
    free.block(&flatpak);
    assert_eq!(
        free.list,
        [format!("app/org.example.Game/{}/stable", std::env::consts::ARCH)]
    );
    assert!(!free.allows(&flatpak) && free.allows(&second) && free.allows(&plain));
    free.unblock(&flatpak);
    assert!(free.list.is_empty());
    // where the app file really is says the arch and the branch, behind the exports' links
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("flatpak-parental");
    let _ = std::fs::remove_dir_all(&root);
    let deploy = root.join("app/org.example.Nest/x86_64/beta/0123/export/share/applications");
    std::fs::create_dir_all(&deploy).unwrap();
    std::fs::write(
        deploy.join("org.example.Nest.desktop"),
        "[Desktop Entry]\nType=Application\nName=Nest\nExec=sh\nX-Flatpak=org.example.Nest\n",
    )
    .unwrap();
    let exports = root.join("exports/share/applications");
    std::fs::create_dir_all(&exports).unwrap();
    std::os::unix::fs::symlink(
        deploy.join("org.example.Nest.desktop"),
        exports.join("org.example.Nest.desktop"),
    )
    .unwrap();
    let nest: gio::AppInfo =
        gio_unix::DesktopAppInfo::from_filename(exports.join("org.example.Nest.desktop"))
            .unwrap()
            .upcast();
    free.block(&nest);
    assert_eq!(free.list, ["app/org.example.Nest/x86_64/beta"]);
    // a Flatpak ref blocks by the id, in any arch and branch, and the old ids count
    let mut by_ref = Limits {
        list: vec!["app/org.example.Game/aarch64/beta".into()],
        ..Limits::default()
    };
    assert!(!by_ref.allows(&flatpak) && by_ref.allows(&plain));
    by_ref.list = vec!["app/old.example.Game/x86_64/stable".into()];
    assert!(!by_ref.allows(&flatpak));
    by_ref.unblock(&flatpak);
    assert!(by_ref.list.is_empty());
    // a ref that is not a ref, and a path that is not absolute, block nothing
    by_ref.list = vec![
        "org.example.Game".into(),
        "sh".into(),
        "app/org.example.Game".into(),
    ];
    assert!(by_ref.allows(&flatpak) && by_ref.allows(&plain));
    // a content type blocks what opens it
    let opener = desktop("opener", "Exec=cat\nMimeType=text/x-hostile;");
    let by_type = Limits {
        list: vec!["text/x-hostile".into()],
        ..Limits::default()
    };
    assert!(!by_type.allows(&opener) && by_type.allows(&other));
}

#[test]
fn an_app_is_shown_as_flatpak_itself_checks_its_ratings_with_the_unrated_ones_as_asked() {
    let mut child = Limits::default();
    child.set_age(Some(10));
    let clean = ratings(&[]);
    // the AppStream catalogue gives values by section; one missing is "none"
    assert!(child.allows_rating(Some(&clean)));
    assert!(child.allows_rating(Some(&ratings(&[
        ("violence-cartoon", "moderate"),
        ("sex-nudity", "none")
    ]))));
    // at 10: violence-cartoon may be intense, sex-nudity (12/14/14) only none, language-profanity (8/11/14) mild
    assert!(!child.allows_rating(Some(&ratings(&[("sex-nudity", "mild")]))));
    assert!(child.allows_rating(Some(&ratings(&[("language-profanity", "mild")]))));
    assert!(!child.allows_rating(Some(&ratings(&[("language-profanity", "moderate")]))));
    // a value that is not one the standard has is unknown, and unknown against known fails
    assert!(!child.allows_rating(Some(&ratings(&[("violence-cartoon", "extreme")]))));
    // no rating at all: hidden, unless the account may see them
    assert!(!child.allows_rating(None));
    child.show_unrated = true;
    assert!(child.allows_rating(None));
    // no age, no filtering, rated or not
    child.set_age(None);
    child.show_unrated = false;
    assert!(child.allows_rating(None) && child.allows_rating(Some(&ratings(&[("sex-nudity", "intense")]))));
    // L: everything must be none
    child.set_age(Some(0));
    assert!(child.allows_rating(Some(&ratings(&[("sex-nudity", "none")]))));
    assert!(!child.allows_rating(Some(&ratings(&[("violence-cartoon", "mild")]))));
}

fn rated(entry: &str, pairs: &[(&str, &str)]) -> koema_shell::loja_index::Record {
    koema_shell::loja_index::Record {
        id: format!("org.example.{entry}"),
        package: entry.into(),
        name: entry.into(),
        summary: String::new(),
        words: String::new(),
        icon: String::new(),
        icon_name: String::new(),
        flatpak: false,
        rating: (!pairs.is_empty()).then(|| pairs.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()),
        entry: entry.into(),
    }
}

#[test]
fn an_installed_app_above_the_age_is_not_allowed_and_one_the_index_does_not_know_or_rate_stays() {
    let mild = [("sex-nudity", "mild")];
    koema_shell::accounts::parental::set_ages(&[
        rated("adulto", &mild),
        rated("livre", &[("sex-nudity", "none")]),
        rated("semnota", &[]),
    ], &[]);
    let (adult, free, unrated, unknown) = (
        desktop("adulto", "Exec=false"),
        desktop("livre", "Exec=true"),
        desktop("semnota", "Exec=true"),
        desktop("desconhecido", "Exec=true"),
    );
    let mut limits = Limits::default();
    // no age: the index is not even looked at
    let free_for_all = Control::Limits(limits.clone());
    assert!(free_for_all.allows(&adult) && !free_for_all.has_age());
    limits.set_age(Some(10));
    let control = Control::Limits(limits.clone());
    assert!(control.has_age());
    assert!(!control.allows(&adult), "an app above the age stays in the Menu");
    assert!(control.allows(&free) && control.allows(&unrated) && control.allows(&unknown));
    // the strictest answer lets nothing through, whatever the index says
    assert!(!Control::Unreadable.allows(&free));
    // blocked by name stays blocked with no index at all, and with an index that says it is fine
    limits.block(&free);
    let blocked = Control::Limits(limits);
    koema_shell::accounts::parental::set_ages(&[], &[]);
    assert!(!blocked.allows(&free) && blocked.allows(&adult), "no index hides nothing by age");
    koema_shell::accounts::parental::set_ages(&[rated("livre", &[("sex-nudity", "none")])], &[]);
    assert!(!blocked.allows(&free));
}

#[test]
fn an_installed_flatpak_is_looked_up_by_its_flatpak_id_and_one_with_no_rating_follows_the_switch() {
    use koema_shell::loja_index::Aged;
    let aged = |id: &str, pairs: &[(&str, &str)]| Aged {
        id: id.into(),
        levels: pairs.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect(),
    };
    // Arch has `0ad` under its own entry and a mild rating; Flathub has the app by its Flatpak id
    koema_shell::accounts::parental::set_ages(
        &[rated("zeroad", &[("violence-realistic", "mild")]), rated("outro", &[("sex-nudity", "none")])],
        &[
            aged("com.play0ad.zeroad", &[("violence-realistic", "intense")]),
            aged("org.example.Livre", &[("sex-nudity", "none")]),
            aged("org.example.Mild", &[("violence-realistic", "mild")]),
        ],
    );
    let flat = |id: &str, entry: &str| desktop(entry, &format!("Exec=true\nX-Flatpak={id}"));
    let (only_flathub, free, mild, unknown) = (
        flat("com.play0ad.zeroad", "com.play0ad.zeroad"),
        flat("org.example.Livre", "org.example.Livre"),
        flat("org.example.Mild", "org.example.Mild"),
        flat("org.example.Ninguem", "org.example.Ninguem"),
    );
    // the entry `zeroad` of Arch says mild, the Flatpak id of Flathub says intense: the severe one counts
    let both = flat("com.play0ad.zeroad", "zeroad");
    let system_program = desktop("arquivos", "Exec=true");
    let mut limits = Limits::default();
    limits.set_age(Some(10));
    let control = Control::Limits(limits.clone());
    assert!(!control.allows(&only_flathub), "only Flathub knows it, and it is above the age");
    assert!(!control.allows(&both), "where both know it the most severe counts");
    assert!(control.allows(&free));
    assert!(!control.allows(&unknown), "no known rating: the switch is off");
    assert!(control.allows(&system_program), "a program of the system is not a Flatpak");
    limits.show_unrated = true;
    let shown = Control::Limits(limits.clone());
    assert!(shown.allows(&unknown) && !shown.allows(&only_flathub));
    // an age that lets the mild one through but not the intense one
    limits.set_age(Some(18));
    assert!(Control::Limits(limits.clone()).allows(&mild));
    // no age at all: nothing is read, nothing is hidden
    assert!(Control::Limits(Limits::default()).allows(&only_flathub));
    koema_shell::accounts::parental::set_ages(&[], &[]);
}

/// What libmalcontent says of the account `uid` on the bus at `address`, as one line of JSON.
const READER: &str = r#"
import gi, json, sys
gi.require_version('Malcontent', '0')
gi.require_version('Gio', '2.0')
from gi.repository import Malcontent, Gio
address, uid = sys.argv[1], int(sys.argv[2])
connection = Gio.DBusConnection.new_for_address_sync(
    address, Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None)
manager = Malcontent.Manager.new(connection)
mode = sys.argv[3]
if mode == 'write':
    builder = Malcontent.AppFilterBuilder.new()
    builder.set_oars_value('violence-cartoon', Malcontent.AppFilterOarsValue.MILD)
    builder.set_oars_value('sex-nudity', Malcontent.AppFilterOarsValue.NONE)
    builder.blocklist_path('/usr/bin/cat')
    builder.set_allow_user_installation(False)
    manager.set_app_filter(uid, builder.end(), Malcontent.ManagerSetValueFlags.NONE, None)
    print('{}')
    sys.exit(0)
f = manager.get_app_filter(uid, Malcontent.ManagerGetValueFlags.NONE, None)
print(json.dumps({
    'enabled': f.is_enabled(),
    'install': f.is_user_installation_allowed(),
    'sections': len(f.get_oars_sections()),
    'nudity': int(f.get_oars_value('sex-nudity')),
    'cartoon': int(f.get_oars_value('violence-cartoon')),
    'sh': f.is_path_allowed('/usr/bin/sh'),
    'cat': f.is_path_allowed('/usr/bin/cat'),
    'flatpak': f.is_flatpak_ref_allowed('app/org.example.Game/x86_64/stable'),
    'flatpak_app': f.is_flatpak_app_allowed('org.example.Game'),
    'other_flatpak': f.is_flatpak_app_allowed('org.example.Other'),
    'type': f.is_content_type_allowed('text/plain'),
}))
"#;

fn libmalcontent(address: &str, uid: u32, mode: &str) -> Option<serde_json_lite::Reading> {
    let out = std::process::Command::new("python3")
        .args(["-I", "-c", READER, address, &uid.to_string(), mode])
        .output()
        .ok()?;
    assert!(
        out.status.success(),
        "libmalcontent failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(serde_json_lite::Reading(String::from_utf8(out.stdout).unwrap()))
}

/// The line of JSON, read key by key (no JSON crate in this test).
mod serde_json_lite {
    pub struct Reading(pub String);
    impl Reading {
        pub fn get(&self, key: &str) -> String {
            let at = self
                .0
                .find(&format!("\"{key}\": "))
                .unwrap_or_else(|| panic!("{key} in {}", self.0));
            let rest = &self.0[at + key.len() + 4..];
            rest.split([',', '}']).next().unwrap().trim().to_owned()
        }
    }
}

fn python_has_libmalcontent() -> bool {
    std::process::Command::new("python3")
        .args(["-I", "-c", "import gi; gi.require_version('Malcontent', '0')"])
        .output()
        .is_ok_and(|out| out.status.success())
}

#[test]
fn libmalcontent_reads_what_we_wrote_the_marker_upsets_nothing_and_we_read_what_it_wrote() {
    if !python_has_libmalcontent() {
        eprintln!("libmalcontent's Python binding is not here: the round trip was not run");
        return;
    }
    in_own_context(|context| {
        let (bus, _accounts, source, _) = open("parental-roundtrip");
        ready(context, &source);
        let mut wanted = limits(&source);
        wanted.set_age(Some(12));
        wanted.install = false;
        wanted.list = vec!["/usr/bin/cat".into(), "app/org.example.Game/x86_64/stable".into()];
        wanted.show_unrated = true;
        source.set(&wanted);
        until(context, "kept", || limits(&source) == wanted);
        // the reader is blocking: it runs while the service answers on its own thread
        let address = bus.address.clone();
        let reading = std::thread::spawn(move || libmalcontent(&address, CHILD, "read"))
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(reading.get("enabled"), "true");
        assert_eq!(reading.get("install"), "false");
        assert_eq!(reading.get("sections"), "28");
        // 1 none, 2 mild, 3 moderate, 4 intense: at 12 sex-nudity is mild and violence-cartoon intense
        assert_eq!(
            (reading.get("nudity").as_str(), reading.get("cartoon").as_str()),
            ("2", "4")
        );
        assert_eq!(
            (reading.get("sh").as_str(), reading.get("cat").as_str()),
            ("true", "false")
        );
        assert_eq!(reading.get("flatpak"), "false");
        assert_eq!(reading.get("flatpak_app"), "false");
        assert_eq!(reading.get("other_flatpak"), "true");
        // the marker is no content type, nor a path, nor a ref: nothing else is blocked by it
        assert_eq!(reading.get("type"), "true");

        // what a marker among the OARS sections would do (why it is not kept there): it becomes a
        // 29th section for every reader, which Flatpak compares each app's rating with, and finds
        // an unknown value in
        let mut oars: HashMap<String, String> = wanted.oars.clone().into_iter().collect();
        oars.insert("x-koema-show-unrated".to_owned(), "yes".to_owned());
        _accounts.set_parental_elsewhere(CHILD, "OarsFilter", ("oars-1.1", oars).to_variant());
        let address = bus.address.clone();
        let odd = std::thread::spawn(move || libmalcontent(&address, CHILD, "read"))
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(odd.get("sections"), "29");

        // and the other way round: malcontent's own writing, read by us (it does not know the
        // marker, so the unrated apps go back to hidden, the safe side)
        let address = bus.address.clone();
        std::thread::spawn(move || libmalcontent(&address, CHILD, "write"))
            .join()
            .unwrap()
            .unwrap();
        until(context, "malcontent's write", || {
            limits(&source).list == ["/usr/bin/cat"]
        });
        let theirs = limits(&source);
        assert!(!theirs.show_unrated && !theirs.install);
        assert_eq!(theirs.oars["violence-cartoon"], "mild");
    });
}

#[test]
fn a_service_that_is_stuck_is_the_strictest_and_is_asked_again_until_it_is_back() {
    in_own_context(|context| {
        let (bus, accounts, _, _) = open("parental-stuck");
        accounts.script.lock().unwrap().stuck = true;
        let child = Source::start(Some(&bus.connect()), CHILD, |_| {});
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !done() {
                assert!(std::time::Instant::now() < end, "{what}");
                context.iteration(false);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        wait("no answer", &|| child.ready());
        assert_eq!(child.control(), Control::Unreadable, "stuck is not the same as absent");
        // it is back, and says nothing of it
        accounts.script.lock().unwrap().stuck = false;
        wait("asked again", &|| child.control() == Control::Limits(Limits::default()));
    });
}
