//! The alarms as other programs write them. What the Shell does when it reads each one (goes off,
//! or does not, and what the form says of it), and that importing the file or editing the event and
//! saving it again does not take from the file what the Shell does not understand: the alarm of
//! another program goes back as it came.

use koema_shell::{
    calendar::form::Draft,
    events::{
        alarm::Reminder,
        store::{OccurrenceId, Store},
        time::{When, Zones},
    },
};

use crate::{many, one, utc, zone};

const SP: &str =
    "DTSTART;TZID=America/Sao_Paulo:20261214T150000\nDTEND;TZID=America/Sao_Paulo:20261214T160000";

/// When the alarms of `calendar` go off in December, as `day hour:minute` of São Paulo.
fn december(calendar: &Store) -> Vec<String> {
    let sp = zone("America/Sao_Paulo");
    calendar
        .reminders(utc(2026, 12, 1, 0, 0, 0), utc(2027, 1, 1, 0, 0, 0), &sp)
        .iter()
        .map(|reminder| {
            glib::DateTime::from_unix_utc(reminder.at)
                .unwrap()
                .to_timezone(&sp)
                .unwrap()
                .format("%d %H:%M")
                .unwrap()
                .to_string()
        })
        .collect()
}

/// The text of a file with the folds undone and `\n` for the line ends.
fn unfolded(text: &str) -> String {
    text.replace("\r\n ", "").replace("\r\n", "\n")
}

/// `alarms` (the text of one or more `VALARM`) in a calendar as another program writes it: a
/// single event with the usual lines around it.
fn foreign(alarms: &str) -> Store {
    one(&format!("SUMMARY:Planning\n{SP}\n{alarms}"))
}

/// The event of `calendar` saved from the form with its title changed and nothing else, as the
/// Painel does when somebody edits the title and saves.
fn renamed(calendar: &mut Store) -> String {
    let local = zone("America/Sao_Paulo");
    let zones = Zones::new(&local);
    let base = calendar.event("test-1").unwrap().clone();
    let mut draft = Draft::of(&base, &zones);
    draft.title = "Planning, renamed".into();
    calendar
        .update_series(draft.into_event(&base, &zones), 1_797_000_000)
        .unwrap();
    unfolded(&calendar.to_text())
}

/// Every case: the lines of the alarm, when it goes off (as `day hour:minute` in São Paulo, for
/// the event of 14 December at 15:00 to 16:00), and what the form says of the event: it speaks
/// only for the alarms that go off.
fn cases() -> Vec<(&'static str, &'static str, Vec<&'static str>, Reminder)> {
    vec![
        (
            "a duration before the start, as most programs write it",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT15M\nEND:VALARM",
            vec!["14 14:45"],
            Reminder::Before(900),
        ),
        (
            "a duration from the end",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER;RELATED=END:-PT5M\nEND:VALARM",
            vec!["14 15:55"],
            Reminder::Other,
        ),
        (
            "an instant, with the value said",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER;VALUE=DATE-TIME:20261201T090000Z\nEND:VALARM",
            vec!["01 06:00"],
            Reminder::Other,
        ),
        (
            "the start itself, as P0D",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:P0D\nEND:VALARM",
            vec!["14 15:00"],
            Reminder::Before(0),
        ),
        (
            "the start itself, as PT0S",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:PT0S\nEND:VALARM",
            vec!["14 15:00"],
            Reminder::Before(0),
        ),
        (
            "an alarm that plays a sound",
            "BEGIN:VALARM\nACTION:AUDIO\nTRIGGER:-PT15M\nATTACH;FMTTYPE=audio/basic:ftp://example.com/pub/sounds/bell-01.aud\nEND:VALARM",
            vec!["14 14:45"],
            Reminder::Other,
        ),
        (
            "an alarm that sends an e-mail",
            "BEGIN:VALARM\nACTION:EMAIL\nTRIGGER:-PT15M\nSUMMARY:Planning\nDESCRIPTION:The meeting\nATTENDEE:mailto:someone@example\nEND:VALARM",
            vec![],
            Reminder::None,
        ),
        (
            "an alarm that repeats",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT15M\nREPEAT:3\nDURATION:PT5M\nEND:VALARM",
            vec!["14 14:45"],
            Reminder::Other,
        ),
        (
            "an alarm with properties of the program that wrote it",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT15M\nX-WR-ALARMUID:0A1B2C\nX-APPLE-DEFAULT-ALARM:TRUE\nEND:VALARM",
            vec!["14 14:45"],
            Reminder::Before(900),
        ),
        (
            "two alarms, one that shows and one that sends an e-mail",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT15M\nEND:VALARM\nBEGIN:VALARM\nACTION:EMAIL\nTRIGGER:-PT1H\nSUMMARY:Planning\nDESCRIPTION:The meeting\nATTENDEE:mailto:someone@example\nEND:VALARM",
            vec!["14 14:45"],
            Reminder::Before(900),
        ),
        (
            "two alarms that both show",
            "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-P1D\nEND:VALARM\nBEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT5M\nEND:VALARM",
            vec!["13 15:00", "14 14:55"],
            Reminder::Other,
        ),
        (
            "an action it does not know",
            "BEGIN:VALARM\nACTION:X-VIBRATE\nTRIGGER:-PT15M\nEND:VALARM",
            vec![],
            Reminder::None,
        ),
        (
            "an alarm in lower case, with the sign said",
            "BEGIN:VALARM\naction:display\ndescription:Reminder\ntrigger;value=duration:+PT0S\nEND:VALARM",
            vec!["14 15:00"],
            Reminder::Before(0),
        ),
    ]
}

