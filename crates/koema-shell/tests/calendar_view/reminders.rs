//! The reminders the source tells of, on a clock the test moves by hand: when each is told, that
//! none is told twice, and what a Shell that starts late, a machine that wakes late, a zone or
//! a clock that moves, an edited or a deleted occurrence do to them.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use glib::DateTime;
use koema_config::shell::Clock;
use koema_shell::{
    calendar::{
        form::{Choice, Draft, Remind, Scope, create, delete, save},
        reminders::{LATE, Notice, Told},
        source::{Now, Source},
    },
    events::{
        event::Event,
        store::OccurrenceId,
        time::{Civil, When, Zone, Zones},
    },
};

use crate::{at, date, folder, in_a_loop, sao_paulo, zone};

/// What the source was asked to say, and whether the test lets it be heard.
#[derive(Clone)]
struct Posts {
    said: Rc<RefCell<Vec<Notice>>>,
    heard: Rc<RefCell<bool>>,
}

impl Posts {
    fn new() -> Posts {
        Posts {
            said: Rc::default(),
            heard: Rc::new(RefCell::new(true)),
        }
    }

    fn post(&self) -> impl Fn(Notice, Box<dyn FnOnce(bool)>) + 'static {
        let (said, heard) = (self.said.clone(), self.heard.clone());
        move |notice, done| {
            said.borrow_mut().push(notice);
            done(*heard.borrow());
        }
    }

    fn count(&self) -> usize {
        self.said.borrow().len()
    }

    fn titles(&self) -> Vec<String> {
        self.said
            .borrow()
            .iter()
            .map(|notice| notice.title.clone())
            .collect()
    }
}

/// The clock of a test, which it moves by hand, in a zone it chooses.
#[derive(Clone)]
struct Hand(Rc<RefCell<DateTime>>);

impl Hand {
    fn new(start: DateTime) -> (Now, Hand) {
        let hand = Hand(Rc::new(RefCell::new(start)));
        let read = hand.0.clone();
        (Now::by_hand(move || read.borrow().clone()), hand)
    }
}

fn civil(day: u8, hour: u8, minute: u8) -> Civil {
    Civil::new(date(2026, 12, day), hour, minute, 0).unwrap()
}

/// The source of a test: a calendar in a folder of its own, on a clock at `start`, telling to
/// `posts` and remembering in the folder's `told`.
fn open(name: &str, start: DateTime, posts: &Posts) -> (Rc<Source>, Hand, PathBuf) {
    let dir = folder(name);
    let (now, hand) = Hand::new(start);
    let source = Source::start(dir.join("calendar.ics"), now, || Clock::Hours24);
    source.remind(Some(dir.join("told")), posts.post());
    (source, hand, dir)
}

/// An event of `day` of December from 15:00 to 16:00 with the reminder `remind`.
fn event(source: &Source, title: &str, day: u8, remind: Remind) {
    let mut draft = Draft::fresh(date(2026, 12, day), civil(day, 8, 0));
    (draft.title, draft.start, draft.end, draft.remind) =
        (title.into(), civil(day, 15, 0), civil(day, 16, 0), remind);
    create(source.calendar(), &draft, &source.now()).unwrap();
}

/// A new whole-day event on `day` of December, with the reminder it starts with.
fn whole_day(source: &Source, title: &str, day: u8) {
    let mut draft = Draft::fresh(date(2026, 12, day), civil(day, 7, 0));
    draft.set_all_day(true, true);
    (draft.title, draft.end) = (title.into(), civil(day, 0, 0));
    create(source.calendar(), &draft, &source.now()).unwrap();
}

/// The clock goes to `to`, and the source looks.
fn at_time(source: &Source, hand: &Hand, to: DateTime) {
    *hand.0.borrow_mut() = to;
    source.tick();
}

#[test]
fn a_reminder_is_told_once_at_its_time_with_the_title_and_the_time_of_the_event() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-once", at(&sp, 2026, 12, 13, 10, 0), &posts);
        event(&source, "Dentista", 13, Remind::Min15);
        assert_eq!(posts.count(), 0, "five hours ahead of it");
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 44));
        assert_eq!(posts.count(), 0);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 45));
        assert_eq!(
            *posts.said.borrow(),
            [Notice {
                title: "Dentista".into(),
                body: "Hoje às 15:00".into(),
                day: date(2026, 12, 13)
            }]
        );
        // and no more, however many times it looks again
        for (hour, minute) in [(14, 46), (14, 59), (15, 5), (15, 40)] {
            at_time(&source, &hand, at(&sp, 2026, 12, 13, hour, minute));
        }
        assert_eq!(posts.titles(), ["Dentista"]);
    });
}

