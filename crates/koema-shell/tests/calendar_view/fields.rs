//! The date and the time a person types into the editor.

use koema_config::shell::Clock;
use koema_shell::calendar::fields::{date_text, parse_date, parse_date_in, parse_time, time_text};

use crate::date;

#[test]
fn a_date_is_read_in_the_order_of_the_language() {
    let day_first = ['d', 'm', 'Y'];
    assert_eq!(parse_date_in("13/12/2026", day_first), Some(date(2026, 12, 13)));
    assert_eq!(parse_date_in("3.1.2026", day_first), Some(date(2026, 1, 3)));
    assert_eq!(parse_date_in("03-01-2026", day_first), Some(date(2026, 1, 3)));
    assert_eq!(parse_date_in("13 12 2026", day_first), Some(date(2026, 12, 13)));
    let month_first = ['m', 'd', 'Y'];
    assert_eq!(parse_date_in("12/13/2026", month_first), Some(date(2026, 12, 13)));
    let year_first = ['Y', 'm', 'd'];
    assert_eq!(parse_date_in("2026-12-13", year_first), Some(date(2026, 12, 13)));
    // the source language's order, with no translation installed
    assert_eq!(parse_date("13/12/2026"), Some(date(2026, 12, 13)));
}

#[test]
fn a_year_of_two_digits_is_this_centurys() {
    assert_eq!(parse_date_in("1/2/26", ['d', 'm', 'Y']), Some(date(2026, 2, 1)));
}

#[test]
fn what_is_not_a_day_is_not_read() {
    for text in [
        "",
        "13/12",
        "31/02/2026",
        "0/1/2026",
        "1/13/2026",
        "a/b/c",
        "1/2/3/4",
        "32/1/2026",
        "1/1/10000",
    ] {
        assert_eq!(parse_date_in(text, ['d', 'm', 'Y']), None, "{text:?}");
    }
}

#[test]
fn a_day_is_shown_as_the_language_writes_it_and_read_back() {
    let day = date(2026, 12, 3);
    assert_eq!(date_text(day), "03/12/2026");
    assert_eq!(parse_date(&date_text(day)), Some(day));
}

#[test]
fn a_time_is_read_forgivingly() {
    for (text, wanted) in [
        ("9", (9, 0)),
        ("09", (9, 0)),
        ("9:30", (9, 30)),
        ("09:30", (9, 30)),
        ("930", (9, 30)),
        ("0930", (9, 30)),
        ("9h30", (9, 30)),
        ("15h", (15, 0)),
        ("15:45", (15, 45)),
        ("0:00", (0, 0)),
        ("23:59", (23, 59)),
        ("  7:05  ", (7, 5)),
    ] {
        assert_eq!(parse_time(text), Some(wanted), "{text:?}");
    }
}

#[test]
fn a_time_of_the_twelve_hour_clock_needs_its_am_or_pm() {
    for (text, wanted) in [
        ("3 pm", (15, 0)),
        ("3:30 PM", (15, 30)),
        ("3:30pm", (15, 30)),
        ("12 am", (0, 0)),
        ("12:30 AM", (0, 30)),
        ("12 pm", (12, 0)),
        ("11:59 pm", (23, 59)),
        ("9 am", (9, 0)),
    ] {
        assert_eq!(parse_time(text), Some(wanted), "{text:?}");
    }
    for text in ["13 pm", "0 am", "0:30 pm"] {
        assert_eq!(parse_time(text), None, "{text:?}");
    }
}

#[test]
fn what_is_not_a_time_is_not_read() {
    for text in ["", "24:00", "9:60", "abc", "1:2:3", "99", "12345", ":30"] {
        assert_eq!(parse_time(text), None, "{text:?}");
    }
}

#[test]
fn a_time_is_shown_in_the_format_of_the_clock_and_read_back() {
    assert_eq!(time_text(15, 5, Clock::Hours24), "15:05");
    assert_eq!(time_text(15, 5, Clock::Hours12), "3:05 PM");
    for clock in [Clock::Hours24, Clock::Hours12] {
        for (hour, minute) in [(0, 0), (9, 30), (12, 0), (15, 5), (23, 59)] {
            assert_eq!(
                parse_time(&time_text(hour, minute, clock)),
                Some((hour, minute)),
                "{clock:?}"
            );
        }
    }
}
