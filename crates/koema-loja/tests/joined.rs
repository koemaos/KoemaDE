//! Flathub's catalogue, the repositories' and the two joined into one card per app: made-up data,
//! hostile files included. The machine's own catalogues are read only by the `#[ignore]` tests,
//! which say where they were run.

#[allow(dead_code)]
mod fixture;

use std::path::{Path, PathBuf};

use koema_loja::{
    catalog::{self, Badge, Block, Error, Join},
    join::join,
    search::{self, AUR_MOST, AurHit, Index, Latest},
};

fn folder(name: &str) -> PathBuf {
    // the tests run at the same time and several ask for the same name: each call has a folder of its own
    static ASKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let asked = ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("loja-joined-{name}-{asked}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

/// A desktop application of a repository.
fn repo(id: &str, name: &str, package: &str, extra: &str) -> String {
    format!(
        "<component type=\"desktop-application\"><id>{id}</id><pkgname>{package}</pkgname><name>{}</name>\
         <summary>Resumo de {}</summary>{extra}</component>",
        esc(name),
        esc(name)
    )
}

/// An app of Flathub: `bundle` is what its `<bundle>` says (the id's own by default).
fn flat(id: &str, name: &str, extra: &str) -> String {
    let key = id.trim_end_matches(".desktop");
    format!(
        "<component type=\"desktop-application\"><id>{id}</id><name>{}</name><summary>Summary of {}</summary>\
         {extra}<bundle type=\"flatpak\" runtime=\"org.x.Platform/x86_64/1\">app/{key}/x86_64/stable</bundle></component>",
        esc(name),
        esc(name)
    )
}

const VERIFIED: &str = "<custom><value key=\"flathub::verification::verified\">true</value>\
    <value key=\"flathub::verification::method\">website</value>\
    <value key=\"flathub::verification::website\">gimp.org</value>\
    <value key=\"flathub::build::build_log_url\">https://builds.invalid/x</value></custom>";

fn write_repo(dir: &Path, origin: &str, components: &[String]) {
    let xml = format!("<?xml version=\"1.0\"?>\n<components version=\"1.0\" origin=\"{origin}\">\n{}\n</components>", components.concat());
    fixture::write_gz(&dir.join("xml").join(format!("{origin}.xml.gz")), &xml);
}

fn write_flatpak(dir: &Path, components: &[String]) {
    let xml = format!("<?xml version=\"1.0\"?>\n<components version=\"0.8\" origin=\"flatpak\">\n{}\n</components>", components.concat());
    fixture::write_gz(&dir.join("appstream.xml.gz"), &xml);
}

fn languages() -> Vec<String> {
    vec!["pt_BR".to_owned(), "pt".to_owned()]
}

fn flatpak_apps(name: &str, components: &[String]) -> catalog::Catalog {
    let dir = folder(name);
    write_flatpak(&dir, components);
    catalog::read_flatpak(&dir, &languages()).unwrap()
}

#[test]
fn flathub_gives_the_bundle_the_mark_the_icon_the_age_rating_and_the_claims() {
    let dir = folder("flathub-reads");
    let icons = dir.join("icons/128x128");
    std::fs::create_dir_all(&icons).unwrap();
    fixture::draw_icon(&icons.join("org.gimp.GIMP.png"), "GIMP");
    let gimp = flat(
        "org.gimp.GIMP",
        "GIMP",
        &format!(
            "<project_license>GPL-3.0-or-later</project_license>\
             <icon type=\"cached\" width=\"128\" height=\"128\">org.gimp.GIMP.png</icon>\
             <icon type=\"remote\" width=\"128\" height=\"128\">https://dl.flathub.invalid/x.png</icon>\
             <provides><id>gimp.desktop</id><mediatype>image/png</mediatype></provides><replaces><id>old.Gimp</id></replaces>\
             <content_rating type=\"oars-1.1\"><content_attribute id=\"violence-cartoon\">mild</content_attribute></content_rating>\
             <releases><release version=\"3.0.4\" date=\"2026-11-02\"/><release version=\"3.0.2\" date=\"2026-01-02\"/></releases>{VERIFIED}"
        ),
    );
    let by_login = flat(
        "io.github.u.App",
        "ByLogin",
        "<custom><value key=\"flathub::verification::verified\">true</value>\
         <value key=\"flathub::verification::method\">login_provider</value>\
         <value key=\"flathub::verification::login_name\">u</value>\
         <value key=\"flathub::verification::login_provider\">github</value></custom>",
    );
    let not_verified = flat("org.n.One", "NotVerified", "<custom><value key=\"flathub::verification::verified\">false</value></custom>");
    let nothing = flat("org.n.Two", "Nothing", "");
    let catalog = {
        write_flatpak(&dir, &[gimp, by_login, not_verified, nothing]);
        catalog::read_flatpak(&dir, &languages()).unwrap()
    };
    let app = |name: &str| catalog.apps.iter().find(|a| a.name == name).unwrap();
    let gimp = app("GIMP");
    let source = &gimp.sources[0];
    assert_eq!(source.badge, Badge::Flatpak);
    assert_eq!(source.bundle.as_ref().unwrap().reference, "app/org.gimp.GIMP/x86_64/stable");
    assert_eq!((source.bundle.as_ref().unwrap().branch.as_str(), source.bundle.as_ref().unwrap().arch.as_str()), ("stable", "x86_64"));
    assert_eq!(source.version.as_deref(), Some("3.0.4"));
    assert_eq!(source.license.as_deref(), Some("GPL-3.0-or-later"));
    assert_eq!(source.claims, ["gimp", "old.Gimp"]);
    assert_eq!(source.rating.as_ref().unwrap().levels, [("violence-cartoon".to_owned(), "mild".to_owned())]);
    let mark = gimp.verified().unwrap();
    assert_eq!((mark.method.as_str(), mark.by.as_str()), ("website", "gimp.org"));
    assert!(gimp.icon.as_ref().unwrap().ends_with("icons/128x128/org.gimp.GIMP.png"));
    assert!(gimp.package.is_empty() && gimp.sources.len() == 1);
    let login = app("ByLogin").verified().unwrap();
    assert_eq!((login.method.as_str(), login.by.as_str()), ("login_provider", "u (github)"));
    assert!(app("NotVerified").verified().is_none() && app("Nothing").verified().is_none());
    // every Flatpak source has a mark only if Flathub's file says so; the repositories' files never do
    let repos = folder("flathub-reads-repos");
    write_repo(&repos, "archlinux-arch-extra", &[repo("a.desktop", "A", "a", VERIFIED)]);
    let read = catalog::read(&repos, &[]).unwrap();
    assert!(read.apps[0].verified().is_none());
}

#[test]
fn a_component_that_points_at_another_apps_bundle_or_has_a_bad_one_is_left_out() {
    let comp = |id: &str, bundle: &str| {
        format!("<component type=\"desktop-application\"><id>{id}</id><name>{id}</name><bundle type=\"flatpak\">{bundle}</bundle></component>")
    };
    let kinds = [
        flat("org.good.One", "Good", ""),
        comp("org.gnome.Calculator", "app/org.evil.Other/x86_64/stable"),
        comp("org.dots.One", "app/org.dots.One/x86_64/../../etc"),
        comp("org.shape.One", "runtime/org.shape.One/x86_64/stable"),
        comp("org.shape.Two", "app/org.shape.Two/x86_64"),
        comp("org.shape.Three", "app/org.shape.Three/x86_64/stable/extra"),
        comp("org.space.One", "app/org.space.One/x86_64/sta ble"),
        comp("org.empty.One", ""),
        "<component type=\"desktop-application\"><id>org.nobundle.One</id><name>No</name></component>".to_owned(),
        "<component type=\"console-application\"><id>org.cli.One</id><name>Cli</name><bundle type=\"flatpak\">app/org.cli.One/x86_64/stable</bundle></component>".to_owned(),
        "<component type=\"desktop-application\"><id>org.dup.One</id><name>First</name><bundle type=\"flatpak\">app/org.dup.One/x86_64/stable</bundle></component>".to_owned(),
        "<component type=\"desktop-application\"><id>org.dup.One</id><name>Second</name><bundle type=\"flatpak\">app/org.dup.One/x86_64/beta</bundle></component>".to_owned(),
        // the old `.desktop` suffix of the id is the same app
        flat("org.suffix.One.desktop", "Suffix", ""),
    ];
    let catalog = flatpak_apps("bundles", &kinds);
    let mut names: Vec<&str> = catalog.apps.iter().map(|a| a.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["First", "Good", "Suffix"]);
    let dup = catalog.apps.iter().find(|a| a.name == "First").unwrap();
    assert_eq!(dup.sources[0].bundle.as_ref().unwrap().branch, "stable");
}

#[test]
fn a_file_broken_in_the_middle_or_missing_or_not_a_file_gives_no_apps_and_says_why() {
    let languages = languages();
    let dir = folder("broken");
    assert_eq!(catalog::read_flatpak(&dir, &languages).unwrap_err(), Error::Missing);
    let good = flat("org.a.One", "One", "");
    // a mismatched closing tag after good apps
    write_flatpak(&dir, &[good.clone(), "<component type=\"desktop-application\"><id>org.b.Two</id></name></component>".to_owned(), flat("org.c.Three", "Three", "")]);
    assert!(matches!(catalog::read_flatpak(&dir, &languages), Err(Error::Unreadable(_))));
    // cut in the middle of a component
    let xml = format!("<?xml version=\"1.0\"?><components origin=\"flatpak\">{good}<component type=\"desktop-application\"><id>org.cut");
    fixture::write_gz(&dir.join("appstream.xml.gz"), &xml);
    assert!(matches!(catalog::read_flatpak(&dir, &languages), Err(Error::Unreadable(_))));
    // gzip cut in the middle
    let whole = std::fs::read(dir.join("appstream.xml.gz")).unwrap();
    let mut big = String::from("<?xml version=\"1.0\"?><components origin=\"flatpak\">");
    for n in 0..300 {
        big += &flat(&format!("org.many.App{n}"), &format!("App {n}"), "<description><p>Some words to fill the file with text that does not compress well 0123456789</p></description>");
    }
    big += "</components>";
    fixture::write_gz(&dir.join("appstream.xml.gz"), &big);
    let whole_gz = std::fs::read(dir.join("appstream.xml.gz")).unwrap();
    assert_eq!(catalog::read_flatpak(&dir, &languages).unwrap().apps.len(), 300);
    std::fs::write(dir.join("appstream.xml.gz"), &whole_gz[..whole_gz.len() / 2]).unwrap();
    assert!(matches!(catalog::read_flatpak(&dir, &languages), Err(Error::Unreadable(_))));
    // not gzip at all, and empty
    std::fs::write(dir.join("appstream.xml.gz"), b"<components/>").unwrap();
    assert!(matches!(catalog::read_flatpak(&dir, &languages), Err(Error::Unreadable(_))));
    std::fs::write(dir.join("appstream.xml.gz"), b"").unwrap();
    assert!(catalog::read_flatpak(&dir, &languages).is_err());
    let _ = whole;
}

#[test]
fn a_text_of_five_megabytes_a_thousand_claims_and_absurd_numbers_do_not_grow_the_apps() {
    let huge = "palavra ".repeat(5 * 1024 * 1024 / 8);
    let claims: String = (0..1000).map(|n| format!("<id>org.claimed.App{n}</id>")).collect();
    let components = [
        flat(
            "org.huge.One",
            &huge,
            &format!(
                "<summary>{huge}</summary><description><p>{huge}</p><p>curto</p></description><provides>{claims}</provides>\
                 <releases><release version=\"{huge}\" timestamp=\"99999999999999999999999\"/><release version=\"1\" date=\"9999999-99-99\"/></releases>\
                 <content_rating type=\"oars-1.1\"><content_attribute id=\"x\">{huge}</content_attribute></content_rating>"
            ),
        ),
        flat("org.huge.Two", "Two", &format!("<developer><name>{}</name></developer>", "d".repeat(100_000))),
    ];
    let catalog = flatpak_apps("huge", &components);
    assert_eq!(catalog.apps.len(), 2);
    let one = catalog.apps.iter().find(|a| a.id == "org.huge.One").unwrap();
    assert!(one.name.chars().count() <= catalog::MAX_NAME);
    assert!(one.summary.chars().count() <= catalog::MAX_SUMMARY);
    assert!(one.description.iter().all(|b| b.text().chars().count() <= catalog::MAX_BLOCK));
    assert!(one.sources[0].claims.len() <= 16);
    assert!(one.releases.iter().all(|r| r.version.chars().count() <= catalog::MAX_NAME));
    assert!(one.rating.as_ref().unwrap().levels.iter().all(|(_, v)| v.chars().count() <= 16));
    let two = catalog.apps.iter().find(|a| a.id == "org.huge.Two").unwrap();
    assert!(two.developer.as_ref().unwrap().chars().count() <= catalog::MAX_NAME);
    assert!(matches!(one.description[0], Block::Paragraph(_)));
}

/// The scenario of the join: repositories and Flathub, with the traps.
fn scenario() -> (catalog::Catalog, catalog::Catalog) {
    let dir = folder("scenario");
    let extra = "archlinux-arch-extra";
    write_repo(
        &dir,
        extra,
        &[
            // by the same id, with the `.desktop` of the repository; its texts win
            repo("org.gimp.GIMP.desktop", "GIMP", "gimp", "<project_license>GPL-3.0+</project_license><releases><release version=\"3.0.2\"/></releases><screenshots><screenshot type=\"default\"><image>https://repo.invalid/1.png</image></screenshot></screenshots>"),
            // by a rename the repository declares
            repo("firefox.desktop", "Firefox", "firefox", "<provides><id>org.mozilla.firefox</id><binary>firefox</binary></provides>"),
            // the system calculator: a Flathub app that claims it must not take its card
            repo("org.gnome.Calculator.desktop", "Calculadora", "gnome-calculator", ""),
            // lacks what Flathub has
            {
                let mut c = repo("org.both.App", "Both", "both", "");
                c = c.replace("<summary>Resumo de Both</summary>", "");
                c
            },
            // claims two ids that Flathub has: ambiguous
            repo("old.app", "Old", "old", "<replaces><id>new.app</id><id>new.app2</id></replaces>"),
            // two repository apps claim one id: ambiguous
            repo("ra.desktop", "Ra", "ra", "<provides><id>shared.app</id></provides>"),
            repo("rb.desktop", "Rb", "rb", "<provides><id>shared.app</id></provides>"),
            // a claim of an id that exists exactly in Flathub: the exact one wins
            repo("thief.desktop", "Thief", "thief", "<provides><id>org.gimp.GIMP</id></provides>"),
            // both claim each other: the repository's claim joins them, once
            repo("mutual.a", "MutualA", "mutual-a", "<provides><id>mutual.b</id></provides>"),
            // nothing in Flathub
            repo("only.repo", "OnlyRepo", "only", ""),
        ],
    );
    let repos = catalog::read(&dir, &languages()).unwrap();
    let flatpak = flatpak_apps(
        "scenario-flathub",
        &[
            flat("org.gimp.GIMP", "GIMP (Flathub)", &format!("<project_license>GPL-3.0-or-later</project_license><releases><release version=\"3.0.4\"/></releases>{VERIFIED}")),
            flat("org.mozilla.firefox", "Firefox Flatpak", "<releases><release version=\"140\"/></releases>"),
            flat("evil.Calc", "Calculadora do mal", "<provides><id>org.gnome.Calculator</id></provides><replaces><id>gnome-calculator</id><id>org.gnome.Calculator.desktop</id></replaces>"),
            flat("org.both.App", "Both Flatpak", "<screenshots><screenshot type=\"default\"><image>https://fh.invalid/s.png</image></screenshot></screenshots><developer><name>Dev</name></developer>"),
            flat("new.app", "New", ""),
            flat("new.app2", "New2", ""),
            flat("shared.app", "Shared", ""),
            flat("mutual.b", "MutualB", "<provides><id>mutual.a</id></provides>"),
            // a Flathub app that says it is another card's app, which does not say so back
            flat("x.Flat", "Flat claims", "<provides><id>only.repo</id></provides><replaces><id>firefox</id></replaces>"),
            flat("only.flatpak", "OnlyFlat", ""),
        ],
    );
    (repos, flatpak)
}

#[test]
fn one_card_per_app_joined_by_the_id_alone_with_a_source_for_each() {
    let (repos, flatpak) = scenario();
    let (repo_count, flat_count) = (repos.apps.len(), flatpak.apps.len());
    let joined = join(repos, flatpak);
    let apps = &joined.catalog.apps;
    let card = |name: &str| apps.iter().find(|a| a.name == name).unwrap_or_else(|| panic!("{name}"));
    // 10 + 10 apps, 4 joined (gimp, firefox, both, mutual)
    assert_eq!((joined.by_id, joined.by_rename), (2, 2));
    assert_eq!(apps.len(), repo_count + flat_count - 4);
    let mut names: Vec<_> = apps.iter().map(|a| catalog::key(&a.id)).collect();
    let all = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all, "one card per id");
    assert!(apps.windows(2).all(|w| search::fold(&w[0].name) <= search::fold(&w[1].name)), "by name");

    // same id with `.desktop` on one side: the card is the repository's, its texts win, each source its own
    let gimp = card("GIMP");
    assert_eq!(gimp.id, "org.gimp.GIMP.desktop");
    assert_eq!(gimp.sources.len(), 2);
    let (a, f) = (&gimp.sources[0], &gimp.sources[1]);
    assert_eq!((a.badge, f.badge), (Badge::of_origin("archlinux-arch-extra"), Badge::Flatpak));
    assert_eq!(a.badge.label(), "Do Arch");
    assert_eq!((a.package.as_str(), a.version.as_deref(), a.license.as_deref()), ("gimp", Some("3.0.2"), Some("GPL-3.0+")));
    assert_eq!((f.version.as_deref(), f.license.as_deref(), f.joined), (Some("3.0.4"), Some("GPL-3.0-or-later"), Join::Id));
    assert_eq!(f.bundle.as_ref().unwrap().reference, "app/org.gimp.GIMP/x86_64/stable");
    assert_eq!(gimp.summary, "Resumo de GIMP");
    assert_eq!(gimp.license.as_deref(), Some("GPL-3.0+"));
    assert_eq!(gimp.screenshots, ["https://repo.invalid/1.png"]);
    assert!(gimp.verified().is_some(), "the mark is the Flatpak source's");
    assert_eq!(a.joined, Join::Id);
    assert_eq!(gimp.package, "gimp");

    // a rename the repository declares
    let firefox = card("Firefox");
    assert_eq!(firefox.sources.len(), 2);
    assert_eq!((firefox.sources[1].joined, firefox.sources[1].id.as_str()), (Join::Rename, "org.mozilla.firefox"));
    assert_eq!(firefox.sources[0].version, None);
    assert_eq!(firefox.sources[1].version.as_deref(), Some("140"));
    assert!(apps.iter().all(|a| a.name != "Firefox Flatpak"));

    // what the repository's lacks is filled from Flathub, field by field
    let both = card("Both");
    assert_eq!(both.summary, "Summary of Both Flatpak");
    assert_eq!(both.screenshots, ["https://fh.invalid/s.png"]);
    assert_eq!(both.developer.as_deref(), Some("Dev"));

    // a Flathub app that claims the system package's id is its own card, and the system's has one source
    let calc = card("Calculadora");
    assert_eq!(calc.sources.len(), 1);
    let evil = card("Calculadora do mal");
    assert_eq!((evil.sources.len(), evil.sources[0].badge), (1, Badge::Flatpak));
    assert!(evil.package.is_empty());

    // ambiguous: one repository app claiming two, two claiming one
    for name in ["Old", "Ra", "Rb", "Thief"] {
        assert_eq!(card(name).sources.len(), 1, "{name}");
    }
    for name in ["New", "New2", "Shared"] {
        assert_eq!(card(name).sources[0].badge, Badge::Flatpak, "{name}");
    }
    assert!(joined.ambiguous >= 3);

    // claimed by each other: one card, once
    let mutual = card("MutualA");
    assert_eq!((mutual.sources.len(), mutual.sources[1].id.as_str()), (2, "mutual.b"));
    assert!(apps.iter().all(|a| a.name != "MutualB"));

    // a Flathub claim is never a join
    assert_eq!(card("OnlyRepo").sources.len(), 1);
    assert_eq!(card("Flat claims").sources.len(), 1);
    assert_eq!(card("OnlyFlat").sources.len(), 1);

    // what installs a source is that source's own reference, never the card's id
    for app in apps {
        for source in &app.sources {
            match &source.bundle {
                Some(bundle) => assert_eq!(bundle.id, catalog::key(&source.id)),
                None => assert!(!source.package.is_empty()),
            }
        }
    }
}

#[test]
fn with_only_the_repositories_or_only_flathub_the_cards_are_what_each_file_says() {
    let (repos, flatpak) = scenario();
    let (repo_count, flat_count) = (repos.apps.len(), flatpak.apps.len());
    let only_repos = join(repos, catalog::Catalog::default());
    assert_eq!((only_repos.catalog.apps.len(), only_repos.by_id, only_repos.by_rename), (repo_count, 0, 0));
    assert!(only_repos.catalog.apps.iter().all(|a| a.sources.len() == 1 && !a.sources[0].is_flatpak()));
    let only_flat = join(catalog::Catalog::default(), flatpak);
    assert_eq!(only_flat.catalog.apps.len(), flat_count);
    // the window's own reading has one source for each app and the same fields as before
    let read = {
        let (repos, _) = scenario();
        repos
    };
    assert!(read.apps.iter().all(|a| a.sources.len() == 1 && a.sources[0].package == a.package && a.sources[0].id == a.id));
    // a repository id twice (`foo` and `foo.desktop`) is one card
    let twice = folder("twice");
    write_repo(&twice, "archlinux-arch-extra", &[repo("foo", "Foo", "foo", ""), repo("foo.desktop", "Foo Two", "foo2", "")]);
    let catalog = catalog::read(&twice, &[]).unwrap();
    assert_eq!(join(catalog, catalog::Catalog::default()).catalog.apps.len(), 1);
}

#[test]
fn the_badges_say_where_each_source_is_from() {
    assert_eq!(Badge::of_origin("archlinux-arch-core"), Badge::Arch);
    assert_eq!(Badge::of_origin("koemaos"), Badge::KoemaOs);
    assert_eq!(Badge::of_origin("koema"), Badge::KoemaOs);
    assert_eq!(Badge::of_origin("something"), Badge::Repository);
    assert_eq!(Badge::Arch.label(), "Do Arch");
    assert_eq!(Badge::KoemaOs.label(), "Do KoemaOS");
    assert_eq!(Badge::Flatpak.label(), "Flatpak");
    assert_eq!(Badge::Aur.label(), "AUR, receita da comunidade");
}

#[test]
fn the_search_finds_the_joined_apps_by_every_source_s_package_and_the_aur_group_is_the_rest() {
    let (repos, flatpak) = scenario();
    let joined = join(repos, flatpak);
    let apps = &joined.catalog.apps;
    let index = Index::new(apps);
    let found = |q: &str| index.search(q).iter().map(|h| apps[h.app].name.clone()).collect::<Vec<_>>();
    assert_eq!(found("firefox")[0], "Firefox");
    assert!(found("gimp").contains(&"GIMP".to_owned()));
    assert!(found("onlyf").contains(&"OnlyFlat".to_owned()));

    // the AUR is asked only when it is on and the text has three letters or more
    assert_eq!(search::aur_query("  fi  ", true), None);
    assert_eq!(search::aur_query("fir", false), None);
    assert_eq!(search::aur_query("  fire   fox ", true).as_deref(), Some("fire fox"));
    assert_eq!(search::aur_query(&"x".repeat(101), true), None);
    assert_eq!(search::aur_query("çãõ", true).as_deref(), Some("çãõ"));
    // the group leaves out what is an app already, orders by popularity, and has a limit
    let hit = |name: &str, popularity: f64, votes: u32| AurHit { name: name.into(), version: "1".into(), description: String::new(), votes, popularity };
    let mut hits = vec![hit("firefox", 9.0, 9), hit("gnome-calculator", 1.0, 1), hit("Gimp", 1.0, 1), hit("both", 1.0, 1), hit("flat", 1.0, 1), hit("Calc", 1.0, 1), hit("nova-one", 2.0, 5), hit("nova-two", 2.0, 7), hit("nova-one", 2.0, 5), hit("firefox-dev-bin", 0.5, 2)];
    hits.extend((0..50).map(|n| hit(&format!("many-{n:02}"), 0.0, 0)));
    let group = search::aur_group(hits, apps);
    let names: Vec<&str> = group.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(&names[..3], ["nova-two", "nova-one", "firefox-dev-bin"]);
    for gone in ["firefox", "gnome-calculator", "Gimp", "both", "flat", "Calc"] {
        assert!(!names.contains(&gone), "{gone}");
    }
    assert_eq!(names.iter().filter(|n| **n == "nova-one").count(), 1);
    assert_eq!(group.len(), AUR_MOST);
    // a late answer is known
    let latest = Latest::default();
    let first = latest.next();
    let second = latest.next();
    assert!(!latest.is_current(first) && latest.is_current(second));
}

/// Flathub-like XML of `count` apps with the weight of the real file (translations, keywords,
/// releases, screenshots).
fn like_flathub(count: usize) -> String {
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<components version=\"0.8\" origin=\"flatpak\">\n");
    let langs = ["pt", "pt_BR", "es", "fr", "de", "it", "ru", "ja", "zh_CN", "pl", "nl", "tr"];
    for n in 0..count {
        let id = format!("org.example{}.App{n}", n % 97);
        xml += &format!("<component type=\"desktop-application\">\n  <id>{id}</id>\n  <name>App {n} of the test</name>\n  <summary>A summary of the application number {n}</summary>\n");
        for lang in langs {
            xml += &format!("  <name xml:lang=\"{lang}\">App {n} traduzido {lang}</name>\n  <summary xml:lang=\"{lang}\">Resumo traduzido {n} {lang}</summary>\n");
        }
        xml += "  <project_license>GPL-3.0-or-later</project_license>\n  <description>\n";
        for p in 0..6 {
            xml += &format!("    <p>Paragraph {p} of the application {n}, with words enough to be about two hundred characters long, as the descriptions of real apps are, because they say what the app does.</p>\n");
            for lang in langs {
                xml += &format!("    <p xml:lang=\"{lang}\">Parágrafo {p} do aplicativo {n} em {lang}, com palavras suficientes para ter uns duzentos caracteres de comprimento, como as descrições dos aplicativos de verdade.</p>\n");
            }
        }
        xml += "  </description>\n  <categories><category>Utility</category><category>Network</category></categories>\n";
        for lang in ["C", "pt", "es", "fr", "de", "ja", "zh"] {
            xml += &format!("  <keywords xml:lang=\"{lang}\">{}</keywords>\n", (0..12).map(|k| format!("<keyword>kw{k}-{n}-{lang}</keyword>")).collect::<String>());
        }
        xml += "  <icon type=\"cached\" width=\"128\" height=\"128\">x.png</icon>\n  <icon type=\"remote\" width=\"128\" height=\"128\">https://dl.flathub.invalid/x.png</icon>\n";
        xml += "  <screenshots>\n";
        for s in 0..4 {
            xml += &format!("    <screenshot><image type=\"source\" width=\"1280\" height=\"720\">https://dl.flathub.invalid/{n}/{s}/orig.png</image><image type=\"thumbnail\" width=\"224\" height=\"126\">https://dl.flathub.invalid/{n}/{s}/t.png</image><caption>Caption {s}</caption></screenshot>\n");
        }
        xml += "  </screenshots>\n  <releases>\n";
        for r in 0..12 {
            xml += &format!("    <release version=\"{r}.{n}\" date=\"2026-0{}-1{}\"><description><p>Changes of release {r}: fixed things and added others.</p></description></release>\n", 1 + r % 9, r % 9);
        }
        xml += &format!("  </releases>\n  <content_rating type=\"oars-1.1\"><content_attribute id=\"violence-cartoon\">mild</content_attribute></content_rating>\n  {VERIFIED}\n  <bundle type=\"flatpak\" runtime=\"org.gnome.Platform/x86_64/51\">app/{id}/x86_64/stable</bundle>\n</component>\n");
    }
    xml + "</components>\n"
}

