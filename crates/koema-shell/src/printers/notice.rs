//! The Aviso of a print job that ended or failed. The Shell looks at the user's own
//! jobs in CUPS every few seconds, over IPP on the local socket, and tells of the ones that are
//! done, that failed, that the printer itself cancelled, or that CUPS stopped (a filter that
//! crashed: the job waits for someone to look at it).
//!
//! Why not CUPS' D-Bus events (`org.cups.cupsd.Notifier`): a test VM saw none on the bus of a
//! stock CUPS 2.4 (the signals go only to a `dbus://` subscription that a client creates and renews).
//! Each look is two small questions, and the first look only learns where the history ends: what
//! was done before the Shell started is not told of. A job that is done and gone from the history
//! between two looks (CUPS keeps it, `PreserveJobHistory`) is still told of.

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use glib::{Variant, variant::ToVariant};

use super::{Client, Error, Job, JobState};
use crate::notifications::{
    cut,
    dbus::{NAME, PATH},
};

/// Seconds between two ticks, and between two looks while the user has jobs not done.
pub const INTERVAL: u32 = 10;
/// Seconds between two looks when there is nothing to wait for: the look wakes `cupsd` if it is
/// asleep, so a machine that never prints is looked at rarely.
pub const IDLE_INTERVAL: u64 = 60;
/// The icon of the Aviso.
pub const ICON: &str = "printer-symbolic";
/// How long `Notify` is waited for.
const NOTIFY_TIMEOUT_MS: i32 = 2000;
/// The most jobs of the history read at each look.
const HISTORY: i32 = 50;
/// The most letters of a name shown.
const MAX_NAME: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
    /// Cancelled from the printer's own panel (not by the user: that one needs no Aviso).
    CanceledAtPrinter,
    /// CUPS stopped the job, usually a filter that failed.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub id: i32,
    pub printer: String,
    pub name: String,
    pub outcome: Outcome,
}

impl Told {
    /// The summary and the body of the Aviso.
    pub fn texts(&self) -> (String, String) {
        let summary = match self.outcome {
            Outcome::Done => gettext("Impressão concluída"),
            Outcome::Failed => gettext("A impressão falhou"),
            Outcome::CanceledAtPrinter => gettext("Impressão cancelada na impressora"),
            Outcome::Stopped => gettext("A impressão parou"),
        };
        let name = if self.name.trim().is_empty() {
            gettext("Trabalho {id}").replace("{id}", &self.id.to_string())
        } else {
            cut(&self.name, MAX_NAME)
        };
        let printer = cut(&self.printer, MAX_NAME);
        (summary, format!("{name}\n{printer}"))
    }
}

/// What it knows of the jobs between two looks.
pub struct Watch {
    client: Client,
    /// The newest job of the history seen; `None` until the first look.
    seen: Option<i32>,
    /// The stopped jobs told of, while they are still stopped.
    stopped: HashSet<i32>,
    /// The jobs not done at the last look: one of them ending is news even with an id below `seen`
    /// (a long job that finishes after a newer short one, a stopped job that is resumed).
    active: HashSet<i32>,
    /// When the last look was.
    last: Option<Instant>,
}

impl Watch {
    pub fn new(client: Client) -> Self {
        Watch {
            client,
            seen: None,
            stopped: HashSet::new(),
            active: HashSet::new(),
            last: None,
        }
    }

    /// A look when one is due: every [`INTERVAL`] seconds while jobs are not done, else every
    /// [`IDLE_INTERVAL`]; none at all while CUPS' socket is absent, so as not to start `cupsd`.
    pub fn tick(&mut self) -> Result<Vec<Told>, Error> {
        self.tick_at(Instant::now())
    }

    /// [`Self::tick`] at the instant `now`.
    pub fn tick_at(&mut self, now: Instant) -> Result<Vec<Told>, Error> {
        let wait = if self.active.is_empty() { IDLE_INTERVAL } else { 0 };
        // the timer fires a little after each [`INTERVAL`]: the tick that is a whole wait from the
        // last look is due, not the one after it
        let due = (self.last).is_none_or(|last| {
            now.saturating_duration_since(last) + Duration::from_secs(1) >= Duration::from_secs(wait)
        });
        if !due || !self.client.socket_present() {
            return Ok(Vec::new());
        }
        self.last = Some(now);
        self.look()
    }

