//! When the service is asked, with a clock that is the test's: nothing waits in real time.

use std::time::Duration;

use koema_shell::weather::{
    fetch::FetchError,
    place::Place,
    state::{Problem, State},
    updater::{BACKOFF, Finished, MAX_WAIT, MIN_GAP, OLD_AFTER, Permit, RATE_LIMITED, REFRESH, Updater},
};

use crate::fixture;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

fn minutes(n: u64) -> Duration {
    Duration::from_secs(n * 60)
}

/// Some instant of the machine's clock, far from zero.
const T0: Duration = Duration::from_secs(100_000);

fn sao_paulo() -> Place {
    Place::new(-23.55, -46.63).unwrap()
}

fn tokyo() -> Place {
    Place::new(35.69, 139.69).unwrap()
}

fn good() -> Vec<u8> {
    fixture("forecast_sao_paulo.json")
}

/// An updater with a city chosen and somebody looking.
fn looking() -> Updater {
    let mut updater = Updater::new();
    updater.set_place(Some(sao_paulo()));
    updater.acquire();
    updater
}

/// Starts the request that is due at `now` and gives it its answer a second later.
fn ask(updater: &mut Updater, now: Duration, outcome: Result<&[u8], &FetchError>) -> Finished {
    let permit = updater
        .start(now)
        .unwrap_or_else(|| panic!("nothing is due at {now:?}: {:?}", updater.next(now)));
    updater.finish(permit.id, outcome, now + Duration::from_secs(1))
}

fn unreachable() -> FetchError {
    FetchError::Unreachable("no route".into())
}

fn status(code: u16, retry_after: Option<u64>) -> FetchError {
    FetchError::Status {
        code,
        retry_after: retry_after.map(Duration::from_secs),
    }
}

#[test]
fn with_no_city_nothing_is_ever_due() {
    let mut updater = Updater::new();
    assert_eq!(updater.state(T0), State::NoCity);
    updater.acquire();
    for hours in 0..100 {
        let now = T0 + hours * HOUR;
        assert_eq!(updater.next(now), None);
        assert_eq!(updater.start(now), None);
    }
    assert_eq!(updater.state(T0), State::NoCity);
}

#[test]
fn with_a_city_and_nobody_looking_nothing_is_due_either() {
    let mut updater = Updater::new();
    updater.set_place(Some(sao_paulo()));
    assert_eq!(updater.state(T0), State::Loading);
    assert_eq!(updater.next(T0), None);
    assert_eq!(updater.start(T0), None);
    // somebody comes: due at once
    updater.acquire();
    assert_eq!(updater.next(T0), Some(T0));
    // and goes
    updater.release();
    assert_eq!(updater.next(T0), None);
    assert_eq!(updater.start(T0), None);
    // letting go more than took hold is not a count below zero
    updater.release();
    updater.acquire();
    assert_eq!(updater.consumers(), 1);
}

#[test]
fn the_first_look_asks_once_and_never_two_at_a_time() {
    let mut updater = looking();
    let permit = updater.start(T0).expect("due");
    assert_eq!(permit.place, sao_paulo());
    // while it is in flight nothing is due, however long it takes
    assert_eq!(updater.next(T0), None);
    for seconds in [0, 1, 59, 61, 3600, 86_400] {
        assert_eq!(
            updater.start(T0 + Duration::from_secs(seconds)),
            None,
            "{seconds}"
        );
    }
    assert_eq!(updater.state(T0), State::Loading);
    assert_eq!(
        updater.finish(permit.id, Ok(&good()), T0 + Duration::from_secs(2)),
        Finished::Updated
    );
    assert!(matches!(
        updater.state(T0 + Duration::from_secs(2)),
        State::Ready { .. }
    ));
}

#[test]
fn an_answer_is_asked_for_again_when_it_is_thirty_minutes_old_and_not_before() {
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    // got at T0 + 1 s
    let got = T0 + Duration::from_secs(1);
    assert_eq!(updater.next(got), Some(got + REFRESH));
    assert_eq!(updater.start(got + REFRESH - Duration::from_secs(1)), None);
    assert!(updater.start(got + REFRESH).is_some());
}

