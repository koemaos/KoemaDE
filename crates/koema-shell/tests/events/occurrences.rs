//! The questions of the Painel: what happens in a range, on a day, and which days of a month have
//! something, across daylight saving changes, zones and the ways a series is taken apart.

use koema_shell::events::time::Zones;

use crate::{between, date, many, one, starts, store, utc, zone};

const GOOGLE: &str = include_str!("fixtures/google.ics");
const OUTLOOK: &str = include_str!("fixtures/outlook.ics");

#[test]
fn a_month_of_a_google_calendar() {
    let sao_paulo = zone("America/Sao_Paulo");
    let google = store(GOOGLE);
    let december = between(&google, &sao_paulo, date(2026, 12, 1), date(2027, 1, 1));
    assert_eq!(
        starts(&december),
        [
            "2026-12-07 15:00",
            "2026-12-14 15:00",
            "2026-12-16 18:30",
            "2026-12-21 15:00",
            "2026-12-25",
            "2026-12-28 15:00"
        ]
    );
    let titles: Vec<_> = december
        .iter()
        .map(|occurrence| occurrence.title.as_str())
        .collect();
    assert_eq!(
        titles,
        [
            "Dentista",
            "Dentista (retorno)",
            "Webinar de planejamento financeiro e investimentos para o ano de 2027",
            "Dentista",
            "Natal",
            "Dentista"
        ]
    );
    // the replacement of the 14th lasts longer and says where
    let retorno = &december[1];
    assert_eq!((retorno.end.hour, retorno.end.minute), (16, 30));
    assert_eq!(retorno.location, "Clínica Sorriso");
    assert!(retorno.repeats && !retorno.repeat_unsupported && !retorno.zone_unknown && !retorno.all_day);
    assert_eq!(
        google.days_with_events(2026, 12, &sao_paulo),
        [7, 14, 16, 21, 25, 28]
    );
    // the birthday of 1990 is every year, on the 14th of March, a whole day
    assert_eq!(
        google.days_with_events(2027, 3, &sao_paulo),
        [1, 8, 14, 15, 22, 29],
        "the Mondays of the dentist, and the 14th"
    );
    assert_eq!(
        starts(&between(
            &google,
            &sao_paulo,
            date(2027, 3, 14),
            date(2027, 3, 15)
        )),
        ["2027-03-14"]
    );
    let in_2090: Vec<_> = between(&google, &sao_paulo, date(2090, 3, 1), date(2090, 4, 1))
        .into_iter()
        .filter(|occurrence| occurrence.title.starts_with("Anivers"))
        .collect();
    assert_eq!(starts(&in_2090), ["2090-03-14"], "a yearly series has no end");
    assert_eq!(
        starts(&between(&google, &sao_paulo, date(1989, 3, 1), date(1990, 3, 1))),
        Vec::<String>::new()
    );
    assert_eq!(
        starts(&between(&google, &sao_paulo, date(1990, 3, 1), date(1990, 4, 1))),
        ["1990-03-14"]
    );
    // the same month on the other side of the Atlantic: the webinar is 21:30 UTC
    let lisbon = zone("Europe/Lisbon");
    let there = between(&google, &lisbon, date(2026, 12, 16), date(2026, 12, 17));
    assert_eq!(starts(&there), ["2026-12-16 21:30"]);
}

