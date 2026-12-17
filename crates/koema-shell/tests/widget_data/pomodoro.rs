//! The Pomodoro: focus and breaks that follow each other on their own, on a clock the test sets (the
//! one that goes on while the machine sleeps, in the shell). No translation is installed, so the
//! texts are the pt-BR ones.

use std::time::Duration;

use koema_shell::timer::{
    State,
    pomodoro::{Phase, Pomodoro, Settings},
};

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

/// A Pomodoro with the usual times, started at `start`.
fn started(start: Duration) -> Pomodoro {
    let mut pomodoro = Pomodoro::new(Settings::default());
    pomodoro.start(start);
    pomodoro
}

#[test]
fn the_times_are_25_5_and_15_minutes_and_a_long_break_after_four_focuses() {
    let settings = Settings::default();
    assert_eq!(
        (
            settings.focus,
            settings.short_break,
            settings.long_break,
            settings.rounds
        ),
        (minutes(25), minutes(5), minutes(15), 4)
    );
    let pomodoro = Pomodoro::new(settings);
    assert_eq!(
        (pomodoro.phase(), pomodoro.state(), pomodoro.focuses()),
        (Phase::Focus, State::Idle, 0)
    );
    assert_eq!(pomodoro.text(secs(77)), "25:00");
    assert_eq!(pomodoro.deadline(), None);
}

#[test]
fn the_phases_are_named() {
    assert_eq!(Phase::Focus.name(), "Foco");
    assert_eq!(Phase::ShortBreak.name(), "Pausa curta");
    assert_eq!(Phase::LongBreak.name(), "Pausa longa");
}

#[test]
fn it_goes_through_focus_and_breaks_by_itself_and_tells_each_change() {
    let mut pomodoro = started(secs(0));
    assert_eq!(pomodoro.state(), State::Running);
    assert_eq!(pomodoro.deadline(), Some(minutes(25)));
    assert_eq!(pomodoro.text(minutes(10)), "15:00");
    assert_eq!(pomodoro.poll(minutes(25) - secs(1)), None);

    let change = pomodoro.poll(minutes(25)).expect("the focus ends");
    assert_eq!(change.phase, Phase::ShortBreak);
    assert_eq!(change.notice.title, "Pausa curta");
    assert_eq!(change.notice.body, "Foco concluído. Descanse 5 min.");
    assert_eq!((pomodoro.phase(), pomodoro.focuses()), (Phase::ShortBreak, 1));
    assert_eq!(pomodoro.deadline(), Some(minutes(30)));
    // once: nothing more is told of this change
    assert_eq!(pomodoro.poll(minutes(25)), None);

    let change = pomodoro.poll(minutes(30)).expect("the break ends");
    assert_eq!(change.phase, Phase::Focus);
    assert_eq!(change.notice.title, "Hora de focar");
    assert_eq!(change.notice.body, "Pausa terminada. Foco de 25 min.");
    assert_eq!(pomodoro.focuses(), 1, "a break is not a focus");
    assert_eq!(pomodoro.deadline(), Some(minutes(55)));
}

#[test]
fn the_fourth_focus_is_followed_by_the_long_break_and_then_it_starts_over() {
    let mut pomodoro = started(secs(0));
    let mut now = Duration::ZERO;
    let mut told = Vec::new();
    // 4 focuses, 3 short breaks between them, the long one, then a new focus and its short break
    for _ in 0..10 {
        now = pomodoro.deadline().unwrap();
        told.push(pomodoro.poll(now).unwrap().phase);
    }
    use Phase::{Focus, LongBreak, ShortBreak};
    assert_eq!(
        told,
        [
            ShortBreak, Focus, ShortBreak, Focus, ShortBreak, Focus, LongBreak, Focus, ShortBreak, Focus
        ]
    );
    assert_eq!(pomodoro.focuses(), 5);
    // 4 focuses and 3 short breaks, the long break, a fifth focus and its short break
    assert_eq!(now, minutes(4 * 25 + 3 * 5 + 15 + 25 + 5));
}