fn peak_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap_or(0)
}

fn measure(count: usize, name: &str) -> (usize, std::time::Duration, u64, u64, u64) {
    let dir = folder(name);
    let xml = like_flathub(count);
    let raw = xml.len() as u64;
    fixture::write_gz(&dir.join("appstream.xml.gz"), &xml);
    drop(xml);
    let gz = std::fs::metadata(dir.join("appstream.xml.gz")).unwrap().len();
    // the peak counts from here, not from the text above
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    let before = peak_kib();
    let started = std::time::Instant::now();
    let catalog = catalog::read_flatpak(&dir, &languages()).unwrap();
    let took = started.elapsed();
    let after = peak_kib();
    (catalog.apps.len(), took, raw, gz, after.saturating_sub(before).max(after))
}

#[test]
fn a_flathub_file_of_a_few_hundred_apps_is_read_whole() {
    let (apps, _, raw, gz, _) = measure(300, "medium");
    assert_eq!(apps, 300);
    assert!(raw > 1_000_000 && gz < raw);
}

/// Run with `cargo test --release -p koema-loja --test joined -- --ignored --nocapture size`.
#[test]
#[ignore = "measures time and memory on a file the size of Flathub's"]
fn size_of_flathub_s_file_time_and_memory() {
    let (apps, took, raw, gz, peak) = measure(3400, "size");
    println!("flathub-sized file: {apps} apps, {} MB gzipped ({} MB of XML), read in {took:?}, peak memory {} MB", gz / 1_000_000, raw / 1_000_000, peak / 1024);
    assert_eq!(apps, 3400);
}

