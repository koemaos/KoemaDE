//! The next event: which one it is, the words for it, and when the answer changes. The machine is
//! on São Paulo's clock (UTC-3, no daylight saving), the clock of the bar on 24 hours, unless a
//! test says otherwise.

use std::time::Duration;

use glib::DateTime;
use koema_config::shell::Clock;
use koema_shell::events::{next::Next, store::Store};

use crate::{many, now_in, one, utc, zone};

/// 2026-12-14 (a Monday) at `hour:minute:second` in São Paulo.
fn monday(hour: i32, minute: i32, second: i32) -> DateTime {
    now_in(&zone("America/Sao_Paulo"), 2026, 12, 14, hour, minute, second)
}

fn next(store: &Store, now: &DateTime) -> Next {
    store
        .next(now, Clock::Hours24)
        .unwrap_or_else(|| panic!("an event after {now:?}"))
}

fn words(store: &Store, now: &DateTime) -> String {
    next(store, now).text
}

/// An instant of the Monday, São Paulo's clock.
fn at(hour: i64, minute: i64, second: i64) -> i64 {
    utc(2026, 12, 14, 0, 0, 0) + 3 * 3600 + hour * 3600 + minute * 60 + second
}

const DENTIST: &str = "DTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Dentista";

#[test]
fn an_event_later_today_says_when_and_changes_an_hour_before() {
    let dentist = one(DENTIST);
    let next = next(&dentist, &monday(9, 0, 0));
    assert_eq!(next.text, "Dentista às 15:00");
    assert_eq!(next.occurrence.title, "Dentista");
    assert_eq!(next.changes_at, at(14, 0, 0), "from 14:00 it is a countdown");
    assert_eq!(next.wait(&monday(9, 0, 0)), Duration::from_secs(5 * 3600));
}

#[test]
fn the_last_hour_counts_the_minutes_and_changes_at_each_one() {
    let meeting = one("DTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Reunião");
    // (now, the words, when they change)
    for ((hour, minute, second), text, changes) in [
        ((14, 0, 0), "Reunião em 60 min", at(14, 1, 0)),
        ((14, 0, 1), "Reunião em 60 min", at(14, 1, 0)),
        ((13, 59, 59), "Reunião às 15:00", at(14, 0, 0)),
        ((14, 40, 0), "Reunião em 20 min", at(14, 41, 0)),
        ((14, 40, 1), "Reunião em 20 min", at(14, 41, 0)),
        ((14, 41, 0), "Reunião em 19 min", at(14, 42, 0)),
        ((14, 58, 59), "Reunião em 2 min", at(14, 59, 0)),
        ((14, 59, 0), "Reunião em 1 min", at(15, 0, 0)),
        ((14, 59, 59), "Reunião em 1 min", at(15, 0, 0)),
        ((15, 0, 0), "Reunião agora", at(16, 0, 0)),
        ((15, 59, 59), "Reunião agora", at(16, 0, 0)),
    ] {
        let now = monday(hour, minute, second);
        let found = next(&meeting, &now);
        assert_eq!(
            (found.text.as_str(), found.changes_at),
            (text, changes),
            "at {hour}:{minute:02}:{second:02}"
        );
    }
    assert!(
        meeting.next(&monday(16, 0, 0), Clock::Hours24).is_none(),
        "it ended at 16:00"
    );
}

#[test]
fn a_day_event_says_today_tomorrow_or_the_date_and_changes_at_midnight() {
    let birthday = one("DTSTART;VALUE=DATE:20261215\nSUMMARY:Aniversário da Ana");
    let found = next(&birthday, &monday(10, 0, 0));
    assert_eq!(found.text, "Aniversário da Ana amanhã");
    assert_eq!(
        found.changes_at,
        utc(2026, 12, 15, 3, 0, 0),
        "at the midnight that makes it today"
    );
    let on_the_day = now_in(&zone("America/Sao_Paulo"), 2026, 12, 15, 0, 0, 0);
    assert_eq!(next(&birthday, &on_the_day).text, "Aniversário da Ana hoje");
    assert_eq!(
        next(&birthday, &on_the_day).changes_at,
        utc(2026, 12, 16, 3, 0, 0)
    );
    assert!(
        birthday
            .next(
                &now_in(&zone("America/Sao_Paulo"), 2026, 12, 16, 0, 0, 0),
                Clock::Hours24
            )
            .is_none()
    );
    let later = one("DTSTART;VALUE=DATE:20261224\nSUMMARY:Véspera");
    assert_eq!(words(&later, &monday(10, 0, 0)), "Véspera 24/12");
    // a trip of several days is today for each of them
    let trip = one("DTSTART;VALUE=DATE:20261210\nDTEND;VALUE=DATE:20261221\nSUMMARY:Férias");
    assert_eq!(words(&trip, &monday(10, 0, 0)), "Férias hoje");
}