#[test]
fn the_long_break_has_its_own_text() {
    let mut pomodoro = Pomodoro::new(Settings {
        rounds: 1,
        ..Settings::default()
    });
    pomodoro.start(secs(0));
    let change = pomodoro.poll(minutes(25)).unwrap();
    assert_eq!(change.phase, Phase::LongBreak);
    assert_eq!(change.notice.title, "Pausa longa");
    assert_eq!(change.notice.body, "Foco concluído. Descanse 15 min.");
    assert_eq!(pomodoro.deadline(), Some(minutes(40)));
}

#[test]
fn the_times_and_the_rounds_can_be_changed() {
    let mut pomodoro = Pomodoro::new(Settings::default());
    pomodoro.set_settings(Settings {
        focus: minutes(50),
        short_break: minutes(10),
        long_break: minutes(30),
        rounds: 2,
    });
    // idle: the new focus shows at once
    assert_eq!(pomodoro.text(secs(0)), "50:00");
    pomodoro.start(secs(0));
    assert_eq!(pomodoro.poll(minutes(50)).unwrap().phase, Phase::ShortBreak);
    assert_eq!(pomodoro.deadline(), Some(minutes(60)));
    pomodoro.poll(minutes(60));
    assert_eq!(pomodoro.poll(minutes(110)).unwrap().phase, Phase::LongBreak);
    assert_eq!(pomodoro.deadline(), Some(minutes(140)));
    // what is running keeps its deadline when the times change
    pomodoro.set_settings(Settings::default());
    assert_eq!(pomodoro.deadline(), Some(minutes(140)));
    assert_eq!(pomodoro.poll(minutes(140)).unwrap().phase, Phase::Focus);
    assert_eq!(pomodoro.deadline(), Some(minutes(165)));
}

#[test]
fn a_time_of_no_length_is_a_second_and_no_rounds_is_one() {
    let mut pomodoro = Pomodoro::new(Settings {
        focus: Duration::ZERO,
        short_break: Duration::ZERO,
        long_break: Duration::ZERO,
        rounds: 0,
    });
    pomodoro.start(secs(10));
    assert_eq!(pomodoro.deadline(), Some(secs(11)));
    assert_eq!(pomodoro.poll(secs(11)).unwrap().phase, Phase::LongBreak);
}

#[test]
fn the_changes_keep_to_the_clock_and_not_to_when_they_were_noticed() {
    let mut pomodoro = started(secs(0));
    // noticed 3 s late: the break still ends at the half hour
    pomodoro.poll(minutes(25) + secs(3));
    assert_eq!(pomodoro.deadline(), Some(minutes(30)));
    assert_eq!(pomodoro.text(minutes(25) + secs(3)), "04:57");
}

#[test]
fn a_machine_that_slept_gets_one_change_and_a_phase_that_has_not_ended_yet() {
    let mut pomodoro = started(secs(0));
    // asleep for ten minutes with five left of the focus: it ended five minutes ago, and the
    // break of five minutes ended just now
    let change = pomodoro.poll(minutes(30)).expect("the focus ended in its sleep");
    assert_eq!(change.phase, Phase::ShortBreak);
    assert_eq!(pomodoro.focuses(), 1);
    // the break that was over is not told too: it starts whole from the wake
    assert_eq!(pomodoro.deadline(), Some(minutes(35)));
    assert_eq!(pomodoro.poll(minutes(30)), None);

    // asleep for 2 minutes past the end of the focus: the break is on, with 3 minutes left
    let mut pomodoro = started(secs(0));
    assert_eq!(pomodoro.poll(minutes(27)).unwrap().phase, Phase::ShortBreak);
    assert_eq!(pomodoro.text(minutes(27)), "03:00");

    // and for a night: one change, not the dozens that went by; and the focus count did not grow
    let mut pomodoro = started(secs(0));
    pomodoro.poll(minutes(9 * 60));
    assert_eq!(pomodoro.phase(), Phase::ShortBreak);
    assert_eq!(pomodoro.focuses(), 1);
    assert_eq!(pomodoro.deadline(), Some(minutes(9 * 60 + 5)));
}