/// The machine's own catalogues, by hand: `KOEMA_REAL_REPO=/usr/share/swcatalog KOEMA_REAL_FLATHUB=<dir with appstream.xml.gz>`.
#[test]
#[ignore = "reads the catalogues of the machine it runs on"]
fn real_catalogues_numbers() {
    let (Some(repo), Some(flathub)) = (std::env::var_os("KOEMA_REAL_REPO"), std::env::var_os("KOEMA_REAL_FLATHUB")) else {
        return;
    };
    let languages = catalog::session_languages();
    let started = std::time::Instant::now();
    let repos = catalog::read(Path::new(&repo), &languages).unwrap();
    println!("repositories: {} apps in {:?}", repos.apps.len(), started.elapsed());
    let started = std::time::Instant::now();
    let flatpak = catalog::read_flatpak(Path::new(&flathub), &languages).unwrap();
    println!("flathub: {} apps (with a bundle) in {:?}, peak {} MB", flatpak.apps.len(), started.elapsed(), peak_kib() / 1024);
    let verified = flatpak.apps.iter().filter(|a| a.verified().is_some()).count();
    let with_icon = flatpak.apps.iter().filter(|a| a.icon.is_some()).count();
    let with_rating = flatpak.apps.iter().filter(|a| a.rating.is_some()).count();
    println!("flathub: {verified} verified, {with_icon} with a cached icon, {with_rating} with an age rating");
    let repo_keys: std::collections::HashSet<&str> = repos.apps.iter().map(|a| a.key()).collect();
    let same_id = flatpak.apps.iter().filter(|a| repo_keys.contains(a.key())).count();
    let (repo_len, flat_len) = (repos.apps.len(), flatpak.apps.len());
    let list = koema_loja::destaques_list();
    let repo_apps = repos.apps.clone();
    let by_package: std::collections::HashSet<String> = repos.apps.iter().map(|a| a.package.clone()).collect();
    // for the owner's decision: Flathub apps that only claim (`<provides>`/`<replaces>`) the id of exactly one
    // repository app, which the rules do not join
    let mut claimed: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    for app in &flatpak.apps {
        for claim in &app.sources[0].claims {
            claimed.entry(claim.as_str()).or_default().push(app.key());
        }
    }
    let flatpak_keys: std::collections::HashSet<&str> = flatpak.apps.iter().map(|a| a.key()).collect();
    let one_claim = repos.apps.iter().filter(|r| !flatpak_keys.contains(r.key()) && claimed.get(r.key()).is_some_and(|l| l.len() == 1)).count();
    println!("not joined, by the rules: {one_claim} repository apps claimed by exactly one Flathub app");
    let started = std::time::Instant::now();
    let joined = join(repos, flatpak);
    println!("join: {:?}", started.elapsed());
    println!(
        "cards {} = {repo_len} + {flat_len} - {}; by the same id (raw count {same_id}) {}; by a rename {}; ambiguous renames refused {}",
        joined.catalog.apps.len(),
        joined.by_id + joined.by_rename,
        joined.by_id,
        joined.by_rename,
        joined.ambiguous
    );
    let cards: std::collections::HashMap<&str, &catalog::App> = joined.catalog.apps.iter().filter(|a| !a.package.is_empty()).map(|a| (a.package.as_str(), a)).collect();
    let in_catalog: Vec<&String> = list.iter().filter(|p| by_package.contains(p.as_str())).collect();
    let in_both = in_catalog.iter().filter(|p| cards[p.as_str()].sources.iter().any(|s| s.is_flatpak())).count();
    println!("destaques: {} in the list, {} in the repositories' catalogue, {in_both} of those also in Flathub", list.len(), in_catalog.len());
    let index_started = std::time::Instant::now();
    let index = Index::new(&joined.catalog.apps);
    println!("index of {} apps: {:?}", joined.catalog.apps.len(), index_started.elapsed());
    for query in ["firefox", "fotos", "gimp", "editor de video", "x"] {
        let started = std::time::Instant::now();
        let hits = index.search(query);
        println!("search {query:?}: {} hits in {:?}", hits.len(), started.elapsed());
    }
    let only = Index::new(&repo_apps);
    let started = std::time::Instant::now();
    let hits = only.search("fotos");
    println!("search \"fotos\" over the repositories only: {} hits in {:?}", hits.len(), started.elapsed());
}
