//! The events of one calendar, in memory: the file read into them, the questions the Painel
//! asks, the changes it makes and the import. No file is touched here ([`super::system`] does
//! that), and no clock is read: the questions that depend on the time take it.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
};

use glib::TimeZone;

use super::{
    alarm::Trigger,
    event::{Event, EventError, Repeat},
    ics::{self, Component, Item, Line, ParseError},
    rule::Until,
    time::{Civil, Date, When, Zone, Zones},
};

/// An event with what replaces some of its occurrences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub master: Event,
    /// Events with the same UID and a `RECURRENCE-ID`: each replaces the occurrence of the
    /// series that began at that time.
    pub overrides: Vec<Event>,
}

/// The events of a file, and everything else in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Store {
    series: Vec<Series>,
    /// Lines of the calendar itself that go back as they came (`X-WR-CALNAME`).
    props: Vec<Item>,
    /// Components that are not events the Painel shows, kept whole: the `VTIMEZONE` of the
    /// events, a `VTODO`, an event that could not be understood.
    others: Vec<Component>,
}

/// What names one occurrence for [`Store::update_occurrence`] and [`Store::delete_occurrence`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OccurrenceId {
    pub uid: String,
    /// The start the occurrence has in the series; for one that was moved, the start it had
    /// before.
    pub original: When,
}

/// One time an event happens, as the Painel lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub id: OccurrenceId,
    pub title: String,
    pub location: String,
    pub notes: String,
    pub all_day: bool,
    /// On the machine's wall clock. A whole day: midnight of its first day.
    pub start: Civil,
    /// On the machine's wall clock. A whole day: midnight of the first day it does not cover.
    pub end: Civil,
    /// The same, as instants (seconds since 1970-01-01 UTC); a whole day is from the midnight of
    /// the machine's zone to the next one.
    pub start_unix: i64,
    pub end_unix: i64,
    /// Part of a series (it repeats, or it replaces an occurrence of one).
    pub repeats: bool,
    /// The series has a rule this module does not do: only its first occurrence is here.
    pub repeat_unsupported: bool,
    /// The event names a zone the system does not have, so its time is read as the machine's.
    pub zone_unknown: bool,
}

impl Occurrence {
    /// The last day it touches, on the machine's clock: the day before the end of a whole-day
    /// event, and the day the end falls in for one with times unless that is the midnight that
    /// starts a day.
    pub fn last_day(&self) -> Date {
        let ends_at_midnight = self.end.seconds_of_day() == 0 && self.end > self.start;
        if self.all_day || ends_at_midnight {
            self.end.date.add_days(-1).max(self.start.date)
        } else {
            self.end.date
        }
    }
}

/// How many events an import brought and why not the others. See [`Store::import`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Events the calendar did not have.
    pub added: usize,
    /// Events it had that the file changed.
    pub updated: usize,
    /// Of those updated, how many could not be told apart by version (the same `SEQUENCE` and
    /// no `LAST-MODIFIED` to tell them, or the same): the file's won.
    pub updated_in_doubt: usize,
    /// Events it had that the file has just the same.
    pub unchanged: usize,
    /// Left out: older than the calendar's, not an event (a task, a note) or not readable.
    pub ignored: usize,
    /// Of those added or updated, how many repeat in a way that is not done (only the first
    /// occurrence is shown).
    pub unsupported_repeat: usize,
}

/// Whether two components are the same thing to keep once: equal, or definitions of the same time
/// zone (two programs write the same `TZID` in their own words, and the file needs one).
fn same_component(a: &Component, b: &Component) -> bool {
    a == b
        || (a.name == "VTIMEZONE"
            && b.name == "VTIMEZONE"
            && a.line("TZID")
                .is_some_and(|zone| b.line("TZID").is_some_and(|other| zone.value == other.value)))
}

