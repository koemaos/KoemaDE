//! Dates, wall-clock readings and zones, as an event file gives them. The calendar days are
//! counted here by hand (the proleptic Gregorian calendar, which is what iCalendar uses); what
//! GLib does is the zones: an instant to the reading of a zone and back, from the system's
//! tzdata, so a daylight saving change is GLib's.

use std::{cell::RefCell, collections::HashMap};

use glib::{TimeType, TimeZone};

/// A day of the week, Monday first as in ISO 8601.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];

    /// 0 for Monday up to 6 for Sunday.
    pub fn index(self) -> u8 {
        self as u8
    }

    /// Two letters, as iCalendar writes it: "MO" to "SU".
    pub fn code(self) -> &'static str {
        ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][self as usize]
    }

    pub fn from_code(code: &str) -> Option<Weekday> {
        Self::ALL
            .into_iter()
            .find(|day| day.code().eq_ignore_ascii_case(code))
    }

    /// The days from `start` forward to this one, 0 to 6.
    pub(crate) fn since(self, start: Weekday) -> i64 {
        i64::from((self.index() + 7 - start.index()) % 7)
    }
}

/// A day of the calendar, year 1 to 9999 when made by [`Date::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

fn leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

impl Date {
    /// `None` for a day that does not exist (30 February) or a year out of 1 to 9999.
    pub fn new(year: i32, month: u8, day: u8) -> Option<Date> {
        ((1..=9999).contains(&year)
            && (1..=12).contains(&month)
            && day >= 1
            && day <= Self::days_in_month(year, month))
        .then_some(Date { year, month, day })
    }

    pub fn days_in_month(year: i32, month: u8) -> u8 {
        match month {
            2 if leap(year) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    /// The days since 1970-01-01 (negative before it).
    pub fn days(self) -> i64 {
        let (year, month, day) = (i64::from(self.year), i64::from(self.month), i64::from(self.day));
        let year = if month <= 2 { year - 1 } else { year };
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// The inverse of [`Date::days`]. A day out of years 1 to 9999 is made all the same, so a
    /// date arithmetic that steps out of them still compares right; it is never written.
    pub fn from_days(days: i64) -> Date {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_part = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_part + 2) / 5 + 1;
        let month = if month_part < 10 {
            month_part + 3
        } else {
            month_part - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Date {
            year: year as i32,
            month: month as u8,
            day: day as u8,
        }
    }

    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday
        Weekday::ALL[(self.days() + 3).rem_euclid(7) as usize]
    }

    pub fn add_days(self, days: i64) -> Date {
        Date::from_days(self.days() + days)
    }

    /// The same day of the month `months` later, or `None` when that month is shorter.
    pub fn add_months(self, months: i64) -> Option<Date> {
        let (year, month) = shift_month(self.year, self.month, months);
        Date::new(year, month, self.day)
    }

    /// The first day of the month.
    pub fn month_start(self) -> Date {
        Date { day: 1, ..self }
    }
}

/// The month `months` after (or before, when negative) `month` of `year`.
pub(crate) fn shift_month(year: i32, month: u8, months: i64) -> (i32, u8) {
    let index = i64::from(year) * 12 + i64::from(month) - 1 + months;
    (index.div_euclid(12) as i32, index.rem_euclid(12) as u8 + 1)
}

/// A date and a time of day with no zone: what a wall clock reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Civil {
    pub date: Date,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Civil {
    pub fn new(date: Date, hour: u8, minute: u8, second: u8) -> Option<Civil> {
        (hour < 24 && minute < 60 && second < 60).then_some(Civil {
            date,
            hour,
            minute,
            second,
        })
    }

    pub fn midnight(date: Date) -> Civil {
        Civil {
            date,
            hour: 0,
            minute: 0,
            second: 0,
        }
    }

    pub fn seconds_of_day(self) -> u32 {
        u32::from(self.hour) * 3600 + u32::from(self.minute) * 60 + u32::from(self.second)
    }

    pub fn at(date: Date, seconds_of_day: u32) -> Civil {
        Civil {
            date,
            hour: (seconds_of_day / 3600) as u8,
            minute: (seconds_of_day / 60 % 60) as u8,
            second: (seconds_of_day % 60) as u8,
        }
    }

    /// The seconds since 1970-01-01 00:00 of this reading, as if it were UTC.
    pub(crate) fn as_utc(self) -> i64 {
        self.date.days() * 86_400 + i64::from(self.seconds_of_day())
    }

    pub(crate) fn from_utc(seconds: i64) -> Civil {
        Civil::at(
            Date::from_days(seconds.div_euclid(86_400)),
            seconds.rem_euclid(86_400) as u32,
        )
    }
}

/// How the time of an event relates to a zone.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Zone {
    /// Written with a trailing `Z`.
    Utc,
    /// No zone: the reading is the machine's own, wherever the machine is.
    Floating,
    /// A `TZID`, a name of the system's tzdata ("America/Sao_Paulo"). A name the tzdata does not
    /// know is read as the machine's own zone, and [`Zones::known`] says so.
    Named(String),
}

/// The start or the end of an event, or a date an exception names.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum When {
    /// A whole day (`VALUE=DATE`). As the end of an event it is the first day not covered.
    Date(Date),
    Time(Civil, Zone),
}

