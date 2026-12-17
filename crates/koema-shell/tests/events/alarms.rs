//! The alarms of an event: when each goes off, what the form can say of them, and what is written
//! for the one it makes. The instants are UTC readings from GLib, which is not the code under test.

use koema_shell::events::{
    alarm::Reminder,
    event::Event,
    store::{OccurrenceId, Store},
    time::{When, Zone},
};

use crate::{civil, many, one, store, utc, zone};

const SP: &str =
    "DTSTART;TZID=America/Sao_Paulo:20261214T150000\nDTEND;TZID=America/Sao_Paulo:20261214T160000";

fn alarm(lines: &str) -> String {
    format!("BEGIN:VALARM\n{lines}\nEND:VALARM")
}

fn display(trigger: &str) -> String {
    alarm(&format!("ACTION:DISPLAY\nDESCRIPTION:x\nTRIGGER:{trigger}"))
}

/// When the alarms of `calendar` go off between two UTC readings, as `day hour:minute` of São Paulo.
fn goes_off(calendar: &Store, from: i64, to: i64) -> Vec<String> {
    let sp = zone("America/Sao_Paulo");
    calendar
        .reminders(from, to, &sp)
        .iter()
        .map(|reminder| {
            let at = glib::DateTime::from_unix_utc(reminder.at)
                .unwrap()
                .to_timezone(&sp)
                .unwrap();
            format!(
                "{} {} of {}",
                at.format("%d %H:%M").unwrap(),
                reminder.occurrence.title,
                reminder.occurrence.start.date.day
            )
        })
        .collect()
}

fn all_of_december(calendar: &Store) -> Vec<String> {
    goes_off(calendar, utc(2026, 12, 1, 0, 0, 0), utc(2027, 1, 1, 0, 0, 0))
}

#[test]
fn an_alarm_before_the_start_goes_off_that_long_before_the_event() {
    let calendar = one(&format!("SUMMARY:Dentista\n{SP}\n{}", display("-PT15M")));
    assert_eq!(all_of_december(&calendar), ["14 14:45 Dentista of 14"]);
    // the window is half open: from the instant it is in, up to the one it is not
    let at = utc(2026, 12, 14, 17, 45, 0);
    assert_eq!(goes_off(&calendar, at, at + 1).len(), 1);
    assert_eq!(goes_off(&calendar, at + 1, at + 100).len(), 0);
    assert_eq!(goes_off(&calendar, at - 100, at).len(), 0);
}

#[test]
fn the_time_may_be_written_any_way_a_duration_is_and_is_after_or_from_the_end() {
    for (trigger, expected) in [
        ("-P0DT0H30M0S", "14 14:30"),
        ("-PT60M", "14 14:00"),
        ("-PT1H", "14 14:00"),
        ("-P1D", "13 15:00"),
        ("-PT24H", "13 15:00"),
        ("PT0S", "14 15:00"),
        ("PT5M", "14 15:05"),
        ("-P1W", "07 15:00"),
        ("-P1DT1H", "13 14:00"),
    ] {
        let calendar = one(&format!("SUMMARY:A\n{SP}\n{}", display(trigger)));
        assert_eq!(
            all_of_december(&calendar),
            [format!("{expected} A of 14")],
            "{trigger}"
        );
    }
    let from_end = one(&format!(
        "SUMMARY:A\n{SP}\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER;RELATED=END:-PT10M\nEND:VALARM"
    ));
    assert_eq!(all_of_december(&from_end), ["14 15:50 A of 14"]);
    let at = one(&format!(
        "SUMMARY:A\n{SP}\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER;VALUE=DATE-TIME:20261212T120000Z\nEND:VALARM"
    ));
    assert_eq!(all_of_december(&at), ["12 09:00 A of 14"]);
}

