//! The file: what an event is read as, what is written back, and that nothing the model does not
//! know is lost on the way. The fixtures are what Google Calendar, Thunderbird, Nextcloud and
//! Outlook write, by hand, with made-up people.

use koema_shell::events::{
    event::{Event, Repeat},
    rule::Freq,
    store::Store,
    time::{Civil, When, Zone},
};

use crate::{civil, date, one, store, utc};

const GOOGLE: &str = include_str!("fixtures/google.ics");
const THUNDERBIRD: &str = include_str!("fixtures/thunderbird.ics");
const NEXTCLOUD: &str = include_str!("fixtures/nextcloud.ics");
const OUTLOOK: &str = include_str!("fixtures/outlook.ics");

/// The fixtures with the names of the programs.
fn fixtures() -> [(&'static str, &'static str); 4] {
    [
        ("google", GOOGLE),
        ("thunderbird", THUNDERBIRD),
        ("nextcloud", NEXTCLOUD),
        ("outlook", OUTLOOK),
    ]
}

/// The text with the folds undone and the ends of line as `\n`, to look for a line in.
fn unfolded(text: &str) -> String {
    text.replace("\r\n ", "").replace("\r\n", "\n")
}

fn event<'a>(store: &'a Store, uid_part: &str) -> &'a Event {
    store
        .events()
        .find(|event| event.uid.contains(uid_part))
        .unwrap_or_else(|| panic!("no event {uid_part}"))
}

