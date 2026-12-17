//! The one piece of the weather that touches the machine: the HTTP client, the files and the
//! timers. What to ask and when is [`super::updater`]'s, what an answer says is
//! [`super::forecast`]'s and [`super::city`]'s; this keeps the three and the files in step.
//!
//! Everything runs on the main thread, on GLib's main loop (the thread's own, when it has one):
//! the requests are asynchronous and the files are a few kilobytes, so nothing here waits and
//! the Ilha is never held by a slow or dead network.
//!
//! How the interface uses it:
//!
//! - One [`Service`] for the Shell, made with [`Service::start`] and [`Settings::for_shell`];
//!   `changed` runs on the main loop, later and never inside a call of the service, each time
//!   what [`Service::state`] says may have changed (an answer, a failure, the configuration).
//!   Keep it; clones are the same service.
//! - A Widget on the Ilha, and the Painel while it is open, each take a [`Watch`] with
//!   [`Service::watch`] and keep it as long as they show the weather (a Widget while it is on the
//!   Ilha, the Painel while it is open). While none is held nothing is asked of anyone. With no
//!   city chosen nothing is asked either, whoever watches.
//! - Draw [`Service::state`] with [`Service::units`]: [`super::state::State::short_text`] and
//!   [`super::state::State::icon`] for the Widget, the forecast in it
//!   ([`super::forecast::Forecast::upcoming_hours`], [`super::forecast::Forecast::hour_label`])
//!   for the Painel. [`super::state::State::NoCity`] is the Widget that invites to choose a city.
//!   The button of the Painel that asks again is [`Service::refresh`], and it is on while
//!   [`Service::refresh_in`] says zero.
//! - Choosing a city: [`Service::search`] with the text the person typed, once they stopped
//!   typing, gives the list ([`koema_config::weather::City::label`] for each); the one they pick
//!   goes to [`Service::choose_city`], which writes `weather.toml` and asks for its forecast
//!   at once. A search sends the typed text, the session's language and nothing else, to
//!   [`super::SEARCH_HOST`]; the forecast sends the rounded coordinates of the chosen city, to
//!   [`super::FORECAST_HOST`]. [`super::CREDIT`] and the licence go wherever the weather shows.
//! - [`Service::config_errors`] says why `weather.toml` is not read, when it is not (the city
//!   then stays as it was); [`Service::network_changed`] tells the return of the network, and
//!   [`Service::check`] anything else that may have made the forecast old (the screen
//!   unlocked, say): they ask only if a request is due.
//!
//! The forecast is kept in the cache file ([`super::cache`]) after each answer and shown at
//! once on the next start, marked old when it is. A change of the city, by [`Service::choose_city`]
//! or by the file, deletes it.

use std::{
    cell::{Cell, Ref, RefCell},
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::Duration,
};

use gio::prelude::*;
use koema_config::{
    FileError, Model,
    weather::{City, Weather, save_city},
};

use super::{
    Endpoints, cache, city as cities,
    fetch::{FetchError, Get, Outcome},
    forecast,
    place::Place,
    state::{Problem, State},
    units::{self, System},
    updater::{Finished, Updater},
};
use crate::boottime;

pub mod soup;

/// How long after the last sign of a change to `weather.toml` it is read again: an editor that
/// writes in pieces is waited for.
const SETTLE: Duration = koema_config::SAVE_SETTLE;

/// What the weather needs of the machine. [`Settings::for_shell`] is the Shell's; a test gives its
/// own folders, clock and client.
pub struct Settings {
    /// The folder of `weather.toml`.
    pub config_dir: PathBuf,
    /// The cache file; none keeps nothing.
    pub cache_file: Option<PathBuf>,
    pub endpoints: Endpoints,
    pub client: Rc<dyn Get>,
    /// The clock the policy runs on: it never goes back and goes on while the machine sleeps
    /// ([`boottime::now`]).
    pub clock: Rc<dyn Fn() -> Duration>,
    /// The date, in seconds since 1970 UTC: only to stamp the cache file.
    pub wall: Rc<dyn Fn() -> i64>,
    /// The session's language, such as `pt_BR.UTF-8`: the language the search asks in.
    pub locale: Option<String>,
    /// The locale that says the units when the file says `auto`
    /// ([`units::session_measurement_locale`]).
    pub measurement: Option<String>,
}

impl Settings {
    /// The Shell's: the user's folders, the service itself, the system's proxy and TLS, the
    /// clock that does not stop in sleep.
    pub fn for_shell() -> Self {
        Self {
            config_dir: koema_config::dir(),
            cache_file: cache::default_path(),
            endpoints: Endpoints::default(),
            client: Rc::new(soup::Client::new()),
            clock: Rc::new(boottime::now),
            wall: Rc::new(|| glib::real_time() / 1_000_000),
            locale: units::session_locale(),
            measurement: units::session_measurement_locale(),
        }
    }
}

