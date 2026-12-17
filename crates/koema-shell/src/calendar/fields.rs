//! The date and the time the editor's fields take and show: typed in the order and the clock of
//! the session's language, read forgivingly ("9", "930", "3 pm", "1/2/26").

use gettextrs::gettext;
use koema_config::shell::Clock;

use super::words::{clock_time, numeric_date};
use crate::events::time::{Civil, Date};

/// A day as the field shows it, "13/12/2026".
pub fn date_text(date: Date) -> String {
    numeric_date(date)
}

/// A time as the field shows it, in the format of the clock of the Barra de Tarefas: "09:30",
/// or "9:30 AM".
pub fn time_text(hour: u8, minute: u8, clock: Clock) -> String {
    let civil = Civil::new(
        Date {
            year: 2000,
            month: 1,
            day: 1,
        },
        hour,
        minute,
        0,
    )
    .expect("an hour and a minute that are one");
    clock_time(civil, clock)
}

/// What the order of the numbers in the language's date is, from the format that writes it: the
/// positions of the day, the month and the year.
fn order() -> [char; 3] {
    let format = gettext("%d/%m/%Y");
    let mut found: Vec<(usize, char)> = ['d', 'm', 'Y']
        .into_iter()
        .filter_map(|part| format.find(&format!("%{part}")).map(|at| (at, part)))
        .collect();
    if found.len() != 3 {
        return ['d', 'm', 'Y'];
    }
    found.sort();
    [found[0].1, found[1].1, found[2].1]
}

/// The day a person typed: three numbers in the order of the language's date, apart by anything
/// that is not a digit; a year of two digits is this century's.
pub fn parse_date(text: &str) -> Option<Date> {
    parse_date_in(text, order())
}

/// [`parse_date`] for numbers in `order`, each `'d'`, `'m'` or `'Y'`.
pub fn parse_date_in(text: &str, order: [char; 3]) -> Option<Date> {
    let numbers: Vec<&str> = text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .collect();
    let [first, second, third] = numbers[..] else {
        return None;
    };
    let (mut day, mut month, mut year) = (None, None, None);
    for (part, number) in order.into_iter().zip([first, second, third]) {
        let value: i32 = number.parse().ok()?;
        match part {
            'd' => day = Some(value),
            'm' => month = Some(value),
            _ => year = Some(if number.len() <= 2 { 2000 + value } else { value }),
        }
    }
    Date::new(year?, u8::try_from(month?).ok()?, u8::try_from(day?).ok()?)
}

/// The time a person typed, as hour and minute: "9", "09:30", "930", "9h30", "3 pm", "3:30 PM".
/// A 12-hour reading needs its AM or PM; without one it is the 24-hour clock's.
pub fn parse_time(text: &str) -> Option<(u8, u8)> {
    let lower = text.trim().to_lowercase();
    let (am, pm) = (gettext("AM").to_lowercase(), gettext("PM").to_lowercase());
    let strip = |lower: &str, marks: [&str; 2]| {
        marks
            .into_iter()
            .find_map(|mark| lower.strip_suffix(mark).map(|rest| rest.trim_end().to_owned()))
    };
    let (digits, pm) = if let Some(rest) = strip(&lower, [&am, "am"]) {
        (rest, Some(false))
    } else if let Some(rest) = strip(&lower, [&pm, "pm"]) {
        (rest, Some(true))
    } else {
        (lower, None)
    };
    let numbers: Vec<&str> = digits.split(|c: char| !c.is_ascii_digit()).collect();
    let (hour, minute): (i32, i32) = match numbers[..] {
        [one] if !one.is_empty() && one.len() <= 2 => (one.parse().ok()?, 0),
        [one] if one.len() == 3 || one.len() == 4 => {
            let (hour, minute) = one.split_at(one.len() - 2);
            (hour.parse().ok()?, minute.parse().ok()?)
        }
        [hour, minute] if !hour.is_empty() && (minute.is_empty() || minute.len() == 2) => {
            (hour.parse().ok()?, minute.parse().unwrap_or(0))
        }
        _ => return None,
    };
    let hour = match pm {
        Some(afternoon) => {
            if !(1..=12).contains(&hour) {
                return None;
            }
            hour % 12 + if afternoon { 12 } else { 0 }
        }
        None => hour,
    };
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some((hour as u8, minute as u8))
}