#[test]
fn pausing_keeps_what_is_left_and_resuming_goes_on_from_it() {
    let mut pomodoro = started(secs(0));
    pomodoro.pause(minutes(10));
    assert_eq!(pomodoro.state(), State::Paused);
    assert_eq!(pomodoro.deadline(), None);
    assert_eq!(pomodoro.text(minutes(300)), "15:00");
    assert_eq!(pomodoro.poll(minutes(300)), None, "paused: no change");
    pomodoro.resume(minutes(300));
    assert_eq!(pomodoro.state(), State::Running);
    assert_eq!(pomodoro.deadline(), Some(minutes(315)));
    // pausing and resuming what is not running or not paused do nothing
    pomodoro.resume(minutes(301));
    assert_eq!(pomodoro.deadline(), Some(minutes(315)));
    let mut idle = Pomodoro::new(Settings::default());
    idle.pause(secs(1));
    assert_eq!(idle.state(), State::Idle);
}

#[test]
fn skipping_goes_to_the_next_phase_without_counting_the_focus() {
    let mut pomodoro = started(secs(0));
    let change = pomodoro.skip(minutes(3));
    assert_eq!(change.phase, Phase::ShortBreak);
    assert_eq!(change.notice.title, "Pausa curta");
    assert_eq!(
        (pomodoro.phase(), pomodoro.state(), pomodoro.focuses()),
        (Phase::ShortBreak, State::Running, 0)
    );
    assert_eq!(pomodoro.deadline(), Some(minutes(8)));
    assert_eq!(pomodoro.skip(minutes(4)).phase, Phase::Focus);
    assert_eq!(pomodoro.deadline(), Some(minutes(29)));
    // a paused or an idle one goes to the next phase and waits to be started
    pomodoro.pause(minutes(5));
    assert_eq!(pomodoro.skip(minutes(6)).phase, Phase::ShortBreak);
    assert_eq!(pomodoro.state(), State::Idle);
    assert_eq!(pomodoro.text(minutes(7)), "05:00");
    pomodoro.start(minutes(7));
    assert_eq!(pomodoro.deadline(), Some(minutes(12)));
}

#[test]
fn skipped_focuses_do_not_bring_the_long_break_closer() {
    let mut pomodoro = started(secs(0));
    for _ in 0..4 {
        pomodoro.skip(secs(1));
        pomodoro.skip(secs(1));
    }
    assert_eq!((pomodoro.phase(), pomodoro.focuses()), (Phase::Focus, 0));
    // the focus counts when it ends by itself
    let deadline = pomodoro.deadline().unwrap();
    assert_eq!(pomodoro.poll(deadline).unwrap().phase, Phase::ShortBreak);
    assert_eq!(pomodoro.focuses(), 1);
}

#[test]
fn resetting_goes_back_to_the_first_focus_and_forgets_the_count() {
    let mut pomodoro = started(secs(0));
    pomodoro.poll(minutes(25));
    pomodoro.poll(minutes(30));
    pomodoro.poll(minutes(55));
    assert_eq!(pomodoro.focuses(), 2);
    pomodoro.reset();
    assert_eq!(
        (pomodoro.phase(), pomodoro.state(), pomodoro.focuses()),
        (Phase::Focus, State::Idle, 0)
    );
    assert_eq!(pomodoro.text(minutes(60)), "25:00");
    assert_eq!(pomodoro.poll(minutes(90)), None);
    // the four that bring the long break are counted from the start again
    pomodoro.start(minutes(100));
    let mut at = minutes(100);
    for _ in 0..3 {
        at += minutes(25);
        assert_eq!(pomodoro.poll(at).unwrap().phase, Phase::ShortBreak);
        at += minutes(5);
        pomodoro.poll(at);
    }
    at += minutes(25);
    assert_eq!(pomodoro.poll(at).unwrap().phase, Phase::LongBreak);
}