#[test]
fn display_and_audio_go_off_and_email_and_procedure_do_not_and_a_repeat_goes_off_once() {
    for (action, goes) in [
        ("DISPLAY", true),
        ("display", true),
        ("AUDIO", true),
        ("EMAIL", false),
        ("PROCEDURE", false),
        ("X-OTHER", false),
    ] {
        let calendar = one(&format!(
            "SUMMARY:A\n{SP}\nBEGIN:VALARM\nACTION:{action}\nTRIGGER:-PT15M\nEND:VALARM"
        ));
        assert_eq!(all_of_december(&calendar).len(), usize::from(goes), "{action}");
    }
    let repeating = one(&format!(
        "SUMMARY:A\n{SP}\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT15M\nREPEAT:3\nDURATION:PT5M\nEND:VALARM"
    ));
    assert_eq!(all_of_december(&repeating), ["14 14:45 A of 14"]);
    // an alarm that does not say when, or says it in a way that is not a time, never goes off
    for broken in [
        "ACTION:DISPLAY",
        "ACTION:DISPLAY\nTRIGGER:soon",
        "ACTION:DISPLAY\nTRIGGER;VALUE=DATE-TIME:20261212T120000",
        "TRIGGER:-PT15M",
    ] {
        let calendar = one(&format!("SUMMARY:A\n{SP}\n{}", alarm(broken)));
        assert_eq!(all_of_december(&calendar), Vec::<String>::new(), "{broken}");
    }
}

#[test]
fn every_alarm_of_an_event_goes_off_each_at_its_time() {
    let calendar = one(&format!(
        "SUMMARY:A\n{SP}\n{}\n{}\n{}",
        display("-P1D"),
        display("-PT5M"),
        display("-PT5M")
    ));
    assert_eq!(
        all_of_december(&calendar),
        ["13 15:00 A of 14", "14 14:55 A of 14", "14 14:55 A of 14"]
    );
}

#[test]
fn a_whole_day_event_counts_from_its_midnight_in_the_machines_zone() {
    // what the Painel writes, and what other programs write for the same
    let calendar = many(&[
        &format!(
            "SUMMARY:Na hora\nDTSTART;VALUE=DATE:20261214\n{}",
            display("PT9H")
        ),
        &format!(
            "SUMMARY:Véspera\nDTSTART;VALUE=DATE:20261214\n{}",
            display("-PT15H")
        ),
        &format!(
            "SUMMARY:Quinze\nDTSTART;VALUE=DATE:20261214\n{}",
            display("PT8H45M")
        ),
    ]);
    assert_eq!(
        all_of_december(&calendar),
        [
            "13 09:00 Véspera of 14",
            "14 08:45 Quinze of 14",
            "14 09:00 Na hora of 14"
        ]
    );
    // the same file on a machine in another zone: the same day and hours there
    let tokyo = zone("Asia/Tokyo");
    let reminders = calendar.reminders(utc(2026, 12, 1, 0, 0, 0), utc(2027, 1, 1, 0, 0, 0), &tokyo);
    assert_eq!(
        reminders[0].at,
        utc(2026, 12, 13, 0, 0, 0),
        "09:00 in Tokyo is 00:00 UTC"
    );
}

#[test]
fn a_day_is_a_calendar_day_across_a_daylight_saving_change() {
    // New York put its clocks forward on 2026-03-08 at 02:00: "a day before" is the same hour
    // the day before, 23 hours earlier, and 24 hours of seconds is an hour of another day
    let new_york = |alarm: &str| {
        one(&format!(
            "SUMMARY:A\nDTSTART;TZID=America/New_York:20260308T150000\nDTEND;TZID=America/New_York:20260308T160000\n{alarm}"
        ))
    };
    let ny = zone("America/New_York");
    let window = (utc(2026, 3, 1, 0, 0, 0), utc(2026, 3, 20, 0, 0, 0));
    let day = new_york(&display("-P1D"));
    assert_eq!(
        day.reminders(window.0, window.1, &ny)[0].at,
        utc(2026, 3, 7, 20, 0, 0),
        "15:00 EST of the 7th"
    );
    let hours = new_york(&display("-PT24H"));
    assert_eq!(
        hours.reminders(window.0, window.1, &ny)[0].at,
        utc(2026, 3, 7, 19, 0, 0),
        "24 hours before 15:00 EDT is 14:00 EST"
    );
}