/// The forecast request in flight.
struct Request {
    id: u64,
    cancel: gio::Cancellable,
}

struct Inner {
    settings: Settings,
    config: RefCell<Weather>,
    errors: RefCell<Vec<FileError>>,
    updater: RefCell<Updater>,
    request: RefCell<Option<Request>>,
    /// The cancellable of the search going on, if one is.
    search: RefCell<Option<gio::Cancellable>>,
    /// The wake-up for the next request.
    alarm: boottime::Alarm,
    monitors: RefCell<Vec<gio::FileMonitor>>,
    settle: RefCell<Option<glib::JoinHandle<()>>>,
    notifying: Cell<bool>,
    changed: Box<dyn Fn(&Service)>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(request) = self.request.get_mut().take() {
            request.cancel.cancel();
        }
        if let Some(search) = self.search.get_mut().take() {
            search.cancel();
        }
        if let Some(settle) = self.settle.get_mut().take() {
            settle.abort();
        }
        for monitor in self.monitors.get_mut().drain(..) {
            monitor.cancel();
        }
    }
}

/// The weather of the chosen city. Cloning gives the same service.
#[derive(Clone)]
pub struct Service(Rc<Inner>);

/// Somebody is looking at the weather. Dropping it, the last one stops all new asking (a request
/// already on its way is let finish, and its answer kept).
pub struct Watch(Service);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.0.updater.borrow_mut().release();
        self.0.arm();
    }
}

/// A search for a city that is going on. Dropping it ends the request, and its answer is not
/// given.
pub struct Search(gio::Cancellable);

impl Drop for Search {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Service {
    /// Reads `weather.toml` and the cache file and watches the first. Nothing is asked of anyone
    /// until somebody has a [`Watch`] and a city is chosen.
    pub fn start(settings: Settings, changed: impl Fn(&Service) + 'static) -> Service {
        let inner = Rc::new_cyclic(|weak: &Weak<Inner>| {
            let woken = weak.clone();
            Inner {
                alarm: boottime::Alarm::new(move || {
                    if let Some(inner) = woken.upgrade() {
                        let service = Service(inner);
                        service.poll();
                        service.notify();
                    }
                }),
                settings,
                config: RefCell::default(),
                errors: RefCell::default(),
                updater: RefCell::default(),
                request: RefCell::default(),
                search: RefCell::default(),
                monitors: RefCell::default(),
                settle: RefCell::default(),
                notifying: Cell::new(false),
                changed: Box::new(changed),
            }
        });
        let service = Service(inner);
        service.read_config();
        service.read_cache();
        service.watch_config();
        service
    }

    /// Where the weather is. Do not hold what it borrows across a call that changes the service.
    pub fn state(&self) -> State {
        let now = (self.0.settings.clock)();
        self.0.updater.borrow().state(now)
    }

    /// The units to write the numbers in: the file's, or the session's.
    pub fn units(&self) -> System {
        units::resolve(
            self.0.config.borrow().units,
            self.0.settings.measurement.as_deref(),
        )
    }

    /// The city chosen; none when there is none, which is also when `weather.toml` does not read
    /// and none was in force.
    pub fn city(&self) -> Option<City> {
        self.0.config.borrow().city()
    }

    /// Why `weather.toml` is not read, or a key of it not valid: each with its file and line.
    pub fn config_errors(&self) -> Ref<'_, Vec<FileError>> {
        self.0.errors.borrow()
    }

    /// Looks at the weather. The first look, with a city chosen and no forecast that is still
    /// new, asks for it; opening and closing a Painel never asks more than the 30 minutes allow.
    pub fn watch(&self) -> Watch {
        self.0.updater.borrow_mut().acquire();
        self.poll();
        Watch(self.clone())
    }

    /// The network came back (`online`) or went away: a return asks at once if a request was
    /// waiting only for it.
    pub fn network_changed(&self, online: bool) {
        self.0.updater.borrow_mut().network_changed(online);
        self.poll();
        self.notify();
    }

    /// Asks for a new forecast now, for the button of the Painel: whether it was allowed. It is
    /// not within a minute of the last request, nor in the wait the service asked for with a 429
    /// ([`Service::refresh_in`] says when it is), nor while a request is in flight; it needs a
    /// [`Watch`] and a city. The answer comes as any other, through `changed`.
    pub fn refresh(&self) -> bool {
        let now = (self.0.settings.clock)();
        let allowed = self.0.updater.borrow_mut().refresh(now);
        if allowed {
            self.poll();
        }
        self.notify();
        allowed
    }

