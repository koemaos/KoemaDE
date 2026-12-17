//! The Pomodoro of the Ilha: a focus, a break, and so on by itself, with a long break after a few
//! focuses. Time is the caller's, as in [`super`]; the interface sets the alarm to
//! [`Pomodoro::deadline`], and calls [`Pomodoro::poll`] when it rings and at each tick it shows.

use std::time::Duration;

use gettextrs::gettext;

use super::{Notice, State, countdown};
use crate::power::duration_text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn name(self) -> String {
        match self {
            Self::Focus => gettext("Foco"),
            Self::ShortBreak => gettext("Pausa curta"),
            Self::LongBreak => gettext("Pausa longa"),
        }
    }
}

/// How long each phase is, and how many focuses come before the long break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub focus: Duration,
    pub short_break: Duration,
    pub long_break: Duration,
    pub rounds: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            focus: Duration::from_secs(25 * 60),
            short_break: Duration::from_secs(5 * 60),
            long_break: Duration::from_secs(15 * 60),
            rounds: 4,
        }
    }
}

impl Settings {
    /// Never less than a second, so a phase that ends is never over before it starts.
    fn length(&self, phase: Phase) -> Duration {
        match phase {
            Phase::Focus => self.focus,
            Phase::ShortBreak => self.short_break,
            Phase::LongBreak => self.long_break,
        }
        .max(Duration::from_secs(1))
    }
}

/// A change of phase, as the interface tells it: the phase that begins and the words of its Aviso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub phase: Phase,
    pub notice: Notice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    Idle,
    Running { deadline: Duration },
    Paused { left: Duration },
}

#[derive(Debug, Clone)]
pub struct Pomodoro {
    settings: Settings,
    phase: Phase,
    run: Run,
    /// The focuses that ended by themselves since the last reset.
    focuses: u32,
    /// Of them, the ones since the last long break.
    streak: u32,
}

impl Pomodoro {
    /// At the first focus, not started.
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            phase: Phase::Focus,
            run: Run::Idle,
            focuses: 0,
            streak: 0,
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// New times and rounds, for the phases that begin from now on: the one running keeps its
    /// deadline.
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn state(&self) -> State {
        match self.run {
            Run::Idle => State::Idle,
            Run::Running { .. } => State::Running,
            Run::Paused { .. } => State::Paused,
        }
    }

    /// How many focuses ended by themselves since the last reset (a skipped one is not counted).
    pub fn focuses(&self) -> u32 {
        self.focuses
    }

    /// The focuses of the round that is on that ended by themselves: 0 in the first focus, and
    /// back to 0 after the long break.
    pub fn streak(&self) -> u32 {
        self.streak
    }

    /// How long the phase it is at lasts, whole.
    pub fn length(&self) -> Duration {
        self.settings.length(self.phase)
    }

    /// Starts the phase it is at, whole; one that is running or paused is left as it is.
    pub fn start(&mut self, now: Duration) {
        if self.run == Run::Idle {
            self.run = Run::Running {
                deadline: now + self.settings.length(self.phase),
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

    /// Back to the first focus, not started, and the count of focuses at 0.
    pub fn reset(&mut self) {
        *self = Self::new(self.settings);
    }

    pub fn left(&self, now: Duration) -> Duration {
        match self.run {
            Run::Idle => self.settings.length(self.phase),
            Run::Running { deadline } => deadline.saturating_sub(now),
            Run::Paused { left } => left,
        }
    }

    /// The time left of the phase as "mm:ss".
    pub fn text(&self, now: Duration) -> String {
        countdown(self.left(now))
    }

    /// When the phase ends, while it runs: the instant to set the alarm to.
    pub fn deadline(&self) -> Option<Duration> {
        match self.run {
            Run::Running { deadline } => Some(deadline),
            _ => None,
        }
    }

    /// The next phase, from the one that ends. A focus that ended by itself is counted; the one
    /// that fills the rounds is followed by the long break.
    fn next(&mut self, counted: bool) -> Phase {
        match self.phase {
            Phase::Focus if counted && self.streak + 1 >= self.settings.rounds.max(1) => {
                (self.focuses, self.streak) = (self.focuses + 1, 0);
                Phase::LongBreak
            }
            Phase::Focus => {
                if counted {
                    (self.focuses, self.streak) = (self.focuses + 1, self.streak + 1);
                }
                Phase::ShortBreak
            }
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        }
    }

    fn change(&self) -> Change {
        let (title, body) = match self.phase {
            Phase::Focus => (
                gettext("Hora de focar"),
                gettext("Pausa terminada. Foco de {duration}."),
            ),
            Phase::ShortBreak => (
                gettext("Pausa curta"),
                gettext("Foco concluído. Descanse {duration}."),
            ),
            Phase::LongBreak => (
                gettext("Pausa longa"),
                gettext("Foco concluído. Descanse {duration}."),
            ),
        };
        let length = self.settings.length(self.phase);
        Change {
            phase: self.phase,
            notice: Notice {
                title,
                body: body.replace("{duration}", &duration_text(length.as_secs())),
            },
        }
    }

    /// The change of phase that came due at `now`, once, and nothing before it or while it is
    /// paused or not started. The next phase keeps to the clock, from where the one before ended,
    /// so noticing a few seconds late does not move it; if it ended too (the machine slept for
    /// longer than the phase), it starts whole from `now`, and only this one change is told: the
    /// ones that went by in sleep are not, nor are their focuses counted.
    pub fn poll(&mut self, now: Duration) -> Option<Change> {
        let Run::Running { deadline } = self.run else {
            return None;
        };
        if now < deadline {
            return None;
        }
        self.phase = self.next(true);
        let next = deadline + self.settings.length(self.phase);
        self.run = Run::Running {
            deadline: if next > now {
                next
            } else {
                now + self.settings.length(self.phase)
            },
        };
        Some(self.change())
    }

    /// Goes to the next phase now, whatever it is doing, without counting a focus. A running one
    /// starts the next at once; one that is paused or not started waits for [`start`](Self::start).
    pub fn skip(&mut self, now: Duration) -> Change {
        self.phase = self.next(false);
        self.run = match self.run {
            Run::Running { .. } => Run::Running {
                deadline: now + self.settings.length(self.phase),
            },
            Run::Idle | Run::Paused { .. } => Run::Idle,
        };
        self.change()
    }
}
