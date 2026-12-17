//! The editor's form: what an event becomes in it and it becomes in the file, whole or by
//! occurrence, and what it refuses.

use std::rc::Rc;

use glib::{DateTime, TimeZone};
use koema_shell::{
    calendar::form::{Choice, Draft, Remind, Scope, create, delete, save, shifted},
    events::{
        store::OccurrenceId,
        system::{Calendar, Error},
        time::{Civil, Zones},
    },
};

use crate::{at, date, file, folder, in_a_loop, sao_paulo};

/// A calendar file with `events`, opened.
fn open(name: &str, events: &[&str]) -> (Rc<Calendar>, std::path::PathBuf) {
    let path = folder(name).join("calendar.ics");
    std::fs::write(&path, file(events)).unwrap();
    (Calendar::open(path.clone(), || {}), path)
}

fn empty(name: &str) -> (Rc<Calendar>, std::path::PathBuf) {
    let path = folder(name).join("calendar.ics");
    (Calendar::open(path.clone(), || {}), path)
}

fn now() -> DateTime {
    at(&sao_paulo(), 2026, 12, 13, 10, 0)
}

fn civil(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Civil {
    Civil::new(date(year, month, day), hour, minute, 0).unwrap()
}

fn zones() -> Zones {
    Zones::new(&sao_paulo())
}

/// The occurrences of the day, as ids.
fn ids(calendar: &Calendar, year: i32, month: u8, day: u8) -> Vec<OccurrenceId> {
    let local: TimeZone = sao_paulo();
    calendar
        .store()
        .on_day(date(year, month, day), &local)
        .into_iter()
        .map(|occurrence| occurrence.id)
        .collect()
}

fn titles(calendar: &Calendar, year: i32, month: u8, day: u8) -> Vec<String> {
    let local: TimeZone = sao_paulo();
    calendar
        .store()
        .on_day(date(year, month, day), &local)
        .into_iter()
        .map(|occurrence| format!("{} {}", occurrence.start.hour, occurrence.title))
        .collect()
}

fn text(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

const WEEKLY: &str = "SUMMARY:Reunião de equipe\nDTSTART;TZID=America/Sao_Paulo:20261206T090000\nDTEND;TZID=America/Sao_Paulo:20261206T100000\nRRULE:FREQ=WEEKLY";
const SINGLE: &str = "SUMMARY:Dentista\nDTSTART;TZID=America/Sao_Paulo:20261213T150000\nDTEND;TZID=America/Sao_Paulo:20261213T160000";

#[test]
fn a_new_event_is_an_hour_long_from_the_next_full_hour_today_and_from_nine_on_another_day() {
    let today = civil(2026, 12, 13, 14, 20);
    let draft = Draft::fresh(date(2026, 12, 13), today);
    assert_eq!(
        (draft.start, draft.end),
        (civil(2026, 12, 13, 15, 0), civil(2026, 12, 13, 16, 0))
    );
    assert_eq!(draft.repeat, Choice::Never);
    assert!(!draft.all_day && draft.title.is_empty());
    let later = Draft::fresh(date(2026, 12, 20), today);
    assert_eq!(
        (later.start, later.end),
        (civil(2026, 12, 20, 9, 0), civil(2026, 12, 20, 10, 0))
    );
    // the last hour of the day, it goes over midnight
    let late = Draft::fresh(date(2026, 12, 13), civil(2026, 12, 13, 23, 30));
    assert_eq!(
        (late.start, late.end),
        (civil(2026, 12, 13, 23, 0), civil(2026, 12, 14, 0, 0))
    );
    assert_eq!(late.problem(), None);
}

#[test]
fn the_end_can_never_be_before_the_start() {
    let mut draft = Draft::fresh(date(2026, 12, 20), civil(2026, 12, 13, 10, 0));
    assert_eq!(draft.problem(), None);
    draft.end = civil(2026, 12, 20, 8, 59);
    assert_eq!(
        draft.problem().as_deref(),
        Some("O fim do evento não pode ser antes do início.")
    );
    draft.end = draft.start;
    assert_eq!(draft.problem(), None, "an event of no length is allowed");
    draft.all_day = true;
    draft.end = civil(2026, 12, 19, 0, 0);
    assert!(draft.problem().is_some(), "the last day is before the first");
    draft.end = civil(2026, 12, 20, 0, 0);
    assert_eq!(draft.problem(), None, "one day long");
}

#[test]
fn moving_the_start_takes_the_end_along_and_keeps_the_length() {
    let mut draft = Draft::fresh(date(2026, 12, 20), civil(2026, 12, 13, 10, 0));
    // half an hour long: a day that is not today starts at 9, and the end is moved from there
    draft.start = civil(2026, 12, 20, 10, 0);
    draft.end = civil(2026, 12, 20, 10, 30);
    draft.move_start(civil(2026, 12, 21, 23, 45));
    assert_eq!(
        (draft.start, draft.end),
        (civil(2026, 12, 21, 23, 45), civil(2026, 12, 22, 0, 15))
    );
    // an end that was already before the start is not dragged along
    draft.end = civil(2026, 12, 21, 20, 0);
    draft.move_start(civil(2026, 12, 21, 22, 0));
    assert_eq!(draft.end, civil(2026, 12, 21, 20, 0));
    assert!(draft.problem().is_some());
    assert_eq!(shifted(civil(2026, 12, 31, 23, 59), 60), civil(2027, 1, 1, 0, 0));
    assert_eq!(
        shifted(civil(2026, 1, 1, 0, 0), -900),
        civil(2025, 12, 31, 23, 45)
    );
}

#[test]
fn a_new_event_is_written_to_the_file_in_the_zone_of_the_machine() {
    in_a_loop(|_| {
        let (calendar, path) = empty("create");
        let mut draft = Draft::fresh(date(2026, 12, 14), civil(2026, 12, 13, 10, 0));
        draft.title = "  Dentista ".into();
        draft.location = "Clínica Sorriso".into();
        draft.notes = "Levar o exame\n".into();
        create(&calendar, &draft, &now()).unwrap();
        let written = text(&path);
        assert!(written.contains("SUMMARY:Dentista\r\n"), "{written}");
        assert!(
            written.contains("DTSTART;TZID=America/Sao_Paulo:20261214T090000"),
            "{written}"
        );
        assert!(
            written.contains("DTEND;TZID=America/Sao_Paulo:20261214T100000"),
            "{written}"
        );
        assert!(written.contains("LOCATION:Clínica Sorriso"), "{written}");
        assert!(written.contains("DESCRIPTION:Levar o exame\r\n"), "{written}");
        assert_eq!(titles(&calendar, 2026, 12, 14), ["9 Dentista"]);
    });
}

#[test]
fn a_new_whole_day_event_ends_on_the_day_after_its_last_day() {
    in_a_loop(|_| {
        let (calendar, path) = empty("create-days");
        let mut draft = Draft::fresh(date(2026, 12, 24), civil(2026, 12, 13, 10, 0));
        draft.title = "Recesso".into();
        draft.all_day = true;
        draft.end = civil(2026, 12, 26, 0, 0);
        create(&calendar, &draft, &now()).unwrap();
        let written = text(&path);
        assert!(written.contains("DTSTART;VALUE=DATE:20261224"), "{written}");
        assert!(written.contains("DTEND;VALUE=DATE:20261227"), "{written}");
        assert_eq!(titles(&calendar, 2026, 12, 26), ["0 Recesso"]);
        assert!(titles(&calendar, 2026, 12, 27).is_empty());
    });
}

#[test]
fn a_new_event_may_repeat() {
    in_a_loop(|_| {
        for (choice, rule) in [
            (Choice::Daily, "FREQ=DAILY"),
            (Choice::Weekly, "FREQ=WEEKLY"),
            (Choice::Monthly, "FREQ=MONTHLY"),
            (Choice::Yearly, "FREQ=YEARLY"),
        ] {
            let (calendar, path) = empty("create-repeat");
            let mut draft = Draft::fresh(date(2026, 12, 14), civil(2026, 12, 13, 10, 0));
            draft.title = "Pagar o aluguel".into();
            draft.repeat = choice;
            create(&calendar, &draft, &now()).unwrap();
            assert!(text(&path).contains(&format!("RRULE:{rule}")), "{choice:?}");
        }
    });
}

#[test]
fn what_is_not_a_calendar_is_not_written_over() {
    in_a_loop(|_| {
        let path = folder("create-blocked").join("calendar.ics");
        std::fs::write(&path, "isto não é um calendário").unwrap();
        let calendar = Calendar::open(path.clone(), || {});
        assert!(calendar.problem().is_some());
        let mut draft = Draft::fresh(date(2026, 12, 14), civil(2026, 12, 13, 10, 0));
        draft.title = "Dentista".into();
        assert!(matches!(
            create(&calendar, &draft, &now()),
            Err(Error::Blocked(_))
        ));
        assert_eq!(text(&path), "isto não é um calendário");
    });
}

#[test]
fn the_form_of_an_event_is_what_it_was_on_the_machines_clock() {
    let store = crate::store(&[SINGLE]);
    let id = store
        .on_day(date(2026, 12, 13), &sao_paulo())
        .into_iter()
        .next()
        .unwrap()
        .id;
    let loaded = Draft::load(&store, &id, &zones()).unwrap();
    assert!(!loaded.repeats);
    let draft = loaded.draft;
    assert_eq!(draft.title, "Dentista");
    assert_eq!(
        (draft.start, draft.end),
        (civil(2026, 12, 13, 15, 0), civil(2026, 12, 13, 16, 0))
    );
    assert_eq!(draft.repeat, Choice::Never);
    // an event in another zone is read on the machine's clock: noon in New York is 14:00 here
    let new_york = crate::store(&[
        "SUMMARY:Chamada\nDTSTART;TZID=America/New_York:20261213T120000\nDTEND;TZID=America/New_York:20261213T130000",
    ]);
    let id = new_york
        .on_day(date(2026, 12, 13), &sao_paulo())
        .into_iter()
        .next()
        .unwrap()
        .id;
    let draft = Draft::load(&new_york, &id, &zones()).unwrap().draft;
    assert_eq!(draft.start, civil(2026, 12, 13, 14, 0));
}

#[test]
fn a_whole_day_event_is_shown_with_its_last_day_not_the_day_after() {
    let store = crate::store(&["SUMMARY:Viagem\nDTSTART;VALUE=DATE:20261211\nDTEND;VALUE=DATE:20261216"]);
    let id = store
        .on_day(date(2026, 12, 12), &sao_paulo())
        .into_iter()
        .next()
        .unwrap()
        .id;
    let draft = Draft::load(&store, &id, &zones()).unwrap().draft;
    assert!(draft.all_day);
    assert_eq!(
        (draft.start.date, draft.end.date),
        (date(2026, 12, 11), date(2026, 12, 15))
    );
}

#[test]
fn editing_a_single_event_changes_it_and_keeps_what_the_form_does_not_show() {
    in_a_loop(|_| {
        let (calendar, path) = open(
            "edit-single",
            &[
                "SUMMARY:Dentista\nDTSTART:20261213T180000Z\nDTEND:20261213T190000Z\nATTENDEE:mailto:clinica\nSEQUENCE:2",
            ],
        );
        let id = ids(&calendar, 2026, 12, 13).remove(0);
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        draft.title = "Dentista (retorno)".into();
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        let written = text(&path);
        assert!(written.contains("SUMMARY:Dentista (retorno)"), "{written}");
        // the time was not touched: it stays UTC as the file had it
        assert!(written.contains("DTSTART:20261213T180000Z"), "{written}");
        assert!(written.contains("ATTENDEE:mailto:clinica"), "{written}");
        assert!(written.contains("SEQUENCE:3"), "{written}");
    });
}

#[test]
fn moving_a_single_event_puts_it_in_the_zone_of_the_machine() {
    in_a_loop(|_| {
        let (calendar, path) = open("edit-move", &[SINGLE]);
        let id = ids(&calendar, 2026, 12, 13).remove(0);
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        draft.start = civil(2026, 12, 15, 10, 30);
        draft.end = civil(2026, 12, 15, 11, 0);
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        let written = text(&path);
        assert!(
            written.contains("DTSTART;TZID=America/Sao_Paulo:20261215T103000"),
            "{written}"
        );
        assert!(titles(&calendar, 2026, 12, 13).is_empty());
        assert_eq!(titles(&calendar, 2026, 12, 15), ["10 Dentista"]);
    });
}

#[test]
fn an_event_can_start_to_repeat_and_stop() {
    in_a_loop(|_| {
        let (calendar, path) = open("edit-repeat", &[SINGLE]);
        let id = ids(&calendar, 2026, 12, 13).remove(0);
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        draft.repeat = Choice::Weekly;
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        assert!(text(&path).contains("RRULE:FREQ=WEEKLY"));
        assert_eq!(titles(&calendar, 2026, 12, 20), ["15 Dentista"]);
        let id = ids(&calendar, 2026, 12, 13).remove(0);
        let loaded = Draft::load(&calendar.store(), &id, &zones()).unwrap();
        assert!(loaded.repeats);
        assert_eq!(loaded.draft.repeat, Choice::Weekly);
        let mut draft = loaded.draft;
        draft.repeat = Choice::Never;
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        assert!(!text(&path).contains("RRULE"));
        assert!(titles(&calendar, 2026, 12, 20).is_empty());
    });
}

#[test]
fn only_this_occurrence_of_a_series_is_changed() {
    in_a_loop(|_| {
        let (calendar, path) = open("edit-only", &[WEEKLY]);
        let id = ids(&calendar, 2026, 12, 20).remove(0);
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        draft.title = "Reunião de equipe (online)".into();
        draft.start = civil(2026, 12, 20, 14, 0);
        draft.end = civil(2026, 12, 20, 15, 0);
        // the repetition on the form is the series', and is not for this one
        assert_eq!(draft.repeat, Choice::Weekly);
        save(&calendar, &id, &draft, Scope::Only, &now()).unwrap();
        let written = text(&path);
        assert!(
            written.contains("RECURRENCE-ID;TZID=America/Sao_Paulo:20261220T090000"),
            "{written}"
        );
        assert!(written.contains("RRULE:FREQ=WEEKLY"), "the series stays");
        assert_eq!(titles(&calendar, 2026, 12, 20), ["14 Reunião de equipe (online)"]);
        assert_eq!(titles(&calendar, 2026, 12, 13), ["9 Reunião de equipe"]);
        assert_eq!(titles(&calendar, 2026, 12, 27), ["9 Reunião de equipe"]);
    });
}

#[test]
fn all_of_a_series_is_changed_from_one_of_its_occurrences() {
    in_a_loop(|_| {
        let (calendar, _) = open("edit-all", &[WEEKLY]);
        let id = ids(&calendar, 2026, 12, 20).remove(0);
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        draft.title = "Reunião geral".into();
        // an hour later, and a day later than the one that was chosen
        draft.start = civil(2026, 12, 21, 10, 0);
        draft.end = civil(2026, 12, 21, 11, 0);
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        // every week, from the day after the series' first one
        assert_eq!(titles(&calendar, 2026, 12, 7), ["10 Reunião geral"]);
        assert_eq!(titles(&calendar, 2026, 12, 14), ["10 Reunião geral"]);
        assert_eq!(titles(&calendar, 2026, 12, 21), ["10 Reunião geral"]);
        assert!(titles(&calendar, 2026, 12, 13).is_empty());
    });
}

#[test]
fn all_of_a_series_keeps_its_hours_when_only_the_title_is_changed() {
    in_a_loop(|_| {
        let (calendar, path) = open("edit-all-title", &[WEEKLY]);
        let id = ids(&calendar, 2026, 12, 20).remove(0);
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        draft.title = "Reunião geral".into();
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        // the series' own start, the 6th, and not the occurrence's
        assert!(text(&path).contains("DTSTART;TZID=America/Sao_Paulo:20261206T090000"));
        assert_eq!(titles(&calendar, 2026, 12, 6), ["9 Reunião geral"]);
    });
}

#[test]
fn a_repetition_the_form_does_not_edit_is_kept_unless_another_is_chosen() {
    in_a_loop(|_| {
        for rule in [
            "FREQ=WEEKLY;INTERVAL=2",
            "FREQ=MONTHLY;BYDAY=2SU",
            "FREQ=DAILY;COUNT=5",
            "FREQ=HOURLY",
        ] {
            let events = format!(
                "SUMMARY:Rodízio\nDTSTART;TZID=America/Sao_Paulo:20261206T090000\nDTEND;TZID=America/Sao_Paulo:20261206T100000\nRRULE:{rule}"
            );
            let (calendar, path) = open("edit-custom", &[&events]);
            let id = ids(&calendar, 2026, 12, 6).remove(0);
            let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
            assert_eq!(draft.repeat, Choice::Custom, "{rule}");
            draft.title = "Rodízio de limpeza".into();
            save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
            let written = text(&path);
            assert!(
                written.contains(&format!("RRULE:{rule}")),
                "{rule} lost:\n{written}"
            );
            assert!(written.contains("Rodízio de limpeza"));
            // another choice replaces it
            let id = ids(&calendar, 2026, 12, 6).remove(0);
            let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
            draft.repeat = Choice::Daily;
            save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
            let written = text(&path);
            assert!(written.contains("RRULE:FREQ=DAILY"), "{rule}:\n{written}");
            assert!(!written.contains(rule), "{rule}:\n{written}");
        }
    });
}

#[test]
fn the_repetitions_the_form_offers_are_told_from_the_rules_that_say_the_same() {
    use koema_shell::events::{event::Repeat, rule::Rule};
    let start = date(2026, 12, 6); // a Sunday
    let rule = |text: &str| Repeat::Rule(Rule::parse(text).unwrap());
    for (text, wanted) in [
        ("FREQ=DAILY", Choice::Daily),
        ("FREQ=WEEKLY", Choice::Weekly),
        ("FREQ=WEEKLY;BYDAY=SU", Choice::Weekly),
        ("FREQ=WEEKLY;BYDAY=MO", Choice::Custom),
        ("FREQ=WEEKLY;BYDAY=SU,MO", Choice::Custom),
        ("FREQ=MONTHLY", Choice::Monthly),
        ("FREQ=MONTHLY;BYMONTHDAY=6", Choice::Monthly),
        ("FREQ=MONTHLY;BYMONTHDAY=7", Choice::Custom),
        ("FREQ=MONTHLY;BYDAY=1SU", Choice::Custom),
        ("FREQ=YEARLY", Choice::Yearly),
        ("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=6", Choice::Yearly),
        ("FREQ=YEARLY;BYMONTH=11", Choice::Custom),
        ("FREQ=DAILY;INTERVAL=2", Choice::Custom),
        ("FREQ=DAILY;UNTIL=20261231", Choice::Custom),
    ] {
        assert_eq!(Choice::of(&rule(text), start), wanted, "{text}");
    }
    assert_eq!(Choice::of(&Repeat::None, start), Choice::Never);
    assert_eq!(Choice::of(&Repeat::Unsupported, start), Choice::Custom);
    assert_eq!(
        Choice::OFFERED.map(Choice::label),
        ["Não repete", "Todo dia", "Toda semana", "Todo mês", "Todo ano"]
    );
    assert_eq!(Choice::Custom.label(), "Repetição personalizada");
}

#[test]
fn deleting_one_occurrence_takes_it_out_of_the_series_and_deleting_all_takes_the_series() {
    in_a_loop(|_| {
        let (calendar, path) = open("delete", &[WEEKLY]);
        let id = ids(&calendar, 2026, 12, 20).remove(0);
        delete(&calendar, &id, Scope::Only, &now()).unwrap();
        assert!(
            text(&path).contains("EXDATE;TZID=America/Sao_Paulo:20261220T090000"),
            "{}",
            text(&path)
        );
        assert!(titles(&calendar, 2026, 12, 20).is_empty());
        assert_eq!(titles(&calendar, 2026, 12, 27), ["9 Reunião de equipe"]);
        let id = ids(&calendar, 2026, 12, 27).remove(0);
        delete(&calendar, &id, Scope::All, &now()).unwrap();
        assert!(!text(&path).contains("Reunião"));
        assert!(titles(&calendar, 2026, 12, 27).is_empty());
    });
}

#[test]
fn an_event_that_is_gone_cannot_be_changed_or_deleted() {
    in_a_loop(|_| {
        let (calendar, _) = open("gone", &[SINGLE]);
        let id = ids(&calendar, 2026, 12, 13).remove(0);
        let draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        delete(&calendar, &id, Scope::All, &now()).unwrap();
        assert!(matches!(
            delete(&calendar, &id, Scope::All, &now()),
            Err(Error::Event(_))
        ));
        assert!(matches!(
            save(&calendar, &id, &draft, Scope::All, &now()),
            Err(Error::Event(_))
        ));
        assert!(matches!(
            save(&calendar, &id, &draft, Scope::Only, &now()),
            Err(Error::Event(_))
        ));
    });
}

const ALARM: &str = "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:x\nTRIGGER:-PT15M\nEND:VALARM";

/// What the file says of the alarms of the event, written as on disk.
fn alarms_in(path: &std::path::Path) -> Vec<String> {
    text(path)
        .replace("\r\n ", "")
        .replace("\r\n", "\n")
        .split("BEGIN:VALARM\n")
        .skip(1)
        .map(|alarm| {
            alarm
                .split("END:VALARM")
                .next()
                .unwrap()
                .replace('\n', " ")
                .trim()
                .to_owned()
        })
        .collect()
}

#[test]
fn a_new_event_has_a_reminder_a_quarter_of_an_hour_before_and_a_new_whole_day_one_has_na_hora() {
    let draft = Draft::fresh(date(2026, 12, 13), civil(2026, 12, 13, 10, 0));
    assert_eq!(draft.remind, Remind::Min15);
    assert_eq!(Remind::default_for(true), Remind::AtStart);
    // the switch of a new event carries the reminder along while the person has not chosen one
    let mut draft = draft;
    draft.set_all_day(true, true);
    assert_eq!(draft.remind, Remind::AtStart);
    draft.set_all_day(false, true);
    assert_eq!(draft.remind, Remind::Min15);
    draft.remind = Remind::Hour1;
    draft.set_all_day(true, true);
    assert_eq!(draft.remind, Remind::Hour1, "chosen: it stays");
    // an event that exists never has its reminder changed by the switch
    let mut existing = Draft::fresh(date(2026, 12, 13), civil(2026, 12, 13, 10, 0));
    existing.set_all_day(true, false);
    assert_eq!(existing.remind, Remind::Min15);
}

#[test]
fn the_field_offers_the_seven_choices_in_order_and_says_them_in_words() {
    let words: Vec<String> = Remind::OFFERED.iter().map(|choice| choice.label()).collect();
    assert_eq!(
        words,
        [
            "Nunca",
            "Na hora",
            "5 min antes",
            "15 min antes",
            "30 min antes",
            "1 h antes",
            "1 dia antes"
        ]
    );
    assert_eq!(Remind::Custom.label(), "Lembrete do arquivo");
}

#[test]
fn a_new_event_is_written_with_the_alarm_the_field_says_and_none_for_nunca() {
    in_a_loop(|_| {
        let (calendar, path) = empty("remind-new");
        let mut draft = Draft::fresh(date(2026, 12, 14), civil(2026, 12, 13, 10, 0));
        draft.title = "Dentista".into();
        create(&calendar, &draft, &now()).unwrap();
        assert_eq!(
            alarms_in(&path),
            ["ACTION:DISPLAY DESCRIPTION:Reminder TRIGGER:-PT15M"]
        );
        draft.title = "Sem aviso".into();
        draft.remind = Remind::Never;
        create(&calendar, &draft, &now()).unwrap();
        assert_eq!(alarms_in(&path).len(), 1, "the second has none");
        draft.title = "De dia inteiro".into();
        draft.remind = Remind::Min15;
        draft.set_all_day(true, true);
        draft.end = draft.start;
        create(&calendar, &draft, &now()).unwrap();
        assert!(alarms_in(&path).contains(&"ACTION:DISPLAY DESCRIPTION:Reminder TRIGGER:PT9H".to_owned()));
    });
}

#[test]
fn an_event_that_was_read_shows_what_it_has_and_saving_it_untouched_changes_no_alarm() {
    in_a_loop(|_| {
        for (lines, shown) in [
            (SINGLE.to_owned(), Remind::Never),
            (format!("{SINGLE}\n{ALARM}"), Remind::Min15),
            (
                format!("{SINGLE}\n{}", ALARM.replace("-PT15M", "-PT10M")),
                Remind::Custom,
            ),
            (format!("{SINGLE}\n{ALARM}\n{ALARM}"), Remind::Custom),
            // an alarm that sends an e-mail never goes off here, and the list does not speak for it
            (
                format!("{SINGLE}\n{}", ALARM.replace("DISPLAY", "EMAIL")),
                Remind::Never,
            ),
        ] {
            let (calendar, path) = open("remind-read", &[&lines]);
            let id = ids(&calendar, 2026, 12, 13)[0].clone();
            let loaded = Draft::load(&calendar.store(), &id, &zones()).unwrap();
            assert_eq!(loaded.draft.remind, shown, "{lines}");
            let before = alarms_in(&path);
            let mut draft = loaded.draft;
            draft.title = "Dentista, outra vez".into();
            save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
            assert_eq!(alarms_in(&path), before, "{lines}");
        }
    });
}

#[test]
fn choosing_another_reminder_replaces_the_alarms_of_the_event_and_nunca_takes_them_all() {
    in_a_loop(|_| {
        let (calendar, path) = open("remind-choose", &[&format!("{SINGLE}\n{ALARM}\n{ALARM}")]);
        let id = ids(&calendar, 2026, 12, 13)[0].clone();
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        assert_eq!(draft.remind, Remind::Custom);
        draft.remind = Remind::Min30;
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        assert_eq!(
            alarms_in(&path),
            ["ACTION:DISPLAY DESCRIPTION:Reminder TRIGGER:-PT30M"]
        );
        draft.remind = Remind::Never;
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        assert!(alarms_in(&path).is_empty());
        draft.remind = Remind::Day1;
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        assert_eq!(
            alarms_in(&path),
            ["ACTION:DISPLAY DESCRIPTION:Reminder TRIGGER:-P1D"]
        );
    });
}

#[test]
fn turning_a_whole_day_on_for_an_event_says_its_reminder_the_whole_day_way() {
    in_a_loop(|_| {
        let (calendar, path) = open("remind-switch", &[&format!("{SINGLE}\n{ALARM}")]);
        let id = ids(&calendar, 2026, 12, 13)[0].clone();
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        draft.set_all_day(true, false);
        draft.end = draft.start;
        assert_eq!(draft.remind, Remind::Min15);
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        assert_eq!(alarms_in(&path), ["ACTION:DISPLAY DESCRIPTION:x TRIGGER:PT8H45M"]);
        let id = ids(&calendar, 2026, 12, 13)[0].clone();
        let back = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        assert_eq!((back.all_day, back.remind), (true, Remind::Min15));
    });
}

#[test]
fn the_reminder_of_one_occurrence_is_its_own_and_the_series_keeps_its_own() {
    in_a_loop(|_| {
        let (calendar, path) = open("remind-only", &[&format!("{WEEKLY}\n{ALARM}")]);
        let second = ids(&calendar, 2026, 12, 13)[0].clone();
        let mut draft = Draft::load(&calendar.store(), &second, &zones()).unwrap().draft;
        assert_eq!(draft.remind, Remind::Min15);
        draft.remind = Remind::Hour1;
        save(&calendar, &second, &draft, Scope::Only, &now()).unwrap();
        let after = alarms_in(&path);
        assert_eq!(after.len(), 2, "the series' and the replacement's");
        assert!(after.iter().any(|alarm| alarm.ends_with("TRIGGER:-PT1H")));
        assert!(after.iter().any(|alarm| alarm.ends_with("TRIGGER:-PT15M")));
        let master = Draft::load(&calendar.store(), &ids(&calendar, 2026, 12, 6)[0], &zones()).unwrap();
        assert_eq!(master.draft.remind, Remind::Min15);
    });
}

#[test]
fn the_reminder_that_the_form_does_not_show_is_kept_whole_through_every_kind_of_save() {
    in_a_loop(|_| {
        let odd = "BEGIN:VALARM\nACTION:AUDIO\nTRIGGER;RELATED=END:-PT1H\nATTACH;VALUE=URI:Basso\nX-OWN:1\nEND:VALARM";
        let (calendar, path) = open("remind-kept", &[&format!("{WEEKLY}\n{odd}")]);
        let first = alarms_in(&path);
        let id = ids(&calendar, 2026, 12, 13)[0].clone();
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        assert_eq!(draft.remind, Remind::Custom);
        draft.location = "Sala 3".into();
        save(&calendar, &id, &draft, Scope::Only, &now()).unwrap();
        assert_eq!(alarms_in(&path).len(), 2);
        save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
        for alarm in alarms_in(&path) {
            assert_eq!(alarm, first[0], "as it came");
        }
    });
}

#[test]
fn saving_the_whole_series_from_an_occurrence_that_has_a_reminder_of_its_own_leaves_the_series_its_own() {
    in_a_loop(|_| {
        let (calendar, path) = open("remind-all", &[&format!("{WEEKLY}\n{ALARM}")]);
        let second = ids(&calendar, 2026, 12, 13)[0].clone();
        let mut draft = Draft::load(&calendar.store(), &second, &zones()).unwrap().draft;
        draft.remind = Remind::Hour1;
        save(&calendar, &second, &draft, Scope::Only, &now()).unwrap();
        // the same occurrence, now with its own reminder, and a new title for the whole series
        let mut again = Draft::load(&calendar.store(), &second, &zones()).unwrap().draft;
        assert_eq!(again.remind, Remind::Hour1);
        again.title = "Reunião de todos".into();
        save(&calendar, &second, &again, Scope::All, &now()).unwrap();
        let first = ids(&calendar, 2026, 12, 6)[0].clone();
        let master = Draft::load(&calendar.store(), &first, &zones()).unwrap().draft;
        assert_eq!(
            (master.title.as_str(), master.remind),
            ("Reunião de todos", Remind::Min15)
        );
        assert!(text(&path).contains("TRIGGER:-PT15M") && text(&path).contains("TRIGGER:-PT1H"));
        // an occurrence given no reminder does not take the series' away when the series is saved
        // from it with nothing said of the reminder
        let mut none = Draft::load(&calendar.store(), &second, &zones()).unwrap().draft;
        none.remind = Remind::Never;
        save(&calendar, &second, &none, Scope::Only, &now()).unwrap();
        let mut again = Draft::load(&calendar.store(), &second, &zones()).unwrap().draft;
        assert_eq!(again.remind, Remind::Never);
        again.title = "Reunião de novo".into();
        save(&calendar, &second, &again, Scope::All, &now()).unwrap();
        let master = Draft::load(&calendar.store(), &first, &zones()).unwrap().draft;
        assert_eq!(
            (master.title.as_str(), master.remind),
            ("Reunião de novo", Remind::Min15)
        );
        // said on purpose, it is the series' too
        again.remind = Remind::Min30;
        save(&calendar, &second, &again, Scope::All, &now()).unwrap();
        let master = Draft::load(&calendar.store(), &first, &zones()).unwrap().draft;
        assert_eq!(master.remind, Remind::Min30);
    });
}

// What "Avisar" changes: only the alarms the Shell goes off by. An alarm that another program put on
// the event (an e-mail, a program to run, an action or a time this does not know) is not the list's
// to change, whatever is chosen, "Nunca" included.

/// An alarm another program put on an event: it sends an e-mail, which the Shell never does.
const EMAIL_ALARM: &str = "BEGIN:VALARM\nACTION:EMAIL\nTRIGGER:-PT1H\nSUMMARY:Dentista\nDESCRIPTION:Lembrete por e-mail\nATTENDEE:mailto:someone@example-org\nX-OUTRO-PROGRAMA:1\nEND:VALARM";
/// The same kind, with what makes a line hard to keep: a long text folded where this writes the
/// fold (75 octets, on the edge of a letter), a quoted parameter with a comma, a property and a
/// parameter of the program's own.
const ODD_EMAIL_ALARM: &str = "BEGIN:VALARM\nACTION:EMAIL\nTRIGGER:-PT1H\nDESCRIPTION:Lembrete enviado por e-mail pelo outro programa; guarde este te\n xto inteiro, sem cortar nem juntar nada, nem a acentuação: ção.\nATTENDEE;CN=\"Fulana, de Teste\":mailto:someone@example-org\nX-OUTRO-PROGRAMA;X-FLAG=sim:1\nEND:VALARM";
/// An alarm that runs a program, from the end of the event: not the list's either.
const ODD_PROCEDURE_ALARM: &str = "BEGIN:VALARM\nACTION:PROCEDURE\nTRIGGER;RELATED=END:PT5M\nATTACH;FMTTYPE=application/octet-stream:ftp://example.org/p.sh\nX-OWN:2\nEND:VALARM";
/// The alarm the list makes for "15 min antes", as the file has it.
const OURS_15: &str = "ACTION:DISPLAY DESCRIPTION:Reminder TRIGGER:-PT15M";

/// `block` as a file says it: CRLF line ends.
fn crlf(block: &str) -> String {
    block.replace('\n', "\r\n")
}
/// `alarm` the way `alarms_in` lists it.
fn listed(alarm: &str) -> String {
    alarm
        .replace("\n ", "")
        .lines()
        .filter(|line| !line.starts_with("BEGIN:") && !line.starts_with("END:"))
        .collect::<Vec<_>>()
        .join(" ")
}
/// The calendar file `text` (as it is on disk), opened.
fn open_text(name: &str, text: &str) -> (Rc<Calendar>, std::path::PathBuf) {
    let path = folder(name).join("calendar.ics");
    std::fs::write(&path, text).unwrap();
    (Calendar::open(path.clone(), || {}), path)
}
/// What the list says of the event of the 13th.
fn shown(calendar: &Calendar) -> Remind {
    let id = ids(calendar, 2026, 12, 13)[0].clone();
    Draft::load(&calendar.store(), &id, &zones())
        .unwrap()
        .draft
        .remind
}
/// Chooses `remind` in the list of the event of the 13th, and saves the whole of it.
fn choose(calendar: &Calendar, remind: Remind) {
    let id = ids(calendar, 2026, 12, 13)[0].clone();
    let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
    draft.remind = remind;
    save(calendar, &id, &draft, Scope::All, &now()).unwrap();
}
/// The file `text` after the event of the 13th is saved from the form with `choice` made in the
/// list, and after the same save with nothing touched (a folder of its own each, the same clock).
fn saved_both_ways(name: &str, source: &str, choice: Remind) -> (String, String) {
    let (edited, untouched) = (
        open_text(&format!("{name}-edited"), source),
        open_text(&format!("{name}-untouched"), source),
    );
    choose(&edited.0, choice);
    let id = ids(&untouched.0, 2026, 12, 13)[0].clone();
    let draft = Draft::load(&untouched.0.store(), &id, &zones()).unwrap().draft;
    save(&untouched.0, &id, &draft, Scope::All, &now()).unwrap();
    (text(&edited.1), text(&untouched.1))
}

#[test]
fn an_event_with_only_an_alarm_of_another_program_shows_nunca_and_a_choice_adds_ours_beside_it() {
    in_a_loop(|_| {
        let (calendar, path) = open("remind-foreign-only", &[&format!("{SINGLE}\n{EMAIL_ALARM}")]);
        assert_eq!(
            shown(&calendar),
            Remind::Never,
            "the list speaks for what goes off here"
        );
        choose(&calendar, Remind::Min15);
        assert_eq!(alarms_in(&path), [listed(EMAIL_ALARM), OURS_15.to_owned()]);
        assert!(
            text(&path).contains(&crlf(EMAIL_ALARM)),
            "the e-mail alarm as it was"
        );
        assert_eq!(shown(&calendar), Remind::Min15);
        // and the file that was written is read as the same two alarms by the next to open it
        let again = Calendar::open(path.clone(), || {});
        assert_eq!(shown(&again), Remind::Min15);
    });
}

#[test]
fn choosing_another_reminder_or_nunca_leaves_the_alarm_of_another_program_where_it_is() {
    in_a_loop(|_| {
        for (name, alarms) in [("after", [EMAIL_ALARM, ALARM]), ("before", [ALARM, EMAIL_ALARM])] {
            let lines = format!("{SINGLE}\n{}\n{}", alarms[0], alarms[1]);
            let (calendar, path) = open(&format!("remind-foreign-{name}"), &[&lines]);
            assert_eq!(
                shown(&calendar),
                Remind::Min15,
                "{name}: the e-mail alarm is not counted"
            );
            // what the file lists with the alarm of the list as `ours` (none: gone) and the other where it was
            let expected = |ours: Option<&str>| -> Vec<String> {
                alarms
                    .iter()
                    .filter_map(|alarm| match *alarm == ALARM {
                        true => ours.map(str::to_owned),
                        false => Some(listed(alarm)),
                    })
                    .collect()
            };
            // the alarm of the list is changed in place, and the e-mail does not move
            choose(&calendar, Remind::Min30);
            assert_eq!(
                alarms_in(&path),
                expected(Some("ACTION:DISPLAY DESCRIPTION:x TRIGGER:-PT30M")),
                "{name}"
            );
            assert!(text(&path).contains(&crlf(EMAIL_ALARM)), "{name}: byte for byte");
            // Nunca takes ours and only ours
            choose(&calendar, Remind::Never);
            assert_eq!(alarms_in(&path), expected(None), "{name}");
            assert!(text(&path).contains(&crlf(EMAIL_ALARM)), "{name}: byte for byte");
            assert_eq!(shown(&calendar), Remind::Never);
            // a time again: a new alarm of ours after what is there
            choose(&calendar, Remind::Min5);
            assert_eq!(
                alarms_in(&path),
                [
                    listed(EMAIL_ALARM),
                    "ACTION:DISPLAY DESCRIPTION:Reminder TRIGGER:-PT5M".to_owned()
                ],
                "{name}"
            );
            choose(&calendar, Remind::Never);
            assert_eq!(alarms_in(&path), [listed(EMAIL_ALARM)], "{name}");
        }
    });
}

#[test]
fn two_alarms_of_other_programs_with_odd_lines_come_back_byte_for_byte_whatever_is_chosen() {
    in_a_loop(|_| {
        // the lines are written here as this writes them (CRLF, folds at 75 octets, names in
        // capitals), so what comes back is the same bytes
        let event = format!("{SINGLE}\n{ODD_EMAIL_ALARM}\n{ALARM}\n{ODD_PROCEDURE_ALARM}");
        let source = file(&[&event]).replace('\n', "\r\n");
        for (name, choice) in [
            ("never", Remind::Never),
            ("30", Remind::Min30),
            ("day", Remind::Day1),
        ] {
            let (calendar, path) = open_text(&format!("remind-odd-{name}"), &source);
            assert_eq!(shown(&calendar), Remind::Min15);
            choose(&calendar, choice);
            let saved = text(&path);
            let (first, second) = (
                saved.find(&crlf(ODD_EMAIL_ALARM)),
                saved.find(&crlf(ODD_PROCEDURE_ALARM)),
            );
            assert!(
                first.is_some() && second > first,
                "{name}: not as they came\n{saved}"
            );
            assert_eq!(
                saved.matches("BEGIN:VALARM").count(),
                if choice == Remind::Never { 2 } else { 3 }
            );
            assert_eq!(
                alarms_in(&path)
                    .into_iter()
                    .filter(|alarm| !alarm.contains("ACTION:DISPLAY"))
                    .collect::<Vec<_>>(),
                [listed(ODD_EMAIL_ALARM), listed(ODD_PROCEDURE_ALARM)],
                "{name}"
            );
        }
    });
}

#[test]
fn alarms_of_other_programs_written_in_another_form_keep_every_line_and_are_only_written_as_this_writes() {
    in_a_loop(|_| {
        // lower-case names, LF ends of line and a fold in another place than where this folds: all
        // that is normalised, nothing else (not a line, not a parameter, not a value)
        let came = "BEGIN:VALARM\naction:email\ntrigger:-PT1H\nattendee;cn=\"Fulana, de Teste\":mailto:someone@example-org\ndescription:Lembrete enviado por e-mail pelo outro programa; guarde este texto inteiro, sem co\n rtar nem juntar nada, nem a acentuação: ção.\nx-outro-programa;x-flag=sim:1\nEND:VALARM";
        let went = "BEGIN:VALARM\nACTION:email\nTRIGGER:-PT1H\nATTENDEE;CN=\"Fulana, de Teste\":mailto:someone@example-org\nDESCRIPTION:Lembrete enviado por e-mail pelo outro programa; guarde este te\n xto inteiro, sem cortar nem juntar nada, nem a acentuação: ção.\nX-OUTRO-PROGRAMA;X-FLAG=sim:1\nEND:VALARM";
        let source = file(&[&format!("{SINGLE}\n{came}")]);
        let (edited, untouched) = saved_both_ways("remind-other-form", &source, Remind::Min15);
        assert!(untouched.contains(&crlf(went)), "{untouched}");
        assert!(edited.contains(&crlf(went)), "{edited}");
        // the choice adds the alarm of the list and nothing else changes in the file
        let ours = crlf("BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER:-PT15M\nEND:VALARM\n");
        assert_eq!(edited.replace(&ours, ""), untouched);
        assert_ne!(edited, untouched);
    });
}

#[test]
fn an_event_with_only_alarms_of_the_shell_is_changed_as_before() {
    in_a_loop(|_| {
        // one alarm the list makes, with a line of its own: the time changes in place
        let own = "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:x\nX-OWN:own\nTRIGGER:-PT15M\nEND:VALARM";
        let (calendar, path) = open("remind-own-one", &[&format!("{SINGLE}\n{own}")]);
        choose(&calendar, Remind::Min30);
        assert_eq!(
            alarms_in(&path),
            ["ACTION:DISPLAY DESCRIPTION:x X-OWN:own TRIGGER:-PT30M"]
        );
        choose(&calendar, Remind::Never);
        assert!(alarms_in(&path).is_empty());
        // alarms that go off but that the list does not make (a sound, from the end): replaced by the choice
        let others = "BEGIN:VALARM\nACTION:AUDIO\nTRIGGER:-PT15M\nATTACH;VALUE=URI:Basso\nEND:VALARM\nBEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:x\nTRIGGER;RELATED=END:-PT5M\nEND:VALARM";
        let (calendar, path) = open("remind-own-many", &[&format!("{SINGLE}\n{others}")]);
        assert_eq!(shown(&calendar), Remind::Custom);
        choose(&calendar, Remind::Hour1);
        assert_eq!(
            alarms_in(&path),
            ["ACTION:DISPLAY DESCRIPTION:Reminder TRIGGER:-PT1H"]
        );
        let (calendar, path) = open("remind-own-many-never", &[&format!("{SINGLE}\n{others}")]);
        choose(&calendar, Remind::Never);
        assert!(alarms_in(&path).is_empty());
    });
}

#[test]
fn saving_again_does_not_add_the_alarm_of_the_list_or_the_one_of_another_program_a_second_time() {
    in_a_loop(|_| {
        let (calendar, path) = open("remind-twice", &[&format!("{SINGLE}\n{EMAIL_ALARM}")]);
        let id = ids(&calendar, 2026, 12, 13)[0].clone();
        let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        draft.remind = Remind::Min15;
        // the same draft saved again and again
        for _ in 0..3 {
            save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
            assert_eq!(alarms_in(&path), [listed(EMAIL_ALARM), OURS_15.to_owned()]);
        }
        // what was written, opened and saved again with the same choice, and with another title
        let mut again = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
        assert_eq!(again.remind, Remind::Min15);
        again.title = "Dentista, outra vez".into();
        save(&calendar, &id, &again, Scope::All, &now()).unwrap();
        assert_eq!(alarms_in(&path), [listed(EMAIL_ALARM), OURS_15.to_owned()]);
        // the same choice made twice, and Nunca twice
        for choice in [Remind::Min30, Remind::Min30, Remind::Never, Remind::Never] {
            choose(&calendar, choice);
            let ours = (choice != Remind::Never)
                .then(|| "ACTION:DISPLAY DESCRIPTION:Reminder TRIGGER:-PT30M".to_owned());
            let expected: Vec<String> = [Some(listed(EMAIL_ALARM)), ours].into_iter().flatten().collect();
            assert_eq!(alarms_in(&path), expected, "{choice:?}");
        }
    });
}

#[test]
fn the_rest_of_the_file_is_the_same_whether_or_not_a_reminder_is_chosen() {
    in_a_loop(|_| {
        // three events and a to-do around the one that is edited: properties and components the
        // Shell does not model, folds, and alarms of other programs
        let other_alarm = ALARM.replace("DESCRIPTION:x", "DESCRIPTION:y");
        let before = format!(
            "UID:test-1\r\nDTSTAMP:20261201T000000Z\r\nSUMMARY:Antes\r\nDTSTART;TZID=America/Sao_Paulo:20261212T090000\r\nDTEND;TZID=America/Sao_Paulo:20261212T100000\r\nCATEGORIES:TRABALHO,TESTE\r\nX-OUTRO:um\r\nATTENDEE;CN=Beltrano:mailto:another@example-org\r\n{}\r\n{}\r\n",
            crlf(&other_alarm),
            crlf(ODD_PROCEDURE_ALARM)
        );
        let target = format!(
            "UID:test-2\r\nDTSTAMP:20261201T000000Z\r\n{}\r\n{}\r\n{}\r\n",
            crlf(SINGLE),
            crlf(EMAIL_ALARM),
            crlf(ALARM)
        );
        let after = format!(
            "UID:test-3\r\nDTSTAMP:20261201T000000Z\r\nSUMMARY:Depois\r\nDTSTART;TZID=America/Sao_Paulo:20261214T090000\r\nDTEND;TZID=America/Sao_Paulo:20261214T100000\r\nRRULE:FREQ=WEEKLY;COUNT=2\r\nX-OUTRO:tres\r\n{}\r\n",
            crlf(ODD_EMAIL_ALARM)
        );
        let task = "BEGIN:VTODO\r\nUID:task-1\r\nDTSTAMP:20261201T000000Z\r\nSUMMARY:Pagar a conta\r\nDUE:20261214T150000Z\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Pagar\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VTODO\r\n";
        let text = format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Teste//EN\r\nX-WR-CALNAME:Agenda de teste\r\nCALSCALE:GREGORIAN\r\n\
             BEGIN:VEVENT\r\n{before}END:VEVENT\r\nBEGIN:VEVENT\r\n{target}END:VEVENT\r\n\
             BEGIN:VEVENT\r\n{after}END:VEVENT\r\n{task}END:VCALENDAR\r\n"
        );
        // the alarm of the list changes in place and the e-mail one stays: one line of the file differs
        let (edited, untouched) = saved_both_ways("remind-file-change", &text, Remind::Min30);
        assert_ne!(edited, untouched);
        assert_eq!(edited.replace("TRIGGER:-PT30M", "TRIGGER:-PT15M"), untouched);
        // Nunca: the alarm of the list is gone from that event and the file is the same otherwise
        let (edited, untouched) = saved_both_ways("remind-file-never", &text, Remind::Never);
        assert_eq!(edited, untouched.replace(&format!("{}\r\n", crlf(ALARM)), ""));
        // what is not the edited event has every line it had, folds undone (the writer may put them in
        // another order)
        let lines = |file: &str, from: &str, to: &str| -> Vec<String> {
            let rest = &file[file.find(from).unwrap_or_else(|| panic!("{from}\n{file}"))..];
            let mut lines: Vec<String> = rest[..rest.find(to).unwrap()]
                .replace("\r\n ", "")
                .split("\r\n")
                .map(str::to_owned)
                .collect();
            lines.sort();
            lines
        };
        for (from, to) in [
            ("BEGIN:VEVENT\r\nUID:test-1", "\r\nEND:VEVENT"),
            ("BEGIN:VEVENT\r\nUID:test-3", "\r\nEND:VEVENT"),
            ("BEGIN:VTODO", "\r\nEND:VTODO"),
        ] {
            assert_eq!(lines(&edited, from, to), lines(&text, from, to), "{from}");
        }
        // those three were written here as this writes an event, so they come back byte for byte, whole
        for block in [
            format!("BEGIN:VEVENT\r\n{before}END:VEVENT\r\n"),
            format!("BEGIN:VEVENT\r\n{after}END:VEVENT\r\n"),
            task.to_owned(),
        ] {
            assert!(edited.contains(&block), "{block}\n{edited}");
        }
        // and the properties of the calendar itself are kept (the writer says them in its own order)
        assert!(
            edited.contains("X-WR-CALNAME:Agenda de teste\r\n") && edited.contains("CALSCALE:GREGORIAN\r\n")
        );
    });
}

#[test]
fn turning_a_whole_day_on_does_not_touch_an_alarm_of_another_program() {
    in_a_loop(|_| {
        for (name, event, expected) in [
            (
                "only",
                format!("{SINGLE}\n{EMAIL_ALARM}"),
                vec![listed(EMAIL_ALARM)],
            ),
            (
                "with-ours",
                format!("{SINGLE}\n{EMAIL_ALARM}\n{ALARM}"),
                vec![
                    listed(EMAIL_ALARM),
                    "ACTION:DISPLAY DESCRIPTION:x TRIGGER:PT8H45M".to_owned(),
                ],
            ),
        ] {
            let (calendar, path) = open(&format!("remind-whole-day-{name}"), &[&event]);
            let id = ids(&calendar, 2026, 12, 13)[0].clone();
            let mut draft = Draft::load(&calendar.store(), &id, &zones()).unwrap().draft;
            draft.set_all_day(true, false);
            draft.end = draft.start;
            save(&calendar, &id, &draft, Scope::All, &now()).unwrap();
            assert_eq!(alarms_in(&path), expected, "{name}");
            assert!(text(&path).contains(&crlf(EMAIL_ALARM)), "{name}: byte for byte");
        }
    });
}

#[test]
fn choosing_for_one_occurrence_leaves_the_alarm_of_another_program_in_the_series_and_the_replacement() {
    in_a_loop(|_| {
        let (calendar, path) = open(
            "remind-foreign-only-this",
            &[&format!("{WEEKLY}\n{EMAIL_ALARM}\n{ALARM}")],
        );
        let second = ids(&calendar, 2026, 12, 13)[0].clone();
        let mut draft = Draft::load(&calendar.store(), &second, &zones()).unwrap().draft;
        assert_eq!(draft.remind, Remind::Min15);
        draft.remind = Remind::Hour1;
        save(&calendar, &second, &draft, Scope::Only, &now()).unwrap();
        // the series keeps both of its alarms; the replacement has the e-mail one as the series' and the new time
        let after = alarms_in(&path);
        assert_eq!(after.len(), 4, "{after:?}");
        assert_eq!(
            after
                .iter()
                .filter(|alarm| **alarm == listed(EMAIL_ALARM))
                .count(),
            2
        );
        assert_eq!(
            after
                .iter()
                .filter(|alarm| alarm.ends_with("TRIGGER:-PT15M"))
                .count(),
            1
        );
        assert_eq!(
            after
                .iter()
                .filter(|alarm| alarm.ends_with("TRIGGER:-PT1H") && alarm.starts_with("ACTION:DISPLAY"))
                .count(),
            1
        );
        assert_eq!(text(&path).matches(&crlf(EMAIL_ALARM)).count(), 2);
        let master = Draft::load(&calendar.store(), &ids(&calendar, 2026, 12, 6)[0], &zones()).unwrap();
        assert_eq!(master.draft.remind, Remind::Min15);
    });
}
