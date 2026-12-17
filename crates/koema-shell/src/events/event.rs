//! One event: what the Painel shows of it, and what it keeps of the file it came from. Read
//! from a `VEVENT` and written back to one; what it does not understand (an alarm, an
//! attendee, a `X-` property) is kept whole and goes back as it came.

use gettextrs::gettext;

use super::{
    ics::{Component, Item, Line, escape},
    rule::{Rule, Unsupported},
    time::{Civil, Date, When, Zone, format_civil, format_date, parse_civil, parse_date},
};

/// How an event repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repeat {
    None,
    Rule(Rule),
    /// A rule [`Rule`] does not do, or `RDATE`, or `EXRULE`: the event shows its first
    /// occurrence only and the interface says so. The original lines stay in the event, so
    /// writing it back loses nothing.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// What the file knows the event by; the same in every file that has it.
    pub uid: String,
    pub title: String,
    pub location: String,
    pub notes: String,
    /// A day, or a reading in a zone. A whole-day event has a day for both.
    pub start: When,
    /// For a whole-day event, the first day it does not cover: one day after `start` for an
    /// event of one day. Never before `start`.
    pub end: When,
    pub repeat: Repeat,
    /// The occurrences taken out of the series (`EXDATE`), by their original start.
    pub exceptions: Vec<When>,
    /// Set on the event that replaces one occurrence of a series: the start that occurrence had.
    pub recurrence_id: Option<When>,
    /// The replacement was written as for that occurrence and all after it. Kept; not done.
    pub this_and_future: bool,
    /// `STATUS:CANCELLED`: never shown.
    pub cancelled: bool,
    /// Instants, seconds since 1970-01-01 UTC.
    pub created: Option<i64>,
    pub modified: Option<i64>,
    /// When the event was last written by whoever wrote it; a file with none says the same as
    /// `modified`, or `created`, or the start of 1970.
    pub stamp: i64,
    /// Goes up with each change; an import keeps the higher one.
    pub sequence: u32,
    /// The `VALARM`s of the event, whole: [`super::alarm`] says what they mean. Apart from `extra`
    /// so that an edit of one occurrence of a series takes the alarms the form made, and not the
    /// series'.
    pub(super) alarms: Vec<Component>,
    /// Properties and components of the file this does not model, in the file's order.
    pub(super) extra: Vec<Item>,
}

/// Why a `VEVENT` is not an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid(pub String);

/// Why an event cannot be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventError {
    /// A day for the start and a time for the end, or the other way.
    KindMismatch,
    EndBeforeStart,
    /// A day before year 1 or after year 9999, or one that does not exist.
    OutOfRange,
    Repeat(Unsupported),
    /// An event added with the UID of one the calendar has.
    Duplicate,
    /// A change to an event the calendar does not have.
    Missing,
}

impl EventError {
    pub fn text(&self) -> String {
        match self {
            EventError::KindMismatch => {
                gettext("O início e o fim do evento têm de ser os dois dias inteiros ou os dois horários.")
            }
            EventError::EndBeforeStart => gettext("O fim do evento não pode ser antes do início."),
            EventError::OutOfRange => gettext("O evento tem uma data fora do calendário (anos de 1 a 9999)."),
            EventError::Repeat(_) => gettext("A repetição do evento não é válida."),
            EventError::Duplicate => gettext("O calendário já tem um evento com este identificador."),
            EventError::Missing => gettext("O evento não existe mais no calendário."),
        }
    }
}

pub(super) fn utc_stamp(text: &str) -> Option<i64> {
    parse_civil(text.trim()).map(|(civil, _)| civil.as_utc())
}

fn format_stamp(instant: i64) -> String {
    format!("{}Z", format_civil(Civil::from_utc(instant)))
}

/// A `DTSTART`, `DTEND`, `EXDATE` or `RECURRENCE-ID` value.
fn parse_when(line: &Line, value: &str) -> Option<When> {
    let value = value.trim();
    let all_day = line
        .param("VALUE")
        .is_some_and(|kind| kind.eq_ignore_ascii_case("DATE"));
    if all_day || !value.contains(['T', 't']) {
        return parse_date(value).map(When::Date);
    }
    let (civil, utc) = parse_civil(value)?;
    Some(When::Time(
        civil,
        match (utc, line.param("TZID")) {
            (true, _) => Zone::Utc,
            (false, Some(tzid)) => Zone::Named(tzid.to_owned()),
            (false, None) => Zone::Floating,
        },
    ))
}

