//! The timer: a countdown that counts on an absolute instant, so a clock that jumps (the machine
//! slept for ten minutes) is a minute count that went by. Time is the test's: the instants it says,
//! from any start. No translation is installed, so the texts are the pt-BR ones.

use std::time::Duration;

use koema_shell::timer::{State, Timer, text};

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

#[test]
fn the_time_reads_as_minutes_and_seconds_and_as_hours_past_one_hour() {
    assert_eq!(text(Duration::ZERO), "00:00");
    assert_eq!(text(secs(5)), "00:05");
    assert_eq!(text(secs(59)), "00:59");
    assert_eq!(text(minutes(25)), "25:00");
    assert_eq!(text(secs(59 * 60 + 59)), "59:59");
    assert_eq!(text(minutes(60)), "1:00:00");
    assert_eq!(text(secs(3600 + 125)), "1:02:05");
    assert_eq!(text(secs(11 * 3600 + 59 * 60 + 9)), "11:59:09");
    // the fraction of a second is not shown
    assert_eq!(text(Duration::from_millis(1999)), "00:01");
}

#[test]
fn a_timer_waits_for_its_start_and_shows_its_duration() {
    let timer = Timer::new(minutes(25));
    assert_eq!(timer.state(), State::Idle);
    assert_eq!(timer.duration(), minutes(25));
    assert_eq!(timer.left(secs(1000)), minutes(25));
    assert_eq!(timer.text(secs(1000)), "25:00");
    assert_eq!(timer.deadline(), None);
}

#[test]
fn a_running_timer_counts_down_to_its_deadline_and_ends_once() {
    let mut timer = Timer::new(minutes(25));
    timer.start(secs(1000));
    assert_eq!(timer.state(), State::Running);
    assert_eq!(timer.deadline(), Some(secs(1000) + minutes(25)));
    assert_eq!(timer.left(secs(1000) + minutes(5)), minutes(20));
    assert_eq!(timer.text(secs(1000) + minutes(5)), "20:00");
    assert_eq!(timer.poll(secs(1000) + minutes(5)), None);
    // the time shown never reads 00:00 before it ends: part of a second left is a second
    assert_eq!(
        timer.text(secs(1000) + minutes(25) - Duration::from_millis(300)),
        "00:01"
    );
    assert_eq!(
        timer.poll(secs(1000) + minutes(25) - Duration::from_millis(300)),
        None
    );
    assert_eq!(timer.text(secs(1000) + minutes(25)), "00:00");

    let ended = timer
        .poll(secs(1000) + minutes(25))
        .expect("it ends at its deadline");
    assert_eq!(ended.title, "Timer encerrado");
    assert_eq!(ended.body, "Tempo esgotado: 25:00");
    assert_eq!(timer.state(), State::Finished);
    assert_eq!(timer.left(secs(1000) + minutes(26)), Duration::ZERO);
    assert_eq!(timer.deadline(), None);
    // once: a later look says nothing more
    assert_eq!(timer.poll(secs(1000) + minutes(25)), None);
    assert_eq!(timer.poll(secs(1000) + minutes(40)), None);
}

#[test]
fn a_machine_that_slept_finds_the_timer_over_when_it_wakes() {
    let mut timer = Timer::new(minutes(25));
    timer.start(secs(0));
    assert_eq!(timer.text(minutes(20)), "05:00");
    // it slept for ten minutes: the clock that goes on while asleep says 30 minutes
    assert_eq!(timer.left(minutes(30)), Duration::ZERO);
    assert!(timer.poll(minutes(30)).is_some());
    assert_eq!(timer.state(), State::Finished);
    // and for a few minutes only, it has the rest of its time
    let mut timer = Timer::new(minutes(25));
    timer.start(secs(0));
    assert_eq!(timer.text(minutes(22)), "03:00");
    assert_eq!(timer.poll(minutes(22)), None);
}

#[test]
fn pausing_stops_the_count_and_resuming_goes_on_from_what_was_left() {
    let mut timer = Timer::new(minutes(10));
    timer.start(secs(0));
    timer.pause(minutes(4));
    assert_eq!(timer.state(), State::Paused);
    assert_eq!(timer.deadline(), None);
    // an hour goes by, asleep or not: nothing is spent
    assert_eq!(timer.left(minutes(64)), minutes(6));
    assert_eq!(timer.text(minutes(64)), "06:00");
    assert_eq!(timer.poll(minutes(64)), None);
    timer.resume(minutes(65));
    assert_eq!(timer.state(), State::Running);
    assert_eq!(timer.deadline(), Some(minutes(71)));
    assert!(timer.poll(minutes(71)).is_some());
    // pausing and resuming what is not running does nothing
    let mut idle = Timer::new(minutes(1));
    idle.pause(secs(5));
    idle.resume(secs(6));
    assert_eq!(idle.state(), State::Idle);
}

#[test]
fn a_minute_is_added_wherever_the_timer_is() {
    let mut timer = Timer::new(minutes(10));
    // before it starts, to its duration
    timer.add_minute(secs(0));
    assert_eq!((timer.duration(), timer.state()), (minutes(11), State::Idle));
    timer.start(secs(0));
    timer.add_minute(minutes(3));
    assert_eq!(timer.left(minutes(3)), minutes(9));
    assert_eq!(timer.deadline(), Some(minutes(12)));
    // paused, to what is left
    timer.pause(minutes(5));
    timer.add_minute(minutes(6));
    assert_eq!(timer.left(minutes(6)), minutes(8));
    timer.resume(minutes(7));
    assert_eq!(timer.deadline(), Some(minutes(15)));
    // over, it starts a minute more, which is then its duration
    assert!(timer.poll(minutes(15)).is_some());
    timer.add_minute(minutes(16));
    assert_eq!((timer.state(), timer.duration()), (State::Running, minutes(1)));
    assert_eq!(timer.deadline(), Some(minutes(17)));
    assert_eq!(timer.poll(minutes(17)).unwrap().body, "Tempo esgotado: 01:00");
}

#[test]
fn cancelling_goes_back_to_the_duration_and_it_can_start_again() {
    let mut timer = Timer::new(minutes(10));
    timer.start(secs(0));
    timer.cancel();
    assert_eq!(timer.state(), State::Idle);
    assert_eq!(timer.text(minutes(3)), "10:00");
    assert_eq!(timer.poll(minutes(30)), None, "cancelled: it never ends");
    // an ended timer starts over from its whole duration
    timer.start(minutes(40));
    assert!(timer.poll(minutes(50)).is_some());
    timer.start(minutes(60));
    assert_eq!(timer.deadline(), Some(minutes(70)));
    // starting what is running does not move its deadline
    timer.start(minutes(65));
    assert_eq!(timer.deadline(), Some(minutes(70)));
}

#[test]
fn a_new_duration_cancels_the_count_and_nothing_starts_without_one() {
    let mut timer = Timer::new(minutes(10));
    timer.start(secs(0));
    timer.set_duration(minutes(3));
    assert_eq!((timer.state(), timer.duration()), (State::Idle, minutes(3)));
    timer.set_duration(Duration::ZERO);
    timer.start(secs(0));
    assert_eq!(timer.state(), State::Idle, "a timer of no time does not start");
    assert_eq!(timer.poll(secs(1)), None);
}
