//! What the Widget of the timer shows and when the interface has to wake: the timer, the
//! stopwatch and the Pomodoro together, as the Ilha and its Painel see them. The clock is a
//! plain instant each test moves, so nothing waits.

use std::time::Duration;

use koema_shell::timer::{
    State,
    pomodoro::{Phase, Settings},
    session::{Action, AvisoAction, Mode, Primary, Session},
    view::shows_the_stopwatch,
};

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn millis(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

fn session() -> Session {
    Session::new(Settings::default())
}

/// A timer of `seconds`, started at `now`.
fn timer_of(seconds: u64, now: Duration) -> Session {
    let mut session = session();
    session.act(Action::SetTimer(secs(seconds)), now);
    session.act(Action::Toggle(Mode::Timer), now);
    session
}

/// The Ilha tells a stopwatch from a timer by the icon: the stopwatch's own while it counts up, the
/// despertador for what counts down and for nothing, the pause while paused.
#[test]
fn the_widget_has_the_stopwatchs_own_icon_only_while_something_counts_up() {
    let now = secs(1000);
    let glance = |session: &Session, at| shows_the_stopwatch(&session.glance(at));
    // nothing going: the despertador, whichever tab is chosen
    let mut session = session();
    assert!(!glance(&session, now));
    session.act(Action::Select(Mode::Stopwatch), now);
    assert!(!glance(&session, now), "a stopwatch chosen but not started");
    // counting up
    session.act(Action::Toggle(Mode::Stopwatch), now);
    assert!(glance(&session, now + secs(5)));
    // paused: the pause icon, which every mode has
    session.act(Action::Toggle(Mode::Stopwatch), now + secs(5));
    assert!(!glance(&session, now + secs(6)));
    session.act(Action::Toggle(Mode::Stopwatch), now + secs(6));
    assert!(glance(&session, now + secs(7)), "continued");
    // what counts down and the Pomodoro have the despertador
    assert!(!glance(&timer_of(60, now), now + secs(1)));
    let mut pomodoro = self::session();
    pomodoro.act(Action::Toggle(Mode::Pomodoro), now);
    assert!(!glance(&pomodoro, now + secs(1)));
}

#[test]
fn nothing_started_shows_only_the_icon_and_wakes_for_nothing() {
    let session = session();
    let glance = session.glance(secs(100));
    assert_eq!(
        (glance.mode, glance.state, glance.text.as_str(), glance.soon),
        (None, State::Idle, "", false)
    );
    // with the Widget on screen or not, there is nothing to wake for
    for watched in [true, false] {
        assert_eq!(session.next_wake(secs(100), watched), None);
    }
}

#[test]
fn a_running_timer_shows_the_time_left_and_a_long_one_the_hours() {
    let session = timer_of(12 * 60 + 34, secs(1000));
    let glance = session.glance(secs(1000));
    assert_eq!((glance.mode, glance.state), (Some(Mode::Timer), State::Running));
    assert_eq!(glance.text, "12:34");
    assert_eq!(session.glance(secs(1000) + secs(34)).text, "12:00");
    let long = timer_of(62 * 60 + 3, secs(5));
    assert_eq!(long.glance(secs(5)).text, "1:02:03");
    assert_eq!(long.glance(secs(5) + secs(3)).text, "1:02:00");
    assert_eq!(long.glance(secs(5) + secs(4)).text, "1:01:59");
}

#[test]
fn a_paused_timer_keeps_its_time_and_wakes_for_nothing() {
    let mut session = timer_of(600, secs(0));
    session.act(Action::Toggle(Mode::Timer), secs(100));
    let glance = session.glance(secs(100));
    assert_eq!((glance.state, glance.text.as_str()), (State::Paused, "08:20"));
    // an hour later it is the same, and nothing is set to ring
    assert_eq!(session.glance(secs(4000)).text, "08:20");
    for watched in [true, false] {
        assert_eq!(session.next_wake(secs(4000), watched), None);
    }
    // continuing counts from there
    session.act(Action::Toggle(Mode::Timer), secs(4000));
    assert_eq!(session.glance(secs(4010)).text, "08:10");
    assert_eq!(session.next_wake(secs(4010), false), Some(secs(4500)));
}

#[test]
fn a_timer_that_ended_and_one_reset_wake_for_nothing_too() {
    let mut session = timer_of(5, secs(0));
    let told = session.poll(secs(5));
    assert_eq!(told.len(), 1);
    let glance = session.glance(secs(9));
    assert_eq!(
        (glance.state, glance.text.as_str(), glance.soon),
        (State::Finished, "00:00", true)
    );
    assert_eq!(session.next_wake(secs(9), true), None);
    session.act(Action::Reset(Mode::Timer), secs(10));
    assert_eq!(session.glance(secs(10)).state, State::Idle);
    assert_eq!(session.next_wake(secs(10), true), None);
}

#[test]
fn the_text_changes_only_when_the_second_does_and_the_alarm_is_set_for_that_instant() {
    // a timer of five minutes started a third of a second into the clock's second
    let start = millis(7_333);
    let session = timer_of(300, start);
    let mut now = start;
    let mut wakes = 0;
    let mut texts = vec![session.glance(now).text];
    while let Some(wake) = session.next_wake(now, true) {
        assert!(wake > now, "{wake:?} after {now:?}");
        // between this instant and the alarm, the text does not change
        for fraction in [1, 250, 500, 999] {
            let between = now + (wake - now) * fraction / 1000;
            assert_eq!(
                session.glance(between).text,
                *texts.last().unwrap(),
                "between {now:?} and {wake:?}"
            );
        }
        now = wake;
        let text = session.glance(now).text;
        assert_ne!(
            &text,
            texts.last().unwrap(),
            "the alarm at {now:?} is for a change"
        );
        texts.push(text);
        wakes += 1;
        if now >= start + secs(300) {
            break;
        }
    }
    // 300 seconds, one change each; the last, at the end, reads 00:00
    assert_eq!(wakes, 300);
    assert_eq!(texts.first().unwrap(), "05:00");
    assert_eq!(texts.last().unwrap(), "00:00");
}

#[test]
fn the_alarm_is_not_late_by_the_time_the_main_loop_took() {
    // woken a hair after the instant it was set for, the text is the new one, and the next alarm
    // is still a whole second after the instant it was for, not after the late one
    let session = timer_of(60, secs(0));
    let wake = session.next_wake(secs(0), true).unwrap();
    assert_eq!(wake, secs(1));
    let late = wake + millis(3);
    assert_eq!(session.glance(late).text, "00:59");
    assert_eq!(session.next_wake(late, true), Some(secs(2)));
}

#[test]
fn the_stopwatch_counts_up_and_wakes_at_each_whole_second_of_what_it_counted() {
    let mut session = session();
    session.act(Action::Toggle(Mode::Stopwatch), millis(2_400));
    let glance = session.glance(millis(2_400));
    assert_eq!(
        (glance.mode, glance.state, glance.text.as_str()),
        (Some(Mode::Stopwatch), State::Running, "00:00")
    );
    assert!(!glance.soon, "a stopwatch has no last seconds");
    assert_eq!(session.next_wake(millis(2_400), true), Some(millis(3_400)));
    assert_eq!(session.next_wake(millis(3_000), true), Some(millis(3_400)));
    assert_eq!(session.glance(millis(3_400)).text, "00:01");
    assert_eq!(session.next_wake(millis(3_400), true), Some(millis(4_400)));
    // with nothing to see, a running stopwatch has nothing to wake for: it is a subtraction
    assert_eq!(session.next_wake(millis(3_400), false), None);
    assert_eq!(session.glance(secs(3600 + 2) + millis(400)).text, "1:00:00");
    // paused, it keeps its time
    session.act(Action::Toggle(Mode::Stopwatch), secs(65) + millis(400));
    assert_eq!(session.glance(secs(900)).text, "01:03");
    assert_eq!(session.next_wake(secs(900), true), None);
}

#[test]
fn the_deadline_of_a_timer_rings_even_with_the_widget_out_of_sight() {
    let session = timer_of(600, secs(10));
    assert_eq!(session.next_wake(secs(10), false), Some(secs(610)));
    // and with it in sight, the next second comes first
    assert_eq!(session.next_wake(secs(10), true), Some(secs(11)));
    // the earlier of two deadlines
    let mut both = timer_of(600, secs(10));
    both.act(Action::Select(Mode::Pomodoro), secs(10));
    both.act(Action::Toggle(Mode::Pomodoro), secs(10));
    assert_eq!(both.next_wake(secs(10), false), Some(secs(610)));
    both.act(Action::Toggle(Mode::Timer), secs(20));
    assert_eq!(both.next_wake(secs(20), false), Some(secs(10 + 25 * 60)));
}

#[test]
fn the_last_ten_seconds_and_the_end_are_marked_to_stand_out() {
    let session = timer_of(60, secs(0));
    assert!(!session.glance(secs(49)).soon, "11 seconds left");
    assert!(session.glance(secs(50)).soon, "10 seconds left");
    assert!(session.glance(secs(59)).soon);
}

#[test]
fn the_pomodoro_shows_its_phase_and_the_round() {
    let mut session = session();
    session.act(Action::Select(Mode::Pomodoro), secs(0));
    let face = session.face(Mode::Pomodoro, secs(0));
    assert_eq!(
        (face.state, face.text.as_str(), face.caption.as_str()),
        (State::Idle, "25:00", "Foco, 1 de 4")
    );
    session.act(Action::Toggle(Mode::Pomodoro), secs(0));
    let glance = session.glance(secs(60));
    assert_eq!(
        (glance.mode, glance.phase, glance.text.as_str()),
        (Some(Mode::Pomodoro), Some(Phase::Focus), "24:00")
    );
    // a focus ends: the short break, and then the second focus
    let told = session.poll(secs(25 * 60));
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].notice.title, "Pausa curta");
    assert_eq!(
        told[0].action,
        Some(AvisoAction::SkipPhase),
        "a break can be skipped"
    );
    let glance = session.glance(secs(25 * 60));
    assert_eq!(
        (glance.phase, glance.text.as_str()),
        (Some(Phase::ShortBreak), "05:00")
    );
    assert_eq!(session.face(Mode::Pomodoro, secs(25 * 60)).caption, "Pausa curta");
    let told = session.poll(secs(30 * 60));
    assert_eq!(told[0].notice.title, "Hora de focar");
    assert_eq!(told[0].action, None, "nothing to skip when a focus begins");
    assert_eq!(
        session.face(Mode::Pomodoro, secs(30 * 60)).caption,
        "Foco, 2 de 4"
    );
}