#[test]
fn what_the_notice_says_of_another_day_and_of_a_whole_day() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-words", at(&sp, 2026, 12, 13, 8, 0), &posts);
        event(&source, "Viagem", 14, Remind::Day1);
        whole_day(&source, "Aniversário da Ana", 15);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 15, 0));
        at_time(&source, &hand, at(&sp, 2026, 12, 15, 9, 0));
        assert_eq!(
            *posts.said.borrow(),
            [
                Notice {
                    title: "Viagem".into(),
                    body: "Amanhã às 15:00".into(),
                    day: date(2026, 12, 14)
                },
                Notice {
                    title: "Aniversário da Ana".into(),
                    body: "Hoje, o dia todo".into(),
                    day: date(2026, 12, 15)
                },
            ]
        );
    });
}

/// Starts a source at `hour`:`minute` of the 13th on the calendar `dir` has, and says how many
/// reminders it told of in the next minute.
fn told_by_a_shell_that_starts_at(dir: &std::path::Path, hour: i32, minute: i32) -> usize {
    let start = at(&sao_paulo(), 2026, 12, 13, hour, minute);
    let posts = Posts::new();
    let (now, hand) = Hand::new(start.clone());
    let source = Source::start(dir.join("calendar.ics"), now, || Clock::Hours24);
    source.remind(None, posts.post());
    at_time(&source, &hand, start.add_seconds(60.0).unwrap());
    posts.count()
}

#[test]
fn a_shell_that_starts_a_little_after_the_time_tells_once_and_one_that_starts_long_after_does_not() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let (source, _, dir) = open("rem-late", at(&sp, 2026, 12, 13, 9, 0), &Posts::new());
        event(&source, "Dentista", 13, Remind::Min15);
        drop(source);
        // the reminder is due at 14:45 and the limit is fifteen minutes
        assert_eq!(LATE, 15 * 60);
        assert_eq!(told_by_a_shell_that_starts_at(&dir, 14, 0), 0, "not due yet");
        assert_eq!(told_by_a_shell_that_starts_at(&dir, 14, 46), 1, "a minute late");
        assert_eq!(
            told_by_a_shell_that_starts_at(&dir, 14, 59),
            1,
            "fourteen minutes late"
        );
        assert_eq!(
            told_by_a_shell_that_starts_at(&dir, 15, 0),
            1,
            "fifteen minutes to the second"
        );
        assert_eq!(
            told_by_a_shell_that_starts_at(&dir, 15, 1),
            0,
            "sixteen minutes late"
        );
        assert_eq!(
            told_by_a_shell_that_starts_at(&dir, 17, 0),
            0,
            "hours late, the event over"
        );
    });
}

#[test]
fn a_machine_that_wakes_after_the_time_tells_once_if_it_was_a_little_late_and_never_if_it_was_long() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        for ((hour, minute), told) in [((14, 50), 1), ((15, 0), 1), ((15, 30), 0), ((19, 0), 0)] {
            let posts = Posts::new();
            let (source, hand, _) = open("rem-wake", at(&sp, 2026, 12, 13, 10, 0), &posts);
            event(&source, "Reunião", 13, Remind::Min15);
            // asleep from 10:05 to the time it wakes: nothing looked in between
            at_time(&source, &hand, at(&sp, 2026, 12, 13, hour, minute));
            at_time(&source, &hand, at(&sp, 2026, 12, 13, hour, minute + 1));
            assert_eq!(posts.count(), told, "woke at {hour}:{minute}");
        }
    });
}

