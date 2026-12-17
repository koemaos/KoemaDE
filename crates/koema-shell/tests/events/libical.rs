//! What is written is read by a program that has nothing to do with this code: libical, through
//! its GObject introspection from python (`ICalGLib`), when the machine has both. Without them
//! the test says so and passes, as it has nothing to compare with.

use std::{fs, path::PathBuf, process::Command};

use koema_shell::events::{
    event::{Event, Repeat},
    rule::{ByDay, Freq, Rule, Until},
    store::Store,
    time::{Civil, Date, Weekday, When, Zone},
};

use crate::{civil, date, one, store, zone};

const GOOGLE: &str = include_str!("fixtures/google.ics");
const THUNDERBIRD: &str = include_str!("fixtures/thunderbird.ics");
const NEXTCLOUD: &str = include_str!("fixtures/nextcloud.ics");
const OUTLOOK: &str = include_str!("fixtures/outlook.ics");

fn folder() -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("events-libical");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A calendar made the way the Painel makes one, with every kind of time and repetition.
fn made_by_the_painel() -> Store {
    let sp = zone("America/Sao_Paulo");
    let named =
        |tzid: &str, day: u8, hour: u8| When::Time(civil(2026, 12, day, hour, 0), Zone::Named(tzid.into()));
    let mut calendar = Store::default();
    let mut add = |event: Event| calendar.add(event).unwrap();
    let mut dentist = Event::new(
        "Dentista, com a Dra. Ana; sala 3",
        named("America/Sao_Paulo", 14, 15),
        named("America/Sao_Paulo", 14, 16),
        1_797_000_000,
    );
    dentist.location = "Clínica Sorriso, Rua das Flores 100".into();
    dentist.set_reminder(Some(900));
    dentist.notes = "Levar os exames\nTrazer documento: RG, CPF; cartão do convênio. ".repeat(6);
    add(dentist);
    add(Event::new(
        "Ligar",
        When::Time(civil(2026, 12, 14, 12, 0), Zone::Utc),
        When::Time(civil(2026, 12, 14, 12, 0), Zone::Utc),
        1_797_000_000,
    ));
    add(Event::new(
        "Pausa",
        When::Time(civil(2026, 12, 14, 13, 30), Zone::Floating),
        When::Time(civil(2026, 12, 14, 14, 0), Zone::Floating),
        1_797_000_000,
    ));
    add(Event::new(
        "",
        When::Date(date(2026, 12, 20)),
        When::Date(date(2026, 12, 21)),
        1_797_000_000,
    ));
    let mut christmas = Event::new(
        "Natal",
        When::Date(date(2026, 12, 25)),
        When::Date(date(2026, 12, 26)),
        1_797_000_000,
    );
    christmas.set_reminder(Some(86_400));
    add(christmas);
    add(Event::new(
        "Recesso",
        When::Date(date(2026, 12, 24)),
        When::Date(date(2026, 12, 28)),
        1_797_000_000,
    ));
    add(Event::new(
        "日本語 😀 ação",
        named("Asia/Tokyo", 15, 9),
        named("Asia/Tokyo", 15, 10),
        1_797_000_000,
    ));
    let mut weekly = Event::new(
        "Treino",
        named("America/Sao_Paulo", 14, 7),
        named("America/Sao_Paulo", 14, 8),
        1_797_000_000,
    );
    weekly.set_reminder(Some(1800));
    let mut rule = Rule::new(Freq::Weekly);
    rule.by_day = vec![
        ByDay {
            nth: None,
            day: Weekday::Monday,
        },
        ByDay {
            nth: None,
            day: Weekday::Friday,
        },
    ];
    rule.interval = 2;
    rule.count = Some(8);
    rule.week_start = Weekday::Sunday;
    weekly.repeat = Repeat::Rule(rule);
    let weekly_uid = weekly.uid.clone();
    add(weekly);
    let mut monthly = Event::new(
        "Condomínio",
        named("America/Sao_Paulo", 8, 19),
        named("America/Sao_Paulo", 8, 21),
        1_797_000_000,
    );
    let mut rule = Rule::new(Freq::Monthly);
    rule.by_day = vec![ByDay {
        nth: Some(2),
        day: Weekday::Tuesday,
    }];
    monthly.repeat = Repeat::Rule(rule);
    add(monthly);
    let mut yearly = Event::new(
        "Aniversário da Ana",
        When::Date(date(1990, 3, 14)),
        When::Date(date(1990, 3, 15)),
        1_797_000_000,
    );
    yearly.repeat = Repeat::Rule(Rule::new(Freq::Yearly));
    add(yearly);
    let mut until = Event::new(
        "Até o fim do ano",
        named("America/Sao_Paulo", 14, 10),
        named("America/Sao_Paulo", 14, 11),
        1_797_000_000,
    );
    let mut rule = Rule::new(Freq::Daily);
    rule.until = Some(Until::Utc(Civil::new(date(2026, 12, 31), 23, 59, 59).unwrap()));
    until.repeat = Repeat::Rule(rule);
    add(until);
    // one occurrence of the weekly moved and one taken out
    let found = calendar.occurrences(
        koema_shell::events::time::Zones::new(&sp).day_start(date(2026, 12, 14)),
        koema_shell::events::time::Zones::new(&sp).day_start(date(2027, 2, 1)),
        &sp,
    );
    let trainings: Vec<_> = found
        .iter()
        .filter(|occurrence| occurrence.id.uid == weekly_uid)
        .collect();
    let mut moved = calendar.occurrence_event(&trainings[1].id, &sp).unwrap();
    moved.title = "Treino remarcado".into();
    moved.start = named("America/Sao_Paulo", 19, 18);
    moved.end = named("America/Sao_Paulo", 19, 19);
    calendar
        .update_occurrence(&trainings[1].id, moved, &sp, 1_797_003_600)
        .unwrap();
    calendar.delete_occurrence(&trainings[2].id, &sp, 1_797_003_600);
    calendar
}