impl Store {
    /// The events of the bytes of a file; empty ones (a file with no bytes) are an empty
    /// calendar. A line that does not read is kept, not an error; what is an error is a file that
    /// is not iCalendar at all, or is cut short ([`ParseError`]).
    pub fn parse(bytes: &[u8]) -> Result<Store, ParseError> {
        if bytes.trim_ascii().is_empty() {
            return Ok(Store::default());
        }
        let mut store = Store::default();
        let mut events = Vec::new();
        for calendar in ics::parse(bytes)? {
            if calendar.name != "VCALENDAR" {
                store.others.push(calendar);
                continue;
            }
            for item in calendar.items {
                match item {
                    Item::Component(component) if component.name == "VEVENT" => {
                        match Event::from_component(&component) {
                            Ok(event) => events.push(event),
                            Err(_) => store.others.push(component),
                        }
                    }
                    Item::Component(component) => {
                        if !store.others.iter().any(|other| same_component(other, &component)) {
                            store.others.push(component);
                        }
                    }
                    Item::Line(line) if matches!(line.name.as_str(), "VERSION" | "PRODID" | "CALSCALE") => {}
                    item => {
                        if !store.props.contains(&item) {
                            store.props.push(item);
                        }
                    }
                }
            }
        }
        store.assemble(events);
        Ok(store)
    }

    /// Puts the events of a file in series: the ones with a `RECURRENCE-ID` under the one with
    /// their UID. A UID that a second event has too gets a new one, so nothing is lost; an
    /// event that replaces an occurrence of a series the file does not have is an event of its
    /// own.
    fn assemble(&mut self, events: Vec<Event>) {
        let mut index: HashMap<String, usize> = HashMap::new();
        let (replacements, masters): (Vec<_>, Vec<_>) = events
            .into_iter()
            .partition(|event| event.recurrence_id.is_some());
        for mut master in masters {
            let mut copy = 1;
            let uid = master.uid.clone();
            while index.contains_key(&master.uid) {
                copy += 1;
                master.uid = format!("{uid}#{copy}");
            }
            index.insert(master.uid.clone(), self.series.len());
            self.series.push(Series {
                master,
                overrides: Vec::new(),
            });
        }
        for event in replacements {
            match index.get(&event.uid) {
                Some(position) => self.series[*position].overrides.push(event),
                None => {
                    index.insert(event.uid.clone(), self.series.len());
                    self.series.push(Series {
                        master: event,
                        overrides: Vec::new(),
                    });
                }
            }
        }
    }

    /// The text of the file, CRLF and folded as other programs expect.
    pub fn to_text(&self) -> String {
        let mut calendar = Component::new("VCALENDAR");
        calendar.push(Line::new("VERSION", "2.0"));
        calendar.push(Line::new("PRODID", "-//Koema//KoemaDE Calendar//EN"));
        calendar.push(Line::new("CALSCALE", "GREGORIAN"));
        calendar.items.extend(self.props.iter().cloned());
        let zones = self.others.iter().filter(|other| other.name == "VTIMEZONE");
        calendar.items.extend(zones.cloned().map(Item::Component));
        for series in &self.series {
            calendar.items.push(Item::Component(series.master.to_component()));
            calendar.items.extend(
                series
                    .overrides
                    .iter()
                    .map(|event| Item::Component(event.to_component())),
            );
        }
        let rest = self.others.iter().filter(|other| other.name != "VTIMEZONE");
        calendar.items.extend(rest.cloned().map(Item::Component));
        ics::write(&[calendar])
    }

    /// How many events there are (a series is one).
    pub fn len(&self) -> usize {
        self.series.len()
    }

    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    /// The events, a series by its first event, in the file's order.
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.series.iter().map(|series| &series.master)
    }

    /// The event with this UID; for a series, the one the rule belongs to.
    pub fn event(&self, uid: &str) -> Option<&Event> {
        self.series(uid).map(|series| &series.master)
    }

    fn series(&self, uid: &str) -> Option<&Series> {
        self.series.iter().find(|series| series.master.uid == uid)
    }

    fn series_mut(&mut self, uid: &str) -> Option<&mut Series> {
        self.series.iter_mut().find(|series| series.master.uid == uid)
    }

    /// Whether the series have a rule that is not done anywhere in the calendar.
    pub fn unsupported_repeats(&self) -> usize {
        (self.series.iter())
            .filter(|series| series.master.repeat == Repeat::Unsupported)
            .count()
    }
}

/// The times an event is replaced at or taken out at, to look an occurrence up in.
#[derive(Default)]
struct Starts {
    instants: HashSet<i64>,
    days: HashSet<Date>,
}

impl Starts {
    fn new(zones: &Zones, list: impl IntoIterator<Item = When>) -> Starts {
        let mut starts = Starts::default();
        for when in list {
            match when {
                When::Date(date) => {
                    starts.days.insert(date);
                }
                when => {
                    starts.instants.insert(zones.when(&when));
                }
            }
        }
        starts
    }