#[test]
fn an_event_on_another_day_says_tomorrow_or_the_date_with_the_time() {
    let tomorrow = one("DTSTART:20261215T093000\nSUMMARY:Dentista");
    assert_eq!(words(&tomorrow, &monday(20, 0, 0)), "Dentista amanhã às 09:30");
    assert_eq!(
        next(&tomorrow, &monday(20, 0, 0)).changes_at,
        utc(2026, 12, 15, 3, 0, 0),
        "midnight: then it is today"
    );
    assert_eq!(
        words(
            &tomorrow,
            &now_in(&zone("America/Sao_Paulo"), 2026, 12, 15, 0, 0, 0)
        ),
        "Dentista às 09:30"
    );
    let later = one("DTSTART:20261217T150000\nSUMMARY:Dentista");
    assert_eq!(words(&later, &monday(9, 0, 0)), "Dentista 17/12 às 15:00");
    // the minutes win over the day when it is close: 50 minutes to 00:20 of tomorrow
    let after_midnight = one("DTSTART:20261215T002000\nSUMMARY:Voo");
    assert_eq!(words(&after_midnight, &monday(23, 30, 0)), "Voo em 50 min");
}

#[test]
fn the_time_is_in_the_format_of_the_clock_of_the_bar() {
    let dentist = one(DENTIST);
    let now = monday(9, 0, 0);
    for (clock, text) in [
        (Clock::Hours24, "Dentista às 15:00"),
        (Clock::Hours24Date, "Dentista às 15:00"),
        (Clock::Hours12, "Dentista às 3:00 PM"),
        (Clock::Hours12Date, "Dentista às 3:00 PM"),
    ] {
        assert_eq!(dentist.next(&now, clock).unwrap().text, text, "{clock:?}");
    }
    let morning = one("DTSTART:20261214T000500\nSUMMARY:Cedo");
    assert_eq!(
        morning.next(&monday(0, 0, 0), Clock::Hours12).unwrap().text,
        "Cedo em 5 min"
    );
    let early = one("DTSTART:20261214T093000\nSUMMARY:Cedo");
    assert_eq!(
        early.next(&monday(0, 0, 0), Clock::Hours12).unwrap().text,
        "Cedo às 9:30 AM"
    );
}

#[test]
fn what_is_going_on_counts_until_it_ends_and_a_day_event_does_not_hide_the_hours() {
    let calendar = many(&[
        "DTSTART;VALUE=DATE:20261214\nSUMMARY:Aniversário",
        "DTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Dentista",
        "DTSTART:20261214T080000\nDTEND:20261214T180000\nSUMMARY:Conferência",
    ]);
    // 06:30: the conference is next, then, going on, it stays the answer over the dentist
    assert_eq!(words(&calendar, &monday(6, 30, 0)), "Conferência às 08:00");
    assert_eq!(words(&calendar, &monday(10, 0, 0)), "Conferência agora");
    assert_eq!(words(&calendar, &monday(15, 30, 0)), "Conferência agora");
    // over, it is the birthday, which has been today all the time
    assert_eq!(words(&calendar, &monday(18, 0, 0)), "Aniversário hoje");
    // without the conference the dentist is before the day one until it is over
    let two = many(&[
        "DTSTART;VALUE=DATE:20261214\nSUMMARY:Aniversário",
        "DTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Dentista",
    ]);
    assert_eq!(words(&two, &monday(10, 0, 0)), "Dentista às 15:00");
    assert_eq!(words(&two, &monday(15, 10, 0)), "Dentista agora");
    assert_eq!(words(&two, &monday(16, 0, 0)), "Aniversário hoje");
    // a day event today comes before a time event tomorrow
    let tomorrow = many(&[
        "DTSTART;VALUE=DATE:20261214\nSUMMARY:Aniversário",
        "DTSTART:20261215T090000\nSUMMARY:Dentista",
    ]);
    assert_eq!(words(&tomorrow, &monday(22, 0, 0)), "Aniversário hoje");
}

