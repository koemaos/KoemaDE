//! The rule of a repetition: the examples of RFC 5545 (section 3.8.5.3) that are in the subset,
//! the edges of the calendar, and what is not done being said so.

use koema_shell::events::{
    rule::{Freq, Rule, Until},
    time::{Civil, Date},
};

use crate::{civil, date};

fn parse(text: &str) -> Rule {
    Rule::parse(text).unwrap_or_else(|why| panic!("{text}: {why:?}"))
}

fn show(dates: &[Date]) -> Vec<String> {
    dates
        .iter()
        .map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day))
        .collect()
}

/// The first `n` occurrences of a rule for an event on `first` at 09:00.
fn first(rule: &str, first: Date, n: usize) -> Vec<String> {
    let mut dates = parse(rule).dates(first, 9 * 3600, None, first, Date::new(2100, 1, 1).unwrap());
    dates.truncate(n);
    show(&dates)
}

/// Every occurrence of a rule with an end, up to the year 2100.
fn all(rule: &str, first_day: Date) -> Vec<String> {
    first(rule, first_day, usize::MAX)
}

/// The occurrences up to a last reading allowed, as the event layer gives it for `UNTIL`.
fn until(rule: &str, first: Date, limit: Civil) -> Vec<String> {
    show(&parse(rule).dates(
        first,
        9 * 3600,
        Some(limit),
        first,
        Date::new(2100, 1, 1).unwrap(),
    ))
}

#[test]
fn the_rfc_examples_for_days() {
    let tuesday = date(1997, 9, 2);
    assert_eq!(
        first("FREQ=DAILY;COUNT=10", tuesday, 99),
        [
            "1997-09-02",
            "1997-09-03",
            "1997-09-04",
            "1997-09-05",
            "1997-09-06",
            "1997-09-07",
            "1997-09-08",
            "1997-09-09",
            "1997-09-10",
            "1997-09-11"
        ]
    );
    assert_eq!(
        first("FREQ=DAILY;INTERVAL=2", tuesday, 4),
        ["1997-09-02", "1997-09-04", "1997-09-06", "1997-09-08"]
    );
    assert_eq!(
        all("FREQ=DAILY;INTERVAL=10;COUNT=5", tuesday),
        [
            "1997-09-02",
            "1997-09-12",
            "1997-09-22",
            "1997-10-02",
            "1997-10-12"
        ]
    );
    // until 24 December 00:00 UTC, the events being at 09:00 of New York: the 23rd is the last
    let found = until(
        "FREQ=DAILY;UNTIL=19971224T000000Z",
        tuesday,
        civil(1997, 12, 24, 0, 0),
    );
    assert_eq!(
        (found.len(), found[0].as_str(), found[112].as_str()),
        (113, "1997-09-02", "1997-12-23")
    );
}

#[test]
fn every_day_in_january_for_three_years() {
    // FREQ=YEARLY;UNTIL=20000131T140000Z;BYMONTH=1;BYDAY=SU,MO,TU,WE,TH,FR,SA
    let found = until(
        "FREQ=YEARLY;UNTIL=20000131T140000Z;BYMONTH=1;BYDAY=SU,MO,TU,WE,TH,FR,SA",
        date(1998, 1, 1),
        civil(2000, 1, 31, 9, 0),
    );
    assert_eq!(found.len(), 93);
    assert_eq!(
        (found[0].as_str(), found[30].as_str(), found[31].as_str()),
        ("1998-01-01", "1998-01-31", "1999-01-01")
    );
    assert_eq!(
        found[92], "2000-01-31",
        "the limit is inclusive: 14:00 UTC is 09:00 there"
    );
    // one minute before the limit the last day is out
    let found = until(
        "FREQ=YEARLY;BYMONTH=1;BYDAY=SU,MO,TU,WE,TH,FR,SA",
        date(1998, 1, 1),
        civil(2000, 1, 31, 8, 59),
    );
    assert_eq!(found.last().unwrap(), "2000-01-30");
}