#[test]
fn the_list_of_a_day_has_the_whole_day_ones_first_then_by_start_then_by_title() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = many(&[
        "DTSTART:20261214T090000\nDTEND:20261214T100000\nSUMMARY:Zeta",
        "DTSTART:20261214T090000\nDTEND:20261214T100000\nSUMMARY:alfa",
        "DTSTART:20261214T080000\nDTEND:20261214T083000\nSUMMARY:Cedo",
        "DTSTART;VALUE=DATE:20261214\nSUMMARY:Beta de dia inteiro",
        "DTSTART;VALUE=DATE:20261214\nSUMMARY:Alfa de dia inteiro",
        "DTSTART;VALUE=DATE:20261212\nDTEND;VALUE=DATE:20261216\nSUMMARY:Viagem",
        "DTSTART:20261213T230000\nDTEND:20261214T010000\nSUMMARY:Virada",
        "DTSTART:20261214T000000\nDTEND:20261214T001500\nSUMMARY:Meia-noite",
        "DTSTART:20261214T230000\nDTEND:20261215T010000\nSUMMARY:Noite",
        "DTSTART:20261215T000000\nSUMMARY:Amanha",
    ]);
    let day = calendar.on_day(date(2026, 12, 14), &sao_paulo);
    let titles: Vec<_> = day.iter().map(|occurrence| occurrence.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Viagem",
            "Alfa de dia inteiro",
            "Beta de dia inteiro",
            "Virada",
            "Meia-noite",
            "Cedo",
            "alfa",
            "Zeta",
            "Noite"
        ],
        "the trip began first; the one from last night is in; tomorrow's midnight is not"
    );
    // the next day has what goes on into it: the trip, the night that began on the 14th, and its own midnight
    let next: Vec<_> = calendar
        .on_day(date(2026, 12, 15), &sao_paulo)
        .into_iter()
        .map(|occurrence| occurrence.title)
        .collect();
    assert_eq!(next, ["Viagem", "Noite", "Amanha"]);
}

#[test]
fn the_marks_of_a_month_cover_every_day_an_event_touches() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = many(&[
        "DTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261228\nSUMMARY:Recesso",
        "DTSTART:20261231T220000\nDTEND:20270101T020000\nSUMMARY:Reveillon",
        "DTSTART:20261203T230000\nDTEND:20261204T000000\nSUMMARY:Ate a meia-noite",
        "DTSTART:20261210T000000\nSUMMARY:Sem duracao na meia-noite",
        "DTSTART:20261110T100000\nDTEND:20261203T100000\nSUMMARY:Longo",
    ]);
    assert_eq!(
        calendar.days_with_events(2026, 12, &sao_paulo),
        [1, 2, 3, 10, 24, 25, 26, 27, 31]
    );
    assert_eq!(calendar.days_with_events(2027, 1, &sao_paulo), [1]);
    assert_eq!(
        calendar.days_with_events(2026, 11, &sao_paulo),
        (10..=30).collect::<Vec<u8>>()
    );
    assert_eq!(calendar.days_with_events(2026, 2, &sao_paulo), Vec::<u8>::new());
    assert_eq!(calendar.days_with_events(2026, 13, &sao_paulo), Vec::<u8>::new());
}

#[test]
fn the_machine_changing_zone_moves_an_event_between_days() {
    let calendar = many(&[
        "DTSTART:20261231T233000Z\nSUMMARY:Cedo",
        "DTSTART:20270101T020000Z\nSUMMARY:Tarde",
    ]);
    let (sao_paulo, utc_zone) = (zone("America/Sao_Paulo"), zone("UTC"));
    assert_eq!(
        starts(&calendar.on_day(date(2026, 12, 31), &sao_paulo)),
        ["2026-12-31 20:30", "2026-12-31 23:00"]
    );
    assert_eq!(
        starts(&calendar.on_day(date(2026, 12, 31), &utc_zone)),
        ["2026-12-31 23:30"]
    );
    assert_eq!(
        starts(&calendar.on_day(date(2027, 1, 1), &utc_zone)),
        ["2027-01-01 02:00"]
    );
    assert_eq!(calendar.days_with_events(2027, 1, &sao_paulo), Vec::<u8>::new());
    assert_eq!(calendar.days_with_events(2027, 1, &utc_zone), [1]);
}

