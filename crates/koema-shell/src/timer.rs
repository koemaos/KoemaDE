//! The timer of the Ilha: a countdown that ends with an Aviso. The stopwatch and the Pomodoro
//! share its words ([`State`], [`Notice`], [`text`]) and its way of counting.
//!
//! None of these has a clock of its own: every call that depends on the time takes `now`, an
//! instant on a clock that does not go back and does not stop while the machine sleeps or the
//! screen is locked ([`crate::boottime::now`]), from any start; a test passes its own. What runs
//! is kept as the instant it ends, not as a count of ticks: a minute that went by while nobody
//! looked is a minute spent, however long the machine slept, and the time left is always a
//! subtraction from the clock. Each has a `deadline` for [`crate::boottime::Alarm`], so the
//! interface wakes when it is due even with nothing else to do, and a `poll`, which the interface
//! calls after the alarm and at each tick of the time it shows (on the main thread, as these are
//! plain values): it says what ended, once.
//!
//! Nothing here is kept on disk: a restart of the Shell loses what was counting. The Aviso itself,
//! and the sound, are the interface's: a [`Notice`] only has the words.

use std::time::Duration;

use gettextrs::gettext;

pub mod pomodoro;
pub mod session;
pub mod stopwatch;
pub mod view;

/// `duration` as "mm:ss", or "h:mm:ss" from one hour: whole seconds, the fraction not shown.
pub fn text(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes:02}:{seconds:02}"),
        hours => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// The time left of a countdown as it is shown: part of a second is a second, so it never reads
/// "00:00" before it ends.
fn countdown(left: Duration) -> String {
    text(Duration::from_secs(
        left.as_secs() + u64::from(left.subsec_nanos() > 0),
    ))
}

/// The words of an Aviso, for the interface to post when something ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// Where a timer, a stopwatch or a Pomodoro is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not started: it shows what it would count.
    Idle,
    Running,
    Paused,
    /// A timer that ended, until it is started again or cancelled.
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    Idle,
    /// Ends at this instant.
    Running {
        deadline: Duration,
    },
    Paused {
        left: Duration,
    },
    Finished,
}

/// A countdown. Made with its duration; the interface starts, pauses and cancels it.
#[derive(Debug, Clone)]
pub struct Timer {
    duration: Duration,
    run: Run,
}

impl Timer {
    pub fn new(duration: Duration) -> Self {
        Self {
            duration,
            run: Run::Idle,
        }
    }

    pub fn duration(&self) -> Duration {
        self.duration
    }

    /// A new duration, which cancels what was counting.
    pub fn set_duration(&mut self, duration: Duration) {
        self.duration = duration;
        self.run = Run::Idle;
    }

    pub fn state(&self) -> State {
        match self.run {
            Run::Idle => State::Idle,
            Run::Running { .. } => State::Running,
            Run::Paused { .. } => State::Paused,
            Run::Finished => State::Finished,
        }
    }

    /// Starts the whole duration, from not started or from over; a timer of no time does not
    /// start, and one that is running or paused is left as it is.
    pub fn start(&mut self, now: Duration) {
        if matches!(self.run, Run::Idle | Run::Finished) && !self.duration.is_zero() {
            self.run = Run::Running {
                deadline: now + self.duration,
            };
        }
    }

    pub fn pause(&mut self, now: Duration) {
        if let Run::Running { deadline } = self.run {
            self.run = Run::Paused {
                left: deadline.saturating_sub(now),
            };
        }
    }

    pub fn resume(&mut self, now: Duration) {
        if let Run::Paused { left } = self.run {
            self.run = Run::Running { deadline: now + left };
        }
    }

    /// Back to not started, with the same duration.
    pub fn cancel(&mut self) {
        self.run = Run::Idle;
    }

    /// One minute more wherever it is: on the duration before it starts, on the time left while
    /// it runs or is paused, and a minute of its own once it is over.
    pub fn add_minute(&mut self, now: Duration) {
        const MINUTE: Duration = Duration::from_secs(60);
        match &mut self.run {
            Run::Idle => self.duration += MINUTE,
            Run::Running { deadline } => *deadline += MINUTE,
            Run::Paused { left } => *left += MINUTE,
            Run::Finished => {
                self.duration = MINUTE;
                self.run = Run::Running {
                    deadline: now + MINUTE,
                };
            }
        }
    }

    pub fn left(&self, now: Duration) -> Duration {
        match self.run {
            Run::Idle => self.duration,
            Run::Running { deadline } => deadline.saturating_sub(now),
            Run::Paused { left } => left,
            Run::Finished => Duration::ZERO,
        }
    }

    /// The time left as "mm:ss".
    pub fn text(&self, now: Duration) -> String {
        countdown(self.left(now))
    }

    /// When it ends, while it runs: the instant to set the alarm to.
    pub fn deadline(&self) -> Option<Duration> {
        match self.run {
            Run::Running { deadline } => Some(deadline),
            _ => None,
        }
    }

    /// The words of the Aviso when it has ended at `now`, once.
    pub fn poll(&mut self, now: Duration) -> Option<Notice> {
        let Run::Running { deadline } = self.run else {
            return None;
        };
        (now >= deadline).then(|| {
            self.run = Run::Finished;
            Notice {
                title: gettext("Timer encerrado"),
                body: gettext("Tempo esgotado: {duration}").replace("{duration}", &text(self.duration)),
            }
        })
    }
}