#[test]
fn the_rfc_examples_for_weeks() {
    let tuesday = date(1997, 9, 2);
    assert_eq!(
        all("FREQ=WEEKLY;COUNT=10", tuesday),
        [
            "1997-09-02",
            "1997-09-09",
            "1997-09-16",
            "1997-09-23",
            "1997-09-30",
            "1997-10-07",
            "1997-10-14",
            "1997-10-21",
            "1997-10-28",
            "1997-11-04"
        ]
    );
    assert_eq!(
        first("FREQ=WEEKLY;INTERVAL=2", tuesday, 4),
        ["1997-09-02", "1997-09-16", "1997-09-30", "1997-10-14"]
    );
    // Tuesday and Thursday, for five weeks, by COUNT and by UNTIL
    let tuesdays_and_thursdays = [
        "1997-09-02",
        "1997-09-04",
        "1997-09-09",
        "1997-09-11",
        "1997-09-16",
        "1997-09-18",
        "1997-09-23",
        "1997-09-25",
        "1997-09-30",
        "1997-10-02",
    ];
    assert_eq!(
        all("FREQ=WEEKLY;COUNT=10;WKST=SU;BYDAY=TU,TH", tuesday),
        tuesdays_and_thursdays
    );
    assert_eq!(
        until(
            "FREQ=WEEKLY;UNTIL=19971007T000000Z;WKST=SU;BYDAY=TU,TH",
            tuesday,
            civil(1997, 10, 7, 0, 0)
        ),
        tuesdays_and_thursdays
    );
    // every other week on Monday, Wednesday and Friday until 24 December, from Monday 1 September
    let found = until(
        "FREQ=WEEKLY;INTERVAL=2;UNTIL=19971224T000000Z;WKST=SU;BYDAY=MO,WE,FR",
        date(1997, 9, 1),
        civil(1997, 12, 24, 0, 0),
    );
    assert_eq!(
        found,
        [
            "1997-09-01",
            "1997-09-03",
            "1997-09-05",
            "1997-09-15",
            "1997-09-17",
            "1997-09-19",
            "1997-09-29",
            "1997-10-01",
            "1997-10-03",
            "1997-10-13",
            "1997-10-15",
            "1997-10-17",
            "1997-10-27",
            "1997-10-29",
            "1997-10-31",
            "1997-11-10",
            "1997-11-12",
            "1997-11-14",
            "1997-11-24",
            "1997-11-26",
            "1997-11-28",
            "1997-12-08",
            "1997-12-10",
            "1997-12-12",
            "1997-12-22",
        ]
    );
    assert_eq!(
        all("FREQ=WEEKLY;INTERVAL=2;COUNT=8;WKST=SU;BYDAY=TU,TH", tuesday),
        [
            "1997-09-02",
            "1997-09-04",
            "1997-09-16",
            "1997-09-18",
            "1997-09-30",
            "1997-10-02",
            "1997-10-14",
            "1997-10-16"
        ]
    );
}

#[test]
fn the_start_of_the_week_changes_what_every_other_week_means() {
    let tuesday = date(1997, 8, 5);
    assert_eq!(
        all("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO", tuesday),
        ["1997-08-05", "1997-08-10", "1997-08-19", "1997-08-24"]
    );
    assert_eq!(
        all("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU", tuesday),
        ["1997-08-05", "1997-08-17", "1997-08-19", "1997-08-31"]
    );
    // and a Sunday start, in 2026, with a Monday
    assert_eq!(
        all(
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=SU,MO;WKST=MO;COUNT=4",
            date(2026, 12, 13)
        ),
        ["2026-12-13", "2026-12-21", "2026-12-27", "2027-01-04"]
    );
    assert_eq!(
        all(
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=SU,MO;WKST=SU;COUNT=4",
            date(2026, 12, 13)
        ),
        ["2026-12-13", "2026-12-14", "2026-12-27", "2026-12-28"]
    );
}