#[test]
fn a_range_has_what_overlaps_it_and_not_what_touches_it() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = many(&[
        "DTSTART:20261214T120000Z\nDTEND:20261214T130000Z\nSUMMARY:Hora",
        "DTSTART:20261214T130000Z\nSUMMARY:Sem duracao",
        "DTSTART;VALUE=DATE:20261214\nSUMMARY:Dia",
    ]);
    let (one, two, three) = (
        utc(2026, 12, 14, 12, 0, 0),
        utc(2026, 12, 14, 13, 0, 0),
        utc(2026, 12, 14, 14, 0, 0),
    );
    let names = |from: i64, to: i64| -> Vec<String> {
        calendar
            .occurrences(from, to, &sao_paulo)
            .into_iter()
            .map(|occurrence| occurrence.title)
            .collect()
    };
    assert_eq!(
        names(one, two),
        ["Dia", "Hora"],
        "one that starts as the range ends is out, and the day began first"
    );
    assert_eq!(
        names(two, three),
        ["Dia", "Sem duracao"],
        "one that ends as the range begins is out, one that is a point at its start is in"
    );
    assert_eq!(names(two + 1, three), ["Dia"], "and a point is a point");
    assert_eq!(names(one - 3600, one), ["Dia"]);
    assert_eq!(names(three, three + 1), ["Dia"]);
}

#[test]
fn a_series_across_a_daylight_saving_change_keeps_the_wall_clock_it_was_set_in() {
    let sao_paulo = zone("America/Sao_Paulo");
    let new_york = zone("America/New_York");
    // Mondays at 09:00 in New York, the United States going to daylight time on 8 March
    let calendar = one(
        "DTSTART;TZID=America/New_York:20260302T090000\nDTEND;TZID=America/New_York:20260302T100000\nRRULE:FREQ=WEEKLY;COUNT=4",
    );
    let march = |zone| between(&calendar, zone, date(2026, 3, 1), date(2026, 4, 1));
    // seen from Brazil, which has none: 11:00 before the change, 10:00 after it
    assert_eq!(
        starts(&march(&sao_paulo)),
        [
            "2026-03-02 11:00",
            "2026-03-09 10:00",
            "2026-03-16 10:00",
            "2026-03-23 10:00"
        ]
    );
    // seen from where it is set, 09:00 all along
    assert_eq!(
        starts(&march(&new_york)),
        [
            "2026-03-02 09:00",
            "2026-03-09 09:00",
            "2026-03-16 09:00",
            "2026-03-23 09:00"
        ]
    );
    let instants: Vec<_> = march(&new_york)
        .iter()
        .map(|occurrence| occurrence.start_unix)
        .collect();
    assert_eq!(
        instants[1] - instants[0],
        7 * 86_400 - 3600,
        "the week of the change is an hour short"
    );
    assert_eq!(instants[2] - instants[1], 7 * 86_400);
}

#[test]
fn a_floating_series_keeps_its_wall_clock_across_the_brazilian_change_of_2018() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = one("DTSTART:20181028T100000\nDTEND:20181028T110000\nRRULE:FREQ=WEEKLY;COUNT=3");
    let found = between(&calendar, &sao_paulo, date(2018, 10, 1), date(2018, 12, 1));
    assert_eq!(
        starts(&found),
        ["2018-10-28 10:00", "2018-11-04 10:00", "2018-11-11 10:00"]
    );
    let instants: Vec<_> = found.iter().map(|occurrence| occurrence.start_unix).collect();
    assert_eq!(
        instants,
        [
            utc(2018, 10, 28, 13, 0, 0),
            utc(2018, 11, 4, 12, 0, 0),
            utc(2018, 11, 11, 12, 0, 0)
        ]
    );
}

