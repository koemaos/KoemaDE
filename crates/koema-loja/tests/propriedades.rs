//! Property tests of everything the Loja reads from outside: the AppStream catalogues (the
//! repositories' and Flathub's), ODRS' ratings and reviews and what the person's own review sends,
//! Flathub's statistics, the search over any typed text, and the join of the two catalogues. For any
//! input the reading never panics, never runs past its limits (size, count, time), gives an error or a
//! cleaned value, and what comes out for the screen is plain text: no markup, no control, direction
//! or invisible character; paths and names stay where they must.
//!
//! The inputs start from a valid one and break it. `PROPTEST_CASES` raises the number of cases for a
//! long run; nothing is kept in a regression folder: a failure that is fixed becomes a named test
//! (`regressoes` below) with its small input written out.
#![allow(dead_code)]

mod fixture;
mod server;

use std::{
    path::{Component, PathBuf},
    time::{Duration, Instant},
};

use koema_loja::{
    catalog::{self, App, Block, Catalog},
    join, odrs, search, stats,
    web::{self},
};
use proptest::prelude::*;
use serde_json::json;

// ---------------------------------------------------------------------------------------- harness

fn config(default: u32) -> ProptestConfig {
    let mut config = ProptestConfig::default();
    config.failure_persistence = None;
    if std::env::var_os("PROPTEST_CASES").is_none() {
        config.cases = default;
    }
    config
}

fn within(seconds: u64, since: Instant, what: &str) -> Result<(), TestCaseError> {
    prop_assert!(since.elapsed() < Duration::from_secs(seconds), "{what} took {:?}", since.elapsed());
    Ok(())
}

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("loja-propriedades-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cancel() -> gio::Cancellable {
    gio::Cancellable::new()
}

/// Unicode's Bidi_Control and the characters that draw nothing: the one list all the crates' own
/// lists are measured by.
const BIDI: [char; 12] = [
    '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];
const INVISIBLE: [char; 22] = [
    '\u{00AD}', '\u{180E}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{2060}', '\u{2061}', '\u{2062}', '\u{2063}', '\u{2064}', '\u{FEFF}', '\u{034F}',
    '\u{115F}', '\u{1160}', '\u{3164}', '\u{FFA0}', '\u{206A}', '\u{206B}', '\u{206C}', '\u{206D}', '\u{206E}', '\u{206F}',
];

fn lies(c: char) -> bool {
    c.is_control() || BIDI.contains(&c) || INVISIBLE.contains(&c)
}

fn odd_char() -> impl Strategy<Value = char> {
    prop_oneof![
        3 => proptest::sample::select(BIDI.to_vec()),
        3 => proptest::sample::select(INVISIBLE.to_vec()),
        3 => proptest::sample::select(vec!['\0', '\r', '\n', '\t', '\x1b', '\u{7f}', '\u{85}', '\u{2028}', '\u{2029}', ' ', '\u{a0}', '\u{3000}']),
        4 => proptest::sample::select(vec!['<', '>', '&', '/', '\\', '.', '=', ';', '|', '"', '\'', '%', '*', '[', ']', '!', ':', '-', '_', '~', 'b', 'a', 'p', 'i']),
        6 => any::<char>(),
        10 => proptest::char::range('a', 'z'),
    ]
}

fn odd_text() -> impl Strategy<Value = String> {
    prop_oneof![
        60 => proptest::collection::vec(odd_char(), 0..120).prop_map(|v| v.into_iter().collect::<String>()),
        1 => (odd_char(), 1000usize..20_000).prop_map(|(c, n)| std::iter::repeat_n(c, n).collect::<String>()),
    ]
}

/// One line of text for the screen, within its size.
fn one_line(text: &str, max: usize) -> Result<(), TestCaseError> {
    prop_assert!(text.chars().count() <= max, "{} characters in {:?}", text.chars().count(), text);
    prop_assert!(!text.chars().any(lies), "{:?} in {:?}", text.chars().find(|c| lies(*c)), text);
    Ok(())
}

// --------------------------------------------------------------------------------------- catalogue

/// A piece of text in an XML file: escaped as it should be, written raw (what the person who made
/// the file may have written, markup and all), or in a CDATA section.
fn xml_piece() -> impl Strategy<Value = String> {
    (odd_text(), 0u16..400).prop_map(|(text, how)| {
        let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        match how {
            0..=299 => escaped,
            300..=301 => text,
            302..=349 => format!("<![CDATA[{}]]>", text.replace("]]>", "")),
            _ => format!("<b>{escaped}</b>"),
        }
    })
}

/// An id as a catalogue writes it, mostly well, sometimes not.
fn id_word() -> impl Strategy<Value = String> {
    prop_oneof![
        17 => "[a-z][a-z0-9]{0,6}(\\.[a-z][a-z0-9]{0,6}){1,2}(\\.desktop)?",
        3 => word(),
    ]
}

fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "[A-Za-z0-9._-]{1,10}",
        1 => proptest::sample::select(vec!["..", ".", "a/b", "", "../x", "x y", "app/org.x.Y/x86_64/stable", "org.x.Y", "https://example.invalid/x.png", "http://127.0.0.1/x.png", "org.gnome.Calculator.desktop"]).prop_map(String::from),
        1 => xml_piece(),
    ]
}