    /// One look: the jobs that ended, failed or stopped since the last. CUPS not there is nothing to
    /// tell (and nothing learned); any other failure is the caller's to ignore until the next look.
    pub fn look(&mut self) -> Result<Vec<Told>, Error> {
        let (ended, waiting) = match (
            self.client.user_jobs("completed", HISTORY),
            self.client.user_jobs("not-completed", HISTORY),
        ) {
            (Ok(ended), Ok(waiting)) => (ended, waiting),
            (Err(Error::Absent), _) | (_, Err(Error::Absent)) => return Ok(Vec::new()),
            (Err(error), _) | (_, Err(error)) => return Err(error),
        };
        // CUPS' `my-jobs` is trusted for little: the user is checked here too
        let mine = |job: &Job| job.user == self.client.user();
        let (ended, waiting): (Vec<Job>, Vec<Job>) = (
            ended.into_iter().filter(mine).collect(),
            waiting.into_iter().filter(mine).collect(),
        );
        let active_now: HashSet<i32> = waiting.iter().map(|job| job.id).collect();
        let stopped_now: HashSet<i32> = waiting
            .iter()
            .filter(|job| job.state == JobState::Stopped)
            .map(|job| job.id)
            .collect();
        let Some(seen) = self.seen else {
            // the first look: what is already there is not news
            self.seen = Some(ended.iter().map(|job| job.id).max().unwrap_or(0));
            self.stopped = stopped_now;
            self.active = active_now;
            return Ok(Vec::new());
        };
        let mut told = Vec::new();
        for job in ended
            .iter()
            .filter(|job| job.id > seen || self.active.contains(&job.id))
        {
            let outcome = match job.state {
                JobState::Completed => Outcome::Done,
                JobState::Aborted => Outcome::Failed,
                JobState::Canceled if job.reasons.iter().any(|r| r == "job-canceled-at-device") => {
                    Outcome::CanceledAtPrinter
                }
                _ => continue,
            };
            told.push(self.told_of(job, outcome));
        }
        for job in waiting
            .iter()
            .filter(|job| job.state == JobState::Stopped && !self.stopped.contains(&job.id))
        {
            told.push(self.told_of(job, Outcome::Stopped));
        }
        self.seen = Some(
            ended
                .iter()
                .map(|job| job.id)
                .max()
                .map_or(seen, |new| new.max(seen)),
        );
        self.stopped = stopped_now;
        self.active = active_now;
        told.sort_by_key(|t| t.id);
        Ok(told)
    }
}

impl Watch {
    /// `job` told of. A job the list gives no name is asked for it: CUPS answers a list from a
    /// lighter record for a job it has dropped from memory, and the record can lack the name.
    fn told_of(&self, job: &Job, outcome: Outcome) -> Told {
        let name = match job.name.trim().is_empty() {
            true => (self.client.job_name(&job.printer, job.id)).unwrap_or_default(),
            false => job.name.clone(),
        };
        Told {
            id: job.id,
            printer: job.printer.clone(),
            name,
            outcome,
        }
    }
}

/// What a look says, or nothing when it failed or panicked: the watch goes on.
pub fn quietly(look: impl FnOnce() -> Result<Vec<Told>, Error>) -> Vec<Told> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(look))
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default()
}

/// Posts the Aviso of `told` on the session bus.
pub async fn post(session: &gio::DBusConnection, told: &Told) {
    let (summary, body) = told.texts();
    let args = (
        "Koema Shell",
        0u32,
        ICON,
        summary,
        body,
        Vec::<String>::new(),
        std::collections::HashMap::<String, Variant>::new(),
        -1i32,
    )
        .to_variant();
    let sent = session
        .call_future(
            Some(NAME),
            PATH,
            NAME,
            "Notify",
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            NOTIFY_TIMEOUT_MS,
        )
        .await;
    if let Err(error) = sent {
        eprintln!("{} {error}", gettext("Koema Shell: impressoras:"));
    }
}

/// The watch running: a look every [`INTERVAL`] seconds, off the main loop, an Aviso for each job
/// told of. Dropping it stops it.
pub struct Notice(Rc<Cell<bool>>);

impl Notice {
    pub fn start(session: &gio::DBusConnection, client: Client) -> Self {
        let stopped = Rc::new(Cell::new(false));
        let ended = stopped.clone();
        let watch = Rc::new(RefCell::new(Some(Watch::new(client))));
        let session = session.clone();
        glib::timeout_add_seconds_local(INTERVAL, move || {
            if ended.get() {
                return glib::ControlFlow::Break;
            }
            // a look still out (CUPS stalled) is not asked twice
            let Some(mut taken) = watch.borrow_mut().take() else {
                return glib::ControlFlow::Continue;
            };
            let (watch, session) = (watch.clone(), session.clone());
            glib::spawn_future_local(async move {
                let looked = gio::spawn_blocking(move || {
                    let told = quietly(|| taken.tick());
                    (taken, told)
                })
                .await;
                if let Ok((back, told)) = looked {
                    *watch.borrow_mut() = Some(back);
                    for told in told {
                        post(&session, &told).await;
                    }
                }
            });
            glib::ControlFlow::Continue
        });
        Self(stopped)
    }
}

impl Drop for Notice {
    fn drop(&mut self) {
        self.0.set(true);
    }
}
