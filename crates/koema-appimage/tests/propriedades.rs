//! Property tests of everything this crate reads from outside: the AppImage file, its `.desktop`,
//! its update information, a forge's answer, and the names that come out of them. For any input the
//! reading never panics, never runs past its limits, never takes unreasonable time, gives an error
//! or a cleaned value, and what comes out for the screen is plain text.
//!
//! The inputs start from a valid one and break it (cut, repeat, swap, duplicate, odd Unicode)
//! because random bytes stop at the first check. `PROPTEST_CASES` raises the number of cases for a
//! long run; nothing is kept in a regression folder: a failure that is fixed becomes a named test
//! (`regressoes` below) with its small input written out.
#![allow(dead_code)]

mod common;

use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

use backhand::compression::Compressor;
use common::*;
use koema_appimage::{
    answer::*,
    desktop::{self, EntryFields},
    forge,
    icon,
    reader,
    store::{Forge, Origin},
};
use proptest::prelude::*;

// ---------------------------------------------------------------------------------------- harness

/// The default number of cases, or `PROPTEST_CASES`, but never a literal that would hide it.
fn config(default: u32) -> ProptestConfig {
    let mut config = ProptestConfig::default();
    config.failure_persistence = None;
    if std::env::var_os("PROPTEST_CASES").is_none() {
        config.cases = default;
    }
    config
}

/// An answer that takes this long is a hang, with this machine loaded by other work.
fn within(seconds: u64, since: Instant, what: &str) -> Result<(), TestCaseError> {
    prop_assert!(since.elapsed() < Duration::from_secs(seconds), "{what} took {:?}", since.elapsed());
    Ok(())
}

/// The characters that change the direction of text (Unicode's Bidi_Control), and the ones that draw
/// nothing. Each crate has its own list of them; this is the one all the lists are measured by.
const BIDI: [char; 12] = [
    '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];
const INVISIBLE: [char; 22] = [
    '\u{00AD}', '\u{180E}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{2060}', '\u{2061}', '\u{2062}',
    '\u{2063}', '\u{2064}', '\u{FEFF}', '\u{034F}', '\u{115F}', '\u{1160}', '\u{3164}', '\u{FFA0}', '\u{206A}', '\u{206B}', '\u{206C}', '\u{206D}', '\u{206E}', '\u{206F}',
];

fn lies(c: char) -> bool {
    c.is_control() || BIDI.contains(&c) || INVISIBLE.contains(&c)
}

fn odd_char() -> impl Strategy<Value = char> {
    prop_oneof![
        3 => proptest::sample::select(BIDI.to_vec()),
        3 => proptest::sample::select(INVISIBLE.to_vec()),
        3 => proptest::sample::select(vec!['\0', '\r', '\n', '\t', '\x1b', '\u{7f}', '\u{85}', '\u{2028}', '\u{2029}', ' ', '\u{a0}', '\u{3000}']),
        2 => proptest::sample::select(vec!['<', '>', '&', '/', '\\', '.', '=', ';', '|', '"', '\'', '%', '*', '[', ']']),
        6 => any::<char>(),
        10 => proptest::char::range('a', 'z'),
    ]
}

/// Text that is mostly odd characters, and sometimes very long.
fn odd_text() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => proptest::collection::vec(odd_char(), 0..200).prop_map(|v| v.into_iter().collect::<String>()),
        1 => (odd_char(), 1000usize..20_000).prop_map(|(c, n)| std::iter::repeat_n(c, n).collect::<String>()),
    ]
}

// ------------------------------------------------------------------------------------ the AppImage

/// A valid AppImage, the way the tests of this crate make them, in the three compressions.
fn valid(compressor: Compressor, info: Option<&str>) -> Vec<u8> {
    elf_with(b"\x41\x49\x02", &[], info, &plain_squashfs(compressor))
}

fn valid_images() -> &'static [Vec<u8>] {
    static IMAGES: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    IMAGES.get_or_init(|| {
        vec![
            valid(Compressor::Gzip, Some("gh-releases-zsync|owner|name|latest|App-*-x86_64.AppImage.zsync")),
            valid(Compressor::Xz, None),
            valid(Compressor::Zstd, Some("zsync|https://example.invalid/app.AppImage.zsync")),
        ]
    })
}

/// One break of a file: where it lands is a place that matters (the headers) or anywhere.
#[derive(Debug, Clone)]
enum Break {
    Flip(usize, u8),
    Set(usize, u64, u8),
    Cut(usize),
    Repeat(usize, usize, usize),
    Swap(usize, usize, usize),
    Insert(usize, Vec<u8>),
    Append(Vec<u8>),
    Zero(usize, usize),
}

fn place(file_len: usize) -> impl Strategy<Value = usize> {
    // the ELF header, the section table and the superblock are in the first and the last bytes
    prop_oneof![0usize..0x80, 0usize..file_len.max(1), 0usize..file_len.max(1)]
}

