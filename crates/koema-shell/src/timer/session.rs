//! The timer, the stopwatch and the Pomodoro as one thing for the interface: what the Widget of
//! the Ilha shows, what each tab of its Painel shows, what a click does, and the next instant the
//! interface has to wake for. All of it is a function of the instant the caller gives (see
//! [`super`]), so a test moves a plain `Duration` and nothing waits.
//!
//! The interface wakes for two things only: a deadline (a timer or a Pomodoro that ends, which
//! has to be told even when nobody looks) and, while something that counts is on screen, the
//! instant the second it shows changes. A paused, stopped or finished one has neither: with
//! everything stopped [`Session::next_wake`] is `None` and nothing is set to ring.

use std::time::Duration;

use gettextrs::{gettext, ngettext};

use super::{
    Notice, State, Timer,
    pomodoro::{Phase, Pomodoro, Settings},
    stopwatch::Stopwatch,
};

/// The longest a timer is set for, 99 minutes and 59 seconds, which is what its two fields hold.
pub const LONGEST_TIMER: Duration = Duration::from_secs(99 * 60 + 59);

/// The usual duration of a timer that was not set.
const USUAL_TIMER: Duration = Duration::from_secs(5 * 60);

/// The last seconds of a countdown, which the Widget marks.
const SOON: Duration = Duration::from_secs(10);

/// The three things the Widget counts, which are the three tabs of its Painel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Timer,
    Stopwatch,
    Pomodoro,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Timer, Mode::Stopwatch, Mode::Pomodoro];

    pub fn name(self) -> String {
        match self {
            Mode::Timer => gettext("Timer"),
            Mode::Stopwatch => gettext("Cronômetro"),
            Mode::Pomodoro => gettext("Pomodoro"),
        }
    }
}

/// What the person does, as the Painel and the Widget tell it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The main button of a tab: starts, pauses or continues, whichever the tab is at.
    Toggle(Mode),
    /// "Zerar": back to not started.
    Reset(Mode),
    /// A new duration for the timer, while it is not counting.
    SetTimer(Duration),
    /// "Pular fase": the Pomodoro goes on to its next phase.
    Skip,
    /// One more minute for the timer.
    AddMinute,
    /// New times for the Pomodoro, for the phases that begin from now on.
    SetPomodoro(Settings),
    /// The tab the Painel is on, which the Widget prefers to show.
    Select(Mode),
    /// The middle click on the Widget: pauses or continues what it shows.
    PauseShown,
}

/// What an Aviso offers to do besides being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvisoAction {
    /// "Mais 1 minuto", for a timer that ended.
    AddMinute,
    /// "Pular a pausa", for a break that began.
    SkipPhase,
}

impl AvisoAction {
    pub fn label(self) -> String {
        match self {
            AvisoAction::AddMinute => gettext("Mais 1 minuto"),
            AvisoAction::SkipPhase => gettext("Pular a pausa"),
        }
    }
}

/// An Aviso to post: its words, and the action it offers, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub notice: Notice,
    pub action: Option<AvisoAction>,
}

/// What the main button of a tab says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primary {
    Start,
    Pause,
    Resume,
}

/// What the Widget of the Ilha shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glance {
    /// What it shows; none when nothing was started, which is the icon alone.
    pub mode: Option<Mode>,
    pub state: State,
    /// The time, "12:34" or "1:02:03"; empty with nothing started.
    pub text: String,
    /// The Pomodoro's phase, when it is what is shown.
    pub phase: Option<Phase>,
    /// The last seconds of a countdown, and a countdown that ended.
    pub soon: bool,
    /// The dica: what counts, its state and the time.
    pub tooltip: String,
    /// The time as it is said aloud: by the minute, so a screen reader is not told every second.
    pub spoken: String,
}

/// What a tab of the Painel shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub state: State,
    pub text: String,
    /// The line over the time: the state, or the Pomodoro's phase and round.
    pub caption: String,
    /// The time as it is said aloud, by the minute.
    pub spoken: String,
    /// How much of a countdown went by, from 0 to 1; none for what counts up.
    pub fraction: Option<f64>,
    pub primary: Primary,
    /// Whether the main button does anything: a timer of no time does not start.
    pub can_start: bool,
    /// Whether "Zerar" does anything.
    pub can_reset: bool,
    pub soon: bool,
}

/// The three counts and the tab the Painel is on.
#[derive(Debug, Clone)]
pub struct Session {
    selected: Mode,
    timer: Timer,
    stopwatch: Stopwatch,
    pomodoro: Pomodoro,
}