fn description() -> impl Strategy<Value = String> {
    let block = prop_oneof![
        3 => xml_piece().prop_map(|t| format!("<p>{t}</p>")),
        2 => proptest::collection::vec(xml_piece(), 0..5).prop_map(|items| format!("<ul>{}</ul>", items.iter().map(|i| format!("<li>{i}</li>")).collect::<String>())),
        1 => xml_piece().prop_map(|t| format!("<ol><li>{t}</li></ol>")),
        1 => xml_piece(),
        1 => (xml_piece(), 1usize..30).prop_map(|(t, n)| format!("{}{t}{}", "<p>".repeat(n), "</p>".repeat(n))),
    ];
    proptest::collection::vec(block, 0..40).prop_map(|b| format!("<description>{}</description>", b.concat()))
}

#[derive(Debug, Clone)]
struct Comp {
    kind: &'static str,
    id: String,
    name: String,
    summary: String,
    description: String,
    package: String,
    categories: Vec<String>,
    keywords: Vec<String>,
    icons: Vec<(&'static str, String, String)>,
    screenshots: Vec<String>,
    releases: Vec<(String, String, String)>,
    license: String,
    bundle: Option<String>,
    claims: Vec<String>,
    extra: String,
}

fn comp() -> impl Strategy<Value = Comp> {
    let head = (
        prop_oneof![14 => Just("desktop-application"), 1 => Just("desktop"), 1 => Just("console-application"), 1 => Just("runtime"), 1 => Just("addon"), 1 => Just("")],
        id_word(),
        xml_piece(),
        xml_piece(),
        description(),
        id_word(),
    );
    let lists = (
        proptest::collection::vec(word(), 0..5),
        proptest::collection::vec(xml_piece(), 0..40),
        proptest::collection::vec((proptest::sample::select(vec!["cached", "stock", "remote", "local", ""]), word(), word()), 0..4),
        proptest::collection::vec(xml_piece(), 0..14),
        proptest::collection::vec((word(), word(), description()), 0..9),
        xml_piece(),
    );
    let tail = (
        proptest::option::of(prop_oneof![word(), Just("app/org.x.Y/x86_64/stable".to_string()), Just("app/other.Id/x86_64/stable".to_string()), Just("app/a.b/x86_64/stable".to_string())]),
        proptest::collection::vec(id_word(), 0..30),
        prop_oneof![Just(String::new()), xml_piece().prop_map(|t| format!("<unknown>{t}</unknown><developer id=\"a\"><name>{t}</name></developer><url type=\"homepage\">{t}</url><content_rating type=\"oars-1.1\"><content_attribute id=\"violence-cartoon\">{t}</content_attribute></content_rating><custom><value key=\"flathub::verification::verified\">{t}</value></custom>"))],
    );
    (head, lists, tail).prop_map(|((kind, id, name, summary, description, package), (categories, keywords, icons, screenshots, releases, license), (bundle, claims, extra))| Comp {
        kind,
        id,
        name,
        summary,
        description,
        package,
        categories,
        keywords,
        icons,
        screenshots,
        releases,
        license,
        bundle,
        claims,
        extra,
    })
}

/// A value for an attribute: whatever it holds, it stays in its quotes.
fn attr(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn component_xml(c: &Comp) -> String {
    let mut x = format!("<component type=\"{}\">\n<id>{}</id>\n<name>{}</name>\n<summary>{}</summary>\n{}\n<pkgname>{}</pkgname>\n", c.kind, c.id, c.name, c.summary, c.description, c.package);
    x += &format!("<categories>{}</categories>\n<keywords>{}</keywords>\n", c.categories.iter().map(|t| format!("<category>{t}</category>")).collect::<String>(), c.keywords.iter().map(|t| format!("<keyword>{t}</keyword>")).collect::<String>());
    for (kind, width, file) in &c.icons {
        x += &format!("<icon type=\"{kind}\" width=\"{}\" height=\"64\">{file}</icon>\n", attr(width));
    }
    x += &format!("<screenshots>{}</screenshots>\n", c.screenshots.iter().enumerate().map(|(n, u)| format!("<screenshot{}><caption>{u}</caption><image type=\"source\" width=\"640\" height=\"400\">{u}</image></screenshot>", if n == 0 { " type=\"default\"" } else { "" })).collect::<String>());
    x += &format!("<releases>{}</releases>\n", c.releases.iter().map(|(v, t, d)| format!("<release version=\"{}\" timestamp=\"{}\">{d}</release>", attr(v), attr(t))).collect::<String>());
    x += &format!("<project_license>{}</project_license>\n", c.license);
    if let Some(b) = &c.bundle {
        x += &format!("<bundle type=\"flatpak\">{b}</bundle>\n");
    }
    if !c.claims.is_empty() {
        x += &format!("<provides>{}</provides><replaces>{}</replaces>\n", c.claims.iter().map(|t| format!("<id>{t}</id>")).collect::<String>(), c.claims.iter().map(|t| format!("<id>{t}</id>")).collect::<String>());
    }
    x += &c.extra;
    x + "</component>\n"
}

/// A whole file, valid in its frame and then broken: components repeated, nested deeper, cut,
/// bytes changed.
fn catalog_xml(origin: impl Strategy<Value = String>) -> impl Strategy<Value = Vec<u8>> {
    (
        origin,
        proptest::collection::vec(comp(), 0..6),
        proptest::option::weighted(0.1, 1usize..60),
        proptest::option::weighted(0.08, 1usize..800),
        proptest::option::weighted(0.1, any::<usize>()),
        proptest::option::weighted(0.1, (any::<usize>(), any::<u8>())),
        proptest::option::weighted(0.1, proptest::sample::select(vec!["<!DOCTYPE c [<!ENTITY a \"bbbbbbbbbbbbbbbbbbbbbbbbbbbb\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;\">]>", "<!DOCTYPE x SYSTEM \"file:///etc/passwd\">", "<?xml version=\"1.0\" encoding=\"latin1\"?>", ""])),
    )
        .prop_map(|(origin, comps, again, deep, cut, change, doctype)| {
            let mut xml = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n{}<components version=\"1.0\" origin=\"{}\">\n", doctype.unwrap_or(""), attr(&origin));
            for c in &comps {
                xml += &component_xml(c);
            }
            if let (Some(n), Some(first)) = (again, comps.first()) {
                let one = component_xml(first);
                xml += &one.repeat(n.min(1_000_000 / one.len().max(1)));
            }
            if let Some(n) = deep {
                xml += &format!("<component>{}{}</component>", "<description><p><ul><li>".repeat(n), "</li></ul></p></description>".repeat(n));
            }
            xml += "</components>\n";
            let mut bytes = xml.into_bytes();
            if let Some((at, v)) = change {
                let at = at % bytes.len();
                bytes[at] ^= v | 1;
            }
            if let Some(at) = cut {
                let at = at % (bytes.len() + 1);
                bytes.truncate(at);
            }
            bytes
        })
}

fn write_catalog(dir: &std::path::Path, file: &str, bytes: &[u8]) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // the file is gzipped as the catalogues are; some cases are not gzip at all
    if bytes.len() % 11 == 0 {
        std::fs::write(&path, bytes).unwrap();
    } else {
        fixture::write_gz(&path, &String::from_utf8_lossy(bytes));
    }
}