#[test]
fn the_length_of_an_event_is_exact_when_the_clock_moves_inside_it() {
    let new_york = zone("America/New_York");
    // three hours long, from 00:30; on 8 March the clock skips an hour inside it
    let calendar = one(
        "DTSTART;TZID=America/New_York:20260301T003000\nDTEND;TZID=America/New_York:20260301T033000\nRRULE:FREQ=WEEKLY;COUNT=3",
    );
    let found = between(&calendar, &new_york, date(2026, 3, 1), date(2026, 3, 20));
    assert_eq!(
        starts(&found),
        ["2026-03-01 00:30", "2026-03-08 00:30", "2026-03-15 00:30"]
    );
    for occurrence in &found {
        assert_eq!(occurrence.end_unix - occurrence.start_unix, 3 * 3600);
    }
    assert_eq!(
        (found[1].end.hour, found[1].end.minute),
        (4, 30),
        "three hours after 00:30 is 04:30 on the clock that day"
    );
    assert_eq!((found[0].end.hour, found[0].end.minute), (3, 30));
}

#[test]
fn a_time_the_clock_skips_is_the_hour_after_and_one_it_has_twice_is_the_first() {
    let new_york = zone("America/New_York");
    let gap = one(
        "DTSTART;TZID=America/New_York:20260301T023000\nDTEND;TZID=America/New_York:20260301T033000\nRRULE:FREQ=WEEKLY;COUNT=3",
    );
    let found = between(&gap, &new_york, date(2026, 3, 1), date(2026, 3, 20));
    assert_eq!(
        starts(&found),
        ["2026-03-01 02:30", "2026-03-08 03:30", "2026-03-15 02:30"]
    );
    assert_eq!(found[1].start_unix, utc(2026, 3, 8, 7, 30, 0));
    let twice = one("DTSTART;TZID=America/New_York:20261025T013000\nRRULE:FREQ=WEEKLY;COUNT=3");
    let found = between(&twice, &new_york, date(2026, 10, 25), date(2026, 11, 20));
    assert_eq!(
        starts(&found),
        ["2026-10-25 01:30", "2026-11-01 01:30", "2026-11-08 01:30"]
    );
    assert_eq!(
        found[1].start_unix,
        utc(2026, 11, 1, 5, 30, 0),
        "the first 01:30, in daylight time"
    );
    assert_eq!(found[2].start_unix, utc(2026, 11, 8, 6, 30, 0));
}

#[test]
fn a_whole_day_is_a_day_even_when_the_day_has_23_hours() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = one("DTSTART;VALUE=DATE:20181104\nSUMMARY:Dia do horario de verao");
    let day = calendar.on_day(date(2018, 11, 4), &sao_paulo);
    assert_eq!(day.len(), 1);
    assert_eq!(
        (day[0].start_unix, day[0].end_unix),
        (utc(2018, 11, 4, 3, 0, 0), utc(2018, 11, 5, 2, 0, 0))
    );
    assert!(calendar.on_day(date(2018, 11, 3), &sao_paulo).is_empty());
    assert!(calendar.on_day(date(2018, 11, 5), &sao_paulo).is_empty());
    assert_eq!(calendar.days_with_events(2018, 11, &sao_paulo), [4]);
}

