//! Property tests of everything this crate reads from outside: a `.flatpakref` file, an app's
//! `metadata`, ids, branches and refs, the texts that come out of them, and what the helper program
//! says on its standard output. For any input the reading never panics, never takes unreasonable time,
//! gives an error or a cleaned value, and what comes out for the screen is plain text.
//!
//! The inputs start from a valid one and break it. `PROPTEST_CASES` raises the number of cases for a
//! long run; nothing is kept in a regression folder: a failure that is fixed becomes a named test
//! (`regressoes` below) with its small input written out.
mod common;

use std::time::{Duration, Instant};

use common::{cancel, fake_helper, scratch};
use koema_flatpak::{
    Action, Flatpak, Kind, Operation, Request, State, flatpakref, flathub, permissions, protocol::Reply, text, types, validate,
};
use proptest::prelude::*;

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
        2 => proptest::sample::select(vec!['<', '>', '&', '/', '\\', '.', '=', ';', '|', '"', '\'', '%', '*', '[', ']', '!', ':', '-', '_', '~']),
        6 => any::<char>(),
        10 => proptest::char::range('a', 'z'),
    ]
}

fn odd_text() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => proptest::collection::vec(odd_char(), 0..120).prop_map(|v| v.into_iter().collect::<String>()),
        1 => (odd_char(), 1000usize..20_000).prop_map(|(c, n)| std::iter::repeat_n(c, n).collect::<String>()),
    ]
}

fn one_plain_line(text: &str, max: usize) -> Result<(), TestCaseError> {
    prop_assert!(text.chars().count() <= max, "{} chars in {:?}", text.chars().count(), text);
    prop_assert!(!text.chars().any(lies), "{:?} in {:?}", text.chars().find(|c| lies(*c)), text);
    prop_assert!(!text.contains(['\n', '\r']));
    Ok(())
}

// --------------------------------------------------------------------------------- the `.flatpakref`

fn ref_value() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => odd_text(),
        1 => proptest::sample::select(vec![
            "org.gnome.Calculator", "stable", "master", "true", "false", flathub::URL, "https://dl.flathub.org/repo", "https://evil.invalid/repo/",
            "https://dl.flathub.org/repo/flathub.flatpakrepo", "../x", "a/b", "-x", "app/org.x.Y/x86_64/stable", "",
        ]).prop_map(String::from),
    ]
}

/// A `.flatpakref` that is valid and then broken: keys repeated or odd, groups repeated, line ends
/// changed.
fn flatpakref_text() -> impl Strategy<Value = String> {
    let key = proptest::sample::select(vec!["Name", "Branch", "Title", "Url", "IsRuntime", "GPGKey", "RuntimeRepo", "SuggestRemoteName", "Homepage", "Icon", "Name[pt]", "", " Name"]);
    let line = prop_oneof![
        8 => (key, ref_value()).prop_map(|(k, v)| format!("{k}={v}")),
        1 => Just("[Flatpak Ref]".to_string()),
        1 => proptest::sample::select(vec!["[Other]", "[", "#comment", "", "no equals sign", "[Flatpak Ref]\nName=org.x.Y"]).prop_map(String::from),
    ];
    (proptest::collection::vec(line, 0..30), proptest::sample::select(vec!["\n", "\r\n", "\r", "\n\n"]), proptest::bool::weighted(0.8), 0usize..3).prop_map(|(lines, end, valid_start, repeat)| {
        let mut out = String::new();
        if valid_start {
            out += &["[Flatpak Ref]", "Name=org.gnome.Calculator", "Branch=stable", &format!("Url={}", flathub::URL), "Title=Calculator", ""].join(end);
        }
        for _ in 0..=repeat {
            out += &lines.join(end);
            out += end;
        }
        out
    })
}