#[test]
fn a_clock_set_back_does_not_tell_of_the_same_reminder_again_and_one_set_back_before_it_still_does() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-back", at(&sp, 2026, 12, 13, 10, 0), &posts);
        event(&source, "Dentista", 13, Remind::Min15);
        // set back before it was told: it is told once, at the new time
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 40));
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 13, 0));
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 44));
        assert_eq!(posts.count(), 0);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 45));
        assert_eq!(posts.titles(), ["Dentista"]);
        // set back after: it passes the same time again and says nothing
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 20));
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 45));
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 50));
        // an hour back, and the whole way again
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 13, 50));
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 50));
        assert_eq!(posts.titles(), ["Dentista"]);
    });
}

#[test]
fn a_clock_that_was_wrong_and_is_set_back_tells_of_a_reminder_that_was_too_late_when_its_time_comes() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        // the clock reads 15:00 and the reminder of 14:45 was due an hour ago: not told
        let (source, hand, _) = open("rem-wrong", at(&sp, 2026, 12, 13, 9, 0), &posts);
        event(&source, "Dentista", 13, Remind::Hour1);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 15, 30));
        assert_eq!(posts.count(), 0, "an hour and a half late");
        // the clock was wrong: it is 13:30
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 13, 30));
        assert_eq!(posts.count(), 0);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 0));
        assert_eq!(posts.titles(), ["Dentista"]);
    });
}

#[test]
fn a_shell_that_starts_again_does_not_tell_of_what_it_told_of_and_without_the_memory_it_would() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, dir) = open("rem-restart", at(&sp, 2026, 12, 13, 10, 0), &posts);
        event(&source, "Dentista", 13, Remind::Min15);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 46));
        assert_eq!(posts.titles(), ["Dentista"]);
        let remembered = std::fs::read_to_string(dir.join("told")).unwrap();
        assert!(remembered.ends_with("@koema\n"), "{remembered}");
        drop(source);
        // the same Shell, started again four minutes later
        let started_again = |memory: Option<PathBuf>| {
            let posts = Posts::new();
            let (now, _) = Hand::new(at(&sp, 2026, 12, 13, 14, 50));
            let source = Source::start(dir.join("calendar.ics"), now, || Clock::Hours24);
            source.remind(memory, posts.post());
            posts.count()
        };
        assert_eq!(started_again(Some(dir.join("told"))), 0);
        assert_eq!(
            started_again(None),
            1,
            "it was only the memory that kept it from telling"
        );
    });
}

#[test]
fn a_reminder_that_could_not_be_told_is_tried_again_at_the_next_look_and_then_not_again() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        *posts.heard.borrow_mut() = false;
        let (source, hand, _) = open("rem-retry", at(&sp, 2026, 12, 13, 10, 0), &posts);
        event(&source, "Dentista", 13, Remind::Min15);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 45));
        assert_eq!(posts.count(), 1);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 46));
        assert_eq!(posts.count(), 2, "tried again");
        *posts.heard.borrow_mut() = true;
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 47));
        assert_eq!(posts.count(), 3, "and this time it was heard");
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 48));
        assert_eq!(posts.count(), 3);
        // one that never gets through is given up when it is too late to tell of
        *posts.heard.borrow_mut() = false;
        event(&source, "Outro", 13, Remind::Min5);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 55));
        let tries = posts.count();
        assert!(tries > 3);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 15, 12));
        assert_eq!(posts.count(), tries, "it was due at 14:55, and 15:12 is too late");
    });
}

#[test]
fn a_whole_day_reminder_is_told_at_any_time_of_the_day_and_not_after_it() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        for ((hour, minute), told) in [((9, 0), 1), ((9, 20), 1), ((22, 0), 1)] {
            let posts = Posts::new();
            let (source, hand, _) = open("rem-day", at(&sp, 2026, 12, 14, 7, 0), &posts);
            whole_day(&source, "Aniversário", 14);
            assert_eq!(posts.count(), 0, "two hours to go");
            at_time(&source, &hand, at(&sp, 2026, 12, 14, hour, minute));
            at_time(&source, &hand, at(&sp, 2026, 12, 14, hour, minute + 1));
            assert_eq!(posts.count(), told, "{hour}:{minute}");
        }
        // the next day the event is over
        let posts = Posts::new();
        let (source, hand, _) = open("rem-day-after", at(&sp, 2026, 12, 14, 7, 0), &posts);
        whole_day(&source, "Aniversário", 14);
        at_time(&source, &hand, at(&sp, 2026, 12, 15, 0, 5));
        assert_eq!(posts.count(), 0);
    });
}