#[test]
fn an_event_with_a_zone_keeps_its_instant_when_the_machine_changes_zone_and_a_floating_one_does_not() {
    let calendar = many(&[
        &format!("SUMMARY:Com fuso\n{SP}\n{}", display("-PT15M")),
        &format!(
            "SUMMARY:Sem fuso\nDTSTART:20261214T150000\nDTEND:20261214T160000\n{}",
            display("-PT15M")
        ),
    ]);
    let (from, to) = (utc(2026, 12, 1, 0, 0, 0), utc(2027, 1, 1, 0, 0, 0));
    let at = |zone_name: &str| -> Vec<i64> {
        calendar
            .reminders(from, to, &zone(zone_name))
            .iter()
            .map(|reminder| reminder.at)
            .collect()
    };
    // on this machine: the first goes off at 14:45 São Paulo, the second at 14:45 of the machine's
    assert_eq!(at("America/Sao_Paulo"), [utc(2026, 12, 14, 17, 45, 0); 2]);
    // the machine went to Lisbon: the event with a zone is where it was, the floating one is
    // at 14:45 of the new zone
    assert_eq!(
        at("Europe/Lisbon"),
        [utc(2026, 12, 14, 14, 45, 0), utc(2026, 12, 14, 17, 45, 0)]
    );
}

#[test]
fn each_occurrence_of_a_series_has_the_alarm_and_a_taken_out_or_cancelled_one_does_not() {
    let calendar = one(&format!(
        "SUMMARY:Treino\nDTSTART;TZID=America/Sao_Paulo:20261214T090000\nDTEND;TZID=America/Sao_Paulo:20261214T100000\n\
         RRULE:FREQ=DAILY;COUNT=5\nEXDATE;TZID=America/Sao_Paulo:20261216T090000\n{}",
        display("-PT15M")
    ));
    assert_eq!(
        all_of_december(&calendar),
        [
            "14 08:45 Treino of 14",
            "15 08:45 Treino of 15",
            "17 08:45 Treino of 17",
            "18 08:45 Treino of 18"
        ]
    );
}

#[test]
fn an_edited_occurrence_goes_off_by_its_own_alarm_and_a_replacement_that_is_cancelled_does_not() {
    let text = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:serie\nDTSTAMP:20261201T000000Z\n\
        DTSTART;TZID=America/Sao_Paulo:20261214T090000\nDTEND;TZID=America/Sao_Paulo:20261214T100000\n\
        RRULE:FREQ=DAILY;COUNT=4\nSUMMARY:Treino\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT15M\nEND:VALARM\nEND:VEVENT\n\
        BEGIN:VEVENT\nUID:serie\nDTSTAMP:20261201T000000Z\nRECURRENCE-ID;TZID=America/Sao_Paulo:20261215T090000\n\
        DTSTART;TZID=America/Sao_Paulo:20261215T110000\nDTEND;TZID=America/Sao_Paulo:20261215T120000\n\
        SUMMARY:Treino adiado\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT1H\nEND:VALARM\nEND:VEVENT\n\
        BEGIN:VEVENT\nUID:serie\nDTSTAMP:20261201T000000Z\nRECURRENCE-ID;TZID=America/Sao_Paulo:20261216T090000\n\
        DTSTART;TZID=America/Sao_Paulo:20261216T090000\nDTEND;TZID=America/Sao_Paulo:20261216T100000\n\
        STATUS:CANCELLED\nSUMMARY:Treino\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT15M\nEND:VALARM\nEND:VEVENT\n\
        END:VCALENDAR\n";
    assert_eq!(
        all_of_december(&store(text)),
        [
            "14 08:45 Treino of 14",
            "15 10:00 Treino adiado of 15",
            "17 08:45 Treino of 17"
        ]
    );
}

#[test]
fn an_alarm_a_week_ahead_is_found_in_a_window_that_the_event_is_far_outside() {
    let calendar = one(&format!("SUMMARY:A\n{SP}\n{}", display("-P1W")));
    let day = |d: i32| (utc(2026, 12, d, 0, 0, 0), utc(2026, 12, d + 1, 0, 0, 0));
    assert_eq!(goes_off(&calendar, day(7).0, day(7).1), ["07 15:00 A of 14"]);
    assert_eq!(goes_off(&calendar, day(14).0, day(14).1), Vec::<String>::new());
    // and one a week after the end of a series' occurrence
    let after = one(&format!(
        "SUMMARY:B\nDTSTART;TZID=America/Sao_Paulo:20261201T150000\nDTEND;TZID=America/Sao_Paulo:20261201T160000\nRRULE:FREQ=DAILY;COUNT=2\n{}",
        display("PT72H")
    ));
    assert_eq!(goes_off(&after, day(4).0, day(4).1), ["04 15:00 B of 1"]);
}