    /// Whether `start` is one of them: a time by the instant, a day by the day (so is a time
    /// that a day was written for).
    fn has(&self, zones: &Zones, start: &When) -> bool {
        match start {
            When::Date(date) => self.days.contains(date),
            When::Time(civil, _) => {
                self.instants.contains(&zones.when(start)) || self.days.contains(&civil.date)
            }
        }
    }
}

impl Store {
    /// The occurrences that overlap `from` up to `to` (instants, seconds since 1970-01-01 UTC),
    /// from the first to start, a whole-day one before one with a time that starts together,
    /// then by title. `local` is the machine's zone: where a floating or whole-day event is, and
    /// the clock the occurrences are read on.
    pub fn occurrences(&self, from: i64, to: i64, local: &TimeZone) -> Vec<Occurrence> {
        let mut found = self.gather(&Zones::new(local), from, to);
        found.sort_by_cached_key(|o| (o.start_unix, !o.all_day, o.title.to_lowercase(), o.id.uid.clone()));
        found
    }

    /// The occurrences on the machine's day `day`, whole-day ones first, then by start, then
    /// title: an event that goes over midnight is on both days.
    pub fn on_day(&self, day: Date, local: &TimeZone) -> Vec<Occurrence> {
        let zones = Zones::new(local);
        let mut found = self.gather(&zones, zones.day_start(day), zones.day_start(day.add_days(1)));
        found.sort_by_cached_key(|o| (!o.all_day, o.start_unix, o.title.to_lowercase(), o.id.uid.clone()));
        found
    }

    /// The days of a month (1 up) that have an event, for the mark on the calendar: an event of
    /// several days marks them all.
    pub fn days_with_events(&self, year: i32, month: u8, local: &TimeZone) -> Vec<u8> {
        let Some(first) = Date::new(year, month, 1) else {
            return Vec::new();
        };
        let last = Date::new(year, month, Date::days_in_month(year, month)).unwrap_or(first);
        let zones = Zones::new(local);
        let mut marked = [false; 32];
        for occurrence in self.gather(&zones, zones.day_start(first), zones.day_start(last.add_days(1))) {
            let from = occurrence.start.date.max(first);
            let to = occurrence.last_day().min(last);
            let mut day = from;
            while day <= to {
                marked[usize::from(day.day)] = true;
                day = day.add_days(1);
            }
        }
        (1..=31).filter(|day| marked[usize::from(*day)]).collect()
    }

    /// The alarms that go off from `from` up to `to` (instants), the first to go off first, each
    /// with the occurrence it is of: those of an occurrence taken out of a series, or of an event
    /// that was cancelled, are not there, and those of one that was replaced are the replacement's.
    /// `local` is the machine's zone, where a floating or whole-day event is.
    pub fn reminders(&self, from: i64, to: i64, local: &TimeZone) -> Vec<Reminder> {
        let zones = Zones::new(local);
        let mut found = Vec::new();
        for series in &self.series {
            series.reminders(&zones, from, to, &mut found);
        }
        found.sort_by_cached_key(|r| {
            (
                r.at,
                r.occurrence.title.to_lowercase(),
                r.occurrence.id.uid.clone(),
            )
        });
        found
    }

    /// Whether any event has an alarm that goes off, for what need not look when none does.
    pub fn has_alarms(&self) -> bool {
        self.series.iter().any(|series| {
            std::iter::once(&series.master)
                .chain(&series.overrides)
                .any(|event| !event.alarms().is_empty())
        })
    }

    pub(super) fn gather(&self, zones: &Zones, from: i64, to: i64) -> Vec<Occurrence> {
        // the calendar has years 1 to 9999: a window of "all time" is that
        let (from, to) = (
            from.clamp(FIRST_INSTANT, LAST_INSTANT),
            to.clamp(FIRST_INSTANT, LAST_INSTANT),
        );
        let mut found = Vec::new();
        for series in &self.series {
            series.occurrences(zones, from, to, &mut found);
        }
        found
    }
}

/// 0001-01-01 00:00 and 9999-12-31 23:59:59 UTC, as instants.
const FIRST_INSTANT: i64 = -62_135_596_800;
const LAST_INSTANT: i64 = 253_402_300_799;

thread_local! {
    static SLOTS: Cell<u64> = const { Cell::new(0) };
}