    /// How long until [`Service::refresh`] is allowed, zero when it is now; none when there is
    /// nothing to refresh (no city, nobody looking) or a request is in flight.
    pub fn refresh_in(&self) -> Option<Duration> {
        let now = (self.0.settings.clock)();
        self.0.updater.borrow().refresh_in(now)
    }

    /// Whether a request for the forecast is in flight.
    pub fn asking(&self) -> bool {
        self.0.updater.borrow().asking()
    }

    /// Asks if a request is due: for whatever may have made the forecast old that the clock
    /// does not tell (the clock does go on while the machine sleeps, and wakes it on time).
    pub fn check(&self) {
        self.poll();
        self.notify();
    }

    /// Chooses `city`: writes it to `weather.toml` (the comments and keys the file has stay) and
    /// asks for its forecast at once if somebody looks. A file that is not TOML is not written
    /// over, and says so.
    pub fn choose_city(&self, city: &City) -> Result<(), FileError> {
        save_city(&self.config_file(), city)?;
        self.reload_config();
        Ok(())
    }

    /// Searches the cities for the name `text` (the session's language is sent with it). `done`
    /// runs on the main loop, once, with the list (empty when none, or when `text` is too short
    /// to ask for) or the problem, unless the [`Search`] is dropped first. A new search ends the
    /// one before.
    pub fn search(&self, text: &str, done: impl FnOnce(Result<Vec<City>, Problem>) + 'static) -> Search {
        let cancel = gio::Cancellable::new();
        if let Some(before) = self.0.search.borrow_mut().replace(cancel.clone()) {
            before.cancel();
        }
        let language = units::language_code(self.0.settings.locale.as_deref());
        let Some(url) = cities::url(&self.0.settings.endpoints.search, text, &language) else {
            // nothing to ask: the empty list, but not before the call returns
            let cancelled = cancel.clone();
            glib::MainContext::ref_thread_default().spawn_local(async move {
                if !cancelled.is_cancelled() {
                    done(Ok(Vec::new()));
                }
            });
            return Search(cancel);
        };
        let cancelled = cancel.clone();
        self.0.settings.client.get(
            &url,
            &cancel,
            Box::new(move |outcome| {
                if cancelled.is_cancelled() {
                    return;
                }
                done(match outcome {
                    Ok(bytes) => cities::parse(&bytes).map_err(|error| {
                        eprintln!(
                            "koema-shell: weather: the list of cities is not what the service sends: {error}"
                        );
                        Problem::BadResponse
                    }),
                    Err(error) => Err(Problem::of(&error).unwrap_or(Problem::Unreachable)),
                });
            }),
        );
        Search(cancel)
    }

    fn config_file(&self) -> PathBuf {
        self.0.settings.config_dir.join(Weather::FILE)
    }

    /// Reads `weather.toml` on top of what is in force; says whether anything changed.
    fn read_config(&self) -> bool {
        let in_force = self.0.config.borrow().clone();
        let loaded = koema_config::load(&self.0.settings.config_dir, &in_force);
        let moved = loaded.config != in_force || *self.0.errors.borrow() != loaded.errors;
        if *self.0.errors.borrow() != loaded.errors {
            for error in &loaded.errors {
                eprintln!("koema-shell: {error}");
            }
        }
        *self.0.config.borrow_mut() = loaded.config;
        *self.0.errors.borrow_mut() = loaded.errors;
        self.apply_city();
        moved
    }

    /// The configuration was read again: the city is the one it says.
    fn reload_config(&self) {
        if self.read_config() {
            self.poll();
            self.notify();
        }
    }

    /// Makes the place the one of the city in force. Another place ends the request in flight
    /// and the cache of the one before.
    fn apply_city(&self) {
        let place = self.0.config.borrow().city().as_ref().and_then(Place::of);
        let before = self.0.updater.borrow().wanted();
        if place == before {
            return;
        }
        let cancelled = self.0.updater.borrow_mut().set_place(place);
        if let Some(id) = cancelled
            && let Some(request) = self.0.request.borrow_mut().take_if(|request| request.id == id)
        {
            request.cancel.cancel();
        }
        if before.is_some()
            && let Some(file) = &self.0.settings.cache_file
        {
            let _ = fs::remove_file(file);
        }
    }

    /// The cache file, for the place wanted.
    fn read_cache(&self) {
        let Some(file) = &self.0.settings.cache_file else {
            return;
        };
        let Some(wanted) = self.0.updater.borrow().wanted() else {
            // no city, no reason to keep where the last one was
            let _ = fs::remove_file(file);
            return;
        };
        let wall = (self.0.settings.wall)();
        let cached = fs::read(file).ok().and_then(|bytes| cache::decode(&bytes, wall));
        match cached {
            Some(cached) if cached.place == wanted => {
                let now = (self.0.settings.clock)();
                self.0
                    .updater
                    .borrow_mut()
                    .hold(cached.place, cached.forecast, cached.age, now);
            }
            // of another city, or not a cache: gone
            _ => {
                let _ = fs::remove_file(file);
            }
        }
    }

