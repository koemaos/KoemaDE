//! The timer Widget of the Ilha and its Painel, in the real Shell against a headless Koema Comp. The
//! Shell counts on a clock a test moves (`KOEMA_BOOTTIME_SKEW`, a file of milliseconds), so a
//! timer of five minutes ends the instant a test says it did; what is proven here is the Shell
//! drawing, alarming and telling of it. What is counted and when to wake is
//! `tests/widget_data/timer_session.rs`.

use super::*;

mod behaviour;
mod counting;

const KEY_ESC: u32 = 1;
const KEY_5: u32 = 6;
const KEY_0: u32 = 11;
const KEY_TAB: u32 = 15;
const KEY_ENTER: u32 = 28;
const KEY_LEFTCTRL: u32 = 29;
const KEY_A: u32 = 30;
const KEY_SPACE: u32 = 57;
const KEY_UP: u32 = 103;

/// The Painel of the timer.
const PAINEL: &str = "Timer do monitor headless-1";

/// The Shell of a test, with an Ilha of the Widgets the test names and the clock it moves. The
/// fields are in the order they go away in: the Shell first.
pub(super) struct Scene {
    pub(super) shell: ShellSupervisor,
    pub(super) koema_comp: KoemaComp,
    pub(super) seen: Seen,
    pub(super) _bus: Bus,
    pub(super) runtime_dir: PathBuf,
    /// How far the clock the timer counts on was last moved from the real one, in milliseconds.
    pub(super) skewed: u64,
}

pub(super) fn ilha(seen: &Seen) -> seen::Screen {
    island_window(&seen.screen(), "main", "headless-1")
}

pub(super) fn widget(seen: &Seen) -> Option<seen::Node> {
    ilha(seen).find("button", "Timer").cloned()
}

/// What the Widget says in its time, if it does.
pub(super) fn time(seen: &Seen) -> Option<String> {
    let ilha = ilha(seen);
    // the label that follows the Widget's button in the tree is its time, if it has one: a clock
    // of two lines after it does not read as a time
    let nodes = ilha.nodes();
    let at = nodes
        .iter()
        .position(|node| node.role == "button" && node.name == "Timer")?;
    // past the icon, which has no name
    let next = nodes[at + 1..].iter().find(|node| !node.name.is_empty())?;
    (next.role == "label"
        && !next.name.is_empty()
        && next.name.chars().all(|c| c.is_ascii_digit() || c == ':'))
    .then(|| next.name.clone())
}

pub(super) fn painel(seen: &Seen) -> seen::Screen {
    seen.screen().window(PAINEL)
}

/// The instants the Shell's alarms on the boot clock are set for, from the kernel's own account
/// of the descriptors it holds: how long each has left, zero for one that is not set.
pub(super) fn boot_alarms(pid: u32) -> Vec<(u64, u64)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(format!("/proc/{pid}/fdinfo"))
        .unwrap()
        .flatten()
    {
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let field = |name: &str| {
            text.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.trim() == name).then(|| value.trim().to_owned())
            })
        };
        // CLOCK_BOOTTIME is 7
        if field("clockid").as_deref() != Some("7") {
            continue;
        }
        let value = field("it_value").unwrap_or_default();
        let numbers: Vec<u64> = value
            .trim_matches(|c| c == '(' || c == ')')
            .split(',')
            .filter_map(|number| number.trim().parse().ok())
            .collect();
        found.push((numbers[0], numbers[1]));
    }
    found
}

impl Scene {
    pub(super) fn start(name: &str, widgets: &str) -> Self {
        Self::start_with(name, widgets, |_| {})
    }

    /// [`Scene::start`], with `before` done to the runtime folder before the Shell starts.
    pub(super) fn start_with(name: &str, widgets: &str, before: impl FnOnce(&std::path::Path)) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            &format!("[[bar]]\nname = \"main\"\ncenter = [{widgets}]\n"),
        );
        before(&runtime_dir);
        let bus = Bus::start(&format!("with-koema-comp-{name}"));
        let probe = bus.connect();
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        koema_comp.run_until(&mut shell, "the shell answering, and its Ilha", |k, s| {
            k.islands(s, 1)
                .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
        });
        let mut scene = Self {
            shell,
            koema_comp,
            seen,
            _bus: bus,
            runtime_dir,
            skewed: 0,
        };
        scene.skew(0);
        scene
    }

    /// Moves the clock the timer counts on to `milliseconds` past the real one, in one step.
    pub(super) fn skew(&mut self, milliseconds: u64) {
        self.skewed = milliseconds;
        let file = self.runtime_dir.join("boottime-skew");
        let new = self.runtime_dir.join("boottime-skew.new");
        std::fs::write(&new, milliseconds.to_string()).unwrap();
        std::fs::rename(new, file).unwrap();
    }

    /// Runs Koema Comp until `found` gives something from what the accessibility tree shows.
    pub(super) fn until<T>(&mut self, what: &str, mut found: impl FnMut(&Seen) -> Option<T>) -> T {
        let Scene {
            shell,
            koema_comp,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| found(seen))
    }

    /// Runs Koema Comp for `time`, for what must not happen.
    pub(super) fn a_while(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.koema_comp.turn(&mut self.shell);
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn pid(&self) -> u32 {
        self.shell.pid().expect("the shell runs")
    }

    /// Opens the Painel with a click on the Widget, and waits for it.
    pub(super) fn open(&mut self) {
        let button = self.until("the Widget", widget);
        self.seen.click(&button);
        self.koema_comp
            .run_until(&mut self.shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        self.until("its content", |seen| {
            painel(seen).find("button", "Zerar").map(|_| ())
        });
    }

    /// Clicks the button `name` of the Painel, as a person with the pointer does.
    pub(super) fn press(&mut self, name: &str) {
        self.click_when_ready(name, |seen| painel(seen).find("button", name).cloned());
        self.koema_comp.idle(&mut self.shell);
    }

    /// Clicks what `find` gives once it has an action to click with: GTK tells the tree a node
    /// before its actions, for a moment after the Painel is drawn or changed.
    pub(super) fn click_when_ready(&mut self, what: &str, mut find: impl FnMut(&Seen) -> Option<seen::Node>) {
        for _ in 0..40 {
            let node = self.until(what, &mut find);
            let clicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.seen.click(&node)));
            if clicked.is_ok() {
                return;
            }
            self.a_while(Duration::from_millis(100));
        }
        panic!("{what} never offered an action");
    }

    pub(super) fn type_key(&mut self, key: u32) {
        self.koema_comp.type_key(key);
        self.koema_comp.idle(&mut self.shell);
    }

    /// Chooses the tab `name` of the Painel with the pointer.
    pub(super) fn tab(&mut self, name: &str) {
        self.click_when_ready(name, |seen| {
            (painel(seen).all("toggle button").into_iter())
                .find(|tab| tab.name == name || tab.name.starts_with(&format!("{name},")))
                .cloned()
        });
        self.until(&format!("the {name} tab chosen"), |seen| {
            (painel(seen).all("toggle button").into_iter())
                .any(|tab| tab.chosen && tab.name.starts_with(name))
                .then_some(())
        });
    }

    /// Takes the keyboard with Tab to the `role` named `name` of the Painel.
    pub(super) fn focus(&mut self, role: &str, name: &str) {
        for _ in 0..60 {
            if painel(&self.seen)
                .find(role, name)
                .is_some_and(|node| node.focused)
            {
                return;
            }
            self.koema_comp.type_key(KEY_TAB);
            self.a_while(Duration::from_millis(120));
        }
        panic!("Tab never reached {role} {name}: {}", painel(&self.seen).dump());
    }
}
