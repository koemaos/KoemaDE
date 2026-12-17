//! The form of an event: what the Painel's editor holds, how an event becomes it and it becomes
//! an event again, and what saving and deleting do to the calendar. Nothing here knows of a
//! widget; the editor shows [`Draft`]'s fields and says [`Draft::problem`] when it cannot be saved.

use gettextrs::gettext;
use glib::DateTime;

use crate::events::{
    alarm::Reminder,
    event::{Event, EventError, Repeat},
    rule::{Freq, Rule},
    store::{OccurrenceId, Store},
    system::{Calendar, Error},
    time::{Civil, Date, When, Zone, Zones},
};

/// How an event repeats, in the words the Painel offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Never,
    Daily,
    Weekly,
    Monthly,
    Yearly,
    /// A rule the Painel does not edit (every second week, the last Friday, an end date...): it
    /// stays as it is unless another choice is made.
    Custom,
}

impl Choice {
    /// What a person can choose, in the order the list shows them.
    pub const OFFERED: [Choice; 5] = [
        Choice::Never,
        Choice::Daily,
        Choice::Weekly,
        Choice::Monthly,
        Choice::Yearly,
    ];

    pub fn label(self) -> String {
        match self {
            Choice::Never => gettext("Não repete"),
            Choice::Daily => gettext("Todo dia"),
            Choice::Weekly => gettext("Toda semana"),
            Choice::Monthly => gettext("Todo mês"),
            Choice::Yearly => gettext("Todo ano"),
            Choice::Custom => gettext("Repetição personalizada"),
        }
    }

    fn repeat(self) -> Option<Repeat> {
        let rule = |freq| Some(Repeat::Rule(Rule::new(freq)));
        match self {
            Choice::Never => Some(Repeat::None),
            Choice::Daily => rule(Freq::Daily),
            Choice::Weekly => rule(Freq::Weekly),
            Choice::Monthly => rule(Freq::Monthly),
            Choice::Yearly => rule(Freq::Yearly),
            Choice::Custom => None,
        }
    }

    /// The choice that says `repeat`, for an event that starts on `start`.
    pub fn of(repeat: &Repeat, start: Date) -> Choice {
        match repeat {
            Repeat::None => Choice::Never,
            Repeat::Unsupported => Choice::Custom,
            Repeat::Rule(rule) => plain(rule, start).unwrap_or(Choice::Custom),
        }
    }
}

/// The rule when it is only "every day", "every week"... and the parts it spells out are the ones
/// the start of the event already says.
fn plain(rule: &Rule, start: Date) -> Option<Choice> {
    if rule.interval != 1 || rule.count.is_some() || rule.until.is_some() {
        return None;
    }
    let day = i8::try_from(start.day).ok()?;
    let nothing_else = |days: bool, month_days: bool, months: bool| {
        (!days || rule.by_day.is_empty())
            && (!month_days || rule.by_month_day.is_empty() || rule.by_month_day == [day])
            && (!months || rule.by_month.is_empty() || rule.by_month == [start.month])
    };
    match rule.freq {
        Freq::Daily if rule.by_day.is_empty() && rule.by_month_day.is_empty() && rule.by_month.is_empty() => {
            Some(Choice::Daily)
        }
        Freq::Weekly
            if rule.by_month_day.is_empty()
                && rule.by_month.is_empty()
                && (rule.by_day.is_empty()
                    || matches!(&rule.by_day[..], [one] if one.nth.is_none() && one.day == start.weekday())) =>
        {
            Some(Choice::Weekly)
        }
        Freq::Monthly if nothing_else(true, true, false) && rule.by_month.is_empty() => Some(Choice::Monthly),
        Freq::Yearly if nothing_else(true, true, true) => Some(Choice::Yearly),
        _ => None,
    }
}

/// How long before an event the Painel tells of it. A whole-day event counts from 9:00 of its
/// day (see [`crate::events::alarm::ALL_DAY_HOUR`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remind {
    Never,
    AtStart,
    Min5,
    Min15,
    Min30,
    Hour1,
    Day1,
    /// An alarm the form does not show (more than one, outside the list, another action): it stays
    /// as it is unless another choice is made.
    Custom,
}

impl Remind {
    /// What a person can choose, in the order the list shows them.
    pub const OFFERED: [Remind; 7] = [
        Remind::Never,
        Remind::AtStart,
        Remind::Min5,
        Remind::Min15,
        Remind::Min30,
        Remind::Hour1,
        Remind::Day1,
    ];

    /// What a new event starts with: a quarter of an hour before, and for a whole day 9:00 of it.
    pub fn default_for(all_day: bool) -> Remind {
        if all_day { Remind::AtStart } else { Remind::Min15 }
    }

