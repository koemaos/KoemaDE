//! Creating, editing and deleting: an event as a whole, a series as a whole, and one occurrence
//! of a series alone.

use koema_shell::events::{
    event::{Event, EventError, Repeat},
    rule::{Freq, Rule},
    store::{Occurrence, Store},
    time::{When, Zone},
};

use crate::{between, civil, date, many, one, starts, store, utc, zone};

const NOW: i64 = 1_797_000_000; // 2026-12-11 or so, a time of the test's choosing
const LATER: i64 = NOW + 3600;

fn sao_paulo(day: u8, hour: u8, minute: u8) -> When {
    When::Time(
        civil(2026, 12, day, hour, minute),
        Zone::Named("America/Sao_Paulo".into()),
    )
}

fn daily(count: u32) -> Repeat {
    let mut rule = Rule::new(Freq::Daily);
    rule.count = Some(count);
    Repeat::Rule(rule)
}

/// A series of four daily 09:00 events from the 14th, with an alarm the Painel knows nothing of.
fn series() -> Store {
    let mut calendar = store(
        "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:serie\nDTSTAMP:20261201T000000Z\nSEQUENCE:4\nCREATED:20261201T000000Z\n\
         DTSTART;TZID=America/Sao_Paulo:20261214T090000\nDTEND;TZID=America/Sao_Paulo:20261214T100000\n\
         RRULE:FREQ=DAILY;COUNT=4\nSUMMARY:Treino\nLOCATION:Academia\nATTENDEE:mailto:a@exemplo\n\
         BEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT15M\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n",
    );
    // the same file written and read: how it is at rest
    calendar = store(&calendar.to_text());
    calendar
}

fn occurrences(calendar: &Store) -> Vec<Occurrence> {
    between(
        calendar,
        &zone("America/Sao_Paulo"),
        date(2026, 12, 1),
        date(2027, 1, 1),
    )
}

fn text(calendar: &Store) -> String {
    calendar.to_text().replace("\r\n ", "").replace("\r\n", "\n")
}

#[test]
fn a_new_event_is_in_the_calendar_with_a_uid_of_its_own() {
    let mut calendar = Store::default();
    let mut event = Event::new("Dentista", sao_paulo(14, 15, 0), sao_paulo(14, 16, 0), NOW);
    event.location = "Clínica".into();
    event.notes = "Levar os exames".into();
    let uid = event.uid.clone();
    calendar.add(event).unwrap();
    let other = Event::new("Outro", sao_paulo(15, 15, 0), sao_paulo(15, 16, 0), NOW);
    assert_ne!(other.uid, uid);
    assert!(uid.ends_with("@koema") && uid.len() > 30);
    calendar.add(other).unwrap();
    assert_eq!(
        starts(&occurrences(&calendar)),
        ["2026-12-14 15:00", "2026-12-15 15:00"]
    );
    let saved = calendar.event(&uid).unwrap();
    assert_eq!(
        (saved.created, saved.modified, saved.stamp, saved.sequence),
        (Some(NOW), Some(NOW), NOW, 0)
    );
    let written = text(&calendar);
    assert!(
        written.contains(&format!("UID:{uid}\n"))
            && written.contains("SUMMARY:Dentista\n")
            && written.contains("LOCATION:Clínica\n")
    );
    assert!(written.contains(
        "DTSTART;TZID=America/Sao_Paulo:20261214T150000\nDTEND;TZID=America/Sao_Paulo:20261214T160000\n"
    ));
    assert_eq!(store(&calendar.to_text()), calendar);
}