impl When {
    pub fn is_all_day(&self) -> bool {
        matches!(self, When::Date(_))
    }

    /// The day this reading is of, in its own zone.
    pub fn date(&self) -> Date {
        match self {
            When::Date(date) | When::Time(Civil { date, .. }, _) => *date,
        }
    }

    pub fn zone(&self) -> Option<&Zone> {
        match self {
            When::Date(_) => None,
            When::Time(_, zone) => Some(zone),
        }
    }

    /// The same reading `days` later, the wall clock kept: across a daylight saving change the
    /// time of day stays and the instant moves.
    pub fn add_days(&self, days: i64) -> When {
        match self {
            When::Date(date) => When::Date(date.add_days(days)),
            When::Time(civil, zone) => When::Time(
                Civil {
                    date: civil.date.add_days(days),
                    ..*civil
                },
                zone.clone(),
            ),
        }
    }
}

/// The zones of one question: the machine's own, and the names of the tzdata looked up so far
/// (a file has few, and GLib reads the tzdata file again at each look-up of a zone nobody holds).
pub struct Zones {
    local: TimeZone,
    cache: RefCell<HashMap<String, Option<TimeZone>>>,
}

/// A name the tzdata may have: letters, digits and `_+-/`, no `..`. Anything else (a path out of
/// the tzdata, a Windows name with spaces, `GMT+01:00`) is not looked up.
fn plausible(tzid: &str) -> bool {
    !tzid.is_empty()
        && tzid.len() <= 64
        && !tzid.starts_with('/')
        && !tzid.contains("..")
        && tzid
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_+-/".contains(&byte))
}

impl Zones {
    pub fn new(local: &TimeZone) -> Zones {
        Zones {
            local: local.clone(),
            cache: RefCell::default(),
        }
    }

    pub fn local(&self) -> &TimeZone {
        &self.local
    }

    /// The tzdata's zone of `tzid`; `None` when it has none.
    pub fn named(&self, tzid: &str) -> Option<TimeZone> {
        if !plausible(tzid) {
            return None;
        }
        (self.cache.borrow_mut())
            .entry(tzid.to_owned())
            .or_insert_with(|| {
                if ["UTC", "GMT", "Z"]
                    .iter()
                    .any(|utc| tzid.eq_ignore_ascii_case(utc))
                {
                    return Some(TimeZone::utc());
                }
                // a name GLib cannot load is no zone (its older constructor answered UTC)
                TimeZone::from_identifier(Some(tzid))
            })
            .clone()
    }

    /// The zone for an event the person makes on this machine: the machine's own zone by name,
    /// which is what keeps the hour right when the machine changes zone, or floating when the
    /// system gives it no name the tzdata has.
    pub fn local_zone(&self) -> Zone {
        let tzid = self.local.identifier();
        match self.named(&tzid) {
            Some(_) => Zone::Named(tzid.into()),
            None => Zone::Floating,
        }
    }

    /// Whether the zone of a reading is known: false only for a `TZID` the tzdata lacks.
    pub fn known(&self, zone: &Zone) -> bool {
        match zone {
            Zone::Named(tzid) => self.named(tzid).is_some(),
            Zone::Utc | Zone::Floating => true,
        }
    }