#[test]
fn opening_and_closing_the_panel_fifty_times_asks_once() {
    let mut updater = Updater::new();
    updater.set_place(Some(sao_paulo()));
    let mut asked = 0;
    for turn in 0..50u64 {
        let now = T0 + Duration::from_secs(turn * 10);
        updater.acquire();
        if let Some(permit) = updater.start(now) {
            asked += 1;
            updater.finish(permit.id, Ok(&good()), now + Duration::from_secs(1));
        }
        // the panel's own look and the Widget's, one after the other
        updater.acquire();
        assert_eq!(updater.start(now), None);
        updater.release();
        updater.release();
    }
    assert_eq!(asked, 1);
}

#[test]
fn an_old_forecast_shows_old_and_a_forecast_of_the_cache_is_not_asked_again_at_once() {
    let mut updater = looking();
    // read from the cache file: ten minutes old, so it is shown and asked again in twenty
    assert!(updater.hold(sao_paulo(), forecast(), minutes(10), T0));
    assert!(matches!(updater.state(T0), State::Ready { age, .. } if age == minutes(10)));
    assert_eq!(updater.next(T0), Some(T0 + minutes(20)));
    assert_eq!(updater.start(T0 + minutes(19)), None);
    // the age goes on with the clock
    assert!(matches!(updater.state(T0 + minutes(5)), State::Ready { age, .. } if age == minutes(15)));
}

fn forecast() -> koema_shell::weather::forecast::Forecast {
    koema_shell::weather::forecast::Forecast::parse(&good()).unwrap()
}

#[test]
fn a_cache_older_than_the_refresh_is_shown_and_asked_for_at_once_and_older_than_an_hour_it_is_old() {
    let mut updater = looking();
    assert!(updater.hold(sao_paulo(), forecast(), minutes(45), T0));
    assert!(
        matches!(updater.state(T0), State::Ready { .. }),
        "45 minutes is not old"
    );
    assert_eq!(updater.next(T0), Some(T0));

    let mut updater = looking();
    assert!(updater.hold(sao_paulo(), forecast(), OLD_AFTER - Duration::from_secs(1), T0));
    assert!(matches!(updater.state(T0), State::Ready { .. }));
    assert!(
        matches!(updater.state(T0 + Duration::from_secs(1)), State::Old { .. }),
        "old at the hour"
    );

    let mut updater = looking();
    assert!(updater.hold(sao_paulo(), forecast(), 5 * HOUR, T0));
    match updater.state(T0) {
        State::Old {
            age,
            refreshing,
            problem,
            ..
        } => {
            assert_eq!(age, 5 * HOUR);
            assert!(!refreshing && problem.is_none());
        }
        other => panic!("{other:?}"),
    }
    // asking: the old forecast is shown, marked as being refreshed
    let permit = updater.start(T0).unwrap();
    assert!(matches!(updater.state(T0), State::Old { refreshing: true, .. }));
    // and the answer makes it new
    updater.finish(permit.id, Ok(&good()), T0 + Duration::from_secs(2));
    assert!(matches!(updater.state(T0 + Duration::from_secs(2)), State::Ready { age, .. } if age.is_zero()));
}

#[test]
fn a_cache_is_taken_only_for_the_place_wanted_and_only_when_nothing_better_is_held() {
    let mut updater = looking();
    assert!(
        !updater.hold(tokyo(), forecast(), minutes(1), T0),
        "another place"
    );
    assert_eq!(updater.state(T0), State::Loading);
    assert!(updater.hold(sao_paulo(), forecast(), minutes(1), T0));
    assert!(
        !updater.hold(sao_paulo(), forecast(), minutes(20), T0),
        "one is held already"
    );
    assert_eq!(updater.held(T0).unwrap().1, minutes(1));

    let mut updater = looking();
    let permit = updater.start(T0).unwrap();
    assert!(
        !updater.hold(sao_paulo(), forecast(), minutes(1), T0),
        "one is being asked for"
    );
    updater.finish(permit.id, Ok(&good()), T0);

    // with no city at all
    let mut updater = Updater::new();
    assert!(!updater.hold(sao_paulo(), forecast(), minutes(1), T0));
}