#[test]
fn what_the_form_says_of_an_event_is_the_one_alarm_it_knows_or_that_it_keeps_the_rest() {
    let reminder = |lines: &str| {
        let calendar = one(&format!(
            "SUMMARY:A\n{SP}{}",
            if lines.is_empty() {
                String::new()
            } else {
                format!("\n{lines}")
            }
        ));
        calendar.event("test-1").unwrap().reminder()
    };
    assert_eq!(reminder(""), Reminder::None);
    assert_eq!(reminder(&display("-PT15M")), Reminder::Before(900));
    assert_eq!(reminder(&display("-P0DT0H30M0S")), Reminder::Before(1800));
    assert_eq!(reminder(&display("-P1D")), Reminder::Before(86_400));
    assert_eq!(reminder(&display("PT0S")), Reminder::Before(0));
    assert_eq!(
        reminder(&display("-PT10M")),
        Reminder::Before(600),
        "outside the list is for the form"
    );
    // more than one, a sound, from the end, an instant, a repeat: they go off, and not the form's
    assert_eq!(
        reminder(&format!("{}\n{}", display("-PT5M"), display("-PT15M"))),
        Reminder::Other
    );
    assert_eq!(reminder(&alarm("ACTION:AUDIO\nTRIGGER:-PT15M")), Reminder::Other);
    assert_eq!(
        reminder(&alarm("ACTION:DISPLAY\nTRIGGER;RELATED=END:-PT15M")),
        Reminder::Other
    );
    assert_eq!(
        reminder(&alarm("ACTION:DISPLAY\nTRIGGER;VALUE=DATE-TIME:20261212T120000Z")),
        Reminder::Other
    );
    assert_eq!(
        reminder(&alarm("ACTION:DISPLAY\nTRIGGER:-PT15M\nREPEAT:2\nDURATION:PT5M")),
        Reminder::Other
    );
    // an alarm that does not go off here (an e-mail, a program, an action or a time that is not
    // understood) is not what the form speaks for: it says nothing of it, and "Nunca" when that is all
    for lines in [
        "ACTION:EMAIL\nTRIGGER:-PT15M",
        "ACTION:PROCEDURE\nTRIGGER:-PT15M",
        "ACTION:X-VIBRATE\nTRIGGER:-PT15M",
        "ACTION:DISPLAY\nTRIGGER:garbage",
        "ACTION:DISPLAY\nTRIGGER;VALUE=DATE-TIME:20261212T120000",
        "ACTION:DISPLAY",
    ] {
        assert_eq!(reminder(&alarm(lines)), Reminder::None, "{lines}");
        // beside the one the form makes, or two that go off, it speaks for those alone
        assert_eq!(
            reminder(&format!("{}\n{}", alarm(lines), display("-PT15M"))),
            Reminder::Before(900),
            "{lines}"
        );
        assert_eq!(
            reminder(&format!(
                "{}\n{}\n{}",
                display("-PT5M"),
                alarm(lines),
                display("-PT15M")
            )),
            Reminder::Other,
            "{lines}"
        );
        assert_eq!(
            reminder(&format!(
                "{}\n{}",
                alarm("ACTION:AUDIO\nTRIGGER:-PT15M"),
                alarm(lines)
            )),
            Reminder::Other,
            "{lines}"
        );
    }
    // a whole-day event: counted from 9:00 of its day, so a lead is how long before that
    let day = |trigger: &str| {
        let calendar = one(&format!(
            "SUMMARY:A\nDTSTART;VALUE=DATE:20261214\n{}",
            display(trigger)
        ));
        calendar.event("test-1").unwrap().reminder()
    };
    assert_eq!(day("PT9H"), Reminder::Before(0));
    assert_eq!(day("PT8H45M"), Reminder::Before(900));
    assert_eq!(day("-PT15H"), Reminder::Before(86_400));
    assert_eq!(
        day("-PT15M"),
        Reminder::Before(32_400 + 900),
        "a quarter of an hour before midnight"
    );
}