#[test]
fn the_pomodoro_says_the_long_break_after_the_last_focus_of_a_round() {
    let mut session = Session::new(Settings {
        rounds: 2,
        ..Settings::default()
    });
    session.act(Action::Select(Mode::Pomodoro), secs(0));
    session.act(Action::Toggle(Mode::Pomodoro), secs(0));
    let mut now = Duration::ZERO;
    let mut phases = vec![];
    for _ in 0..4 {
        now = session.next_wake(now, false).unwrap();
        session.poll(now);
        phases.push(session.glance(now).phase.unwrap());
    }
    assert_eq!(
        phases,
        [Phase::ShortBreak, Phase::Focus, Phase::LongBreak, Phase::Focus]
    );
    assert_eq!(session.face(Mode::Pomodoro, now).caption, "Foco, 1 de 2");
}

#[test]
fn the_end_of_a_timer_is_told_once_with_a_minute_more_to_offer() {
    let mut session = timer_of(90, secs(0));
    assert_eq!(session.poll(secs(89)), vec![]);
    let told = session.poll(secs(90));
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].notice.title, "Timer encerrado");
    assert_eq!(told[0].action, Some(AvisoAction::AddMinute));
    assert_eq!(session.poll(secs(91)), vec![], "once");
    // the minute the Aviso offers starts one
    session.act(Action::AddMinute, secs(100));
    let glance = session.glance(secs(100));
    assert_eq!((glance.state, glance.text.as_str()), (State::Running, "01:00"));
}

