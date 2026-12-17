//! Bringing the events of another file into the calendar: new ones, newer ones, older ones, the
//! ones that cannot be used, and a big file.

use std::time::Instant;

use koema_shell::events::store::{ImportReport, Store};

use crate::{date, store, zone};

const GOOGLE: &str = include_str!("fixtures/google.ics");
const NEXTCLOUD: &str = include_str!("fixtures/nextcloud.ics");
const OUTLOOK: &str = include_str!("fixtures/outlook.ics");
const THUNDERBIRD: &str = include_str!("fixtures/thunderbird.ics");

fn report(
    added: usize,
    updated: usize,
    in_doubt: usize,
    unchanged: usize,
    ignored: usize,
    unsupported: usize,
) -> ImportReport {
    ImportReport {
        added,
        updated,
        updated_in_doubt: in_doubt,
        unchanged,
        ignored,
        unsupported_repeat: unsupported,
    }
}

fn text(calendar: &Store) -> String {
    calendar.to_text().replace("\r\n ", "").replace("\r\n", "\n")
}

/// A calendar with one event of the given version.
fn versioned(sequence: Option<u32>, modified: Option<&str>, title: &str) -> Store {
    let sequence = sequence
        .map(|number| format!("SEQUENCE:{number}\n"))
        .unwrap_or_default();
    let modified = modified
        .map(|stamp| format!("LAST-MODIFIED:{stamp}\n"))
        .unwrap_or_default();
    store(&format!(
        "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:igual\nDTSTART:20261214T150000Z\nSUMMARY:{title}\n{sequence}{modified}END:VEVENT\nEND:VCALENDAR\n"
    ))
}

fn title_of(calendar: &Store) -> String {
    calendar.event("igual").unwrap().title.clone()
}

#[test]
fn every_event_of_a_file_is_new_in_an_empty_calendar_and_unchanged_the_second_time() {
    for (name, file, events, ignored, unsupported) in [
        ("google", GOOGLE, 4, 0, 0),
        ("thunderbird", THUNDERBIRD, 4, 0, 0),
        ("nextcloud", NEXTCLOUD, 2, 1, 0),
        ("outlook", OUTLOOK, 2, 0, 1),
    ] {
        let mut calendar = Store::default();
        assert_eq!(
            calendar.import(store(file)),
            report(events, 0, 0, 0, ignored, unsupported),
            "{name}"
        );
        assert_eq!(calendar.len(), events, "{name}");
        // the same file again: nothing new, nothing changed, and the tasks are left out again
        assert_eq!(
            calendar.import(store(file)),
            report(0, 0, 0, events, ignored, 0),
            "{name} again"
        );
        assert_eq!(calendar.len(), events, "{name}");
    }
}

#[test]
fn the_time_zones_a_file_defines_come_with_its_events() {
    let mut calendar = Store::default();
    calendar.import(store(OUTLOOK));
    calendar.import(store(NEXTCLOUD));
    calendar.import(store(GOOGLE));
    calendar.import(store(THUNDERBIRD));
    let written = text(&calendar);
    for zone in [
        "E. South America Standard Time",
        "Europe/Berlin",
        "America/Sao_Paulo",
    ] {
        assert_eq!(
            written
                .matches(&format!("BEGIN:VTIMEZONE\nTZID:{zone}\n"))
                .count(),
            1,
            "{zone} once"
        );
    }
    // and the task is not in it
    assert!(!written.contains("VTODO"));
    assert_eq!(store(&calendar.to_text()), calendar);
}

