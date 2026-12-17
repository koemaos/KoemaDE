//! What the calendar tells of ahead of time: which reminders are due, whether one is too late to
//! tell of, what the person is told, and which have been told, so that none is told twice, not
//! after the Shell starts again nor after the clock is set back. It reads no clock: the time is
//! the question's, so the tests choose it.

use std::{collections::BTreeSet, path::PathBuf};

use gettextrs::gettext;
use glib::{DateTime, TimeZone};
use koema_config::shell::Clock;

use crate::events::{
    event::one_line,
    next::{date_text, ends_at, time_text},
    store::{Reminder, Store},
    time::{Date, Zones},
};

/// How late a reminder is still told of, in seconds, counted from the instant it was due: a Shell
/// that starts, or a machine that wakes, up to this long after it, tells of it once. After that
/// it no longer helps. A reminder of a whole-day event is told of at any time of the event's
/// days, as it has no hour to be late for. Neither is told of when the person saves the event
/// here after it was due: they have just written it.
pub const LATE: i64 = 15 * 60;
/// How far back a due reminder is looked for, in seconds: what a whole-day event can still tell of.
const LOOK_BACK: i64 = 8 * 86_400;
/// How long what was told of is remembered, in seconds: longer than [`LOOK_BACK`], so that what is
/// still looked for is never forgotten and told of again.
const KEEP: i64 = LOOK_BACK + 2 * 86_400;
/// The windows tried, in days from now, for the next reminder, each only when the one before found
/// none: it is nearly always in the first.
const REACH: [i64; 4] = [2, 15, 400, 3000];

/// What the person is told of a reminder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The title of the event.
    pub title: String,
    /// When it is: "Hoje às 15:00", "Amanhã, o dia todo".
    pub body: String,
    /// The day of the event, which clicking on the notice opens the Painel on.
    pub day: Date,
}

/// The file the Koema Shell keeps what it told of in: `$XDG_STATE_HOME/koema/`, else
/// `~/.local/state/koema/`. None without a home.
pub fn memory_path() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|state| !state.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(state.join("koema/lembretes-avisados"))
}

/// The reminders told of: one is the instant it was due and the UID of its event. The same pair
/// is the same reminder whatever the clock does, and a changed time or alarm is another.
#[derive(Debug, Default)]
pub struct Told {
    keys: BTreeSet<(i64, String)>,
    file: Option<PathBuf>,
}

impl Told {
    /// What `file` says was told of; nothing for no file, or one that cannot be read. What is
    /// told of from now on is written there.
    pub fn open(file: Option<PathBuf>) -> Told {
        let keys = (file.as_ref())
            .and_then(|file| std::fs::read_to_string(file).ok())
            .map(|text| {
                text.lines()
                    .filter_map(|line| {
                        let (at, uid) = line.split_once(' ')?;
                        Some((at.parse().ok()?, uid.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Told { keys, file }
    }

    pub fn has(&self, at: i64, uid: &str) -> bool {
        self.keys.contains(&(at, uid.to_owned()))
    }

    /// Notes that the reminder was told of at `now`, and forgets what is too old to matter. A file
    /// that cannot be written is only a line in the log: the reminder is told of this once.
    pub fn add(&mut self, at: i64, uid: &str, now: i64) {
        self.keys.insert((at, uid.to_owned()));
        self.keys.retain(|(at, _)| *at > now - KEEP);
        let Some(file) = &self.file else { return };
        let text: String = (self.keys.iter())
            .map(|(at, uid)| format!("{at} {uid}\n"))
            .collect();
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, text));
        if let Err(error) = written {
            eprintln!(
                "{} {error}",
                gettext("Koema Shell: não guardou os lembretes já avisados:")
            );
        }
    }
}

/// Whether a reminder that was due at `reminder.at` is told of at `now`.
fn is_fresh(reminder: &Reminder, now: i64) -> bool {
    let (at, end) = (reminder.at, ends_at(&reminder.occurrence));
    // an event that was over before the reminder was due is told of only by a reminder meant for
    // after it
    let stale = end <= now && at < end;
    let in_time = now - at <= LATE || (reminder.occurrence.all_day && now < end);
    in_time && !stale
}

/// The reminders due at `now` (an instant) that were not told of: due by now and not late. `local`
/// is the machine's zone.
pub fn due(store: &Store, now: i64, local: &TimeZone, told: &Told) -> Vec<Reminder> {
    if !store.has_alarms() {
        return Vec::new();
    }
    let mut found: Vec<Reminder> = (store.reminders(now - LOOK_BACK, now + 1, local).into_iter())
        .filter(|reminder| is_fresh(reminder, now) && !told.has(reminder.at, &reminder.occurrence.id.uid))
        .collect();
    // two alarms of one event at one instant are one reminder
    let mut seen = BTreeSet::new();
    found.retain(|reminder| seen.insert((reminder.at, reminder.occurrence.id.uid.clone())));
    found
}

/// The instant of the first reminder after `now`, if there is one in the next eight years.
pub fn next_at(store: &Store, now: i64, local: &TimeZone) -> Option<i64> {
    if !store.has_alarms() {
        return None;
    }
    REACH.iter().find_map(|days| {
        let found = store.reminders(now + 1, now + 1 + days * 86_400, local);
        found.first().map(|reminder| reminder.at)
    })
}

/// What to tell of `reminder` at `now`, with the time in the format `clock` says.
pub fn notice(reminder: &Reminder, now: &DateTime, clock: Clock) -> Notice {
    let occurrence = &reminder.occurrence;
    let local = now.timezone();
    let today = Zones::new(&local).local_reading(now.to_unix()).date;
    let day = occurrence.start.date;
    let title = match one_line(&occurrence.title) {
        title if title.is_empty() => gettext("Sem título"),
        title => title,
    };
    let words = match (occurrence.all_day, day <= today, day == today.add_days(1)) {
        (true, true, _) => gettext("Hoje, o dia todo"),
        (true, _, true) => gettext("Amanhã, o dia todo"),
        (true, ..) => gettext("{date}, o dia todo"),
        (false, true, _) => gettext("Hoje às {time}"),
        (false, _, true) => gettext("Amanhã às {time}"),
        (false, ..) => gettext("{date} às {time}"),
    };
    let body = words
        .replace("{time}", &time_text(occurrence.start_unix, &local, clock))
        .replace("{date}", &date_text(day, &local));
    Notice {
        title,
        body,
        day: day.max(today),
    }
}