fn plain_block(block: &Block) -> Result<(), TestCaseError> {
    one_line(block.text(), catalog::MAX_BLOCK)?;
    prop_assert!(!block.text().is_empty());
    Ok(())
}

fn check_app(app: &App, dir: &std::path::Path) -> Result<(), TestCaseError> {
    one_line(&app.name, catalog::MAX_NAME)?;
    one_line(&app.summary, catalog::MAX_SUMMARY)?;
    prop_assert!(app.description.len() <= catalog::MAX_BLOCKS);
    for b in &app.description {
        plain_block(b)?;
    }
    prop_assert!(app.keywords.len() <= catalog::MAX_KEYWORDS);
    for k in &app.keywords {
        one_line(k, 200)?;
    }
    prop_assert!(app.screenshots.len() <= catalog::MAX_SCREENSHOTS);
    prop_assert!(app.releases.len() <= catalog::MAX_RELEASES);
    for r in &app.releases {
        one_line(&r.version, 200)?;
        prop_assert!(r.notes.len() <= catalog::MAX_BLOCKS);
        for n in &r.notes {
            plain_block(n)?;
        }
    }
    for t in [&app.license, &app.developer].into_iter().flatten() {
        one_line(t, 400)?;
    }
    let package_name = |t: &str| !t.starts_with(['-', '.']) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b));
    prop_assert!(web::valid_id(&app.id) && package_name(&app.package), "{:?} {:?}", app.id, app.package);
    if let Some(icon) = &app.icon {
        prop_assert!(icon.starts_with(dir) && !icon.components().any(|c| c == Component::ParentDir), "{icon:?}");
    }
    if let Some(name) = &app.icon_name {
        prop_assert!(!name.contains('/') && !name.chars().any(lies), "{name:?}");
    }
    for s in &app.sources {
        prop_assert!(s.claims.len() <= 16 && s.claims.iter().all(|c| web::valid_id(c)), "{:?}", s.claims);
        prop_assert!(web::valid_id(&s.id) && package_name(&s.package) && (s.origin.is_empty() || web::valid_id(&s.origin)), "{:?} {:?} {:?}", s.id, s.package, s.origin);
        for t in [&s.version, &s.license].into_iter().flatten() {
            one_line(t, 400)?;
        }
        if let Some(b) = &s.bundle {
            // what is installed is the component's own id and a ref of four plain parts
            let parts: Vec<&str> = b.reference.split('/').collect();
            prop_assert!(parts.len() == 4 && parts[0] == "app" && parts.iter().all(|p| !p.is_empty() && *p != ".." && *p != "."), "{:?}", b.reference);
            prop_assert_eq!(parts[1], b.id.as_str());
            prop_assert_eq!(catalog::key(&app.id), b.id.as_str());
            prop_assert!(parts[1..].iter().all(|p| !p.chars().any(|c| lies(c) || c.is_whitespace() || c == '\\')));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(config(30))]

    /// The repositories' catalogue: apps within every limit, as plain text.
    #[test]
    fn a_repository_catalogue_is_an_error_or_apps_of_plain_text(bytes in catalog_xml(prop_oneof![8 => Just("archlinux-core".to_string()), 1 => word()])) {
        let dir = folder("repositorio");
        write_catalog(&dir, "xml/a.xml.gz", &bytes);
        let started = Instant::now();
        let read = catalog::read(&dir, &["pt_BR".to_owned(), "pt".to_owned()]);
        within(30, started, "reading a catalogue")?;
        if let Ok(catalog) = read {
            prop_assert!(catalog.apps.len() <= catalog::MAX_APPS);
            for app in &catalog.apps {
                check_app(app, &dir)?;
            }
        }
    }

    /// Flathub's catalogue: a component that could install another app than the one it says is out.
    #[test]
    fn a_flathub_catalogue_gives_only_apps_that_install_what_they_say(bytes in catalog_xml(Just(String::new()))) {
        let dir = folder("flathub");
        write_catalog(&dir, "appstream.xml.gz", &bytes);
        let started = Instant::now();
        let read = catalog::read_flatpak(&dir, &[]);
        within(30, started, "reading Flathub's catalogue")?;
        if let Ok(catalog) = read {
            for app in &catalog.apps {
                check_app(app, &dir)?;
                prop_assert!(app.sources.iter().any(|s| s.is_flatpak()));
            }
        }
    }

    /// Text of the catalogue, however it is written, goes through `plain`.
    #[test]
    fn plain_text_is_one_clean_line_within_its_size(text in odd_text(), max in 1usize..300) {
        let out = catalog::plain(&text, max);
        one_line(&out, max)?;
        prop_assert!(!out.contains("  ") && out == out.trim(), "{out:?}");
    }
}

