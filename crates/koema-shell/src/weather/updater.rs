//! When to ask the service, and what to do with the answer: the policy, with no clock, no file
//! and no network of its own. Every call that depends on the time takes `now`, an instant on a
//! clock that does not go back and does not stop while the machine sleeps
//! ([`crate::boottime::now`] in the Shell), from any start; a test passes its own.
//!
//! - **Nothing before a city.** With none chosen, and while nobody looks (no Widget on the Ilha,
//!   no Painel open: [`Updater::acquire`] and [`Updater::release`]), nothing is due.
//! - **Little.** A forecast is asked for again [`REFRESH`] after it was got, never before:
//!   opening and closing the Painel does not ask. One that is got [`OLD_AFTER`] ago or more is
//!   shown as old.
//! - **One at a time.** [`Updater::start`] gives a [`Permit`] and then gives none until the
//!   answer is [`Updater::finish`]ed. A request is also never started less than [`MIN_GAP`]
//!   after the last, which is what keeps a network that comes and goes, or a Widget that comes
//!   and goes, from asking over and over.
//! - **Failing slowly.** After a failure the next try waits [`BACKOFF`] (1, 2, 5, 15, 30
//!   minutes, then 30 again) and a success starts over. HTTP 429 waits [`RATE_LIMITED`]
//!   (30 minutes, then an hour, then two), or what the service asked for if that is more. The
//!   wait outlives letting go and taking hold again and a suspend (the clock goes on in
//!   sleep); it is in this value and in no file, so a restart of the Shell starts without it.
//!   A return of the network ([`Updater::network_changed`]) ends the wait only of a failure
//!   that the network was the reason for.
//! - **The city.** Another city drops what is held, ends what was being asked (the answer that
//!   comes is ignored by its permit) and asks at once, without waiting for [`MIN_GAP`]; the wait
//!   of a 429 stays, since it is the service's about this address, not about the city.
//! - **A refresh by hand.** [`Updater::refresh`] asks at once, without waiting for [`REFRESH`]
//!   or for the wait of a failure (the person is asking, and that wait was for nobody to be
//!   asking), but never within [`MIN_GAP`] of the last request and never in the wait of a 429.
//!   [`Updater::refresh_in`] says when it is allowed, for the button that asks.

use std::time::Duration;

use super::{
    fetch::FetchError,
    forecast::Forecast,
    place::Place,
    state::{Problem, State},
};

/// How long after it was got a forecast is asked for again.
pub const REFRESH: Duration = Duration::from_secs(30 * 60);

/// How old a forecast is when it is shown as old.
pub const OLD_AFTER: Duration = Duration::from_secs(60 * 60);

/// The wait after the first, the second, the third... failure in a row; the last holds.
pub const BACKOFF: [Duration; 5] = [
    Duration::from_secs(60),
    Duration::from_secs(2 * 60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(30 * 60),
];

/// The wait after the first, the second, the third... answer of "too many requests" in a row.
pub const RATE_LIMITED: [Duration; 3] = [
    Duration::from_secs(30 * 60),
    Duration::from_secs(60 * 60),
    Duration::from_secs(2 * 60 * 60),
];

/// The longest any wait is: what a wrong clock or a `Retry-After` of days is cut to.
pub const MAX_WAIT: Duration = Duration::from_secs(6 * 60 * 60);

/// The shortest time between the start of one request and the start of the next.
pub const MIN_GAP: Duration = Duration::from_secs(60);

/// The right to make one request: for this place, and the number the answer is given back with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permit {
    pub id: u64,
    pub place: Place,
}

/// What an answer did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finished {
    /// It was for a request that no longer counts (another city, or nothing was asked): nothing
    /// changed.
    Ignored,
    /// A new forecast is held: it is time to keep it ([`Updater::held`]).
    Updated,
    /// It failed, for this reason, and the next try is set.
    Failed(Problem),
}

/// The forecast held, and how old it was when this value learned of it.
#[derive(Debug, Clone)]
struct Held {
    forecast: Forecast,
    /// The instant it was learned of, on the caller's clock.
    at: Duration,
    /// How old it already was then: 0 for one that just came, the cache's age for one read
    /// from the file.
    age_then: Duration,
}

impl Held {
    fn age(&self, now: Duration) -> Duration {
        self.age_then + now.saturating_sub(self.at)
    }
}

