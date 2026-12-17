//! The next event as the Widget of the Ilha, the clock of the Barra de Tarefas and the Painel
//! show it: whether it is near enough to show, and when to ask again.
//!
//! The question is [`crate::events::store::Store::next`]'s, which gives the next event whenever it
//! is, even in years. Showing it is decided here: an event shows from 24 hours before it
//! starts, through the time it goes on.

use gettextrs::gettext;

use super::words::{long_date, short_date};
use crate::events::{next::Next, time::Date};

/// How long before an event starts it begins to show.
pub const HORIZON: i64 = 24 * 3600;

/// The next event, ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upcoming {
    /// "Dentista às 15:00".
    pub text: String,
    /// The day it is on, for the Painel's line to lead to.
    pub day: Date,
}

/// The event to show at `now` (seconds since 1970-01-01 UTC, `today` its day on the machine's
/// clock), or none when it is farther than [`HORIZON`]. The day to lead to is the one it starts
/// on, or today for one that started before.
pub fn upcoming(next: Option<&Next>, now: i64, today: Date) -> Option<Upcoming> {
    let next = next?;
    (next.occurrence.start_unix - now < HORIZON).then(|| Upcoming {
        text: next.text.clone(),
        day: next.occurrence.start.date.max(today),
    })
}

/// When to look again: the instant the answer may change, or the one the event comes inside the
/// horizon, whichever is first. `None` when there is no event.
pub fn wake_at(next: Option<&Next>, now: i64) -> Option<i64> {
    let next = next?;
    let enters = next.occurrence.start_unix - HORIZON;
    Some(if enters > now && enters < next.changes_at {
        enters
    } else {
        next.changes_at
    })
}

/// The line the Painel opens with, "A seguir: Dentista às 15:00".
pub fn line(upcoming: &Upcoming) -> String {
    gettext("A seguir: {event}").replace("{event}", &upcoming.text)
}

/// What the Widget of the Ilha shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The date, short: "dom, 13 dez".
    pub date: String,
    /// The next event when there is one to show; the Widget cuts it to its width.
    pub event: Option<String>,
    /// What the Widget says when the pointer rests on it, and a screen reader after its name.
    pub tooltip: String,
}

pub fn shown(today: Date, upcoming: Option<&Upcoming>) -> Shown {
    Shown {
        date: short_date(today),
        event: upcoming.map(|upcoming| upcoming.text.clone()),
        tooltip: tooltip(today, upcoming),
    }
}

/// The date in full and, when there is one to show, the next event: the tooltip of the Widget of
/// the Ilha and of the clock of the Barra de Tarefas.
pub fn tooltip(today: Date, upcoming: Option<&Upcoming>) -> String {
    let day = long_date(today);
    match upcoming {
        Some(upcoming) => format!("{day}\n{}", line(upcoming)),
        None => day,
    }
}