/// How many times of events (the times of a series that a question had to work out, and the
/// replaced ones it looked at) this thread has worked out so far: what a question costs in work,
/// which the load of the machine does not move. Tests take it before and after.
pub fn slots_made() -> u64 {
    SLOTS.with(Cell::get)
}

/// One time of an event: where it begins and ends, as readings and as instants.
struct Slot {
    /// The start it has in the series.
    original: When,
    start: When,
    end: When,
    start_unix: i64,
    end_unix: i64,
}

impl Slot {
    fn new(zones: &Zones, original: When, start: When, end: When) -> Slot {
        Slot {
            start_unix: zones.when(&start),
            end_unix: zones.when(&end),
            original,
            start,
            end,
        }
    }
}

impl Series {
    fn occurrences(&self, zones: &Zones, from: i64, to: i64, found: &mut Vec<Occurrence>) {
        found.extend(
            self.slots(zones, from, to)
                .into_iter()
                .map(|(event, slot)| self.occurrence(event, &slot, zones)),
        );
    }

    /// The times the series happens at that overlap `from` up to `to`, each with the event that
    /// says it: the master for the times of its rule that were neither taken out nor replaced, a
    /// replacement for its own.
    fn slots(&self, zones: &Zones, from: i64, to: i64) -> Vec<(&Event, Slot)> {
        let master = &self.master;
        let mut found = Vec::new();
        fn push<'a>(found: &mut Vec<(&'a Event, Slot)>, window: (i64, i64), event: &'a Event, slot: Slot) {
            // an event of no length is in the window it starts in
            let ((from, to), (start, end)) = (window, (slot.start_unix, slot.end_unix));
            if start < to && (end > from || (start == end && start >= from)) {
                found.push((event, slot));
            }
        }

        if !master.cancelled {
            let replaced = Starts::new(
                zones,
                self.overrides
                    .iter()
                    .filter_map(|event| event.recurrence_id.clone()),
            );
            let removed = Starts::new(zones, master.exceptions.iter().cloned());
            let times = master.slots(zones, from, to);
            SLOTS.with(|made| made.set(made.get() + times.len() as u64));
            for slot in times {
                if !removed.has(zones, &slot.original) && !replaced.has(zones, &slot.original) {
                    push(&mut found, (from, to), master, slot);
                }
            }
        }
        for event in self.overrides.iter().filter(|event| !event.cancelled) {
            SLOTS.with(|made| made.set(made.get() + 1));
            let original = event.recurrence_id.clone().unwrap_or_else(|| event.start.clone());
            let slot = Slot::new(zones, original, event.start.clone(), event.end.clone());
            push(&mut found, (from, to), event, slot);
        }
        found
    }

    fn occurrence(&self, event: &Event, slot: &Slot, zones: &Zones) -> Occurrence {
        let (start, end) = (slot.start_unix, slot.end_unix);
        let (start_civil, end_civil) = match (&slot.start, &slot.end) {
            (When::Date(first), When::Date(end)) => (Civil::midnight(*first), Civil::midnight(*end)),
            _ => (zones.local_reading(start), zones.local_reading(end)),
        };
        Occurrence {
            id: OccurrenceId {
                uid: event.uid.clone(),
                original: slot.original.clone(),
            },
            title: event.title.clone(),
            location: event.location.clone(),
            notes: event.notes.clone(),
            all_day: slot.start.is_all_day(),
            start: start_civil,
            end: end_civil,
            start_unix: start,
            end_unix: end,
            repeats: self.master.repeats() || !self.overrides.is_empty(),
            repeat_unsupported: self.master.repeat == Repeat::Unsupported,
            zone_unknown: [&event.start, &event.end]
                .iter()
                .any(|when| when.zone().is_some_and(|zone| !zones.known(zone))),
        }
    }

    /// The reminders of the series that go off from `from` up to `to`.
    fn reminders(&self, zones: &Zones, from: i64, to: i64, found: &mut Vec<Reminder>) {
        let events = || std::iter::once(&self.master).chain(&self.overrides);
        // most series have no alarm, and are not expanded to find out
        if events().all(|event| event.alarms().is_empty()) {
            return;
        }
        // how far an occurrence can be from the window and still have an alarm in it
        let (mut before, mut after, mut from_a_time) = (0, 0, false);
        for distance in events().flat_map(Event::alarms).filter_map(Trigger::distance) {
            (before, after, from_a_time) = (before.max(-distance), after.max(distance), true);
        }
        // a day more on each side: a day is 24 hours here and a calendar day there
        let (from_start, to_start) = (from - after - 86_400, to + before + 86_400);
        // an alarm at an instant has nothing to find in the times of the series: they are not worked out
        let slots = if from_a_time {
            self.slots(zones, from_start, to_start)
        } else {
            Vec::new()
        };
        for (event, slot) in slots {
            for trigger in event.alarms() {
                let at = trigger.at(&slot.start, &slot.end, zones);
                if matches!(trigger, Trigger::From { .. }) && (from..to).contains(&at) {
                    found.push(Reminder {
                        at,
                        occurrence: self.occurrence(event, &slot, zones),
                    });
                }
            }
        }
        // an alarm at an instant goes off once, for the event's own time: the first of a series
        let first =
            |event: &Event| Slot::new(zones, event.start.clone(), event.start.clone(), event.end.clone());
        for event in events().filter(|event| !event.cancelled) {
            for trigger in event.alarms() {
                if let Trigger::At(at) = trigger
                    && (from..to).contains(&at)
                {
                    found.push(Reminder {
                        at,
                        occurrence: self.occurrence(event, &first(event), zones),
                    });
                }
            }
        }
    }
}

