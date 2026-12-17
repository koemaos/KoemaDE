//! The list of a day: the order, the hours in the clock's format, the place, the series and what
//! an imported event that is not understood says.

use koema_config::shell::Clock;
use koema_shell::calendar::agenda::{Row, rows};

use crate::{date, sao_paulo, store};

fn day_rows(events: &[&str], year: i32, month: u8, day: u8, clock: Clock) -> Vec<Row> {
    let store = store(events);
    let day = date(year, month, day);
    rows(&store.on_day(day, &sao_paulo()), day, clock)
}

#[test]
fn an_import_says_what_it_brought_in_a_line() {
    use koema_shell::{calendar::agenda::import_text, events::store::ImportReport};
    let report = |added, updated, unchanged, ignored, unsupported_repeat| ImportReport {
        added,
        updated,
        updated_in_doubt: 0,
        unchanged,
        ignored,
        unsupported_repeat,
    };
    assert_eq!(
        import_text(&report(2, 1, 0, 3, 0)),
        "Importado: 2 novos, 1 atualizado, 3 ignorados"
    );
    assert_eq!(import_text(&report(1, 0, 4, 0, 0)), "Importado: 1 novo");
    assert_eq!(
        import_text(&report(3, 0, 0, 0, 2)),
        "Importado: 3 novos, 2 com repetição não suportada"
    );
    assert_eq!(
        import_text(&report(0, 0, 5, 0, 0)),
        "Nada de novo: os eventos do arquivo já estavam aqui."
    );
    assert_eq!(import_text(&report(0, 0, 0, 0, 0)), "O arquivo não tem eventos.");
}

const MEETING: &str = "SUMMARY:Reunião de equipe\nDTSTART;TZID=America/Sao_Paulo:20261213T090000\nDTEND;TZID=America/Sao_Paulo:20261213T100000\nLOCATION:Sala 2";
const BIRTHDAY: &str = "SUMMARY:Aniversário da Ana\nDTSTART;VALUE=DATE:20261213\nDTEND;VALUE=DATE:20261214";
const DENTIST: &str = "SUMMARY:Dentista\nDTSTART;TZID=America/Sao_Paulo:20261213T150000\nDTEND;TZID=America/Sao_Paulo:20261213T153000";

#[test]
fn the_whole_day_comes_first_then_the_others_by_start() {
    let rows = day_rows(&[DENTIST, MEETING, BIRTHDAY], 2026, 12, 13, Clock::Hours24);
    let titles: Vec<_> = rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["Aniversário da Ana", "Reunião de equipe", "Dentista"]);
    assert!(rows[0].all_day && !rows[1].all_day);
}

#[test]
fn each_row_says_when_in_the_format_of_the_clock() {
    let rows = day_rows(&[BIRTHDAY, MEETING, DENTIST], 2026, 12, 13, Clock::Hours24);
    let when: Vec<_> = rows.iter().map(|row| row.when.as_str()).collect();
    assert_eq!(when, ["Dia inteiro", "09:00 – 10:00", "15:00 – 15:30"]);
    let rows = day_rows(&[MEETING, DENTIST], 2026, 12, 13, Clock::Hours12);
    assert_eq!(rows[0].when, "9:00 AM – 10:00 AM");
    assert_eq!(rows[1].when, "3:00 PM – 3:30 PM");
}

#[test]
fn an_event_of_no_length_has_just_its_time() {
    let rows = day_rows(
        &[
            "SUMMARY:Lembrar\nDTSTART;TZID=America/Sao_Paulo:20261213T080000\nDTEND;TZID=America/Sao_Paulo:20261213T080000",
        ],
        2026,
        12,
        13,
        Clock::Hours24,
    );
    assert_eq!(rows[0].when, "08:00");
}

#[test]
fn the_place_is_its_own_line_and_the_title_is_never_empty() {
    let rows = day_rows(
        &[
            MEETING,
            "SUMMARY:\nDTSTART;VALUE=DATE:20261213\nDTEND;VALUE=DATE:20261214",
        ],
        2026,
        12,
        13,
        Clock::Hours24,
    );
    let meeting = rows.iter().find(|row| row.title == "Reunião de equipe").unwrap();
    assert_eq!(meeting.place, "Sala 2");
    let untitled = rows.iter().find(|row| row.title == "Sem título").unwrap();
    assert_eq!(untitled.place, "");
}

#[test]
fn what_goes_over_midnight_says_so_on_each_day() {
    let night = "SUMMARY:Vigília\nDTSTART;TZID=America/Sao_Paulo:20261213T220000\nDTEND;TZID=America/Sao_Paulo:20261215T020000";
    assert_eq!(
        day_rows(&[night], 2026, 12, 13, Clock::Hours24)[0].when,
        "a partir de 22:00"
    );
    assert_eq!(
        day_rows(&[night], 2026, 12, 14, Clock::Hours24)[0].when,
        "Dia inteiro"
    );
    assert_eq!(
        day_rows(&[night], 2026, 12, 15, Clock::Hours24)[0].when,
        "até 02:00"
    );
}

#[test]
fn an_event_that_ends_at_midnight_is_not_on_the_next_day() {
    let late = "SUMMARY:Jantar\nDTSTART;TZID=America/Sao_Paulo:20261213T200000\nDTEND;TZID=America/Sao_Paulo:20261214T000000";
    assert_eq!(
        day_rows(&[late], 2026, 12, 13, Clock::Hours24)[0].when,
        "20:00 – 00:00"
    );
    assert!(day_rows(&[late], 2026, 12, 14, Clock::Hours24).is_empty());
}

#[test]
fn a_series_is_marked_and_a_screen_reader_hears_it() {
    let weekly = "SUMMARY:Reunião de equipe\nDTSTART;TZID=America/Sao_Paulo:20261206T090000\nDTEND;TZID=America/Sao_Paulo:20261206T100000\nRRULE:FREQ=WEEKLY";
    let rows = day_rows(&[weekly], 2026, 12, 13, Clock::Hours24);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].repeats);
    assert_eq!(rows[0].name, "09:00 – 10:00, Reunião de equipe, repete");
    assert!(!day_rows(&[MEETING], 2026, 12, 13, Clock::Hours24)[0].repeats);
}

#[test]
fn what_was_imported_and_is_not_understood_is_said_in_a_line() {
    let hourly = "SUMMARY:Ronda\nDTSTART;TZID=America/Sao_Paulo:20261213T080000\nDTEND;TZID=America/Sao_Paulo:20261213T090000\nRRULE:FREQ=HOURLY";
    let rows = day_rows(&[hourly], 2026, 12, 13, Clock::Hours24);
    assert_eq!(
        rows[0].warning,
        "Repetição não suportada: só a primeira vez aparece."
    );
    let lost =
        "SUMMARY:Chamada\nDTSTART;TZID=Nao/Existe:20261213T080000\nDTEND;TZID=Nao/Existe:20261213T090000";
    let rows = day_rows(&[lost], 2026, 12, 13, Clock::Hours24);
    assert_eq!(rows[0].warning, "Fuso desconhecido: a hora é a deste computador.");
    assert!(
        rows[0]
            .name
            .ends_with("Fuso desconhecido: a hora é a deste computador.")
    );
    assert_eq!(day_rows(&[MEETING], 2026, 12, 13, Clock::Hours24)[0].warning, "");
}