/// The policy. Starts with nothing wanted and nobody looking.
#[derive(Debug, Clone, Default)]
pub struct Updater {
    consumers: u32,
    wanted: Option<Place>,
    held: Option<Held>,
    /// The id of the request in flight.
    in_flight: Option<u64>,
    next_id: u64,
    last_started: Option<Duration>,
    /// Failures in a row that are not a 429, and 429s in a row.
    failures: u32,
    limited: u32,
    /// Nothing is asked before this, after a failure.
    retry_at: Option<Duration>,
    /// Why the last try failed; none after a success or a new city.
    problem: Option<Problem>,
    /// The next request is for a city just chosen: it does not wait for [`MIN_GAP`].
    urgent: bool,
    /// The next request is a refresh by hand: it does not wait for [`REFRESH`] or for a failure's
    /// wait, but keeps [`MIN_GAP`] and a 429's wait.
    refreshing: bool,
}

impl Updater {
    pub fn new() -> Self {
        Self::default()
    }

    /// The place the forecast is for; none is no city.
    pub fn wanted(&self) -> Option<Place> {
        self.wanted
    }

    /// Chooses the place (none for no city). The same place changes nothing. Another drops the
    /// forecast held and the failures, and gives the id of the request that was in flight, which
    /// the caller cancels (its answer would be ignored anyway).
    pub fn set_place(&mut self, place: Option<Place>) -> Option<u64> {
        if self.wanted == place {
            return None;
        }
        self.wanted = place;
        self.held = None;
        self.failures = 0;
        self.urgent = place.is_some();
        self.refreshing = false;
        // the service's complaint about this address is not about the city
        if self.problem != Some(Problem::RateLimited) {
            self.problem = None;
            self.retry_at = None;
            self.limited = 0;
        }
        self.in_flight.take()
    }

    /// A forecast read from the cache file, `age` old, for `place`. Taken only for the place
    /// wanted, when nothing newer is held and nothing is in flight; says whether it was.
    pub fn hold(&mut self, place: Place, forecast: Forecast, age: Duration, now: Duration) -> bool {
        if self.wanted != Some(place) || self.held.is_some() || self.in_flight.is_some() {
            return false;
        }
        self.held = Some(Held {
            forecast,
            at: now,
            age_then: age,
        });
        true
    }

    /// The forecast held and how old it is.
    pub fn held(&self, now: Duration) -> Option<(&Forecast, Duration)> {
        self.held.as_ref().map(|held| (&held.forecast, held.age(now)))
    }

    /// One more looks (a Widget on the Ilha, a Painel that opens). Asks for nothing by itself:
    /// the caller asks [`Updater::next`].
    pub fn acquire(&mut self) {
        self.consumers += 1;
    }

    /// One looks no more. What was learned stays: the wait of a failure, the forecast.
    pub fn release(&mut self) {
        self.consumers = self.consumers.saturating_sub(1);
    }

    pub fn consumers(&self) -> u32 {
        self.consumers
    }

    /// The network came back (`online`) or went away. A return ends the wait of a failure that
    /// was for want of it (no connection, no answer in time), so the next try is not minutes
    /// away; a failure of any other kind, and a network that went away, change nothing.
    pub fn network_changed(&mut self, online: bool) {
        if online && matches!(self.problem, Some(Problem::Unreachable | Problem::Timeout)) {
            self.retry_at = None;
        }
    }

    /// When the next request is due, on the caller's clock; at or before `now` it is due now.
    /// None when nothing is due: nobody looks, no city is chosen, or one is in flight. The caller
    /// sets one wake-up for it and asks again at each event (an answer, a change of city, a
    /// change of who looks, the network).
    pub fn next(&self, now: Duration) -> Option<Duration> {
        if self.consumers == 0 || self.wanted.is_none() || self.in_flight.is_some() {
            return None;
        }
        // a forecast held is asked for again when it is REFRESH old; none, at once. A clock
        // that went back puts the instant it was learned of in the future: never beyond REFRESH
        let mut at = match &self.held {
            Some(held) if !self.refreshing => {
                (held.at + REFRESH.saturating_sub(held.age_then)).min(now + REFRESH)
            }
            _ => now,
        };
        if let Some(retry) = self.retry_at
            && (!self.refreshing || self.problem == Some(Problem::RateLimited))
        {
            at = at.max(retry.min(now + MAX_WAIT));
        }
        if !self.urgent
            && let Some(last) = self.last_started
        {
            at = at.max(last.min(now) + MIN_GAP);
        }
        Some(at)
    }