/// An alarm of an event going off: when, and the occurrence it is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    /// Seconds since 1970-01-01 UTC.
    pub at: i64,
    pub occurrence: Occurrence,
}

impl Event {
    /// The times of the event's own rule that can overlap `from` up to `to`.
    fn slots(&self, zones: &Zones, from: i64, to: i64) -> Vec<Slot> {
        let Repeat::Rule(rule) = &self.repeat else {
            return vec![Slot::new(
                zones,
                self.start.clone(),
                self.start.clone(),
                self.end.clone(),
            )];
        };
        let start_unix = zones.when(&self.start);
        let span = (zones.when(&self.end) - start_unix).max(0);
        let (zone, time_of_day) = match &self.start {
            When::Date(_) => (Zone::Floating, 0),
            When::Time(civil, zone) => (zone.clone(), civil.seconds_of_day()),
        };
        // the days that can have an occurrence that reaches the window, a day wider on each side
        let first = self.start.date();
        let lo = zones.reading(from.saturating_sub(span + 86_400), &zone).date;
        let hi = zones.reading(to.saturating_add(86_400), &zone).date.add_days(1);
        // a whole-day event ends on the day `UNTIL` names, whatever time of day it says
        let limit = rule.until.map(|until| match (&self.start, until) {
            (
                When::Date(_),
                Until::Date(date) | Until::Utc(Civil { date, .. }) | Until::Floating(Civil { date, .. }),
            )
            | (_, Until::Date(date)) => Civil::at(date, 86_399),
            (_, Until::Floating(civil)) => civil,
            (_, Until::Utc(civil)) => zones.reading(civil.as_utc(), &zone),
        });
        let days = self.end.date().days() - first.days();
        (rule.dates(first, time_of_day, limit, lo, hi).into_iter())
            .map(|date| match &self.start {
                When::Date(_) => {
                    let start = When::Date(date);
                    Slot::new(zones, start.clone(), start, When::Date(date.add_days(days)))
                }
                When::Time(_, zone) => {
                    let start = When::Time(Civil::at(date, time_of_day), zone.clone());
                    // the length is exact: an event of two hours across a daylight saving change
                    // is two hours long
                    let (start_unix, end_unix) = (zones.when(&start), zones.when(&start) + span);
                    Slot {
                        original: start.clone(),
                        end: When::Time(zones.reading(end_unix, zone), zone.clone()),
                        start,
                        start_unix,
                        end_unix,
                    }
                }
            })
            .collect()
    }
}

impl Store {
    /// Adds an event. A UID the calendar already has is not added.
    pub fn add(&mut self, mut event: Event) -> Result<(), EventError> {
        event.check()?;
        event.settle();
        if self.series(&event.uid).is_some() {
            return Err(EventError::Duplicate);
        }
        self.series.push(Series {
            master: event,
            overrides: Vec::new(),
        });
        Ok(())
    }

