//! What xdg-desktop-portal-wlr offers the user when a program asks to see the screen, as it
//! passes it to its `chooser_cmd` (`chooser_type=dmenu`): a line each, `Monitor: <name>
//! <description>` for a whole monitor and `Window: <a> (<b>)` for a window. What the chooser
//! prints back must be one of those lines, whole; anything else, or nothing, shares nothing.
//!
//! The two fields of a `Window:` line are not known for certain (the portal's source was not
//! read, only its binary): the parser takes the text before the last ` (` and the text inside the
//! last pair of parentheses, and tells the window's title from its application by what a window
//! list's identifier looks like (the 32 letters and digits Koema Comp gives each window): that
//! field is the identifier, the other the title, and the application is not known. A line that
//! does not fit still lists, whole, as the title.

/// What is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A whole monitor.
    Monitor,
    /// One window.
    Window,
}

/// One monitor or one window offered.
#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    pub kind: Kind,
    /// The line as it came, which is what is given back.
    pub line: String,
    /// A monitor's name, a window's title.
    pub title: String,
    /// A monitor's description, a window's application; empty when there is none.
    pub detail: String,
}

/// The monitors and windows in `input`, in order; lines that are neither (noise) are left out.
pub fn parse(input: &str) -> Vec<Choice> {
    input
        .lines()
        .filter_map(|line| {
            if let Some(rest) = line.strip_prefix("Monitor: ") {
                let (name, description) = rest.split_once(' ').unwrap_or((rest, ""));
                (!name.is_empty()).then(|| Choice {
                    kind: Kind::Monitor,
                    line: line.to_owned(),
                    title: name.to_owned(),
                    detail: description.trim().to_owned(),
                })
            } else {
                let rest = line.strip_prefix("Window: ")?.trim();
                (!rest.is_empty()).then(|| window(line, rest))
            }
        })
        .collect()
}

/// Whether `text` is a window list's identifier: letters and digits, no space, 32 of them.
fn is_identifier(text: &str) -> bool {
    text.len() == 32 && text.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The window `rest` (the line after `Window: `) offers.
fn window(line: &str, rest: &str) -> Choice {
    let (first, second) = match rest.strip_suffix(')').and_then(|r| r.rsplit_once(" (")) {
        Some((first, second)) => (first.trim(), second.trim()),
        None => (rest, ""),
    };
    // the identifier is for the portal; the user reads the other field
    let (title, detail) = match (is_identifier(first), is_identifier(second)) {
        (true, false) => (second, ""),
        (false, true) => (first, ""),
        _ => (first, second),
    };
    let title = if title.is_empty() { rest } else { title };
    Choice {
        kind: Kind::Window,
        line: line.to_owned(),
        title: title.to_owned(),
        detail: detail.to_owned(),
    }
}

/// Gives each window the portal named by its title alone the application Koema Comp says has that
/// title (`windows`, the query channel's list), when exactly one window has it: the portal's line
/// carries the title and the window's identifier, and no application.
pub fn fill_applications(choices: &mut [Choice], windows: &serde_json::Value) {
    let listed: Vec<(&str, &str)> = (windows.as_array().into_iter().flatten())
        .filter_map(|w| Some((w.get("title")?.as_str()?, w.get("app_id")?.as_str()?)))
        .collect();
    for choice in choices.iter_mut().filter(|c| c.kind == Kind::Window && c.detail.is_empty()) {
        let mut same = listed.iter().filter(|(title, _)| *title == choice.title);
        if let (Some((_, app)), None) = (same.next(), same.next()) {
            choice.detail = (*app).to_owned();
        }
    }
}
