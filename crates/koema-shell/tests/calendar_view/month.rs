//! The month: six weeks of seven days, the first day of the week the language says, and the keys.

use koema_shell::{
    calendar::month::{Key, Month, month, moved, shifted},
    events::time::Weekday,
};

use crate::date;

fn days(grid: &Month) -> Vec<(u8, bool)> {
    grid.weeks
        .iter()
        .flatten()
        .map(|cell| (cell.date.day, cell.in_month))
        .collect()
}

#[test]
fn it_is_always_six_weeks_that_start_on_the_day_the_language_says() {
    // 1 December 2026 is a Tuesday
    let sunday = month(
        2026,
        12,
        Weekday::Sunday,
        date(2026, 12, 13),
        date(2026, 12, 13),
        &[],
    );
    assert_eq!(sunday.weeks[0][0].date, date(2026, 11, 29));
    assert_eq!(sunday.weeks[0][2].date, date(2026, 12, 1));
    assert_eq!(sunday.heads[0], Weekday::Sunday);
    assert_eq!(sunday.heads[6], Weekday::Saturday);
    let monday = month(
        2026,
        12,
        Weekday::Monday,
        date(2026, 12, 13),
        date(2026, 12, 13),
        &[],
    );
    assert_eq!(monday.weeks[0][0].date, date(2026, 11, 30));
    assert_eq!(monday.weeks[0][1].date, date(2026, 12, 1));
    assert_eq!(monday.heads[0], Weekday::Monday);
    assert_eq!(monday.heads[6], Weekday::Sunday);
    assert_eq!(monday.weeks.len() * monday.weeks[0].len(), 42);
}

#[test]
fn a_month_of_28_to_31_days_has_just_its_own_days_marked_as_in_it() {
    for (year, number, length) in [
        (2026, 2, 28),
        (2024, 2, 29),
        (2026, 4, 30),
        (2026, 12, 31),
        (2026, 1, 31),
    ] {
        for start in [Weekday::Sunday, Weekday::Monday, Weekday::Saturday] {
            let grid = month(year, number, start, date(2026, 1, 1), date(2026, 1, 1), &[]);
            let own: Vec<u8> = days(&grid)
                .into_iter()
                .filter(|(_, in_month)| *in_month)
                .map(|(day, _)| day)
                .collect();
            assert_eq!(
                own,
                (1..=length).collect::<Vec<u8>>(),
                "{year}-{number} from {start:?}"
            );
        }
    }
}

#[test]
fn a_month_that_starts_on_the_first_day_of_the_week_has_no_days_of_the_one_before() {
    // 1 February 2026 is a Sunday
    let grid = month(
        2026,
        2,
        Weekday::Sunday,
        date(2026, 2, 10),
        date(2026, 2, 10),
        &[],
    );
    assert_eq!(grid.weeks[0][0].date, date(2026, 2, 1));
    assert!(grid.weeks[0][0].in_month);
    assert_eq!(grid.weeks[3][6].date, date(2026, 2, 28));
    assert_eq!(grid.weeks[4][0].date, date(2026, 3, 1));
    assert!(!grid.weeks[4][0].in_month);
}

#[test]
fn the_ends_of_a_year_show_the_days_of_the_neighbouring_one() {
    let december = month(
        2026,
        12,
        Weekday::Sunday,
        date(2026, 12, 13),
        date(2026, 12, 13),
        &[],
    );
    assert_eq!(december.weeks[5][6].date, date(2027, 1, 9));
    let january = month(
        2027,
        1,
        Weekday::Sunday,
        date(2026, 12, 13),
        date(2027, 1, 1),
        &[],
    );
    assert_eq!(january.weeks[0][0].date, date(2026, 12, 27));
    assert!(!january.weeks[0][0].in_month);
}