    /// The event of one occurrence as the Painel edits it: for a series, the master with the
    /// start and end of that occurrence, and no repetition; for one that was already replaced,
    /// the replacement.
    pub fn occurrence_event(&self, id: &OccurrenceId, local: &TimeZone) -> Option<Event> {
        let zones = Zones::new(local);
        let series = self.series(&id.uid)?;
        let key = Starts::new(&zones, [id.original.clone()]);
        if let Some(replacement) = series.overrides.iter().find(|event| {
            event
                .recurrence_id
                .as_ref()
                .is_some_and(|start| key.has(&zones, start))
        }) {
            return Some(replacement.clone());
        }
        let master = &series.master;
        if !master.repeats() {
            return Some(master.clone());
        }
        let mut event = master.clone();
        let (start_unix, end_unix) = (zones.when(&master.start), zones.when(&master.end));
        event.start = id.original.clone();
        event.end = match &id.original {
            When::Date(date) => {
                When::Date(date.add_days(master.end.date().days() - master.start.date().days()))
            }
            When::Time(_, zone) => When::Time(
                zones.reading(zones.when(&id.original) + (end_unix - start_unix).max(0), zone),
                zone.clone(),
            ),
        };
        event.repeat = Repeat::None;
        event.exceptions.clear();
        event.recurrence_id = Some(id.original.clone());
        Some(event)
    }

    /// Replaces the event with `event.uid`, and a series as a whole: what it names is every
    /// occurrence. The occurrences that were replaced or taken out stay so, unless the start or
    /// the rule changed, which would leave them naming times the series no longer has. `now`
    /// is when it was changed, and the sequence goes up.
    pub fn update_series(&mut self, mut event: Event, now: i64) -> Result<(), EventError> {
        event.check()?;
        let series = self.series_mut(&event.uid).ok_or(EventError::Missing)?;
        let old = &series.master;
        if event.start != old.start || event.repeat != old.repeat {
            series.overrides.clear();
            event.exceptions.clear();
        }
        event.settle();
        event.created = old.created;
        event.sequence = old.sequence + 1;
        event.modified = Some(now);
        event.stamp = now;
        series.master = event;
        Ok(())
    }

    /// Changes only one occurrence of a series: `edited` (from [`Store::occurrence_event`]) is
    /// what that occurrence becomes, kept as an event with the same UID that replaces it. An
    /// event that does not repeat is changed as a whole.
    pub fn update_occurrence(
        &mut self,
        id: &OccurrenceId,
        mut edited: Event,
        local: &TimeZone,
        now: i64,
    ) -> Result<(), EventError> {
        let series = self.series(&id.uid).ok_or(EventError::Missing)?;
        if !series.master.repeats() && series.overrides.is_empty() {
            edited.uid = id.uid.clone();
            return self.update_series(edited, now);
        }
        edited.check()?;
        let zones = Zones::new(local);
        let key = Starts::new(&zones, [id.original.clone()]);
        let series = self.series_mut(&id.uid).ok_or(EventError::Missing)?;
        let position = series.overrides.iter().position(|event| {
            event
                .recurrence_id
                .as_ref()
                .is_some_and(|start| key.has(&zones, start))
        });
        let before = position.map(|position| series.overrides.remove(position));
        let master = &series.master;
        // a replacement stands for the whole component, so it carries what the series carries
        // (an attendee) unless it was already one; its alarms are the ones it came with
        let extra = before
            .as_ref()
            .map_or_else(|| master.extra_without_repeat(), |before| before.extra.clone());
        edited.uid = id.uid.clone();
        edited.repeat = Repeat::None;
        edited.exceptions.clear();
        edited.recurrence_id = Some(id.original.clone());
        edited.this_and_future = false;
        edited.created = before.as_ref().map_or(master.created, |before| before.created);
        edited.sequence = before.as_ref().map_or(master.sequence, |before| before.sequence) + 1;
        edited.modified = Some(now);
        edited.stamp = now;
        edited.extra = extra;
        series.overrides.push(edited);
        Ok(())
    }

    /// Takes the event out, a series with its replacements. `false` when there was none.
    pub fn delete_series(&mut self, uid: &str) -> bool {
        let before = self.series.len();
        self.series.retain(|series| series.master.uid != uid);
        self.series.len() != before
    }

