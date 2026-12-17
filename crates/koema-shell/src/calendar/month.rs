//! The month of the Painel: six weeks of seven days, always, so the Painel never changes height
//! from one month to the next, and how the keyboard moves from day to day.

use crate::events::time::{Date, Weekday, shift_month};

/// One day of the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub date: Date,
    /// Of the month shown, and not one of the neighbours that fill the first and last weeks.
    pub in_month: bool,
    pub today: bool,
    pub selected: bool,
    /// Has an event. Known only for the month shown: a neighbour's days are never marked.
    pub marked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Month {
    pub year: i32,
    pub month: u8,
    /// The names of the columns, in order: the week starts at the first.
    pub heads: [Weekday; 7],
    pub weeks: [[Cell; 7]; 6],
}

/// The month `month` of `year`, the week starting on `week_start`. `marked` are the days (1 up)
/// of this month with an event ([`crate::events::store::Store::days_with_events`]).
pub fn month(year: i32, month: u8, week_start: Weekday, today: Date, selected: Date, marked: &[u8]) -> Month {
    let first = Date { year, month, day: 1 };
    let lead = first.weekday().since(week_start);
    let start = first.add_days(-lead);
    let heads = std::array::from_fn(|column| Weekday::ALL[(week_start.index() as usize + column) % 7]);
    let weeks = std::array::from_fn(|week| {
        std::array::from_fn(|column| {
            let date = start.add_days((week * 7 + column) as i64);
            let in_month = date.year == year && date.month == month;
            Cell {
                date,
                in_month,
                today: date == today,
                selected: date == selected,
                marked: in_month && marked.contains(&date.day),
            }
        })
    });
    Month {
        year,
        month,
        heads,
        weeks,
    }
}

/// The month `by` months from `month` of `year`; `None` past the calendar (years 1 to 9999).
pub fn shifted(year: i32, month: u8, by: i64) -> Option<(i32, u8)> {
    let (year, month) = shift_month(year, month, by);
    Date::new(year, month, 1).map(|_| (year, month))
}

/// A key that moves the chosen day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// The day before.
    Left,
    /// The day after.
    Right,
    /// The same day of the week before.
    Up,
    /// The same day of the week after.
    Down,
    /// The month before, on the same day, or its last.
    PageUp,
    /// The month after.
    PageDown,
    /// Today.
    Home,
}

/// The day `key` moves `date` to; the same day at the edge of the calendar.
pub fn moved(date: Date, key: Key, today: Date) -> Date {
    let by_days = |days: i64| {
        let moved = date.add_days(days);
        Date::new(moved.year, moved.month, moved.day).unwrap_or(date)
    };
    let by_months = |months: i64| match shifted(date.year, date.month, months) {
        Some((year, month)) => {
            Date::new(year, month, date.day.min(Date::days_in_month(year, month))).unwrap_or(date)
        }
        None => date,
    };
    match key {
        Key::Left => by_days(-1),
        Key::Right => by_days(1),
        Key::Up => by_days(-7),
        Key::Down => by_days(7),
        Key::PageUp => by_months(-1),
        Key::PageDown => by_months(1),
        Key::Home => today,
    }
}
