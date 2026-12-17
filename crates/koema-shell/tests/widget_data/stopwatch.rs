//! The stopwatch: it counts the time that went by on a clock the test sets, the way a machine that
//! slept would find it: the sleep is time that went by.

use std::time::Duration;

use koema_shell::timer::{
    State,
    stopwatch::{Lap, Stopwatch},
};

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn a_stopwatch_waits_to_be_started_and_then_counts() {
    let mut watch = Stopwatch::default();
    assert_eq!(watch.state(), State::Idle);
    assert_eq!(watch.text(secs(50)), "00:00");
    watch.start(secs(100));
    assert_eq!(watch.state(), State::Running);
    assert_eq!(watch.elapsed(secs(100)), Duration::ZERO);
    assert_eq!(watch.text(secs(165)), "01:05");
    assert_eq!(watch.text(secs(100 + 3600 + 61)), "1:01:01");
    // the fraction of a second is not shown, and a second is not shown before it is whole
    assert_eq!(watch.text(secs(100) + Duration::from_millis(1999)), "00:01");
    // starting what is running does not start it over
    watch.start(secs(200));
    assert_eq!(watch.elapsed(secs(200)), secs(100));
}

#[test]
fn pausing_keeps_the_time_and_resuming_goes_on_from_it() {
    let mut watch = Stopwatch::default();
    watch.start(secs(0));
    watch.pause(secs(30));
    assert_eq!(watch.state(), State::Paused);
    assert_eq!(watch.text(secs(5000)), "00:30");
    watch.resume(secs(5000));
    assert_eq!(watch.state(), State::Running);
    assert_eq!(watch.text(secs(5010)), "00:40");
    // pausing and resuming what is not running or not paused do nothing
    watch.resume(secs(5011));
    assert_eq!(watch.text(secs(5020)), "00:50");
    let mut idle = Stopwatch::default();
    idle.pause(secs(1));
    idle.resume(secs(2));
    assert_eq!(idle.state(), State::Idle);
}

#[test]
fn it_goes_on_counting_while_the_machine_sleeps() {
    let mut watch = Stopwatch::default();
    watch.start(secs(0));
    // ten minutes asleep: the clock that does not stop in sleep jumped
    assert_eq!(watch.text(secs(5 * 60 + 10 * 60)), "15:00");
}

#[test]
fn a_lap_is_the_time_since_the_last_and_the_time_on_the_clock() {
    let mut watch = Stopwatch::default();
    assert_eq!(watch.lap(secs(5)), None, "not started: no lap");
    watch.start(secs(100));
    assert_eq!(
        watch.lap(secs(130)),
        Some(Lap {
            number: 1,
            split: secs(30),
            total: secs(30)
        })
    );
    assert_eq!(
        watch.lap(secs(175)),
        Some(Lap {
            number: 2,
            split: secs(45),
            total: secs(75)
        })
    );
    watch.pause(secs(180));
    assert_eq!(watch.lap(secs(190)), None, "paused: no lap");
    watch.resume(secs(200));
    // 80 s counted before the pause, 10 after it
    assert_eq!(
        watch.lap(secs(210)),
        Some(Lap {
            number: 3,
            split: secs(15),
            total: secs(90)
        })
    );
    assert_eq!(watch.laps().len(), 3);
    assert_eq!(watch.laps()[1].split, secs(45));
}

#[test]
fn resetting_clears_the_time_and_the_laps() {
    let mut watch = Stopwatch::default();
    watch.start(secs(0));
    watch.lap(secs(10));
    watch.reset();
    assert_eq!(watch.state(), State::Idle);
    assert_eq!(watch.text(secs(500)), "00:00");
    assert!(watch.laps().is_empty());
    watch.start(secs(500));
    assert_eq!(watch.lap(secs(504)).unwrap().number, 1);
    // a paused one is reset too
    watch.pause(secs(505));
    watch.reset();
    assert_eq!(watch.elapsed(secs(600)), Duration::ZERO);
}

#[test]
fn a_clock_that_goes_back_does_not_count_less_than_nothing() {
    let mut watch = Stopwatch::default();
    watch.start(secs(100));
    assert_eq!(watch.elapsed(secs(90)), Duration::ZERO);
}
