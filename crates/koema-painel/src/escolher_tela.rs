//! The monitors xdg-desktop-portal-wlr offers the user when a program asks to see the screen,
//! as it passes them to its `chooser_cmd` (`chooser_type=dmenu`): a line each,
//! `Monitor: <name> <description>`. What the chooser prints back must be one of those lines,
//! whole; anything else, or nothing, shares nothing.

/// One monitor offered.
#[derive(Debug, PartialEq, Eq)]
pub struct Monitor {
    /// The line as it came, which is what is given back.
    pub line: String,
    pub name: String,
    pub description: String,
}

/// The monitors in `input`, in order; lines that are not a monitor (a window, noise) are left out,
/// as only whole monitors are shared.
pub fn parse(input: &str) -> Vec<Monitor> {
    input
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("Monitor: ")?;
            let (name, description) = rest.split_once(' ').unwrap_or((rest, ""));
            (!name.is_empty()).then(|| Monitor {
                line: line.to_owned(),
                name: name.to_owned(),
                description: description.trim().to_owned(),
            })
        })
        .collect()
}