#[test]
fn the_time_counted_goes_on_through_a_suspension() {
    // the clock is the boot clock, which goes on while the machine sleeps: it jumps ten minutes
    let mut session = timer_of(300, secs(0));
    let before = session.next_wake(secs(1), false);
    assert_eq!(before, Some(secs(300)));
    // the machine wakes at ten minutes: the alarm is due at once, and the timer told its end once
    let woke = secs(600);
    assert!(before.unwrap() <= woke);
    assert_eq!(session.poll(woke).len(), 1);
    assert_eq!(session.glance(woke).state, State::Finished);
    // a timer that was not over reads what is left from the clock
    let session = timer_of(1800, secs(0));
    assert_eq!(session.glance(secs(600)).text, "20:00");
    // a stopwatch counted the time asleep
    let mut stopwatch = self::session();
    stopwatch.act(Action::Toggle(Mode::Stopwatch), secs(0));
    assert_eq!(stopwatch.glance(secs(600)).text, "10:00");
}

#[test]
fn a_pomodoro_that_slept_through_its_phase_tells_one_change_and_starts_the_new_one_whole() {
    let mut session = session();
    session.act(Action::Select(Mode::Pomodoro), secs(0));
    session.act(Action::Toggle(Mode::Pomodoro), secs(0));
    let woke = secs(4 * 3600);
    assert_eq!(session.poll(woke).len(), 1);
    assert_eq!(session.glance(woke).text, "05:00");
    assert_eq!(session.next_wake(woke, false), Some(woke + secs(5 * 60)));
}