#[test]
fn a_zone_that_changes_moves_the_reminder_of_an_event_with_no_zone_and_not_that_of_one_with_it() {
    in_a_loop(|_| {
        let (sp, lisbon) = (sao_paulo(), zone("Europe/Lisbon"));
        let posts = Posts::new();
        // 12:00 UTC is 09:00 in São Paulo; one event is at 15:00 wherever the machine is, the
        // other at 15:00 São Paulo
        let (source, hand, _) = open("rem-zone", at(&sp, 2026, 12, 13, 9, 0), &posts);
        for (title, zone) in [
            ("Sem fuso", Zone::Floating),
            ("Com fuso", Zone::Named("America/Sao_Paulo".into())),
        ] {
            let mut event = Event::new(
                title,
                When::Time(civil(13, 15, 0), zone.clone()),
                When::Time(civil(13, 16, 0), zone),
                0,
            );
            event.set_reminder(Some(900));
            source.calendar().change(|store| store.add(event)).unwrap();
        }
        assert_eq!(posts.count(), 0);
        // the machine is now in Lisbon, at the same instant: 12:00 there
        at_time(&source, &hand, at(&lisbon, 2026, 12, 13, 12, 0));
        assert_eq!(posts.count(), 0);
        // 14:45 in Lisbon (11:45 in São Paulo) is the time of the first, here
        at_time(&source, &hand, at(&lisbon, 2026, 12, 13, 14, 45));
        assert_eq!(posts.titles(), ["Sem fuso"]);
        // 14:45 in São Paulo is 17:45 in Lisbon: the other's
        at_time(&source, &hand, at(&lisbon, 2026, 12, 13, 17, 44));
        assert_eq!(posts.titles(), ["Sem fuso"]);
        at_time(&source, &hand, at(&lisbon, 2026, 12, 13, 17, 45));
        assert_eq!(posts.titles(), ["Sem fuso", "Com fuso"]);
    });
}

#[test]
fn a_day_before_is_the_same_hour_the_day_before_across_the_change_to_daylight_saving() {
    in_a_loop(|_| {
        let new_york = zone("America/New_York");
        let posts = Posts::new();
        let (source, hand, _) = open("rem-dst", at(&new_york, 2026, 3, 6, 9, 0), &posts);
        let zone = Zone::Named("America/New_York".into());
        let when = |hour: u8| When::Time(Civil::new(date(2026, 3, 8), hour, 0, 0).unwrap(), zone.clone());
        let mut event = Event::new("Voo", when(15), when(16), 0);
        event.set_reminder(Some(86_400));
        source.calendar().change(|store| store.add(event)).unwrap();
        // 15:00 on the 7th (EST), not 14:00: the clocks went forward in the night of the 8th
        at_time(&source, &hand, at(&new_york, 2026, 3, 7, 14, 59));
        assert_eq!(posts.count(), 0);
        at_time(&source, &hand, at(&new_york, 2026, 3, 7, 15, 0));
        assert_eq!(posts.titles(), ["Voo"]);
    });
}

#[test]
fn a_deleted_or_moved_occurrence_follows_its_own_rule_and_the_rest_of_the_series_tells_as_before() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-series", at(&sp, 2026, 12, 13, 7, 0), &posts);
        let mut draft = Draft::fresh(date(2026, 12, 14), civil(13, 7, 0));
        (draft.title, draft.start, draft.end) = ("Treino".into(), civil(14, 9, 0), civil(14, 10, 0));
        draft.repeat = Choice::Daily;
        create(source.calendar(), &draft, &source.now()).unwrap();
        let uid = source.calendar().store().events().next().unwrap().uid.clone();
        let id = |day: u8| OccurrenceId {
            uid: uid.clone(),
            original: When::Time(civil(day, 9, 0), Zone::Named("America/Sao_Paulo".into())),
        };
        // the 15th is taken out; the 16th goes to 11:00 with a reminder of its own
        delete(source.calendar(), &id(15), Scope::Only, &source.now()).unwrap();
        let loaded = Draft::load(&source.calendar().store(), &id(16), &Zones::new(&sp)).unwrap();
        let mut moved = loaded.draft;
        assert_eq!(moved.remind, Remind::Min15, "it starts with the series' reminder");
        (moved.start, moved.end, moved.remind) = (civil(16, 11, 0), civil(16, 12, 0), Remind::Min5);
        save(source.calendar(), &id(16), &moved, Scope::Only, &source.now()).unwrap();
        for (day, hour, minute) in [(14, 8, 45), (15, 8, 45), (16, 8, 45), (16, 10, 55), (17, 8, 45)] {
            at_time(&source, &hand, at(&sp, 2026, 12, day, hour, minute));
        }
        let told: Vec<String> = (posts.said.borrow().iter())
            .map(|notice| format!("{}, {}", notice.title, notice.body))
            .collect();
        assert_eq!(
            told,
            [
                "Treino, Hoje às 09:00",
                "Treino, Hoje às 11:00",
                "Treino, Hoje às 09:00"
            ]
        );
    });
}

