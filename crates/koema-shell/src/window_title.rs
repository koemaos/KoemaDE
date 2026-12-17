//! The Ilha's title of the active window. Its source is the window list, the same as the open
//! apps' ([`crate::apps::Window`]): a window's monitor is the one Koema Comp tells there, that of
//! its Área de Trabalho; tests pass plain lists.

use crate::apps::Window;

/// What the Widget shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Title {
    /// The title, cut.
    pub shown: String,
    /// The whole title, for the tooltip.
    pub whole: String,
}

/// The title of the active window among `windows` if it is on `monitor`: its first `max_length`
/// letters, then an ellipsis if it has more. None with no active window there, or one with no
/// title.
pub fn shown<H, M: PartialEq>(windows: &[Window<H, M>], monitor: &M, max_length: u32) -> Option<Title> {
    let window = windows
        .iter()
        .find(|w| w.active && w.monitors.contains(monitor))?;
    if window.title.is_empty() {
        return None;
    }
    Some(cut(&window.title, max_length))
}

/// `whole` to show: its first `max_length` letters, then an ellipsis if it has more.
pub fn cut(whole: &str, max_length: u32) -> Title {
    // shortcut: cuts chars, which may split a combined emoji; cutting graphemes needs a dependency
    let shown = match whole.char_indices().nth(max_length as usize) {
        Some((at, _)) => format!("{}…", whole[..at].trim_end()),
        None => whole.to_owned(),
    };
    Title {
        shown,
        whole: whole.to_owned(),
    }
}