fn when_line(name: &str, when: &When) -> Line {
    match when {
        When::Date(date) => Line::new(name, format_date(*date)).with_param("VALUE", "DATE"),
        When::Time(civil, Zone::Utc) => Line::new(name, format!("{}Z", format_civil(*civil))),
        When::Time(civil, Zone::Floating) => Line::new(name, format_civil(*civil)),
        When::Time(civil, Zone::Named(tzid)) => {
            Line::new(name, format_civil(*civil)).with_param("TZID", tzid)
        }
    }
}

/// `P1DT2H30M`, `PT45M`, `P2W`, as days and seconds; a sign makes both negative.
pub(super) fn parse_duration(text: &str) -> Option<(i64, i64)> {
    let text = text.trim();
    let (negative, text) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let text = text.strip_prefix(['P', 'p'])?;
    let (mut days, mut seconds) = (0i64, 0i64);
    let mut number = String::new();
    let mut in_time = false;
    for ch in text.chars() {
        match ch.to_ascii_uppercase() {
            digit if digit.is_ascii_digit() => number.push(digit),
            'T' if number.is_empty() => in_time = true,
            unit @ ('W' | 'D' | 'H' | 'M' | 'S') => {
                let value: i64 = number.parse().ok()?;
                number.clear();
                // a number too big for the calendar is not a duration the event can have
                match (unit, in_time) {
                    ('W', false) => days = days.checked_add(value.checked_mul(7)?)?,
                    ('D', false) => days = days.checked_add(value)?,
                    ('H', true) => seconds = seconds.checked_add(value.checked_mul(3600)?)?,
                    ('M', true) => seconds = seconds.checked_add(value.checked_mul(60)?)?,
                    ('S', true) => seconds = seconds.checked_add(value)?,
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    if !number.is_empty() || text.is_empty() {
        return None;
    }
    Some(if negative {
        (-days, -seconds)
    } else {
        (days, seconds)
    })
}

/// Whether a reading is a day of the calendar, years 1 to 9999.
fn in_calendar(when: &When) -> bool {
    let date = when.date();
    Date::new(date.year, date.month, date.day).is_some()
}

/// `start` plus the duration, on the wall clock; none when that is out of the calendar.
fn after(start: &When, days: i64, seconds: i64) -> Option<When> {
    // the calendar is about 3.65 million days long
    const FAR: i64 = 4_000_000;
    if days.abs() > FAR || seconds.abs() > FAR * 86_400 {
        return None;
    }
    let end = match start {
        When::Date(date) => When::Date(date.add_days(days + seconds.div_euclid(86_400))),
        When::Time(civil, zone) => When::Time(
            Civil::from_utc(civil.as_utc() + days * 86_400 + seconds),
            zone.clone(),
        ),
    };
    in_calendar(&end).then_some(end)
}

impl Event {
    /// A new event, now: its own UID, created and changed at `now` (seconds since 1970-01-01
    /// UTC). `end` is for a whole day the first day it does not cover.
    pub fn new(title: &str, start: When, end: When, now: i64) -> Event {
        Event {
            uid: format!("{}@koema", glib::uuid_string_random()),
            title: title.to_owned(),
            location: String::new(),
            notes: String::new(),
            start,
            end,
            repeat: Repeat::None,
            exceptions: Vec::new(),
            recurrence_id: None,
            this_and_future: false,
            cancelled: false,
            created: Some(now),
            modified: Some(now),
            stamp: now,
            sequence: 0,
            alarms: Vec::new(),
            extra: Vec::new(),
        }
    }

    /// Whether the event can be saved as it is.
    pub fn check(&self) -> Result<(), EventError> {
        let all = [&self.start, &self.end]
            .into_iter()
            .chain(&self.exceptions)
            .chain(&self.recurrence_id);
        if !all.into_iter().all(in_calendar) {
            return Err(EventError::OutOfRange);
        }
        match (&self.start, &self.end) {
            (When::Date(start), When::Date(end)) if end <= start => return Err(EventError::EndBeforeStart),
            (When::Time(start, from), When::Time(end, to)) if from == to && end < start => {
                return Err(EventError::EndBeforeStart);
            }
            (When::Date(_), When::Time(..)) | (When::Time(..), When::Date(_)) => {
                return Err(EventError::KindMismatch);
            }
            _ => {}
        }
        match &self.repeat {
            Repeat::Rule(rule) => rule.check().map_err(EventError::Repeat),
            _ => Ok(()),
        }
    }

    /// Whether the event repeats, however it is understood.
    pub fn repeats(&self) -> bool {
        self.repeat != Repeat::None
    }

    /// What the event is made of, for the key of a file that has no UID: the same for the same
    /// text, in any run.
    fn fingerprint(component: &Component) -> String {
        // FNV-1a over the text, which does not change from one Rust version to the next
        let text = super::ics::write(std::slice::from_ref(component));
        let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("{hash:016x}@koema-import")
    }

    /// The event of a `VEVENT`.
    pub fn from_component(component: &Component) -> Result<Event, Invalid> {
        let mut uid = None;
        let (mut title, mut location, mut notes) = (None, None, None);
        let (mut start, mut end, mut length) = (None, None, None);
        // where the lines of the rule are in `extra`, until it is known whether the rule is done
        let (mut rules, mut other_repeat): (Vec<usize>, bool) = (Vec::new(), false);
        let mut exceptions = Vec::new();
        let mut recurrence_id = None;
        let mut this_and_future = false;
        let (mut created, mut modified, mut stamp, mut sequence) = (None, None, None, None);
        let mut cancelled = false;
        let (mut alarms, mut extra) = (Vec::new(), Vec::new());
        for item in &component.items {
            let Item::Line(line) = item else {
                match item {
                    Item::Component(alarm) if alarm.name == "VALARM" => alarms.push(alarm.clone()),
                    _ => extra.push(item.clone()),
                }
                continue;
            };
            let kept = match line.name.as_str() {
                "UID" if uid.is_none() && !line.value.trim().is_empty() => {
                    uid = Some(line.value.trim().to_owned());
                    true
                }
                "SUMMARY" if title.is_none() => {
                    title = Some(line.text());
                    true
                }
                "LOCATION" if location.is_none() => {
                    location = Some(line.text());
                    true
                }
                "DESCRIPTION" if notes.is_none() => {
                    notes = Some(line.text());
                    true
                }
                "DTSTART" if start.is_none() => {
                    start = Some(
                        parse_when(line, &line.value)
                            .ok_or_else(|| Invalid(format!("DTSTART {}", line.value)))?,
                    );
                    true
                }
                "DTEND" if end.is_none() && length.is_none() => {
                    end = Some(
                        parse_when(line, &line.value)
                            .ok_or_else(|| Invalid(format!("DTEND {}", line.value)))?,
                    );
                    true
                }
                "DURATION" if end.is_none() && length.is_none() => {
                    length = Some(
                        parse_duration(&line.value)
                            .ok_or_else(|| Invalid(format!("DURATION {}", line.value)))?,
                    );
                    true
                }
                "RRULE" => {
                    rules.push(extra.len());
                    false
                }
                "RDATE" | "EXRULE" => {
                    other_repeat = true;
                    false
                }
                "EXDATE" => {
                    for value in line.value.split(',').filter(|value| !value.trim().is_empty()) {
                        exceptions
                            .push(parse_when(line, value).ok_or_else(|| Invalid(format!("EXDATE {value}")))?);
                    }
                    true
                }
                "RECURRENCE-ID" if recurrence_id.is_none() => {
                    recurrence_id = Some(
                        parse_when(line, &line.value)
                            .ok_or_else(|| Invalid(format!("RECURRENCE-ID {}", line.value)))?,
                    );
                    this_and_future = line
                        .param("RANGE")
                        .is_some_and(|range| range.eq_ignore_ascii_case("THISANDFUTURE"));
                    true
                }
                "CREATED" if created.is_none() && utc_stamp(&line.value).is_some() => {
                    created = utc_stamp(&line.value);
                    true
                }
                "LAST-MODIFIED" if modified.is_none() && utc_stamp(&line.value).is_some() => {
                    modified = utc_stamp(&line.value);
                    true
                }
                "DTSTAMP" if stamp.is_none() && utc_stamp(&line.value).is_some() => {
                    stamp = utc_stamp(&line.value);
                    true
                }
                "SEQUENCE" if sequence.is_none() && line.value.trim().parse::<u32>().is_ok() => {
                    sequence = line.value.trim().parse::<u32>().ok();
                    true
                }
                "STATUS" if line.value.trim().eq_ignore_ascii_case("CANCELLED") => {
                    cancelled = true;
                    true
                }
                _ => false,
            };
            if !kept {
                extra.push(item.clone());
            }
        }
        // a rule that is done is the event's `repeat` and leaves `extra`; one that is not, an RDATE
        // or two rules stay there as they came, so `extra` has lines of repetition exactly when
        // the repetition is `Unsupported`
        let repeat = match (rules.as_slice(), other_repeat) {
            ([], false) => Repeat::None,
            ([position], false) => match &extra[*position] {
                Item::Line(line) => match Rule::parse(&line.value) {
                    Ok(rule) => {
                        extra.remove(*position);
                        Repeat::Rule(rule)
                    }
                    Err(_) => Repeat::Unsupported,
                },
                _ => Repeat::Unsupported,
            },
            _ => Repeat::Unsupported,
        };
        let start = start.ok_or_else(|| Invalid("no DTSTART".to_owned()))?;
        let end = match (end, length) {
            (Some(end), _) => {
                if end.is_all_day() != start.is_all_day() {
                    return Err(Invalid("DTSTART and DTEND of different kinds".to_owned()));
                }
                end
            }
            (None, Some((days, seconds))) => after(&start, days, seconds)
                .ok_or_else(|| Invalid("an end out of the calendar".to_owned()))?,
            (None, None) => after(&start, i64::from(start.is_all_day()), 0)
                .ok_or_else(|| Invalid("an end out of the calendar".to_owned()))?,
        };
        // an end before the start is the start; a day lasts at least one day
        let end = match (&start, &end) {
            (When::Date(from), When::Date(to)) if to <= from => When::Date(from.add_days(1)),
            (When::Time(from, zone), When::Time(to, other)) if zone == other && to < from => start.clone(),
            _ => end,
        };
        let event = Event {
            uid: uid.unwrap_or_else(|| Self::fingerprint(component)),
            title: title.unwrap_or_default(),
            location: location.unwrap_or_default(),
            notes: notes.unwrap_or_default(),
            start,
            end,
            repeat,
            exceptions,
            recurrence_id,
            this_and_future,
            cancelled,
            created,
            modified,
            stamp: stamp.or(modified).or(created).unwrap_or(0),
            sequence: sequence.unwrap_or(0),
            alarms,
            extra,
        };
        Ok(event)
    }

    /// The `VEVENT` of this event.
    pub fn to_component(&self) -> Component {
        let mut component = Component::new("VEVENT");
        component.push(Line::new("UID", &self.uid));
        component.push(Line::new("DTSTAMP", format_stamp(self.stamp)));
        if let Some(created) = self.created {
            component.push(Line::new("CREATED", format_stamp(created)));
        }
        if let Some(modified) = self.modified {
            component.push(Line::new("LAST-MODIFIED", format_stamp(modified)));
        }
        if self.sequence > 0 {
            component.push(Line::new("SEQUENCE", self.sequence.to_string()));
        }
        // an event with no title has no SUMMARY, as one with no place has no LOCATION
        if !self.title.is_empty() {
            component.push(Line::new("SUMMARY", escape(&self.title)));
        }
        component.push(when_line("DTSTART", &self.start));
        component.push(when_line("DTEND", &self.end));
        if let Repeat::Rule(rule) = &self.repeat {
            component.push(Line::new("RRULE", rule.to_text()));
        }
        for exception in &self.exceptions {
            component.push(when_line("EXDATE", exception));
        }
        if let Some(id) = &self.recurrence_id {
            let mut line = when_line("RECURRENCE-ID", id);
            if self.this_and_future {
                line = line.with_param("RANGE", "THISANDFUTURE");
            }
            component.push(line);
        }
        if !self.location.is_empty() {
            component.push(Line::new("LOCATION", escape(&self.location)));
        }
        if !self.notes.is_empty() {
            component.push(Line::new("DESCRIPTION", escape(&self.notes)));
        }
        if self.cancelled {
            component.push(Line::new("STATUS", "CANCELLED"));
        }
        // the lines of a repetition that is not done go back, and only then
        let keep_repeat = self.repeat == Repeat::Unsupported;
        component.items.extend(
            self.extra
                .iter()
                .filter(|item| keep_repeat || !is_repeat_line(item))
                .cloned(),
        );
        // the alarms last, as an event has them
        component
            .items
            .extend(self.alarms.iter().cloned().map(Item::Component));
        component
    }

    /// Drops the lines of a repetition that is not done once the repetition is something else:
    /// the lines are kept for `Repeat::Unsupported` and only for it.
    pub(super) fn settle(&mut self) {
        if self.repeat != Repeat::Unsupported {
            self.extra.retain(|item| !is_repeat_line(item));
        }
    }

    /// What the series carries that is not its own to repeat: the properties and components
    /// this module keeps whole, without the lines of the rule.
    pub(super) fn extra_without_repeat(&self) -> Vec<Item> {
        self.extra
            .iter()
            .filter(|item| !is_repeat_line(item))
            .cloned()
            .collect()
    }
}

fn is_repeat_line(item: &Item) -> bool {
    matches!(item, Item::Line(line) if matches!(line.name.as_str(), "RRULE" | "RDATE" | "EXRULE"))
}

/// `text` with every run of white space as one space.
pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
