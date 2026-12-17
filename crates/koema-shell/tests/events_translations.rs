//! The texts of the events in English and Spanish, read from the catalogues as `scripts/po.sh mo`
//! compiles them. Its own test program: the language is the process's, and the other tests of the
//! events are in Portuguese. Without GNU gettext's tools, or the `en_US.UTF-8` locale GNU gettext
//! needs to look at `LANGUAGE`, it says so and passes.

use std::{path::PathBuf, process::Command};

use gettextrs::{LocaleCategory, bind_textdomain_codeset, bindtextdomain, setlocale, textdomain};
use glib::{DateTime, TimeZone};
use koema_config::shell::Clock;
use koema_shell::events::store::Store;

const CALENDAR: &str = "BEGIN:VCALENDAR\nVERSION:2.0\n\
    BEGIN:VEVENT\nUID:a\nDTSTART:20261214T150000\nDTEND:20261214T160000\nSUMMARY:Dentista\nEND:VEVENT\n\
    BEGIN:VEVENT\nUID:b\nDTSTART;VALUE=DATE:20261215\nSUMMARY:Aniversário da Ana\nEND:VEVENT\n\
    BEGIN:VEVENT\nUID:c\nDTSTART:20261217T093000\nSUMMARY:Banco\nEND:VEVENT\n\
    END:VCALENDAR\n";

fn at(hour: i32, minute: i32, day: i32) -> DateTime {
    DateTime::new(
        &TimeZone::new(Some("America/Sao_Paulo")),
        2026,
        12,
        day,
        hour,
        minute,
        0.0,
    )
    .unwrap()
}

/// What the Ilha says at some moments, with one event in the calendar at a time.
fn words(clock: Clock) -> Vec<String> {
    let only = |uid: &str| -> Store {
        let keep: String = CALENDAR
            .split("BEGIN:VEVENT\n")
            .enumerate()
            .filter(|(index, part)| *index == 0 || part.contains(&format!("UID:{uid}\n")))
            .map(|(_, part)| part.split("END:VCALENDAR").next().unwrap().to_owned())
            .collect::<Vec<_>>()
            .join("BEGIN:VEVENT\n");
        Store::parse(format!("{keep}END:VCALENDAR\n").as_bytes()).unwrap()
    };
    vec![
        only("a").next(&at(9, 0, 14), clock).unwrap().text,
        only("a").next(&at(14, 40, 14), clock).unwrap().text,
        only("a").next(&at(15, 10, 14), clock).unwrap().text,
        only("a").next(&at(20, 0, 13), clock).unwrap().text,
        only("b").next(&at(10, 0, 14), clock).unwrap().text,
        only("b").next(&at(10, 0, 15), clock).unwrap().text,
        only("c").next(&at(10, 0, 14), clock).unwrap().text,
        Store::parse(
            b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:d\nDTSTART:20261214T150000\nEND:VEVENT\nEND:VCALENDAR\n",
        )
        .unwrap()
        .next(&at(9, 0, 14), clock)
        .unwrap()
        .text,
        Store::parse(b"BEGIN:VCALENDAR\nVERSION:2.0\n")
            .unwrap_err()
            .text(),
    ]
}

#[test]
fn the_texts_of_the_events_are_in_english_and_in_spanish() {
    let root = env!("CARGO_MANIFEST_DIR").to_owned() + "/../..";
    let mo = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("events-mo");
    let _ = std::fs::remove_dir_all(&mo);
    match Command::new("sh")
        .arg(format!("{root}/scripts/po.sh"))
        .arg("mo")
        .arg(&mo)
        .output()
    {
        Ok(output) if output.status.success() => {}
        other => {
            eprintln!("skipped: the catalogues could not be compiled ({other:?})");
            return;
        }
    }
    // SAFETY: this test program has no other test and starts no thread of its own
    if unsafe { setlocale(LocaleCategory::LcAll, "en_US.UTF-8") }.is_none() {
        eprintln!("skipped: the en_US.UTF-8 locale is not on this machine");
        return;
    }
    bindtextdomain("koema-shell", mo.to_str().unwrap()).unwrap();
    bind_textdomain_codeset("koema-shell", "UTF-8").unwrap();
    textdomain("koema-shell").unwrap();

    let say = |language: &str, clock: Clock| {
        // SAFETY: as above
        unsafe { std::env::set_var("LANGUAGE", language) };
        // GNU gettext looks at the language again when the locale changes
        unsafe { setlocale(LocaleCategory::LcAll, "C") };
        unsafe { setlocale(LocaleCategory::LcAll, "en_US.UTF-8") };
        words(clock)
    };

    assert_eq!(
        say("pt_BR", Clock::Hours24),
        [
            "Dentista às 15:00",
            "Dentista em 20 min",
            "Dentista agora",
            "Dentista amanhã às 15:00",
            "Aniversário da Ana amanhã",
            "Aniversário da Ana hoje",
            "Banco 17/12 às 09:30",
            "Sem título às 15:00",
            "O componente VCALENDAR, aberto na linha 1, não foi fechado: o arquivo parece cortado.",
        ]
    );
    assert_eq!(
        say("en", Clock::Hours24),
        [
            "Dentista at 15:00",
            "Dentista in 20 min",
            "Dentista now",
            "Dentista tomorrow at 15:00",
            "Aniversário da Ana tomorrow",
            "Aniversário da Ana today",
            "Banco 12/17 at 09:30",
            "Untitled at 15:00",
            "The VCALENDAR component, opened on line 1, was never closed: the file looks cut short.",
        ]
    );
    assert_eq!(
        say("es", Clock::Hours24),
        [
            "Dentista a las 15:00",
            "Dentista en 20 min",
            "Dentista ahora",
            "Dentista mañana a las 15:00",
            "Aniversário da Ana mañana",
            "Aniversário da Ana hoy",
            "Banco 17/12 a las 09:30",
            "Sin título a las 15:00",
            "El componente VCALENDAR, abierto en la línea 1, no se cerró: el archivo parece cortado.",
        ]
    );
    // the 12-hour clock of the bar, in the language's own words for the halves of the day
    assert_eq!(say("en", Clock::Hours12)[0], "Dentista at 3:00 PM");
    assert_eq!(say("es", Clock::Hours12)[0], "Dentista a las 3:00 p. m.");
}