    /// Takes out one occurrence of a series (it becomes an exception of the rule, and a
    /// replacement of it goes away); an event that does not repeat goes away whole. `false`
    /// when there was no such event.
    pub fn delete_occurrence(&mut self, id: &OccurrenceId, local: &TimeZone, now: i64) -> bool {
        let Some(series) = self.series_mut(&id.uid) else {
            return false;
        };
        if !series.master.repeats() && series.overrides.is_empty() {
            return self.delete_series(&id.uid);
        }
        let zones = Zones::new(local);
        let key = Starts::new(&zones, [id.original.clone()]);
        series.overrides.retain(|event| {
            !event
                .recurrence_id
                .as_ref()
                .is_some_and(|start| key.has(&zones, start))
        });
        let master = &mut series.master;
        if !master.exceptions.iter().any(|start| key.has(&zones, start)) {
            master.exceptions.push(id.original.clone());
        }
        master.sequence += 1;
        master.modified = Some(now);
        master.stamp = now;
        true
    }
}

/// How the version of an imported event compares with the calendar's.
enum Version {
    Newer,
    Older,
    /// Nothing tells them apart.
    Unknown,
}

fn compare(incoming: &Event, current: &Event) -> Version {
    use std::cmp::Ordering;
    match incoming.sequence.cmp(&current.sequence) {
        Ordering::Greater => Version::Newer,
        Ordering::Less => Version::Older,
        Ordering::Equal => match (incoming.modified, current.modified) {
            (Some(incoming), Some(current)) => match incoming.cmp(&current) {
                Ordering::Greater => Version::Newer,
                Ordering::Less => Version::Older,
                Ordering::Equal => Version::Unknown,
            },
            _ => Version::Unknown,
        },
    }
}

impl Store {
    /// Brings the events of `incoming` (read from another file) into this calendar. An event
    /// with a UID the calendar has takes its place when it has a higher `SEQUENCE`, or the same
    /// and a later `LAST-MODIFIED`; a lower or earlier one is left out; when nothing tells them
    /// apart the file's wins, and the report says how many times that happened. The time zones
    /// the file defines come along when the calendar lacks them; tasks, notes and the like are
    /// left out.
    pub fn import(&mut self, incoming: Store) -> ImportReport {
        let mut report = ImportReport::default();
        let mut index: HashMap<String, usize> = self
            .series
            .iter()
            .enumerate()
            .map(|(position, series)| (series.master.uid.clone(), position))
            .collect();
        for series in incoming.series {
            let unsupported = usize::from(series.master.repeat == Repeat::Unsupported);
            match index.get(&series.master.uid) {
                None => {
                    index.insert(series.master.uid.clone(), self.series.len());
                    self.series.push(series);
                    report.added += 1;
                    report.unsupported_repeat += unsupported;
                }
                // events that replace one occurrence of a series the calendar has, with no series in
                // the file: they join the one the calendar has, and do not take its place
                Some(position)
                    if series.master.recurrence_id.is_some()
                        && self.series[*position].master.recurrence_id.is_none() =>
                {
                    let current = &mut self.series[*position];
                    for replacement in std::iter::once(series.master).chain(series.overrides) {
                        let same = |event: &Event| event.recurrence_id == replacement.recurrence_id;
                        match current.overrides.iter().position(same) {
                            None => {
                                current.overrides.push(replacement);
                                report.updated += 1;
                            }
                            Some(at) if current.overrides[at] == replacement => report.unchanged += 1,
                            Some(at) => match compare(&replacement, &current.overrides[at]) {
                                Version::Older => report.ignored += 1,
                                version => {
                                    report.updated_in_doubt +=
                                        usize::from(matches!(version, Version::Unknown));
                                    current.overrides[at] = replacement;
                                    report.updated += 1;
                                }
                            },
                        }
                    }
                }
                Some(position) => {
                    let current = &mut self.series[*position];
                    if *current == series {
                        report.unchanged += 1;
                        continue;
                    }
                    match compare(&series.master, &current.master) {
                        Version::Older => {
                            report.ignored += 1;
                            continue;
                        }
                        Version::Unknown => report.updated_in_doubt += 1,
                        Version::Newer => {}
                    }
                    *current = series;
                    report.updated += 1;
                    report.unsupported_repeat += unsupported;
                }
            }
        }
        for other in incoming.others {
            if other.name == "VTIMEZONE" {
                if !self.others.iter().any(|known| same_component(known, &other)) {
                    self.others.push(other);
                }
            } else {
                report.ignored += 1;
            }
        }
        report
    }
}
