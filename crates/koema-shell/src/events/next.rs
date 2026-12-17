//! The next event, for the Widget of the Ilha, the clock of the Barra de Tarefas and the Painel:
//! which one it is, the short text to show for it, and when that answer changes, so the
//! interface sets one [`crate::boottime::Alarm`] for it instead of asking again and again.
//!
//! Which one: the first event that has not ended, by the day it matters on (today for what is
//! going on, else the day it starts), an event with a time before a whole-day one of the same
//! day, then by when it started, then by title. So what is going on counts until it ends, and
//! an all-day birthday does not hide the dentist at 15:00. An event of no length counts as one
//! minute long, so "Dentista às 15:00" does not vanish at 15:00:00.

use std::time::Duration;

use gettextrs::gettext;
use glib::{DateTime, TimeZone};
use koema_config::shell::Clock;

use super::{
    event::one_line,
    store::{Occurrence, Store},
    time::{Date, Zones},
};

/// The answer: what to show, and until when it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Next {
    pub occurrence: Occurrence,
    /// "Dentista às 15:00", "Reunião em 20 min", "Reunião agora", "Aniversário da Ana amanhã":
    /// the title on one line and when, the time in the format of the clock of the Barra de
    /// Tarefas and the date in the session language's.
    pub text: String,
    /// The first instant (seconds since 1970-01-01 UTC) at which the text, or which event it is,
    /// may be another: the minute of a countdown turning, the start, the end, midnight.
    pub changes_at: i64,
}

impl Next {
    /// The time from `now` to [`Next::changes_at`], for an alarm on the boot clock:
    /// `boottime::now() + next.wait(&now)`.
    pub fn wait(&self, now: &DateTime) -> Duration {
        Duration::from_secs(u64::try_from(self.changes_at - now.to_unix()).unwrap_or(0))
    }
}

/// How long an event of no length counts as going on.
const MINIMUM: i64 = 60;
/// Under this many seconds to the start the text counts the minutes.
const COUNTDOWN: i64 = 3600;
/// The windows tried, in days from today, each only when the one before found nothing: the
/// answer is nearly always in the first, and a Feb 29 in the last.
const REACH: [i64; 4] = [2, 15, 400, 3000];

pub(crate) fn ends_at(occurrence: &Occurrence) -> i64 {
    if occurrence.all_day {
        occurrence.end_unix
    } else {
        occurrence.end_unix.max(occurrence.start_unix + MINIMUM)
    }
}

impl Store {
    /// The next event from `now` (whose zone is the machine's), or `None` when there is none in
    /// the next eight years. Whether to show one that is a month away is the interface's.
    pub fn next(&self, now: &DateTime, clock: Clock) -> Option<Next> {
        let local = now.timezone();
        let zones = Zones::new(&local);
        let now = now.to_unix();
        let today = zones.local_reading(now).date;
        for days in REACH {
            let found = self.gather(&zones, now - MINIMUM, zones.day_start(today.add_days(days)));
            let best =
                (found.into_iter().filter(|occurrence| ends_at(occurrence) > now)).min_by_key(|occurrence| {
                    (
                        occurrence.start.date.max(today),
                        occurrence.all_day,
                        occurrence.start_unix,
                        occurrence.title.to_lowercase(),
                        occurrence.id.uid.clone(),
                    )
                });
            if let Some(occurrence) = best {
                let (text, boundary) = describe(&occurrence, now, today, &local, clock);
                let midnight = zones.day_start(today.add_days(1));
                let changes_at = boundary.min(ends_at(&occurrence)).min(midnight).max(now + 1);
                return Some(Next {
                    occurrence,
                    text,
                    changes_at,
                });
            }
        }
        None
    }
}

/// The time of day as the clock of the Barra de Tarefas writes it, without the date.
pub(crate) fn time_text(instant: i64, local: &TimeZone, clock: Clock) -> String {
    let at = DateTime::from_unix_utc(instant)
        .and_then(|at| at.to_timezone(local))
        .expect("an instant of an event is within GLib's years");
    crate::clock::text(
        &at,
        match clock {
            Clock::Hours24 | Clock::Hours24Date => Clock::Hours24,
            Clock::Hours12 | Clock::Hours12Date => Clock::Hours12,
        },
    )
}

pub(crate) fn date_text(date: Date, local: &TimeZone) -> String {
    DateTime::new(
        local,
        date.year,
        i32::from(date.month),
        i32::from(date.day),
        0,
        0,
        0.0,
    )
    // TRANSLATORS: a day and month, a strftime format as GLib's g_date_time_format takes it,
    // after the title of the event on the Ilha ("Aniversário da Ana 14/12")
    .and_then(|at| at.format(&gettext("%d/%m")))
    .map(String::from)
    .unwrap_or_default()
}

/// The words for an event and the first instant they may change at, for its own reasons.
fn describe(occurrence: &Occurrence, now: i64, today: Date, local: &TimeZone, clock: Clock) -> (String, i64) {
    let title = match one_line(&occurrence.title) {
        title if title.is_empty() => gettext("Sem título"),
        title => title,
    };
    let start_day = occurrence.start.date;
    let (words, boundary) = if occurrence.all_day {
        let words = if start_day <= today {
            gettext("{title} hoje")
        } else if start_day == today.add_days(1) {
            gettext("{title} amanhã")
        } else {
            gettext("{title} {date}")
        };
        (words, i64::MAX)
    } else {
        let left = occurrence.start_unix - now;
        if left <= 0 {
            (gettext("{title} agora"), i64::MAX)
        } else if left <= COUNTDOWN {
            // the minutes left, a part of a minute counting as one
            let minutes = (left + 59) / 60;
            (
                gettext("{title} em {minutes} min").replace("{minutes}", &minutes.to_string()),
                occurrence.start_unix - 60 * (minutes - 1),
            )
        } else {
            let words = if start_day == today {
                gettext("{title} às {time}")
            } else if start_day == today.add_days(1) {
                gettext("{title} amanhã às {time}")
            } else {
                gettext("{title} {date} às {time}")
            };
            (words, occurrence.start_unix - COUNTDOWN)
        }
    };
    let text = words
        .replace("{time}", &time_text(occurrence.start_unix, local, clock))
        .replace("{date}", &date_text(start_day, local))
        .replace("{title}", &title);
    (text, boundary)
}