fn written(event: &Event) -> String {
    let mut calendar = Store::default();
    calendar.add(event.clone()).unwrap();
    calendar.to_text().replace("\r\n ", "").replace("\r\n", "\n")
}

fn sp_event() -> Event {
    let at = |hour: u8| {
        When::Time(
            civil(2026, 12, 14, hour, 0),
            Zone::Named("America/Sao_Paulo".into()),
        )
    };
    Event::new("Dentista", at(15), at(16), 1_797_000_000)
}

#[test]
fn the_alarm_the_form_makes_is_written_as_another_program_reads_it() {
    let mut event = sp_event();
    event.set_reminder(Some(900));
    let text = written(&event);
    assert!(
        text.contains(
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT15M\nEND:VALARM\nEND:VEVENT"
        ),
        "{text}"
    );
    for (lead, trigger) in [
        (0, "PT0S"),
        (300, "-PT5M"),
        (900, "-PT15M"),
        (1800, "-PT30M"),
        (3600, "-PT1H"),
        (86_400, "-P1D"),
    ] {
        let mut event = sp_event();
        event.set_reminder(Some(lead));
        assert!(
            written(&event).contains(&format!("TRIGGER:{trigger}\n")),
            "{lead}"
        );
        assert_eq!(event.reminder(), Reminder::Before(lead));
        // and what is written is read back as the same alarm
        let back = store(&written(&event));
        assert_eq!(back.event(&event.uid).unwrap().reminder(), Reminder::Before(lead));
    }
    event.set_reminder(None);
    assert!(!written(&event).contains("VALARM"));
    assert_eq!(event.reminder(), Reminder::None);
}

#[test]
fn a_whole_day_alarm_is_written_from_midnight_as_other_programs_do() {
    let mut event = Event::new(
        "Aniversário",
        When::Date(crate::date(2026, 12, 14)),
        When::Date(crate::date(2026, 12, 15)),
        1,
    );
    for (lead, trigger) in [
        (0, "PT9H"),
        (300, "PT8H55M"),
        (900, "PT8H45M"),
        (1800, "PT8H30M"),
        (3600, "PT8H"),
        (86_400, "-PT15H"),
    ] {
        event.set_reminder(Some(lead));
        assert!(
            written(&event).contains(&format!("TRIGGER:{trigger}\n")),
            "{lead}"
        );
        assert_eq!(event.reminder(), Reminder::Before(lead));
    }
}

#[test]
fn changing_the_alarm_the_form_knows_keeps_what_else_the_alarm_said_and_any_other_that_goes_off_is_replaced()
{
    let text = format!(
        "SUMMARY:A\n{SP}\nBEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Mine\nUID:alarm-1\nX-OWN:yes\nTRIGGER;RELATED=START:-PT5M\nEND:VALARM"
    );
    let mut event = one(&text).event("test-1").unwrap().clone();
    event.set_reminder(Some(1800));
    let written = written(&event);
    assert!(
        written.contains("DESCRIPTION:Mine\nUID:alarm-1\nX-OWN:yes\nTRIGGER:-PT30M\nEND:VALARM"),
        "{written}"
    );
    // two alarms, or one that goes off and the form does not show: the choice replaces them
    for lines in [
        format!("{}\n{}", display("-PT5M"), display("-PT1H")),
        alarm("ACTION:AUDIO\nTRIGGER:-PT5M"),
        alarm("ACTION:DISPLAY\nTRIGGER;RELATED=END:-PT5M"),
    ] {
        let mut event = one(&format!("SUMMARY:A\n{SP}\n{lines}"))
            .event("test-1")
            .unwrap()
            .clone();
        event.set_reminder(Some(900));
        assert_eq!(event.reminder(), Reminder::Before(900));
        assert_eq!(event.alarms().len(), 1);
    }
}