#[test]
fn the_reminders_of_an_imported_file_are_told_by_the_same_rule() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-import", at(&sp, 2026, 12, 13, 7, 0), &posts);
        let file = folder("rem-import-file").join("outro.ics");
        std::fs::write(
            &file,
            "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Teste//EN\nBEGIN:VEVENT\nUID:outro-1\nDTSTAMP:20261201T000000Z\n\
             DTSTART;TZID=America/Sao_Paulo:20261213T150000\nDTEND;TZID=America/Sao_Paulo:20261213T160000\nSUMMARY:Importada\n\
             BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:x\nTRIGGER;RELATED=START:-PT45M\nEND:VALARM\n\
             BEGIN:VALARM\nACTION:EMAIL\nTRIGGER:-PT50M\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n",
        )
        .unwrap();
        source.calendar().import(&file).unwrap();
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 10));
        assert_eq!(posts.count(), 0, "the e-mail alarm tells nothing");
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 15));
        assert_eq!(posts.titles(), ["Importada"]);
    });
}

#[test]
fn an_event_with_no_reminder_tells_nothing() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-none", at(&sp, 2026, 12, 13, 7, 0), &posts);
        event(&source, "Sem aviso", 13, Remind::Never);
        event(&source, "Com aviso", 13, Remind::Hour1);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 13, 59));
        assert_eq!(posts.count(), 0);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 0));
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 15, 0));
        assert_eq!(posts.titles(), ["Com aviso"]);
    });
}

#[test]
fn what_was_told_of_is_kept_in_a_file_that_forgets_the_old_and_ignores_what_is_not_a_line_of_it() {
    let dir = folder("rem-told");
    let file = dir.join("told");
    let now = 1_797_000_000;
    // a recent one, one of eleven days ago, a line with no instant, and a UID with a space
    std::fs::write(
        &file,
        format!(
            "{} recente@koema\n{} antigo@koema\nsem instante\n{} com espaco@koema\n",
            now - 600,
            now - 11 * 86_400,
            now - 60
        ),
    )
    .unwrap();
    let mut told = Told::open(Some(file.clone()));
    assert!(told.has(now - 600, "recente@koema"));
    assert!(told.has(now - 60, "com espaco@koema"));
    assert!(
        !told.has(now - 601, "recente@koema"),
        "the instant is part of what was told"
    );
    assert!(!told.has(now - 600, "outro@koema"));
    // telling of another keeps the file, and the old one goes from it
    told.add(now, "novo@koema", now);
    let kept = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        kept.lines().collect::<Vec<_>>(),
        [
            format!("{} recente@koema", now - 600),
            format!("{} com espaco@koema", now - 60),
            format!("{now} novo@koema")
        ]
    );
    // a file that is not there, or a folder to make: nothing breaks
    assert!(!Told::open(Some(dir.join("nao-existe"))).has(now, "x"));
    let mut deeper = Told::open(Some(dir.join("fundo/mais/told")));
    deeper.add(now, "x@koema", now);
    assert!(deeper.has(now, "x@koema"));
    assert!(dir.join("fundo/mais/told").is_file());
}

