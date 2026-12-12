//! The brightness of external monitors, over the cable (DDC/CI), through the program
//! `ddcutil`: what it reports is read here, and [`Source`] runs it, one process at a time and
//! never on the main loop's time, since each run takes some tenths of a second.
//!
//! The program is the caller's: the shell passes `ddcutil`, tests a program of their own, so
//! that no test writes to a real monitor. Only lines that both ddcutil 2.2 and 3.0
//! print are relied on.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::OsStr,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gio::prelude::*;

use super::Backlight;

/// A monitor that answers over the cable, as `ddcutil detect --terse` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    /// The number of its I2C bus, which is how the program is told which monitor.
    pub bus: u32,
    /// Its connector, as `DP-1`; empty when the program does not say.
    pub connector: String,
    /// Its model, from the monitor itself; empty when the program does not say.
    pub model: String,
}

/// The monitors of `ddcutil detect --terse` that answer: a block that starts with `Display N`.
/// One that starts otherwise (`Invalid display`, for a monitor without DDC/CI or with it turned
/// off in its own menu) is skipped, as is a block without a bus.
pub fn displays(report: &str) -> Vec<Display> {
    let mut found: Vec<Display> = Vec::new();
    // whether the block being read is of a monitor that answers, and has its bus yet
    let (mut answers, mut open) = (false, false);
    for line in report.lines() {
        if !line.starts_with(char::is_whitespace) {
            answers = line
                .trim()
                .strip_prefix("Display ")
                .is_some_and(|n| n.trim().parse::<u32>().is_ok());
            open = false;
            continue;
        }
        let Some((key, value)) = line.trim().split_once(':') else {
            continue;
        };
        let value = value.trim();
        match (answers, key.trim()) {
            (true, "I2C bus") => {
                let bus = value
                    .strip_prefix("/dev/i2c-")
                    .and_then(|bus| bus.parse::<u32>().ok());
                open = bus.is_some();
                found.extend(bus.map(|bus| Display {
                    bus,
                    connector: String::new(),
                    model: String::new(),
                }));
            }
            // `card1-DP-1`: without the card
            (true, "DRM connector") if open => {
                let connector = value.split_once('-').filter(|(card, _)| card.starts_with("card"));
                found.last_mut().unwrap().connector =
                    connector.map_or(value, |(_, connector)| connector).to_owned();
            }
            // maker, model and serial number
            (true, "Monitor") if open => {
                found.last_mut().unwrap().model =
                    value.split(':').nth(1).unwrap_or_default().trim().to_owned();
            }
            _ => {}
        }
    }
    found
}

/// The brightness in what `ddcutil getvcp 10 --terse` prints: the one line `VCP 10 C <now>
/// <most>`, of a value that goes from 0 to a maximum that is not 0. Other lines are passed over:
/// the program may say which options it took from its configuration file. Two such lines, or
/// one that does not read so, are no brightness.
pub fn luminance(report: &str) -> Option<(u32, u32)> {
    let mut lines = (report.lines()).filter(|line| line.split_whitespace().take(2).eq(["VCP", "10"]));
    let (line, None) = (lines.next()?, lines.next()) else {
        return None;
    };
    let words: Vec<&str> = line.split_whitespace().collect();
    let ["VCP", "10", "C", now, most] = words[..] else {
        return None;
    };
    let (now, most) = (now.parse::<u32>().ok()?, most.parse::<u32>().ok()?);
    (most > 0 && now <= most).then_some((now, most))
}

/// A monitor and its brightness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    pub display: Display,
    /// In the monitor's own steps, with the arithmetic of the notebook's screen.
    pub light: Backlight,
}

/// What each of `monitors` is called on its row: its model, with the connector when two are
/// of the same model, the connector alone when the model is not known, and its bus at the last.
pub fn labels(monitors: &[Monitor]) -> Vec<String> {
    let same_model = |display: &Display| {
        monitors
            .iter()
            .filter(|other| other.display.model == display.model)
            .count()
            > 1
    };
    (monitors.iter())
        .map(|monitor| {
            let display = &monitor.display;
            match (display.model.is_empty(), display.connector.is_empty()) {
                (false, true) => display.model.clone(),
                (false, false) if !same_model(display) => display.model.clone(),
                (false, false) => format!("{} ({})", display.model, display.connector),
                (true, false) => display.connector.clone(),
                // TRANSLATORS: a monitor of which nothing is known but its number
                (true, true) => gettext("Monitor {n}").replace("{n}", &display.bus.to_string()),
            }
        })
        .collect()
}

