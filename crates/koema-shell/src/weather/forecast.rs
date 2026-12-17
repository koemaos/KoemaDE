//! The forecast: the one question asked of the service, and what its answer says.
//!
//! One call for each update, with fourteen variables, two days and twenty-four hours. The
//! service counts a request with more than ten variables as several calls (this one is 1.4 of
//! the 600 a minute, 5000 an hour and 10000 a day it allows from one address):
//!
//! - now ([`CURRENT`]): the temperature, how it feels, the humidity, the wind, the WMO weather
//!   code, and whether it is day (for the night icon);
//! - each day ([`DAILY`]): the weather code, the highest and the lowest temperature and the
//!   highest chance of rain, for today and tomorrow ([`DAYS_ASKED`]);
//! - each of the next 24 hours ([`HOURLY`]): the temperature, the weather code, the chance of rain
//!   and whether it is day (for the night icon), from the hour of now (`forecast_hours`).
//!
//! The numbers are asked in °C and km/h whatever the person reads (see [`super::units`]), and in
//! the zone of the city (`timezone=auto`), so the days and the hours are the city's.
//!
//! The answer is read leniently where a missing piece shows less and strictly where it would
//! show something wrong: a missing, null or absurd humidity, wind, chance of rain, code or
//! temperature of a day or an hour is only not shown, and a day or an hour with no date or time
//! it can be put in order by is left out; without the temperature of now, or if the answer is
//! not what the service sends, it is an error and nothing of it is kept.

use std::ops::RangeInclusive;

use gettextrs::gettext;
use glib::DateTime;
use serde::{Deserialize, Serialize};

use super::{condition::Condition, place::Place};

/// The variables asked for "now".
pub const CURRENT: [&str; 6] = [
    "temperature_2m",
    "apparent_temperature",
    "relative_humidity_2m",
    "wind_speed_10m",
    "weather_code",
    "is_day",
];

/// The variables asked for each day.
pub const DAILY: [&str; 4] = [
    "weather_code",
    "temperature_2m_max",
    "temperature_2m_min",
    "precipitation_probability_max",
];

/// The variables asked for each hour.
pub const HOURLY: [&str; 4] = [
    "temperature_2m",
    "weather_code",
    "precipitation_probability",
    "is_day",
];

/// How many days are asked for, today included: the Painel shows now, today's highest and lowest
/// and the next 24 hours, and tomorrow is there for the hours that run past midnight late in the
/// day.
pub const DAYS_ASKED: usize = 2;

/// The most days that are kept of an answer, and of a cache written when more were asked for.
pub const DAYS: usize = 7;

/// How many hours are asked for, the one of now included, and the most that are kept.
pub const HOURS: usize = 24;

/// The address of the question for `place`, on the forecast address `base`.
pub fn url(base: &str, place: Place) -> String {
    format!(
        "{base}?latitude={}&longitude={}&current={}&daily={}&hourly={}&timezone=auto\
         &forecast_days={DAYS_ASKED}&forecast_hours={HOURS}",
        place.latitude_text(),
        place.longitude_text(),
        CURRENT.join(","),
        DAILY.join(","),
        HOURLY.join(",")
    )
}

/// How it is outside now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Now {
    /// When the service measured it, the city's local time as it writes it: `2026-12-13T06:30`.
    pub time: String,
    /// The WMO weather code; none when the service gave none.
    pub code: Option<u16>,
    /// Whether it is night in the city.
    pub night: bool,
    /// In °C.
    pub temperature: f64,
    /// In °C.
    pub feels_like: Option<f64>,
    /// 0 to 100.
    pub humidity: Option<u8>,
    /// In km/h.
    pub wind: Option<f64>,
}

impl Now {
    pub fn condition(&self) -> Condition {
        Condition::from_code(self.code)
    }

    pub fn icon(&self) -> &'static str {
        self.condition().icon(self.night)
    }
}

/// One day of the forecast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Day {
    /// The city's date, `2026-12-13`.
    pub date: String,
    pub code: Option<u16>,
    /// The highest temperature, in °C.
    pub max: Option<f64>,
    /// The lowest temperature, in °C.
    pub min: Option<f64>,
    /// The highest chance of rain of the day, 0 to 100.
    pub rain_chance: Option<u8>,
}