/// The generator's frame is a catalogue the readers take: without this the properties could pass by
/// reading nothing.
#[test]
fn the_frame_of_the_generated_catalogues_is_a_valid_one() {
    let c = Comp {
        kind: "desktop-application",
        id: "org.x.App.desktop".into(),
        name: "Um App".into(),
        summary: "Faz coisas".into(),
        description: "<description><p>Texto <b>forte</b></p><ul><li>Um</li></ul></description>".into(),
        package: "app".into(),
        categories: vec!["Utility".into()],
        keywords: vec!["coisa".into()],
        icons: vec![("cached", "64".into(), "app.png".into())],
        screenshots: vec!["https://example.invalid/a.png".into()],
        releases: vec![("1.0".into(), "1700000000".into(), "<description><p>Novo</p></description>".into())],
        license: "MIT".into(),
        bundle: Some("app/org.x.App/x86_64/stable".into()),
        claims: vec![],
        extra: String::new(),
    };
    let xml = format!("<?xml version=\"1.0\"?>\n<components version=\"1.0\" origin=\"archlinux-core\">\n{}</components>\n", component_xml(&c));
    for (file, flat) in [("xml/a.xml.gz", false), ("appstream.xml.gz", true)] {
        let dir = folder("moldura");
        write_catalog(&dir, file, xml.as_bytes());
        let read = if flat { catalog::read_flatpak(&dir, &[]) } else { catalog::read(&dir, &[]) };
        let apps = read.unwrap().apps;
        assert_eq!(apps.len(), 1, "{apps:?}");
        assert_eq!(apps[0].name, "Um App");
        assert_eq!(apps[0].description.len(), 2);
    }
}

// -------------------------------------------------------------------------------------- what comes by the network

proptest! {
    #![proptest_config(config(600))]

    /// `line` and `lines` give what the services say as words: no tag, whatever way one is written
    /// (nested, split by what draws nothing), and no hidden or direction character.
    #[test]
    fn what_a_service_says_comes_out_as_plain_words(text in odd_text(), max in 1usize..400) {
        let line = web::line(&text, max);
        one_line(&line, max)?;
        prop_assert_eq!(web::strip_tags(&line), line.clone(), "a tag is left in {:?}", line);
        let lines = web::lines(&text, max);
        prop_assert!(lines.chars().count() <= max);
        for each in lines.split('\n') {
            one_line(each, max)?;
            prop_assert_eq!(web::strip_tags(each), each.to_string(), "a tag is left in {:?}", each);
        }
    }

    #[test]
    fn what_looks_like_markup_is_cut_however_it_is_made(
        parts in proptest::collection::vec(proptest::sample::select(vec!["<", ">", "b", "/", "!", "a href=x", "\u{200b}", "\u{202e}", "\u{ad}", " ", "\n", "\t", "\u{7}", "p", "-"]), 0..30),
    ) {
        let text: String = parts.concat();
        let line = web::line(&text, 1000);
        prop_assert_eq!(web::strip_tags(&line), line.clone(), "{:?} gave {:?}", text, line);
    }

    #[test]
    fn an_id_that_passes_is_safe_in_an_address(text in odd_text()) {
        if web::valid_id(&text) {
            prop_assert!(!text.starts_with('.') && text.len() <= 128 && !text.contains(['/', '?', '#', '%', ' ', '\0']));
        }
    }
}

fn rating_json() -> impl Strategy<Value = serde_json::Value> {
    let count = prop_oneof![Just(json!(0)), Just(json!(7)), Just(json!(u64::MAX)), Just(json!(1_000_000_000_000u64)), Just(json!(1_000_000_000_001u64)), Just(json!(-3)), Just(json!(1.5)), Just(json!("x")), Just(json!(null))];
    let stars = proptest::collection::vec((0usize..7, count), 0..8).prop_map(|v| serde_json::Value::Object(v.into_iter().map(|(n, c)| (if n == 6 { "total".to_string() } else { format!("star{n}") }, c)).collect()));
    proptest::collection::vec(((prop_oneof![3 => word(), 1 => odd_text()]), prop_oneof![8 => stars, 1 => Just(json!(null)), 1 => Just(json!([1]))]), 0..30).prop_map(|v| serde_json::Value::Object(v.into_iter().collect()))
}