#[test]
fn what_the_widget_shows_is_the_selected_one_if_it_has_something_and_then_what_is_running() {
    let mut session = session();
    // a stopwatch and a timer going, a paused Pomodoro
    session.act(Action::Toggle(Mode::Stopwatch), secs(0));
    session.act(Action::SetTimer(secs(600)), secs(0));
    session.act(Action::Toggle(Mode::Timer), secs(0));
    session.act(Action::Toggle(Mode::Pomodoro), secs(0));
    session.act(Action::Toggle(Mode::Pomodoro), secs(5));
    // nothing selected has anything to show but the timer: the Timer tab is the first
    session.act(Action::Select(Mode::Timer), secs(5));
    assert_eq!(session.glance(secs(5)).mode, Some(Mode::Timer));
    session.act(Action::Select(Mode::Stopwatch), secs(5));
    assert_eq!(session.glance(secs(5)).mode, Some(Mode::Stopwatch));
    session.act(Action::Select(Mode::Pomodoro), secs(5));
    assert_eq!(
        session.glance(secs(5)).mode,
        Some(Mode::Pomodoro),
        "paused, but selected"
    );
    // the stopwatch is reset and the Pomodoro is selected and idle again: the timer is what runs
    session.act(Action::Reset(Mode::Stopwatch), secs(6));
    session.act(Action::Reset(Mode::Pomodoro), secs(6));
    assert_eq!(session.glance(secs(6)).mode, Some(Mode::Timer));
    // switching tabs stopped nothing
    assert_eq!(session.glance(secs(6)).state, State::Running);
}

#[test]
fn the_tabs_with_something_going_are_marked_and_switching_stops_nothing() {
    let mut session = session();
    assert!(Mode::ALL.iter().all(|mode| !session.in_progress(*mode)));
    session.act(Action::Toggle(Mode::Stopwatch), secs(0));
    session.act(Action::Select(Mode::Pomodoro), secs(1));
    assert_eq!(session.selected(), Mode::Pomodoro);
    assert!(session.in_progress(Mode::Stopwatch));
    assert!(!session.in_progress(Mode::Timer) && !session.in_progress(Mode::Pomodoro));
    // paused is still in progress, and a timer over is not
    session.act(Action::Toggle(Mode::Stopwatch), secs(2));
    assert!(session.in_progress(Mode::Stopwatch));
    session.act(Action::SetTimer(secs(3)), secs(2));
    session.act(Action::Toggle(Mode::Timer), secs(2));
    assert!(session.in_progress(Mode::Timer));
    session.poll(secs(5));
    assert!(!session.in_progress(Mode::Timer));
}

