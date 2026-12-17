//! The camera's source: `pw-dump -m`, PipeWire's own dump of its graph that goes on writing what
//! changes, read as [`koema_shell::privacy::graph`] says. It is started only once a Widget that
//! shows it is on screen, and again a few seconds after it ends: PipeWire restarting, or no
//! `pw-dump` yet, is "cannot tell" until it answers.
//!
//! The program is the one on the `PATH` (the `pipewire` package's), or the one `KOEMA_PW_DUMP`
//! names: a test's own, which stands for PipeWire's graph with no PipeWire.

use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    rc::{Rc, Weak},
    time::Duration,
};

use gtk4::{gio, glib, prelude::*};
use koema_shell::privacy::{
    Who,
    graph::{Arrays, Graph},
};

/// How long after `pw-dump` ended, or could not start, the next one starts.
const RETRY: Duration = Duration::from_secs(5);

/// What the camera's source tells: the programs on the camera, or `None` while it cannot be read.
type Changed = Box<dyn Fn(Option<Vec<Who>>)>;

struct Inner {
    program: OsString,
    changed: Changed,
    /// Whether anyone wants the graph read: set by [`Cameras::start`], cleared by [`Cameras::stop`].
    wanted: Cell<bool>,
    /// Bumped by each process and by each stop: what an older one says is let go.
    generation: Cell<u64>,
    process: RefCell<Option<gio::Subprocess>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(process) = self.process.get_mut().take() {
            process.force_exit();
        }
    }
}

/// The camera's source. Cloning gives the same source.
#[derive(Clone)]
pub struct Cameras(Rc<Inner>);

impl Cameras {
    /// A source, not started: `changed` is called with what the camera is used by, each time it
    /// changes, and with `None` when the graph cannot be read.
    pub fn new(changed: impl Fn(Option<Vec<Who>>) + 'static) -> Self {
        Self(Rc::new(Inner {
            program: std::env::var_os("KOEMA_PW_DUMP").unwrap_or_else(|| "pw-dump".into()),
            changed: Box::new(changed),
            wanted: Cell::new(false),
            generation: Cell::new(0),
            process: RefCell::default(),
        }))
    }

    /// Starts reading the graph, if it is not being read.
    pub fn start(&self) {
        if !self.0.wanted.replace(true) {
            self.spawn();
        }
    }

    /// Stops reading it: the process ends, and the camera cannot be seen.
    pub fn stop(&self) {
        if self.0.wanted.replace(false) {
            self.0.generation.set(self.0.generation.get() + 1);
            if let Some(process) = self.0.process.borrow_mut().take() {
                process.force_exit();
            }
            (self.0.changed)(None);
        }
    }

    fn spawn(&self) {
        let generation = self.0.generation.get() + 1;
        self.0.generation.set(generation);
        let arguments = [self.0.program.as_os_str(), "-m".as_ref(), "-N".as_ref()];
        let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
        let Ok(process) = gio::Subprocess::newv(&arguments, flags) else {
            return self.failed(generation);
        };
        let Some(stdout) = process.stdout_pipe() else {
            process.force_exit();
            return self.failed(generation);
        };
        *self.0.process.borrow_mut() = Some(process);
        let weak = Rc::downgrade(&self.0);
        glib::MainContext::default().spawn_local(async move {
            let lines = gio::DataInputStream::new(&stdout);
            let (mut arrays, mut graph) = (Arrays::default(), Graph::default());
            let mut told = None;
            while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(inner) = upgrade(&weak, generation) else {
                    return;
                };
                if let Some(array) = arrays.line(&line) {
                    graph.apply(&array);
                    let cameras = graph.cameras();
                    if told.as_ref() != Some(&cameras) {
                        told = Some(cameras.clone());
                        (inner.0.changed)(Some(cameras));
                    }
                }
            }
            // it ended, or cannot be read: not the same as nobody using the camera
            if let Some(inner) = upgrade(&weak, generation) {
                inner.failed(generation);
            }
        });
    }

    /// `pw-dump` is not there or ended: the camera cannot be seen until the next one answers.
    fn failed(&self, generation: u64) {
        if generation != self.0.generation.get() {
            return;
        }
        self.0.generation.set(generation + 1);
        if let Some(process) = self.0.process.borrow_mut().take() {
            process.force_exit();
        }
        (self.0.changed)(None);
        let weak = Rc::downgrade(&self.0);
        glib::timeout_add_local_once(RETRY, move || {
            // not if it was stopped, or started anew, meanwhile
            if let Some(inner) = upgrade(&weak, generation + 1) {
                inner.spawn();
            }
        });
    }
}

/// The source of `weak` if it still reads the graph the process of `generation` is of.
fn upgrade(weak: &Weak<Inner>, generation: u64) -> Option<Cameras> {
    let inner = weak.upgrade()?;
    (inner.wanted.get() && inner.generation.get() == generation).then_some(Cameras(inner))
}
