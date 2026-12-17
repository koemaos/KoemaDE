//! What a big calendar costs the thread that draws the Barra de Tarefas: loading it, changing one
//! event, and working out the next reminder, counted in times of events worked out (which the load
//! of the machine does not move) and, for what it is worth, in time.
//!
//! `the_cost_of_a_big_calendar` is a measurement: it is ignored, and prints what it finds
//! (`cargo test -p koema-shell --test calendar_view cost -- --ignored --nocapture`). The tests
//! that are not ignored assert the limits on the counts.

use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use glib::DateTime;
use koema_config::shell::Clock;
use koema_shell::{
    calendar::{
        reminders::{Told, due, next_at},
        source::{Now, Source},
    },
    events::store::{Store, slots_made},
};

use crate::{at, folder, in_a_loop, sao_paulo};

/// A deterministic pseudo-random number, so that every run measures the same calendar.
fn pick(seed: usize, salt: usize, bound: usize) -> usize {
    let mixed = (seed as u64)
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(salt as u64)
        .wrapping_mul(1_442_695_040_888_963_407);
    ((mixed >> 33) as usize) % bound
}

/// A day of the years 2021 to 2027, as `YYYYMMDD`.
fn day_text(index: usize) -> String {
    let date = koema_shell::events::time::Date::new(2021, 1, 1)
        .unwrap()
        .add_days(index as i64);
    format!("{:04}{:02}{:02}", date.year, date.month, date.day)
}

/// What the series with a reminder are like.
#[derive(Clone, Copy, PartialEq)]
enum Pattern {
    /// Daily, weekly, monthly and yearly, with and without an end, timed and whole-day.
    Mixed,
    /// All yearly, with no end: a reminder is nearly a year away, never in the first days looked at.
    Yearly,
    /// All daily, with an alarm at an instant long gone: none of them ever goes off ahead.
    Never,
}

/// The text of a calendar of `events` events, `remind_percent` in each hundred of them a series
/// with a reminder (as `pattern` says); of the rest, seven in ten are single events and three in
/// ten series with no reminder.
fn calendar_text(events: usize, remind_percent: usize, pattern: Pattern) -> String {
    let mut text = String::from("BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Test//EN\n");
    for number in 0..events {
        let reminded = pick(number, 1, 100) < remind_percent;
        let series = reminded || pick(number, 2, 10) >= 7;
        let first = pick(number, 3, 2_500);
        let whole_day = pick(number, 4, 5) == 0;
        text.push_str(&format!(
            "BEGIN:VEVENT\nUID:cost-{number}\nDTSTAMP:20261201T000000Z\nSUMMARY:Event number {number} with a title of some length\nLOCATION:Somewhere\nDESCRIPTION:Some notes of the event\n"
        ));
        if whole_day {
            text.push_str(&format!(
                "DTSTART;VALUE=DATE:{}\nDTEND;VALUE=DATE:{}\n",
                day_text(first),
                day_text(first + 1)
            ));
        } else {
            let hour = 8 + pick(number, 5, 10);
            text.push_str(&format!(
                "DTSTART;TZID=America/Sao_Paulo:{}T{hour:02}0000\nDTEND;TZID=America/Sao_Paulo:{}T{hour:02}3000\n",
                day_text(first),
                day_text(first)
            ));
        }
        if series {
            let freq = ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"][pick(number, 6, 4)];
            let freq = match (reminded, pattern) {
                (true, Pattern::Yearly) => "YEARLY",
                (true, Pattern::Never) => "DAILY",
                _ => freq,
            };
            let end = match pick(number, 7, 3) {
                _ if reminded && pattern != Pattern::Mixed => String::new(),
                0 => String::new(),
                1 => format!(";UNTIL={}", day_text(first + pick(number, 8, 1_500))),
                _ => format!(";COUNT={}", 5 + pick(number, 9, 900)),
            };
            text.push_str(&format!("RRULE:FREQ={freq}{end}\n"));
        }
        if reminded {
            let trigger = match (whole_day, pick(number, 10, 3)) {
                (true, 0) => "PT9H",
                (true, 1) => "PT8H45M",
                (true, _) => "-PT15H",
                (false, 0) => "-PT15M",
                (false, 1) => "-PT1H",
                (false, _) => "-P1D",
            };
            let trigger = match pattern {
                Pattern::Never => ";VALUE=DATE-TIME:20200101T000000Z".to_owned(),
                _ => format!(":{trigger}"),
            };
            text.push_str(&format!(
                "BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Reminder\nTRIGGER{trigger}\nEND:VALARM\n"
            ));
        }
        text.push_str("END:VEVENT\n");
    }
    text.push_str("END:VCALENDAR\n");
    text
}

