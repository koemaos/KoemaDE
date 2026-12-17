//! The stopwatch of the Ilha: it counts up from its start, with laps. Time is the caller's, as in
//! [`super`]: a clock that goes on while the machine sleeps, and `now` on every call that needs it.
//! It has no deadline and nothing to wake for: the interface only shows [`Stopwatch::text`] at its
//! own tick, while it is on view.

use std::time::Duration;

use super::{State, text};

/// One lap: its number from 1, the time since the lap before (or the start), and the time on the
/// clock when it was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lap {
    pub number: u32,
    pub split: Duration,
    pub total: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Run {
    #[default]
    Idle,
    /// `before` was counted until `since`, and the time since `since` is counted too.
    Running {
        since: Duration,
        before: Duration,
    },
    Paused {
        elapsed: Duration,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Stopwatch {
    run: Run,
    laps: Vec<Lap>,
}

impl Stopwatch {
    pub fn state(&self) -> State {
        match self.run {
            Run::Idle => State::Idle,
            Run::Running { .. } => State::Running,
            Run::Paused { .. } => State::Paused,
        }
    }

    /// Starts from nothing; one that is running or paused is left as it is (see [`resume`](Self::resume)).
    pub fn start(&mut self, now: Duration) {
        if self.run == Run::Idle {
            self.run = Run::Running {
                since: now,
                before: Duration::ZERO,
            };
        }
    }

    pub fn pause(&mut self, now: Duration) {
        if let Run::Running { .. } = self.run {
            self.run = Run::Paused {
                elapsed: self.elapsed(now),
            };
        }
    }

    pub fn resume(&mut self, now: Duration) {
        if let Run::Paused { elapsed } = self.run {
            self.run = Run::Running {
                since: now,
                before: elapsed,
            };
        }
    }

    /// Back to not started, the laps gone.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The time counted so far, not counting the time paused.
    pub fn elapsed(&self, now: Duration) -> Duration {
        match self.run {
            Run::Idle => Duration::ZERO,
            Run::Running { since, before } => before + now.saturating_sub(since),
            Run::Paused { elapsed } => elapsed,
        }
    }

    /// The time counted as "mm:ss", or "h:mm:ss" from one hour.
    pub fn text(&self, now: Duration) -> String {
        text(self.elapsed(now))
    }

    /// Takes a lap, while it runs.
    pub fn lap(&mut self, now: Duration) -> Option<Lap> {
        if !matches!(self.run, Run::Running { .. }) {
            return None;
        }
        let total = self.elapsed(now);
        let lap = Lap {
            number: self.laps.len() as u32 + 1,
            split: total.saturating_sub(self.laps.last().map_or(Duration::ZERO, |last| last.total)),
            total,
        };
        self.laps.push(lap);
        Some(lap)
    }

    /// The laps taken, the first first.
    pub fn laps(&self) -> &[Lap] {
        &self.laps
    }
}