fn review_json() -> impl Strategy<Value = serde_json::Value> {
    let number = || prop_oneof![Just(json!(0)), Just(json!(1)), Just(json!(3)), Just(json!(100)), Just(json!(101)), Just(json!(u64::MAX)), Just(json!(-1)), Just(json!(1.5)), Just(json!("3")), Just(json!(null))];
    (
        number(), number(), odd_text(), odd_text(), odd_text(), odd_text(), number(), number(), number(),
        prop_oneof![Just(json!(1_700_000_000.5)), Just(json!(1e30)), Just(json!(-5)), Just(json!("x")), Just(json!(null))],
        prop_oneof![Just(json!("0123456789abcdef0123456789abcdef01234567")), odd_text().prop_map(|t| json!(t)), Just(json!(null))],
    )
        .prop_map(|(id, rating, summary, description, user, version, up, down, reported, date, skey)| {
            json!({"review_id": id, "rating": rating, "summary": summary, "description": description, "user_display": user, "version": version,
                "karma_up": up, "karma_down": down, "reported": reported, "date_created": date, "user_skey": skey, "vote_id": 1})
        })
}

proptest! {
    #![proptest_config(config(100))]

    #[test]
    fn the_ratings_file_is_an_error_or_stars_between_one_and_five(value in rating_json(), raw in proptest::option::weighted(0.1, proptest::collection::vec(any::<u8>(), 0..100)), id in odrs_id()) {
        let bytes = raw.unwrap_or_else(|| serde_json::to_vec(&value).unwrap());
        if let Ok(ratings) = odrs::Ratings::parse(&bytes) {
            prop_assert_eq!(ratings.is_empty(), ratings.len() == 0);
            if let Some(r) = ratings.of(&id) {
                prop_assert!(r.count > 0 && r.average >= 1.0 && r.average <= 5.0 && r.average.is_finite(), "{r:?}");
            }
        }
    }

    #[test]
    fn the_reviews_of_strangers_are_cut_clean_and_few(list in proptest::collection::vec(review_json(), 0..30), raw in proptest::option::weighted(0.1, proptest::collection::vec(any::<u8>(), 0..100))) {
        let bytes = raw.unwrap_or_else(|| serde_json::to_vec(&list).unwrap());
        let started = Instant::now();
        let fetched = odrs::parse_reviews(&bytes);
        within(10, started, "reading reviews")?;
        if let Ok(fetched) = fetched {
            prop_assert!(fetched.reviews.len() <= odrs::LIMIT);
            for r in &fetched.reviews {
                prop_assert!(r.id > 0 && (1..=5).contains(&r.stars));
                one_line(&r.summary, odrs::MAX_SUMMARY)?;
                prop_assert!(r.text.chars().count() <= odrs::MAX_DESCRIPTION && !r.text.chars().any(|c| lies(c) && c != '\n'));
                prop_assert!(!r.summary.is_empty() || !r.text.is_empty());
                prop_assert_eq!(web::strip_tags(&r.summary), r.summary.clone());
                for each in r.text.split('\n').filter(|_| !r.text.is_empty()) {
                    prop_assert!(!each.is_empty() && web::strip_tags(each) == each, "{each:?}");
                }
                for t in [r.author.as_deref(), Some(r.version.as_str())].into_iter().flatten() {
                    one_line(t, 60)?;
                    prop_assert_eq!(web::strip_tags(t), t.to_string());
                }
                prop_assert!(r.when.is_none_or(|t| (0..1_000_000_000_000).contains(&t)));
                prop_assert!(r.useful >= r.not_useful, "a review more people found useless than useful is not shown");
            }
        }
    }
}

fn odrs_id() -> impl Strategy<Value = String> {
    prop_oneof![word(), Just("org.x.Y.desktop".to_string()), odd_text()]
}

