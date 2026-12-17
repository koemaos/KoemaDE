//! The repetition of an event: the part of RFC 5545's `RRULE` the Painel can show and edit, done
//! by hand. What is here:
//!
//! - `FREQ` of `DAILY`, `WEEKLY`, `MONTHLY` or `YEARLY`, with `INTERVAL`, `COUNT` or `UNTIL`;
//! - weekly: `BYDAY` as a list of days of the week, and `WKST`;
//! - monthly: `BYMONTHDAY` (from the start of the month, or from its end with a minus: `-1` is the
//!   last day) and `BYDAY` with or without a number (`2TU` the second Tuesday, `-1FR` the last
//!   Friday, `MO` every Monday), the two together keeping the days both name;
//! - yearly: `BYMONTH`, and with it the same `BYMONTHDAY` and `BYDAY` of the month.
//!
//! Anything else (`BYSETPOS`, `BYYEARDAY`, `BYWEEKNO`, a frequency under a day, a `BYDAY` where
//! it does not belong, both `COUNT` and `UNTIL`) is [`Unsupported`], and [`super::event`] then
//! shows only the first occurrence and says so: a rule is never guessed.
//!
//! The rule works on days only. The time of the day is the event's and does not change from one
//! occurrence to the next, so a series across a daylight saving change keeps its wall clock.
//! As RFC 5545 says, a day that a month lacks (31 of April, 29 of February in a common year) gives
//! no occurrence, `UNTIL` includes its day, and `COUNT` counts what `EXDATE` takes out. The start
//! of the event is always the first occurrence, whether the rule would give it or not.

use super::time::{Civil, Date, Weekday, format_civil, format_date, parse_civil, parse_date, shift_month};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Freq {
    fn code(self) -> &'static str {
        match self {
            Freq::Daily => "DAILY",
            Freq::Weekly => "WEEKLY",
            Freq::Monthly => "MONTHLY",
            Freq::Yearly => "YEARLY",
        }
    }
}

/// The last day an `UNTIL` allows, in the form it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    /// `UNTIL=20261231`: all that day.
    Date(Date),
    /// `UNTIL=20261231T235959Z`: an instant, whatever the zone of the event.
    Utc(Civil),
    /// `UNTIL=20261231T235959`: a reading, in the zone of the event.
    Floating(Civil),
}

/// One entry of `BYDAY`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByDay {
    /// `2` for the second, `-1` for the last; none for every one.
    pub nth: Option<i8>,
    pub day: Weekday,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    /// Every how many days, weeks, months or years: 1 or more.
    pub interval: u32,
    pub count: Option<u32>,
    pub until: Option<Until>,
    pub by_day: Vec<ByDay>,
    pub by_month_day: Vec<i8>,
    pub by_month: Vec<u8>,
    /// Where a week begins, which matters to a weekly rule of every second week or more.
    pub week_start: Weekday,
}

/// A rule this module does not do, with why, for a log. The text is not for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported(pub String);

fn unsupported<T>(why: impl Into<String>) -> Result<T, Unsupported> {
    Err(Unsupported(why.into()))
}

impl Rule {
    /// Every `freq`, no end.
    pub fn new(freq: Freq) -> Rule {
        Rule {
            freq,
            interval: 1,
            count: None,
            until: None,
            by_day: Vec::new(),
            by_month_day: Vec::new(),
            by_month: Vec::new(),
            week_start: Weekday::Monday,
        }
    }