proptest! {
    #![proptest_config(config(400))]

    #[test]
    fn a_flatpakref_is_an_error_or_a_clean_app_of_flathub(text in flatpakref_text()) {
        let started = Instant::now();
        let read = flatpakref::read(&text);
        within(5, started, "reading a flatpakref")?;
        match read {
            Ok(r) => {
                prop_assert!(validate::id(&r.id) && validate::branch(&r.branch));
                if let Some(title) = &r.title {
                    one_plain_line(title, 120)?;
                    prop_assert!(!title.is_empty());
                }
                match r.request() {
                    Request::Install { remote, id, branch } => prop_assert!(remote == flathub::NAME && id == r.id && branch == r.branch),
                    other => prop_assert!(false, "{other:?}"),
                }
            }
            Err(e) => {
                if let flatpakref::RefError::OtherRemote(what) = &e {
                    one_plain_line(what, 120)?;
                }
                prop_assert!(!e.to_string().is_empty());
            }
        }
    }

    #[test]
    fn a_flatpakref_of_any_size_or_any_bytes_is_never_a_panic(text in odd_text(), long in 0usize..3) {
        let text = match long {
            0 => text,
            1 => format!("[Flatpak Ref]\nName=org.x.Y\nTitle={}", text.repeat(10)),
            _ => format!("[Flatpak Ref]\nName=org.x.Y\n{}", "Title=x\n".repeat(9000)),
        };
        let _ = flatpakref::read(&text);
    }
}

// ----------------------------------------------------------------------------- ids, refs and texts

proptest! {
    #![proptest_config(config(600))]

    /// What passes `validate` never begins like an option, holds a slash or is a path.
    #[test]
    fn a_valid_name_never_reaches_a_command_line_as_an_option_or_a_path(text in odd_text()) {
        for (what, ok) in [("id", validate::id(&text)), ("branch", validate::branch(&text)), ("arch", validate::arch(&text)), ("remote", validate::remote(&text))] {
            if ok {
                prop_assert!(!text.contains(['/', '\\', '\0', '\n', ' ']) && !text.starts_with(['-', '.']) && text != "..", "{what} {text:?}");
            }
        }
        if let Some((kind, id, arch, branch)) = validate::parse_ref(&text) {
            prop_assert!(validate::id(id) && validate::arch(arch) && validate::branch(branch));
            prop_assert_eq!(validate::make_ref(kind, id, arch, branch), text);
        }
    }

    #[test]
    fn a_ref_made_of_valid_parts_reads_back(
        id in "[a-z_][a-z0-9_]{0,8}(\\.[a-zA-Z_][a-zA-Z0-9_-]{0,8}){1,3}",
        arch in "[a-z0-9_]{1,10}",
        branch in "[a-zA-Z0-9_][a-zA-Z0-9._+-]{0,10}",
        runtime in any::<bool>(),
    ) {
        let kind = if runtime { Kind::Runtime } else { Kind::App };
        let made = validate::make_ref(kind, &id, &arch, &branch);
        prop_assert_eq!(validate::parse_ref(&made), Some((kind, id.as_str(), arch.as_str(), branch.as_str())));
    }

    #[test]
    fn plain_text_is_one_clean_line_within_its_size(text in odd_text(), max in 1usize..300) {
        let out = text::plain(&text, max);
        one_plain_line(&out, max)?;
        prop_assert!(!out.contains("  ") && out == out.trim(), "{out:?}");
    }
}

// ----------------------------------------------------------------------------------- permissions

fn tokens() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => proptest::sample::select(vec![
            "x11", "wayland", "fallback-x11", "pulseaudio", "session-bus", "ssh-auth", "all", "dri", "usb", "host", "host-os", "home", "~", "~/Documents:ro", "xdg-download",
            "xdg-config/flatpak", "xdg-data/applications:rw", "/etc", "/", "..", "!x11", "if:x11:true", "if:wayland:false", "if:", "devel", "bluetooth", ":ro", "host:create", "",
        ]).prop_map(String::from),
        2 => odd_text(),
    ]
}