proptest! {
    #![proptest_config(config(60))]

    /// What the person writes is what goes out: plain, within ODRS's limits, with no `<`.
    #[test]
    fn a_review_that_is_sent_is_plain_and_within_the_limits_of_the_service(
        stars in 0u8..8,
        summary in odd_text(),
        text in odd_text(),
        name in prop_oneof![Just(String::new()), odd_text()],
        id in odrs_id(),
        version in odd_text(),
        locale in proptest::sample::select(vec!["pt_BR", "en", "x", "../..", "pt_BR\n", "", "ça_ça", "abcdefghijklmnop"]),
    ) {
        let server = server();
        server.set("POST /submit", server::Reply::json(json!({"success": true, "review_id": 7})));
        let state = folder("submissao");
        let before = server.count();
        let odrs = odrs::Odrs::new(server.client(), locale).at(&server.address);
        let sent = odrs.submit(&id, &version, &odrs::Draft { stars, summary, text, name: name.clone() }, &state, &cancel());
        let after = server.requests();
        if sent.is_err() {
            prop_assert!(after.iter().skip(before).all(|r| r.path != "/submit"), "something was sent that was refused");
        }
        if sent.is_ok() {
            let body = after.last().unwrap().json();
            prop_assert!((1..=5).contains(&stars));
            let text_of = |name: &str| body[name].as_str().unwrap_or_default().to_owned();
            let (summary, description) = (text_of("summary"), text_of("description"));
            prop_assert!((2..=odrs::MAX_SUMMARY).contains(&summary.chars().count()));
            prop_assert!((2..=odrs::MAX_DESCRIPTION).contains(&description.chars().count()));
            for part in std::iter::once(summary.as_str()).chain(description.split('\n')) {
                prop_assert!(!part.contains('<') && !part.chars().any(lies) && !part.is_empty(), "{part:?}");
            }
            prop_assert!(body["rating"].as_u64().is_some_and(|r| r % 20 == 0 && (20..=100).contains(&r)));
            // the name the person typed, or the word the service stores as no name
            let shown = text_of("user_display");
            prop_assert!(!shown.is_empty() && shown.trim() == shown && shown.chars().count() <= odrs::MAX_NAME, "{shown:?}");
            prop_assert!(!shown.contains(['<', '\n']) && !shown.chars().any(lies), "{shown:?}");
            prop_assert!(!name.is_empty() || shown == "Unknown");
            prop_assert!(body["user_hash"].as_str().is_some_and(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit())));
            prop_assert!(body["app_id"].as_str().is_some_and(web::valid_id));
            let locale = body["locale"].as_str().unwrap();
            prop_assert!(locale.len() <= 12 && locale.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_'));
            prop_assert!(body["version"].as_str().is_some_and(|v| !v.is_empty() && v.chars().count() <= 40 && !v.chars().any(lies)));
        }
    }

    #[test]
    fn the_downloads_and_the_popular_list_of_flathub_are_numbers_and_ids(body in stats_body(), id in odrs_id(), count in 0usize..400) {
        let server = stats_server();
        let id_key = id.strip_suffix(".desktop").filter(|r| !r.is_empty()).unwrap_or(&id).to_owned();
        server.set(&format!("GET /stats/{id_key}?days=1"), server::Reply::Body(200, body.clone()));
        server.set(&format!("GET /collection/popular?page=1&per_page={}", count.clamp(1, stats::MAX_POPULAR)), server::Reply::Body(200, body));
        let stats = stats::Stats::new(server.client()).at(&server.address);
        let started = Instant::now();
        let got = stats.downloads(&id, &cancel());
        let cache = folder("popular");
        let popular = stats.popular(&cache, count, &cancel());
        within(20, started, "asking Flathub")?;
        if let Ok(d) = got {
            prop_assert!(d.total <= 1_000_000_000_000 && d.last_month <= 1_000_000_000_000 && d.last_week <= 1_000_000_000_000);
            prop_assert!(web::valid_id(&id_key));
        }
        for list in [popular.as_ref().ok(), stats::popular_cached(&cache).as_ref()].into_iter().flatten() {
            prop_assert!(list.len() <= stats::MAX_POPULAR && list.iter().all(|i| web::valid_id(i)));
        }
    }

    /// The cached list is a file anybody could have written.
    #[test]
    fn a_cached_popular_list_of_any_bytes_is_ids_or_nothing(bytes in prop_oneof![proptest::collection::vec(any::<u8>(), 0..200), stats_body()]) {
        let cache = folder("popular-cache");
        std::fs::write(cache.join("flathub-popular.json"), &bytes).unwrap();
        if let Some(list) = stats::popular_cached(&cache) {
            prop_assert!(list.len() <= stats::MAX_POPULAR && list.iter().all(|i| web::valid_id(i)));
        }
    }
}

/// One server for each property that reads what it recorded: they run at the same time, and a request
/// of another one would be the last of the list.
fn server() -> &'static server::Server {
    static S: std::sync::OnceLock<server::Server> = std::sync::OnceLock::new();
    S.get_or_init(server::Server::start)
}

fn stats_server() -> &'static server::Server {
    static S: std::sync::OnceLock<server::Server> = std::sync::OnceLock::new();
    S.get_or_init(server::Server::start)
}

fn stats_body() -> impl Strategy<Value = Vec<u8>> {
    let number = || prop_oneof![Just(json!(0)), Just(json!(42)), Just(json!(u64::MAX)), Just(json!(1_000_000_000_001u64)), Just(json!(-1)), Just(json!(2.5)), Just(json!("7")), Just(json!(null))];
    prop_oneof![
        6 => (number(), number(), number(), proptest::collection::vec(prop_oneof![word().prop_map(|w| json!({"app_id": w})), word().prop_map(|w| json!(w)), word().prop_map(|w| json!({"id": w, "app_id": w})), Just(json!(3))], 0..150))
            .prop_map(|(t, m, w, hits)| serde_json::to_vec(&json!({"installs_total": t, "installs_last_month": m, "installs_last_7_days": w, "hits": hits})).unwrap()),
        1 => proptest::collection::vec(any::<u8>(), 0..150),
    ]
}

// ----------------------------------------------------------------------------------- search and join

fn app_strategy() -> impl Strategy<Value = App> {
    let ids = proptest::sample::select(vec!["a", "b", "c", "d", "a.desktop", "b.desktop", "x.y.A", "x.y.A.desktop"]);
    (
        ids.clone(),
        prop_oneof![odd_text(), "[A-Za-zçãéüß ]{0,16}"],
        odd_text(),
        proptest::collection::vec(odd_text().prop_map(Block::Paragraph), 0..3),
        proptest::collection::vec("[a-z]{0,8}", 0..4),
        proptest::sample::select(vec!["pa", "pb", "pc", ""]),
        (proptest::sample::select(vec![0u8, 1, 2]), proptest::collection::vec(ids, 0..3), proptest::sample::select(vec!["pa", "pb", "pc", ""])),
    )
        .prop_map(|(id, name, summary, description, keywords, package, (kind, claims, source_package))| {
            let bundle = (kind == 1).then(|| catalog::Bundle { reference: format!("app/{}/x86_64/stable", catalog::key(id)), id: catalog::key(id).to_owned(), arch: "x86_64".into(), branch: "stable".into() });
            let source = catalog::Source {
                badge: if kind == 1 { catalog::Badge::Flatpak } else { catalog::Badge::Arch },
                origin: if kind == 1 { String::new() } else { "archlinux-core".into() },
                id: id.to_owned(),
                package: source_package.to_owned(),
                bundle,
                version: None,
                size: None,
                license: None,
                verified: None,
                rating: None,
                claims: claims.iter().map(|c| c.to_string()).collect(),
                joined: catalog::Join::Id,
            };
            App { id: id.to_owned(), package: package.to_owned(), name, summary, description, keywords, sources: if kind == 2 { vec![] } else { vec![source] }, ..Default::default() }
        })
}