/// What a step cost: times of events worked out, and the seconds it took.
#[derive(Clone, Copy)]
struct Cost {
    slots: u64,
    time: Duration,
}

fn measure<R>(step: impl FnOnce() -> R) -> (R, Cost) {
    let (before, started) = (slots_made(), Instant::now());
    let result = step();
    let cost = Cost {
        slots: slots_made() - before,
        time: started.elapsed(),
    };
    (result, cost)
}

/// The cheapest and the dearest of a few runs of one step, as "min-max ms".
fn spread(costs: &[Cost]) -> String {
    let times: Vec<f64> = costs
        .iter()
        .map(|cost| cost.time.as_secs_f64() * 1000.0)
        .collect();
    let (min, max) = (
        times.iter().copied().fold(f64::MAX, f64::min),
        times.iter().copied().fold(0.0, f64::max),
    );
    format!("{min:7.1}-{max:7.1} ms")
}

fn now() -> DateTime {
    at(&sao_paulo(), 2026, 12, 14, 10, 0)
}

const RUNS: usize = 3;

/// The least time of a few runs of each piece of what a change and a look at the reminders do, with
/// the times of events each worked out: "clone 3.1 ms, to_text 20.4 ms, ...".
fn pieces(text: &str) -> String {
    let store = Store::parse(text.as_bytes()).unwrap();
    let local = sao_paulo();
    let instant = now().to_unix();
    let least = |step: &dyn Fn()| {
        let costs: Vec<Cost> = (0..RUNS).map(|_| measure(step).1).collect();
        (
            spread(&costs).split('-').next().unwrap().trim().to_owned(),
            costs[0].slots,
        )
    };
    let (clone, _) = least(&|| {
        black_box(store.clone());
    });
    let (to_text, _) = least(&|| {
        black_box(store.to_text());
    });
    let (same, _) = least(&|| {
        black_box(store == store.clone());
    });
    let (next, next_slots) = least(&|| {
        black_box(store.next(&now(), Clock::Hours24));
    });
    let (due_time, due_slots) = least(&|| {
        black_box(due(&store, instant, &local, &Told::default()));
    });
    let (next_at_time, next_at_slots) = least(&|| {
        black_box(next_at(&store, instant, &local));
    });
    format!(
        "clone {clone} ms, to_text {to_text} ms, compare {same} ms (with a clone), next event {next} ms ({next_slots}), due {due_time} ms ({due_slots}), next reminder {next_at_time} ms ({next_at_slots})"
    )
}

/// How many times of events `due` and `next_at` work out for the calendar `text`: the two of them
/// are what the Shell does to know what to tell and when to wake up for the next.
fn reminder_work(text: &str) -> (u64, u64) {
    let store = Store::parse(text.as_bytes()).unwrap();
    let (local, instant) = (sao_paulo(), now().to_unix());
    let (_, due_cost) = measure(|| due(&store, instant, &local, &Told::default()));
    let (_, next_cost) = measure(|| next_at(&store, instant, &local));
    (due_cost.slots, next_cost.slots)
}

#[test]
fn a_series_whose_alarms_are_instants_is_not_expanded_to_look_for_them() {
    // 1000 daily series, each with an alarm at an instant that is long gone: nothing to find in
    // the times of the series, which the look for the next reminder used to work out for 3000 days
    let (due_work, next_work) = reminder_work(&calendar_text(1_000, 100, Pattern::Never));
    assert_eq!((due_work, next_work), (0, 0));
}