    /// Whether a request is in flight.
    pub fn asking(&self) -> bool {
        self.in_flight.is_some()
    }

    /// How long until a refresh by hand is allowed: zero when it is now. None when there is
    /// nothing to refresh (no city, nobody looking) or a request is in flight, which is the
    /// refresh.
    pub fn refresh_in(&self, now: Duration) -> Option<Duration> {
        if self.consumers == 0 || self.wanted.is_none() || self.in_flight.is_some() {
            return None;
        }
        let mut at = now;
        if let Some(last) = self.last_started {
            at = at.max(last.min(now) + MIN_GAP);
        }
        if let (Some(retry), Some(Problem::RateLimited)) = (self.retry_at, self.problem) {
            at = at.max(retry.min(now + MAX_WAIT));
        }
        Some(at.saturating_sub(now))
    }

    /// Asks for a refresh by hand: whether it is allowed now. If it is, the next [`Updater::start`]
    /// gives the permit, which the caller asks for at once.
    pub fn refresh(&mut self, now: Duration) -> bool {
        let allowed = self.refresh_in(now) == Some(Duration::ZERO);
        self.refreshing |= allowed;
        allowed
    }

    /// Starts the request that is due, if one is: the permit to make it with, and no other until
    /// it is finished.
    pub fn start(&mut self, now: Duration) -> Option<Permit> {
        let place = self.wanted?;
        if self.next(now)? > now {
            return None;
        }
        self.next_id += 1;
        self.in_flight = Some(self.next_id);
        self.last_started = Some(now);
        self.urgent = false;
        self.refreshing = false;
        Some(Permit {
            id: self.next_id,
            place,
        })
    }

    /// The answer to the request of `id`: the bytes of the forecast, or why there are none. One
    /// that is not the request in flight is ignored.
    pub fn finish(&mut self, id: u64, outcome: Result<&[u8], &FetchError>, now: Duration) -> Finished {
        if self.in_flight != Some(id) {
            return Finished::Ignored;
        }
        self.in_flight = None;
        let (problem, retry_after) = match outcome {
            Ok(bytes) => match Forecast::parse(bytes) {
                Ok(forecast) => {
                    self.held = Some(Held {
                        forecast,
                        at: now,
                        age_then: Duration::ZERO,
                    });
                    self.problem = None;
                    self.retry_at = None;
                    self.failures = 0;
                    self.limited = 0;
                    return Finished::Updated;
                }
                Err(error) => {
                    eprintln!("koema-shell: weather: {error}");
                    (Problem::BadResponse, None)
                }
            },
            Err(error) => match Problem::of(error) {
                Some(problem) => (
                    problem,
                    match error {
                        FetchError::Status { retry_after, .. } => *retry_after,
                        _ => None,
                    },
                ),
                // cancelled: not a failure, and not a reason to wait
                None => return Finished::Ignored,
            },
        };
        let wait = match problem {
            Problem::RateLimited => {
                self.limited += 1;
                let step = RATE_LIMITED[(self.limited as usize - 1).min(RATE_LIMITED.len() - 1)];
                step.max(retry_after.unwrap_or_default())
            }
            _ => {
                self.failures += 1;
                BACKOFF[(self.failures as usize - 1).min(BACKOFF.len() - 1)]
            }
        };
        self.problem = Some(problem);
        self.retry_at = Some(now + wait.min(MAX_WAIT));
        Finished::Failed(problem)
    }

    /// Where the weather is, for the interface.
    pub fn state(&self, now: Duration) -> State {
        if self.wanted.is_none() {
            return State::NoCity;
        }
        match &self.held {
            Some(held) => {
                let (forecast, age) = (held.forecast.clone(), held.age(now));
                match age >= OLD_AFTER {
                    true => State::Old {
                        forecast,
                        age,
                        refreshing: self.in_flight.is_some(),
                        problem: self.problem,
                    },
                    false => State::Ready { forecast, age },
                }
            }
            None => match self.problem {
                Some(problem) => State::Failed {
                    problem,
                    retry_in: self.next(now).map(|at| at.saturating_sub(now)),
                },
                None => State::Loading,
            },
        }
    }
}