#[test]
fn the_rfc_examples_for_months() {
    assert_eq!(
        all("FREQ=MONTHLY;COUNT=10;BYDAY=1FR", date(1997, 9, 5)),
        [
            "1997-09-05",
            "1997-10-03",
            "1997-11-07",
            "1997-12-05",
            "1998-01-02",
            "1998-02-06",
            "1998-03-06",
            "1998-04-03",
            "1998-05-01",
            "1998-06-05"
        ]
    );
    assert_eq!(
        until(
            "FREQ=MONTHLY;UNTIL=19971224T000000Z;BYDAY=1FR",
            date(1997, 9, 5),
            civil(1997, 12, 24, 0, 0)
        ),
        ["1997-09-05", "1997-10-03", "1997-11-07", "1997-12-05"]
    );
    assert_eq!(
        all(
            "FREQ=MONTHLY;INTERVAL=2;COUNT=10;BYDAY=1SU,-1SU",
            date(1997, 9, 7)
        ),
        [
            "1997-09-07",
            "1997-09-28",
            "1997-11-02",
            "1997-11-30",
            "1998-01-04",
            "1998-01-25",
            "1998-03-01",
            "1998-03-29",
            "1998-05-03",
            "1998-05-31"
        ]
    );
    assert_eq!(
        all("FREQ=MONTHLY;COUNT=6;BYDAY=-2MO", date(1997, 9, 22)),
        [
            "1997-09-22",
            "1997-10-20",
            "1997-11-17",
            "1997-12-22",
            "1998-01-19",
            "1998-02-16"
        ]
    );
    assert_eq!(
        first("FREQ=MONTHLY;BYMONTHDAY=-3", date(1997, 9, 28), 6),
        [
            "1997-09-28",
            "1997-10-29",
            "1997-11-28",
            "1997-12-29",
            "1998-01-29",
            "1998-02-26"
        ]
    );
    assert_eq!(
        all("FREQ=MONTHLY;COUNT=10;BYMONTHDAY=2,15", date(1997, 9, 2)),
        [
            "1997-09-02",
            "1997-09-15",
            "1997-10-02",
            "1997-10-15",
            "1997-11-02",
            "1997-11-15",
            "1997-12-02",
            "1997-12-15",
            "1998-01-02",
            "1998-01-15"
        ]
    );
    assert_eq!(
        all("FREQ=MONTHLY;COUNT=10;BYMONTHDAY=1,-1", date(1997, 9, 30)),
        [
            "1997-09-30",
            "1997-10-01",
            "1997-10-31",
            "1997-11-01",
            "1997-11-30",
            "1997-12-01",
            "1997-12-31",
            "1998-01-01",
            "1998-01-31",
            "1998-02-01"
        ]
    );
    assert_eq!(
        all(
            "FREQ=MONTHLY;INTERVAL=18;COUNT=10;BYMONTHDAY=10,11,12,13,14,15",
            date(1997, 9, 10)
        ),
        [
            "1997-09-10",
            "1997-09-11",
            "1997-09-12",
            "1997-09-13",
            "1997-09-14",
            "1997-09-15",
            "1999-03-10",
            "1999-03-11",
            "1999-03-12",
            "1999-03-13"
        ]
    );
    assert_eq!(
        first("FREQ=MONTHLY;INTERVAL=2;BYDAY=TU", date(1997, 9, 2), 14),
        [
            "1997-09-02",
            "1997-09-09",
            "1997-09-16",
            "1997-09-23",
            "1997-09-30",
            "1997-11-04",
            "1997-11-11",
            "1997-11-18",
            "1997-11-25",
            "1998-01-06",
            "1998-01-13",
            "1998-01-20",
            "1998-01-27",
            "1998-03-03",
        ]
    );
    // the first Saturday that follows the first Sunday of the month
    assert_eq!(
        first(
            "FREQ=MONTHLY;BYDAY=SA;BYMONTHDAY=7,8,9,10,11,12,13",
            date(1997, 9, 13),
            10
        ),
        [
            "1997-09-13",
            "1997-10-11",
            "1997-11-08",
            "1997-12-13",
            "1998-01-10",
            "1998-02-07",
            "1998-03-07",
            "1998-04-11",
            "1998-05-09",
            "1998-06-13"
        ]
    );
    // a day a month lacks gives none that month
    assert_eq!(
        all("FREQ=MONTHLY;BYMONTHDAY=15,30;COUNT=5", date(2007, 1, 15)),
        [
            "2007-01-15",
            "2007-01-30",
            "2007-02-15",
            "2007-03-15",
            "2007-03-30"
        ]
    );
}