#[test]
fn an_event_that_makes_no_sense_is_not_added() {
    let mut calendar = Store::default();
    let new = |start, end| Event::new("x", start, end, NOW);
    let day = |day| When::Date(date(2026, 12, day));
    // (the event, why)
    let mut bad_rule = new(day(14), day(15));
    let mut no_interval = Rule::new(Freq::Daily);
    no_interval.interval = 0;
    bad_rule.repeat = Repeat::Rule(no_interval);
    for (event, why) in [
        (
            new(sao_paulo(14, 16, 0), sao_paulo(14, 15, 0)),
            EventError::EndBeforeStart,
        ),
        (new(day(14), day(14)), EventError::EndBeforeStart),
        (new(day(15), day(14)), EventError::EndBeforeStart),
        (new(day(14), sao_paulo(15, 0, 0)), EventError::KindMismatch),
        (new(sao_paulo(14, 15, 0), day(15)), EventError::KindMismatch),
    ] {
        assert_eq!(calendar.add(event), Err(why.clone()), "{why:?}");
        assert!(!why.text().is_empty());
    }
    assert!(matches!(calendar.add(bad_rule), Err(EventError::Repeat(_))));
    // a day outside the calendar, or one that does not exist
    let past_the_end = When::Date(koema_shell::events::time::Date {
        year: 10_000,
        month: 1,
        day: 1,
    });
    assert_eq!(
        calendar.add(new(day(14), past_the_end)),
        Err(EventError::OutOfRange)
    );
    let never = When::Date(koema_shell::events::time::Date {
        year: 2026,
        month: 2,
        day: 30,
    });
    assert_eq!(calendar.add(new(never, day(14))), Err(EventError::OutOfRange));
    assert!(!EventError::OutOfRange.text().is_empty());
    assert!(calendar.is_empty());
    // the end of an event with times in two zones is not judged: an instant the file can give
    let abroad = new(
        sao_paulo(14, 15, 0),
        When::Time(civil(2026, 12, 14, 9, 0), Zone::Named("Asia/Tokyo".into())),
    );
    assert_eq!(calendar.add(abroad), Ok(()));
    // the same UID twice
    let again = Event::new("y", day(14), day(15), NOW);
    let copy = again.clone();
    assert_eq!(calendar.add(again), Ok(()));
    assert_eq!(calendar.add(copy), Err(EventError::Duplicate));
}

#[test]
fn an_event_edited_as_a_whole_keeps_what_the_painel_does_not_show() {
    let mut calendar = series();
    let mut event = calendar.event("serie").unwrap().clone();
    event.title = "Treino de perna".into();
    event.location = String::new();
    calendar.update_series(event, LATER).unwrap();
    let saved = calendar.event("serie").unwrap();
    assert_eq!(
        (saved.title.as_str(), saved.location.as_str()),
        ("Treino de perna", "")
    );
    assert_eq!(
        (saved.sequence, saved.modified, saved.stamp, saved.created),
        (5, Some(LATER), LATER, saved.created)
    );
    assert_eq!(
        saved.created,
        Some(utc(2026, 12, 1, 0, 0, 0)),
        "the creation does not move"
    );
    let written = text(&calendar);
    assert!(
        written.contains("ATTENDEE:mailto:a@exemplo\n")
            && written.contains("BEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT15M\nEND:VALARM\n")
    );
    assert!(written.contains("SEQUENCE:5\n") && !written.contains("LOCATION"));
    assert_eq!(occurrences(&calendar).len(), 4);
    assert_eq!(store(&calendar.to_text()), calendar);
}

#[test]
fn a_change_to_an_event_the_calendar_does_not_have_says_so() {
    let mut calendar = series();
    let stranger = Event::new("x", sao_paulo(14, 9, 0), sao_paulo(14, 10, 0), NOW);
    assert_eq!(calendar.update_series(stranger, NOW), Err(EventError::Missing));
    let mut bad = calendar.event("serie").unwrap().clone();
    bad.end = sao_paulo(14, 8, 0);
    assert_eq!(calendar.update_series(bad, NOW), Err(EventError::EndBeforeStart));
    assert_eq!(calendar, series(), "nothing changed");
    assert!(!calendar.delete_series("nenhum"));
}

#[test]
fn one_occurrence_edited_becomes_an_event_that_replaces_it() {
    let mut calendar = series();
    let found = occurrences(&calendar);
    let third = &found[2];
    assert_eq!(third.id.original, sao_paulo(16, 9, 0));
    let mut edited = calendar
        .occurrence_event(&third.id, &zone("America/Sao_Paulo"))
        .unwrap();
    // what the Painel gets for it: the series' fields at that occurrence, with no repetition of its own
    assert_eq!(
        (edited.start.clone(), edited.end.clone(), edited.repeat.clone()),
        (sao_paulo(16, 9, 0), sao_paulo(16, 10, 0), Repeat::None)
    );
    edited.title = "Treino de braço".into();
    edited.start = sao_paulo(16, 18, 0);
    edited.end = sao_paulo(16, 19, 30);
    calendar
        .update_occurrence(&third.id, edited, &zone("America/Sao_Paulo"), LATER)
        .unwrap();

    let after = occurrences(&calendar);
    assert_eq!(
        starts(&after),
        [
            "2026-12-14 09:00",
            "2026-12-15 09:00",
            "2026-12-16 18:00",
            "2026-12-17 09:00"
        ]
    );
    assert_eq!(after[2].title, "Treino de braço");
    assert_eq!(
        after[2].id.original,
        sao_paulo(16, 9, 0),
        "it is still the occurrence of the 16th"
    );
    assert_eq!(after[0].title, "Treino");
    let written = text(&calendar);
    assert_eq!(
        written.matches("BEGIN:VEVENT").count(),
        2,
        "the series and its replacement"
    );
    assert!(written.contains("RECURRENCE-ID;TZID=America/Sao_Paulo:20261216T090000\n"));
    assert_eq!(
        written.matches("RRULE:").count(),
        1,
        "the replacement does not repeat"
    );
    assert_eq!(
        written.matches("BEGIN:VALARM").count(),
        2,
        "the replacement has the alarm too"
    );
    assert_eq!(
        written.matches("EXDATE").count(),
        0,
        "a replacement is not an exception"
    );
    assert_eq!(
        calendar.event("serie").unwrap().sequence,
        4,
        "the series is not what changed"
    );
    assert_eq!(store(&calendar.to_text()), calendar);
}