fn breaks(file_len: usize) -> impl Strategy<Value = Break> {
    prop_oneof![
        3 => (place(file_len), any::<u8>()).prop_map(|(at, v)| Break::Flip(at, v)),
        4 => (place(file_len), prop_oneof![Just(0u64), Just(u64::MAX), Just(u32::MAX as u64), Just(1 << 40), any::<u64>(), 0u64..70_000], proptest::sample::select(vec![1u8, 2, 4, 8]))
            .prop_map(|(at, v, w)| Break::Set(at, v, w)),
        2 => (0usize..file_len).prop_map(Break::Cut),
        1 => (place(file_len), 1usize..64, 1usize..4000).prop_map(|(a, l, n)| Break::Repeat(a, l, n)),
        1 => (place(file_len), place(file_len), 1usize..64).prop_map(|(a, b, l)| Break::Swap(a, b, l)),
        1 => (place(file_len), proptest::collection::vec(any::<u8>(), 0..64)).prop_map(|(a, v)| Break::Insert(a, v)),
        1 => proptest::collection::vec(any::<u8>(), 0..2000).prop_map(Break::Append),
        1 => (place(file_len), 1usize..512).prop_map(|(a, l)| Break::Zero(a, l)),
    ]
}

fn apply(bytes: &mut Vec<u8>, change: &Break) {
    let len = bytes.len();
    match change {
        Break::Flip(at, v) => {
            if let Some(b) = bytes.get_mut(*at) {
                *b ^= v | 1;
            }
        }
        Break::Set(at, v, width) => {
            let w = *width as usize;
            if at + w <= len {
                bytes[*at..at + w].copy_from_slice(&v.to_le_bytes()[..w]);
            }
        }
        Break::Cut(at) => bytes.truncate(*at),
        Break::Repeat(at, l, n) => {
            if at + l <= len {
                let chunk = bytes[*at..at + l].to_vec();
                let tail = bytes.split_off(at + l);
                for _ in 0..*n {
                    bytes.extend_from_slice(&chunk);
                }
                bytes.extend_from_slice(&tail);
            }
        }
        Break::Swap(a, b, l) => {
            if a + l <= len && b + l <= len && a != b {
                let copy = bytes[*a..a + l].to_vec();
                let other = bytes[*b..b + l].to_vec();
                bytes[*a..a + l].copy_from_slice(&other);
                bytes[*b..b + l].copy_from_slice(&copy);
            }
        }
        Break::Insert(at, v) => {
            if *at <= len {
                bytes.splice(*at..*at, v.iter().copied());
            }
        }
        Break::Append(v) => bytes.extend_from_slice(v),
        Break::Zero(at, l) => {
            let end = (at + l).min(len);
            if *at < end {
                bytes[*at..end].fill(0);
            }
        }
    }
}

fn broken_image() -> impl Strategy<Value = Vec<u8>> {
    (0..valid_images().len()).prop_flat_map(|which| {
        let image = &valid_images()[which];
        proptest::collection::vec(breaks(image.len()), 1..5).prop_map(move |changes| {
            let mut bytes = valid_images()[which].clone();
            for change in &changes {
                apply(&mut bytes, change);
            }
            bytes
        })
    })
}

/// What a reading says about a file must already be cleaned and within every limit.
fn check_reading(r: &Reading) -> Result<(), TestCaseError> {
    let plain = |text: &str, max: usize, what: &str| -> Result<(), TestCaseError> {
        prop_assert!(text.chars().count() <= max, "{what} is too long");
        prop_assert!(!text.chars().any(lies), "{what} has {:?}", text.chars().find(|c| lies(*c)));
        prop_assert!(!text.contains("  ") && text == text.trim(), "{what} has loose blanks");
        Ok(())
    };
    plain(&r.name, MAX_NAME_CHARS, "name")?;
    prop_assert!(!r.name.is_empty());
    if let Some(c) = &r.comment {
        plain(c, MAX_COMMENT_CHARS, "comment")?;
    }
    if let Some(v) = &r.version {
        plain(v, MAX_VERSION_CHARS, "version")?;
    }
    prop_assert!(r.categories.len() <= MAX_CATEGORIES);
    prop_assert!(r.categories.iter().all(|c| !desktop::known_categories(c).is_empty()));
    if let Some(class) = &r.wm_class {
        prop_assert!(desktop::valid_class(class));
    }
    if let Some(info) = &r.update_info {
        prop_assert!(reader::valid_update_info(info));
    }
    if let Some(png) = &r.icon {
        let bytes = glib::base64_decode(png);
        prop_assert!(icon::is_png(&bytes) && bytes.len() as u64 <= MAX_ICON_BYTES);
        prop_assert!(r.icon_note.is_none());
    }
    Ok(())
}

fn read_bytes(name: &str, bytes: &[u8]) -> Result<Result<Reading, Reason>, TestCaseError> {
    let dir = scratch(name);
    let path = write(&dir, "app.AppImage", bytes);
    let started = Instant::now();
    let result = reader::read(std::fs::File::open(&path).unwrap());
    within(20, started, "reading a file")?;
    Ok(result)
}

fn read_bytes_plain(name: &str, bytes: &[u8]) -> Result<Reading, Reason> {
    let dir = scratch(name);
    let path = write(&dir, "app.AppImage", bytes);
    reader::read(std::fs::File::open(&path).unwrap())
}