#[test]
fn a_failure_waits_one_two_five_fifteen_thirty_thirty_minutes() {
    let mut updater = looking();
    let mut now = T0;
    for (turn, wait) in [1, 2, 5, 15, 30, 30, 30].into_iter().enumerate() {
        let finished = ask(&mut updater, now, Err(&unreachable()));
        assert_eq!(finished, Finished::Failed(Problem::Unreachable), "failure {turn}");
        let failed_at = now + Duration::from_secs(1);
        assert_eq!(
            updater.next(failed_at),
            Some(failed_at + minutes(wait)),
            "after failure {turn}"
        );
        // not a second early
        assert_eq!(
            updater.start(failed_at + minutes(wait) - Duration::from_secs(1)),
            None
        );
        now = failed_at + minutes(wait);
    }
    assert_eq!(BACKOFF.map(|wait| wait.as_secs() / 60), [1, 2, 5, 15, 30]);
}

#[test]
fn a_success_after_failures_starts_the_waits_over() {
    let mut updater = looking();
    let mut now = T0;
    for _ in 0..4 {
        ask(&mut updater, now, Err(&unreachable()));
        now = updater.next(now + Duration::from_secs(1)).unwrap();
    }
    assert_eq!(ask(&mut updater, now, Ok(&good())), Finished::Updated);
    let got = now + Duration::from_secs(1);
    assert!(matches!(updater.state(got), State::Ready { .. }));
    assert_eq!(updater.next(got), Some(got + REFRESH));
    // the next failure is a first one again
    let later = got + REFRESH;
    ask(&mut updater, later, Err(&unreachable()));
    let failed_at = later + Duration::from_secs(1);
    assert_eq!(updater.next(failed_at), Some(failed_at + minutes(1)));
}