#[test]
fn exceptions_are_taken_out_of_the_series_and_still_count_for_its_count() {
    let sao_paulo = zone("America/Sao_Paulo");
    // three occurrences, the second taken out: the fourth day is not added in its place
    let calendar = one(
        "DTSTART:20261214T090000\nDTEND:20261214T100000\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE:20261215T090000",
    );
    assert_eq!(
        starts(&between(
            &calendar,
            &sao_paulo,
            date(2026, 12, 1),
            date(2027, 1, 1)
        )),
        ["2026-12-14 09:00", "2026-12-16 09:00"]
    );
    // by day, for a series of days, and for an event with times (as some programs write it)
    let days = one("DTSTART;VALUE=DATE:20261214\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE;VALUE=DATE:20261214");
    assert_eq!(
        starts(&between(&days, &sao_paulo, date(2026, 12, 1), date(2027, 1, 1))),
        ["2026-12-15", "2026-12-16"],
        "the start can be taken out too"
    );
    let by_day = one(
        "DTSTART;TZID=America/Sao_Paulo:20261214T090000\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE;VALUE=DATE:20261215",
    );
    assert_eq!(
        starts(&between(&by_day, &sao_paulo, date(2026, 12, 1), date(2027, 1, 1))),
        ["2026-12-14 09:00", "2026-12-16 09:00"]
    );
    // in another form of the same instant
    let utc_form = one(
        "DTSTART;TZID=America/Sao_Paulo:20261214T090000\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE:20261215T120000Z",
    );
    assert_eq!(
        starts(&between(
            &utc_form,
            &sao_paulo,
            date(2026, 12, 1),
            date(2027, 1, 1)
        )),
        ["2026-12-14 09:00", "2026-12-16 09:00"]
    );
    // a list, and two lines
    let several = one(
        "DTSTART:20261214T090000\nRRULE:FREQ=DAILY;COUNT=6\nEXDATE:20261215T090000,20261216T090000\nEXDATE:20261218T090000",
    );
    assert_eq!(
        starts(&between(
            &several,
            &sao_paulo,
            date(2026, 12, 1),
            date(2027, 1, 1)
        )),
        ["2026-12-14 09:00", "2026-12-17 09:00", "2026-12-19 09:00"]
    );
}

#[test]
fn a_replaced_occurrence_is_where_it_was_moved_to_and_nowhere_else() {
    let sao_paulo = zone("America/Sao_Paulo");
    let series = "DTSTART;TZID=America/Sao_Paulo:20261214T090000\nDTEND;TZID=America/Sao_Paulo:20261214T100000\nRRULE:FREQ=DAILY;COUNT=4\nSUMMARY:Serie";
    let moved = "RECURRENCE-ID;TZID=America/Sao_Paulo:20261215T090000\nDTSTART;TZID=America/Sao_Paulo:20261220T180000\n\
                 DTEND;TZID=America/Sao_Paulo:20261220T190000\nSUMMARY:Mudada";
    let calendar = store(&format!(
        "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\n{series}\nEND:VEVENT\nBEGIN:VEVENT\nUID:s\n{moved}\nEND:VEVENT\nEND:VCALENDAR\n"
    ));
    let found = between(&calendar, &sao_paulo, date(2026, 12, 1), date(2027, 1, 1));
    assert_eq!(
        starts(&found),
        [
            "2026-12-14 09:00",
            "2026-12-16 09:00",
            "2026-12-17 09:00",
            "2026-12-20 18:00"
        ]
    );
    assert_eq!(found[3].title, "Mudada");
    assert!(found[3].repeats);
    assert_eq!(found[3].id.uid, "s");
    // asked for by the day it left, it is not there
    assert!(calendar.on_day(date(2026, 12, 15), &sao_paulo).is_empty());
    // the same replacement written in UTC names the same occurrence
    let in_utc = store(&format!(
        "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\n{series}\nEND:VEVENT\nBEGIN:VEVENT\nUID:s\nRECURRENCE-ID:20261215T120000Z\n\
         DTSTART:20261220T210000Z\nDTEND:20261220T220000Z\nSUMMARY:Mudada\nEND:VEVENT\nEND:VCALENDAR\n"
    ));
    assert_eq!(
        starts(&between(&in_utc, &sao_paulo, date(2026, 12, 1), date(2027, 1, 1))),
        starts(&found)
    );
}

#[test]
fn a_cancelled_occurrence_and_a_cancelled_event_are_not_shown() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = store(
        "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\nDTSTART:20261214T090000\nRRULE:FREQ=DAILY;COUNT=3\nSUMMARY:Serie\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:s\nRECURRENCE-ID:20261215T090000\nDTSTART:20261215T090000\nSTATUS:CANCELLED\nSUMMARY:Serie\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:c\nDTSTART:20261214T090000\nSTATUS:CANCELLED\nSUMMARY:Cancelado\nEND:VEVENT\nEND:VCALENDAR\n",
    );
    assert_eq!(
        starts(&between(
            &calendar,
            &sao_paulo,
            date(2026, 12, 1),
            date(2027, 1, 1)
        )),
        ["2026-12-14 09:00", "2026-12-16 09:00"]
    );
}