proptest! {
    #![proptest_config(config(96))]

    /// A valid AppImage with a few bytes changed: an error or a reading, never a panic, and a
    /// reading is clean.
    #[test]
    fn a_broken_appimage_is_an_error_or_a_clean_reading(bytes in broken_image()) {
        if let Ok(reading) = read_bytes("broken", &bytes)? {
            check_reading(&reading)?;
        }
    }

    /// Bytes that are anything, with a valid beginning or none.
    #[test]
    fn random_bytes_are_never_an_appimage_that_panics(
        head in proptest::sample::select(vec![&b""[..], b"\x7fELF", b"\x7fELF\x02\x01\x01", b"hsqs"]),
        rest in proptest::collection::vec(any::<u8>(), 0..3000),
    ) {
        let mut bytes = head.to_vec();
        bytes.extend_from_slice(&rest);
        let _ = read_bytes("random", &bytes)?;
    }

    /// The text of the `.desktop` and the icon of an image made well: the cleaning is the library's.
    #[test]
    fn a_well_made_image_with_hostile_text_reads_clean(
        text in odd_text(),
        name in odd_text(),
        icon_bytes in prop_oneof![proptest::collection::vec(any::<u8>(), 0..200), Just(png(1, 1)), Just(png(u32::MAX, 3)), Just(png(4000, 4000))],
        compressor in proptest::sample::select(vec![Compressor::Gzip, Compressor::Xz, Compressor::Zstd]),
        icon_name in proptest::sample::select(vec!["harmless", "../harmless", "/etc/passwd", "a/b", ".hidden", "x.png", ""]),
    ) {
        // an SVG is drawn by a child program, which the tests of the confinement cover
        prop_assume!(!icon::looks_like_svg(&icon_bytes));
        let desktop_text = format!("[Desktop Entry]\r\nType=Application\r\nName={name}\r\nComment={text}\r\nIcon={icon_name}\r\nCategories=Utility;Utility;Game;{text}\r\nStartupWMClass={text}\r\nX-AppImage-Version={text}\r\n");
        let mut w = writer(compressor);
        file(&mut w, "/harmless.desktop", desktop_text.as_bytes());
        file(&mut w, "/harmless.png", &icon_bytes);
        link(&mut w, "/.DirIcon", "harmless.png");
        let squashfs = finish(w);
        let image = elf_with(b"\x41\x49\x02", &[], None, &squashfs);
        if let Ok(reading) = read_bytes("hostile", &image)? {
            check_reading(&reading)?;
        }
    }
}

// ------------------------------------------------------------------------------------ `.desktop`

/// A `.desktop` that is valid and then broken: lines repeated, keys doubled, groups repeated, line
/// ends changed, odd values.
fn desktop_text() -> impl Strategy<Value = String> {
    let key = proptest::sample::select(vec![
        "Name", "Comment", "Icon", "Type", "Categories", "Terminal", "StartupWMClass", "X-AppImage-Version", "Exec", "MimeType", "Actions", "Name[pt]", "", " Name", "Name ",
    ]);
    let value = prop_oneof![
        3 => odd_text(),
        1 => proptest::sample::select(vec!["Application", "Link", "true", "false", "Utility;Network;", "app-name", "../x", "/abs"]).prop_map(String::from),
    ];
    let line = prop_oneof![
        6 => (key, value).prop_map(|(k, v)| format!("{k}={v}")),
        1 => Just("[Desktop Entry]".to_string()),
        1 => proptest::sample::select(vec!["[Other]", "[Desktop Action x]", "[", "]", "[]", "#comment", "", "no equals sign"]).prop_map(String::from),
    ];
    (proptest::collection::vec(line, 0..40), proptest::sample::select(vec!["\n", "\r\n", "\r", "\n\n"]), 1usize..4).prop_map(|(lines, end, again)| {
        let mut out = String::from("[Desktop Entry]\nType=Application\nName=Harmless App\n");
        for _ in 0..again {
            out += &lines.join(end);
            out += end;
        }
        out
    })
}