    /// Whether the parts fit the frequency; what [`Rule::parse`] holds a rule to, and what the
    /// Painel's own rule must pass.
    pub fn check(&self) -> Result<(), Unsupported> {
        if self.interval == 0 || self.count == Some(0) {
            return unsupported("interval or count of zero");
        }
        // years 1 to 9999 hold no more than this many of anything a rule counts in
        if self.interval > 100_000 {
            return unsupported("interval past 100000");
        }
        if self.count.is_some() && self.until.is_some() {
            return unsupported("both COUNT and UNTIL");
        }
        if self
            .by_month_day
            .iter()
            .any(|day| *day == 0 || !(-31..=31).contains(day))
        {
            return unsupported("BYMONTHDAY out of range");
        }
        if self.by_month.iter().any(|month| !(1..=12).contains(month)) {
            return unsupported("BYMONTH out of range");
        }
        if self
            .by_day
            .iter()
            .any(|by| by.nth.is_some_and(|nth| nth == 0 || !(-5..=5).contains(&nth)))
        {
            return unsupported("BYDAY number out of range");
        }
        let numbered = self.by_day.iter().any(|by| by.nth.is_some());
        match self.freq {
            Freq::Daily => {
                if !(self.by_day.is_empty() && self.by_month_day.is_empty() && self.by_month.is_empty()) {
                    return unsupported("BYxxx on a daily rule");
                }
            }
            Freq::Weekly => {
                if numbered || !self.by_month_day.is_empty() || !self.by_month.is_empty() {
                    return unsupported("BYMONTHDAY, BYMONTH or a numbered BYDAY on a weekly rule");
                }
            }
            Freq::Monthly => {
                if !self.by_month.is_empty() {
                    return unsupported("BYMONTH on a monthly rule");
                }
            }
            Freq::Yearly => {
                if self.by_month.is_empty() && !(self.by_day.is_empty() && self.by_month_day.is_empty()) {
                    return unsupported("BYDAY or BYMONTHDAY on a yearly rule without BYMONTH");
                }
            }
        }
        Ok(())
    }

    /// The rule of an `RRULE` value (`FREQ=WEEKLY;BYDAY=MO,WE`).
    pub fn parse(text: &str) -> Result<Rule, Unsupported> {
        let mut freq = None;
        let mut rule = Rule::new(Freq::Daily);
        let mut seen: Vec<String> = Vec::new();
        for part in text.split(';').filter(|part| !part.trim().is_empty()) {
            let Some((key, value)) = part.split_once('=') else {
                return unsupported(format!("no value in {part}"));
            };
            let key = key.trim().to_ascii_uppercase();
            let value = value.trim();
            if seen.contains(&key) {
                return unsupported(format!("{key} twice"));
            }
            match key.as_str() {
                "FREQ" => {
                    freq = Some(match value.to_ascii_uppercase().as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        other => return unsupported(format!("FREQ={other}")),
                    });
                }
                "INTERVAL" => rule.interval = number(&key, value)?,
                "COUNT" => rule.count = Some(number(&key, value)?),
                "UNTIL" => rule.until = Some(parse_until(value)?),
                "BYDAY" => {
                    rule.by_day = (value.split(',').map(parse_by_day)).collect::<Result<_, _>>()?;
                }
                "BYMONTHDAY" => {
                    rule.by_month_day =
                        (value.split(',').map(|day| number(&key, day))).collect::<Result<_, _>>()?;
                }
                "BYMONTH" => {
                    rule.by_month =
                        (value.split(',').map(|month| number(&key, month))).collect::<Result<_, _>>()?;
                }
                "WKST" => {
                    rule.week_start =
                        Weekday::from_code(value).map_or_else(|| unsupported(format!("WKST={value}")), Ok)?;
                }
                _ => return unsupported(format!("{key} is not done")),
            }
            seen.push(key);
        }
        rule.freq = freq.map_or_else(|| unsupported("no FREQ"), Ok)?;
        rule.check()?;
        Ok(rule)
    }

    /// The `RRULE` value, in a fixed order: parsing it gives this rule back.
    pub fn to_text(&self) -> String {
        let mut parts = vec![format!("FREQ={}", self.freq.code())];
        if self.interval != 1 {
            parts.push(format!("INTERVAL={}", self.interval));
        }
        if let Some(count) = self.count {
            parts.push(format!("COUNT={count}"));
        }
        match self.until {
            Some(Until::Date(date)) => parts.push(format!("UNTIL={}", format_date(date))),
            Some(Until::Utc(civil)) => parts.push(format!("UNTIL={}Z", format_civil(civil))),
            Some(Until::Floating(civil)) => parts.push(format!("UNTIL={}", format_civil(civil))),
            None => {}
        }
        let list = |name: &str, items: Vec<String>| {
            (!items.is_empty()).then(|| format!("{name}={}", items.join(",")))
        };
        parts.extend(list("BYMONTH", self.by_month.iter().map(u8::to_string).collect()));
        parts.extend(list(
            "BYMONTHDAY",
            self.by_month_day.iter().map(i8::to_string).collect(),
        ));
        parts.extend(list(
            "BYDAY",
            (self.by_day.iter())
                .map(|by| {
                    format!(
                        "{}{}",
                        by.nth.map(|nth| nth.to_string()).unwrap_or_default(),
                        by.day.code()
                    )
                })
                .collect(),
        ));
        if self.week_start != Weekday::Monday {
            parts.push(format!("WKST={}", self.week_start.code()));
        }
        parts.join(";")
    }
}

