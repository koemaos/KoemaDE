//! The clock: a fixed instant in a fixed zone stands for the system clock. Fixed UTC offsets, so
//! the tests need no tzdata; no translation is installed, so the text is the pt-BR format.

use glib::{DateTime, TimeZone};
use koema_config::shell::Clock;
use koema_shell::clock;

/// 2026-11-24 at `hour:minute:second` in the zone `offset` seconds east of UTC.
fn at(offset: i32, hour: i32, minute: i32, second: f64) -> DateTime {
    DateTime::new(&TimeZone::from_offset(offset), 2026, 11, 24, hour, minute, second).unwrap()
}

const BRASILIA: i32 = -3 * 3600;

#[test]
fn the_clock_shows_the_time_over_the_date() {
    assert_eq!(
        clock::text(&at(BRASILIA, 14, 5, 30.25), Clock::default()),
        "14:05\n24/11/2026"
    );
    assert_eq!(
        clock::text(&at(BRASILIA, 9, 0, 0.0), Clock::default()),
        "09:00\n24/11/2026"
    );
}

#[test]
fn the_same_instant_shows_the_local_time_and_date_of_each_zone() {
    let instant = at(BRASILIA, 14, 5, 30.0);
    let in_zone = |offset| {
        clock::text(
            &instant.to_timezone(&TimeZone::from_offset(offset)).unwrap(),
            Clock::default(),
        )
    };
    assert_eq!(in_zone(0), "17:05\n24/11/2026");
    assert_eq!(
        in_zone(9 * 3600),
        "02:05\n25/11/2026",
        "past midnight: the next day"
    );
    assert_eq!(
        in_zone(5 * 3600 + 1800),
        "22:35\n24/11/2026",
        "a half-hour offset"
    );
    assert_eq!(in_zone(-10 * 3600), "07:05\n24/11/2026");
}

#[test]
fn the_clock_shows_24_or_12_hours_with_or_without_the_date() {
    let afternoon = at(BRASILIA, 14, 5, 30.25);
    assert_eq!(clock::text(&afternoon, Clock::Hours24), "14:05");
    assert_eq!(clock::text(&afternoon, Clock::Hours12Date), "2:05 PM\n24/11/2026");
    assert_eq!(clock::text(&afternoon, Clock::Hours12), "2:05 PM");
    assert_eq!(clock::text(&at(BRASILIA, 9, 7, 0.0), Clock::Hours12), "9:07 AM");
    assert_eq!(
        clock::text(&at(BRASILIA, 0, 30, 0.0), Clock::Hours12),
        "12:30 AM",
        "midnight"
    );
    assert_eq!(
        clock::text(&at(BRASILIA, 12, 0, 0.0), Clock::Hours12),
        "12:00 PM",
        "noon"
    );
}

#[test]
fn the_next_update_is_at_the_turn_of_the_minute() {
    assert_eq!(
        clock::next_update(&at(BRASILIA, 14, 5, 30.25)),
        at(BRASILIA, 14, 6, 0.0)
    );
    assert_eq!(
        clock::next_update(&at(BRASILIA, 14, 5, 59.9)),
        at(BRASILIA, 14, 6, 0.0)
    );
    assert_eq!(
        clock::next_update(&at(BRASILIA, 14, 5, 0.0)),
        at(BRASILIA, 14, 6, 0.0),
        "on the turn itself: the next one, never now"
    );
    assert_eq!(
        clock::next_update(&at(BRASILIA, 23, 59, 1.0)),
        DateTime::new(&TimeZone::from_offset(BRASILIA), 2026, 11, 25, 0, 0, 0.0).unwrap(),
        "into the next day"
    );
    let half_hour = 5 * 3600 + 1800;
    assert_eq!(
        clock::next_update(&at(half_hour, 22, 35, 12.0)),
        at(half_hour, 22, 36, 0.0)
    );
}