proptest! {
    #![proptest_config(config(400))]

    #[test]
    fn clean_text_drops_what_lies_and_keeps_within_the_limit(text in odd_text(), max in 0usize..400) {
        let out = desktop::clean_text(&text, max);
        prop_assert!(out.chars().count() <= max);
        prop_assert!(!out.chars().any(lies), "{:?}", out.chars().find(|c| lies(*c)));
        prop_assert!(!out.contains("  ") && out == out.trim());
        prop_assert_eq!(desktop::clean_text(&out, max), out);
    }

    #[test]
    fn a_desktop_file_is_none_or_a_clean_entry(text in desktop_text()) {
        let started = Instant::now();
        let parsed = desktop::parse(&text);
        within(5, started, "parsing a desktop file")?;
        if let Some(entry) = parsed {
            prop_assert!(!entry.name.is_empty() && entry.name.chars().count() <= MAX_NAME_CHARS);
            prop_assert!(!entry.name.chars().any(lies));
            for t in [&entry.comment, &entry.version].into_iter().flatten() {
                prop_assert!(!t.chars().any(lies) && t.chars().count() <= MAX_COMMENT_CHARS);
            }
            prop_assert!(entry.categories.len() <= MAX_CATEGORIES);
            if let Some(i) = &entry.icon {
                // a theme name or a file of the root: never a path
                prop_assert!(desktop::valid_icon_name(i) && !i.contains('/') && !i.starts_with('.'));
            }
            if let Some(c) = &entry.wm_class {
                prop_assert!(desktop::valid_class(c));
            }
        }
    }

    /// Whatever goes in, what is written is the closed list of keys, one per line, and reads back.
    #[test]
    fn the_menu_entry_has_only_its_own_keys(
        seed in odd_text(),
        name in odd_text(),
        comment in proptest::option::of(odd_text()),
        categories in proptest::collection::vec(odd_text(), 0..6),
        icon_path in proptest::option::of(prop_oneof![odd_text(), Just("/home/x/icon.png".to_string()), Just("/a\n/b".to_string())]),
        wm_class in proptest::option::of(odd_text()),
        terminal in any::<bool>(),
    ) {
        // `id` is made by `make_id` before it gets here, as the Loja does
        let id = desktop::make_id(&seed);
        let fields = EntryFields {
            id: &id,
            name: &name,
            comment: comment.as_deref(),
            categories: &categories,
            terminal,
            icon_path: icon_path.as_deref(),
            wm_class: wm_class.as_deref(),
        };
        let out = desktop::generate(&fields);
        let mut lines = out.lines();
        prop_assert_eq!(lines.next(), Some(desktop::MARKER));
        prop_assert_eq!(lines.next(), Some("[Desktop Entry]"));
        let keys: Vec<&str> = lines.map(|l| l.split('=').next().unwrap()).collect();
        let allowed = ["Type", "Name", "Comment", "Exec", "Icon", "Terminal", "Categories", "StartupWMClass"];
        prop_assert!(keys.iter().all(|k| allowed.contains(k)), "{keys:?} in {out:?}");
        for key in ["Type", "Name", "Exec", "Icon", "Terminal"] {
            prop_assert_eq!(keys.iter().filter(|k| **k == key).count(), 1, "{} in {:?}", key, out);
        }
        prop_assert!(!out.contains('\r') && !out.contains('\0'));
        prop_assert!(out.lines().all(|l| !l.chars().any(|c| c.is_control())), "control in {out:?}");
        let exec = format!("Exec=koema-appimage-abrir {}\n", id);
        prop_assert!(out.contains(&exec));
        let back = desktop::parse(&out.replace("\\\\", "\\"));
        prop_assert!(back.is_some_and(|e| !e.name.is_empty()));
    }

    #[test]
    fn our_id_is_always_an_id(name in odd_text()) {
        let id = desktop::make_id(&name);
        prop_assert!(desktop::valid_id(&id) && id.len() <= 40, "{id:?}");
        prop_assert!(!id.contains(['/', '.', '\\']) && !id.starts_with('-'));
    }

    #[test]
    fn a_valid_id_has_no_path_in_it(text in odd_text()) {
        if desktop::valid_id(&text) || desktop::valid_icon_name(&text) {
            prop_assert!(!text.contains(['/', '\\', '\0', '\n']) && text != "." && text != "..");
        }
    }
}

// ------------------------------------------------------------------------ update information, names

fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "[A-Za-z0-9._+~-]{0,12}",
        1 => odd_text(),
        1 => proptest::sample::select(vec!["x86_64", "x86-64", "amd64", "aarch64", "arm64", "i386", "1.2.3", "v1.2", "latest", "*", ".", "..", "-"]).prop_map(String::from),
    ]
}

fn update_info() -> impl Strategy<Value = String> {
    prop_oneof![
        proptest::collection::vec(word(), 0..8).prop_map(|p| format!("gh-releases-zsync|{}", p.join("|"))),
        proptest::collection::vec(word(), 0..8).prop_map(|p| format!("gl-releases-zsync|{}", p.join("|"))),
        (word(), word(), word(), word()).prop_map(|(a, b, c, d)| format!("gh-releases-zsync|{a}|{b}|{c}|{d}")),
        (word(), word()).prop_map(|(a, b)| format!("gh-releases-zsync|{a}|{b}|latest|App-*-x86_64.AppImage.zsync")),
        word().prop_map(|a| format!("zsync|{a}")),
        odd_text(),
    ]
}

