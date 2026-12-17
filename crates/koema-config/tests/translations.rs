//! Every catalogue under `po/` (`en.po`, `es.po`, ...) is complete: every text the programs'
//! sources hand to `gettext`, `ngettext` or `noop` has a translation in it that is not empty and
//! not fuzzy, with the same placeholders, the same edge spaces and the same final punctuation as the
//! Portuguese. The texts come from `scripts/po.sh pot`, the same extraction the packages use, so this
//! needs GNU gettext (`xgettext`), which the Arch container and the PKGBUILDs have. A second list,
//! read by a small Rust tokenizer here and not by xgettext, catches a text the extraction misses.

use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Default, Debug)]
struct Entry {
    msgid: String,
    plural: Option<String>,
    msgstr: Vec<String>,
    fuzzy: bool,
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The string after the keyword on `line`, and its continuation lines, unescaped.
fn unquote(line: &str) -> String {
    let inner = line.trim().trim_start_matches(|c: char| c != '"');
    let inner = inner
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or("");
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// The entries of a `.po` or `.pot`, the header (empty msgid) left out.
fn parse(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut current = Entry::default();
    // which string the continuation lines add to: 0 msgid, 1 msgid_plural, 2.. msgstr[i]
    let mut target = 0;
    let mut started = false;
    let finish = |entries: &mut Vec<Entry>, entry: Entry| {
        if !entry.msgid.is_empty() {
            entries.push(entry);
        }
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            if started {
                finish(&mut entries, std::mem::take(&mut current));
                started = false;
            }
        } else if let Some(flags) = line.strip_prefix("#,") {
            current.fuzzy |= flags.contains("fuzzy");
        } else if line.starts_with('#') {
        } else if line.starts_with("msgid_plural") {
            current.plural = Some(unquote(line));
            target = 1;
        } else if line.starts_with("msgid") {
            started = true;
            current.msgid = unquote(line);
            target = 0;
        } else if let Some(rest) = line.strip_prefix("msgstr") {
            started = true;
            current
                .msgstr
                .push(unquote(rest.trim_start_matches(|c: char| c != '"')));
            target = 2 + current.msgstr.len() - 1;
        } else if line.starts_with('"') {
            let more = unquote(line);
            match target {
                0 => current.msgid += &more,
                1 => current.plural.as_mut().expect("a plural").push_str(&more),
                n => current.msgstr[n - 2].push_str(&more),
            }
        }
    }
    if started {
        finish(&mut entries, current);
    }
    entries
}

/// `{name}`, `{}` and `%x` (`%%` too), sorted: what a translation must keep.
fn placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' => {
                let end = chars[i..].iter().position(|&c| c == '}');
                if let Some(end) = end.filter(|&end| {
                    chars[i + 1..i + end]
                        .iter()
                        .all(|c| c.is_alphanumeric() || *c == '_')
                }) {
                    found.push(chars[i..=i + end].iter().collect());
                    i += end;
                }
            }
            '%' if i + 1 < chars.len() => {
                found.push(chars[i..=i + 1].iter().collect());
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    found.sort();
    found
}

/// The problems of the catalogue `language` against the `.pot` files made in `pots`, and how many
/// texts the extraction found.
fn problems_of(language: &str, pots: &Path) -> (Vec<String>, usize) {
    let file = std::fs::read_to_string(root().join(format!("po/{language}.po"))).unwrap();
    let english: HashMap<String, Entry> = parse(&file)
        .into_iter()
        .map(|entry| (entry.msgid.clone(), entry))
        .collect();
    let mut problems = Vec::new();
    if !file.contains(&format!("\"Language: {language}\\n\""))
        || !file.contains("\"Plural-Forms: nplurals=2;")
    {
        problems.push(format!(
            "po/{language}.po: the header lacks Language or the two plural forms"
        ));
    }
    let mut count = 0;
    for domain in [
        "koema-comp",
        "koema-shell",
        "koema-painel",
        "koema-login",
        "koema-lock",
        "koema-hw",
    ] {
        let pot = std::fs::read_to_string(pots.join(format!("{domain}.pot"))).unwrap();
        for text in parse(&pot) {
            count += 1;
            let Some(entry) = english.get(&text.msgid) else {
                problems.push(format!(
                    "{domain}: no {language} text for {:?} (scripts/po.sh update)",
                    text.msgid
                ));
                continue;
            };
            let slots = if text.plural.is_some() { 2 } else { 1 };
            if entry.fuzzy
                || entry.msgstr.len() != slots
                || entry.msgstr.iter().any(|msgstr| msgstr.trim().is_empty())
            {
                problems.push(format!(
                    "{domain}: empty, fuzzy or short {language} text for {:?}",
                    text.msgid
                ));
                continue;
            }
            for (msgstr, source) in entry
                .msgstr
                .iter()
                .zip([&text.msgid, text.plural.as_ref().unwrap_or(&text.msgid)])
            {
                if placeholders(msgstr) != placeholders(source) {
                    problems.push(format!("{domain}: placeholders differ: {source:?} -> {msgstr:?}"));
                }
                if let Some(problem) = edge_problem(source, msgstr) {
                    problems.push(format!("{language}: {problem}: {source:?} -> {msgstr:?}"));
                }
            }
        }
    }
    // the texts the Rust sources hand to the three functions, read without xgettext
    for (text, plural) in source_texts() {
        match english.get(&text) {
            None => problems.push(format!("po/{language}.po lacks {text:?} (read from the sources)")),
            Some(entry)
                if entry.fuzzy
                    || entry.plural != plural
                    || entry.msgstr.iter().any(|msgstr| msgstr.trim().is_empty()) =>
            {
                problems.push(format!(
                    "po/{language}.po: empty, fuzzy or other plural {text:?} (read from the sources)"
                ));
            }
            Some(_) => {}
        }
    }
    (problems, count)
}