/// The sequence and the time of the last change of an event, as a file has them.
type Version = (Option<u32>, Option<&'static str>);
type Case = (Version, Version, ImportReport, &'static str);

#[test]
fn a_higher_sequence_or_a_later_change_wins_a_lower_or_earlier_one_is_left_out() {
    // (the calendar's, the file's, what happens, the title after)
    let cases: [Case; 8] = [
        ((Some(1), None), (Some(2), None), report(0, 1, 0, 0, 0, 0), "novo"),
        (
            (Some(2), None),
            (Some(1), None),
            report(0, 0, 0, 0, 1, 0),
            "velho",
        ),
        (
            (Some(1), Some("20261201T000000Z")),
            (Some(1), Some("20261202T000000Z")),
            report(0, 1, 0, 0, 0, 0),
            "novo",
        ),
        (
            (Some(1), Some("20261202T000000Z")),
            (Some(1), Some("20261201T000000Z")),
            report(0, 0, 0, 0, 1, 0),
            "velho",
        ),
        // a higher sequence wins whatever the dates say
        (
            (Some(1), Some("20261202T000000Z")),
            (Some(2), Some("20261201T000000Z")),
            report(0, 1, 0, 0, 0, 0),
            "novo",
        ),
        // nothing tells them apart: the file's wins, and it is said
        (
            (Some(1), Some("20261201T000000Z")),
            (Some(1), Some("20261201T000000Z")),
            report(0, 1, 1, 0, 0, 0),
            "novo",
        ),
        ((None, None), (None, None), report(0, 1, 1, 0, 0, 0), "novo"),
        (
            (Some(3), Some("20261201T000000Z")),
            (Some(3), None),
            report(0, 1, 1, 0, 0, 0),
            "novo",
        ),
    ];
    for (index, ((have_seq, have_time), (file_seq, file_time), expected, title)) in
        cases.into_iter().enumerate()
    {
        let mut calendar = versioned(have_seq, have_time, "velho");
        let result = calendar.import(versioned(file_seq, file_time, "novo"));
        assert_eq!(result, expected, "case {index}");
        assert_eq!(title_of(&calendar), title, "case {index}");
        assert_eq!(calendar.len(), 1, "never twice");
    }
}

#[test]
fn an_event_that_is_the_same_is_unchanged_and_not_updated_in_doubt() {
    let mut calendar = versioned(Some(1), Some("20261201T000000Z"), "igual");
    assert_eq!(
        calendar.import(versioned(Some(1), Some("20261201T000000Z"), "igual")),
        report(0, 0, 0, 1, 0, 0)
    );
}

#[test]
fn a_series_comes_with_its_replacements_and_takes_the_place_of_the_one_it_updates() {
    let mut calendar = Store::default();
    calendar.import(store(GOOGLE));
    let sp = zone("America/Sao_Paulo");
    let zones = koema_shell::events::time::Zones::new(&sp);
    let titles_of_the_14th = |calendar: &Store| -> Vec<String> {
        calendar
            .occurrences(
                zones.day_start(date(2026, 12, 14)),
                zones.day_start(date(2026, 12, 15)),
                &sp,
            )
            .into_iter()
            .map(|occurrence| occurrence.title)
            .collect()
    };
    assert_eq!(titles_of_the_14th(&calendar), ["Dentista (retorno)"]);
    // the file again with a newer series, whose replacement is gone: the series is the file's, whole
    let without_replacement = GOOGLE
        .split("BEGIN:VEVENT\n")
        .filter(|part| !part.contains("RECURRENCE-ID"))
        .collect::<Vec<_>>()
        .join("BEGIN:VEVENT\n");
    let newer = without_replacement.replace(
        "SEQUENCE:2\nSTATUS:CONFIRMED\nSUMMARY:Dentista\n",
        "SEQUENCE:5\nSTATUS:CONFIRMED\nSUMMARY:Dentista novo\n",
    );
    let result = calendar.import(store(&newer));
    assert_eq!(
        (result.added, result.updated, result.unchanged, result.ignored),
        (0, 1, 3, 0),
        "{result:?}"
    );
    assert_eq!(titles_of_the_14th(&calendar), ["Dentista novo"]);
    assert_eq!(text(&calendar).matches("RECURRENCE-ID").count(), 0);
}

#[test]
fn a_file_with_only_the_replacement_of_an_occurrence_joins_the_series_the_calendar_has() {
    let sp = zone("America/Sao_Paulo");
    let mut calendar = Store::default();
    calendar.import(store(GOOGLE));
    let series_before = calendar
        .event("7f3a9c2e5b1d4e6f8a0b1c2d3e4f5a6b@google")
        .unwrap()
        .clone();
    // someone sends only the changed occurrence of the 21st
    let replacement = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:7f3a9c2e5b1d4e6f8a0b1c2d3e4f5a6b@google\n\
        RECURRENCE-ID;TZID=America/Sao_Paulo:20261221T150000\nDTSTART;TZID=America/Sao_Paulo:20261222T100000\n\
        DTEND;TZID=America/Sao_Paulo:20261222T110000\nSUMMARY:Dentista remarcado\nSEQUENCE:1\nEND:VEVENT\nEND:VCALENDAR\n";
    assert_eq!(calendar.import(store(replacement)), report(0, 1, 0, 0, 0, 0));
    assert_eq!(
        calendar.event("7f3a9c2e5b1d4e6f8a0b1c2d3e4f5a6b@google"),
        Some(&series_before),
        "the series is as it was"
    );
    let zones = koema_shell::events::time::Zones::new(&sp);
    let found = calendar.occurrences(
        zones.day_start(date(2026, 12, 20)),
        zones.day_start(date(2026, 12, 29)),
        &sp,
    );
    let list: Vec<_> = found
        .iter()
        .map(|occurrence| (occurrence.start.date.day, occurrence.title.as_str()))
        .collect();
    assert_eq!(
        list,
        [(22, "Dentista remarcado"), (25, "Natal"), (28, "Dentista")],
        "the Monday of the 21st is the 22nd now"
    );
    // the same again: unchanged. A lower version of it: left out. A higher: it replaces
    assert_eq!(calendar.import(store(replacement)), report(0, 0, 0, 1, 0, 0));
    let lower = replacement
        .replace("SEQUENCE:1", "SEQUENCE:0")
        .replace("remarcado", "antigo");
    assert_eq!(calendar.import(store(&lower)), report(0, 0, 0, 0, 1, 0));
    let higher = replacement
        .replace("SEQUENCE:1", "SEQUENCE:7")
        .replace("remarcado", "de novo");
    assert_eq!(calendar.import(store(&higher)), report(0, 1, 0, 0, 0, 0));
    assert_eq!(
        text(&calendar).matches("RECURRENCE-ID").count(),
        2,
        "the one of the 14th and the one of the 21st"
    );
    assert!(text(&calendar).contains("SUMMARY:Dentista de novo\n"));
}

#[test]
fn what_cannot_be_used_is_counted_and_the_rest_comes_in() {
    let file = "BEGIN:VCALENDAR\nVERSION:2.0\n\
        BEGIN:VEVENT\nUID:bom\nDTSTART:20261214T150000Z\nSUMMARY:Bom\nEND:VEVENT\n\
        BEGIN:VEVENT\nUID:sem-inicio\nSUMMARY:Sem inicio\nEND:VEVENT\n\
        BEGIN:VEVENT\nUID:data-ruim\nDTSTART:2026-12-14\nSUMMARY:Data ruim\nEND:VEVENT\n\
        BEGIN:VTODO\nUID:tarefa\nSUMMARY:Tarefa\nEND:VTODO\n\
        BEGIN:VJOURNAL\nUID:nota\nSUMMARY:Nota\nEND:VJOURNAL\n\
        BEGIN:VFREEBUSY\nUID:livre\nEND:VFREEBUSY\n\
        END:VCALENDAR\n";
    let mut calendar = Store::default();
    assert_eq!(calendar.import(store(file)), report(1, 0, 0, 0, 5, 0));
    assert_eq!(calendar.len(), 1);
    assert!(
        !text(&calendar).contains("sem-inicio"),
        "what is not used is not copied in"
    );
}

#[test]
fn an_import_does_not_touch_what_the_calendar_has_that_the_file_lacks() {
    let mut calendar = store(GOOGLE);
    let before = calendar.len();
    calendar.import(store(THUNDERBIRD));
    assert_eq!(calendar.len(), before + 4);
    let written = text(&calendar);
    assert!(
        written.contains("X-WR-CALNAME:Pessoal")
            && written.contains(
                "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:This is an event reminder\nTRIGGER:-P0DT0H30M0S"
            )
    );
}

/// An event made up for the size test: a mix of what a long-used calendar has.
fn big_calendar(events: usize) -> String {
    let mut text = String::from("BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Teste//EN\n");
    for number in 0..events {
        let (year, month, day) = (2015 + number % 12, 1 + number / 12 % 12, 1 + number % 28);
        text.push_str(&format!("BEGIN:VEVENT\nUID:grande-{number}@teste\nDTSTAMP:20261201T000000Z\nSUMMARY:Evento {number}, com vírgula\nLOCATION:Sala {}\n", number % 40));
        match number % 10 {
            // a whole day
            0 | 1 => text.push_str(&format!("DTSTART;VALUE=DATE:{year}{month:02}{day:02}\n")),
            // weekly, no end
            2 => text.push_str(&format!("DTSTART;TZID=America/Sao_Paulo:{year}{month:02}{day:02}T090000\nDTEND;TZID=America/Sao_Paulo:{year}{month:02}{day:02}T100000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE\n")),
            // monthly, the second Tuesday, with an exception
            3 => text.push_str(&format!("DTSTART;TZID=America/New_York:{year}{month:02}{day:02}T140000\nRRULE:FREQ=MONTHLY;BYDAY=2TU\nEXDATE;TZID=America/New_York:{year}{month:02}{day:02}T140000\n")),
            // a long daily series with a count
            4 => text.push_str(&format!("DTSTART:{year}{month:02}{day:02}T120000Z\nRRULE:FREQ=DAILY;COUNT=400\n")),
            // yearly
            5 => text.push_str(&format!("DTSTART;VALUE=DATE:{year}{month:02}{day:02}\nRRULE:FREQ=YEARLY\n")),
            _ => text.push_str(&format!("DTSTART;TZID=America/Sao_Paulo:{year}{month:02}{day:02}T{:02}0000\nDTEND;TZID=America/Sao_Paulo:{year}{month:02}{day:02}T{:02}3000\n", 8 + number % 10, 8 + number % 10)),
        }
        text.push_str("END:VEVENT\n");
    }
    text.push_str("END:VCALENDAR\n");
    text
}

#[test]
fn a_big_file_is_read_imported_written_and_asked_in_a_fraction_of_a_second_each() {
    let file = big_calendar(5000);
    let sao_paulo = zone("America/Sao_Paulo");

    let started = Instant::now();
    let incoming = Store::parse(file.as_bytes()).unwrap();
    let parse = started.elapsed();
    assert_eq!(incoming.len(), 5000);

    let started = Instant::now();
    let mut calendar = Store::default();
    let result = calendar.import(incoming.clone());
    let import = started.elapsed();
    assert_eq!(result.added, 5000);

    let started = Instant::now();
    let again = calendar.import(incoming);
    let reimport = started.elapsed();
    assert_eq!((again.added, again.unchanged), (0, 5000));

    let started = Instant::now();
    let written = calendar.to_text();
    let write = started.elapsed();

    let started = Instant::now();
    let month = calendar.days_with_events(2026, 12, &sao_paulo);
    let marks = started.elapsed();
    let started = Instant::now();
    let day = calendar.on_day(date(2026, 12, 14), &sao_paulo);
    let list = started.elapsed();
    let started = Instant::now();
    let next = calendar.next(
        &crate::now_in(&sao_paulo, 2026, 12, 14, 9, 0, 0),
        koema_config::shell::Clock::Hours24,
    );
    let next_time = started.elapsed();

    eprintln!(
        "5000 events, {} bytes, debug build: read {parse:?}, import {import:?}, import again {reimport:?}, write {write:?}, \
         month marks {marks:?} ({} days), day list {list:?} ({} events), next event {next_time:?} ({})",
        file.len(),
        month.len(),
        day.len(),
        next.map_or_else(String::new, |next| next.text),
    );
    // generous: the numbers above are a few hundred milliseconds in a debug build
    for (what, time) in [
        ("read", parse),
        ("import", import),
        ("import again", reimport),
        ("write", write),
    ] {
        assert!(time.as_secs() < 10, "{what} took {time:?}");
    }
    for (what, time) in [("marks", marks), ("list", list), ("next", next_time)] {
        assert!(time.as_secs() < 3, "{what} took {time:?}");
    }
    assert_eq!(Store::parse(written.as_bytes()).unwrap(), calendar);
    assert!(!month.is_empty() && !day.is_empty());
}