proptest! {
    #![proptest_config(config(400))]

    #[test]
    fn update_information_is_valid_or_proposes_nothing(info in update_info()) {
        let started = Instant::now();
        let valid = reader::valid_update_info(&info);
        if valid {
            prop_assert!(info.len() <= MAX_UPDATE_INFO && info.chars().all(|c| c.is_ascii_graphic()));
        }
        if let Some((origin, pattern)) = forge::propose_origin(&info) {
            prop_assert!(origin.valid());
            for part in origin.project.split('/') {
                prop_assert!(!part.is_empty() && !part.starts_with('.') && part != "..");
            }
            prop_assert!(!origin.project.contains(['\\', '\0', '?', '#', '%', ' ']));
            // the pattern only ever picks among names, and never hangs
            let _ = forge::glob(&pattern, "App-1.2.3-x86_64.AppImage");
        }
        within(5, started, "update information")?;
    }

    #[test]
    fn the_names_of_files_are_matched_without_panics_or_hangs(
        pattern in word(),
        name in word(),
        stars in 0usize..6,
    ) {
        let started = Instant::now();
        let pattern = format!("{pattern}{}{name}", "*".repeat(stars));
        let _ = forge::glob(&pattern, &name);
        let _ = forge::glob(&forge::shape(&name), &name);
        let _ = forge::fits_cpu(&name);
        let _ = forge::is_appimage_name(&name);
        within(5, started, "matching names")?;
    }

    #[test]
    fn a_name_matches_its_own_shape(
        app in "[A-Za-z][A-Za-z0-9_-]{0,10}",
        version in "v?[0-9]{1,3}(\\.[0-9]{1,3}){0,3}([-+~][a-z0-9.]{0,6})?",
        arch in proptest::sample::select(vec!["x86_64", "x86-64", "amd64", ""]),
    ) {
        let name = format!("{app}-{version}-{arch}.AppImage");
        prop_assert!(forge::glob(&forge::shape(&name), &name), "{} / {}", name, forge::shape(&name));
    }

    #[test]
    fn a_long_name_is_shaped_fast(digits in 1usize..60_000, dots in 0usize..5) {
        let started = Instant::now();
        let name = format!("a{}{}.AppImage", "1".repeat(digits), ".1".repeat(dots));
        let _ = forge::shape(&name);
        within(5, started, "shaping a name")?;
    }

    #[test]
    fn versions_are_numbers_or_nothing(text in word(), tag in proptest::option::of(word())) {
        if let Some(numbers) = forge::version_numbers(&text) {
            prop_assert!(!numbers.is_empty());
        }
        if let Some(shown) = forge::shown_version(Some(&text), tag.as_deref()) {
            prop_assert!(shown.chars().count() <= MAX_VERSION_CHARS && !shown.chars().any(lies));
        }
    }

    #[test]
    fn an_origin_is_valid_only_if_it_stays_in_its_place(project in odd_text(), forge_kind in 0usize..3) {
        let origin = Origin {
            forge: [Forge::Github, Forge::Gitlab, Forge::Codeberg][forge_kind],
            project: project.clone(),
        };
        if origin.valid() {
            prop_assert!(!project.split('/').any(|p| p.is_empty() || p.starts_with('.')));
            prop_assert!(project.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)));
        }
    }
}

// ------------------------------------------------------------------------------ a forge's answer

/// The JSON of a release, valid and then broken: keys missing or doubled, values of the wrong kind,
/// numbers too big, odd names, a long list.
fn json_value(depth: u32) -> BoxedStrategy<serde_json::Value> {
    use serde_json::Value;
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| Value::from(n)),
        any::<u64>().prop_map(|n| Value::from(n)),
        proptest::num::f64::NORMAL.prop_map(|n| Value::from(n)),
        odd_text().prop_map(Value::String),
    ];
    if depth == 0 {
        return leaf.boxed();
    }
    prop_oneof![
        3 => leaf,
        1 => proptest::collection::vec(json_value(depth - 1), 0..4).prop_map(Value::Array),
        1 => proptest::collection::vec((word(), json_value(depth - 1)), 0..4).prop_map(|v| Value::Object(v.into_iter().collect())),
    ]
    .boxed()
}

fn asset() -> impl Strategy<Value = serde_json::Value> {
    use serde_json::json;
    (
        prop_oneof![odd_text(), word().prop_map(|w| format!("{w}.AppImage")), Just("App-1.0-x86_64.AppImage".to_string()), Just("../../x.AppImage".to_string()), Just("a/b/c.AppImage".to_string()), Just("a\\b.AppImage".to_string())],
        prop_oneof![Just(json!("@ASSET@")), json_value(1)],
        prop_oneof![Just(json!(12u64)), json_value(1)],
        prop_oneof![Just(json!(format!("sha256:{}", "ab".repeat(32)))), json_value(0), Just(json!("sha256:xyz"))],
    )
        .prop_map(|(name, url, size, digest)| json!({"name": name, "browser_download_url": url, "url": url, "size": size, "digest": digest}))
}

fn release_json() -> impl Strategy<Value = serde_json::Value> {
    use serde_json::json;
    (
        prop_oneof![9 => odd_text().prop_map(|t| json!(t)), 1 => json_value(1)],
        prop_oneof![Just(json!("2024-05-01T10:00:00Z")), json_value(0), odd_text().prop_map(|t| json!(t))],
        proptest::collection::vec(asset(), 0..6),
        prop_oneof![Just(json!(false)), json_value(0)],
        prop_oneof![5 => Just(json!(0)), 1 => json_value(1)],
    )
        .prop_map(|(tag, at, assets, draft, extra)| json!({"tag_name": tag, "published_at": at, "assets": assets, "draft": draft, "prerelease": false, "extra": extra}))
}

fn answer_server() -> &'static (server::Server, koema_appimage::Client) {
    static S: OnceLock<(server::Server, koema_appimage::Client)> = OnceLock::new();
    S.get_or_init(|| {
        let server = server::Server::start();
        let api = format!("http://127.0.0.1:{}", server.port);
        let host = format!("127.0.0.1:{}", server.port);
        let client = koema_appimage::Client::local([(host.as_str(), api.as_str()); 3]);
        server.set("/asset", server::Resp::ok(b"\x7fELF\x02\x01\x01\0\x41\x49\x02rest".to_vec()));
        (server, client)
    })
}

