// SPDX-License-Identifier: GPL-3.0-or-later
//! The `.desktop` an AppImage carries, read, and the menu entry the Loja writes in its place.
//!
//! The way the file is read (first group only, a repeated group skipped, the first value of a key
//! wins, lines trimmed) is ported from `parse` in `src/appimagedesktop.cpp` of the CachyOS package
//! installer, Copyright (C) 2022-2026 Vladislav Nepogodin, GPL-3.0-or-later. The entry is not: the
//! installer copies a list of the file's keys, this writes a closed list from values it cleaned.

use crate::answer::{MAX_CATEGORIES, MAX_CLASS_CHARS, MAX_COMMENT_CHARS, MAX_NAME_CHARS, MAX_VERSION_CHARS};

/// The Categories a menu entry may carry (the registered main and additional ones that make sense
/// for something a person installs). Anything else in the file is dropped.
const CATEGORIES: &[&str] = &[
    "AudioVideo",
    "Audio",
    "Video",
    "Development",
    "Education",
    "Game",
    "Graphics",
    "Network",
    "Office",
    "Science",
    "System",
    "Utility",
    "WebBrowser",
    "Email",
    "Chat",
    "InstantMessaging",
    "IRCClient",
    "FileTransfer",
    "P2P",
    "Player",
    "Recorder",
    "Music",
    "TextEditor",
    "IDE",
    "Debugger",
    "Building",
    "2DGraphics",
    "3DGraphics",
    "Photography",
    "RasterGraphics",
    "VectorGraphics",
    "Viewer",
    "Archiving",
    "Compression",
    "FileManager",
    "TerminalEmulator",
    "Monitor",
    "Emulator",
    "Calendar",
    "ContactManagement",
    "Database",
    "Spreadsheet",
    "WordProcessor",
    "Presentation",
    "VideoConference",
    "Telephony",
    "Maps",
    "Translation",
    "Calculator",
    "Clock",
    "Engineering",
    "Electronics",
    "Math",
    "Simulation",
    "ActionGame",
    "AdventureGame",
    "ArcadeGame",
    "BoardGame",
    "CardGame",
    "LogicGame",
    "RolePlaying",
    "Shooter",
    "SportsGame",
    "StrategyGame",
    "BlocksGame",
    "KidsGame",
    "Sequencer",
    "Midi",
    "Mixer",
    "Tuner",
    "TV",
    "AudioVideoEditing",
    "DiscBurning",
    "Security",
    "Accessibility",
    "Dictionary",
    "Documentation",
    "News",
    "Publishing",
    "ProjectManagement",
    "RevisionControl",
    "GUIDesigner",
    "Profiling",
    "WebDevelopment",
    "Feed",
    "Finance",
    "HamRadio",
    "Literature",
    "Art",
];

/// What a `.desktop` says that the Loja keeps.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub comment: Option<String>,
    pub categories: Vec<String>,
    pub terminal: bool,
    pub version: Option<String>,
    pub wm_class: Option<String>,
    pub icon: Option<String>,
}

/// Control characters become spaces, the ones that reorder or hide text are dropped, spaces
/// collapse, and the result is cut to `max` characters.
pub fn clean_text(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let hidden = matches!(c, '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}');
        if hidden {
            continue;
        }
        let c = if c.is_control() || c.is_whitespace() {
            ' '
        } else {
            c
        };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        out.push(c);
    }
    out.chars().take(max).collect::<String>().trim_end().to_string()
}

/// An icon name as the file gives it: a theme name or a file name in the image root, never a path.
pub fn valid_icon_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

