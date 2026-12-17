//! The one calendar every place that shows it shares: the file, the time it is read at, the next
//! event, and who is told when any of them changes. The Painel, the Widget of the Ilha and the
//! clock of the Barra de Tarefas each listen; one [`Alarm`] wakes it when the next event's text or
//! its being shown is due to change, or the next reminder is due, so nothing asks again and again.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    path::PathBuf,
    rc::{Rc, Weak},
    time::Duration,
};

use glib::{DateTime, TimeSpan, TimeZone};
use koema_config::shell::Clock;

use super::{
    reminders::{self, Notice, Told},
    upcoming::{Upcoming, upcoming, wake_at},
};
use crate::{
    boottime::{self, Alarm},
    events::{system::Calendar, time::Date},
};

/// The environment variable that moves the calendar's clock for a test or a photograph: an
/// ISO 8601 time, which the clock then reads as "now" and goes on from.
pub const NOW_VARIABLE: &str = "KOEMA_CALENDAR_NOW";

/// The time the calendar is read at.
#[derive(Clone)]
pub struct Now {
    read: Rc<dyn Fn() -> DateTime>,
    /// How far the system's clock is moved, in microseconds; 0 when it is not.
    offset: i64,
}

/// The system's clock, moved on by what a test moved the boot clock by: a machine that sleeps for
/// an hour wakes with both an hour on. Nothing in a real session.
fn system() -> DateTime {
    let now = DateTime::now_local().expect("the system clock is readable");
    match boottime::skew() {
        skew if skew.is_zero() => now,
        skew => now
            .add(TimeSpan::from_microseconds(skew.as_micros() as i64))
            .expect("a time near the system's is within GLib's years"),
    }
}

impl Now {
    /// The system's clock.
    pub fn system() -> Now {
        Now {
            read: Rc::new(system),
            offset: 0,
        }
    }

    /// The system's clock moved so that it reads `at` now, and going on from there.
    pub fn shifted_to(at: &DateTime) -> Now {
        let offset = at.difference(&system()).as_microseconds();
        Now {
            read: Rc::new(move || {
                system()
                    .add(TimeSpan::from_microseconds(offset))
                    .expect("a time near the system's is within GLib's years")
            }),
            offset,
        }
    }

    /// [`Now::shifted_to`] the time `NOW_VARIABLE` names, or the system's clock when there is none.
    pub fn from_environment() -> Now {
        std::env::var(NOW_VARIABLE)
            .ok()
            .and_then(|text| DateTime::from_iso8601(&text, Some(&TimeZone::local())).ok())
            .map_or_else(Now::system, |at| Now::shifted_to(&at))
    }

    /// A clock that says whatever `read` says: for a test that moves the time by hand.
    pub fn by_hand(read: impl Fn() -> DateTime + 'static) -> Now {
        Now {
            read: Rc::new(read),
            offset: 0,
        }
    }

    pub fn get(&self) -> DateTime {
        (self.read)()
    }

    /// How far ahead of the system's clock this one is; `None` for the system's own.
    pub fn offset(&self) -> Option<TimeSpan> {
        let moved = self.offset + boottime::skew().as_micros() as i64;
        (moved != 0).then(|| TimeSpan::from_microseconds(moved))
    }
}

/// The day of `time` on its own clock.
pub fn day_of(time: &DateTime) -> Date {
    Date {
        year: time.year(),
        month: time.month() as u8,
        day: time.day_of_month() as u8,
    }
}

#[derive(Default)]
struct State {
    upcoming: Option<Upcoming>,
    today: Option<Date>,
}

type Listener = Rc<dyn Fn() -> bool>;

/// How a reminder is told: with what to say, and a function to call, whenever, with whether it
/// was told.
type Post = Rc<dyn Fn(Notice, Box<dyn FnOnce(bool)>)>;

/// Where and when the reminders were last looked at.
struct Looked {
    at: i64,
    /// The machine's zone and how far it was from UTC: either changing moves the reminders of an
    /// event with no zone or of a whole day.
    zone: (String, i64),
}