proptest! {
    #![proptest_config(config(48))]

    /// What a forge says about a release is believed only for its tag, its date and its files.
    #[test]
    fn a_release_answer_is_an_error_or_a_clean_release(json in prop_oneof![8 => release_json(), 1 => json_value(3)], raw in proptest::option::of(proptest::collection::vec(any::<u8>(), 0..300))) {
        let (server, client) = answer_server();
        let body = raw.unwrap_or_else(|| serde_json::to_vec(&json).unwrap());
        server.set("/repos/owner/name/releases/latest", server::Resp::ok(body));
        let origin = Origin { forge: Forge::Github, project: "owner/name".into() };
        let started = Instant::now();
        let release = client.latest(&origin, &gio::Cancellable::new());
        within(10, started, "reading a release")?;
        if let Ok(release) = release {
            prop_assert!(release.tag.chars().count() <= 200 && !release.tag.chars().any(lies), "{:?}", release.tag);
            prop_assert!(!release.tag.is_empty());
            prop_assert!(release.published.is_none_or(|t| t > -1 << 40));
        }
    }

    /// The name of a file a release offers is the last part only, whatever the release called it.
    #[test]
    fn the_name_of_an_offered_file_stays_in_its_place(json in release_json()) {
        let (server, client) = answer_server();
        let body = serde_json::to_string(&json).unwrap().replace("@ASSET@", &format!("http://127.0.0.1:{}/asset", server.port));
        server.set("/repos/owner/name/releases/latest", server::Resp::ok(body));
        let started = Instant::now();
        let seen = client.look(&format!("http://127.0.0.1:{}/owner/name/releases/latest", server.port), &gio::Cancellable::new());
        within(10, started, "looking at a release")?;
        let offers = match seen {
            Ok(forge::Looked::One(one)) => vec![one],
            Ok(forge::Looked::Choose(many)) => many,
            Err(_) => vec![],
        };
        for offer in offers {
            prop_assert!(!offer.file_name.contains(['/', '\\']) && !offer.file_name.starts_with('.') && !offer.file_name.is_empty(), "{:?}", offer.file_name);
            prop_assert!(!offer.file_name.chars().any(lies) && offer.file_name.chars().count() <= 120);
            prop_assert!(offer.version.as_deref().is_none_or(|v| !v.chars().any(lies)));
        }
    }
}

// ---------------------------------------------- the file name a site gives, and the kept app's updates

use std::sync::Mutex;

fn disposition_world() -> &'static world::World {
    static W: OnceLock<world::World> = OnceLock::new();
    W.get_or_init(|| world::World::new("propriedades-disposicao"))
}

fn updates_world() -> &'static Mutex<(world::World, String, String)> {
    static W: OnceLock<Mutex<(world::World, String, String)>> = OnceLock::new();
    W.get_or_init(|| {
        let w = world::World::new("propriedades-atualizacoes");
        // two kept apps of one forge: one is followed by the shape of its file's name, one by its
        // `.upd_info`
        w.gh_release("o/tool", "v1.0", world::T1, &[("Tool-1.0-x86_64.AppImage", b"one")], serde_json::json!({}));
        let first = w.install("o/tool", "v1.0", b"one");
        let mut info = info("Two");
        info.update_info = Some("gh-releases-zsync|o|two|latest|Two-*-x86_64.AppImage.zsync".to_string());
        let source = write(&w.dir, "two.AppImage", b"two");
        let origin = Origin { forge: Forge::Github, project: "o/two".into() };
        let second = w.store.keep(&source, &info, "disk", Some(origin)).unwrap();
        Mutex::new((w, first.id, second.id))
    })
}

fn asset_name() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => proptest::sample::select(vec!["Tool-2.0-x86_64.AppImage", "Two-2.0-x86_64.AppImage", "Tool-2.0-aarch64.AppImage", "Tool-2.0.AppImage", "tool.appimage"]).prop_map(String::from),
        2 => word().prop_map(|w| format!("{w}.AppImage")),
        1 => word().prop_map(|w| format!("Tool-{w}-x86_64.AppImage")),
        1 => word().prop_map(|w| format!("../{w}/Two-2.0-x86_64.AppImage")),
        1 => odd_text(),
    ]
}

fn offer_is_safe(offer: &koema_appimage::Offer) -> Result<(), TestCaseError> {
    prop_assert!(!offer.file_name.contains(['/', '\\']) && !offer.file_name.starts_with('.') && !offer.file_name.is_empty(), "{:?}", offer.file_name);
    prop_assert!(!offer.file_name.chars().any(lies) && offer.file_name.chars().count() <= 120);
    for t in [offer.tag.as_deref(), offer.version.as_deref()].into_iter().flatten() {
        prop_assert!(!t.chars().any(lies) && t.chars().count() <= 200, "{t:?}");
    }
    Ok(())
}