#[test]
fn today_the_chosen_day_and_the_marks_are_told_apart() {
    let grid = month(
        2026,
        12,
        Weekday::Sunday,
        date(2026, 12, 13),
        date(2026, 12, 20),
        &[3, 13, 31],
    );
    let cells: Vec<_> = grid.weeks.iter().flatten().collect();
    assert_eq!(cells.iter().filter(|cell| cell.today).count(), 1);
    assert_eq!(cells.iter().filter(|cell| cell.selected).count(), 1);
    assert_eq!(
        cells.iter().find(|cell| cell.today).unwrap().date,
        date(2026, 12, 13)
    );
    assert_eq!(
        cells.iter().find(|cell| cell.selected).unwrap().date,
        date(2026, 12, 20)
    );
    let marked: Vec<_> = cells
        .iter()
        .filter(|cell| cell.marked)
        .map(|cell| cell.date)
        .collect();
    assert_eq!(
        marked,
        [date(2026, 12, 3), date(2026, 12, 13), date(2026, 12, 31)]
    );
}

#[test]
fn a_neighbours_day_is_never_marked_though_its_number_is_in_the_list() {
    // 1 and 2 January are in the grid of December: only December's 1 and 2 are marked
    let grid = month(
        2026,
        12,
        Weekday::Sunday,
        date(2026, 12, 13),
        date(2026, 12, 13),
        &[1, 2],
    );
    let marked: Vec<_> = grid
        .weeks
        .iter()
        .flatten()
        .filter(|cell| cell.marked)
        .map(|cell| cell.date)
        .collect();
    assert_eq!(marked, [date(2026, 12, 1), date(2026, 12, 2)]);
    assert!(
        grid.weeks
            .iter()
            .flatten()
            .any(|cell| cell.date == date(2027, 1, 1))
    );
}

#[test]
fn the_chosen_day_may_be_in_a_neighbouring_month() {
    let grid = month(
        2026,
        12,
        Weekday::Sunday,
        date(2026, 12, 13),
        date(2026, 11, 30),
        &[],
    );
    let chosen = grid.weeks.iter().flatten().find(|cell| cell.selected).unwrap();
    assert!(!chosen.in_month);
}

#[test]
fn the_arrows_walk_the_days_across_months_and_years() {
    let today = date(2026, 12, 13);
    assert_eq!(moved(date(2026, 12, 31), Key::Right, today), date(2027, 1, 1));
    assert_eq!(moved(date(2027, 1, 1), Key::Left, today), date(2026, 12, 31));
    assert_eq!(moved(date(2026, 3, 1), Key::Left, today), date(2026, 2, 28));
    assert_eq!(moved(date(2026, 12, 13), Key::Down, today), date(2026, 12, 20));
    assert_eq!(moved(date(2026, 12, 3), Key::Up, today), date(2026, 11, 26));
}

#[test]
fn page_up_and_page_down_change_the_month_and_keep_the_day_when_they_can() {
    let today = date(2026, 12, 13);
    assert_eq!(moved(date(2026, 12, 15), Key::PageDown, today), date(2027, 1, 15));
    assert_eq!(moved(date(2027, 1, 15), Key::PageUp, today), date(2026, 12, 15));
    // the shorter month's last day
    assert_eq!(moved(date(2026, 1, 31), Key::PageDown, today), date(2026, 2, 28));
    assert_eq!(moved(date(2024, 1, 31), Key::PageDown, today), date(2024, 2, 29));
    assert_eq!(moved(date(2026, 3, 31), Key::PageUp, today), date(2026, 2, 28));
}

#[test]
fn home_goes_back_to_today() {
    assert_eq!(
        moved(date(2030, 6, 1), Key::Home, date(2026, 12, 13)),
        date(2026, 12, 13)
    );
}

#[test]
fn the_calendar_has_edges_the_keys_do_not_cross() {
    let today = date(2026, 12, 13);
    assert_eq!(moved(date(1, 1, 1), Key::Left, today), date(1, 1, 1));
    assert_eq!(moved(date(1, 1, 5), Key::PageUp, today), date(1, 1, 5));
    assert_eq!(moved(date(9999, 12, 31), Key::Right, today), date(9999, 12, 31));
    assert_eq!(
        moved(date(9999, 12, 31), Key::PageDown, today),
        date(9999, 12, 31)
    );
    assert_eq!(shifted(2026, 12, 1), Some((2027, 1)));
    assert_eq!(shifted(2026, 1, -1), Some((2025, 12)));
    assert_eq!(shifted(1, 1, -1), None);
    assert_eq!(shifted(9999, 12, 1), None);
}