fn metadata() -> impl Strategy<Value = String> {
    let group = proptest::sample::select(vec![
        "Context", "Context", "Context", "Session Bus Policy", "System Bus Policy", "Environment", "Extra Data", "USB Devices", "Application", "Runtime", "Extension org.x.Y", "Instance", "Policy Subsystem.Foo", "[", "",
    ]);
    let key = proptest::sample::select(vec![
        "shared", "sockets", "devices", "features", "filesystems", "persistent", "unset-environment", "allow", "talk", "org.freedesktop.Flatpak", "org.x.Y", "name", "enumerable-devices", "FOO", "",
    ]);
    let entry = (key, proptest::collection::vec(tokens(), 0..6), proptest::sample::select(vec![";", ";;", "; ", "\\;"]))
        .prop_map(|(k, v, sep)| format!("{k}={}", v.join(sep)));
    let section = (group, proptest::collection::vec(entry, 0..8)).prop_map(|(g, entries)| format!("[{g}]\n{}\n", entries.join("\n")));
    (proptest::collection::vec(section, 0..8), proptest::sample::select(vec!["\n", "\r\n"]), proptest::bool::weighted(0.8)).prop_map(|(sections, end, app)| {
        let head = if app { "[Application]\nname=org.x.Y\nruntime=org.x.Platform/x86_64/1\n" } else { "" };
        format!("{head}{}", sections.concat()).replace('\n', end)
    })
}

proptest! {
    #![proptest_config(config(400))]

    #[test]
    fn the_permissions_of_any_metadata_are_clean_words_and_never_take_unknown_for_harmless(text in metadata()) {
        let started = Instant::now();
        let items = permissions::read(&text);
        within(5, started, "reading permissions")?;
        prop_assert!(items.len() <= text.len() + 1, "{} items for {} bytes", items.len(), text.len());
        for p in &items {
            one_plain_line(&p.sentence, 400)?;
            one_plain_line(&p.reason, 400)?;
            prop_assert!(!p.sentence.is_empty() && !p.reason.is_empty() && !p.key.is_empty());
            // the key is what the file says, to tell one permission from another: it is not shown
        }
        prop_assert!(items.windows(2).all(|w| w[0].severity <= w[1].severity), "in the order of what matters");
        let keys: std::collections::HashSet<_> = items.iter().map(|p| &p.key).collect();
        prop_assert_eq!(keys.len(), items.len());
        let review = permissions::review(&text);
        one_plain_line(&review.overall, 400)?;
        // a short list never says the app is safe
        prop_assert!(!review.overall.to_lowercase().contains("seguro") || review.overall.contains("não garante") || review.overall.contains("não "));
    }

    /// A token of a list that the file gives is never left out, and one the library does not know is
    /// `Unknown`, never `Low`.
    #[test]
    fn a_granted_token_is_listed_and_a_strange_one_is_unknown(
        list in proptest::sample::select(vec!["shared", "sockets", "devices", "features"]),
        token in proptest::collection::vec(
            prop_oneof![
                3 => proptest::char::range('a', 'z'),
                1 => proptest::sample::select(vec!['-', '_', '.', '/', '~', 'X', '9']),
                1 => proptest::sample::select(BIDI.iter().chain(INVISIBLE.iter()).copied().collect::<Vec<_>>()),
                1 => any::<char>().prop_filter("plain", |c| !c.is_control() && !c.is_whitespace() && !";\\!#".contains(*c)),
            ],
            1..10,
        ).prop_map(|v| v.into_iter().collect::<String>()),
    ) {
        prop_assume!(!token.starts_with("if:"));
        let items = permissions::read(&format!("[Context]\n{list}={token};\n"));
        let found = items.iter().find(|p| p.key == format!("{list}={token}"));
        prop_assert!(found.is_some(), "{items:?}");
        let strange = !token.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        if strange && !token.starts_with(['x', 'w', 'f']) {
            prop_assert_eq!(found.unwrap().severity, permissions::Severity::Unknown, "{:?}", token);
        }
    }

    #[test]
    fn what_an_update_adds_is_in_the_new_metadata(old in metadata(), new in metadata()) {
        let adds = permissions::update_adds(&old, &new);
        let now = permissions::read(&new);
        prop_assert!(adds.iter().all(|a| now.contains(a)));
        prop_assert!(permissions::update_adds(&new, &new).is_empty());
    }
}