#[test]
fn an_occurrence_edited_twice_has_one_replacement_and_it_is_what_is_given_back_for_editing() {
    let mut calendar = series();
    let sp = zone("America/Sao_Paulo");
    let id = occurrences(&calendar)[1].id.clone();
    let mut first = calendar.occurrence_event(&id, &sp).unwrap();
    first.title = "Primeira troca".into();
    calendar.update_occurrence(&id, first, &sp, NOW).unwrap();
    let mut again = calendar.occurrence_event(&id, &sp).unwrap();
    assert_eq!(
        again.title, "Primeira troca",
        "what is given for editing is the replacement"
    );
    assert_eq!(again.recurrence_id, Some(sao_paulo(15, 9, 0)));
    again.title = "Segunda troca".into();
    calendar.update_occurrence(&id, again, &sp, LATER).unwrap();
    let titles: Vec<_> = occurrences(&calendar)
        .into_iter()
        .map(|occurrence| occurrence.title)
        .collect();
    assert_eq!(titles, ["Treino", "Segunda troca", "Treino", "Treino"]);
    let written = text(&calendar);
    assert_eq!(written.matches("RECURRENCE-ID").count(), 1);
    assert!(
        written.contains("SEQUENCE:6\n"),
        "the replacement went from the series' 4 to 5 and then 6: {written}"
    );
    let replacement = calendar.occurrence_event(&id, &sp).unwrap();
    assert_eq!(
        (replacement.sequence, replacement.created),
        (6, Some(utc(2026, 12, 1, 0, 0, 0)))
    );
}

#[test]
fn the_first_occurrence_can_be_changed_alone_and_so_can_one_of_a_day_series() {
    let sp = zone("America/Sao_Paulo");
    let mut calendar = series();
    let first = occurrences(&calendar)[0].id.clone();
    let mut edited = calendar.occurrence_event(&first, &sp).unwrap();
    edited.start = sao_paulo(14, 7, 0);
    edited.end = sao_paulo(14, 8, 0);
    calendar.update_occurrence(&first, edited, &sp, NOW).unwrap();
    assert_eq!(
        starts(&occurrences(&calendar)),
        [
            "2026-12-14 07:00",
            "2026-12-15 09:00",
            "2026-12-16 09:00",
            "2026-12-17 09:00"
        ]
    );

    // days: a weekend trip of three days, one week of the series made four days long
    let mut trips = one(
        "DTSTART;VALUE=DATE:20261204\nDTEND;VALUE=DATE:20261207\nRRULE:FREQ=WEEKLY;COUNT=3\nSUMMARY:Viagem",
    );
    let second = between(&trips, &sp, date(2026, 12, 1), date(2027, 1, 1))[1]
        .id
        .clone();
    assert_eq!(second.original, When::Date(date(2026, 12, 11)));
    let mut edited = trips.occurrence_event(&second, &sp).unwrap();
    assert_eq!(
        (edited.start.clone(), edited.end.clone()),
        (When::Date(date(2026, 12, 11)), When::Date(date(2026, 12, 14))),
        "three days from the 11th"
    );
    edited.end = When::Date(date(2026, 12, 15));
    trips.update_occurrence(&second, edited, &sp, NOW).unwrap();
    let found = between(&trips, &sp, date(2026, 12, 1), date(2027, 1, 1));
    assert_eq!(starts(&found), ["2026-12-04", "2026-12-11", "2026-12-18"]);
    assert_eq!(
        trips.days_with_events(2026, 12, &sp),
        [4, 5, 6, 11, 12, 13, 14, 18, 19, 20]
    );
}