/// What waits to be read.
enum Read {
    Detect,
    Luminance(Display),
}

/// `ddcutil`, run for the monitors that answer over the cable. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    program: PathBuf,
    /// How long a run may take before it is killed.
    patience: Duration,
    /// The monitors as last read, by bus.
    monitors: RefCell<Vec<Monitor>>,
    /// Whether a process is running: never two at once on the cable.
    running: Cell<bool>,
    /// The step each monitor is to be set to, by bus: only the last one asked, however many
    /// were asked while a process ran.
    wanted: RefCell<BTreeMap<u32, u32>>,
    /// Whether a reading is under way, from the first run to the last.
    reading: Cell<bool>,
    /// What is still to be read of the reading under way.
    reads: RefCell<VecDeque<Read>>,
    /// The monitors read so far of the reading under way.
    found: RefCell<Vec<Monitor>>,
    /// The monitors set since the reading under way started: what is read of them is older
    /// than what the finger asked, and is not shown.
    touched: RefCell<BTreeSet<u32>>,
    changed: Box<dyn Fn(&Source)>,
}

impl Source {
    /// Nothing is run until [`Source::refresh`]. `changed` is called each time the monitors, or
    /// the brightness of one, change.
    pub fn start(program: PathBuf, patience: Duration, changed: impl Fn(&Source) + 'static) -> Self {
        Self(Rc::new(Inner {
            program,
            patience,
            monitors: RefCell::default(),
            running: Cell::default(),
            wanted: RefCell::default(),
            reading: Cell::default(),
            reads: RefCell::default(),
            found: RefCell::default(),
            touched: RefCell::default(),
            changed: Box::new(changed),
        }))
    }

    /// The monitors that answered when last read, by bus.
    pub fn monitors(&self) -> Vec<Monitor> {
        self.0.monitors.borrow().clone()
    }

    /// Whether something is running or waits to be run.
    pub fn busy(&self) -> bool {
        self.0.running.get() || self.0.reading.get() || !self.0.wanted.borrow().is_empty()
    }

    /// Reads the monitors and the brightness of each, as when the Painel opens; nothing while a
    /// reading is under way.
    pub fn refresh(&self) {
        if self.0.reading.replace(true) {
            return;
        }
        self.0.reads.borrow_mut().push_back(Read::Detect);
        self.pump();
    }

    /// The slider of the monitor on `bus` was moved to `position`, in percent: that brightness
    /// is written, never less than the floor, once the process running is done; of several
    /// asked meanwhile, only the last.
    pub fn slide(&self, bus: u32, position: f64) {
        let step = {
            let mut monitors = self.0.monitors.borrow_mut();
            let Some(monitor) = monitors.iter_mut().find(|monitor| monitor.display.bus == bus) else {
                return;
            };
            // the value kept is the one asked last, written or not yet
            let Some(step) = super::slid(&monitor.light, position) else {
                return;
            };
            monitor.light.value = step;
            step
        };
        self.0.wanted.borrow_mut().insert(bus, step);
        self.0.touched.borrow_mut().insert(bus);
        (self.0.changed)(self);
        self.pump();
    }

