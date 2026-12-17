//! The alarms of an event (`VALARM`, RFC 5545 section 3.6.6): when they go off, which of them the
//! form of the Painel can show, and how it writes the one it makes. An alarm is kept whole in the
//! event, with whatever else it says, and goes back as it came; what is read of it is only what
//! these questions need.
//!
//! An alarm goes off when its `ACTION` is `DISPLAY` or `AUDIO` (an `AUDIO` one shows too, with no
//! sound of its own) and its `TRIGGER` is a duration from the start or the end of the event, or an
//! instant in UTC. `EMAIL` and `PROCEDURE` never do, and neither does a repeat (`REPEAT` and
//! `DURATION` of the alarm): the alarm goes off once.

use super::{
    event::{Event, parse_duration, utc_stamp},
    ics::{Component, Item, Line},
    time::{Civil, When, Zone, Zones},
};

/// The hour of the day a whole-day event's alarms count from: "Na hora" is 9:00 of the day,
/// "15 min antes" 8:45 and "1 dia antes" 9:00 of the day before. Other programs write the same
/// (`TRIGGER:PT9H`, `-PT15H`).
pub const ALL_DAY_HOUR: i64 = 9;

/// What the alarm the form writes says in its `DESCRIPTION`, which a `DISPLAY` alarm must have.
const DESCRIPTION: &str = "Reminder";

/// When an alarm goes off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// A duration from the start (or the end) of the event: whole calendar days, which keep the
    /// time of day across a daylight saving change, and seconds, exact for an event with a time
    /// and read on the wall clock for a whole day, which has no hour of its own (so "9:00 of the
    /// day" is 9:00 on the day the clocks change too). Negative is before.
    From { end: bool, days: i64, seconds: i64 },
    /// An instant (seconds since 1970-01-01 UTC).
    At(i64),
}

impl Trigger {
    /// The instant it goes off for an event that starts at `start` and ends at `end`.
    pub fn at(self, start: &When, end: &When, zones: &Zones) -> i64 {
        match self {
            Trigger::At(instant) => instant,
            Trigger::From {
                end: from_end,
                days,
                seconds,
            } => match (if from_end { end } else { start }).add_days(days) {
                When::Date(date) => {
                    let reading = Civil::from_utc(Civil::midnight(date).as_utc() + seconds);
                    zones.instant(reading, &Zone::Floating)
                }
                when => zones.when(&when) + seconds,
            },
        }
    }

    /// How far it is from the event it is of, in seconds, a day counting as 24 hours: for how far
    /// to look for it. `None` for an instant.
    pub(super) fn distance(self) -> Option<i64> {
        match self {
            Trigger::From { days, seconds, .. } => Some(days * 86_400 + seconds),
            Trigger::At(_) => None,
        }
    }
}

/// What the form says of the alarms of an event: only of the ones that go off. An alarm that does
/// not (an e-mail, a program to run, an action or a time this does not understand) is another
/// program's: the form does not speak for it and a choice in it does not touch it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reminder {
    /// No alarm goes off (there may be some that do not).
    None,
    /// One alarm that goes off this many seconds before the event starts (before 9:00 of the day,
    /// for a whole-day event).
    Before(i64),
    /// Anything of the ones that go off that the form does not show: more than one alarm, another
    /// time or action.
    Other,
}

/// `DISPLAY`, a duration from the start, nothing that repeats it: the alarm the form makes, and
/// how many seconds after the start it goes off.
fn plain(alarm: &Component) -> Option<i64> {
    let display = alarm
        .line("ACTION")
        .is_some_and(|action| action.value.trim().eq_ignore_ascii_case("DISPLAY"));
    let repeats = alarm.line("REPEAT").is_some() || alarm.line("DURATION").is_some();
    match trigger(alarm)? {
        Trigger::From {
            end: false,
            days,
            seconds,
        } if display && !repeats => Some(days * 86_400 + seconds),
        _ => None,
    }
}