#[test]
fn an_occurrence_taken_out_is_an_exception_of_the_series_and_leaves_the_count_alone() {
    let sp = zone("America/Sao_Paulo");
    let mut calendar = series();
    let id = occurrences(&calendar)[1].id.clone();
    assert!(calendar.delete_occurrence(&id, &sp, LATER));
    assert_eq!(
        starts(&occurrences(&calendar)),
        ["2026-12-14 09:00", "2026-12-16 09:00", "2026-12-17 09:00"],
        "the count was four, and is"
    );
    let written = text(&calendar);
    assert!(
        written.contains("EXDATE;TZID=America/Sao_Paulo:20261215T090000\n"),
        "{written}"
    );
    assert!(written.contains("SEQUENCE:5\n"));
    // again: no second exception
    assert!(calendar.delete_occurrence(&id, &sp, LATER));
    assert_eq!(text(&calendar).matches("EXDATE").count(), 1);
    assert_eq!(store(&calendar.to_text()), calendar);
}

#[test]
fn an_occurrence_that_was_replaced_and_is_then_taken_out_does_not_come_back_as_the_series_has_it() {
    let sp = zone("America/Sao_Paulo");
    let mut calendar = series();
    let id = occurrences(&calendar)[1].id.clone();
    let mut edited = calendar.occurrence_event(&id, &sp).unwrap();
    edited.title = "Trocado".into();
    calendar.update_occurrence(&id, edited, &sp, NOW).unwrap();
    // the occurrence as the Painel lists it now
    let listed = occurrences(&calendar)[1].id.clone();
    assert_eq!(listed, id);
    assert!(calendar.delete_occurrence(&listed, &sp, LATER));
    assert_eq!(
        starts(&occurrences(&calendar)),
        ["2026-12-14 09:00", "2026-12-16 09:00", "2026-12-17 09:00"]
    );
    let written = text(&calendar);
    assert_eq!(
        written.matches("RECURRENCE-ID").count(),
        0,
        "the replacement is gone"
    );
    assert_eq!(written.matches("EXDATE").count(), 1);
}

#[test]
fn deleting_an_event_that_does_not_repeat_or_a_whole_series_takes_it_all() {
    let sp = zone("America/Sao_Paulo");
    let mut calendar = many(&[
        "DTSTART:20261214T150000\nSUMMARY:Um",
        "DTSTART:20261215T150000\nSUMMARY:Dois\nRRULE:FREQ=DAILY;COUNT=3",
    ]);
    let single = between(&calendar, &sp, date(2026, 12, 14), date(2026, 12, 15))[0]
        .id
        .clone();
    assert!(
        calendar.delete_occurrence(&single, &sp, NOW),
        "the one occurrence of an event is the event"
    );
    assert_eq!(calendar.len(), 1);
    assert!(calendar.delete_series("test-2"));
    assert!(calendar.is_empty());
    assert!(!calendar.delete_series("test-2"));
    assert!(!calendar.delete_occurrence(&single, &sp, NOW));

    // a series with a replacement goes with it
    let mut calendar = series();
    let id = occurrences(&calendar)[1].id.clone();
    let mut edited = calendar.occurrence_event(&id, &sp).unwrap();
    edited.title = "Trocado".into();
    calendar.update_occurrence(&id, edited, &sp, NOW).unwrap();
    assert!(calendar.delete_series("serie"));
    assert!(calendar.is_empty() && !text(&calendar).contains("VEVENT"));
}

#[test]
fn an_event_that_does_not_repeat_changes_as_a_whole_when_one_occurrence_is_edited() {
    let sp = zone("America/Sao_Paulo");
    let mut calendar = one("DTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Unico");
    let id = occurrences(&calendar)[0].id.clone();
    let mut edited = calendar.occurrence_event(&id, &sp).unwrap();
    edited.title = "Mudado".into();
    calendar.update_occurrence(&id, edited, &sp, NOW).unwrap();
    assert_eq!(calendar.len(), 1);
    assert_eq!(text(&calendar).matches("RECURRENCE-ID").count(), 0);
    assert_eq!(occurrences(&calendar)[0].title, "Mudado");
}