#[test]
fn an_event_of_several_days_that_began_before_the_range_is_in_it() {
    let sao_paulo = zone("America/Sao_Paulo");
    let weekly = one("DTSTART;VALUE=DATE:20261201\nDTEND;VALUE=DATE:20261204\nRRULE:FREQ=WEEKLY;COUNT=4");
    // three days from Tuesday the 1st, and every Tuesday after
    assert_eq!(
        starts(&between(
            &weekly,
            &sao_paulo,
            date(2026, 12, 10),
            date(2026, 12, 11)
        )),
        ["2026-12-08"],
        "began on the 8th, still on the 10th"
    );
    assert_eq!(
        weekly.days_with_events(2026, 12, &sao_paulo),
        [1, 2, 3, 8, 9, 10, 15, 16, 17, 22, 23, 24]
    );
    assert_eq!(
        starts(&between(
            &weekly,
            &sao_paulo,
            date(2026, 12, 11),
            date(2026, 12, 12)
        )),
        Vec::<String>::new()
    );
    // and a timed one that goes over midnight
    let nightly = one("DTSTART:20261201T230000\nDTEND:20261202T030000\nRRULE:FREQ=DAILY;COUNT=3");
    assert_eq!(
        starts(&between(
            &nightly,
            &sao_paulo,
            date(2026, 12, 3),
            date(2026, 12, 4)
        )),
        ["2026-12-02 23:00", "2026-12-03 23:00"]
    );
}

#[test]
fn until_on_a_whole_day_event_is_the_day_it_names_in_any_form() {
    let sao_paulo = zone("America/Sao_Paulo");
    for until in [
        "20261205",
        "20261205T000000Z",
        "20261205T235959Z",
        "20261205T000000",
    ] {
        let calendar = one(&format!(
            "DTSTART;VALUE=DATE:20261201\nRRULE:FREQ=DAILY;UNTIL={until}"
        ));
        let last = between(&calendar, &sao_paulo, date(2026, 12, 1), date(2027, 1, 1)).len();
        assert_eq!(last, 5, "UNTIL={until}: the 1st to the 5th");
    }
}

#[test]
fn until_on_an_event_with_a_time_is_an_instant_and_inclusive() {
    let sao_paulo = zone("America/Sao_Paulo");
    // 18:00 in São Paulo, daily; the 5th at 18:00 is 21:00 UTC
    let count = |until: &str| {
        let calendar = one(&format!(
            "DTSTART;TZID=America/Sao_Paulo:20261201T180000\nRRULE:FREQ=DAILY;UNTIL={until}"
        ));
        between(&calendar, &sao_paulo, date(2026, 12, 1), date(2027, 1, 1)).len()
    };
    assert_eq!(count("20261205T210000Z"), 5, "on the instant");
    assert_eq!(count("20261205T205959Z"), 4, "a second before");
    assert_eq!(count("20261205"), 5, "a day: the whole of it");
    assert_eq!(count("20261205T180000"), 5, "a reading of the event's own zone");
    assert_eq!(count("20261205T175959"), 4);
}

#[test]
fn a_series_that_is_not_done_shows_its_first_occurrence_and_says_so() {
    let sao_paulo = zone("America/Sao_Paulo");
    let outlook = store(OUTLOOK);
    let found = between(&outlook, &sao_paulo, date(2026, 12, 1), date(2027, 3, 1));
    let titles: Vec<_> = found
        .iter()
        .map(|occurrence| {
            (
                occurrence.title.as_str(),
                occurrence.repeat_unsupported,
                occurrence.zone_unknown,
            )
        })
        .collect();
    // the party is in UTC and known; the last working day of the month is in a zone the system lacks
    assert_eq!(
        titles,
        [("Confraternização", false, false), ("Fechar o caixa", true, true)]
    );
    assert_eq!(
        starts(&found),
        ["2026-12-18 17:00", "2026-12-31 17:00"],
        "the party is 20:00 UTC, 17:00 here; the unknown zone is read as the machine's"
    );
    assert!(
        found
            .iter()
            .all(|occurrence| !occurrence.repeats || occurrence.repeat_unsupported)
    );
    assert_eq!(outlook.unsupported_repeats(), 1);
}