fn number<T: std::str::FromStr>(key: &str, value: &str) -> Result<T, Unsupported> {
    value
        .trim_start_matches('+')
        .parse()
        .map_or_else(|_| unsupported(format!("{key}={value}")), Ok)
}

fn parse_until(value: &str) -> Result<Until, Unsupported> {
    if let Some(date) = parse_date(value) {
        return Ok(Until::Date(date));
    }
    match parse_civil(value) {
        Some((civil, true)) => Ok(Until::Utc(civil)),
        Some((civil, false)) => Ok(Until::Floating(civil)),
        None => unsupported(format!("UNTIL={value}")),
    }
}

fn parse_by_day(item: &str) -> Result<ByDay, Unsupported> {
    let item = item.trim();
    if item.len() < 2 || !item.is_char_boundary(item.len() - 2) {
        return unsupported(format!("BYDAY={item}"));
    }
    let (nth, day) = item.split_at(item.len() - 2);
    let Some(day) = Weekday::from_code(day) else {
        return unsupported(format!("BYDAY={item}"));
    };
    let nth = match nth {
        "" => None,
        nth => Some(number::<i8>("BYDAY", nth)?),
    };
    Ok(ByDay { nth, day })
}

/// The days of one month the rule names, from the 1st up; `first_day` is the one it gives when
/// it names none.
fn month_days(rule: &Rule, year: i32, month: u8, first_day: u8) -> Vec<u8> {
    let days = Date::days_in_month(year, month);
    let first_weekday = Date { year, month, day: 1 }.weekday();
    let mut by_month_day = [false; 32];
    for day in &rule.by_month_day {
        let day = if *day > 0 {
            i32::from(*day)
        } else {
            i32::from(days) + 1 + i32::from(*day)
        };
        if (1..=i32::from(days)).contains(&day) {
            by_month_day[day as usize] = true;
        }
    }
    let mut by_day = [false; 32];
    for by in &rule.by_day {
        // the first of that weekday in the month, then every seventh day
        let first = 1 + by.day.since(first_weekday) as i32;
        let last = first + (i32::from(days) - first) / 7 * 7;
        match by.nth {
            None => (first..=i32::from(days))
                .step_by(7)
                .for_each(|day| by_day[day as usize] = true),
            Some(nth) => {
                let day = if nth > 0 {
                    first + 7 * (i32::from(nth) - 1)
                } else {
                    last + 7 * (i32::from(nth) + 1)
                };
                if (1..=i32::from(days)).contains(&day) {
                    by_day[day as usize] = true;
                }
            }
        }
    }
    (1..=days)
        .filter(|day| {
            let day = usize::from(*day);
            match (rule.by_month_day.is_empty(), rule.by_day.is_empty()) {
                (true, true) => day == usize::from(first_day),
                (false, true) => by_month_day[day],
                (true, false) => by_day[day],
                (false, false) => by_month_day[day] && by_day[day],
            }
        })
        .collect()
}

impl Rule {
    /// The first day of the week `date` is in.
    fn week_of(&self, date: Date) -> Date {
        date.add_days(-date.weekday().since(self.week_start))
    }

