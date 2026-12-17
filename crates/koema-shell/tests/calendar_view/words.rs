//! The names of days and months, the first day of the week, and what a screen reader says of a day.

use koema_config::shell::Clock;
use koema_shell::{
    calendar::words::{
        clock_time, day_name, long_date, month_name, month_title, short_date, week_start, week_start_of,
        weekday_short,
    },
    events::time::{Civil, Weekday},
};

use crate::date;

#[test]
fn the_translation_says_which_day_a_week_starts_on() {
    assert_eq!(week_start_of("calendar:week_start:0"), Weekday::Sunday);
    assert_eq!(week_start_of("calendar:week_start:1"), Weekday::Monday);
    assert_eq!(week_start_of("calendar:week_start:6"), Weekday::Saturday);
    // a text that says nothing is the source language's, Sunday
    assert_eq!(week_start_of("calendar:week_start:9"), Weekday::Sunday);
    assert_eq!(week_start_of("anything"), Weekday::Sunday);
    assert_eq!(week_start_of(""), Weekday::Sunday);
    // and the source text, with no translation installed, says Sunday
    assert_eq!(week_start(), Weekday::Sunday);
}

#[test]
fn the_names_of_the_columns_follow_the_weekdays() {
    // the C locale's names: the session's are GLib's
    assert_eq!(weekday_short(Weekday::Monday), "Mon");
    assert_eq!(weekday_short(Weekday::Sunday), "Sun");
    assert_eq!(weekday_short(Weekday::Saturday), "Sat");
}

#[test]
fn the_month_and_the_day_are_written_in_full() {
    assert_eq!(month_name(2026, 12), "December");
    assert_eq!(month_title(2026, 12), "December de 2026");
    assert_eq!(long_date(date(2026, 12, 13)), "Sunday, 13 de December de 2026");
    assert_eq!(long_date(date(2026, 12, 3)), "Thursday, 3 de December de 2026");
    assert_eq!(short_date(date(2026, 12, 3)), "Thu, 3 Dec");
}

#[test]
fn the_time_follows_the_clock_of_the_barra_de_tarefas() {
    let at = |hour, minute| Civil::new(date(2026, 12, 13), hour, minute, 0).unwrap();
    assert_eq!(clock_time(at(15, 5), Clock::Hours24), "15:05");
    assert_eq!(clock_time(at(15, 5), Clock::Hours24Date), "15:05");
    assert_eq!(clock_time(at(15, 5), Clock::Hours12), "3:05 PM");
    assert_eq!(clock_time(at(0, 30), Clock::Hours12Date), "12:30 AM");
}

#[test]
fn a_screen_reader_hears_the_date_that_it_is_today_and_how_many_events() {
    let day = date(2026, 12, 13);
    assert_eq!(day_name(day, 0, false), "Sunday, 13 de December de 2026");
    assert_eq!(
        day_name(day, 1, false),
        "Sunday, 13 de December de 2026, 1 evento"
    );
    assert_eq!(
        day_name(day, 3, false),
        "Sunday, 13 de December de 2026, 3 eventos"
    );
    assert_eq!(
        day_name(day, 2, true),
        "Sunday, 13 de December de 2026, hoje, 2 eventos"
    );
    assert_eq!(day_name(day, 0, true), "Sunday, 13 de December de 2026, hoje");
}