/// The Pomodoro's times as the file keeps them, in minutes, for [`Session::new`].
pub fn settings_from(config: &koema_config::timer::Pomodoro) -> Settings {
    let minutes = |minutes: u32| Duration::from_secs(u64::from(minutes) * 60);
    Settings {
        focus: minutes(config.focus),
        short_break: minutes(config.short_break),
        long_break: minutes(config.long_break),
        rounds: config.rounds,
    }
}

/// The times of `settings` as the file keeps them: whole minutes.
pub fn config_from(settings: &Settings) -> koema_config::timer::Pomodoro {
    let minutes = |time: Duration| (time.as_secs() / 60) as u32;
    koema_config::timer::Pomodoro {
        focus: minutes(settings.focus),
        short_break: minutes(settings.short_break),
        long_break: minutes(settings.long_break),
        rounds: settings.rounds,
    }
}

/// The seconds a countdown shows: part of a second is a second.
fn shown_seconds(left: Duration) -> u64 {
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

/// The instant a countdown ending at `deadline` shows a smaller second than it does at `now`.
fn countdown_tick(deadline: Duration, now: Duration) -> Duration {
    let shown = shown_seconds(deadline.saturating_sub(now));
    deadline.saturating_sub(Duration::from_secs(shown.saturating_sub(1)))
}

impl Session {
    /// Nothing started, on the Timer tab, a timer of five minutes.
    pub fn new(settings: Settings) -> Self {
        Self {
            selected: Mode::Timer,
            timer: Timer::new(USUAL_TIMER),
            stopwatch: Stopwatch::default(),
            pomodoro: Pomodoro::new(settings),
        }
    }

    pub fn selected(&self) -> Mode {
        self.selected
    }

    pub fn settings(&self) -> Settings {
        self.pomodoro.settings()
    }

    /// The duration the timer would count, or counts.
    pub fn timer_duration(&self) -> Duration {
        self.timer.duration()
    }

    fn state_of(&self, mode: Mode) -> State {
        match mode {
            Mode::Timer => self.timer.state(),
            Mode::Stopwatch => self.stopwatch.state(),
            Mode::Pomodoro => self.pomodoro.state(),
        }
    }

    /// Whether `mode` has something going, running or paused: what its tab is marked for.
    pub fn in_progress(&self, mode: Mode) -> bool {
        matches!(self.state_of(mode), State::Running | State::Paused)
    }

    /// What the Widget shows: the tab the Painel is on if it has anything, otherwise what runs
    /// (the countdown that ends first, then the stopwatch), then a timer that ended, then what
    /// is paused.
    fn shown(&self) -> Option<Mode> {
        let busy = |mode| self.state_of(mode) != State::Idle;
        if busy(self.selected) {
            return Some(self.selected);
        }
        let running = |mode| self.state_of(mode) == State::Running;
        let first_to_end = [
            (self.timer.deadline(), Mode::Timer),
            (self.pomodoro.deadline(), Mode::Pomodoro),
        ]
        .into_iter()
        .filter_map(|(deadline, mode)| Some((deadline?, mode)))
        .min_by_key(|(deadline, _)| *deadline)
        .map(|(_, mode)| mode);
        first_to_end
            .or(running(Mode::Stopwatch).then_some(Mode::Stopwatch))
            .or((self.state_of(Mode::Timer) == State::Finished).then_some(Mode::Timer))
            .or(Mode::ALL.into_iter().find(|mode| busy(*mode)))
    }

    pub fn act(&mut self, action: Action, now: Duration) {
        match action {
            Action::Select(mode) => self.selected = mode,
            Action::Toggle(mode) => self.toggle(mode, now),
            Action::Reset(Mode::Timer) => self.timer.cancel(),
            Action::Reset(Mode::Stopwatch) => self.stopwatch.reset(),
            Action::Reset(Mode::Pomodoro) => self.pomodoro.reset(),
            Action::SetTimer(duration) => {
                // a new duration cancels what counts, which a field must not do by accident
                if matches!(self.timer.state(), State::Idle | State::Finished) {
                    self.timer.set_duration(duration.min(LONGEST_TIMER));
                }
            }
            Action::Skip => {
                // the person did it: nothing to tell
                self.pomodoro.skip(now);
            }
            Action::AddMinute => self.timer.add_minute(now),
            Action::SetPomodoro(settings) => self.pomodoro.set_settings(settings),
            Action::PauseShown => {
                if let Some(mode) = self.shown().filter(|mode| self.in_progress(*mode)) {
                    self.toggle(mode, now);
                }
            }
        }
    }

    fn toggle(&mut self, mode: Mode, now: Duration) {
        match (mode, self.state_of(mode)) {
            (Mode::Timer, State::Idle | State::Finished) => self.timer.start(now),
            (Mode::Timer, State::Running) => self.timer.pause(now),
            (Mode::Timer, State::Paused) => self.timer.resume(now),
            (Mode::Stopwatch, State::Idle) => self.stopwatch.start(now),
            (Mode::Stopwatch, State::Running) => self.stopwatch.pause(now),
            (Mode::Stopwatch, State::Paused) => self.stopwatch.resume(now),
            (Mode::Pomodoro, State::Idle) => self.pomodoro.start(now),
            (Mode::Pomodoro, State::Running) => self.pomodoro.pause(now),
            (Mode::Pomodoro, State::Paused) => self.pomodoro.resume(now),
            // a stopwatch and a Pomodoro have no end of their own to rest at
            (Mode::Stopwatch | Mode::Pomodoro, State::Finished) => {}
        }
    }

    /// What ended at `now`, once each: the Avisos to post.
    pub fn poll(&mut self, now: Duration) -> Vec<Told> {
        let mut told = Vec::new();
        if let Some(notice) = self.timer.poll(now) {
            told.push(Told {
                notice,
                action: Some(AvisoAction::AddMinute),
            });
        }
        if let Some(change) = self.pomodoro.poll(now) {
            told.push(Told {
                notice: change.notice,
                action: (change.phase != Phase::Focus).then_some(AvisoAction::SkipPhase),
            });
        }
        told
    }

    /// The instant to ring the alarm for, after anything that changed or rang, or `None` for no
    /// alarm: the earliest deadline of a timer or a Pomodoro that runs, and, when `watched` (the
    /// Widget or the Painel is on screen), the instant what is shown changes its second.
    pub fn next_wake(&self, now: Duration, watched: bool) -> Option<Duration> {
        let deadline = [self.timer.deadline(), self.pomodoro.deadline()]
            .into_iter()
            .flatten()
            .min();
        let tick = watched.then(|| self.tick(now)).flatten();
        [deadline, tick].into_iter().flatten().min()
    }

    /// The instant the text of what the Widget shows changes, while it runs.
    fn tick(&self, now: Duration) -> Option<Duration> {
        let mode = self.shown()?;
        match (mode, self.state_of(mode)) {
            (Mode::Timer, State::Running) => Some(countdown_tick(self.timer.deadline()?, now)),
            (Mode::Pomodoro, State::Running) => Some(countdown_tick(self.pomodoro.deadline()?, now)),
            (Mode::Stopwatch, State::Running) => {
                let elapsed = self.stopwatch.elapsed(now);
                Some(now + Duration::from_secs(1) - Duration::from_nanos(u64::from(elapsed.subsec_nanos())))
            }
            _ => None,
        }
    }

    fn text(&self, mode: Mode, now: Duration) -> String {
        match mode {
            Mode::Timer => self.timer.text(now),
            Mode::Stopwatch => self.stopwatch.text(now),
            Mode::Pomodoro => self.pomodoro.text(now),
        }
    }

    /// The time left of what counts down; none for the stopwatch.
    fn left(&self, mode: Mode, now: Duration) -> Option<Duration> {
        match mode {
            Mode::Timer => Some(self.timer.left(now)),
            Mode::Pomodoro => Some(self.pomodoro.left(now)),
            Mode::Stopwatch => None,
        }
    }

    fn is_soon(&self, mode: Mode, now: Duration) -> bool {
        match (mode, self.state_of(mode)) {
            (Mode::Timer, State::Finished) => true,
            (Mode::Timer | Mode::Pomodoro, State::Running) => {
                self.left(mode, now).is_some_and(|left| left <= SOON)
            }
            _ => false,
        }
    }

    /// The Pomodoro's phase and round: "Foco, 2 de 4", "Pausa curta".
    fn round(&self) -> String {
        let phase = self.pomodoro.phase();
        match phase {
            Phase::Focus => {
                let rounds = self.pomodoro.settings().rounds.max(1);
                gettext("{phase}, {round} de {rounds}")
                    .replace("{phase}", &phase.name())
                    .replace("{round}", &(self.pomodoro.streak() + 1).min(rounds).to_string())
                    .replace("{rounds}", &rounds.to_string())
            }
            Phase::ShortBreak | Phase::LongBreak => phase.name(),
        }
    }

    fn state_word(state: State) -> String {
        match state {
            State::Idle => gettext("Parado"),
            State::Running => gettext("Contando"),
            State::Paused => gettext("Pausado"),
            State::Finished => gettext("Terminado"),
        }
    }

    /// What the Widget of the Ilha shows at `now`.
    pub fn glance(&self, now: Duration) -> Glance {
        let Some(mode) = self.shown() else {
            return Glance {
                mode: None,
                state: State::Idle,
                text: String::new(),
                phase: None,
                soon: false,
                tooltip: gettext("Timer, cronômetro e Pomodoro"),
                spoken: gettext("Timer, cronômetro e Pomodoro"),
            };
        };
        let state = self.state_of(mode);
        let text = self.text(mode, now);
        let phase = (mode == Mode::Pomodoro).then(|| self.pomodoro.phase());
        let mut name = if mode == Mode::Pomodoro {
            format!("{}, {}", mode.name(), self.round())
        } else {
            mode.name()
        };
        match state {
            State::Paused => name = gettext("{name}, pausado").replace("{name}", &name),
            State::Finished => name = gettext("{name}, terminado").replace("{name}", &name),
            State::Idle | State::Running => {}
        }
        let spoken = match (state, self.left(mode, now)) {
            (State::Finished, _) => name.clone(),
            (_, Some(left)) => gettext("{name}: {time}")
                .replace("{name}", &name)
                .replace("{time}", &remaining(left)),
            (_, None) => gettext("{name}: {time}")
                .replace("{name}", &name)
                .replace("{time}", &elapsed(self.stopwatch.elapsed(now))),
        };
        Glance {
            mode: Some(mode),
            state,
            tooltip: gettext("{name}: {time}")
                .replace("{name}", &name)
                .replace("{time}", &text),
            spoken,
            soon: self.is_soon(mode, now),
            text,
            phase,
        }
    }

    /// What the tab of `mode` shows at `now`.
    pub fn face(&self, mode: Mode, now: Duration) -> Face {
        let state = self.state_of(mode);
        let fraction = match mode {
            Mode::Timer => Some(self.timer.duration()),
            Mode::Pomodoro => Some(self.pomodoro.length()),
            Mode::Stopwatch => None,
        }
        .and_then(|whole| {
            let left = self.left(mode, now)?;
            Some(match state {
                State::Idle => 0.0,
                State::Finished => 1.0,
                State::Running | State::Paused => {
                    (1.0 - left.as_secs_f64() / whole.as_secs_f64().max(1e-9)).clamp(0.0, 1.0)
                }
            })
        });
        let caption = match mode {
            Mode::Pomodoro if state == State::Paused => {
                gettext("{round} · pausado").replace("{round}", &self.round())
            }
            Mode::Pomodoro => self.round(),
            _ => Self::state_word(state),
        };
        let text = self.text(mode, now);
        let spoken = match (state, self.left(mode, now)) {
            (State::Idle, _) => text.clone(),
            (State::Finished, _) => Self::state_word(state),
            (_, Some(left)) => remaining(left),
            (_, None) => elapsed(self.stopwatch.elapsed(now)),
        };
        Face {
            state,
            text,
            caption,
            spoken,
            fraction,
            primary: match state {
                State::Running => Primary::Pause,
                State::Paused => Primary::Resume,
                State::Idle | State::Finished => Primary::Start,
            },
            can_start: mode != Mode::Timer || self.in_progress(mode) || !self.timer.duration().is_zero(),
            can_reset: state != State::Idle,
            soon: self.is_soon(mode, now),
        }
    }
}

/// "5 minutos", "1 hora e 16 minutos", and the number the word that follows agrees with.
fn amount(minutes: u64) -> (String, u64) {
    let (hours, rest) = (minutes / 60, minutes % 60);
    let hours_text = ngettext("{n} hora", "{n} horas", hours as u32).replace("{n}", &hours.to_string());
    let minutes_text = ngettext("{n} minuto", "{n} minutos", rest as u32).replace("{n}", &rest.to_string());
    match (hours, rest) {
        (0, rest) => (minutes_text, rest),
        (_, 0) => (hours_text, hours),
        (_, rest) => (
            gettext("{hours} e {minutes}")
                .replace("{hours}", &hours_text)
                .replace("{minutes}", &minutes_text),
            rest,
        ),
    }
}

/// What a countdown has left, said by the minute: rounded up, so it never says less than there is.
fn remaining(left: Duration) -> String {
    if left <= Duration::from_secs(60) {
        return gettext("menos de um minuto restante");
    }
    let (time, plural) = amount(shown_seconds(left).div_ceil(60));
    ngettext("{time} restante", "{time} restantes", plural as u32).replace("{time}", &time)
}

/// What a stopwatch has counted, said by the whole minute.
fn elapsed(counted: Duration) -> String {
    let minutes = counted.as_secs() / 60;
    if minutes == 0 {
        return gettext("menos de um minuto decorrido");
    }
    let (time, plural) = amount(minutes);
    ngettext("{time} decorrido", "{time} decorridos", plural as u32).replace("{time}", &time)
}