/// The final punctuation of a text: one of `: . … ? !`, or none.
fn ending(text: &str) -> Option<char> {
    let last = text.trim_end().chars().last()?;
    ":.…?!".contains(last).then_some(last)
}

/// What differs at the edges of a translation: the spaces the code joins texts with, and the
/// final punctuation (a Spanish `¿` or `¡` opener is at the start, and does not matter).
fn edge_problem(source: &str, msgstr: &str) -> Option<&'static str> {
    let lead = |text: &str| text[..text.len() - text.trim_start().len()].to_owned();
    let trail = |text: &str| text[text.trim_end().len()..].to_owned();
    if lead(source) != lead(msgstr) || trail(source) != trail(msgstr) {
        return Some("leading or trailing whitespace differs");
    }
    // Spanish writes "a. m." and "p. m."
    let am_pm = matches!(source, "AM" | "PM");
    (ending(source) != ending(msgstr) && !am_pm).then_some("final punctuation differs")
}

/// The string literals that are the direct argument of `gettext(`, `ngettext(` (its two texts) and
/// `noop(` in every crate's `src`, read by a tokenizer here and not by xgettext.
fn source_texts() -> BTreeSet<(String, Option<String>)> {
    let mut found = BTreeSet::new();
    let mut files = Vec::new();
    for crate_dir in std::fs::read_dir(root().join("crates")).unwrap() {
        collect_rs(&crate_dir.unwrap().path().join("src"), &mut files);
    }
    for file in files {
        let tokens = tokenize(&std::fs::read_to_string(file).unwrap());
        for (i, token) in tokens.iter().enumerate() {
            let Token::Ident(name) = token else { continue };
            let wanted = match name.as_str() {
                "gettext" | "noop" => 1,
                "ngettext" => 2,
                _ => continue,
            };
            if tokens.get(i + 1) != Some(&Token::Punct('(')) {
                continue;
            }
            // `("a"` or, for `ngettext`, `("a", "b"`
            let Some(Token::Str(text)) = tokens.get(i + 2) else {
                continue;
            };
            let plural = match (wanted, tokens.get(i + 3), tokens.get(i + 4)) {
                (2, Some(Token::Punct(',')), Some(Token::Str(plural))) => Some(plural.clone()),
                _ => None,
            };
            found.insert((text.clone(), plural));
        }
    }
    found
}

fn collect_rs(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_rs(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Ident(String),
    Str(String),
    Punct(char),
}

/// Comments are skipped; strings (escapes, raw strings, `\`-newline continuations) are one token.
fn tokenize(source: &str) -> Vec<Token> {
    let c: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if ch == '"' {
            let (text, end) = plain_string(&c, i);
            tokens.push(Token::Str(text));
            i = end;
        } else if ch == 'r' && raw_hashes(&c, i).is_some() {
            let (text, end) = raw_string(&c, i);
            tokens.push(Token::Str(text));
            i = end;
        } else if ch == 'b' && c.get(i + 1) == Some(&'"') {
            i = plain_string(&c, i + 1).1;
        } else if ch == '\'' {
            // a char literal (`'x'`, `'\n'`) or a lifetime (`'a`)
            if c.get(i + 1) == Some(&'\\') {
                i += 2;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            } else if c.get(i + 2) == Some(&'\'') {
                i += 3;
            } else {
                i += 1;
            }
        } else if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            tokens.push(Token::Ident(c[start..i].iter().collect()));
        } else {
            if !ch.is_whitespace() {
                tokens.push(Token::Punct(ch));
            }
            i += 1;
        }
    }
    tokens
}