// ------------------------------------------------------------------ what the helper says (JSON lines)

fn weird_name() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => proptest::sample::select(vec!["org.gnome.Calculator", "flathub", "stable", "x86_64", "aa", "deadbeef", "../x", "a/b", "-x", "", "ORG.x", "org..x", "org.x-y.Z"]).prop_map(String::from),
        2 => odd_text(),
    ]
}

/// A field that is mostly what the helper would say, and sometimes not.
fn field(valid: &'static str) -> impl Strategy<Value = String> {
    prop_oneof![8 => Just(valid.to_string()), 2 => weird_name()]
}

fn state() -> impl Strategy<Value = State> {
    let remote = (field("flathub"), odd_text(), odd_text(), any::<bool>()).prop_map(|(name, title, url, b)| types::Remote { name, title, url, gpg_verify: b, disabled: !b, real_flathub: b });
    let installed = (
        (field("org.gnome.Calculator"), odd_text(), field("x86_64"), field("stable"), proptest::option::of(odd_text())),
        (field("flathub"), field("deadbeef0123"), proptest::option::of(odd_text()), proptest::option::of(field("org.gnome.Calculator2")), any::<u64>()),
    )
        .prop_map(|((id, name, arch, branch, version), (remote, commit, eol, eol_rebase, size))| types::Installed {
            id,
            name,
            kind: Kind::App,
            arch,
            branch,
            version,
            size,
            remote,
            commit,
            eol,
            eol_rebase,
            pinned: false,
            masked: true,
        });
    (
        proptest::option::of(odd_text()),
        proptest::option::of(prop_oneof![6 => Just("/var/lib/flatpak".to_string()), 1 => Just("../etc".to_string()), 1 => Just("/a/../b".to_string()), 1 => Just("rel/ative".to_string()), 1 => odd_text()]),
        proptest::collection::vec(remote, 0..4),
        proptest::collection::vec(installed, 0..4),
    )
        .prop_map(|(version, path, remotes, installed)| State { flatpak: true, version, path: path.map(Into::into), remotes, installed })
}

/// A JSON line broken a little: cut, a byte changed, a piece repeated.
fn broken(line: String, cut: Option<usize>, repeat: Option<usize>) -> String {
    let mut line = line;
    if let Some(at) = cut {
        let mut at = at.min(line.len());
        while !line.is_char_boundary(at) {
            at -= 1;
        }
        line.truncate(at);
    }
    if let Some(at) = repeat {
        let mut at = at.min(line.len());
        while !line.is_char_boundary(at) {
            at -= 1;
        }
        let piece = line[at..].chars().take(40).collect::<String>();
        line.insert_str(at, &piece);
    }
    line
}

fn flatpak_with_helper(name: &str, line: &str) -> Flatpak {
    let dir = scratch(name);
    std::fs::write(dir.join("line.json"), format!("{line}\n")).unwrap();
    let helper = fake_helper(&dir, "helper", &format!("read command; cat '{}'", dir.join("line.json").display()));
    Flatpak::with(helper, Vec::new(), dir.join("var-app"))
}