pub fn valid_class(class: &str) -> bool {
    !class.is_empty()
        && class.chars().count() <= MAX_CLASS_CHARS
        && class
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

pub fn known_categories(list: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in list.split(';').map(str::trim) {
        if CATEGORIES.contains(&c) && !out.iter().any(|o| o == c) && out.len() < MAX_CATEGORIES {
            out.push(c.to_string());
        }
    }
    out
}

/// The `[Desktop Entry]` group of the file, or `None` if it has no `Name` or is not an application.
pub fn parse(text: &str) -> Option<Entry> {
    let mut seen: Vec<&str> = Vec::new();
    let (mut skip, mut in_main) = (true, false);
    let mut values: Vec<(&str, &str)> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let group = &line[1..line.len() - 1];
            skip = seen.contains(&group);
            if !skip {
                seen.push(group);
            }
            in_main = !skip && group == "Desktop Entry";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if skip || !in_main || key.is_empty() || values.iter().any(|(k, _)| *k == key) {
            continue;
        }
        values.push((key, value.trim()));
    }
    let get = |key: &str| values.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    if get("Type").is_some_and(|t| t != "Application") {
        return None;
    }
    let name = clean_text(get("Name")?, MAX_NAME_CHARS);
    if name.is_empty() {
        return None;
    }
    let text_of = |key, max| get(key).map(|v| clean_text(v, max)).filter(|v| !v.is_empty());
    Some(Entry {
        name,
        comment: text_of("Comment", MAX_COMMENT_CHARS),
        categories: known_categories(get("Categories").unwrap_or("")),
        terminal: get("Terminal") == Some("true"),
        version: text_of("X-AppImage-Version", MAX_VERSION_CHARS),
        wm_class: get("StartupWMClass")
            .filter(|c| valid_class(c))
            .map(str::to_string),
        icon: get("Icon").filter(|i| valid_icon_name(i)).map(str::to_string),
    })
}

/// Our id for an app: `[a-z0-9-]`, made from the name and never from the file's own bytes beyond that.
pub fn make_id(name: &str) -> String {
    let mut id = String::new();
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() {
            c.to_ascii_lowercase()
        } else {
            '-'
        };
        if c != '-' || !(id.is_empty() || id.ends_with('-')) {
            id.push(c);
        }
        if id.len() >= 40 {
            break;
        }
    }
    let id = id.trim_end_matches('-');
    if id.is_empty() {
        "app".to_string()
    } else {
        id.to_string()
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 60
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// First line of every entry we write: what removal looks for before it deletes one.
pub const MARKER: &str =
    "# Written by the Loja do KoemaOS for an AppImage it keeps; it is rewritten, do not edit.";

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\")
}

/// What goes in an entry. Nothing here is taken as is: `generate` cleans it.
pub struct EntryFields<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub comment: Option<&'a str>,
    pub categories: &'a [String],
    pub terminal: bool,
    /// Absolute path of the kept icon, if there is one.
    pub icon_path: Option<&'a str>,
    /// Only if it collides with no installed entry (the caller checks).
    pub wm_class: Option<&'a str>,
}

/// The menu entry, from a closed list of keys: Type, Name, Comment, Exec, Icon, Terminal,
/// Categories and StartupWMClass. `MimeType`, actions, `TryExec`, `Path` and the rest of the file's
/// keys are never written.
pub fn generate(f: &EntryFields) -> String {
    let name = Some(clean_text(f.name, MAX_NAME_CHARS))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| f.id.to_string());
    let mut out = format!(
        "{MARKER}\n[Desktop Entry]\nType=Application\nName={}\n",
        escape(&name)
    );
    if let Some(c) = f
        .comment
        .map(|c| clean_text(c, MAX_COMMENT_CHARS))
        .filter(|c| !c.is_empty())
    {
        out += &format!("Comment={}\n", escape(&c));
    }
    out += &format!("Exec=koema-appimage-abrir {}\n", f.id);
    let icon = f
        .icon_path
        .filter(|p| p.starts_with('/') && !p.chars().any(char::is_control))
        .unwrap_or("application-x-executable");
    out += &format!("Icon={}\nTerminal={}\n", escape(icon), f.terminal);
    let categories = known_categories(&f.categories.join(";"));
    if !categories.is_empty() {
        out += &format!("Categories={};\n", categories.join(";"));
    }
    if let Some(class) = f.wm_class.filter(|c| valid_class(c)) {
        out += &format!("StartupWMClass={class}\n");
    }
    out
}