#[test]
fn a_whole_day_reminder_of_an_event_of_several_days_is_not_told_again_when_something_else_is_told_later() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-days", at(&sp, 2026, 12, 12, 7, 0), &posts);
        // the 14th to the 16th, a day before: the 13th at 9:00, and it is on until the 17th
        let mut draft = Draft::fresh(date(2026, 12, 14), civil(12, 7, 0));
        draft.set_all_day(true, true);
        (draft.title, draft.end, draft.remind) = ("Viagem".into(), civil(16, 0, 0), Remind::Day1);
        create(source.calendar(), &draft, &source.now()).unwrap();
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 9, 0));
        assert_eq!(posts.titles(), ["Viagem"]);
        // two days later another reminder is told, which is when the old ones are forgotten
        event(&source, "Dentista", 15, Remind::AtStart);
        at_time(&source, &hand, at(&sp, 2026, 12, 15, 15, 0));
        assert_eq!(posts.titles(), ["Viagem", "Dentista"]);
        // and any change of the calendar looks at everything again
        event(&source, "Outro", 16, Remind::Never);
        at_time(&source, &hand, at(&sp, 2026, 12, 16, 12, 0));
        assert_eq!(posts.titles(), ["Viagem", "Dentista"], "the trip is told of once");
    });
}

#[test]
fn two_alarms_of_an_event_at_the_same_instant_are_one_aviso() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-twice", at(&sp, 2026, 12, 13, 7, 0), &posts);
        let file = folder("rem-twice-file").join("dois.ics");
        std::fs::write(
            &file,
            "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Teste//EN\nBEGIN:VEVENT\nUID:dois@teste\nDTSTAMP:20261201T000000Z\n\
             DTSTART;TZID=America/Sao_Paulo:20261213T150000\nDTEND;TZID=America/Sao_Paulo:20261213T160000\nSUMMARY:Dois\n\
             BEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT15M\nEND:VALARM\n\
             BEGIN:VALARM\nACTION:AUDIO\nTRIGGER:-PT15M\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n",
        )
        .unwrap();
        source.calendar().import(&file).unwrap();
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 45));
        assert_eq!(posts.titles(), ["Dois"]);
    });
}

#[test]
fn an_event_the_person_saves_after_its_reminder_was_due_tells_nothing_of_it() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        // 14:50, and an event of 15:00 with the reminder it starts with: it was due at 14:45
        let (source, hand, dir) = open("rem-saved-late", at(&sp, 2026, 12, 13, 14, 50), &posts);
        event(&source, "Dentista", 13, Remind::Min15);
        assert_eq!(posts.count(), 0, "the person has just written it");
        for (hour, minute) in [(14, 51), (14, 59), (15, 5), (15, 40)] {
            at_time(&source, &hand, at(&sp, 2026, 12, 13, hour, minute));
        }
        assert_eq!(posts.count(), 0, "and it is not told of later");
        // what is in the file is another matter: the Shell that starts at 14:50 tells of it once
        drop(source);
        assert_eq!(told_by_a_shell_that_starts_at(&dir, 14, 50), 1);
    });
}

#[test]
fn an_event_the_person_edits_so_that_its_reminder_is_already_late_tells_nothing_of_it() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-edited-late", at(&sp, 2026, 12, 13, 10, 0), &posts);
        event(&source, "Reunião", 13, Remind::Never);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 50));
        let uid = source.calendar().store().events().next().unwrap().uid.clone();
        let id = OccurrenceId {
            uid,
            original: When::Time(civil(13, 15, 0), Zone::Named("America/Sao_Paulo".into())),
        };
        let mut draft = Draft::load(&source.calendar().store(), &id, &Zones::new(&sp))
            .unwrap()
            .draft;
        draft.remind = Remind::Min15;
        save(source.calendar(), &id, &draft, Scope::All, &source.now()).unwrap();
        assert_eq!(
            posts.count(),
            0,
            "14:45 was five minutes ago, and the person just asked for it"
        );
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 55));
        assert_eq!(posts.count(), 0);
        // and one that is still ahead is told at its time
        draft.remind = Remind::AtStart;
        save(source.calendar(), &id, &draft, Scope::All, &source.now()).unwrap();
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 59));
        assert_eq!(posts.count(), 0);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 15, 0));
        assert_eq!(posts.titles(), ["Reunião"]);
    });
}