/// What the telling of reminders keeps.
struct Watch {
    post: Post,
    told: Told,
    /// The reminders being told of: the person is not yet known to have heard.
    posting: BTreeSet<(i64, String)>,
    /// The instant of the next reminder, as of the last look.
    next: Option<i64>,
    looked: Option<Looked>,
    /// Look again at the next opportunity: the events changed, or a reminder could not be told.
    dirty: bool,
    /// The next look is of events the person has just written here: what is already late in them
    /// is theirs to know, and is not told.
    quiet: bool,
}

pub struct Source {
    calendar: Rc<Calendar>,
    now: Now,
    clock: Rc<dyn Fn() -> Clock>,
    state: RefCell<State>,
    listeners: RefCell<Vec<(u64, Listener)>>,
    last_id: Cell<u64>,
    alarm: Alarm,
    /// Set by [`Source::remind`]; the reminders are not looked at before.
    watch: Rc<RefCell<Option<Watch>>>,
}

impl Source {
    /// Opens the calendar file at `path`; `clock` is the format of the clock of the Barra de
    /// Tarefas, which the times in the texts follow.
    pub fn start(path: PathBuf, now: Now, clock: impl Fn() -> Clock + 'static) -> Rc<Source> {
        let source = Rc::new_cyclic(|weak: &Weak<Source>| {
            let (changed, rings) = (weak.clone(), weak.clone());
            Source {
                calendar: Calendar::open(path, move || {
                    if let Some(source) = changed.upgrade() {
                        source.changed();
                    }
                }),
                now,
                clock: Rc::new(clock),
                state: RefCell::default(),
                listeners: RefCell::default(),
                last_id: Cell::new(0),
                watch: Rc::default(),
                alarm: Alarm::new(move || {
                    if let Some(source) = rings.upgrade() {
                        source.tick();
                    }
                }),
            }
        });
        source.refresh();
        source
    }

    pub fn calendar(&self) -> &Calendar {
        &self.calendar
    }

    /// The time, as the calendar reads it.
    pub fn now(&self) -> DateTime {
        self.now.get()
    }

    pub fn clock(&self) -> Clock {
        (self.clock)()
    }

    /// The next event, when it is near enough to show.
    pub fn upcoming(&self) -> Option<Upcoming> {
        self.state.borrow().upcoming.clone()
    }

    /// Calls `listener` at each change of the events, of the next event and of the day, until it
    /// says it is not wanted any more by returning false.
    pub fn listen(&self, listener: impl Fn() -> bool + 'static) {
        let id = self.last_id.get() + 1;
        self.last_id.set(id);
        self.listeners.borrow_mut().push((id, Rc::new(listener)));
    }

    /// Looks at the time again, at each turn of the minute and when the clock's format or the
    /// machine's zone change: tells the listeners if the next event or the day is another.
    pub fn tick(&self) {
        if self.refresh() {
            self.tell();
        }
    }

    /// The events changed, by the Painel or by whoever wrote the file.
    fn changed(&self) {
        if let Some(watch) = self.watch.borrow_mut().as_mut() {
            // a reminder that was due before this, and not looked at yet or not told, is still
            // waiting: then the look is the usual one
            let now = self.now.get().to_unix();
            let waiting = watch.dirty || watch.next.is_some_and(|next| next <= now);
            watch.quiet = self.calendar.edited_here() && !waiting;
            watch.dirty = true;
        }
        self.refresh();
        self.tell();
    }