#[test]
fn what_fails_is_told_for_what_it_is() {
    let table: Vec<(&str, FetchError, Problem)> = vec![
        ("no connection", unreachable(), Problem::Unreachable),
        ("too slow", FetchError::Timeout, Problem::Timeout),
        ("500", status(500, None), Problem::ServiceDown),
        ("502", status(502, None), Problem::ServiceDown),
        ("503 with a wait", status(503, Some(10)), Problem::ServiceDown),
        ("429", status(429, None), Problem::RateLimited),
        ("400", status(400, None), Problem::BadResponse),
        ("403", status(403, None), Problem::BadResponse),
        ("404", status(404, None), Problem::BadResponse),
        ("302", status(302, None), Problem::BadResponse),
        ("too big", FetchError::TooBig, Problem::BadResponse),
    ];
    for (what, error, problem) in table {
        let mut updater = looking();
        assert_eq!(
            ask(&mut updater, T0, Err(&error)),
            Finished::Failed(problem),
            "{what}"
        );
        assert_eq!(updater.state(T0 + MINUTE).problem(), Some(problem), "{what}");
    }
    // an answer that arrives but is not a forecast
    for (what, bytes) in [
        ("html", b"<html>Bad Gateway</html>".to_vec()),
        ("empty", Vec::new()),
        ("the service's error", fixture("forecast_error_400.json")),
        ("a list of cities", fixture("geocoding_lisboa_pt.json")),
        ("no temperature", br#"{"current":{"time":"x"}}"#.to_vec()),
    ] {
        let mut updater = looking();
        assert_eq!(
            ask(&mut updater, T0, Ok(&bytes)),
            Finished::Failed(Problem::BadResponse),
            "{what}"
        );
        assert_eq!(
            updater.state(T0 + MINUTE).problem(),
            Some(Problem::BadResponse),
            "{what}"
        );
    }
}

#[test]
fn a_request_that_was_cancelled_is_not_a_failure_and_costs_no_wait() {
    let mut updater = looking();
    assert_eq!(
        ask(&mut updater, T0, Err(&FetchError::Cancelled)),
        Finished::Ignored
    );
    assert_eq!(updater.state(T0), State::Loading);
    // not a failure: the next is not set a minute away, only the gap between two starts holds
    assert_eq!(updater.next(T0 + Duration::from_secs(2)), Some(T0 + MIN_GAP));
}

#[test]
fn too_many_requests_waits_thirty_minutes_then_an_hour_then_two() {
    let mut updater = looking();
    let mut now = T0;
    for wait in [30, 60, 120, 120] {
        assert_eq!(
            ask(&mut updater, now, Err(&status(429, None))),
            Finished::Failed(Problem::RateLimited)
        );
        let failed_at = now + Duration::from_secs(1);
        assert_eq!(updater.next(failed_at), Some(failed_at + minutes(wait)));
        now = failed_at + minutes(wait);
    }
    assert_eq!(RATE_LIMITED.map(|wait| wait.as_secs() / 60), [30, 60, 120]);
    assert_eq!(
        updater.state(now),
        State::Failed {
            problem: Problem::RateLimited,
            retry_in: Some(Duration::ZERO)
        }
    );
}

#[test]
fn the_wait_the_service_asks_for_wins_when_it_is_longer_and_never_beyond_six_hours() {
    let wait_after = |retry_after: Option<u64>| {
        let mut updater = looking();
        ask(&mut updater, T0, Err(&status(429, retry_after)));
        let failed_at = T0 + Duration::from_secs(1);
        updater.next(failed_at).unwrap() - failed_at
    };
    assert_eq!(wait_after(None), minutes(30));
    // shorter than ours: ours
    assert_eq!(wait_after(Some(10)), minutes(30));
    assert_eq!(wait_after(Some(0)), minutes(30));
    // longer: theirs
    assert_eq!(wait_after(Some(3 * 3600)), 3 * HOUR);
    // absurd: six hours
    assert_eq!(wait_after(Some(30 * 86_400)), MAX_WAIT);
    assert_eq!(wait_after(Some(u64::MAX)), MAX_WAIT);
}

#[test]
fn the_wait_of_a_429_survives_letting_go_and_taking_hold_again() {
    let mut updater = looking();
    ask(&mut updater, T0, Err(&status(429, None)));
    for turn in 0..20u64 {
        let now = T0 + minutes(turn);
        updater.release();
        updater.acquire();
        assert_eq!(updater.start(now), None, "minute {turn}");
    }
    assert!(updater.start(T0 + minutes(31)).is_some());
}

#[test]
fn another_city_asks_at_once_even_within_the_gap_and_drops_what_was_held() {
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    assert!(matches!(updater.state(T0 + MINUTE), State::Ready { .. }));
    // two seconds after the last request started
    let now = T0 + Duration::from_secs(2);
    assert_eq!(updater.set_place(Some(tokyo())), None);
    assert_eq!(
        updater.state(now),
        State::Loading,
        "the forecast of the other city is gone"
    );
    assert_eq!(updater.next(now), Some(now));
    let permit = updater.start(now).expect("at once");
    assert_eq!(permit.place, tokyo());
    // and the one after is held to the gap again
    updater.finish(permit.id, Ok(&fixture("forecast_tokyo_night.json")), now);
    assert_eq!(updater.held(now).unwrap().0.now.code, Some(51));
}

#[test]
fn another_city_ends_the_request_in_flight_and_its_late_answer_is_ignored() {
    let mut updater = looking();
    let first = updater.start(T0).unwrap();
    // the person changes the city while it is on the way
    assert_eq!(updater.set_place(Some(tokyo())), Some(first.id));
    let second = updater
        .start(T0 + Duration::from_secs(3))
        .expect("the new city asks at once");
    assert_ne!(first.id, second.id);
    assert_eq!(second.place, tokyo());
    // the answer of the first comes now: ignored, nothing held, the second still in flight
    assert_eq!(
        updater.finish(first.id, Ok(&good()), T0 + Duration::from_secs(4)),
        Finished::Ignored
    );
    assert_eq!(updater.state(T0 + Duration::from_secs(4)), State::Loading);
    assert_eq!(updater.start(T0 + HOUR), None, "one is still in flight");
    // a failure of the first, late, changes no wait either
    assert_eq!(
        updater.finish(first.id, Err(&unreachable()), T0 + Duration::from_secs(5)),
        Finished::Ignored
    );
    assert_eq!(
        updater.finish(
            second.id,
            Ok(&fixture("forecast_tokyo_night.json")),
            T0 + Duration::from_secs(6)
        ),
        Finished::Updated
    );
    assert_eq!(
        updater.held(T0 + Duration::from_secs(6)).unwrap().0.now.code,
        Some(51)
    );
    // an answer given twice is ignored the second time
    assert_eq!(
        updater.finish(second.id, Ok(&good()), T0 + Duration::from_secs(7)),
        Finished::Ignored
    );
}

#[test]
fn the_same_city_again_changes_nothing() {
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    assert_eq!(updater.set_place(Some(sao_paulo())), None);
    assert!(matches!(updater.state(T0 + MINUTE), State::Ready { .. }));
    // and the one in flight is not ended
    let mut updater = looking();
    let permit = updater.start(T0).unwrap();
    assert_eq!(updater.set_place(Some(sao_paulo())), None);
    assert_eq!(updater.finish(permit.id, Ok(&good()), T0), Finished::Updated);
}

#[test]
fn another_city_ends_the_failures_of_the_one_before_but_not_the_429() {
    let mut updater = looking();
    ask(&mut updater, T0, Err(&unreachable()));
    updater.set_place(Some(tokyo()));
    assert_eq!(updater.state(T0 + Duration::from_secs(2)), State::Loading);
    assert!(
        updater.start(T0 + Duration::from_secs(2)).is_some(),
        "no wait of the other city"
    );

    let mut updater = looking();
    ask(&mut updater, T0, Err(&status(429, None)));
    updater.set_place(Some(tokyo()));
    let now = T0 + Duration::from_secs(2);
    // the service refuses this address, whatever the city: the wait stands
    assert_eq!(updater.start(now), None);
    assert_eq!(updater.next(now), Some(T0 + Duration::from_secs(1) + minutes(30)));
    assert!(matches!(
        updater.state(now),
        State::Failed {
            problem: Problem::RateLimited,
            ..
        }
    ));
    assert!(updater.start(T0 + minutes(32)).is_some());
}

#[test]
fn no_city_after_a_city_forgets_everything() {
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    assert_eq!(updater.set_place(None), None);
    assert_eq!(updater.state(T0 + MINUTE), State::NoCity);
    assert_eq!(updater.next(T0 + HOUR), None);
    assert_eq!(updater.held(T0 + MINUTE), None);
    assert_eq!(updater.wanted(), None);
}

#[test]
fn two_starts_are_never_closer_than_the_gap() {
    let mut updater = looking();
    // a request that is cancelled leaves nothing but the gap: the Widget going and coming
    let first = updater.start(T0).unwrap();
    updater.finish(first.id, Err(&FetchError::Cancelled), T0 + Duration::from_secs(1));
    for seconds in [1, 5, 30, 59] {
        assert_eq!(
            updater.start(T0 + Duration::from_secs(seconds)),
            None,
            "{seconds} s"
        );
    }
    assert!(updater.start(T0 + MIN_GAP).is_some());
}

#[test]
fn the_network_coming_back_ends_the_wait_of_a_failure_for_want_of_it_but_keeps_the_gap() {
    for error in [unreachable(), FetchError::Timeout] {
        let mut updater = looking();
        ask(&mut updater, T0, Err(&error));
        // thirty minutes of wait would follow after more failures: here a minute, and the
        // network is back after five seconds
        let back = T0 + Duration::from_secs(5);
        updater.network_changed(true);
        assert_eq!(
            updater.next(back),
            Some(T0 + MIN_GAP),
            "not within the gap of the last start"
        );
        assert!(updater.start(T0 + MIN_GAP).is_some());
    }
    // after a long wait the network's return asks at once
    let mut updater = looking();
    let mut now = T0;
    for _ in 0..5 {
        ask(&mut updater, now, Err(&unreachable()));
        now = updater.next(now + Duration::from_secs(1)).unwrap();
    }
    ask(&mut updater, now, Err(&unreachable()));
    let failed_at = now + Duration::from_secs(1);
    assert_eq!(updater.next(failed_at), Some(failed_at + minutes(30)));
    let back = failed_at + minutes(3);
    updater.network_changed(true);
    assert_eq!(updater.next(back), Some(back.max(now + MIN_GAP)));
    assert!(updater.start(back).is_some());
}

#[test]
fn the_network_going_or_a_failure_of_another_kind_does_not_end_the_wait() {
    let mut updater = looking();
    ask(&mut updater, T0, Err(&unreachable()));
    updater.network_changed(false);
    assert_eq!(
        updater.next(T0 + Duration::from_secs(2)),
        Some(T0 + Duration::from_secs(1) + MINUTE)
    );

    for error in [status(503, None), status(429, None), FetchError::TooBig] {
        let mut updater = looking();
        ask(&mut updater, T0, Err(&error));
        let before = updater.next(T0 + Duration::from_secs(2));
        updater.network_changed(true);
        assert_eq!(updater.next(T0 + Duration::from_secs(2)), before, "{error:?}");
    }
}

#[test]
fn the_network_coming_back_with_a_fresh_forecast_asks_nothing() {
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    updater.network_changed(true);
    assert_eq!(updater.start(T0 + minutes(10)), None);
}

#[test]
fn an_old_forecast_with_a_failure_is_shown_with_the_reason() {
    let mut updater = looking();
    updater.hold(sao_paulo(), forecast(), 2 * HOUR, T0);
    ask(&mut updater, T0, Err(&status(503, None)));
    match updater.state(T0 + MINUTE) {
        State::Old {
            problem,
            refreshing,
            age,
            ..
        } => {
            assert_eq!(problem, Some(Problem::ServiceDown));
            assert!(!refreshing);
            assert_eq!(age, 2 * HOUR + MINUTE);
        }
        other => panic!("{other:?}"),
    }
    // nothing ever shows less than it had: the forecast stays through every failure
    let mut now = T0 + MINUTE;
    for _ in 0..8 {
        now = updater.next(now).unwrap();
        ask(&mut updater, now, Err(&unreachable()));
        assert!(updater.state(now + MINUTE).forecast().is_some());
        now += MINUTE;
    }
}

#[test]
fn a_failure_with_nothing_held_says_when_the_next_try_is() {
    let mut updater = looking();
    ask(&mut updater, T0, Err(&unreachable()));
    let at = T0 + Duration::from_secs(1);
    assert_eq!(
        updater.state(at),
        State::Failed {
            problem: Problem::Unreachable,
            retry_in: Some(MINUTE)
        }
    );
    assert_eq!(
        updater.state(at + Duration::from_secs(20)),
        State::Failed {
            problem: Problem::Unreachable,
            retry_in: Some(MINUTE - Duration::from_secs(20))
        }
    );
    // nobody looking: no try is planned
    updater.release();
    assert_eq!(
        updater.state(at),
        State::Failed {
            problem: Problem::Unreachable,
            retry_in: None
        }
    );
}

#[test]
fn a_clock_that_goes_back_never_leaves_the_forecast_unasked_for_long() {
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    // the clock was set back by a day: what was got "in the future" is asked for again within
    // the refresh, not a day from now
    let back = T0 - Duration::from_secs(86_400);
    assert!(updater.next(back).unwrap() <= back + REFRESH);
    // and a wait set in the future is cut to the longest a wait is
    let mut updater = looking();
    ask(&mut updater, T0 + 10 * HOUR, Err(&status(429, Some(86_400))));
    let early = T0;
    assert!(updater.next(early).unwrap() <= early + MAX_WAIT);
}

#[test]
fn the_forecast_ages_with_the_clock_through_a_sleep() {
    // the clock is the one that goes on in sleep: ten hours later the forecast is ten hours old
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    let state = updater.state(T0 + 10 * HOUR);
    assert!(matches!(state, State::Old { age, .. } if age == 10 * HOUR - Duration::from_secs(1)));
    // and it is due the moment the machine wakes
    assert!(updater.start(T0 + 10 * HOUR).is_some());
}

#[test]
fn every_start_has_a_new_number() {
    let mut updater = looking();
    let mut numbers = Vec::new();
    let mut now = T0;
    for _ in 0..5 {
        let Permit { id, .. } = updater.start(now).unwrap();
        numbers.push(id);
        updater.finish(id, Ok(&good()), now);
        now += REFRESH;
    }
    let mut sorted = numbers.clone();
    sorted.dedup();
    assert_eq!(sorted, numbers);
}

#[test]
fn the_refresh_asks_at_once_but_never_within_a_minute_of_a_request() {
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    // the forecast is new: nothing is due for half an hour, and a refresh is not yet allowed
    let answered = T0 + Duration::from_secs(1);
    assert_eq!(
        updater.next(T0 + Duration::from_secs(10)),
        Some(answered + REFRESH)
    );
    assert_eq!(
        updater.refresh_in(T0 + Duration::from_secs(10)),
        Some(MIN_GAP - Duration::from_secs(10))
    );
    assert!(!updater.refresh(T0 + Duration::from_secs(10)));
    assert_eq!(updater.start(T0 + Duration::from_secs(10)), None);
    // a minute after the request began it is
    assert_eq!(updater.refresh_in(T0 + MIN_GAP), Some(Duration::ZERO));
    assert!(updater.refresh(T0 + MIN_GAP));
    let permit = updater.start(T0 + MIN_GAP).expect("the refresh is due");
    assert_eq!(permit.place, sao_paulo());
    // one at a time: while it is in flight there is nothing to press
    assert!(updater.asking());
    assert_eq!(updater.refresh_in(T0 + MIN_GAP), None);
    assert!(!updater.refresh(T0 + 2 * MIN_GAP));
    updater.finish(permit.id, Ok(&good()), T0 + MIN_GAP + Duration::from_secs(2));
    assert!(!updater.asking());
    // and a minute after the start of that one, again, with the half hour counted from its answer
    let after = T0 + MIN_GAP + Duration::from_secs(2);
    assert_eq!(updater.refresh_in(after), Some(MIN_GAP - Duration::from_secs(2)));
    assert_eq!(updater.next(after), Some(after + REFRESH));
    // the refresh is used up by the request it makes: nothing else is due at once
    assert_eq!(updater.start(after), None);
}

#[test]
fn a_refresh_waits_for_no_failure_but_waits_for_a_429() {
    let mut updater = looking();
    ask(&mut updater, T0, Err(&unreachable()));
    ask(&mut updater, T0 + 2 * MINUTE, Err(&unreachable()));
    // the third try is five minutes away by the backoff; a refresh is not held by it
    let now = T0 + 3 * MINUTE;
    assert!(updater.next(now).unwrap() > now);
    assert_eq!(updater.refresh_in(now), Some(Duration::ZERO));
    assert!(updater.refresh(now));
    assert!(updater.start(now).is_some());

    // the service asking to be left alone is heard
    let mut updater = looking();
    ask(&mut updater, T0, Err(&status(429, None)));
    let limited = T0 + Duration::from_secs(1) + RATE_LIMITED[0];
    for now in [T0 + 2 * MINUTE, T0 + 20 * MINUTE] {
        assert_eq!(updater.refresh_in(now), Some(limited - now), "{now:?}");
        assert!(!updater.refresh(now));
        assert_eq!(updater.start(now), None);
    }
    assert_eq!(updater.refresh_in(limited), Some(Duration::ZERO));
    assert!(updater.refresh(limited));
    assert!(updater.start(limited).is_some());
}

#[test]
fn there_is_nothing_to_refresh_without_a_city_or_a_look() {
    let mut updater = Updater::new();
    updater.acquire();
    assert_eq!(updater.refresh_in(T0), None);
    assert!(!updater.refresh(T0));
    let mut updater = Updater::new();
    updater.set_place(Some(sao_paulo()));
    assert_eq!(updater.refresh_in(T0), None);
    assert!(!updater.refresh(T0));
    assert_eq!(updater.start(T0), None);
    // a first look with nothing held is no refresh, but it asks all the same
    updater.acquire();
    assert_eq!(updater.refresh_in(T0), Some(Duration::ZERO));
}

#[test]
fn a_refresh_waits_for_somebody_to_look_and_is_taken_once() {
    let mut updater = looking();
    ask(&mut updater, T0, Ok(&good()));
    let later = T0 + MIN_GAP;
    assert!(updater.refresh(later));
    // nobody looks any more: nothing is asked
    updater.release();
    assert_eq!(updater.start(later), None);
    // the one who looks again has it, once
    updater.acquire();
    assert!(updater.start(later + MINUTE).is_some());
    assert_eq!(updater.next(later + 2 * MINUTE), None);
}