    /// The days of the period `index` (counted in repetitions of the interval, 0 being the one
    /// the event starts in), earliest first. Days before `first` are in it when the period
    /// began before the event did.
    fn period_dates(&self, first: Date, index: i64) -> Vec<Date> {
        let step = index * i64::from(self.interval);
        match self.freq {
            Freq::Daily => vec![first.add_days(step)],
            Freq::Weekly => {
                let week = self.week_of(first).add_days(7 * step);
                let mut offsets: Vec<i64> = if self.by_day.is_empty() {
                    vec![first.weekday().since(self.week_start)]
                } else {
                    self.by_day
                        .iter()
                        .map(|by| by.day.since(self.week_start))
                        .collect()
                };
                offsets.sort_unstable();
                offsets.dedup();
                offsets.into_iter().map(|offset| week.add_days(offset)).collect()
            }
            Freq::Monthly => {
                let (year, month) = shift_month(first.year, first.month, step);
                (month_days(self, year, month, first.day).into_iter())
                    .map(|day| Date { year, month, day })
                    .collect()
            }
            Freq::Yearly => {
                let year = first.year + step as i32;
                let mut months = if self.by_month.is_empty() {
                    vec![first.month]
                } else {
                    self.by_month.clone()
                };
                months.sort_unstable();
                months.dedup();
                (months.into_iter())
                    .flat_map(|month| {
                        (month_days(self, year, month, first.day).into_iter()).map(move |day| Date {
                            year,
                            month,
                            day,
                        })
                    })
                    .collect()
            }
        }
    }

    /// Where the period `index` begins.
    fn period_start(&self, first: Date, index: i64) -> Date {
        let step = index * i64::from(self.interval);
        match self.freq {
            Freq::Daily => first.add_days(step),
            Freq::Weekly => self.week_of(first).add_days(7 * step),
            Freq::Monthly => {
                let (year, month) = shift_month(first.year, first.month, step);
                Date { year, month, day: 1 }
            }
            Freq::Yearly => Date {
                year: first.year + step as i32,
                month: 1,
                day: 1,
            },
        }
    }

    /// The index of the period `date` is in, rounded down to the interval; 0 when `date` is not
    /// after `first`.
    fn period_of(&self, first: Date, date: Date) -> i64 {
        let units = match self.freq {
            Freq::Daily => date.days() - first.days(),
            Freq::Weekly => (self.week_of(date).days() - self.week_of(first).days()).div_euclid(7),
            Freq::Monthly => {
                (i64::from(date.year) * 12 + i64::from(date.month))
                    - (i64::from(first.year) * 12 + i64::from(first.month))
            }
            Freq::Yearly => i64::from(date.year - first.year),
        };
        units.max(0) / i64::from(self.interval)
    }

    /// The days of the occurrences that fall in `from` up to, not including, `to`, earliest
    /// first, for an event that starts on `first` at `time_of_day` (seconds from midnight).
    /// `limit` is the last reading allowed (`UNTIL`, put in the event's zone), compared with the
    /// day and the time of day of each. `first` is always in, when it is in range.
    pub fn dates(
        &self,
        first: Date,
        time_of_day: u32,
        limit: Option<Civil>,
        from: Date,
        to: Date,
    ) -> Vec<Date> {
        let mut out = Vec::new();
        if first >= from && first < to {
            out.push(first);
        }
        let count = self.count.map(u64::from);
        if first >= to || count == Some(1) {
            return out;
        }
        // the first one counts; with no COUNT to keep, the periods before `from` are skipped
        let mut counted: u64 = 1;
        let mut index = if count.is_some() {
            0
        } else {
            self.period_of(first, from).saturating_sub(1)
        };
        while self.period_start(first, index) < to {
            for date in self.period_dates(first, index) {
                if date <= first {
                    continue;
                }
                if limit.is_some_and(|limit| Civil::at(date, time_of_day) > limit) {
                    return out;
                }
                counted += 1;
                if count.is_some_and(|count| counted > count) || date >= to {
                    return out;
                }
                if date >= from {
                    out.push(date);
                }
            }
            index += 1;
        }
        out
    }
}