#[test]
fn a_whole_day_event_the_person_saves_after_the_hour_of_its_reminder_tells_nothing_of_it() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        // 14:00: "Na hora" of today is 9:00, and "1 dia antes" of tomorrow is 9:00 today
        let (source, hand, _) = open("rem-day-late", at(&sp, 2026, 12, 14, 14, 0), &posts);
        whole_day(&source, "Aniversário", 14);
        let mut draft = Draft::fresh(date(2026, 12, 15), civil(14, 14, 0));
        draft.set_all_day(true, true);
        (draft.title, draft.end, draft.remind) = ("Viagem".into(), civil(15, 0, 0), Remind::Day1);
        create(source.calendar(), &draft, &source.now()).unwrap();
        assert_eq!(posts.count(), 0, "the person has just written them");
        at_time(&source, &hand, at(&sp, 2026, 12, 14, 15, 0));
        assert_eq!(posts.count(), 0);
        // tomorrow's own reminders are not touched
        event(&source, "Dentista", 15, Remind::AtStart);
        at_time(&source, &hand, at(&sp, 2026, 12, 15, 15, 0));
        assert_eq!(posts.titles(), ["Dentista"]);
    });
}

#[test]
fn a_late_reminder_of_what_somebody_else_wrote_is_told_and_one_that_could_not_be_told_is_not_lost() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        // a file written by another program while the Shell runs, with a reminder due 5 minutes ago
        let posts = Posts::new();
        let (source, _, dir) = open("rem-else", at(&sp, 2026, 12, 13, 14, 50), &posts);
        std::fs::write(
            dir.join("calendar.ics"),
            crate::file(&[
                "SUMMARY:De fora\nDTSTART;TZID=America/Sao_Paulo:20261213T150000\nDTEND;TZID=America/Sao_Paulo:20261213T160000\n\
                 BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:x\nTRIGGER:-PT15M\nEND:VALARM",
            ]),
        )
        .unwrap();
        assert!(source.calendar().reload());
        assert_eq!(posts.titles(), ["De fora"]);
        // a reminder the notification server did not take is tried again when the person saves
        // another event, and is not taken for one the person has just written
        let posts = Posts::new();
        *posts.heard.borrow_mut() = false;
        let (source, hand, _) = open("rem-else-retry", at(&sp, 2026, 12, 13, 10, 0), &posts);
        event(&source, "Reunião", 13, Remind::Min15);
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 46));
        assert_eq!(posts.titles(), ["Reunião"], "told, and not heard");
        *posts.heard.borrow_mut() = true;
        event(&source, "Outro", 13, Remind::Never);
        assert_eq!(posts.titles(), ["Reunião", "Reunião"], "tried again, and heard");
        at_time(&source, &hand, at(&sp, 2026, 12, 13, 14, 47));
        assert_eq!(posts.count(), 2);
    });
}

#[test]
fn saving_an_event_does_not_take_the_reminder_of_another_that_was_due_before_it() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, hand, _) = open("rem-pending", at(&sp, 2026, 12, 13, 10, 0), &posts);
        event(&source, "Reunião", 13, Remind::Min15);
        // the time of its reminder passes, and the person saves another event before the source
        // has looked at the clock: the one that was due is told, not marked as told
        *hand.0.borrow_mut() = at(&sp, 2026, 12, 13, 14, 46);
        event(&source, "Outro", 13, Remind::Never);
        assert_eq!(posts.titles(), ["Reunião"]);
    });
}

#[test]
fn the_reminders_of_a_file_the_person_imports_are_told_by_the_usual_rule_even_if_late() {
    in_a_loop(|_| {
        let sp = sao_paulo();
        let posts = Posts::new();
        let (source, _, _) = open("rem-import-late", at(&sp, 2026, 12, 13, 14, 50), &posts);
        let file = folder("rem-import-late-file").join("outro.ics");
        std::fs::write(
            &file,
            "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Teste//EN\nBEGIN:VEVENT\nUID:outro-1\nDTSTAMP:20261201T000000Z\n\
             DTSTART;TZID=America/Sao_Paulo:20261213T150000\nDTEND;TZID=America/Sao_Paulo:20261213T160000\nSUMMARY:Importada\n\
             BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:x\nTRIGGER:-PT15M\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n",
        )
        .unwrap();
        source.calendar().import(&file).unwrap();
        assert_eq!(posts.titles(), ["Importada"], "the person wrote none of it");
    });
}