impl Day {
    pub fn condition(&self) -> Condition {
        Condition::from_code(self.code)
    }

    /// A day's icon is always the one for the day.
    pub fn icon(&self) -> &'static str {
        self.condition().icon(false)
    }
}

/// One hour of the forecast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    /// The city's local time as the service writes it: `2026-12-13T06:00`.
    pub time: String,
    pub code: Option<u16>,
    /// Whether it is night in the city at that hour.
    pub night: bool,
    /// In °C.
    pub temperature: Option<f64>,
    /// 0 to 100.
    pub rain_chance: Option<u8>,
}

impl Hour {
    pub fn condition(&self) -> Condition {
        Condition::from_code(self.code)
    }

    pub fn icon(&self) -> &'static str {
        self.condition().icon(self.night)
    }
}

/// What the service said, as far as it is kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    /// How far the city's clock is east of UTC, in seconds; none when the answer did not say,
    /// and then the days and the hours are all shown as they came.
    pub utc_offset_seconds: Option<i32>,
    pub now: Now,
    /// Today first, the days after it in order, up to [`DAYS`].
    pub days: Vec<Day>,
    /// The hour of now first, the hours after it in order, up to [`HOURS`]. None in an answer
    /// that came without them, and in a cache written before there were any.
    #[serde(default)]
    pub hours: Vec<Hour>,
}

/// Why an answer is not a forecast. For a log: the person is told [`super::Problem::BadResponse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// It is not JSON of the shape the service sends.
    Shape(String),
    /// The service says it did not understand the question, in these words.
    Service(String),
    /// There is no temperature for now.
    NoTemperature,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Shape(why) => write!(f, "the forecast is not what the service sends: {why}"),
            ParseError::Service(reason) => write!(f, "the service refused the question: {reason}"),
            ParseError::NoTemperature => f.write_str("the forecast has no temperature for now"),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Deserialize)]
struct RawAnswer {
    error: Option<bool>,
    reason: Option<String>,
    utc_offset_seconds: Option<f64>,
    current: Option<RawNow>,
    daily: Option<RawDaily>,
    hourly: Option<RawHourly>,
}

#[derive(Deserialize)]
struct RawNow {
    time: Option<String>,
    temperature_2m: Option<f64>,
    apparent_temperature: Option<f64>,
    relative_humidity_2m: Option<f64>,
    wind_speed_10m: Option<f64>,
    weather_code: Option<f64>,
    is_day: Option<f64>,
}

#[derive(Deserialize, Default)]
struct RawDaily {
    #[serde(default)]
    time: Vec<Option<String>>,
    #[serde(default)]
    weather_code: Vec<Option<f64>>,
    #[serde(default)]
    temperature_2m_max: Vec<Option<f64>>,
    #[serde(default)]
    temperature_2m_min: Vec<Option<f64>>,
    #[serde(default)]
    precipitation_probability_max: Vec<Option<f64>>,
}

#[derive(Deserialize, Default)]
struct RawHourly {
    #[serde(default)]
    time: Vec<Option<String>>,
    #[serde(default)]
    temperature_2m: Vec<Option<f64>>,
    #[serde(default)]
    weather_code: Vec<Option<f64>>,
    #[serde(default)]
    precipitation_probability: Vec<Option<f64>>,
    #[serde(default)]
    is_day: Vec<Option<f64>>,
}

/// The temperatures the Earth has, with room: anything beyond is an error of the service.
const TEMPERATURE: RangeInclusive<f64> = -100.0..=70.0;
/// How it feels can be further than the air.
const FEELS_LIKE: RangeInclusive<f64> = -150.0..=100.0;
const WIND: RangeInclusive<f64> = 0.0..=500.0;
const PERCENT: RangeInclusive<f64> = 0.0..=100.0;
/// No city's clock is more than 14 hours from UTC.
const OFFSET: RangeInclusive<f64> = -14.0 * 3600.0..=14.0 * 3600.0;

fn within(value: Option<f64>, range: RangeInclusive<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite() && range.contains(value))
}

fn percent(value: Option<f64>) -> Option<u8> {
    within(value, PERCENT).map(|value| value.round() as u8)
}

/// A WMO code: a whole number from 0 to 99.
fn code(value: Option<f64>) -> Option<u16> {
    within(value, 0.0..=99.0)
        .filter(|value| value.fract() == 0.0)
        .map(|value| value as u16)
}