/// How many events have a rule of their own (a time zone defines its changes with rules too).
fn repeating_events(text: &str) -> usize {
    (text.split("BEGIN:VEVENT\r\n").skip(1))
        .filter(|event| {
            event
                .split("END:VEVENT")
                .next()
                .is_some_and(|event| event.contains("\r\nRRULE:"))
        })
        .count()
}

#[test]
fn libical_reads_what_is_written_without_a_complaint() {
    let folder = folder();
    let mut merged = Store::default();
    for file in [GOOGLE, THUNDERBIRD, NEXTCLOUD, OUTLOOK] {
        merged.import(store(file));
    }
    let calendars = [
        ("google", store(GOOGLE)),
        ("thunderbird", store(THUNDERBIRD)),
        ("nextcloud", store(NEXTCLOUD)),
        ("outlook", store(OUTLOOK)),
        ("merged", merged),
        ("painel", made_by_the_painel()),
        ("empty", Store::default()),
    ];
    let mut expected = Vec::new();
    let mut paths = Vec::new();
    for (name, calendar) in &calendars {
        let text = calendar.to_text();
        let path = folder.join(format!("{name}.ics"));
        fs::write(&path, &text).unwrap();
        expected.push((
            path.display().to_string(),
            text.matches("BEGIN:VEVENT").count(),
            repeating_events(&text),
        ));
        paths.push(path);
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/events/libical_check.py");
    let output = match Command::new("python3")
        .arg("-I")
        .arg(script)
        .args(&paths)
        .output()
    {
        Ok(output) if output.status.code() != Some(2) => output,
        _ => {
            eprintln!("skipped: python3 with ICalGLib (libical) is not on this machine");
            return;
        }
    };
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{said}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (path, events, repeating) in expected {
        let line = said
            .lines()
            .find(|line| line.starts_with(&path))
            .unwrap_or_else(|| panic!("no answer for {path}:\n{said}"));
        assert_eq!(
            line,
            format!("{path} events={events} errors=0 recurrences={repeating}"),
            "libical on {path}:\n{said}"
        );
    }
    assert!(!said.contains("  error:"), "{said}");
    // and it reads the alarms the Painel writes as they were meant: a quarter of an hour, half an
    // hour (the series, and the occurrence that was changed, which carries it) and 15 hours (9:00
    // of the day before, from the midnight a whole day starts at) before
    let painel = folder.join("painel.ics").display().to_string();
    let after: Vec<&str> = said
        .lines()
        .skip_while(|line| !line.starts_with(&painel))
        .skip(1)
        .take_while(|line| line.starts_with("  alarm:"))
        .collect();
    assert_eq!(
        after,
        [
            "  alarm: -1800",
            "  alarm: -1800",
            "  alarm: -54000",
            "  alarm: -900"
        ],
        "{said}"
    );
}

/// 400 random rules of the subset, with the first 30 days libical gives for each from a start it
/// agrees with (`fixtures/libical_rules.py` made them, with libical 4.0 on 2026-12-13): the kind,
/// the first day, the rule, the days.
const RULES: &str = include_str!("fixtures/libical_rules.txt");

fn rules() -> impl Iterator<Item = (bool, Date, Rule, Vec<String>, &'static str)> {
    RULES.lines().map(|line| {
        let fields: Vec<&str> = line.split('|').collect();
        let [kind, start, rule, expected] = fields[..] else {
            panic!("{line}")
        };
        let day = |text: &str| {
            let parts: Vec<u32> = text.split('-').map(|part| part.parse().unwrap()).collect();
            date(parts[0] as i32, parts[1] as u8, parts[2] as u8)
        };
        (
            kind == "day",
            day(start),
            Rule::parse(rule).unwrap_or_else(|why| panic!("{rule}: {why:?}")),
            expected.split(',').map(str::to_owned).collect(),
            line,
        )
    })
}

fn shown(day: Date) -> String {
    format!("{:04}-{:02}-{:02}", day.year, day.month, day.day)
}

#[test]
fn the_rule_gives_the_days_libical_gives_for_400_random_rules() {
    let mut checked = 0;
    for (whole_day, first, rule, expected, line) in rules() {
        let limit = match rule.until {
            Some(Until::Date(day)) => Some(Civil::at(day, 86_399)),
            Some(Until::Floating(civil)) => Some(civil),
            Some(Until::Utc(_)) => panic!("{line}"),
            None => None,
        };
        // the script that made the list stopped at the first day after the year 2150
        let stopped_at_2150 = expected.len() < 30 && expected.last().is_some_and(|last| last[..4] > *"2150");
        let found: Vec<String> = rule
            .dates(first, 9 * 3600, limit, first, date(2161, 1, 1))
            .into_iter()
            .take(if stopped_at_2150 { expected.len() } else { 30 })
            .map(shown)
            .collect();
        assert_eq!(
            found,
            expected,
            "{} {line}",
            if whole_day { "day" } else { "time" }
        );
        checked += 1;
    }
    assert_eq!(checked, 400);
}

#[test]
fn the_events_of_those_rules_are_where_libical_puts_them() {
    // through the whole way an event takes, on a machine that has no daylight saving: the start
    // of the file, the rule, the end, the zone
    let utc_zone = zone("UTC");
    for (index, (whole_day, first, rule, expected, line)) in
        rules().enumerate().filter(|(index, _)| index % 4 == 0)
    {
        let start = format!("{:04}{:02}{:02}", first.year, first.month, first.day);
        let dtstart = if whole_day {
            format!("DTSTART;VALUE=DATE:{start}")
        } else {
            format!("DTSTART:{start}T090000")
        };
        let calendar = one(&format!("{dtstart}\nRRULE:{}", rule.to_text()));
        let last = expected.last().map(|text| text.replace('-', "")).unwrap();
        let end = date(
            last[..4].parse().unwrap(),
            last[4..6].parse().unwrap(),
            last[6..].parse().unwrap(),
        )
        .add_days(1);
        let found = crate::between(&calendar, &utc_zone, first, end);
        let days: Vec<String> = found
            .iter()
            .map(|occurrence| shown(occurrence.start.date))
            .collect();
        assert_eq!(days, expected, "{index} {line}");
    }
}