    fn watch_config(&self) {
        let weak = Rc::downgrade(&self.0);
        let files = koema_config::watched(self.config_file());
        let mut monitors = Vec::new();
        for file in files {
            match gio::File::for_path(&file).monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
            {
                Ok(monitor) => {
                    let weak = weak.clone();
                    monitor.connect_changed(move |_, _, _, _| {
                        if let Some(inner) = weak.upgrade() {
                            Service(inner).settle();
                        }
                    });
                    monitors.push(monitor);
                }
                Err(error) => eprintln!("koema-shell: {} is not watched: {error}", file.display()),
            }
        }
        *self.0.monitors.borrow_mut() = monitors;
    }

    /// Something moved the file: read it again once it has been quiet for a moment.
    fn settle(&self) {
        if let Some(timer) = self.0.settle.borrow_mut().take() {
            timer.abort();
        }
        let weak = Rc::downgrade(&self.0);
        let timer = glib::MainContext::ref_thread_default().spawn_local(async move {
            glib::timeout_future(SETTLE).await;
            if let Some(inner) = weak.upgrade() {
                inner.settle.borrow_mut().take();
                Service(inner).reload_config();
            }
        });
        *self.0.settle.borrow_mut() = Some(timer);
    }

    /// Starts the request that is due, if one is, and sets the wake-up for the next.
    fn poll(&self) {
        let now = (self.0.settings.clock)();
        let permit = self.0.updater.borrow_mut().start(now);
        if let Some(permit) = permit {
            let url = forecast::url(&self.0.settings.endpoints.forecast, permit.place);
            let cancel = gio::Cancellable::new();
            *self.0.request.borrow_mut() = Some(Request {
                id: permit.id,
                cancel: cancel.clone(),
            });
            let weak = Rc::downgrade(&self.0);
            self.0.settings.client.get(
                &url,
                &cancel,
                Box::new(move |outcome| {
                    if let Some(inner) = weak.upgrade() {
                        Service(inner).answered(permit.id, outcome);
                    }
                }),
            );
        }
        self.arm();
    }

    /// The wake-up is set to the instant the next request is due, on the boot clock, which the
    /// alarm rings on even if the machine slept past it.
    fn arm(&self) {
        let now = (self.0.settings.clock)();
        let at = self
            .0
            .updater
            .borrow()
            .next(now)
            .map(|due| boottime::now() + due.saturating_sub(now));
        self.0.alarm.set(at);
    }

    fn answered(&self, id: u64, outcome: Outcome) {
        let now = (self.0.settings.clock)();
        self.0.request.borrow_mut().take_if(|request| request.id == id);
        let finished = self
            .0
            .updater
            .borrow_mut()
            .finish(id, outcome.as_ref().map(Vec::as_slice), now);
        match finished {
            Finished::Ignored => {
                // a request that was ended: what ended it has set what comes next
                if matches!(outcome, Err(FetchError::Cancelled)) {
                    return;
                }
            }
            Finished::Updated => self.keep(),
            Finished::Failed(_) => {}
        }
        self.poll();
        self.notify();
    }

    /// Writes the forecast held to the cache file. A cache that cannot be written is only a
    /// cache that is not there.
    fn keep(&self) {
        let Some(file) = &self.0.settings.cache_file else {
            return;
        };
        let now = (self.0.settings.clock)();
        let updater = self.0.updater.borrow();
        let (Some(place), Some((forecast, _))) = (updater.wanted(), updater.held(now)) else {
            return;
        };
        let text = cache::encode(place, forecast, (self.0.settings.wall)());
        if let Err(error) = write_atomic(file, text.as_bytes()) {
            eprintln!(
                "koema-shell: the weather is not kept in {}: {error}",
                file.display()
            );
        }
    }

    /// Runs `changed` on the main loop, once, whatever the number of calls before it ran.
    fn notify(&self) {
        if self.0.notifying.replace(true) {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        glib::MainContext::ref_thread_default().spawn_local(async move {
            if let Some(inner) = weak.upgrade() {
                inner.notifying.set(false);
                (inner.changed)(&Service(inner.clone()));
            }
        });
    }
}

/// Writes `bytes` to `path` all at once or not at all: a file next to it, renamed over it. No
/// `fsync`, which would hold the main loop for as long as a busy disk takes: a cache that a crash
/// leaves cut short is read as no cache. The file is for its owner only: it says about where the
/// person is.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let temporary = path.with_extension("json.new");
    let written = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(bytes)?;
        fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}