    /// The GLib zone a reading is in: the machine's own for a floating one and for a name the
    /// tzdata lacks.
    pub fn glib(&self, zone: &Zone) -> TimeZone {
        match zone {
            Zone::Utc => TimeZone::utc(),
            Zone::Floating => self.local.clone(),
            Zone::Named(tzid) => self.named(tzid).unwrap_or_else(|| self.local.clone()),
        }
    }

    /// The instant (seconds since 1970-01-01 UTC) of `civil` read in `zone`. A reading that the
    /// zone has twice (the clock went back) is the first one; one it skips (the clock went
    /// forward) is read with the offset the zone had before, as RFC 5545 says, which puts it as
    /// far after the gap as it was into it: 02:30 on the night 02:00 became 03:00 is 03:30.
    pub fn instant(&self, civil: Civil, zone: &Zone) -> i64 {
        match zone {
            Zone::Utc => civil.as_utc(),
            _ => instant_in(&self.glib(zone), civil),
        }
    }

    /// The reading of `instant` in `zone`.
    pub fn reading(&self, instant: i64, zone: &Zone) -> Civil {
        match zone {
            Zone::Utc => Civil::from_utc(instant),
            _ => reading_in(&self.glib(zone), instant),
        }
    }

    /// The reading of `instant` on the machine's wall clock.
    pub fn local_reading(&self, instant: i64) -> Civil {
        reading_in(&self.local, instant)
    }

    /// The instant a [`When`] is at: a whole day is at the machine's midnight that starts it.
    pub fn when(&self, when: &When) -> i64 {
        match when {
            When::Date(date) => instant_in(&self.local, Civil::midnight(*date)),
            When::Time(civil, zone) => self.instant(*civil, zone),
        }
    }

    /// The instant the machine's day `date` starts at.
    pub fn day_start(&self, date: Date) -> i64 {
        instant_in(&self.local, Civil::midnight(date))
    }
}

fn instant_in(zone: &TimeZone, civil: Civil) -> i64 {
    let local = civil.as_utc();
    // the daylight reading of a repeated hour is the first, the one from before the clock went back
    let interval = zone.find_interval(TimeType::Daylight, local);
    if interval >= 0 {
        return local - i64::from(zone.offset(interval));
    }
    // in a gap: the offset of the interval before it, found a couple of days back in UTC
    let before = zone.find_interval(TimeType::Universal, local - 2 * 86_400);
    local - i64::from(zone.offset(before))
}

fn reading_in(zone: &TimeZone, instant: i64) -> Civil {
    let interval = zone.find_interval(TimeType::Universal, instant);
    Civil::from_utc(instant + i64::from(zone.offset(interval)))
}

/// `20261225` as a [`Date`].
pub(crate) fn parse_date(text: &str) -> Option<Date> {
    let bytes = text.as_bytes();
    if bytes.len() != 8 || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Date::new(
        text[..4].parse().ok()?,
        text[4..6].parse().ok()?,
        text[6..8].parse().ok()?,
    )
}

/// `20261225T130000` or `20261225T130000Z`, as the reading and whether it had the `Z`. A leap
/// second (`60`) is read as the 59th.
pub(crate) fn parse_civil(text: &str) -> Option<(Civil, bool)> {
    let (text, utc) = match text.strip_suffix(['Z', 'z']) {
        Some(text) => (text, true),
        None => (text, false),
    };
    let (date, time) = text.split_once(['T', 't'])?;
    if time.len() != 6 || !time.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let second: u8 = time[4..6].parse().ok()?;
    let civil = Civil::new(
        parse_date(date)?,
        time[..2].parse().ok()?,
        time[2..4].parse().ok()?,
        second.min(59),
    )?;
    (second <= 60).then_some((civil, utc))
}

/// `20261225`.
pub(crate) fn format_date(date: Date) -> String {
    format!("{:04}{:02}{:02}", date.year, date.month, date.day)
}

/// `20261225T130000`, without a `Z`.
pub(crate) fn format_civil(civil: Civil) -> String {
    format!(
        "{}T{:02}{:02}{:02}",
        format_date(civil.date),
        civil.hour,
        civil.minute,
        civil.second
    )
}