fn is_flatpak_only(app: &App) -> bool {
    app.sources.iter().all(|s| s.is_flatpak())
}

proptest! {
    #![proptest_config(config(150))]

    /// Any text typed into the search box: no panic, no hang, hits that exist, best first.
    #[test]
    fn any_typed_text_searches_without_panics_and_in_order(apps in proptest::collection::vec(app_strategy(), 0..12), query in prop_oneof![odd_text(), "[a-zçã ]{0,12}"]) {
        let index = search::Index::new(&apps);
        let started = Instant::now();
        let hits = index.search(&query);
        within(10, started, "searching")?;
        prop_assert!(hits.len() <= apps.len());
        prop_assert!(hits.iter().all(|h| h.app < apps.len()));
        let mut seen = std::collections::HashSet::new();
        prop_assert!(hits.iter().all(|h| seen.insert(h.app)));
        prop_assert!(hits.windows(2).all(|w| w[0].score >= w[1].score));
        let _ = search::fold(&query);
        let _ = search::aur_query(&query, true);
    }

    /// The name of an app, typed as it is, finds it.
    #[test]
    fn the_name_of_an_app_finds_the_app(apps in proptest::collection::vec(app_strategy(), 1..8), pick in any::<prop::sample::Index>()) {
        let app = &apps[pick.index(apps.len())];
        let words: Vec<String> = search::fold(&app.name).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(12).map(String::from).collect();
        prop_assume!(!words.is_empty());
        let hits = search::Index::new(&apps).search(&words.join(" "));
        prop_assert!(hits.iter().any(|h| std::ptr::eq(&apps[h.app], app)), "{:?} not found by {:?}", app.name, words);
    }

    #[test]
    fn the_aur_is_asked_only_for_a_reasonable_text(typed in odd_text(), on in any::<bool>()) {
        match search::aur_query(&typed, on) {
            Some(text) => {
                prop_assert!(on && (3..=100).contains(&text.chars().count()) && !text.contains("  ") && text == text.trim());
            }
            None => {}
        }
    }

    #[test]
    fn the_aur_group_is_short_unique_and_has_nothing_the_catalogue_has(
        hits in proptest::collection::vec(("[a-z]{1,3}", 0u32..5, -1.0f64..5.0).prop_map(|(name, votes, popularity)| search::AurHit { name, version: "1".into(), description: String::new(), votes, popularity }), 0..60),
        apps in proptest::collection::vec(app_strategy(), 0..6),
    ) {
        let group = search::aur_group(hits.clone(), &apps);
        prop_assert!(group.len() <= search::AUR_MOST);
        let mut seen = std::collections::HashSet::new();
        prop_assert!(group.iter().all(|h| seen.insert(h.name.clone())));
        prop_assert!(group.iter().all(|h| hits.iter().any(|o| o == h)));
        prop_assert!(group.windows(2).all(|w| w[0].popularity >= w[1].popularity));
    }

    /// The join, with ids from a tiny pool so that they collide: a source is never lost, never made
    /// up, and a Flathub component's claims never take a repository's card.
    #[test]
    fn the_join_keeps_every_source_and_never_lets_flathub_claim_a_card(
        repos in proptest::collection::vec(app_strategy(), 0..8),
        flat in proptest::collection::vec(app_strategy(), 0..8),
    ) {
        // the repositories' list holds repository sources, Flathub's holds Flatpak ones
        let repos: Vec<App> = repos.into_iter().filter(|a| !a.sources.is_empty() && !is_flatpak_only(a)).collect();
        let flat: Vec<App> = flat.into_iter().filter(|a| !a.sources.is_empty() && is_flatpak_only(a)).collect();
        let first_of = |apps: &[App]| {
            let mut seen = std::collections::HashSet::new();
            apps.iter().filter(|a| seen.insert(a.key().to_owned())).count()
        };
        let (repo_cards, flat_cards) = (first_of(&repos), first_of(&flat));
        let joined = join::join(Catalog { apps: repos.clone() }, Catalog { apps: flat.clone() });
        let cards = &joined.catalog.apps;
        prop_assert!(cards.len() <= repo_cards + flat_cards && cards.len() >= repo_cards);
        let sources: usize = cards.iter().map(|c| c.sources.len()).sum();
        prop_assert_eq!(sources, repo_cards + flat_cards);
        prop_assert_eq!(joined.by_id + joined.by_rename + cards.len() - repo_cards, flat_cards, "every Flathub app is joined or a card of its own");
        for card in cards {
            prop_assert!(card.sources.iter().filter(|s| s.is_flatpak()).count() <= 1, "one Flatpak source to a card");
            for s in &card.sources {
                // a source keeps its own id and what installs it
                let own = repos.iter().chain(&flat).flat_map(|a| &a.sources).any(|o| o.id == s.id && o.package == s.package && o.bundle == s.bundle);
                prop_assert!(own, "a source that was never given: {s:?}");
                if s.joined == catalog::Join::Id {
                    prop_assert_eq!(catalog::key(&s.id), card.key(), "joined by an id that is not the card's");
                }
            }
        }
        // a Flathub component's claims about other ids are never used
        let mut flat_with_claims = flat.clone();
        for app in &mut flat_with_claims {
            for s in &mut app.sources {
                s.claims = repos.iter().map(|r| r.id.clone()).collect();
            }
        }
        let again = join::join(Catalog { apps: repos.clone() }, Catalog { apps: flat_with_claims });
        prop_assert_eq!(again.by_rename, joined.by_rename);
        prop_assert_eq!(again.catalog.apps.len(), cards.len());
        // the cards are by name
        prop_assert!(cards.windows(2).all(|w| search::fold(&w[0].name) <= search::fold(&w[1].name)));
    }
}