#[test]
fn the_rfc_examples_for_years() {
    assert_eq!(
        all("FREQ=YEARLY;COUNT=10;BYMONTH=6,7", date(1997, 6, 10)),
        [
            "1997-06-10",
            "1997-07-10",
            "1998-06-10",
            "1998-07-10",
            "1999-06-10",
            "1999-07-10",
            "2000-06-10",
            "2000-07-10",
            "2001-06-10",
            "2001-07-10"
        ]
    );
    // the first reading is the start, even for the months before it in its year
    assert_eq!(
        all("FREQ=YEARLY;INTERVAL=2;COUNT=10;BYMONTH=1,2,3", date(1997, 3, 10)),
        [
            "1997-03-10",
            "1999-01-10",
            "1999-02-10",
            "1999-03-10",
            "2001-01-10",
            "2001-02-10",
            "2001-03-10",
            "2003-01-10",
            "2003-02-10",
            "2003-03-10"
        ]
    );
    assert_eq!(
        first("FREQ=YEARLY;BYMONTH=3;BYDAY=TH", date(1997, 3, 13), 11),
        [
            "1997-03-13",
            "1997-03-20",
            "1997-03-27",
            "1998-03-05",
            "1998-03-12",
            "1998-03-19",
            "1998-03-26",
            "1999-03-04",
            "1999-03-11",
            "1999-03-18",
            "1999-03-25",
        ]
    );
    assert_eq!(
        first("FREQ=YEARLY;BYDAY=TH;BYMONTH=6,7,8", date(1997, 6, 5), 18),
        [
            "1997-06-05",
            "1997-06-12",
            "1997-06-19",
            "1997-06-26",
            "1997-07-03",
            "1997-07-10",
            "1997-07-17",
            "1997-07-24",
            "1997-07-31",
            "1997-08-07",
            "1997-08-14",
            "1997-08-21",
            "1997-08-28",
            "1998-06-04",
            "1998-06-11",
            "1998-06-18",
            "1998-06-25",
            "1998-07-02",
        ]
    );
    // the day of the election in the United States: every four years, the first Tuesday after a Monday of November
    assert_eq!(
        first(
            "FREQ=YEARLY;INTERVAL=4;BYMONTH=11;BYDAY=TU;BYMONTHDAY=2,3,4,5,6,7,8",
            date(1996, 11, 5),
            3
        ),
        ["1996-11-05", "2000-11-07", "2004-11-02"]
    );
    // Mother's Day: the second Sunday of May; and a plain yearly one, which keeps the day
    assert_eq!(
        first("FREQ=YEARLY;BYMONTH=5;BYDAY=2SU", date(2026, 5, 10), 4),
        ["2026-05-10", "2027-05-09", "2028-05-14", "2029-05-13"]
    );
    assert_eq!(
        first("FREQ=YEARLY", date(1990, 3, 14), 3),
        ["1990-03-14", "1991-03-14", "1992-03-14"]
    );
}

#[test]
fn friday_the_13th_with_the_start_that_is_not_one() {
    // the start (a Tuesday) is the first occurrence whatever the rule says; the file's own EXDATE
    // took it out in the RFC example, which the event layer does
    assert_eq!(
        first("FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13", date(1997, 9, 2), 6),
        [
            "1997-09-02",
            "1998-02-13",
            "1998-03-13",
            "1998-11-13",
            "1999-08-13",
            "2000-10-13"
        ]
    );
}

#[test]
fn a_day_a_month_lacks_is_skipped_and_the_29th_of_february_waits_for_a_leap_year() {
    assert_eq!(
        all("FREQ=MONTHLY;COUNT=6", date(2026, 1, 31)),
        [
            "2026-01-31",
            "2026-03-31",
            "2026-05-31",
            "2026-07-31",
            "2026-08-31",
            "2026-10-31"
        ]
    );
    assert_eq!(
        all("FREQ=MONTHLY;COUNT=3", date(2026, 1, 30)),
        ["2026-01-30", "2026-03-30", "2026-04-30"]
    );
    assert_eq!(
        all("FREQ=YEARLY;COUNT=3", date(2024, 2, 29)),
        ["2024-02-29", "2028-02-29", "2032-02-29"]
    );
    // 2100 is not a leap year
    assert_eq!(
        show(&parse("FREQ=YEARLY;COUNT=3").dates(
            date(2096, 2, 29),
            0,
            None,
            date(2096, 1, 1),
            date(2120, 1, 1)
        )),
        ["2096-02-29", "2104-02-29", "2108-02-29"]
    );
    // every year on the 29th of February by the month: only leap years
    assert_eq!(
        first("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=29", date(2024, 2, 29), 3),
        ["2024-02-29", "2028-02-29", "2032-02-29"]
    );
    // the last day of February of every year is the 28th or the 29th
    assert_eq!(
        first("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=-1", date(2027, 2, 28), 3),
        ["2027-02-28", "2028-02-29", "2029-02-28"]
    );
    // and the dates the rule skips still count for nothing: COUNT counts occurrences, not months
    assert_eq!(
        all("FREQ=MONTHLY;COUNT=2", date(2026, 1, 31)),
        ["2026-01-31", "2026-03-31"]
    );
}