proptest! {
    #![proptest_config(config(40))]

    /// What the helper says is checked a second time, as if it were any file.
    #[test]
    fn a_state_the_helper_gives_is_checked_again(state in state(), cut in proptest::option::weighted(0.2, 0usize..4000), repeat in proptest::option::weighted(0.2, 0usize..4000)) {
        let line = broken(serde_json::to_string(&Reply::State(state)).unwrap(), cut, repeat);
        let flatpak = flatpak_with_helper("propriedades-estado", &line);
        let started = Instant::now();
        let result = flatpak.state(&cancel());
        within(20, started, "reading the helper's state")?;
        if let Ok(state) = result {
            if let Some(path) = &state.path {
                prop_assert!(path.is_absolute() && !path.components().any(|c| matches!(c, std::path::Component::ParentDir)), "{path:?}");
            }
            for r in &state.remotes {
                prop_assert!(validate::remote(&r.name));
                one_plain_line(&r.title, 120)?;
                one_plain_line(&r.url, 500)?;
            }
            for i in &state.installed {
                prop_assert!(validate::id(&i.id) && validate::branch(&i.branch) && validate::arch(&i.arch));
                prop_assert!(i.remote.is_empty() || validate::remote(&i.remote));
                prop_assert!(i.commit.len() <= 64 && i.commit.bytes().all(|b| b.is_ascii_hexdigit()));
                one_plain_line(&i.name, 120)?;
                for t in [&i.version, &i.eol].into_iter().flatten() {
                    one_plain_line(t, 200)?;
                }
                prop_assert!(i.eol_rebase.as_deref().is_none_or(validate::id));
            }
            if let Some(v) = &state.version {
                one_plain_line(v, 32)?;
            }
        }
    }

    #[test]
    fn a_plan_the_helper_gives_is_checked_again(
        ops in proptest::collection::vec(
            ((field("org.gnome.Calculator"), field("x86_64"), field("stable"), field("flathub"), field("deadbeef0123")), (any::<u64>(), any::<u64>(), proptest::option::of(odd_text()), proptest::option::of(field("org.gnome.Calculator2")), metadata())),
            0..4,
        ),
        cut in proptest::option::weighted(0.2, 0usize..2000),
    ) {
        let ops: Vec<Operation> = ops
            .into_iter()
            .map(|((id, arch, branch, remote, commit), (download, on_disk, eol, eol_rebase, metadata))| Operation {
                action: Action::Install,
                kind: Kind::App,
                id,
                arch,
                branch,
                remote,
                commit,
                download,
                on_disk,
                eol,
                eol_rebase,
                metadata,
                old_metadata: String::new(),
            })
            .collect();
        let line = broken(serde_json::to_string(&Reply::Planned(ops)).unwrap(), cut, None);
        let flatpak = flatpak_with_helper("propriedades-plano", &line);
        let request = Request::Install { remote: "flathub".into(), id: "org.x.Y".into(), branch: "stable".into() };
        if let Ok(plan) = flatpak.plan(&request, &cancel()) {
            for o in &plan.operations {
                prop_assert!(validate::id(&o.id) && validate::branch(&o.branch) && validate::arch(&o.arch));
                prop_assert!(validate::parse_ref(&o.reference()).is_some());
                prop_assert!(o.commit.bytes().all(|b| b.is_ascii_hexdigit()) && o.metadata.len() <= 256 * 1024);
                for t in [&o.eol].into_iter().flatten() {
                    one_plain_line(t, 200)?;
                }
                // what it asks for is read as the metadata of any app
                for p in o.permissions().items {
                    one_plain_line(&p.sentence, 400)?;
                }
            }
            prop_assert!(plan.download >= plan.operations.iter().map(|o| o.download).max().unwrap_or(0));
        }
    }

    /// The progress a helper tells is of 0 to 100, whatever it says, and of an operation that exists.
    #[test]
    fn progress_is_always_between_nothing_and_everything(
        steps in proptest::collection::vec((0usize..5, proptest::sample::select(vec!["started", "working", "finished"]), any::<u8>()), 0..6),
    ) {
        let dir = scratch("propriedades-progresso");
        let mut script = String::from("read command\n");
        for (index, phase, percent) in &steps {
            script += &format!("echo '{{\"Progress\":{{\"index\":{index},\"phase\":\"{phase}\",\"percent\":{percent}}}}}'\n");
        }
        script += "echo '\"Ran\"'\n";
        let helper = fake_helper(&dir, "helper", &script);
        let flatpak = Flatpak::with(helper, Vec::new(), dir.join("var-app"));
        let op = |id: &str, download: u64| Operation {
            action: Action::Install, kind: Kind::App, id: id.into(), arch: "x86_64".into(), branch: "stable".into(), remote: "tr".into(), commit: "aa".into(),
            download, on_disk: 1, eol: None, eol_rebase: None, metadata: String::new(), old_metadata: String::new(),
        };
        let plan = koema_flatpak::Plan {
            request: Request::Install { remote: "tr".into(), id: "org.x.A".into(), branch: "stable".into() },
            operations: vec![op("org.x.A", 10), op("org.x.B", u64::MAX - 70_000)],
            download: 0,
            on_disk: 2,
        };
        let mut seen = Vec::new();
        let _ = flatpak.run(&plan, &mut |p| seen.push(p), &cancel());
        for p in seen {
            prop_assert!(p.percent <= 100 && p.total <= 100 && p.index < p.count, "{p:?}");
        }
    }
}