    /// Tells the person of the reminders of the events, those due now and each one that comes due
    /// from now on, once: `post` is called, on the main loop, with what to say, and a function to
    /// call, when it is known, with whether it was said (one that was not is tried again at the
    /// next turn of the minute; one that is never answered is not tried again in this run). What was told of is kept in `memory`, so that a Shell that starts
    /// again does not tell of it twice; none keeps it for this run only.
    pub fn remind(&self, memory: Option<PathBuf>, post: impl Fn(Notice, Box<dyn FnOnce(bool)>) + 'static) {
        *self.watch.borrow_mut() = Some(Watch {
            post: Rc::new(post),
            told: Told::open(memory),
            posting: BTreeSet::new(),
            next: None,
            looked: None,
            dirty: true,
            quiet: false,
        });
        self.tick();
    }

    /// Looks at the reminders, when something says they may have changed, and tells of the due
    /// ones. The instant of the next one, as of the last look.
    fn look_at_reminders(&self, now: &DateTime) -> Option<i64> {
        let instant = now.to_unix();
        let zone = (
            now.timezone().identifier().to_string(),
            now.utc_offset().as_seconds(),
        );
        let (mut due, post) = (Vec::new(), self.watch.borrow().as_ref()?.post.clone());
        let next = {
            let mut guard = self.watch.borrow_mut();
            let watch = guard.as_mut()?;
            // the clock set back, a new zone, the instant gone by, or events that changed
            let again = std::mem::take(&mut watch.dirty)
                || watch
                    .looked
                    .as_ref()
                    .is_none_or(|looked| looked.at > instant || looked.zone != zone)
                || watch.next.is_some_and(|next| instant >= next);
            if again {
                let (store, local) = (self.calendar.store(), now.timezone());
                due = reminders::due(&store, instant, &local, &watch.told);
                due.retain(|reminder| {
                    !watch
                        .posting
                        .contains(&(reminder.at, reminder.occurrence.id.uid.clone()))
                });
                if std::mem::take(&mut watch.quiet) {
                    for reminder in due.drain(..) {
                        watch.told.add(reminder.at, &reminder.occurrence.id.uid, instant);
                    }
                }
                watch.next = reminders::next_at(&store, instant, &local);
                watch.looked = Some(Looked { at: instant, zone });
                for reminder in &due {
                    watch
                        .posting
                        .insert((reminder.at, reminder.occurrence.id.uid.clone()));
                }
            }
            watch.next
        };
        for reminder in due {
            let key = (reminder.at, reminder.occurrence.id.uid.clone());
            let watch = self.watch.clone();
            let done = move |told: bool| {
                if let Some(watch) = watch.borrow_mut().as_mut() {
                    watch.posting.remove(&key);
                    if told {
                        watch.told.add(key.0, &key.1, instant);
                    } else {
                        watch.dirty = true;
                    }
                }
            };
            post(reminders::notice(&reminder, now, self.clock()), Box::new(done));
        }
        next
    }

    /// Asks for the next event, and sets the alarm for when the answer may change. Whether what
    /// is shown is now another.
    fn refresh(&self) -> bool {
        let now = self.now.get();
        let (instant, today) = (now.to_unix(), day_of(&now));
        let next = self.calendar.store().next(&now, self.clock());
        let shown = upcoming(next.as_ref(), instant, today);
        // one alarm, for whichever is first: the text of the next event changing, or a reminder
        let wake = [wake_at(next.as_ref(), instant), self.look_at_reminders(&now)]
            .into_iter()
            .flatten()
            .min();
        let wait = wake.map(|at| Duration::from_secs((at - instant).max(0) as u64));
        self.alarm.set(wait.map(|wait| boottime::now() + wait));
        let mut state = self.state.borrow_mut();
        let changed = state.upcoming != shown || state.today != Some(today);
        *state = State {
            upcoming: shown,
            today: Some(today),
        };
        changed
    }

    fn tell(&self) {
        let listeners: Vec<(u64, Listener)> = self.listeners.borrow().clone();
        let gone: Vec<u64> = listeners
            .iter()
            .filter(|(_, listener)| !listener())
            .map(|(id, _)| *id)
            .collect();
        if !gone.is_empty() {
            self.listeners.borrow_mut().retain(|(id, _)| !gone.contains(id));
        }
    }
}