/// The number of `#`s of a raw string (`r"`, `r#"`) that starts at `i`.
fn raw_hashes(c: &[char], i: usize) -> Option<usize> {
    let hashes = c[i + 1..].iter().take_while(|&&x| x == '#').count();
    let word_before = i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '_');
    (c.get(i + 1 + hashes) == Some(&'"') && !word_before).then_some(hashes)
}

fn raw_string(c: &[char], i: usize) -> (String, usize) {
    let hashes = raw_hashes(c, i).unwrap();
    let start = i + 2 + hashes;
    let mut end = start;
    while !(c[end] == '"' && c[end + 1..].iter().take_while(|&&x| x == '#').count() >= hashes) {
        end += 1;
    }
    (c[start..end].iter().collect(), end + 1 + hashes)
}

/// The string that starts at the quote `i`, unescaped, and where it ends.
fn plain_string(c: &[char], i: usize) -> (String, usize) {
    let mut out = String::new();
    let mut i = i + 1;
    while c[i] != '"' {
        if c[i] != '\\' {
            out.push(c[i]);
            i += 1;
            continue;
        }
        i += 1;
        match c[i] {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            'x' => {
                let hex: String = c[i + 1..i + 3].iter().collect();
                out.push(u8::from_str_radix(&hex, 16).unwrap() as char);
                i += 2;
            }
            'u' => {
                let close = c[i..].iter().position(|&x| x == '}').unwrap() + i;
                let hex: String = c[i + 2..close].iter().filter(|&&x| x != '_').collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                i = close;
            }
            '\n' | '\r' => {
                // a `\` at the end of a line drops the line break and the next line's indentation
                while c.get(i + 1).is_some_and(|x| x.is_whitespace()) {
                    i += 1;
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    (out, i + 1)
}

#[test]
fn every_text_of_the_sources_has_a_translation_in_every_catalogue_with_the_same_placeholders() {
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("translations");
    let _ = std::fs::remove_dir_all(&out);
    let made = Command::new(root().join("scripts/po.sh"))
        .args(["pot"])
        .arg(&out)
        .output()
        .expect("scripts/po.sh runs (it needs GNU gettext: xgettext)");
    assert!(
        made.status.success(),
        "po.sh pot: {}",
        String::from_utf8_lossy(&made.stderr)
    );
    let mut languages = std::fs::read_dir(root().join("po"))
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension()? == "po").then(|| path.file_stem().unwrap().to_string_lossy().into_owned())
        })
        .collect::<Vec<_>>();
    languages.sort();
    assert!(
        ["en", "es"]
            .iter()
            .all(|wanted| languages.iter().any(|l| l == wanted)),
        "po/ has {languages:?}"
    );
    let mut problems = Vec::new();
    for language in &languages {
        let (found, count) = problems_of(language, &out);
        assert!(count > 1000, "the extraction found only {count} texts");
        problems.extend(found);
    }
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn the_parser_reads_what_the_tests_rely_on() {
    let entries = parse(
        "msgid \"\"\nmsgstr \"Language: en\\n\"\n\n#, fuzzy\nmsgid \"a {n} \"\n\"b\"\nmsgid_plural \"p {n}\"\nmsgstr[0] \"x {n}\"\nmsgstr[1] \"\"\n",
    );
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].msgid, "a {n} b");
    assert!(entries[0].fuzzy);
    assert_eq!(entries[0].msgstr, ["x {n}", ""]);
    assert_eq!(placeholders("{n} 100%% {} %d {x y}"), ["%%", "%d", "{n}", "{}"]);
}

#[test]
fn the_tokenizer_reads_what_the_source_scan_relies_on() {
    let tokens = tokenize(
        "// gettext(\"no\")\nlet a = gettext(\"a\\n \\\"q\\\" \\u{e9}\\\n      b\"); let c = 'x'; let l: &'a str = r#\"r \"raw\"\"#; /* noop(\"no\") */ noop(\"d\")",
    );
    let strings: Vec<_> = tokens
        .iter()
        .filter_map(|t| {
            if let Token::Str(s) = t {
                Some(s.as_str())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(strings, ["a\n \"q\" \u{e9}b", "r \"raw\"", "d"]);
    assert_eq!(
        edge_problem("Disco de ", "Disco de"),
        Some("leading or trailing whitespace differs")
    );
    assert_eq!(edge_problem("Sair?", "¿Salir?"), None);
    assert_eq!(edge_problem("Sair?", "Salir"), Some("final punctuation differs"));
    assert_eq!(edge_problem("Sair…", "Salir…"), None);
}