#[test]
fn a_zone_the_system_lacks_is_the_machines_whatever_the_machine_is() {
    let calendar = one("DTSTART;TZID=Nowhere/Land:20261214T150000\nSUMMARY:x");
    for name in ["America/Sao_Paulo", "Europe/Lisbon", "Asia/Kolkata"] {
        let found = between(&calendar, &zone(name), date(2026, 12, 14), date(2026, 12, 15));
        assert_eq!(starts(&found), ["2026-12-14 15:00"], "{name}");
        assert!(found[0].zone_unknown);
    }
}

#[test]
fn a_count_of_four_billion_from_the_first_year_is_slow_to_count_and_ends() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = one("DTSTART;VALUE=DATE:00010101\nRRULE:FREQ=DAILY;COUNT=4294967295");
    let started = std::time::Instant::now();
    assert_eq!(calendar.days_with_events(2026, 12, &sao_paulo).len(), 31);
    let marks = started.elapsed();
    let started = std::time::Instant::now();
    let next = calendar.next(
        &crate::now_in(&sao_paulo, 2026, 12, 14, 9, 0, 0),
        koema_config::shell::Clock::Hours24,
    );
    eprintln!(
        "a daily series from year 1: month marks {marks:?}, next event {:?}",
        started.elapsed()
    );
    assert!(next.is_some());
    assert!(marks.as_secs() < 10 && started.elapsed().as_secs() < 10);
}

#[test]
fn a_window_of_all_time_is_the_whole_calendar_and_ends() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = many(&[
        "DTSTART:20261214T090000\nSUMMARY:Um",
        "DTSTART:20261214T090000\nRRULE:FREQ=WEEKLY;COUNT=3\nSUMMARY:Serie",
        "DTSTART;VALUE=DATE:00010101\nSUMMARY:O primeiro dia",
    ]);
    assert_eq!(calendar.occurrences(i64::MIN, i64::MAX, &sao_paulo).len(), 5);
    assert_eq!(calendar.occurrences(i64::MAX, i64::MIN, &sao_paulo).len(), 0);
}

#[test]
fn the_edges_of_the_calendar_do_not_break_a_query() {
    let sao_paulo = zone("America/Sao_Paulo");
    let calendar = many(&[
        "DTSTART;VALUE=DATE:00010101\nSUMMARY:O primeiro dia",
        "DTSTART:20261214T090000\nRRULE:FREQ=DAILY\nSUMMARY:Sem fim",
    ]);
    assert_eq!(calendar.days_with_events(1, 1, &sao_paulo), [1]);
    assert_eq!(
        calendar.days_with_events(9999, 12, &sao_paulo),
        (1..=31).collect::<Vec<u8>>(),
        "a daily series reaches the last year"
    );
    assert_eq!(
        calendar.days_with_events(2027, 1, &sao_paulo),
        (1..=31).collect::<Vec<u8>>()
    );
    let zones = Zones::new(&sao_paulo);
    // a window of no length, and one backwards
    let at = utc(2026, 12, 20, 12, 0, 0);
    assert!(calendar.occurrences(at, at, &sao_paulo).is_empty());
    assert!(calendar.occurrences(at, at - 1, &sao_paulo).is_empty());
    assert_eq!(zones.day_start(date(2026, 12, 14)), utc(2026, 12, 14, 3, 0, 0));
}