#[test]
fn editing_the_start_or_the_rule_of_a_series_drops_the_replacements_and_exceptions_it_no_longer_matches() {
    let sp = zone("America/Sao_Paulo");
    let prepared = || {
        let mut calendar = series();
        let found = occurrences(&calendar);
        let mut edited = calendar.occurrence_event(&found[1].id, &sp).unwrap();
        edited.title = "Trocado".into();
        calendar
            .update_occurrence(&found[1].id, edited, &sp, NOW)
            .unwrap();
        calendar.delete_occurrence(&found[2].id, &sp, NOW);
        calendar
    };
    // the title alone: the replacement and the exception stay
    let mut calendar = prepared();
    let mut event = calendar.event("serie").unwrap().clone();
    event.title = "Treino novo".into();
    event.location = "Parque".into();
    calendar.update_series(event, LATER).unwrap();
    let titles: Vec<_> = occurrences(&calendar)
        .into_iter()
        .map(|occurrence| occurrence.title)
        .collect();
    assert_eq!(titles, ["Treino novo", "Trocado", "Treino novo"]);
    // the hour: they go, and the series is as the new start says
    let mut calendar = prepared();
    let mut event = calendar.event("serie").unwrap().clone();
    event.start = sao_paulo(14, 10, 0);
    event.end = sao_paulo(14, 11, 0);
    calendar.update_series(event, LATER).unwrap();
    assert_eq!(
        starts(&occurrences(&calendar)),
        [
            "2026-12-14 10:00",
            "2026-12-15 10:00",
            "2026-12-16 10:00",
            "2026-12-17 10:00"
        ]
    );
    // the rule
    let mut calendar = prepared();
    let mut event = calendar.event("serie").unwrap().clone();
    event.repeat = daily(2);
    calendar.update_series(event, LATER).unwrap();
    assert_eq!(
        starts(&occurrences(&calendar)),
        ["2026-12-14 09:00", "2026-12-15 09:00"]
    );
    assert!(!text(&calendar).contains("RECURRENCE-ID") && !text(&calendar).contains("EXDATE"));
}

#[test]
fn an_event_can_start_and_stop_repeating() {
    let sp = zone("America/Sao_Paulo");
    let mut calendar = one("DTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Unico");
    let mut event = calendar.event("test-1").unwrap().clone();
    let mut rule = Rule::new(Freq::Weekly);
    rule.by_day = vec![koema_shell::events::rule::ByDay {
        nth: None,
        day: koema_shell::events::time::Weekday::Monday,
    }];
    rule.count = Some(3);
    event.repeat = Repeat::Rule(rule);
    calendar.update_series(event, NOW).unwrap();
    assert_eq!(
        starts(&occurrences(&calendar)),
        ["2026-12-14 15:00", "2026-12-21 15:00", "2026-12-28 15:00"]
    );
    assert!(text(&calendar).contains("RRULE:FREQ=WEEKLY;COUNT=3;BYDAY=MO\n"));
    let mut event = calendar.event("test-1").unwrap().clone();
    event.repeat = Repeat::None;
    calendar.update_series(event, LATER).unwrap();
    assert_eq!(
        starts(&between(&calendar, &sp, date(2026, 12, 1), date(2027, 1, 1))),
        ["2026-12-14 15:00"]
    );
    assert!(!text(&calendar).contains("RRULE"));
}

#[test]
fn a_repetition_that_is_not_done_is_kept_until_it_is_replaced() {
    let lines =
        "DTSTART:20261214T150000\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1\nSUMMARY:Fechamento";
    let mut calendar = one(lines);
    let mut event = calendar.event("test-1").unwrap().clone();
    assert_eq!(event.repeat, Repeat::Unsupported);
    event.title = "Fechamento do mês".into();
    calendar.update_series(event, NOW).unwrap();
    assert!(
        text(&calendar).contains("RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1\n"),
        "the title changed, the rule is as it was"
    );
    assert_eq!(calendar.event("test-1").unwrap().repeat, Repeat::Unsupported);
    // the Painel gives it a rule of its own: the old line is not written beside it
    let mut event = calendar.event("test-1").unwrap().clone();
    event.repeat = daily(2);
    calendar.update_series(event, LATER).unwrap();
    let written = text(&calendar);
    assert_eq!(written.matches("RRULE").count(), 1);
    assert!(written.contains("RRULE:FREQ=DAILY;COUNT=2\n"));
    assert_eq!(store(&calendar.to_text()), calendar);
    // or none: no line at all
    let mut event = calendar.event("test-1").unwrap().clone();
    event.repeat = Repeat::None;
    calendar.update_series(event, LATER).unwrap();
    assert!(!text(&calendar).contains("RRULE"));
}