proptest! {
    #![proptest_config(config(48))]

    /// The name a site gives its file in a header or in the address stays a last part, clean.
    #[test]
    fn the_name_a_site_gives_its_file_is_a_last_part_and_clean(
        value in prop_oneof![
            odd_text().prop_map(|t| format!("attachment; filename=\"{t}\"")),
            odd_text().prop_map(|t| format!("attachment; filename={t}")),
            odd_text().prop_map(|t| format!("attachment; filename*=UTF-8''{t}")),
            proptest::sample::select(vec!["attachment; filename=\"../../x.AppImage\"", "attachment; filename=\"a\\\\b.AppImage\"", "attachment; filename=\".hidden\"", "inline", "", "attachment; filename=", "attachment; filename=\"%2e%2e%2fx\""]).prop_map(String::from),
        ],
        path in prop_oneof![word(), Just("..%2f..%2fx.AppImage".to_string()), Just("a%2Fb.AppImage".to_string())],
    ) {
        let w = disposition_world();
        // a header holds one line
        let value: String = value.chars().filter(|c| !matches!(c, '\r' | '\n' | '\0')).collect();
        let route = format!("/dl/{}", path.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '%' || *c == '.').collect::<String>());
        w.server.set(&route, server::Resp::ok(b"\x7fELF\x02\x01\x01\0\x41\x49\x02rest".to_vec()).header("Content-Disposition", &value));
        let started = Instant::now();
        let seen = w.client.look(&w.server.url(4, &route), &w.cancel);
        within(10, started, "looking at a file")?;
        if let Ok(forge::Looked::One(offer)) = seen {
            offer_is_safe(&offer)?;
        }
    }

    /// What a project says is new, for the apps that are kept: a file, if any, with a safe name.
    #[test]
    fn the_updates_of_the_kept_apps_offer_files_with_safe_names_or_say_why_not(
        tag in prop_oneof![3 => proptest::sample::select(vec!["v2.0", "2.0", "v1.0", "1.0", "nightly", "v2.0-rc1", "999999999999999999999999.1", "v", "0"]).prop_map(String::from), 1 => odd_text()],
        assets in proptest::collection::vec((asset_name(), proptest::collection::vec(any::<u8>(), 0..8)), 0..6),
        time in proptest::sample::select(vec![world::T1, world::T2, "2025-01-01T00:00:00Z", "x", ""]),
    ) {
        let guard = updates_world().lock().unwrap_or_else(|e| e.into_inner());
        let (w, first, second) = (&guard.0, &guard.1, &guard.2);
        let list: Vec<(&str, &[u8])> = assets.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        for project in ["o/tool", "o/two"] {
            w.gh_release(project, &tag, time, &list, serde_json::json!({}));
        }
        let started = Instant::now();
        let checked = w.client.updates(&w.store, &w.cancel);
        within(20, started, "asking for updates")?;
        let checked = checked.unwrap();
        prop_assert_eq!(checked.len(), 2);
        for (id, result) in &checked {
            prop_assert!(id == first || id == second);
            if let Ok(Some(update)) = result {
                offer_is_safe(&update.offer)?;
                prop_assert_eq!(&update.id, id);
            }
        }
    }
}

/// Without this the two properties above could pass by never reaching an offer.
#[test]
fn the_frames_of_the_two_properties_above_do_reach_an_offer() {
    let guard = updates_world().lock().unwrap_or_else(|e| e.into_inner());
    let w = &guard.0;
    for project in ["o/tool", "o/two"] {
        w.gh_release(project, "v2.0", world::T2, &[("Tool-2.0-x86_64.AppImage", b"a"), ("Two-2.0-x86_64.AppImage", b"b")], serde_json::json!({}));
    }
    let checked = w.client.updates(&w.store, &w.cancel).unwrap();
    let offers: Vec<_> = checked.iter().filter_map(|(_, r)| r.as_ref().ok().and_then(|u| u.as_ref())).collect();
    assert_eq!(offers.len(), 2, "{checked:?}");
    let names: Vec<_> = offers.iter().map(|u| u.offer.file_name.as_str()).collect();
    assert!(names.contains(&"Tool-2.0-x86_64.AppImage") && names.contains(&"Two-2.0-x86_64.AppImage"), "{names:?}");
    let w = disposition_world();
    w.server.set("/dl/frame", server::Resp::ok(b"\x7fELF\x02\x01\x01\0\x41\x49\x02rest".to_vec()).header("Content-Disposition", "attachment; filename=\"../../Name.AppImage\""));
    let Ok(forge::Looked::One(offer)) = w.client.look(&w.server.url(4, "/dl/frame"), &w.cancel) else { panic!("one file") };
    assert_eq!(offer.file_name, "Name.AppImage");
}

// ----------------------------------------------------------------------------------------- icons