    pub fn label(self) -> String {
        match self {
            Remind::Never => gettext("Nunca"),
            Remind::AtStart => gettext("Na hora"),
            Remind::Min5 => gettext("5 min antes"),
            Remind::Min15 => gettext("15 min antes"),
            Remind::Min30 => gettext("30 min antes"),
            Remind::Hour1 => gettext("1 h antes"),
            Remind::Day1 => gettext("1 dia antes"),
            Remind::Custom => gettext("Lembrete do arquivo"),
        }
    }

    /// How many seconds before; `None` for no alarm (and for what is kept as it is).
    fn lead(self) -> Option<i64> {
        match self {
            Remind::Never | Remind::Custom => None,
            Remind::AtStart => Some(0),
            Remind::Min5 => Some(300),
            Remind::Min15 => Some(900),
            Remind::Min30 => Some(1800),
            Remind::Hour1 => Some(3600),
            Remind::Day1 => Some(86_400),
        }
    }

    /// The choice that says what the alarms of an event say.
    pub fn of(reminder: Reminder) -> Remind {
        match reminder {
            Reminder::None => Remind::Never,
            Reminder::Other => Remind::Custom,
            Reminder::Before(seconds) => Remind::OFFERED
                .into_iter()
                .find(|choice| choice.lead() == Some(seconds))
                .unwrap_or(Remind::Custom),
        }
    }
}

/// What the editor holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub title: String,
    pub all_day: bool,
    /// On the machine's wall clock. The time is not used by a whole-day event.
    pub start: Civil,
    /// The same. For a whole-day event the last day it covers, not the day after.
    pub end: Civil,
    pub repeat: Choice,
    pub remind: Remind,
    pub location: String,
    pub notes: String,
}

/// A draft with what the Painel says of the event it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub draft: Draft,
    /// The event is part of a series: saving and deleting ask whether it is this one or all.
    pub repeats: bool,
}

/// Which of a series a change is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Only the occurrence that was chosen.
    Only,
    /// The whole series.
    All,
}

/// `civil` `seconds` later (or earlier, when negative), as a wall clock reads.
pub fn shifted(civil: Civil, seconds: i64) -> Civil {
    Civil::from_utc(civil.as_utc() + seconds)
}

fn local_reading(when: &When, zones: &Zones) -> Civil {
    match when {
        When::Date(date) => Civil::midnight(*date),
        When::Time(..) => zones.local_reading(zones.when(when)),
    }
}

impl Draft {
    /// A new event on `day`: an hour long, starting at the next full hour when `day` is today
    /// (`now` on the machine's clock) and at 9 otherwise.
    pub fn fresh(day: Date, now: Civil) -> Draft {
        let hour = if day == now.date {
            (now.hour + 1).min(23)
        } else {
            9
        };
        let start = Civil::at(day, u32::from(hour) * 3600);
        Draft {
            title: String::new(),
            all_day: false,
            start,
            end: Civil::from_utc(start.as_utc() + 3600),
            repeat: Choice::Never,
            remind: Remind::default_for(false),
            location: String::new(),
            notes: String::new(),
        }
    }

    /// Turns "Dia inteiro" on or off. The reminder a new event starts with follows it, until the
    /// person chooses another; the one an event already had never changes by this.
    pub fn set_all_day(&mut self, all_day: bool, is_new: bool) {
        if is_new && self.remind == Remind::default_for(self.all_day) {
            self.remind = Remind::default_for(all_day);
        }
        self.all_day = all_day;
    }

    /// What `event` says, read on the machine's clock.
    pub fn of(event: &Event, zones: &Zones) -> Draft {
        let start = local_reading(&event.start, zones);
        let all_day = event.start.is_all_day();
        let end = match &event.end {
            // the day the event ends on, not the one after
            When::Date(end) => Civil::midnight(end.add_days(-1).max(start.date)),
            end => local_reading(end, zones),
        };
        Draft {
            title: event.title.clone(),
            all_day,
            start,
            end,
            repeat: Choice::of(&event.repeat, event.start.date()),
            remind: Remind::of(event.reminder()),
            location: event.location.clone(),
            notes: event.notes.clone(),
        }
    }

    /// The occurrence `id` as the editor shows it: its own day and hour, and the repetition of
    /// the series it belongs to.
    pub fn load(store: &Store, id: &OccurrenceId, zones: &Zones) -> Option<Loaded> {
        let occurrence = store.occurrence_event(id, zones.local())?;
        let series = store.event(&id.uid)?;
        let mut draft = Draft::of(&occurrence, zones);
        draft.repeat = Choice::of(&series.repeat, series.start.date());
        Some(Loaded {
            draft,
            repeats: series.repeats(),
        })
    }

    /// Moves the start to `start`, and the end with it, so that the event is as long as it was
    /// (an end that was before the start is left where it is, for the person to mend).
    pub fn move_start(&mut self, start: Civil) {
        let length = self.end.as_utc() - self.start.as_utc();
        self.start = start;
        if length >= 0 {
            self.end = shifted(start, length);
        }
    }