#[test]
fn what_the_shell_does_with_each_alarm_another_program_writes() {
    for (name, alarm, goes_off, form) in cases() {
        let calendar = foreign(alarm);
        assert_eq!(december(&calendar), goes_off, "{name}: when it goes off");
        assert_eq!(
            calendar.event("test-1").unwrap().reminder(),
            form,
            "{name}: the form"
        );
    }
}

#[test]
fn editing_an_event_and_saving_it_takes_no_alarm_from_the_file() {
    for (name, alarm, goes_off, _) in cases() {
        let mut calendar = foreign(alarm);
        let saved = renamed(&mut calendar);
        let block = format!("{}\n", as_written(alarm));
        assert!(
            saved.contains(&block),
            "{name}: the alarm is not in the file as it came\n{saved}"
        );
        // and the file that was saved reads the same: the same alarms go off
        let again = Store::parse(saved.as_bytes()).unwrap();
        assert_eq!(december(&again), goes_off, "{name}: after being saved");
    }
}

/// The alarm as the file says it back: the names of the properties and of the parameters are in
/// upper case in the file whatever case they were read in, and the values are as they came.
fn as_written(alarm: &str) -> String {
    alarm
        .lines()
        .map(|line| {
            let (head, value) = line.split_once(':').unwrap();
            let mut parts = head.split(';');
            let mut out = parts.next().unwrap().to_ascii_uppercase();
            for param in parts {
                let (name, value) = param.split_once('=').unwrap();
                out.push_str(&format!(";{}={value}", name.to_ascii_uppercase()));
            }
            format!("{out}:{value}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn importing_a_file_with_these_alarms_keeps_each_whole() {
    for (name, alarm, goes_off, _) in cases() {
        let incoming = foreign(alarm);
        let mut calendar =
            Store::parse(b"BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Test//EN\nEND:VCALENDAR\n").unwrap();
        let report = calendar.import(incoming);
        assert_eq!(report.added, 1, "{name}");
        let saved = unfolded(&calendar.to_text());
        assert!(
            saved.contains(&format!("{}\n", as_written(alarm))),
            "{name}: the alarm is not in the calendar as it came\n{saved}"
        );
        assert_eq!(december(&calendar), goes_off, "{name}: after the import");
    }
}

#[test]
fn a_file_written_with_folded_lines_and_crlf_goes_off_and_is_saved_with_every_line_of_the_alarm() {
    // the folds are in the middle of the value of the trigger and of a word of the description,
    // the line ends are CRLF, and the alarm comes before the times as one program writes it
    let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VEVENT\r\nUID:test-1\r\n\
DTSTAMP:20261201T000000Z\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-\r\n PT15\r\n M\r\n\
DESCRIPTION:A long text for the alarm that has to be folded by whoever writes it, in the mi\r\n ddle of a word, and with some letters like \u{e7} and \u{e3}\r\n\
END:VALARM\r\nSUMMARY:Planning\r\nDTSTART;TZID=America/Sao_Paulo:20261214T150000\r\n\
DTEND;TZID=America/Sao_Paulo:20261214T160000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let mut calendar = Store::parse(text.as_bytes()).unwrap();
    assert_eq!(december(&calendar), ["14 14:45"]);
    let saved = renamed(&mut calendar);
    assert!(saved.contains("TRIGGER:-PT15M\n"), "{saved}");
    assert!(
        saved.contains("DESCRIPTION:A long text for the alarm that has to be folded by whoever writes it, in the middle of a word, and with some letters like \u{e7} and \u{e3}\n"),
        "{saved}"
    );
    // the folds were done again, at 75 octets, and the file reads back the same
    assert!(calendar.to_text().lines().all(|line| line.len() <= 75));
    assert_eq!(
        december(&Store::parse(calendar.to_text().as_bytes()).unwrap()),
        ["14 14:45"]
    );
}

#[test]
fn an_occurrence_of_a_series_that_was_changed_has_its_own_alarms_and_they_are_saved_as_they_came() {
    // a weekly series with an alarm, one occurrence (the 21st) replaced by the program that wrote
    // the file, with another alarm and an e-mail alarm of its own
    let calendar = many(&[
        &format!(
            "SUMMARY:Weekly\n{SP}\nRRULE:FREQ=WEEKLY;COUNT=3\nBEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT15M\nEND:VALARM"
        ),
        "SUMMARY:Weekly\nRECURRENCE-ID;TZID=America/Sao_Paulo:20261221T150000\nDTSTART;TZID=America/Sao_Paulo:20261221T170000\nDTEND;TZID=America/Sao_Paulo:20261221T180000\nBEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT30M\nX-KEEP:own\nEND:VALARM\nBEGIN:VALARM\nACTION:EMAIL\nTRIGGER:-PT2H\nSUMMARY:Weekly\nDESCRIPTION:Meeting\nATTENDEE:mailto:someone@example\nEND:VALARM",
    ]);
    // the second event of `many` has its own UID: say it is the same series
    let text = unfolded(&calendar.to_text()).replace("UID:test-2", "UID:test-1");
    let mut calendar = Store::parse(text.as_bytes()).unwrap();
    // each occurrence goes off by the alarm it has: the others by the series', the replaced one
    // by its own, and not by the series' as well
    assert_eq!(december(&calendar), ["14 14:45", "21 16:30", "28 14:45"]);
    // saving the replaced occurrence with a new title keeps its alarms
    let local = zone("America/Sao_Paulo");
    let zones = Zones::new(&local);
    let id = OccurrenceId {
        uid: "test-1".into(),
        original: When::Time(
            crate::civil(2026, 12, 21, 15, 0),
            koema_shell::events::time::Zone::Named("America/Sao_Paulo".into()),
        ),
    };
    let base = calendar.occurrence_event(&id, &local).unwrap();
    let mut draft = Draft::of(&base, &zones);
    draft.title = "Weekly, renamed".into();
    calendar
        .update_occurrence(&id, draft.into_event(&base, &zones), &local, 1_797_000_000)
        .unwrap();
    let saved = unfolded(&calendar.to_text());
    for kept in [
        "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT30M\nX-KEEP:own\nEND:VALARM\n",
        "BEGIN:VALARM\nACTION:EMAIL\nTRIGGER:-PT2H\nSUMMARY:Weekly\nDESCRIPTION:Meeting\nATTENDEE:mailto:someone@example\nEND:VALARM\n",
        "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT15M\nEND:VALARM\n",
    ] {
        assert!(saved.contains(kept), "{kept}\n{saved}");
    }
    assert_eq!(december(&calendar), ["14 14:45", "21 16:30", "28 14:45"]);
}

#[test]
fn the_alarm_of_a_task_goes_back_as_it_came_and_tells_nothing() {
    // a to-do of another program, with an alarm, next to an event: the Shell has no use for it and
    // keeps it whole
    let task = "BEGIN:VTODO\nUID:task-1\nDTSTAMP:20261201T000000Z\nSUMMARY:Pay the bill\nDUE:20261214T150000Z\nBEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Pay\nTRIGGER:-PT15M\nX-OTHER:1\nEND:VALARM\nEND:VTODO\n";
    let text = format!(
        "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Other//EN\nBEGIN:VEVENT\nUID:test-1\nDTSTAMP:20261201T000000Z\nSUMMARY:Planning\n{SP}\nEND:VEVENT\n{task}END:VCALENDAR\n"
    );
    let mut calendar = Store::parse(text.as_bytes()).unwrap();
    assert_eq!(
        december(&calendar),
        Vec::<String>::new(),
        "a task is not an event"
    );
    assert!(renamed(&mut calendar).contains(task));
}