proptest! {
    #![proptest_config(config(300))]

    /// A PNG, broken: the result is nothing, or a PNG that keeps no chunk but the ones a picture needs.
    #[test]
    fn a_broken_png_is_refused_or_rewritten(changes in proptest::collection::vec(breaks(120), 0..4), side in prop_oneof![Just(1u32), Just(1024), Just(1025), Just(u32::MAX), any::<u32>()]) {
        let mut bytes = png(side, side);
        for c in &changes {
            apply(&mut bytes, c);
        }
        let started = Instant::now();
        let cleaned = icon::clean_png(&bytes);
        within(5, started, "cleaning a PNG")?;
        if let Ok(clean) = cleaned {
            prop_assert!(icon::is_png(&clean) && clean.len() <= bytes.len() + 64);
            let mut at = 8;
            while at + 8 <= clean.len() {
                let len = u32::from_be_bytes(clean[at..at + 4].try_into().unwrap()) as usize;
                let kind = &clean[at + 4..at + 8];
                prop_assert!([&b"IHDR"[..], b"PLTE", b"tRNS", b"IDAT", b"IEND"].contains(&kind), "chunk {:?}", kind);
                at += 12 + len;
            }
            prop_assert_eq!(at, clean.len());
        }
    }
}

// ----------------------------------------------------------------------------------- regressions
//
// Each failure the properties found is kept here, with the small input that showed it.

mod regressoes {
    use super::*;

    /// backhand adds the start of each table to the offset of the image, and one near the top of the
    /// range overflowed (a panic in a debug build, a wrong place in a release one).
    #[test]
    fn a_table_that_starts_beyond_the_image_is_damage_and_not_an_overflow() {
        let image = &valid_images()[0];
        let squashfs_at = image.len() - plain_squashfs(Compressor::Gzip).len();
        for table in [48usize, 56, 80, 88] {
            for start in [u64::MAX - 5, u64::MAX / 2, 1 << 40] {
                let mut bytes = image.clone();
                bytes[squashfs_at + table..squashfs_at + table + 8].copy_from_slice(&start.to_le_bytes());
                let read = read_bytes_plain("regressao-tabela", &bytes);
                assert!(read.is_err(), "table at {table}, start {start}: {read:?}");
            }
        }
    }

    /// The same addition, reached by the pointer each table holds in its first bytes.
    #[test]
    fn a_pointer_inside_a_table_that_points_beyond_the_image_is_damage_and_not_an_overflow() {
        for which in 0..valid_images().len() {
            let image = &valid_images()[which];
            let squashfs_at = image.len() - plain_squashfs([Compressor::Gzip, Compressor::Xz, Compressor::Zstd][which]).len();
            let le = |at: usize| u64::from_le_bytes(image[squashfs_at + at..squashfs_at + at + 8].try_into().unwrap());
            for table in [48usize, 56, 80, 88] {
                let start = le(table);
                if start == u64::MAX || squashfs_at + start as usize + 8 > image.len() {
                    continue;
                }
                for value in [u64::MAX - 5, u64::MAX / 2, 1 << 40, 0] {
                    let mut bytes = image.clone();
                    let at = squashfs_at + start as usize;
                    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
                    // an error, or a reading: it only must not panic
                    let _ = read_bytes_plain("regressao-ponteiro", &bytes);
                }
            }
        }
    }

    #[test]
    fn a_release_tag_of_nothing_but_what_is_not_shown_is_no_release() {
        let (server, client) = answer_server();
        let release = serde_json::json!({"tag_name": "\u{200b}\u{202e}", "assets": []});
        server.set("/repos/owner/empty/releases/latest", server::Resp::json(release));
        let origin = Origin { forge: Forge::Github, project: "owner/empty".into() };
        assert!(matches!(client.latest(&origin, &gio::Cancellable::new()), Err(koema_appimage::error::Error::BadAnswer)));
    }

    #[test]
    fn a_nul_in_a_release_answer_is_not_a_panic() {
        let (server, client) = answer_server();
        let release = serde_json::json!({"tag_name": "v1", "published_at": "2024\u{0}-01-01T00:00:00Z", "assets": [
            {"name": "a.AppImage", "browser_download_url": "http://127.0.0.1:1/a\u{0}b", "size": 12}]});
        server.set("/repos/owner/nul/releases/latest", server::Resp::json(release));
        let address = format!("http://127.0.0.1:{}/owner/nul/releases/latest", server.port);
        assert!(client.look(&address, &gio::Cancellable::new()).is_err());
        let origin = Origin { forge: Forge::Github, project: "owner/nul".into() };
        assert_eq!(client.latest(&origin, &gio::Cancellable::new()).unwrap().published, None);
    }

    #[test]
    fn the_arabic_letter_mark_does_not_survive_the_cleaning() {
        assert_eq!(desktop::clean_text("a\u{061C}b\u{00AD}c\u{180E}d", 20), "abcd");
    }

    #[test]
    fn a_release_file_named_with_a_path_is_offered_by_its_last_part() {
        let (server, client) = answer_server();
        let release = serde_json::json!({"tag_name": "v1", "assets": [
            {"name": "../../x.AppImage", "browser_download_url": format!("http://127.0.0.1:{}/asset", server.port), "size": 12}]});
        server.set("/repos/owner/regress/releases/latest", server::Resp::json(release));
        let address = format!("http://127.0.0.1:{}/owner/regress/releases/latest", server.port);
        let Ok(forge::Looked::One(offer)) = client.look(&address, &gio::Cancellable::new()) else {
            panic!("one file was offered");
        };
        assert_eq!(offer.file_name, "x.AppImage");
    }
}
