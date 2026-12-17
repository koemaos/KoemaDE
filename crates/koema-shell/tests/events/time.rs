//! Days counted by hand, and zones by GLib: the daylight saving changes the events live across.

use koema_shell::events::time::{Civil, Date, Weekday, When, Zone, Zones};

use crate::{civil, date, utc, zone};

#[test]
fn dates_that_do_not_exist_are_refused() {
    for (year, month, day) in [
        (2026, 2, 29),
        (2026, 2, 30),
        (2026, 4, 31),
        (2026, 13, 1),
        (2026, 0, 1),
        (2026, 1, 0),
        (0, 1, 1),
        (10_000, 1, 1),
        (1900, 2, 29),
        (2100, 2, 29),
    ] {
        assert_eq!(Date::new(year, month, day), None, "{year}-{month}-{day}");
    }
    for (year, month, day) in [
        (2024, 2, 29),
        (2000, 2, 29),
        (2026, 2, 28),
        (1, 1, 1),
        (9999, 12, 31),
    ] {
        assert!(Date::new(year, month, day).is_some(), "{year}-{month}-{day}");
    }
}

#[test]
fn the_days_since_the_epoch_and_the_weekday_are_right() {
    // (date, days since 1970-01-01, weekday)
    for (day, days, weekday) in [
        (date(1970, 1, 1), 0, Weekday::Thursday),
        (date(1969, 12, 31), -1, Weekday::Wednesday),
        (date(2000, 1, 1), 10_957, Weekday::Saturday),
        (date(2000, 3, 1), 11_017, Weekday::Wednesday),
        (date(2024, 2, 29), 19_782, Weekday::Thursday),
        (date(2026, 12, 13), 20_800, Weekday::Sunday),
        (date(2038, 1, 19), 24_855, Weekday::Tuesday),
        (date(2100, 3, 1), 47_541, Weekday::Monday),
        (date(1, 1, 1), -719_162, Weekday::Monday),
    ] {
        assert_eq!(day.days(), days, "{day:?}");
        assert_eq!(Date::from_days(days), day);
        assert_eq!(day.weekday(), weekday, "{day:?}");
    }
}

#[test]
fn every_day_of_the_calendar_goes_there_and_back() {
    let (first, last) = (date(1, 1, 1).days(), date(9999, 12, 31).days());
    let mut days = first;
    let mut expected = date(1, 1, 1);
    while days <= last {
        assert_eq!(Date::from_days(days), expected);
        assert_eq!(expected.days(), days);
        // the next day by the calendar's own rules
        expected = match (expected.month, expected.day) {
            (12, 31) => Date {
                year: expected.year + 1,
                month: 1,
                day: 1,
            },
            (month, day) if day == Date::days_in_month(expected.year, month) => Date {
                month: month + 1,
                day: 1,
                ..expected
            },
            _ => Date {
                day: expected.day + 1,
                ..expected
            },
        };
        days += 1;
    }
}

#[test]
fn months_added_skip_the_day_a_month_lacks() {
    assert_eq!(date(2026, 1, 31).add_months(1), None);
    assert_eq!(date(2026, 1, 31).add_months(2), Some(date(2026, 3, 31)));
    assert_eq!(date(2026, 11, 15).add_months(3), Some(date(2027, 2, 15)));
    assert_eq!(date(2026, 3, 31).add_months(-1), None);
    assert_eq!(date(2028, 2, 29).add_months(12), None);
    assert_eq!(date(2028, 2, 29).add_months(48), Some(date(2032, 2, 29)));
}

#[test]
fn a_clock_that_goes_forward_skips_a_reading_and_the_one_after_it_is_the_offset_before() {
    let new_york = zone("America/New_York");
    let zones = Zones::new(&new_york);
    let named = Zone::Named("America/New_York".into());
    // 2026-03-08: at 02:00 EST (07:00 UTC) the clocks went to 03:00 EDT
    assert_eq!(
        zones.instant(civil(2026, 3, 8, 1, 59), &named),
        utc(2026, 3, 8, 6, 59, 0)
    );
    assert_eq!(
        zones.instant(civil(2026, 3, 8, 3, 0), &named),
        utc(2026, 3, 8, 7, 0, 0)
    );
    // 02:30 does not exist: with the offset before the gap (EST) it is 07:30 UTC, 03:30 EDT
    assert_eq!(
        zones.instant(civil(2026, 3, 8, 2, 30), &named),
        utc(2026, 3, 8, 7, 30, 0)
    );
    assert_eq!(
        zones.instant(civil(2026, 3, 8, 2, 0), &named),
        utc(2026, 3, 8, 7, 0, 0)
    );
    assert_eq!(
        zones.reading(utc(2026, 3, 8, 7, 30, 0), &named),
        civil(2026, 3, 8, 3, 30)
    );
}

#[test]
fn a_clock_that_goes_back_has_a_reading_twice_and_the_first_is_the_one() {
    let new_york = zone("America/New_York");
    let zones = Zones::new(&new_york);
    let named = Zone::Named("America/New_York".into());
    // 2026-11-01: at 02:00 EDT (06:00 UTC) the clocks went back to 01:00 EST
    assert_eq!(
        zones.instant(civil(2026, 11, 1, 0, 30), &named),
        utc(2026, 11, 1, 4, 30, 0)
    );
    assert_eq!(
        zones.instant(civil(2026, 11, 1, 1, 30), &named),
        utc(2026, 11, 1, 5, 30, 0),
        "the first 01:30 is EDT"
    );
    assert_eq!(
        zones.instant(civil(2026, 11, 1, 2, 0), &named),
        utc(2026, 11, 1, 7, 0, 0)
    );
    // both instants read 01:30
    assert_eq!(
        zones.reading(utc(2026, 11, 1, 5, 30, 0), &named),
        civil(2026, 11, 1, 1, 30)
    );
    assert_eq!(
        zones.reading(utc(2026, 11, 1, 6, 30, 0), &named),
        civil(2026, 11, 1, 1, 30)
    );
}