#[test]
fn a_choice_replaces_only_the_alarms_that_go_off_and_every_other_alarm_stays_whole_where_it_was() {
    let email = alarm(
        "ACTION:EMAIL\nTRIGGER:-PT1H\nSUMMARY:x\nDESCRIPTION:y\nATTENDEE:mailto:someone@example-org\nX-OWN:1",
    );
    let procedure =
        alarm("ACTION:PROCEDURE\nTRIGGER;RELATED=END:PT5M\nATTACH;VALUE=URI:file:///example\nX-OWN:2");
    let unknown = alarm("ACTION:X-VIBRATE\nTRIGGER:-PT15M");
    let unreadable = alarm("ACTION:DISPLAY\nTRIGGER:garbage\nX-OWN:3");
    let foreign = [email, procedure, unknown, unreadable];
    // the alarms of the file, whole, in order
    let blocks = |text: &str| -> Vec<String> {
        text.split("BEGIN:VALARM\n")
            .skip(1)
            .map(|rest| {
                format!(
                    "BEGIN:VALARM\n{}END:VALARM",
                    &rest[..rest.find("END:VALARM").unwrap()]
                )
            })
            .collect()
    };
    // what goes off in the event, before: nothing, one the form makes, one it does not, two, a sound
    let own: [(&str, Vec<String>); 5] = [
        ("none", vec![]),
        ("one", vec![display("-PT5M")]),
        (
            "one it does not make",
            vec![alarm("ACTION:DISPLAY\nTRIGGER;RELATED=END:-PT5M")],
        ),
        ("two", vec![display("-PT5M"), display("-PT1H")]),
        ("a sound", vec![alarm("ACTION:AUDIO\nTRIGGER:-PT15M")]),
    ];
    for (name, own) in &own {
        // theirs and ours mixed: ours in the first, the middle and the last place
        let mut all: Vec<String> = foreign.to_vec();
        for (at, one) in own.iter().enumerate() {
            all.insert((at * 2).min(all.len()), one.clone());
        }
        for lead in [Some(900), Some(0), None] {
            let mut event = one(&format!("SUMMARY:A\n{SP}\n{}", all.join("\n")))
                .event("test-1")
                .unwrap()
                .clone();
            event.set_reminder(lead);
            let text = written(&event);
            let kept: Vec<String> = blocks(&text)
                .into_iter()
                .filter(|block| foreign.contains(block))
                .collect();
            assert_eq!(
                kept, foreign,
                "{name}, {lead:?}: theirs, whole and in order\n{text}"
            );
            assert_eq!(
                blocks(&text).len(),
                foreign.len() + usize::from(lead.is_some()),
                "{name}, {lead:?}: nothing of ours left but the new one"
            );
            assert_eq!(
                event.alarms().len(),
                usize::from(lead.is_some()),
                "{name}, {lead:?}"
            );
            assert_eq!(
                event.reminder(),
                lead.map_or(Reminder::None, Reminder::Before),
                "{name}, {lead:?}"
            );
        }
    }
    // the one alarm the form made, with theirs around it: changed in place, with its other lines
    let mine = alarm("ACTION:DISPLAY\nDESCRIPTION:Mine\nX-OWN:yes\nTRIGGER:-PT5M");
    let mut event = one(&format!(
        "SUMMARY:A\n{SP}\n{}\n{mine}\n{}",
        foreign[0], foreign[1]
    ))
    .event("test-1")
    .unwrap()
    .clone();
    assert_eq!(event.reminder(), Reminder::Before(300));
    event.set_reminder(Some(1800));
    let text = written(&event);
    assert_eq!(
        blocks(&text),
        [
            foreign[0].clone(),
            alarm("ACTION:DISPLAY\nDESCRIPTION:Mine\nX-OWN:yes\nTRIGGER:-PT30M"),
            foreign[1].clone()
        ]
    );
    // and twice: no alarm is added by choosing the same again
    event.set_reminder(Some(1800));
    assert_eq!(blocks(&written(&event)).len(), 3);
}
#[test]
fn an_event_written_and_read_again_keeps_every_alarm_whole_as_it_came() {
    let alarms = format!(
        "{}\n{}\n{}",
        alarm("ACTION:EMAIL\nTRIGGER:-PT15M\nSUMMARY:x\nDESCRIPTION:y\nATTENDEE:mailto:a@exemplo"),
        alarm("ACTION:AUDIO\nTRIGGER;RELATED=END:PT0S\nATTACH;VALUE=URI:Basso\nX-OWN:1"),
        display("-P2D")
    );
    let calendar = one(&format!("SUMMARY:A\n{SP}\nX-KEEP:1\n{alarms}"));
    let written = calendar.to_text().replace("\r\n ", "").replace("\r\n", "\n");
    assert!(written.contains(&alarms), "{written}");
    let again = Store::parse(written.as_bytes()).unwrap();
    assert_eq!(again.to_text(), calendar.to_text());
}