    /// Runs what waits, a write before a read, if nothing is running.
    fn pump(&self) {
        if self.0.running.get() {
            return;
        }
        let write = self.0.wanted.borrow_mut().pop_first();
        if let Some((bus, step)) = write {
            let this = self.clone();
            let (bus_text, step_text) = (bus.to_string(), step.to_string());
            // not read back by the program: the row is read again when the Painel opens
            let args = ["--bus", &bus_text, "--noverify", "setvcp", "10", &step_text];
            return self.run(&args, move |output| {
                // it stopped answering: no row for it
                if output.is_none() {
                    (this.0.monitors.borrow_mut()).retain(|monitor| monitor.display.bus != bus);
                    (this.0.changed)(&this);
                }
            });
        }
        let read = self.0.reads.borrow_mut().pop_front();
        match read {
            Some(Read::Detect) => {
                let this = self.clone();
                self.0.found.borrow_mut().clear();
                self.0.touched.borrow_mut().clear();
                self.run(&["detect", "--terse"], move |output| {
                    let displays = output.as_deref().map(displays).unwrap_or_default();
                    if displays.is_empty() {
                        return this.read_done();
                    }
                    (this.0.reads.borrow_mut()).extend(displays.into_iter().map(Read::Luminance));
                });
            }
            Some(Read::Luminance(display)) => {
                let this = self.clone();
                let bus = display.bus.to_string();
                self.run(&["--bus", &bus, "getvcp", "10", "--terse"], move |output| {
                    let light = output
                        .as_deref()
                        .and_then(luminance)
                        .map(|(value, max)| Backlight {
                            name: display.connector.clone(),
                            value,
                            max,
                        });
                    match light {
                        Some(light) => this.0.found.borrow_mut().push(Monitor { display, light }),
                        None => eprintln!(
                            "{} {}",
                            gettext("Koema Shell: brilho: o monitor não respondeu pelo cabo, no barramento"),
                            display.bus
                        ),
                    }
                    if this.0.reads.borrow().is_empty() {
                        this.read_done();
                    }
                });
            }
            None => {}
        }
    }

    /// The reading under way is over: what it found is what there is.
    fn read_done(&self) {
        self.0.reading.set(false);
        let mut found = std::mem::take(&mut *self.0.found.borrow_mut());
        found.sort_by_key(|monitor| monitor.display.bus);
        {
            // a monitor set since the reading started keeps what the finger asked
            let (touched, monitors) = (self.0.touched.borrow(), self.0.monitors.borrow());
            for monitor in &mut found {
                let kept = (monitors.iter()).find(|kept| kept.display.bus == monitor.display.bus);
                if let Some(kept) = kept.filter(|_| touched.contains(&monitor.display.bus)) {
                    monitor.light = kept.light.clone();
                }
            }
        }
        if *self.0.monitors.borrow() != found {
            *self.0.monitors.borrow_mut() = found;
            (self.0.changed)(self);
        }
    }

    /// Runs the program with `args` and passes `then` what it printed, or `None` if it could
    /// not be run, failed, or took too long and was killed; then runs what waits next.
    fn run(&self, args: &[&str], then: impl FnOnce(Option<String>) + 'static) {
        self.0.running.set(true);
        let this = self.clone();
        let said = args.join(" ");
        let done = move |output: Option<String>| {
            this.0.running.set(false);
            if output.is_none() {
                eprintln!(
                    "{} {} {said}",
                    gettext("Koema Shell: brilho: falhou:"),
                    this.0.program.display()
                );
            }
            then(output);
            this.pump();
        };
        let argv: Vec<&OsStr> = std::iter::once(self.0.program.as_os_str())
            .chain(args.iter().map(OsStr::new))
            .collect();
        let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
        let Ok(process) = gio::Subprocess::newv(&argv, flags) else {
            // after this call returns: the caller is in the middle of its own state
            glib::spawn_future_local(async move { done(None) });
            return;
        };
        // a program that hangs is killed, and the wait given up: a child of its own could keep
        // the pipe open after it
        let cancel = gio::Cancellable::new();
        let (too_long, hung) = (cancel.clone(), process.clone());
        let patience = self.0.patience;
        let timer = glib::spawn_future_local(async move {
            glib::timeout_future(patience).await;
            hung.force_exit();
            too_long.cancel();
        });
        let waited = process.clone();
        process.communicate_utf8_async(None, Some(&cancel), move |result| {
            timer.abort();
            let output = result
                .ok()
                .filter(|_| waited.has_exited() && waited.is_successful());
            done(output.map(|(printed, _)| printed.map(String::from).unwrap_or_default()));
        });
    }
}