#[test]
fn until_is_inclusive_by_day_and_by_the_time_of_day() {
    let daily = "FREQ=DAILY";
    // a day: all of that day, at any time
    assert_eq!(
        until(
            &format!("{daily};UNTIL=20261203"),
            date(2026, 12, 1),
            Civil::new(date(2026, 12, 3), 23, 59, 59).unwrap()
        ),
        ["2026-12-01", "2026-12-02", "2026-12-03"]
    );
    // an instant: the event at 09:00 is out on the day when the limit is a minute before
    assert_eq!(
        until(daily, date(2026, 12, 1), civil(2026, 12, 3, 9, 0))
            .last()
            .unwrap(),
        "2026-12-03"
    );
    assert_eq!(
        until(daily, date(2026, 12, 1), civil(2026, 12, 3, 8, 59))
            .last()
            .unwrap(),
        "2026-12-02"
    );
    // a limit before the start leaves the start, which is always the first
    assert_eq!(
        until(daily, date(2026, 12, 1), civil(2026, 11, 1, 0, 0)),
        ["2026-12-01"]
    );
}

#[test]
fn a_start_the_rule_would_not_give_is_the_first_occurrence_all_the_same() {
    // a Monday, for a rule of Tuesdays
    assert_eq!(
        all("FREQ=WEEKLY;BYDAY=TU;COUNT=3", date(2026, 12, 14)),
        ["2026-12-14", "2026-12-15", "2026-12-22"]
    );
    // the 5th, for a rule of the 10th
    assert_eq!(
        all("FREQ=MONTHLY;BYMONTHDAY=10;COUNT=3", date(2026, 12, 5)),
        ["2026-12-05", "2026-12-10", "2027-01-10"]
    );
    // COUNT=1 is the start and nothing else
    assert_eq!(all("FREQ=DAILY;COUNT=1", date(2026, 12, 5)), ["2026-12-05"]);
}

#[test]
fn a_window_in_the_middle_of_a_series_gives_what_the_whole_run_gives_there() {
    let rules = [
        "FREQ=DAILY",
        "FREQ=DAILY;INTERVAL=3",
        "FREQ=DAILY;INTERVAL=7;UNTIL=20300101",
        "FREQ=WEEKLY",
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE,FR",
        "FREQ=WEEKLY;INTERVAL=3;BYDAY=SU,TU;WKST=SU",
        "FREQ=MONTHLY",
        "FREQ=MONTHLY;INTERVAL=5;BYDAY=-1FR",
        "FREQ=MONTHLY;BYMONTHDAY=31",
        "FREQ=MONTHLY;INTERVAL=7;BYMONTHDAY=-1,1",
        "FREQ=YEARLY",
        "FREQ=YEARLY;INTERVAL=3;BYMONTH=2,11;BYDAY=2TU",
        "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=29",
        "FREQ=DAILY;COUNT=400",
        "FREQ=WEEKLY;COUNT=60;BYDAY=TU,TH",
    ];
    let start = date(2024, 1, 31);
    let end = date(2045, 1, 1);
    for text in rules {
        let rule = parse(text);
        let everything = rule.dates(start, 0, None, start, end);
        for (from, to) in [
            (date(2024, 1, 1), date(2024, 3, 1)),
            (date(2026, 12, 1), date(2027, 1, 1)),
            (date(2029, 2, 28), date(2029, 3, 2)),
            (date(2031, 6, 1), date(2035, 6, 1)),
            (date(2023, 1, 1), date(2024, 1, 31)),
            (date(2040, 1, 1), date(2041, 1, 1)),
        ] {
            let window = rule.dates(start, 0, None, from, to);
            let expected: Vec<Date> = everything
                .iter()
                .copied()
                .filter(|day| *day >= from && *day < to)
                .collect();
            assert_eq!(show(&window), show(&expected), "{text} in {from:?} to {to:?}");
        }
    }
}