/// When the alarm goes off, when it goes off at all.
fn trigger(alarm: &Component) -> Option<Trigger> {
    let action = alarm.line("ACTION")?.value.trim().to_ascii_uppercase();
    if !matches!(action.as_str(), "DISPLAY" | "AUDIO") {
        return None;
    }
    let line = alarm.line("TRIGGER")?;
    let is = |name: &str, value: &str| line.param(name).is_some_and(|it| it.eq_ignore_ascii_case(value));
    if is("VALUE", "DATE-TIME") {
        return line
            .value
            .trim()
            .ends_with(['Z', 'z'])
            .then(|| utc_stamp(&line.value).map(Trigger::At))
            .flatten();
    }
    let (days, seconds) = parse_duration(&line.value)?;
    Some(Trigger::From {
        end: is("RELATED", "END"),
        days,
        seconds,
    })
}

/// Whether the form speaks for the alarm: it goes off, so it can be said and replaced by a choice.
fn goes_off(alarm: &Component) -> bool {
    trigger(alarm).is_some()
}

/// `seconds` as an iCalendar duration: "PT0S", "-PT15M", "-P1D", "PT8H45M".
fn duration_text(seconds: i64, days_allowed: bool) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let seconds = seconds.abs();
    if seconds == 0 {
        return "PT0S".to_owned();
    }
    if days_allowed && seconds % 86_400 == 0 {
        return format!("{sign}P{}D", seconds / 86_400);
    }
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let part = |value: i64, unit: char| {
        if value > 0 {
            format!("{value}{unit}")
        } else {
            String::new()
        }
    };
    format!(
        "{sign}PT{}{}{}",
        part(hours, 'H'),
        part(minutes, 'M'),
        part(rest, 'S')
    )
}

impl Event {
    /// The alarms of the event that go off, each when it does.
    pub fn alarms(&self) -> Vec<Trigger> {
        self.alarms.iter().filter_map(trigger).collect()
    }

    /// What the form says of the alarms: none, the one alarm it makes, or something it keeps. Only
    /// of the alarms that go off: one that does not is not counted, so an event whose only alarm
    /// is for an e-mail says none.
    pub fn reminder(&self) -> Reminder {
        let frame = if self.start.is_all_day() {
            ALL_DAY_HOUR * 3600
        } else {
            0
        };
        let mut going_off = self.alarms.iter().filter(|alarm| goes_off(alarm));
        match (going_off.next(), going_off.next()) {
            (None, _) => Reminder::None,
            (Some(alarm), None) => {
                plain(alarm).map_or(Reminder::Other, |after| Reminder::Before(frame - after))
            }
            _ => Reminder::Other,
        }
    }

    /// Makes the alarm of the event one that goes off `lead` seconds before it starts (before 9:00
    /// of the day, for a whole-day one), or none. The one alarm the form made is changed in
    /// place, with the rest of what it said; any other that goes off is replaced. An alarm that does
    /// not go off (see [`Reminder`]) is another program's and stays as it is, in its place, whatever
    /// is chosen.
    pub fn set_reminder(&mut self, lead: Option<i64>) {
        let all_day = self.start.is_all_day();
        let Some(lead) = lead else {
            self.alarms.retain(|alarm| !goes_off(alarm));
            return;
        };
        let after = if all_day {
            ALL_DAY_HOUR * 3600 - lead
        } else {
            -lead
        };
        let value = duration_text(after, !all_day);
        let mut going_off = self.alarms.iter_mut().filter(|alarm| goes_off(alarm));
        if let (Some(alarm), None) = (going_off.next(), going_off.next())
            && plain(alarm).is_some()
            && let Some(line) = alarm.items.iter_mut().find_map(|item| match item {
                Item::Line(line) if line.name == "TRIGGER" => Some(line),
                _ => None,
            })
        {
            *line = Line::new("TRIGGER", value);
            return;
        }
        self.alarms.retain(|alarm| !goes_off(alarm));
        let mut alarm = Component::new("VALARM");
        alarm.push(Line::new("ACTION", "DISPLAY"));
        alarm.push(Line::new("DESCRIPTION", DESCRIPTION));
        alarm.push(Line::new("TRIGGER", value));
        self.alarms.push(alarm);
    }
}