    /// Why it cannot be saved, in words for the person; `None` when it can.
    pub fn problem(&self) -> Option<String> {
        let before = if self.all_day {
            self.end.date < self.start.date
        } else {
            self.end < self.start
        };
        before.then(|| EventError::EndBeforeStart.text())
    }

    /// The `When`s the draft says, in `zone`.
    fn whens(&self, zone: Zone) -> (When, When) {
        if self.all_day {
            return (When::Date(self.start.date), When::Date(self.end.date.add_days(1)));
        }
        let reading = |civil: Civil| When::Time(Civil { second: 0, ..civil }, zone.clone());
        (reading(self.start), reading(self.end))
    }

    /// `base` with what this draft says. What the person did not touch stays as the file had it:
    /// the time and the zone of an event that was not moved, and a repetition the Painel does not
    /// edit.
    pub fn into_event(&self, base: &Event, zones: &Zones) -> Event {
        let before = Draft::of(base, zones);
        let mut event = base.clone();
        event.title = self.title.trim().to_owned();
        event.location = self.location.trim().to_owned();
        event.notes = self.notes.trim_end().to_owned();
        if (self.all_day, self.start, self.end) != (before.all_day, before.start, before.end) {
            let zone = match base.start.zone() {
                Some(Zone::Floating) => Zone::Floating,
                _ => zones.local_zone(),
            };
            (event.start, event.end) = self.whens(zone);
        }
        if self.repeat != before.repeat
            && let Some(repeat) = self.repeat.repeat()
        {
            event.repeat = repeat;
        }
        // the alarm is written again when the choice moved, and when a whole day began or ended,
        // which says the same choice in other words
        if self.remind != Remind::Custom && (self.remind != before.remind || self.all_day != before.all_day) {
            event.set_reminder(self.remind.lead());
        }
        event
    }

    /// This draft, made of the edit of the occurrence `occurrence` of a series `master`, as an
    /// edit of the series: the same days later or earlier, the same hours, for the series' own
    /// start.
    fn for_the_series(&self, occurrence: &Draft, master: &Draft) -> Draft {
        let mut series = self.clone();
        // a reminder the person did not touch is the series' own, not that of the occurrence the
        // editor was opened on, which may have been given another
        if self.remind == occurrence.remind {
            series.remind = master.remind;
        }
        if (self.all_day, self.start, self.end) == (occurrence.all_day, occurrence.start, occurrence.end) {
            (series.start, series.end) = (master.start, master.end);
            return series;
        }
        let days = self.start.date.days() - occurrence.start.date.days();
        let start = Civil {
            date: master.start.date.add_days(days),
            hour: self.start.hour,
            minute: self.start.minute,
            second: 0,
        };
        series.start = start;
        series.end = Civil::from_utc(start.as_utc() + (self.end.as_utc() - self.start.as_utc()));
        series
    }
}

/// Adds the event `draft` says, as made `now`.
pub fn create(calendar: &Calendar, draft: &Draft, now: &DateTime) -> Result<(), Error> {
    let zones = Zones::new(&now.timezone());
    let (start, end) = draft.whens(zones.local_zone());
    let mut event = Event::new(draft.title.trim(), start, end, now.to_unix());
    event.location = draft.location.trim().to_owned();
    event.notes = draft.notes.trim_end().to_owned();
    if let Some(repeat) = draft.repeat.repeat() {
        event.repeat = repeat;
    }
    event.set_reminder(draft.remind.lead());
    calendar.change(|store| store.add(event))
}

/// Changes the occurrence `id`, or all of its series, to what `draft` says.
pub fn save(
    calendar: &Calendar,
    id: &OccurrenceId,
    draft: &Draft,
    scope: Scope,
    now: &DateTime,
) -> Result<(), Error> {
    let local = now.timezone();
    let zones = Zones::new(&local);
    let now = now.to_unix();
    calendar.change(|store| match scope {
        Scope::Only => {
            let base = store.occurrence_event(id, &local).ok_or(EventError::Missing)?;
            store.update_occurrence(id, draft.into_event(&base, &zones), &local, now)
        }
        Scope::All => {
            let master = store.event(&id.uid).ok_or(EventError::Missing)?.clone();
            let occurrence = store.occurrence_event(id, &local).ok_or(EventError::Missing)?;
            let draft = draft.for_the_series(&Draft::of(&occurrence, &zones), &Draft::of(&master, &zones));
            store.update_series(draft.into_event(&master, &zones), now)
        }
    })
}

/// Takes out the occurrence `id`, or all of its series.
pub fn delete(calendar: &Calendar, id: &OccurrenceId, scope: Scope, now: &DateTime) -> Result<(), Error> {
    let local = now.timezone();
    let now = now.to_unix();
    calendar.change(|store| {
        let deleted = match scope {
            Scope::Only => store.delete_occurrence(id, &local, now),
            Scope::All => store.delete_series(&id.uid),
        };
        if deleted { Ok(()) } else { Err(EventError::Missing) }
    })
}
