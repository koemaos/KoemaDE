//! The Ilha's processor and memory and network speed on screen: the machine's use as
//! [`koema_shell::usage`] samples it, shown on every view of the two Widgets and on their Painéis
//! as [`koema_shell::usage::shown`] says. Nothing is sampled while no Widget is on a bar and no
//! Painel is open.

use std::{cell::Cell, cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_shell::{
    network::Primary,
    usage::{
        self, Sampler, shown,
        system::{Source, Watch},
        view,
    },
};

use super::{network::Networks, panel::Panels};

mod panel;

/// A Painel on screen: its root, so that it is dropped from the list once it is gone, and what
/// shows the numbers on it.
type Contents = Rc<RefCell<Vec<(glib::WeakRef<gtk::Widget>, Rc<dyn Fn(&Sampler, Option<Primary>)>)>>>;

/// Somebody looking at the numbers: a Widget on a bar, or a Painel on screen. When the last one
/// goes the sampling stops, but only after a pause of two intervals: a bar made anew (a saved
/// `island.toml`) drops its Widgets and makes them again in one turn of the main loop, and that
/// is not a reason to forget what was measured.
struct Looking {
    watch: Option<Watch>,
    pause: Duration,
}

impl Drop for Looking {
    fn drop(&mut self) {
        if let Some(watch) = self.watch.take() {
            glib::timeout_add_local_once(self.pause, move || drop(watch));
        }
    }
}

#[derive(Clone)]
pub struct Usages {
    source: Source,
    networks: Networks,
    /// The Widgets of the processor and memory, and of the network speed, on the bars.
    cpu_views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>>,
    network_views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>>,
    contents: Contents,
    /// Which figures of the processor and memory are in warning, for them not to blink.
    alarms: Rc<Cell<(bool, bool)>>,
    interval: Duration,
    /// The folder the machine's files are read from, which a Painel that opens reads the model of
    /// the processor in.
    root: PathBuf,
}

/// The folder the files of the machine are read from: `/`, or the one the tests give.
fn root() -> PathBuf {
    std::env::var_os("KOEMA_USAGE_ROOT").map_or_else(|| "/".into(), PathBuf::from)
}

/// How often the machine is sampled: [`usage::INTERVAL`], or what the tests give (never under
/// [`usage::MIN_INTERVAL`]).
fn interval() -> Duration {
    usage::interval_from(std::env::var("KOEMA_USAGE_INTERVAL_MS").ok().as_deref())
}

impl Usages {
    /// Follows the machine's files, once somebody looks at them. `networks` says which connection
    /// carries the traffic.
    pub fn start(networks: Networks) -> Self {
        let interval = interval();
        let cpu_views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>> = Rc::default();
        let network_views: Rc<RefCell<Vec<glib::WeakRef<gtk::Button>>>> = Rc::default();
        let contents = Contents::default();
        let alarms = Rc::new(Cell::new((false, false)));
        let changed = {
            let (cpu_views, network_views, contents) =
                (cpu_views.clone(), network_views.clone(), contents.clone());
            let (alarms, networks) = (alarms.clone(), networks.clone());
            move |source: &Source| {
                // the connection that carries the traffic may have changed since the last sample
                let primary = networks.primary();
                source.set_wanted(usage::network::Wanted::of(primary.unwrap_or(Primary::None)));
                let sampler = source.sampler();
                let cpu = shown::cpu_memory(&sampler, alarms.get());
                alarms.set((cpu.cpu_alarm, cpu.memory_alarm));
                let speed = shown::network_speed(&sampler, primary);
                cpu_views.borrow_mut().retain(|view| {
                    (view.upgrade())
                        .inspect(|view| view::show_cpu_memory(view, &cpu))
                        .is_some()
                });
                network_views.borrow_mut().retain(|view| {
                    (view.upgrade())
                        .inspect(|view| view::show_network_speed(view, &speed))
                        .is_some()
                });
                // a copy: what a Painel shows may ask the source for something
                let shown: Vec<_> = (contents.borrow().iter())
                    .filter(|(root, _)| root.upgrade().is_some())
                    .map(|(_, show)| show.clone())
                    .collect();
                contents.borrow_mut().retain(|(root, _)| root.upgrade().is_some());
                for show in shown {
                    show(&sampler, primary);
                }
            }
        };
        let root = root();
        let source = match std::env::var_os("KOEMA_USAGE_FRAMES") {
            Some(frames) => Source::replay(frames.into(), interval, changed),
            None => Source::start(root.clone(), interval, changed),
        };
        Self {
            source,
            networks,
            cpu_views,
            network_views,
            contents,
            alarms,
            interval,
            root,
        }
    }

    fn looking(&self) -> Rc<Looking> {
        Rc::new(Looking {
            watch: Some(self.source.watch()),
            pause: self.interval * 2,
        })
    }

    /// Keeps `looking` as long as `widget` lives.
    fn kept_by(widget: &impl IsA<gtk::Widget>, looking: Rc<Looking>) {
        widget.connect_destroy(move |_| {
            let _ = &looking;
        });
    }

    /// The Ilha's processor and memory: a click opens the Painel below it.
    pub fn cpu_memory(&self, panels: &Panels) -> gtk::Button {
        let looking = self.looking();
        let shown = shown::cpu_memory(&self.source.sampler(), self.alarms.get());
        let button = view::island_cpu_memory(&shown);
        Self::kept_by(&button, looking);
        self.cpu_views.borrow_mut().push(button.downgrade());
        let (usages, panels) = (self.clone(), panels.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Processador e memória");
            panels.toggle(button.upcast_ref(), super::panel::WIDGET_PANEL, &name, || {
                usages.cpu_panel(&panels)
            });
        });
        button
    }

    /// The Ilha's network speed: a click opens the Painel below it.
    pub fn network_speed(&self, panels: &Panels) -> gtk::Button {
        let looking = self.looking();
        let primary = self.networks.primary();
        let shown = shown::network_speed(&self.source.sampler(), primary);
        let button = view::island_network_speed(&shown);
        Self::kept_by(&button, looking);
        self.network_views.borrow_mut().push(button.downgrade());
        let (usages, panels) = (self.clone(), panels.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Velocidade da rede");
            panels.toggle(button.upcast_ref(), super::panel::WIDGET_PANEL, &name, || {
                usages.network_panel(&panels)
            });
        });
        button
    }

    /// Makes `show` the one that shows the numbers on the Painel `root`, until it goes, and keeps
    /// the sampling going while it is open.
    fn follows(&self, root: &gtk::Box, show: impl Fn(&Sampler, Option<Primary>) + 'static) {
        Self::kept_by(root, self.looking());
        show(&self.source.sampler(), self.networks.primary());
        let mut contents = self.contents.borrow_mut();
        contents.retain(|(root, _)| root.upgrade().is_some());
        contents.push((root.clone().upcast::<gtk::Widget>().downgrade(), Rc::new(show)));
    }
}