fn sao_paulo(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> When {
    When::Time(
        civil(year, month, day, hour, minute),
        Zone::Named("America/Sao_Paulo".into()),
    )
}

#[test]
fn what_the_programs_write_is_read_written_and_read_the_same() {
    for (name, text) in fixtures() {
        let first = store(text);
        let written = first.to_text();
        let second = store(&written);
        assert_eq!(first, second, "{name}: read, written and read again");
        assert_eq!(second.to_text(), written, "{name}: written the same twice");
        // CRLF, as those programs write it
        assert_eq!(store(&text.replace('\n', "\r\n")), first, "{name}: with CRLF");
        // what is written is CRLF all through and folded at 75 octets
        assert_eq!(
            written.matches('\n').count(),
            written.matches("\r\n").count(),
            "{name}"
        );
        assert!(written.split("\r\n").all(|line| line.len() <= 75), "{name}");
    }
}

#[test]
fn nothing_the_model_does_not_know_is_lost_on_the_way_back() {
    // the lines of each fixture that are not an event's own title, time and place
    let kept: [(&str, &[&str]); 4] = [
        (
            "google",
            &[
                "METHOD:PUBLISH",
                "X-WR-CALNAME:Pessoal",
                "X-WR-TIMEZONE:America/Sao_Paulo",
                "BEGIN:VTIMEZONE\nTZID:America/Sao_Paulo\nX-LIC-LOCATION:America/Sao_Paulo\nBEGIN:STANDARD\nTZOFFSETFROM:-0300\nTZOFFSETTO:-0300\nTZNAME:-03\nDTSTART:19700101T000000\nEND:STANDARD\nEND:VTIMEZONE",
                "STATUS:CONFIRMED",
                "TRANSP:OPAQUE",
                "TRANSP:TRANSPARENT",
                "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:This is an event reminder\nTRIGGER:-P0DT0H30M0S\nEND:VALARM",
            ],
        ),
        (
            "thunderbird",
            &[
                "X-MOZ-GENERATION:1",
                "TRANSP:TRANSPARENT",
                "BEGIN:VALARM\nACTION:DISPLAY\nTRIGGER;VALUE=DURATION:-PT15M\nDESCRIPTION:Default Mozilla Description\nX-MOZ-LASTACK:20261208T125500Z\nEND:VALARM",
                "BEGIN:VTIMEZONE\nTZID:America/Sao_Paulo",
            ],
        ),
        (
            "nextcloud",
            &[
                "ORGANIZER;CN=Maria:mailto:maria@exemplo",
                "ATTENDEE;CN=Joao;PARTSTAT=ACCEPTED;ROLE=REQ-PARTICIPANT:mailto:joao@exemplo",
                "ATTENDEE;CN=\"Silva, Pedro\";PARTSTAT=NEEDS-ACTION:mailto:pedro@exemplo",
                "CLASS:PUBLIC",
                "URL:https://cloud.example.com/apps/calendar/event/1",
                "RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU",
                "TZNAME:CEST",
                "BEGIN:VTODO\nUID:todo-1\nDTSTAMP:20261201T090000Z\nSUMMARY:Comprar presentes\nSTATUS:NEEDS-ACTION\nEND:VTODO",
            ],
        ),
        (
            "outlook",
            &[
                "X-CALSTART:20261201T000000",
                "X-CALEND:20270101T000000",
                "X-WR-RELCALID:{0000002E-5F6A-4C7B-9D8E-11111111}",
                "X-WR-CALNAME:Calendário",
                "BEGIN:VTIMEZONE\nTZID:E. South America Standard Time",
                "CLASS:PUBLIC",
                "PRIORITY:5",
                "X-MICROSOFT-CDO-BUSYSTATUS:BUSY",
                "RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
                "BEGIN:VALARM\nTRIGGER:-PT15M\nACTION:DISPLAY\nDESCRIPTION:Reminder\nEND:VALARM",
            ],
        ),
    ];
    for (name, lines) in kept {
        let text = fixtures()
            .into_iter()
            .find(|(known, _)| *known == name)
            .unwrap()
            .1;
        let written = unfolded(&store(text).to_text());
        for line in lines {
            assert!(written.contains(line), "{name} lost {line:?}\n{written}");
        }
    }
}

#[test]
fn google_calendar_events_are_read_as_what_they_are() {
    let google = store(GOOGLE);
    assert_eq!(
        google.len(),
        4,
        "the replacement of one Dentista is part of its series"
    );
    let dentist = event(&google, "7f3a9c2e");
    assert_eq!(dentist.title, "Dentista");
    assert_eq!(dentist.location, "Clínica Sorriso, Rua das Flores 100, São Paulo");
    assert_eq!(
        dentist.notes, "Levar os exames\nTrazer documento com foto, cartao do convenio e a receita antiga.",
        "the second line of the fold keeps its own space"
    );
    assert_eq!(
        (dentist.start.clone(), dentist.end.clone()),
        (sao_paulo(2026, 12, 7, 15, 0), sao_paulo(2026, 12, 7, 16, 0))
    );
    assert_eq!(dentist.sequence, 2);
    assert_eq!(dentist.created, Some(utc(2026, 11, 10, 10, 15, 0)));
    assert_eq!(dentist.modified, Some(utc(2026, 11, 12, 8, 30, 0)));
    let Repeat::Rule(rule) = &dentist.repeat else {
        panic!("a rule")
    };
    assert_eq!(
        (rule.freq, rule.to_text().as_str()),
        (Freq::Weekly, "FREQ=WEEKLY;BYDAY=MO")
    );

    let christmas = event(&google, "natal2026");
    assert_eq!(
        (christmas.start.clone(), christmas.end.clone()),
        (When::Date(date(2026, 12, 25)), When::Date(date(2026, 12, 26)))
    );
    assert_eq!(
        (
            christmas.title.as_str(),
            christmas.location.as_str(),
            christmas.notes.as_str()
        ),
        ("Natal", "", "")
    );

    let webinar = event(&google, "webinar-1");
    assert_eq!(
        webinar.title, "Webinar de planejamento financeiro e investimentos para o ano de 2027",
        "a fold in the middle of a word"
    );
    assert_eq!(
        webinar.notes,
        "Link: https://example.com/webinar/1234567890123456789012345678901234567890\nSenha: 123456"
    );
    assert_eq!(webinar.start, When::Time(civil(2026, 12, 16, 21, 30), Zone::Utc));

    let birthday = event(&google, "aniversario-ana");
    assert_eq!(birthday.start, When::Date(date(1990, 3, 14)));
    assert_eq!(
        birthday.repeat.clone(),
        Repeat::Rule(koema_shell::events::rule::Rule::new(Freq::Yearly))
    );
}

#[test]
fn thunderbird_nextcloud_and_outlook_events_are_read_as_what_they_are() {
    let thunderbird = store(THUNDERBIRD);
    assert_eq!(thunderbird.len(), 4);
    let coffee = event(&thunderbird, "00000004");
    assert_eq!(
        coffee.start,
        When::Time(civil(2026, 12, 10, 13, 30), Zone::Floating),
        "no zone: the machine's own"
    );
    assert_eq!(coffee.end, When::Time(civil(2026, 12, 10, 14, 0), Zone::Floating));
    let Repeat::Rule(rule) = &event(&thunderbird, "00000002").repeat else {
        panic!("a rule")
    };
    assert_eq!(rule.to_text(), "FREQ=MONTHLY;BYDAY=2TU");
    let Repeat::Rule(rule) = &event(&thunderbird, "6d3c7f9e").repeat else {
        panic!("a rule")
    };
    assert_eq!(rule.to_text(), "FREQ=WEEKLY;BYDAY=TU,TH");

    let nextcloud = store(NEXTCLOUD);
    assert_eq!(nextcloud.len(), 2, "the task is kept but is not an event");
    let standup = event(&nextcloud, "0b4f5e2c-6d1a-4a37-8f0e-9c2d3b4a");
    assert_eq!(
        standup.start,
        When::Time(civil(2026, 12, 15, 9, 0), Zone::Named("Europe/Berlin".into()))
    );
    assert_eq!(
        standup.exceptions,
        [When::Time(
            civil(2026, 12, 17, 9, 0),
            Zone::Named("Europe/Berlin".into())
        )]
    );
    let recess = event(&nextcloud, "3b4b");
    assert_eq!(
        (recess.start.clone(), recess.end.clone()),
        (When::Date(date(2026, 12, 24)), When::Date(date(2026, 12, 28)))
    );

    let outlook = store(OUTLOOK);
    let close = event(&outlook, "AAAAAAAA");
    assert_eq!(close.repeat, Repeat::Unsupported);
    assert_eq!(close.title, "Fechar o caixa");
    assert_eq!(
        close.start,
        When::Time(
            civil(2026, 12, 31, 17, 0),
            Zone::Named("E. South America Standard Time".into())
        )
    );
    let party = event(&outlook, "BBBBBBBB");
    assert_eq!(
        (party.start.clone(), party.end.clone()),
        (
            When::Time(civil(2026, 12, 18, 20, 0), Zone::Utc),
            When::Time(civil(2026, 12, 18, 23, 0), Zone::Utc)
        )
    );
}

#[test]
fn the_end_of_an_event_comes_from_the_end_the_duration_or_neither() {
    // (the lines of the event, its end)
    let utc_time = |h: u8, m: u8| When::Time(civil(2026, 12, 14, h, m), Zone::Utc);
    for (lines, end) in [
        (
            "DTSTART:20261214T150000Z\nDTEND:20261214T163000Z",
            utc_time(16, 30),
        ),
        ("DTSTART:20261214T150000Z\nDURATION:PT1H30M", utc_time(16, 30)),
        ("DTSTART:20261214T150000Z\nDURATION:PT45M", utc_time(15, 45)),
        ("DTSTART:20261214T150000Z\nDURATION:PT0S", utc_time(15, 0)),
        (
            "DTSTART:20261214T150000Z\nDURATION:P1DT2H",
            When::Time(civil(2026, 12, 15, 17, 0), Zone::Utc),
        ),
        (
            "DTSTART:20261214T150000Z\nDURATION:P2W",
            When::Time(civil(2026, 12, 28, 15, 0), Zone::Utc),
        ),
        ("DTSTART:20261214T150000Z", utc_time(15, 0)),
        (
            "DTSTART:20261214T150000Z\nDTEND:20261214T140000Z",
            utc_time(15, 0),
        ),
        ("DTSTART;VALUE=DATE:20261214", When::Date(date(2026, 12, 15))),
        (
            "DTSTART;VALUE=DATE:20261214\nDTEND;VALUE=DATE:20261214",
            When::Date(date(2026, 12, 15)),
        ),
        (
            "DTSTART;VALUE=DATE:20261214\nDTEND;VALUE=DATE:20261217",
            When::Date(date(2026, 12, 17)),
        ),
        (
            "DTSTART;VALUE=DATE:20261214\nDURATION:P3D",
            When::Date(date(2026, 12, 17)),
        ),
        (
            "DTSTART;VALUE=DATE:20261214\nDURATION:P1W",
            When::Date(date(2026, 12, 21)),
        ),
        (
            "DTSTART;VALUE=DATE:20261231\nDTEND;VALUE=DATE:20261230",
            When::Date(date(2027, 1, 1)),
        ),
    ] {
        let one = one(lines);
        let event = one
            .events()
            .next()
            .unwrap_or_else(|| panic!("{lines:?} is not an event"));
        assert_eq!(event.end, end, "{lines:?}");
    }
    // an end that is not the kind of the start is not an event the Painel shows, and is kept
    for lines in [
        "DTSTART:20261214T150000Z\nDTEND;VALUE=DATE:20261215",
        "DTSTART;VALUE=DATE:20261214\nDTEND:20261215T150000Z",
        "DTSTART:20261214T150000Z\nDURATION:garbage",
        "DTSTART:garbage",
        "DTSTART:20261232T150000Z",
        "DTSTART:20261214T250000Z",
        "SUMMARY:sem inicio",
    ] {
        let one = one(lines);
        assert!(one.is_empty(), "{lines:?}");
        assert!(
            unfolded(&one.to_text()).contains("BEGIN:VEVENT\nUID:test-1"),
            "{lines:?} is still in the file"
        );
    }
}

#[test]
fn the_three_forms_of_time_and_the_day_are_read_and_written() {
    // (the line, how it is read, how it is written)
    for (line, when, written) in [
        (
            "DTSTART:20261214T150000Z",
            When::Time(civil(2026, 12, 14, 15, 0), Zone::Utc),
            "DTSTART:20261214T150000Z",
        ),
        (
            "DTSTART:20261214T150000",
            When::Time(civil(2026, 12, 14, 15, 0), Zone::Floating),
            "DTSTART:20261214T150000",
        ),
        (
            "DTSTART;TZID=America/Sao_Paulo:20261214T150000",
            sao_paulo(2026, 12, 14, 15, 0),
            "DTSTART;TZID=America/Sao_Paulo:20261214T150000",
        ),
        (
            "DTSTART;TZID=\"America/Sao_Paulo\":20261214T150000",
            sao_paulo(2026, 12, 14, 15, 0),
            "DTSTART;TZID=America/Sao_Paulo:20261214T150000",
        ),
        (
            "DTSTART;VALUE=DATE-TIME;TZID=Asia/Kolkata:20261214T150000",
            When::Time(civil(2026, 12, 14, 15, 0), Zone::Named("Asia/Kolkata".into())),
            "DTSTART;TZID=Asia/Kolkata:20261214T150000",
        ),
        (
            "DTSTART;VALUE=DATE:20261214",
            When::Date(date(2026, 12, 14)),
            "DTSTART;VALUE=DATE:20261214",
        ),
        (
            "DTSTART:20261214",
            When::Date(date(2026, 12, 14)),
            "DTSTART;VALUE=DATE:20261214",
        ),
        // a leap second is the last of the minute; a Z on a zoned time is UTC
        (
            "DTSTART:20261231T235960Z",
            When::Time(Civil::new(date(2026, 12, 31), 23, 59, 59).unwrap(), Zone::Utc),
            "DTSTART:20261231T235959Z",
        ),
        (
            "DTSTART;TZID=Asia/Kolkata:20261214T150000Z",
            When::Time(civil(2026, 12, 14, 15, 0), Zone::Utc),
            "DTSTART:20261214T150000Z",
        ),
    ] {
        let one = one(line);
        let event = one.events().next().unwrap_or_else(|| panic!("{line}"));
        assert_eq!(event.start, when, "{line}");
        assert!(
            unfolded(&one.to_text()).contains(&format!("\n{written}\n")),
            "{line} is written as {written}\n{}",
            one.to_text()
        );
    }
}

#[test]
fn numbers_made_to_break_a_program_are_an_event_kept_and_not_shown_or_a_rule_not_done() {
    // a length or a day out of the calendar: not an event the Painel shows, every line kept
    for lines in [
        "DTSTART:20261214T150000Z\nDURATION:P9223372036854775807W",
        "DTSTART:20261214T150000Z\nDURATION:PT9223372036854775807S",
        "DTSTART:20261214T150000Z\nDURATION:P106751991167301D",
        "DTSTART:20261214T150000Z\nDURATION:P99999999D",
        "DTSTART:20261214T150000Z\nDURATION:P99999999999999999999D",
        "DTSTART;VALUE=DATE:99991231",
        "DTSTART:99991231T235959Z\nDURATION:PT1S",
        "DTSTART:00010101T000000Z\nDURATION:-PT1S",
    ] {
        let hostile = one(lines);
        assert!(hostile.is_empty(), "{lines:?}");
        assert!(
            unfolded(&hostile.to_text()).contains("UID:test-1\n"),
            "{lines:?} is still in the file"
        );
        assert_eq!(store(&hostile.to_text()), hostile);
    }
    // the last day, with its end inside the calendar, is an event, and writes and reads again
    let last = one("DTSTART;VALUE=DATE:99991230");
    assert_eq!(last.len(), 1);
    assert_eq!(store(&last.to_text()), last);
    // a rule with an interval the calendar cannot hold is not done: the first occurrence only, at once
    for rule in [
        "FREQ=YEARLY;INTERVAL=2147483648",
        "FREQ=DAILY;INTERVAL=4294967295",
        "FREQ=MONTHLY;INTERVAL=100001",
    ] {
        let calendar = one(&format!("DTSTART:20261214T090000\nRRULE:{rule}"));
        assert_eq!(
            calendar.events().next().unwrap().repeat,
            Repeat::Unsupported,
            "{rule}"
        );
        let found = crate::between(&calendar, &crate::zone("UTC"), date(2026, 1, 1), date(9999, 1, 1));
        assert_eq!(crate::starts(&found), ["2026-12-14 09:00"], "{rule}");
    }
    // and the biggest there is ends too
    let calendar = one("DTSTART:20261214T090000\nRRULE:FREQ=YEARLY;INTERVAL=100000");
    assert_eq!(
        crate::between(&calendar, &crate::zone("UTC"), date(1, 1, 1), date(9999, 12, 31)).len(),
        1
    );
}

#[test]
fn an_event_with_no_title_is_written_with_no_title_and_read_so() {
    let mut calendar = Store::default();
    calendar
        .add(Event::new(
            "",
            When::Date(date(2026, 12, 14)),
            When::Date(date(2026, 12, 15)),
            0,
        ))
        .unwrap();
    assert!(!unfolded(&calendar.to_text()).contains("SUMMARY"));
    assert_eq!(store(&calendar.to_text()), calendar);
}

#[test]
fn an_empty_calendar_is_empty_and_writes_a_calendar() {
    for text in ["", "\n\n  \n", "BEGIN:VCALENDAR\nVERSION:2.0\nEND:VCALENDAR\n"] {
        let empty = store(text);
        assert!(empty.is_empty(), "{text:?}");
        assert_eq!(empty.len(), 0);
        let written = empty.to_text();
        assert!(
            written.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:")
                && written.ends_with("END:VCALENDAR\r\n"),
            "{written}"
        );
        assert_eq!(store(&written), empty);
    }
}

#[test]
fn an_event_that_repeats_in_a_way_that_is_not_done_keeps_every_line_of_it() {
    // (the lines of repetition, whether the event shows as repeating in a way not done)
    for (lines, unsupported) in [
        ("RRULE:FREQ=WEEKLY;BYDAY=MO", false),
        ("RRULE:FREQ=MONTHLY;BYSETPOS=-1;BYDAY=MO,TU,WE,TH,FR", true),
        ("RRULE:FREQ=WEEKLY;BYDAY=MO\nRDATE:20261220T150000Z", true),
        ("RDATE:20261220T150000Z,20261221T150000Z", true),
        ("RRULE:FREQ=DAILY;COUNT=3\nRRULE:FREQ=WEEKLY", true),
        ("RRULE:FREQ=WEEKLY;BYDAY=MO\nEXRULE:FREQ=WEEKLY;BYDAY=TU", true),
        ("RRULE:nonsense", true),
    ] {
        let one = one(&format!("DTSTART:20261214T150000Z\n{lines}"));
        let event = one.events().next().unwrap();
        assert_eq!(event.repeat == Repeat::Unsupported, unsupported, "{lines}");
        let written = unfolded(&one.to_text());
        for line in lines.split('\n') {
            assert_eq!(
                written.matches(&format!("\n{line}\n")).count(),
                1,
                "{line} once in\n{written}"
            );
        }
        assert_eq!(store(&written), one, "{lines}");
    }
}

#[test]
fn a_cancelled_event_and_the_status_of_the_others_are_kept() {
    let one = one("DTSTART:20261214T150000Z\nSTATUS:CANCELLED");
    assert!(one.events().next().unwrap().cancelled);
    assert!(unfolded(&one.to_text()).contains("\nSTATUS:CANCELLED\n"));
    let tentative = self::one("DTSTART:20261214T150000Z\nSTATUS:TENTATIVE");
    assert!(!tentative.events().next().unwrap().cancelled);
    assert!(unfolded(&tentative.to_text()).contains("\nSTATUS:TENTATIVE\n"));
}

#[test]
fn an_event_without_a_uid_gets_one_that_is_the_same_each_time_it_is_read() {
    let text = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20261214T150000Z\nSUMMARY:Sem UID\nEND:VEVENT\nEND:VCALENDAR\n";
    let (first, second) = (store(text), store(text));
    let uid = first.events().next().unwrap().uid.clone();
    assert!(uid.ends_with("@koema-import"));
    assert_eq!(second.events().next().unwrap().uid, uid);
    let other = store(&text.replace("Sem UID", "Outro"));
    assert_ne!(other.events().next().unwrap().uid, uid);
    // and once written it is the event's own
    assert!(first.to_text().contains(&format!("UID:{uid}")));
}

#[test]
fn two_events_with_the_same_uid_are_both_kept_the_second_under_another_name() {
    let text = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:igual\nDTSTART:20261214T150000Z\nSUMMARY:Primeiro\nEND:VEVENT\n\
                BEGIN:VEVENT\nUID:igual\nDTSTART:20261215T150000Z\nSUMMARY:Segundo\nEND:VEVENT\nEND:VCALENDAR\n";
    let both = store(text);
    assert_eq!(both.len(), 2);
    let titles: Vec<_> = both
        .events()
        .map(|event| (event.uid.as_str(), event.title.as_str()))
        .collect();
    assert_eq!(titles, [("igual", "Primeiro"), ("igual#2", "Segundo")]);
    assert_eq!(store(&both.to_text()), both);
}

#[test]
fn an_event_that_replaces_an_occurrence_of_a_series_the_file_does_not_have_is_an_event_of_its_own() {
    let text = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:so-a-troca\nRECURRENCE-ID;TZID=America/Sao_Paulo:20261214T150000\n\
                DTSTART;TZID=America/Sao_Paulo:20261214T170000\nDTEND;TZID=America/Sao_Paulo:20261214T180000\nSUMMARY:Remarcado\nEND:VEVENT\nEND:VCALENDAR\n";
    let lone = store(text);
    assert_eq!(lone.len(), 1);
    let event = lone.events().next().unwrap();
    assert_eq!(event.recurrence_id, Some(sao_paulo(2026, 12, 14, 15, 0)));
    assert_eq!(store(&lone.to_text()), lone);
    let occurrences = crate::between(
        &lone,
        &crate::zone("America/Sao_Paulo"),
        date(2026, 12, 14),
        date(2026, 12, 15),
    );
    assert_eq!(crate::starts(&occurrences), ["2026-12-14 17:00"]);
}

#[test]
fn the_time_zone_a_second_file_defines_is_not_defined_twice() {
    // Google and Thunderbird each describe America/Sao_Paulo in their own words
    let both = store(&format!("{GOOGLE}{THUNDERBIRD}"));
    assert_eq!(both.len(), 8);
    let written = unfolded(&both.to_text());
    assert_eq!(written.matches("BEGIN:VTIMEZONE").count(), 1, "{written}");
    assert_eq!(written.matches("BEGIN:VCALENDAR").count(), 1);
    // and the lines of a calendar are not repeated either
    let twice = store(&format!("{GOOGLE}{GOOGLE}"));
    assert_eq!(
        unfolded(&twice.to_text()).matches("X-WR-CALNAME:Pessoal").count(),
        1
    );
    assert_eq!(twice.len(), 8, "the events are twice, the UIDs made apart");
}

#[test]
fn a_replacement_that_says_this_and_future_is_kept_that_way() {
    let text = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:serie\nDTSTART:20261214T150000Z\nRRULE:FREQ=DAILY\nSUMMARY:A\nEND:VEVENT\n\
                BEGIN:VEVENT\nUID:serie\nRECURRENCE-ID;RANGE=THISANDFUTURE:20261220T150000Z\nDTSTART:20261220T160000Z\nSUMMARY:B\nEND:VEVENT\nEND:VCALENDAR\n";
    let series = store(text);
    let written = unfolded(&series.to_text());
    assert!(
        written.contains("\nRECURRENCE-ID;RANGE=THISANDFUTURE:20261220T150000Z\n"),
        "{written}"
    );
    assert_eq!(store(&written), series);
}

#[test]
fn notes_and_titles_with_every_kind_of_text_survive_the_file() {
    let texts = [
        "Reunião, com a Ana; às 15h",
        "C:\\Users\\ana\\agenda",
        "linha 1\nlinha 2\n\nlinha 4",
        "日本語 ação 😀 ñ",
        &"palavra ".repeat(100),
        "  espaços nas pontas  ",
        "\\n literal e \\; literal",
    ];
    for text in texts {
        let mut calendar = Store::default();
        let mut event = Event::new(
            text,
            When::Date(date(2026, 12, 14)),
            When::Date(date(2026, 12, 15)),
            0,
        );
        event.notes = text.to_owned();
        event.location = text.to_owned();
        calendar.add(event).unwrap();
        let again = store(&calendar.to_text());
        let read = again.events().next().unwrap();
        assert_eq!(
            (read.title.as_str(), read.notes.as_str(), read.location.as_str()),
            (text, text, text),
            "{text:?}"
        );
    }
}