/// `year-month-day` as the service writes a day, with a month and a day that exist (the day of a
/// month is not checked further than 31: a date that does not exist is not one a day can follow).
fn date_parts(date: &str) -> Option<(i32, i32, i32)> {
    let mut parts = date.splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let all_digits =
        |text: &str, length: usize| text.len() == length && text.bytes().all(|b| b.is_ascii_digit());
    (all_digits(year, 4) && all_digits(month, 2) && all_digits(day, 2)).then_some(())?;
    let (year, month, day) = (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    ((1..=12).contains(&month) && (1..=31).contains(&day) && year >= 1).then_some((year, month, day))
}

/// `2026-12-13T06:00` as the service writes the hour of a city: a date that exists, an hour from
/// 00 to 23 and a minute from 00 to 59.
fn time_is_valid(time: &str) -> bool {
    let (Some(date), Some(clock)) = (time.get(..10), time.get(11..)) else {
        return false;
    };
    let in_range = |text: &str, to: u32| {
        text.bytes().all(|b| b.is_ascii_digit()) && text.parse::<u32>().is_ok_and(|number| number <= to)
    };
    time.as_bytes().get(10) == Some(&b'T')
        && date_parts(date).is_some()
        && clock.len() == 5
        && clock.as_bytes()[2] == b':'
        && in_range(&clock[..2], 23)
        && in_range(&clock[3..], 59)
}

impl Forecast {
    /// The forecast the service's answer `bytes` say.
    pub fn parse(bytes: &[u8]) -> Result<Forecast, ParseError> {
        let raw: RawAnswer =
            serde_json::from_slice(bytes).map_err(|error| ParseError::Shape(error.to_string()))?;
        if raw.error == Some(true) {
            return Err(ParseError::Service(raw.reason.unwrap_or_default()));
        }
        let current = raw
            .current
            .ok_or_else(|| ParseError::Shape("no current conditions".to_owned()))?;
        let temperature = within(current.temperature_2m, TEMPERATURE).ok_or(ParseError::NoTemperature)?;
        let now = Now {
            time: current.time.unwrap_or_default(),
            code: code(current.weather_code),
            // a missing is_day is day: the icon of the day is the usual one
            night: current.is_day == Some(0.0),
            temperature,
            feels_like: within(current.apparent_temperature, FEELS_LIKE),
            humidity: percent(current.relative_humidity_2m),
            wind: within(current.wind_speed_10m, WIND),
        };
        let daily = raw.daily.unwrap_or_default();
        let at = |values: &[Option<f64>], index: usize| values.get(index).copied().flatten();
        let mut days: Vec<Day> = Vec::new();
        for (index, date) in daily.time.iter().enumerate() {
            let Some(date) = date.as_deref().filter(|date| date_parts(date).is_some()) else {
                continue;
            };
            // the days come in order, once each
            if days.last().is_some_and(|last| last.date.as_str() >= date) {
                continue;
            }
            days.push(Day {
                date: date.to_owned(),
                code: code(at(&daily.weather_code, index)),
                max: within(at(&daily.temperature_2m_max, index), TEMPERATURE),
                min: within(at(&daily.temperature_2m_min, index), TEMPERATURE),
                rain_chance: percent(at(&daily.precipitation_probability_max, index)),
            });
            if days.len() == DAYS {
                break;
            }
        }
        // the hour of now first, whichever hours the service sent: asked for with `forecast_hours`
        // they begin there, and if it did not understand, they begin at midnight
        let this_hour = time_is_valid(&now.time).then(|| format!("{}:00", &now.time[..13]));
        let hourly = raw.hourly.unwrap_or_default();
        let mut hours: Vec<Hour> = Vec::new();
        for (index, time) in hourly.time.iter().enumerate() {
            let Some(time) = time.as_deref().filter(|time| time_is_valid(time)) else {
                continue;
            };
            if this_hour.as_deref().is_some_and(|this| time < this)
                || hours.last().is_some_and(|last| last.time.as_str() >= time)
            {
                continue;
            }
            hours.push(Hour {
                time: time.to_owned(),
                code: code(at(&hourly.weather_code, index)),
                // a missing is_day is day, as for now
                night: at(&hourly.is_day, index) == Some(0.0),
                temperature: within(at(&hourly.temperature_2m, index), TEMPERATURE),
                rain_chance: percent(at(&hourly.precipitation_probability, index)),
            });
            if hours.len() == HOURS {
                break;
            }
        }
        Ok(Forecast {
            utc_offset_seconds: within(raw.utc_offset_seconds, OFFSET).map(|seconds| seconds as i32),
            now,
            days,
            hours,
        })
    }

    /// Whether it is what [`Forecast::parse`] makes: for a forecast read from a file that could
    /// have been written by anything.
    pub fn is_sane(&self) -> bool {
        let dates: Vec<&str> = self.days.iter().map(|day| day.date.as_str()).collect();
        within(Some(self.now.temperature), TEMPERATURE).is_some()
            && self.days.len() <= DAYS
            && dates.iter().all(|date| date_parts(date).is_some())
            && dates.windows(2).all(|pair| pair[0] < pair[1])
            && self.hours.len() <= HOURS
            && self.hours.iter().all(|hour| {
                time_is_valid(&hour.time) && hour.temperature.is_none_or(|t| TEMPERATURE.contains(&t))
            })
            && self.hours.windows(2).all(|pair| pair[0].time < pair[1].time)
            && self
                .utc_offset_seconds
                .is_none_or(|offset| OFFSET.contains(&f64::from(offset)))
    }

    /// The city's date at the instant `now_unix` (seconds since 1970 UTC), as `2026-12-13`; none
    /// when the answer did not say how far the city's clock is from UTC.
    pub fn today(&self, now_unix: i64) -> Option<String> {
        let local = now_unix.checked_add(i64::from(self.utc_offset_seconds?))?;
        let date = DateTime::from_unix_utc(local).ok()?;
        date.format("%Y-%m-%d").ok().map(String::from)
    }

    /// The days from the city's today on: a forecast kept since yesterday has no yesterday in it.
    /// All of them when the city's date is not known.
    pub fn upcoming(&self, now_unix: i64) -> &[Day] {
        match self.today(now_unix) {
            Some(today) => {
                let first = self.days.partition_point(|day| day.date < today);
                &self.days[first..]
            }
            None => &self.days,
        }
    }

    /// The city's hour at the instant `now_unix` (seconds since 1970 UTC), as `2026-12-13T06:00`;
    /// none when the answer did not say how far the city's clock is from UTC.
    fn this_hour(&self, now_unix: i64) -> Option<String> {
        let local = now_unix.checked_add(i64::from(self.utc_offset_seconds?))?;
        let time = DateTime::from_unix_utc(local).ok()?;
        time.format("%Y-%m-%dT%H:00").ok().map(String::from)
    }

    /// The hours from the city's this hour on: a forecast kept since the morning has no morning
    /// in it. All of them when the city's time is not known.
    pub fn upcoming_hours(&self, now_unix: i64) -> &[Hour] {
        match self.this_hour(now_unix) {
            Some(this) => {
                let first = self.hours.partition_point(|hour| hour.time < this);
                &self.hours[first..]
            }
            None => &self.hours,
        }
    }

    /// "Agora" for the hour the city is in, otherwise the hour as `14:00`.
    pub fn hour_label(&self, hour: &Hour, now_unix: i64) -> String {
        match self.this_hour(now_unix) {
            Some(this) if this == hour.time => gettext("Agora"),
            _ => hour.time.get(11..16).unwrap_or(&hour.time).to_owned(),
        }
    }

    /// "Hoje", "Amanhã" or the day of the week, abbreviated in the session's language.
    pub fn day_label(&self, day: &Day, now_unix: i64) -> String {
        let Some((year, month, date)) = date_parts(&day.date) else {
            return day.date.clone();
        };
        let Ok(start) = DateTime::from_utc(year, month, date, 0, 0, 0.0) else {
            return day.date.clone();
        };
        if let Some(today) = self.today(now_unix)
            && let Some((y, m, d)) = date_parts(&today)
            && let Ok(today) = DateTime::from_utc(y, m, d, 0, 0, 0.0)
        {
            match start.difference(&today).as_seconds() / 86_400 {
                0 => return gettext("Hoje"),
                1 => return gettext("Amanhã"),
                _ => {}
            }
        }
        start
            .format("%a")
            .map(String::from)
            .unwrap_or_else(|_| day.date.clone())
    }
}