#[test]
fn editing_one_occurrence_takes_the_alarm_the_form_made_and_the_rest_of_the_series_keeps_its_own() {
    let mut calendar = one(&format!(
        "SUMMARY:Treino\nDTSTART;TZID=America/Sao_Paulo:20261214T090000\nDTEND;TZID=America/Sao_Paulo:20261214T100000\n\
         RRULE:FREQ=DAILY;COUNT=3\nX-KEEP:1\n{}",
        display("-PT15M")
    ));
    let sp = zone("America/Sao_Paulo");
    let id = OccurrenceId {
        uid: "test-1".into(),
        original: When::Time(civil(2026, 12, 15, 9, 0), Zone::Named("America/Sao_Paulo".into())),
    };
    let mut edited = calendar.occurrence_event(&id, &sp).unwrap();
    assert_eq!(
        edited.reminder(),
        Reminder::Before(900),
        "it starts with the series' alarm"
    );
    edited.set_reminder(Some(3600));
    calendar
        .update_occurrence(&id, edited, &sp, 1_797_000_000)
        .unwrap();
    assert_eq!(
        all_of_december(&calendar),
        [
            "14 08:45 Treino of 14",
            "15 08:00 Treino of 15",
            "16 08:45 Treino of 16"
        ]
    );
    // and once more: the replacement's own alarm is what changes
    let mut again = calendar.occurrence_event(&id, &sp).unwrap();
    assert_eq!(again.reminder(), Reminder::Before(3600));
    again.set_reminder(None);
    calendar
        .update_occurrence(&id, again, &sp, 1_797_000_100)
        .unwrap();
    assert_eq!(
        all_of_december(&calendar),
        ["14 08:45 Treino of 14", "16 08:45 Treino of 16"]
    );
    // the series itself still has its alarm and what else it carries
    let master = calendar.event("test-1").unwrap();
    assert_eq!(master.reminder(), Reminder::Before(900));
    assert!(calendar.to_text().contains("X-KEEP:1"));
}

#[test]
fn a_series_whose_rule_the_painel_does_not_do_still_has_its_first_alarm() {
    let calendar = one(&format!(
        "SUMMARY:A\n{SP}\nRRULE:FREQ=HOURLY;COUNT=3\n{}",
        display("-PT15M")
    ));
    assert_eq!(all_of_december(&calendar), ["14 14:45 A of 14"]);
}

/// What the wall clock of `zone` says at `instant`, from GLib: "2026-03-08 09:00".
fn wall(instant: i64, zone: &glib::TimeZone) -> String {
    glib::DateTime::from_unix_utc(instant)
        .unwrap()
        .to_timezone(zone)
        .unwrap()
        .format("%Y-%m-%d %H:%M")
        .unwrap()
        .to_string()
}

/// The days the clocks changed on in 2026 and 2027, in the zones used here that have a daylight
/// saving time: New York and Lisbon (the change is between 01:00 and 02:00) and Havana (at
/// midnight: the hours between 9:00 and midnight of the day before are one short or one too many).
const CHANGES: [(&str, i32, u8, u8); 6] = [
    ("America/New_York", 2026, 3, 8),
    ("America/New_York", 2026, 11, 1),
    ("Europe/Lisbon", 2026, 10, 25),
    ("Europe/Lisbon", 2027, 3, 28),
    ("America/Havana", 2026, 3, 8),
    ("America/Havana", 2026, 11, 1),
];