// ----------------------------------------------------------------------------------- regressions
//
// Each failure the properties found is kept here, with the small input that showed it.

mod regressoes {
    use super::*;

    /// An id goes to D-Bus, to addresses and to commands as it is: an app with an odd one is left out,
    /// not mended into the id of another; an odd claim is dropped alone.
    #[test]
    fn an_app_with_an_odd_id_or_package_is_left_out_and_an_odd_claim_dropped() {
        let dir = folder("regressao-nul");
        let app = |id: &str, package: &str| format!("<component type=\"desktop-application\"><id>{id}</id><name>A</name><pkgname>{package}</pkgname><provides><id>o\u{0}ther</id><id>org.x.Old</id></provides><icon type=\"stock\">a/b c</icon><icon type=\"stock\">../x</icon></component>");
        let odd = ["org.x.A\u{0}b.desktop", "org.x/Ab", "org.x.&lt;b", "org.x.\u{202e}Ab", "org x", "..", ".x"].map(|id| app(id, "pack"));
        let packages = ["pa\u{0}ck", "--root", "a b", "a/b"].map(|package| app("org.x.Odd", package));
        let xml = format!("<components origin=\"archlinux-core\">{}{}{}</components>", odd.concat(), packages.concat(), app("org.x.Ab.desktop", "pack"));
        fixture::write_gz(&dir.join("xml/a.xml.gz"), &xml);
        let apps = catalog::read(&dir, &[]).unwrap().apps;
        assert_eq!(apps.iter().map(|a| (a.id.as_str(), a.package.as_str())).collect::<Vec<_>>(), [("org.x.Ab.desktop", "pack")]);
        assert_eq!(apps[0].sources[0].claims, vec!["org.x.Old".to_string()]);
        assert_eq!(apps[0].icon_name, None, "a name with a path in it is not an icon of the theme");
    }

    #[test]
    fn a_text_of_nothing_but_openings_is_cut_in_time() {
        let started = Instant::now();
        for text in ["<".repeat(100_000), "<a".repeat(50_000), "<<b>".repeat(25_000), "<!".repeat(50_000)] {
            let line = web::line(&text, 400);
            assert_eq!(web::strip_tags(&line), line);
            let _ = web::lines(&format!("{text}\n{text}"), 400);
        }
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    /// An icon of the catalogue is found under `icons/` and nowhere else, with the folder of its
    /// file where it is.
    #[test]
    fn an_origin_of_two_dots_does_not_lead_out_of_the_icons_folder() {
        let dir = folder("regressao-icone");
        for (place, origin, expected) in [("icons/archlinux-core/64x64/x.png", "archlinux-core", true), ("64x64/x.png", "..", false)] {
            let path = dir.join(place);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"x").unwrap();
            let xml = format!("<components origin=\"{origin}\"><component type=\"desktop-application\"><id>a.b</id><name>A</name><icon type=\"cached\" width=\"64\" height=\"64\">x.png</icon></component></components>");
            fixture::write_gz(&dir.join("xml/a.xml.gz"), &xml);
            let apps = catalog::read(&dir, &[]).unwrap().apps;
            assert_eq!(apps[0].icon.is_some(), expected, "{origin}: {:?}", apps[0].icon);
        }
    }

    #[test]
    fn a_review_whose_lines_are_only_an_opening_is_sent_without_empty_lines() {
        let server = &server::Server::start();
        server.set("POST /submit", server::Reply::json(json!({"success": true, "review_id": 7})));
        let state = folder("regressao-envio");
        let odrs = odrs::Odrs::new(server.client(), "pt_BR").at(&server.address);
        let draft = odrs::Draft { stars: 1, summary: "®>".into(), text: "<\n>>".into(), name: "< Ana <".into() };
        odrs.submit("org.x.Y", "1", &draft, &state, &cancel()).unwrap();
        let sent = server.requests().last().unwrap().json();
        assert_eq!((&sent["description"], &sent["user_display"]), (&json!(">>"), &json!("Ana")));
    }

    #[test]
    fn what_draws_nothing_between_words_leaves_no_blank_behind() {
        assert_eq!(catalog::plain("a \u{200b} b", 20), "a b");
        assert_eq!(catalog::plain("\u{61c}\t\u{61c}", 20), "");
        assert_eq!(catalog::plain("a \u{1b} b", 20), "a b");
    }

    #[test]
    fn a_tag_made_by_cutting_another_is_cut_too() {
        assert_eq!(web::line("<<b>b>text", 100), "b>text");
        assert_eq!(web::line("<\u{200b}b>text", 100), "text");
    }
}
