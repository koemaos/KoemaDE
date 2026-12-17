//! `timer.toml`: the times of the Pomodoro of the timer Widget, in whole minutes. A file that is
//! missing or empty is the usual 25, 5, 15 and 4.
//!
//! ```toml
//! [pomodoro]
//! focus = 25         # minutes of each focus
//! short_break = 5    # minutes of the break after a focus
//! long_break = 15    # minutes of the break after the last focus of a round
//! rounds = 4         # focuses before the long break
//! ```
//!
//! The Painel of the Widget writes the times the person sets, and only those that differ from the
//! usual: setting one back to its usual takes its key out of the file.

use std::{ops::RangeInclusive, path::Path};

use gettextrs::gettext;
use toml_edit::{Item, value};

use crate::{FileError, Key, Model, integer, set_all};

/// What each time may be, in minutes; `rounds` in focuses.
pub const FOCUS: RangeInclusive<i64> = 1..=180;
pub const SHORT_BREAK: RangeInclusive<i64> = 1..=60;
pub const LONG_BREAK: RangeInclusive<i64> = 1..=120;
pub const ROUNDS: RangeInclusive<i64> = 1..=12;

/// What `timer.toml` says: the minutes of each phase of the Pomodoro, and how many focuses come
/// before the long break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pomodoro {
    pub focus: u32,
    pub short_break: u32,
    pub long_break: u32,
    pub rounds: u32,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Self {
            focus: 25,
            short_break: 5,
            long_break: 15,
            rounds: 4,
        }
    }
}

impl Pomodoro {
    /// Whether every time is inside its range, which is what the file reads back as it is.
    pub fn is_valid(&self) -> bool {
        [
            (self.focus, &FOCUS),
            (self.short_break, &SHORT_BREAK),
            (self.long_break, &LONG_BREAK),
            (self.rounds, &ROUNDS),
        ]
        .iter()
        .all(|(number, range)| range.contains(&i64::from(*number)))
    }
}

/// Writes `times` into `file` as the `[pomodoro]` table, in one step with what the file already
/// holds kept (comments, order, keys this version does not know): a time equal to the usual one
/// is taken out. A file that is not TOML is not written over, and times out of their range are
/// not written at all.
pub fn save_pomodoro(file: &Path, times: &Pomodoro) -> Result<(), FileError> {
    if !times.is_valid() {
        return Err(FileError {
            file: file.to_owned(),
            line: None,
            reason: gettext("os tempos do Pomodoro estão fora dos limites"),
        });
    }
    let usual = Pomodoro::default();
    let item = |new: u32, usual: u32| (new != usual).then(|| value(i64::from(new)));
    let changes: [(&[&str], Option<Item>); 4] = [
        (&["pomodoro", "focus"], item(times.focus, usual.focus)),
        (
            &["pomodoro", "short_break"],
            item(times.short_break, usual.short_break),
        ),
        (
            &["pomodoro", "long_break"],
            item(times.long_break, usual.long_break),
        ),
        (&["pomodoro", "rounds"], item(times.rounds, usual.rounds)),
    ];
    set_all(file, &changes)
}

impl Model for Pomodoro {
    const FILE: &'static str = "timer.toml";
    const KEYS: &'static [Key<Self>] = &[
        Key {
            path: &["pomodoro", "focus"],
            description: "Os minutos de cada foco do Pomodoro, de 1 a 180 (25 sem a chave).",
            get: |c| value(i64::from(c.focus)),
            set: |c, item| {
                c.focus = integer(item, FOCUS)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["pomodoro", "short_break"],
            description: "Os minutos da pausa curta, depois de cada foco, de 1 a 60 (5 sem a chave).",
            get: |c| value(i64::from(c.short_break)),
            set: |c, item| {
                c.short_break = integer(item, SHORT_BREAK)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["pomodoro", "long_break"],
            description: "Os minutos da pausa longa, depois do último foco de uma rodada, de 1 a 120 (15 sem a chave).",
            get: |c| value(i64::from(c.long_break)),
            set: |c, item| {
                c.long_break = integer(item, LONG_BREAK)? as u32;
                Ok(())
            },
        },
        Key {
            path: &["pomodoro", "rounds"],
            description: "Quantos focos vêm antes da pausa longa, de 1 a 12 (4 sem a chave).",
            get: |c| value(i64::from(c.rounds)),
            set: |c, item| {
                c.rounds = integer(item, ROUNDS)? as u32;
                Ok(())
            },
        },
    ];
}