#[test]
fn a_tie_goes_to_the_one_that_started_first_then_to_the_title() {
    let calendar = many(&[
        "DTSTART:20261214T093000\nDTEND:20261214T120000\nSUMMARY:Depois",
        "DTSTART:20261214T090000\nDTEND:20261214T120000\nSUMMARY:zeta",
        "DTSTART:20261214T090000\nDTEND:20261214T120000\nSUMMARY:Alfa",
    ]);
    assert_eq!(words(&calendar, &monday(10, 0, 0)), "Alfa agora");
    assert_eq!(words(&calendar, &monday(8, 0, 0)), "Alfa em 60 min");
    let first = many(&[
        "DTSTART:20261214T090000\nDTEND:20261214T120000\nSUMMARY:Cedo",
        "DTSTART:20261214T093000\nDTEND:20261214T120000\nSUMMARY:Aaa",
    ]);
    assert_eq!(
        words(&first, &monday(10, 0, 0)),
        "Cedo agora",
        "the one that began first, not the title"
    );
}

#[test]
fn an_event_with_no_length_lasts_a_minute_so_that_it_can_be_read() {
    let point = one("DTSTART:20261214T150000\nSUMMARY:Ligar");
    assert_eq!(words(&point, &monday(14, 59, 30)), "Ligar em 1 min");
    let found = next(&point, &monday(15, 0, 30));
    assert_eq!(
        (found.text.as_str(), found.changes_at),
        ("Ligar agora", at(15, 1, 0))
    );
    assert!(point.next(&monday(15, 1, 0), Clock::Hours24).is_none());
    assert!(point.next(&monday(15, 2, 0), Clock::Hours24).is_none());
}

#[test]
fn the_title_is_on_one_line_and_never_empty_and_is_never_taken_for_a_placeholder() {
    assert_eq!(
        words(&one("DTSTART:20261214T150000\nSUMMARY:"), &monday(9, 0, 0)),
        "Sem título às 15:00"
    );
    assert_eq!(
        words(
            &one("DTSTART:20261214T150000\nSUMMARY:Linha 1\\n  Linha 2\\n"),
            &monday(9, 0, 0)
        ),
        "Linha 1 Linha 2 às 15:00"
    );
    assert_eq!(
        words(
            &one("DTSTART:20261214T150000\nSUMMARY:Ver {time} e {date}"),
            &monday(9, 0, 0)
        ),
        "Ver {time} e {date} às 15:00"
    );
}

#[test]
fn the_next_of_a_series_is_found_across_exceptions_replacements_and_leap_years() {
    let weekly = one(
        "DTSTART:20261207T150000\nDTEND:20261207T160000\nRRULE:FREQ=WEEKLY;BYDAY=MO\nEXDATE:20261214T150000\nSUMMARY:Dentista",
    );
    assert_eq!(words(&weekly, &monday(9, 0, 0)), "Dentista 21/12 às 15:00");
    let birthday = one("DTSTART;VALUE=DATE:19900314\nRRULE:FREQ=YEARLY\nSUMMARY:Aniversário da Ana");
    assert_eq!(words(&birthday, &monday(9, 0, 0)), "Aniversário da Ana 14/03");
    let leap = one("DTSTART;VALUE=DATE:20240229\nRRULE:FREQ=YEARLY\nSUMMARY:Bissexto");
    let found = next(&leap, &monday(9, 0, 0));
    assert_eq!(found.occurrence.start.date.year, 2028);
    assert_eq!(found.text, "Bissexto 29/02");
    let ended = one("DTSTART:20261201T150000\nRRULE:FREQ=DAILY;COUNT=3\nSUMMARY:Acabou");
    assert!(ended.next(&monday(9, 0, 0), Clock::Hours24).is_none());
    assert!(Store::default().next(&monday(9, 0, 0), Clock::Hours24).is_none());
}