/// Without this the two properties above could pass by only ever reaching a refusal.
#[test]
fn a_state_and_a_plan_that_are_what_the_helper_would_say_are_taken() {
    let installed = types::Installed {
        id: "org.gnome.Calculator".into(), name: "Calculadora".into(), kind: Kind::App, arch: "x86_64".into(), branch: "stable".into(), version: Some("1.0".into()),
        size: 5, remote: "flathub".into(), commit: "deadbeef0123".into(), eol: None, eol_rebase: None, pinned: false, masked: false,
    };
    let remote = types::Remote { name: "flathub".into(), title: "Flathub".into(), url: "https://dl.flathub.org/repo/".into(), gpg_verify: true, disabled: false, real_flathub: true };
    let state = State { flatpak: true, version: Some("1.16".into()), path: Some("/var/lib/flatpak".into()), remotes: vec![remote], installed: vec![installed] };
    let line = serde_json::to_string(&Reply::State(state.clone())).unwrap();
    assert_eq!(flatpak_with_helper("propriedades-moldura-estado", &line).state(&cancel()).unwrap(), state);
    let op = Operation {
        action: Action::Install, kind: Kind::App, id: "org.gnome.Calculator".into(), arch: "x86_64".into(), branch: "stable".into(), remote: "flathub".into(),
        commit: "deadbeef0123".into(), download: 1, on_disk: 2, eol: None, eol_rebase: None, metadata: "[Context]\nsockets=x11;\n".into(), old_metadata: String::new(),
    };
    let line = serde_json::to_string(&Reply::Planned(vec![op])).unwrap();
    let request = Request::Install { remote: "flathub".into(), id: "org.gnome.Calculator".into(), branch: "stable".into() };
    let plan = flatpak_with_helper("propriedades-moldura-plano", &line).plan(&request, &cancel()).unwrap();
    assert_eq!(plan.operations.len(), 1);
    assert_eq!(plan.operations[0].permissions().items.len(), 1);
}

// ----------------------------------------------------------------------------------- regressions
//
// Each failure the properties found is kept here, with the small input that showed it.

mod regressoes {
    use super::*;

    #[test]
    fn what_draws_nothing_between_blanks_leaves_no_blank_behind() {
        assert_eq!(text::plain("\u{61c}\t\u{61c}", 1), "");
        assert_eq!(text::plain("a \u{200b} b", 20), "a b");
    }

    #[test]
    fn the_blank_fillers_and_the_grapheme_joiner_are_not_shown() {
        assert_eq!(text::plain("a\u{034f}b\u{3164}c\u{ffa0}d\u{115f}e\u{1160}f\u{206a}g", 20), "abcdefg");
    }
}