#[test]
fn a_whole_day_alarm_is_at_the_same_hour_of_its_day_whichever_way_the_clocks_change() {
    // what the Painel writes for each choice of a whole-day event: counted from the midnight
    // that begins the day, which is 9:00 of the day less the lead
    let choices = [
        ("PT9H", 0, "09:00"),
        ("PT8H55M", 0, "08:55"),
        ("PT8H45M", 0, "08:45"),
        ("PT8H30M", 0, "08:30"),
        ("PT8H", 0, "08:00"),
        ("-PT15H", -1, "09:00"),
    ];
    let text =
        |day: koema_shell::events::time::Date| format!("{:04}{:02}{:02}", day.year, day.month, day.day);
    let mut wrong = Vec::new();
    for (name, year, month, day) in CHANGES {
        let tz = zone(name);
        let change = crate::date(year, month, day);
        // the day before the change, the day of it, and the day after
        for offset in -1..=1 {
            let event_day = change.add_days(offset);
            for (trigger, days, hour) in choices {
                let calendar = one(&format!(
                    "SUMMARY:A\nDTSTART;VALUE=DATE:{}\n{}",
                    text(event_day),
                    display(trigger)
                ));
                let found = calendar.reminders(utc(2026, 1, 1, 0, 0, 0), utc(2027, 12, 31, 0, 0, 0), &tz);
                let day = event_day.add_days(days);
                let expected = format!("{:04}-{:02}-{:02} {hour}", day.year, day.month, day.day);
                let got = wall(found[0].at, &tz);
                if got != expected {
                    wrong.push(format!(
                        "{name}, clocks changing on {year}-{month:02}-{day:02}: {trigger} of the event on {} is at {got}, not {expected}",
                        text(event_day),
                        day = change.day
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_alarm_of_an_event_with_a_time_is_exact_time_for_hours_and_minutes_and_a_calendar_day_for_days() {
    // (zone, the event, the trigger, when the alarm goes off on the wall clock of the zone). An hour
    // before is an hour of time: across the change it is two hours of the wall clock one way and
    // none the other. A day before is the same time of the day before, whatever that day was like
    // for the clock.
    for (name, start, trigger, expected) in [
        // New York put the clocks forward at 02:00 on 2026-03-08, and back at 02:00 on 2026-11-01
        ("America/New_York", "20260308T033000", "PT0S", "2026-03-08 03:30"),
        ("America/New_York", "20260308T033000", "-PT5M", "2026-03-08 03:25"),
        (
            "America/New_York",
            "20260308T033000",
            "-PT30M",
            "2026-03-08 03:00",
        ),
        ("America/New_York", "20260308T033000", "-PT1H", "2026-03-08 01:30"),
        ("America/New_York", "20260308T033000", "-P1D", "2026-03-07 03:30"),
        ("America/New_York", "20260309T013000", "-P1D", "2026-03-08 01:30"),
        ("America/New_York", "20261101T033000", "-PT1H", "2026-11-01 02:30"),
        ("America/New_York", "20261101T033000", "-P1D", "2026-10-31 03:30"),
        ("America/New_York", "20261101T023000", "-PT1H", "2026-11-01 01:30"),
        ("America/New_York", "20261102T013000", "-P1D", "2026-11-01 01:30"),
        // Lisbon, at 01:00 UTC on 2026-10-25 and 2027-03-28
        ("Europe/Lisbon", "20270328T023000", "-PT1H", "2027-03-28 00:30"),
        ("Europe/Lisbon", "20270328T023000", "-P1D", "2027-03-27 02:30"),
        ("Europe/Lisbon", "20261025T030000", "-PT1H", "2026-10-25 02:00"),
    ] {
        let tz = zone(name);
        let calendar = one(&format!(
            "SUMMARY:A\nDTSTART;TZID={name}:{start}\n{}",
            display(trigger)
        ));
        let found = calendar.reminders(utc(2026, 1, 1, 0, 0, 0), utc(2027, 12, 31, 0, 0, 0), &tz);
        assert_eq!(
            wall(found[0].at, &tz),
            expected,
            "{trigger} before {start} in {name}"
        );
    }
}