#[test]
fn the_reminders_of_a_big_calendar_cost_a_few_times_of_events_for_each_event() {
    // measured at 1.1 to 1.4 for each event with half the events being series with a reminder
    for events in [1_000, 3_000] {
        let (due_work, next_work) = reminder_work(&calendar_text(events, 50, Pattern::Mixed));
        assert!(
            due_work + next_work <= 3 * events as u64,
            "{events} events: {due_work} for what is due and {next_work} for the next"
        );
    }
}

#[test]
#[ignore = "a measurement: prints the cost of calendars of 100, 1000 and 10000 events"]
fn the_cost_of_a_big_calendar() {
    println!("(times are the least and the most of {RUNS} runs, in the build cargo made)");
    println!(
        "{:>6} {:>4} | {:>18} {:>9} | {:>18} {:>9} | {:>18} {:>9} | {:>18} {:>9}",
        "events", "rem%", "parse", "slots", "start", "slots", "one change", "slots", "next reminder", "slots"
    );
    let mut cases = Vec::new();
    for events in [100, 1_000, 10_000] {
        for percent in [0, 10, 50] {
            cases.push((Pattern::Mixed, events, percent));
        }
    }
    // the series whose reminder is far, and the ones that never go off ahead
    cases.extend([
        (Pattern::Yearly, 10_000, 10),
        (Pattern::Yearly, 10_000, 50),
        (Pattern::Never, 1_000, 10),
        (Pattern::Never, 1_000, 50),
    ]);
    for (pattern, events, percent) in cases {
        let text = calendar_text(events, percent, pattern);
        let (mut parse, mut start, mut change, mut reminder) = (vec![], vec![], vec![], vec![]);
        for run in 0..RUNS {
            parse.push(measure(|| Store::parse(text.as_bytes()).unwrap()).1);
            in_a_loop(|_| {
                let dir = folder(&format!("cost-{events}-{percent}-{run}-{}", pattern as u8));
                let path = dir.join("calendar.ics");
                std::fs::write(&path, &text).unwrap();
                let (source, cost) = measure(|| {
                    let source = Source::start(path, Now::by_hand(now), || Clock::Hours24);
                    source.remind(None, |_, done| done(true));
                    source
                });
                start.push(cost);
                // one event is changed, as the Painel does: the file is read, the events
                // are copied, written and compared, and the source looks again
                let mut edited = source.calendar().store().events().next().unwrap().clone();
                edited.title = format!("Changed in run {run}");
                let (_, cost) = measure(|| {
                    source
                        .calendar()
                        .change(|store| store.update_series(edited, 1_800_000_000))
                        .unwrap();
                });
                change.push(cost);
            });
            let store = Store::parse(text.as_bytes()).unwrap();
            let local = sao_paulo();
            let instant = now().to_unix();
            let (_, cost) = measure(|| {
                let due = due(&store, instant, &local, &Told::default());
                let next = next_at(&store, instant, &local);
                (due, next)
            });
            reminder.push(cost);
        }
        let slots = |costs: &[Cost]| {
            let (min, max) = (
                costs.iter().map(|cost| cost.slots).min().unwrap(),
                costs.iter().map(|cost| cost.slots).max().unwrap(),
            );
            if min == max {
                format!("{min:>9}")
            } else {
                format!("{min}-{max}")
            }
        };
        println!(
            "{events:>6} {percent:>3}% {} | {:>18} {:>9} | {:>18} {:>9} | {:>18} {:>9} | {:>18} {:>9}",
            match pattern {
                Pattern::Mixed => "",
                Pattern::Yearly => "yearly",
                Pattern::Never => "never",
            },
            spread(&parse),
            slots(&parse),
            spread(&start),
            slots(&start),
            spread(&change),
            slots(&change),
            spread(&reminder),
            slots(&reminder)
        );
        println!("{:>29} the pieces: {}", "", pieces(&text));
    }
}