#[test]
fn brazil_had_daylight_saving_until_2019_and_the_gap_was_at_midnight() {
    let sao_paulo = zone("America/Sao_Paulo");
    let zones = Zones::new(&sao_paulo);
    let named = Zone::Named("America/Sao_Paulo".into());
    // 2018-11-04: at 00:00 the clocks went to 01:00 (UTC-3 to UTC-2)
    assert_eq!(
        zones.instant(civil(2018, 11, 3, 23, 30), &named),
        utc(2018, 11, 4, 2, 30, 0)
    );
    assert_eq!(
        zones.instant(civil(2018, 11, 4, 0, 30), &named),
        utc(2018, 11, 4, 3, 30, 0)
    );
    assert_eq!(
        zones.instant(civil(2018, 11, 4, 1, 0), &named),
        utc(2018, 11, 4, 3, 0, 0)
    );
    // the day began at 01:00 that day: the midnight of a whole-day event is that
    assert_eq!(zones.day_start(date(2018, 11, 4)), utc(2018, 11, 4, 3, 0, 0));
    // 2019-02-17: at 00:00 (UTC-2) the clocks went back to 23:00 of the 16th
    assert_eq!(
        zones.instant(civil(2019, 2, 16, 23, 30), &named),
        utc(2019, 2, 17, 1, 30, 0)
    );
    // from 2019 on there is none
    assert_eq!(
        zones.instant(civil(2026, 1, 15, 12, 0), &named),
        utc(2026, 1, 15, 15, 0, 0)
    );
    assert_eq!(
        zones.instant(civil(2026, 7, 15, 12, 0), &named),
        utc(2026, 7, 15, 15, 0, 0)
    );
}

#[test]
fn utc_floating_and_named_times_are_each_in_their_own_zone() {
    let zones = Zones::new(&zone("America/Sao_Paulo"));
    let noon = civil(2026, 12, 14, 12, 0);
    assert_eq!(
        zones.when(&When::Time(noon, Zone::Utc)),
        utc(2026, 12, 14, 12, 0, 0)
    );
    assert_eq!(
        zones.when(&When::Time(noon, Zone::Floating)),
        utc(2026, 12, 14, 15, 0, 0),
        "the machine's own: UTC-3"
    );
    assert_eq!(
        zones.when(&When::Time(noon, Zone::Named("Asia/Kolkata".into()))),
        utc(2026, 12, 14, 6, 30, 0),
        "UTC+5:30"
    );
    assert_eq!(
        zones.when(&When::Date(date(2026, 12, 14))),
        utc(2026, 12, 14, 3, 0, 0),
        "a whole day starts at the machine's midnight"
    );
    assert_eq!(
        zones.local_reading(utc(2026, 12, 14, 2, 59, 59)),
        Civil::new(date(2026, 12, 13), 23, 59, 59).unwrap()
    );
}

#[test]
fn the_machine_changing_zone_moves_the_floating_and_the_whole_day_but_not_the_named() {
    let at_home = Zones::new(&zone("America/Sao_Paulo"));
    let abroad = Zones::new(&zone("Europe/Lisbon"));
    let floating = When::Time(civil(2026, 12, 14, 9, 0), Zone::Floating);
    let named = When::Time(civil(2026, 12, 14, 9, 0), Zone::Named("America/Sao_Paulo".into()));
    // 09:00 on the wall wherever the machine is, against 09:00 in São Paulo
    assert_eq!(at_home.when(&floating), at_home.when(&named));
    assert_eq!(
        abroad.when(&floating),
        utc(2026, 12, 14, 9, 0, 0),
        "Lisbon is UTC+0 in winter"
    );
    assert_eq!(abroad.when(&named), utc(2026, 12, 14, 12, 0, 0));
    assert_eq!(
        abroad.local_reading(abroad.when(&named)),
        civil(2026, 12, 14, 12, 0),
        "and read on Lisbon's clock it is noon"
    );
}

#[test]
fn a_zone_the_system_does_not_have_is_the_machines_and_is_known_not_to_be() {
    let zones = Zones::new(&zone("America/Sao_Paulo"));
    for name in [
        "Foo/Bar",
        "W. Europe Standard Time",
        "GMT+01:00",
        "../../etc/passwd",
        "/etc/localtime",
        "",
        "America/Sao Paulo",
    ] {
        let when = When::Time(civil(2026, 12, 14, 12, 0), Zone::Named(name.into()));
        assert!(!zones.known(when.zone().unwrap()), "{name:?} is not a zone");
        assert_eq!(
            zones.when(&when),
            utc(2026, 12, 14, 15, 0, 0),
            "{name:?} reads as the machine's"
        );
    }
    for name in ["UTC", "Etc/UTC", "GMT", "America/New_York", "Asia/Kolkata"] {
        assert!(zones.known(&Zone::Named(name.into())), "{name}");
    }
    assert!(zones.known(&Zone::Utc) && zones.known(&Zone::Floating));
}

#[test]
fn a_new_event_is_in_the_zone_of_the_machine_by_name_when_the_system_has_a_name_for_it() {
    for name in ["America/Sao_Paulo", "Europe/Lisbon", "Asia/Kolkata", "UTC"] {
        assert_eq!(
            Zones::new(&zone(name)).local_zone(),
            Zone::Named(name.into()),
            "{name}"
        );
    }
    // a zone that is only an offset has no name to keep
    assert_eq!(
        Zones::new(&glib::TimeZone::new(Some("+03:00"))).local_zone(),
        Zone::Floating
    );
}