#[test]
fn the_primary_button_starts_pauses_and_continues() {
    let mut session = session();
    for mode in Mode::ALL {
        assert_eq!(session.face(mode, secs(0)).primary, Primary::Start);
        session.act(Action::Toggle(mode), secs(0));
        assert_eq!(session.face(mode, secs(1)).primary, Primary::Pause, "{mode:?}");
        session.act(Action::Toggle(mode), secs(1));
        assert_eq!(session.face(mode, secs(2)).primary, Primary::Resume, "{mode:?}");
        session.act(Action::Reset(mode), secs(2));
        assert_eq!(session.face(mode, secs(3)).primary, Primary::Start, "{mode:?}");
    }
    // a timer of no time cannot start
    session.act(Action::SetTimer(Duration::ZERO), secs(3));
    assert!(!session.face(Mode::Timer, secs(3)).can_start);
    session.act(Action::Toggle(Mode::Timer), secs(3));
    assert_eq!(session.glance(secs(3)).mode, None, "it did not start");
    // a timer that ended starts again from its whole time
    let mut session = timer_of(2, secs(0));
    session.poll(secs(2));
    assert_eq!(session.face(Mode::Timer, secs(3)).primary, Primary::Start);
    session.act(Action::Toggle(Mode::Timer), secs(3));
    assert_eq!(session.glance(secs(3)).text, "00:02");
}

#[test]
fn the_duration_of_a_timer_is_set_only_while_it_is_not_counting() {
    let mut session = session();
    session.act(Action::SetTimer(secs(15 * 60)), secs(0));
    assert_eq!(session.timer_duration(), secs(15 * 60));
    assert_eq!(session.face(Mode::Timer, secs(0)).text, "15:00");
    session.act(Action::Toggle(Mode::Timer), secs(0));
    session.act(Action::SetTimer(secs(60)), secs(10));
    assert_eq!(
        session.timer_duration(),
        secs(15 * 60),
        "what counts is not cancelled by a field"
    );
    assert_eq!(session.glance(secs(10)).text, "14:50");
    // over, it can be set again, which clears the end
    session.poll(secs(15 * 60));
    session.act(Action::SetTimer(secs(60)), secs(1000));
    assert_eq!(session.face(Mode::Timer, secs(1000)).state, State::Idle);
    assert_eq!(session.face(Mode::Timer, secs(1000)).text, "01:00");
}

#[test]
fn the_progress_fills_as_the_time_goes() {
    let mut session = timer_of(100, secs(0));
    let fraction = |session: &Session, at| session.face(Mode::Timer, secs(at)).fraction.unwrap();
    assert_eq!(fraction(&session, 0), 0.0);
    assert!((fraction(&session, 25) - 0.25).abs() < 1e-9);
    assert!((fraction(&session, 100) - 1.0).abs() < 1e-9);
    session.poll(secs(100));
    assert_eq!(fraction(&session, 150), 1.0, "over is full");
    assert_eq!(
        session.face(Mode::Stopwatch, secs(0)).fraction,
        None,
        "a stopwatch has no end"
    );
    // the Pomodoro's is the phase's
    session.act(Action::Toggle(Mode::Pomodoro), secs(0));
    let face = session.face(Mode::Pomodoro, secs(25 * 30));
    assert!((face.fraction.unwrap() - 0.5).abs() < 1e-9);
}

#[test]
fn skipping_goes_to_the_next_phase_without_an_aviso_and_the_times_can_change() {
    let mut session = session();
    session.act(Action::Select(Mode::Pomodoro), secs(0));
    session.act(Action::Toggle(Mode::Pomodoro), secs(0));
    session.act(Action::Skip, secs(60));
    let glance = session.glance(secs(60));
    assert_eq!(
        (glance.phase, glance.text.as_str()),
        (Some(Phase::ShortBreak), "05:00")
    );
    assert_eq!(
        session.poll(secs(60)),
        vec![],
        "the person did it: nothing to tell"
    );
    session.act(
        Action::SetPomodoro(Settings {
            focus: secs(50 * 60),
            ..Settings::default()
        }),
        secs(61),
    );
    assert_eq!(session.settings().focus, secs(50 * 60));
    session.act(Action::Skip, secs(70));
    assert_eq!(session.glance(secs(70)).text, "50:00");
}