#[test]
fn the_minutes_are_the_real_ones_when_the_clock_skips_an_hour() {
    let new_york = zone("America/New_York");
    // 01:30 on the morning the clocks go from 02:00 to 03:00: the event at 03:30 is an hour away
    let event = one(
        "DTSTART;TZID=America/New_York:20260308T033000\nDTEND;TZID=America/New_York:20260308T040000\nSUMMARY:Aula",
    );
    let now = now_in(&new_york, 2026, 3, 8, 1, 30, 0);
    assert_eq!(event.next(&now, Clock::Hours24).unwrap().text, "Aula em 60 min");
}

#[test]
fn the_machine_in_another_zone_reads_the_same_event_on_its_own_clock() {
    let calendar = many(&[
        "DTSTART;TZID=America/New_York:20261214T090000\nDTEND;TZID=America/New_York:20261214T100000\nSUMMARY:Nova York",
        "DTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Flutuante",
    ]);
    let sao_paulo = now_in(&zone("America/Sao_Paulo"), 2026, 12, 14, 7, 0, 0);
    let lisbon = now_in(&zone("Europe/Lisbon"), 2026, 12, 14, 7, 0, 0);
    // 09:00 in New York is 11:00 in São Paulo and 14:00 in Lisbon
    assert_eq!(
        calendar.next(&sao_paulo, Clock::Hours24).unwrap().text,
        "Nova York às 11:00"
    );
    assert_eq!(
        calendar.next(&lisbon, Clock::Hours24).unwrap().text,
        "Nova York às 14:00"
    );
    let late = now_in(&zone("Europe/Lisbon"), 2026, 12, 14, 14, 30, 0);
    assert_eq!(
        calendar.next(&late, Clock::Hours24).unwrap().text,
        "Nova York agora",
        "it is going on"
    );
}

#[test]
fn the_answer_does_not_change_before_the_instant_it_says() {
    let calendar = many(&[
        "DTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Dentista",
        "DTSTART:20261214T153000\nDTEND:20261214T170000\nSUMMARY:Reunião",
        "DTSTART;VALUE=DATE:20261215\nSUMMARY:Aniversário",
        "DTSTART:20261214T235500\nDTEND:20261215T003000\nSUMMARY:Virada",
        "DTSTART:20261214T120000\nSUMMARY:Sem duração",
    ]);
    let sao_paulo = zone("America/Sao_Paulo");
    let mut now = at(0, 0, 0) - 3600 * 24 + 3600 * 22;
    let end = at(23, 59, 59) + 3600 * 24;
    let mut wakes = 0;
    while now < end {
        let here = DateTime::from_unix_utc(now)
            .unwrap()
            .to_timezone(&sao_paulo)
            .unwrap();
        let found = calendar.next(&here, Clock::Hours24);
        let Some(found) = found else { break };
        assert!(
            found.changes_at > now,
            "an instant in the future: {} at {now}",
            found.text
        );
        // sampled up to the instant it names, the words and the event are the same
        let last = found.changes_at - 1;
        for sample in [now + 1, (now + found.changes_at) / 2, last] {
            if sample < now || sample > last {
                continue;
            }
            let there = DateTime::from_unix_utc(sample)
                .unwrap()
                .to_timezone(&sao_paulo)
                .unwrap();
            let again = calendar.next(&there, Clock::Hours24).unwrap();
            assert_eq!(
                (&again.text, &again.occurrence.id),
                (&found.text, &found.occurrence.id),
                "at {sample}, from {now}"
            );
        }
        now = found.changes_at;
        wakes += 1;
    }
    assert!(
        wakes < 200,
        "{wakes} wake-ups in two days: one for the minutes of two countdowns and the rest"
    );
    assert!(wakes > 100, "{wakes}: the countdowns do wake each minute");
}
