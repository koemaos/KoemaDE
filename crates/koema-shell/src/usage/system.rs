//! The machine's use, read from the files themselves and sampled by a timer that runs only while
//! somebody watches. What the numbers are is [`super::Sampler`]'s; this is the folder it reads, the
//! clock it is given and the GLib timer.
//!
//! The folder is the caller's: the Shell passes `/`, tests a folder of files of their own. All of
//! it runs on the main thread, on GLib's main loop: the files are the kernel's, a few kilobytes of
//! text read in well under a millisecond, so nothing here waits for a thread.
//!
//! How a view uses it: make one [`Source`] for the Shell, with `changed` redrawing what shows
//! the numbers. A Widget on a bar, or a Painel that opens, takes a [`Watch`] with [`Source::watch`]
//! and keeps it as long as it shows the numbers (a Widget when it is made, a Painel when it
//! opens); dropping it, when the Widget leaves the bar or the Painel closes, is all it takes to
//! stop. While none is held there is no timer. When the connection in use changes, tell
//! [`Source::set_wanted`].

use std::{
    cell::{Ref, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use super::{
    Readings, Sampler,
    network::{Link, Wanted, link},
};

/// The kernel's clock that goes on while the machine is awake and stops while it sleeps: what a
/// rate wants, bytes over the time they took.
fn now() -> Duration {
    Duration::from_micros(glib::monotonic_time().max(0) as u64)
}

/// The interfaces in `dir`, `/sys/class/net`; none without the folder.
pub fn links(dir: &Path) -> Vec<Link> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?.to_owned();
            Some(link(
                &name,
                path.join("device").exists(),
                path.join("wireless").exists(),
            ))
        })
        .collect()
}

/// One folder of files and the sampling of them. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    root: PathBuf,
    sampler: RefCell<Sampler>,
    /// The wake for the next sample; `None` while nobody watches.
    timer: RefCell<Option<glib::SourceId>>,
    /// Whether `root` holds the frames of a [`Source::replay`], not the machine's files.
    replaying: bool,
    changed: Box<dyn Fn(&Source)>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
}

/// Somebody is looking at the numbers. Dropping it, the last one stops the sampling.
pub struct Watch(Source);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.0.sampler.borrow_mut().release();
        if self.0.0.sampler.borrow().consumers() == 0 {
            self.0.arm();
        }
    }
}

impl Source {
    /// Reads `root` (`/` in the Shell) every `interval` ([`super::INTERVAL`] in the Shell) while
    /// somebody has a [`Watch`]; `changed` is called after each sample. Nothing is read, and no
    /// timer runs, until the first [`Source::watch`].
    pub fn start(root: PathBuf, interval: Duration, changed: impl Fn(&Source) + 'static) -> Self {
        Self::make(root, interval, false, changed)
    }

    fn make(root: PathBuf, interval: Duration, replaying: bool, changed: impl Fn(&Source) + 'static) -> Self {
        Self(Rc::new(Inner {
            root,
            sampler: RefCell::new(Sampler::new(interval)),
            timer: RefCell::default(),
            replaying,
            changed: Box::new(changed),
        }))
    }

    /// For the tests of the Shell, which must show numbers they know to the digit: `frames` holds
    /// a folder for each sample (`0000`, `0001`, ...), each shaped like `/`. The first watch
    /// takes them all at once, as samples `interval` apart on a clock of their own, and then holds
    /// the last: no timer, no more reading, whoever looks.
    pub fn replay(frames: PathBuf, interval: Duration, changed: impl Fn(&Source) + 'static) -> Self {
        Self::make(frames, interval, true, changed)
    }

    /// The numbers, as of the last sample. Do not hold it across a call that samples.
    pub fn sampler(&self) -> Ref<'_, Sampler> {
        self.0.sampler.borrow()
    }

    /// Looks at the numbers. The first watch starts the sampling from nothing: the first sample
    /// comes on the main loop's next turn, and the first figures one interval after.
    pub fn watch(&self) -> Watch {
        let first = self.0.sampler.borrow().consumers() == 0;
        self.0.sampler.borrow_mut().acquire(now());
        if first && self.0.replaying {
            self.feed();
        } else if first {
            self.arm();
        }
        Watch(self.clone())
    }

    /// Which interfaces are the network in use: [`Wanted::of`] the type of the primary connection
    /// of [`crate::network::Service`]. It counts from the next sample on.
    pub fn set_wanted(&self, wanted: Wanted) {
        self.0.sampler.borrow_mut().set_wanted(wanted);
    }

    /// Sets the wake to the sampler's next sample, or takes it away when there is none.
    fn arm(&self) {
        if let Some(timer) = self.0.timer.take() {
            timer.remove();
        }
        let Some(next) = self.0.sampler.borrow().next() else {
            return;
        };
        let inner = Rc::downgrade(&self.0);
        let timer = glib::timeout_add_local_once(next.saturating_sub(now()), move || {
            if let Some(inner) = inner.upgrade() {
                Source(inner).sample();
            }
        });
        *self.0.timer.borrow_mut() = Some(timer);
    }

    fn sample(&self) {
        // the wake that is running is spent
        self.0.timer.take();
        let frame = Frame::read(&self.0.root);
        self.0.sampler.borrow_mut().sample(now(), &frame.readings());
        self.arm();
        (self.0.changed)(self);
    }

    /// The whole of what a [`Source::replay`] holds, sampled at once on a clock of its own.
    fn feed(&self) {
        let Ok(entries) = std::fs::read_dir(&self.0.root) else {
            return;
        };
        let mut frames: Vec<_> = entries.filter_map(|entry| Some(entry.ok()?.path())).collect();
        frames.sort();
        let interval = self.0.sampler.borrow().interval();
        for (n, folder) in frames.iter().enumerate() {
            let frame = Frame::read(folder);
            let time = interval * n as u32;
            self.0.sampler.borrow_mut().sample(time, &frame.readings());
        }
        (self.0.changed)(self);
    }
}

/// The files of one sample, as the text each holds; one that could not be read is empty.
struct Frame {
    stat: String,
    meminfo: String,
    net_dev: String,
    links: Vec<Link>,
}

impl Frame {
    /// Reads the files under `root`, shaped like `/`.
    fn read(root: &Path) -> Self {
        let text = |path: &str| std::fs::read_to_string(root.join(path)).unwrap_or_default();
        Self {
            stat: text("proc/stat"),
            meminfo: text("proc/meminfo"),
            net_dev: text("proc/net/dev"),
            links: links(&root.join("sys/class/net")),
        }
    }

    fn readings(&self) -> Readings<'_> {
        Readings {
            stat: &self.stat,
            meminfo: &self.meminfo,
            net_dev: &self.net_dev,
            links: &self.links,
        }
    }
}