#[test]
fn the_middle_click_pauses_and_continues_what_the_widget_shows() {
    let mut session = timer_of(600, secs(0));
    session.act(Action::PauseShown, secs(60));
    assert_eq!(session.glance(secs(61)).state, State::Paused);
    assert_eq!(session.glance(secs(61)).text, "09:00");
    session.act(Action::PauseShown, secs(100));
    assert_eq!(session.glance(secs(100)).state, State::Running);
    // with nothing going, it does nothing
    let mut idle = self::session();
    idle.act(Action::PauseShown, secs(5));
    assert_eq!(idle.glance(secs(5)).mode, None);
    // and does not start a timer that ended
    let mut over = timer_of(1, secs(0));
    over.poll(secs(1));
    over.act(Action::PauseShown, secs(2));
    assert_eq!(over.glance(secs(2)).state, State::Finished);
}

#[test]
fn what_is_said_aloud_changes_once_a_minute_not_every_second() {
    let session = timer_of(5 * 60, secs(0));
    let mut said: Vec<String> = vec![];
    for second in 0..=300 {
        let spoken = session.glance(secs(second)).spoken;
        if said.last() != Some(&spoken) {
            said.push(spoken);
        }
    }
    assert_eq!(
        said,
        [
            "Timer: 5 minutos restantes",
            "Timer: 4 minutos restantes",
            "Timer: 3 minutos restantes",
            "Timer: 2 minutos restantes",
            "Timer: menos de um minuto restante",
        ]
    );
    // an hour and a bit
    let long = timer_of(3600 + 15 * 60 + 3, secs(0));
    assert_eq!(
        long.glance(secs(0)).spoken,
        "Timer: 1 hora e 16 minutos restantes"
    );
    assert_eq!(
        timer_of(3600, secs(0)).glance(secs(0)).spoken,
        "Timer: 1 hora restante"
    );
    // and the stopwatch says what it has counted
    let mut stopwatch = self::session();
    stopwatch.act(Action::Toggle(Mode::Stopwatch), secs(0));
    assert_eq!(
        stopwatch.glance(secs(30)).spoken,
        "Cronômetro: menos de um minuto decorrido"
    );
    assert_eq!(
        stopwatch.glance(secs(61)).spoken,
        "Cronômetro: 1 minuto decorrido"
    );
    assert_eq!(
        stopwatch.glance(secs(125)).spoken,
        "Cronômetro: 2 minutos decorridos"
    );
}

#[test]
fn the_file_keeps_minutes_and_the_pomodoro_counts_durations() {
    use koema_shell::timer::session::{config_from, settings_from};
    let file = koema_config::timer::Pomodoro {
        focus: 50,
        short_break: 10,
        long_break: 20,
        rounds: 3,
    };
    let settings = settings_from(&file);
    assert_eq!(settings.focus, secs(50 * 60));
    assert_eq!(
        (settings.short_break, settings.long_break),
        (secs(600), secs(1200))
    );
    assert_eq!(settings.rounds, 3);
    assert_eq!(config_from(&settings), file);
    assert_eq!(
        settings_from(&koema_config::timer::Pomodoro::default()),
        Settings::default(),
        "the file's usual times are the logic's"
    );
}

#[test]
fn the_tooltip_names_what_counts_and_its_state() {
    let mut session = timer_of(754, secs(0));
    assert_eq!(session.glance(secs(0)).tooltip, "Timer: 12:34");
    session.act(Action::Toggle(Mode::Timer), secs(4));
    assert_eq!(session.glance(secs(4)).tooltip, "Timer, pausado: 12:30");
    let mut pomodoro = self::session();
    pomodoro.act(Action::Select(Mode::Pomodoro), secs(0));
    pomodoro.act(Action::Toggle(Mode::Pomodoro), secs(0));
    assert_eq!(pomodoro.glance(secs(0)).tooltip, "Pomodoro, Foco, 1 de 4: 25:00");
    assert_eq!(
        self::session().glance(secs(0)).tooltip,
        "Timer, cronômetro e Pomodoro"
    );
}