#[test]
fn what_is_not_done_is_refused_and_not_guessed() {
    for text in [
        "FREQ=HOURLY",
        "FREQ=MINUTELY;INTERVAL=15",
        "FREQ=SECONDLY",
        "FREQ=DAILY;BYSETPOS=1",
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
        "FREQ=YEARLY;BYYEARDAY=100",
        "FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO",
        "FREQ=YEARLY;BYDAY=20MO",
        "FREQ=YEARLY;BYDAY=MO",
        "FREQ=YEARLY;BYMONTHDAY=1",
        "FREQ=WEEKLY;BYDAY=1MO",
        "FREQ=WEEKLY;BYMONTHDAY=1",
        "FREQ=WEEKLY;BYMONTH=1",
        "FREQ=DAILY;BYDAY=MO",
        "FREQ=DAILY;BYMONTH=1",
        "FREQ=DAILY;BYMONTHDAY=1",
        "FREQ=MONTHLY;BYMONTH=1",
        "FREQ=DAILY;BYHOUR=9",
        "FREQ=DAILY;X-FOO=1",
        "COUNT=3",
        "FREQ=DAILY;COUNT=3;UNTIL=20261231",
        "FREQ=DAILY;INTERVAL=0",
        "FREQ=DAILY;INTERVAL=100001",
        "FREQ=YEARLY;INTERVAL=2147483648",
        "FREQ=YEARLY;INTERVAL=99999999999999999999",
        "FREQ=DAILY;COUNT=0",
        "FREQ=DAILY;FREQ=WEEKLY",
        "FREQ=MONTHLY;BYDAY=6MO",
        "FREQ=MONTHLY;BYDAY=0MO",
        "FREQ=MONTHLY;BYMONTHDAY=0",
        "FREQ=MONTHLY;BYMONTHDAY=32",
        "FREQ=YEARLY;BYMONTH=13",
        "FREQ=MONTHLY;BYDAY=XX",
        "FREQ=DAILY;INTERVAL=abc",
        "FREQ=DAILY;INTERVAL=-1",
        "FREQ=DAILY;UNTIL=garbage",
        "FREQ=DAILY;UNTIL=20261301",
        "FREQ=WEEKLY;WKST=XX",
        "FREQ=DAILY;COUNT",
        "",
        "garbage",
    ] {
        assert!(Rule::parse(text).is_err(), "{text:?} should not be taken");
    }
}

#[test]
fn a_rule_reads_in_any_case_and_writes_in_one_order() {
    // (what the file says, what is written)
    for (read, written) in [
        ("FREQ=DAILY", "FREQ=DAILY"),
        ("freq=daily;count=5", "FREQ=DAILY;COUNT=5"),
        ("FREQ=WEEKLY;INTERVAL=1", "FREQ=WEEKLY"),
        (
            "INTERVAL=2;FREQ=WEEKLY;BYDAY=MO,WE;WKST=MO",
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE",
        ),
        (
            "FREQ=WEEKLY;WKST=SU;BYDAY=SA,SU",
            "FREQ=WEEKLY;BYDAY=SA,SU;WKST=SU",
        ),
        (
            "FREQ=MONTHLY;BYDAY=-1FR,+2TU;BYMONTHDAY=5,-1",
            "FREQ=MONTHLY;BYMONTHDAY=5,-1;BYDAY=-1FR,2TU",
        ),
        (
            "FREQ=YEARLY;BYDAY=2SU;BYMONTH=5",
            "FREQ=YEARLY;BYMONTH=5;BYDAY=2SU",
        ),
        ("FREQ=DAILY;UNTIL=20261231", "FREQ=DAILY;UNTIL=20261231"),
        (
            "FREQ=DAILY;UNTIL=20261231T235959Z",
            "FREQ=DAILY;UNTIL=20261231T235959Z",
        ),
        (
            "FREQ=DAILY;UNTIL=20261231T235959",
            "FREQ=DAILY;UNTIL=20261231T235959",
        ),
        ("FREQ=DAILY;COUNT=5;", "FREQ=DAILY;COUNT=5"),
    ] {
        let rule = parse(read);
        assert_eq!(rule.to_text(), written, "{read}");
        assert_eq!(parse(written), rule, "{written}");
    }
    let rule = parse("FREQ=WEEKLY;INTERVAL=2;UNTIL=20261231T120000Z;BYDAY=MO;WKST=SU");
    assert_eq!(
        (rule.freq, rule.interval, rule.until, rule.week_start.code()),
        (
            Freq::Weekly,
            2,
            Some(Until::Utc(civil(2026, 12, 31, 12, 0))),
            "SU"
        )
    );
}
