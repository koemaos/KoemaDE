//! What the Painel de Configurações or the Koema Shell shows, read from its accessibility tree
//! (AT-SPI, which GTK speaks): the names of its buttons and labels, which are usable, where the
//! keyboard is. On a private bus with a registry of its own, apart from the session of whoever
//! runs the tests; the app is pointed at it by `AT_SPI_BUS_ADDRESS`. Colours, borders and places
//! are not in the tree. The shell's tests include this file by path.

use std::{
    cell::RefCell,
    panic,
    path::Path,
    process::{Child, Command},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use glib::variant::{ObjectPath, ToVariant};

#[allow(dead_code)]
#[path = "../../../koema-shell/tests/private_bus/mod.rs"]
pub mod private_bus;

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
// AT-SPI's state bits
const CHECKED: u32 = 4;
const PRESSED: u32 = 20;
const SELECTED: u32 = 23;
const EXPANDED: u32 = 10;
const FOCUSED: u32 = 12;
const FOCUSABLE: u32 = 11;
const MODAL: u32 = 16;
const SENSITIVE: u32 = 24;
const SHOWING: u32 = 25;

/// The accessibility bus of a test and its registry, gone when this is dropped.
pub struct Seen {
    bus: private_bus::Bus,
    registry: Child,
    conn: gio::DBusConnection,
    /// A call of the walk of [`screen`](Seen::screen) timed out: the app does not answer now.
    stalled: std::sync::atomic::AtomicBool,
    /// When a read last gave up on a call that timed out.
    gave_up: std::sync::Mutex<Option<Instant>>,
    /// The last tree read whole: what a read that gave up answers with.
    last: std::sync::Mutex<Vec<Node>>,
}

/// One thing in a window: a button, a label, a card.
#[derive(Debug, Clone)]
pub struct Node {
    depth: usize,
    pub role: String,
    pub name: String,
    pub sensitive: bool,
    pub focused: bool,
    /// Takes the keyboard: the Tab key stops on it.
    #[allow(dead_code)] // only the shell's tests ask
    pub focusable: bool,
    /// A toggle that is down, a mark that is set, or the row chosen in a list.
    pub chosen: bool,
    /// What opens something (a Painel, a list) and has it open now.
    #[allow(dead_code)] // only the shell's tests ask
    pub expanded: bool,
    /// A dialog that keeps the rest of its window out of reach.
    #[allow(dead_code)] // only the Loja's tests ask
    pub modal: bool,
    showing: bool,
    dest: String,
    path: String,
}

/// What the app's windows show at one moment, in the tree's order.
#[derive(Clone)]
pub struct Screen(Vec<Node>);
thread_local! {
    /// What [`Seen::screen`] does on this thread.
    static READING: RefCell<Reading> = const { RefCell::new(Reading::Walks) };
}
enum Reading {
    /// Walks the tree and waits for the app, as it does on every thread but a loop of Koema Comp's.
    Walks,
    /// [`asking`]: stops the read before it walks, and notes the `Seen` it was of.
    Refuses(Option<*const Seen>),
    /// [`answering`]: gives what was read meanwhile, to a read of that `Seen`.
    Has(*const Seen, Screen),
}
/// What stops a read that [`asking`] refuses.
struct Refused;
/// The `Seen` of the read that [`asking`] refused.
pub struct Wanted(*const Seen);
/// Runs `ask`, a closure of a loop of Koema Comp's that may read the screen. A read waits for the
/// app, and the app may be waiting for Koema Comp, which is the thread that is here: so the first
/// read `ask` makes is refused and ends `ask` before it has read, and the `Seen` it was of comes
/// back. The loop reads that one with Koema Comp running, and runs `ask` again under [`answering`].
/// What reads nothing is run as it is.
#[allow(dead_code)] // only the shell's tests loop on Koema Comp and read the tree
pub fn asking<T>(ask: impl FnOnce() -> T) -> Result<T, Wanted> {
    READING.set(Reading::Refuses(None));
    let result = panic::catch_unwind(panic::AssertUnwindSafe(ask));
    let Reading::Refuses(wanted) = READING.replace(Reading::Walks) else {
        unreachable!("only the closure of a refused read changes it, and `answering` is not nested");
    };
    match (result, wanted) {
        (Ok(value), _) => Ok(value),
        (Err(error), Some(seen)) if error.is::<Refused>() => Err(Wanted(seen)),
        (Err(error), _) => panic::resume_unwind(error),
    }
}
/// Runs `answer` with `screen`, read of `seen`, as what a read of `seen` gives on this thread.
#[allow(dead_code)] // only the shell's tests loop on Koema Comp and read the tree
pub fn answering<T>(seen: &Seen, screen: Screen, answer: impl FnOnce() -> T) -> T {
    READING.set(Reading::Has(seen, screen));
    let result = panic::catch_unwind(panic::AssertUnwindSafe(answer));
    READING.set(Reading::Walks);
    result.unwrap_or_else(|error| panic::resume_unwind(error))
}
impl Wanted {
    /// The `Seen` the refused read was of: the test's own, which the closure borrowed and which
    /// outlives the loop that has this.
    #[allow(dead_code)] // only the shell's tests loop on Koema Comp and read the tree
    pub fn seen(&self) -> &Seen {
        // SAFETY: made from the `&Seen` the closure was called on, a borrow of the test's `Seen`,
        // which is not dropped or moved while the loop that runs the closure is running.
        unsafe { &*self.0 }
    }
}

impl Seen {
    /// `name`: this bus's folder in Cargo's test directory, one per test.
    pub fn start(name: &str) -> Self {
        let bus = private_bus::Bus::start(name);
        // where Arch and Ubuntu put it
        let program = ["/usr/lib/at-spi2-registryd", "/usr/libexec/at-spi2-registryd"]
            .into_iter()
            .find(|path| Path::new(path).is_file())
            .expect("at-spi2-registryd is installed (the package at-spi2-core)");
        let registry = Command::new(program)
            // never the session of whoever runs the tests
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            // the bus's folder (private_bus), not the user's home
            .env(
                "HOME",
                Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bus-{name}")),
            )
            .env("AT_SPI_BUS_ADDRESS", &bus.address)
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .spawn()
            .unwrap();
        let conn = bus.connect();
        let deadline = Instant::now() + Duration::from_secs(10);
        while private_bus::owner(&conn, "org.a11y.atspi.Registry").is_none() {
            assert!(
                Instant::now() < deadline,
                "the accessibility registry never started"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Self {
            bus,
            registry,
            conn,
            stalled: false.into(),
            gave_up: None.into(),
            last: Vec::new().into(),
        }
    }

    /// For the app's `AT_SPI_BUS_ADDRESS`.
    pub fn address(&self) -> &str {
        &self.bus.address
    }

    fn call(
        &self,
        dest: &str,
        path: &str,
        interface: &str,
        method: &str,
        args: Option<glib::Variant>,
    ) -> Option<glib::Variant> {
        self.conn
            .call_sync(
                Some(dest),
                path,
                interface,
                method,
                args.as_ref(),
                None,
                gio::DBusCallFlags::NONE,
                5000,
                None::<&gio::Cancellable>,
            )
            .inspect_err(|error| {
                if error.matches(gio::IOErrorEnum::TimedOut) {
                    self.stalled.store(true, Ordering::Relaxed);
                }
            })
            .ok()
    }

    fn walk(&self, dest: &str, path: &str, depth: usize, nodes: &mut Vec<Node>) {
        // One call that times out ends the walk, each further call would wait its 5 s too: the
        // app's main thread may be waiting for Koema Comp (a surface's roundtrip when a window
        // opens), which in the tests is the thread that is here, and only goes on once it gets
        // back to its loop. The caller reads again at its next turn.
        if self.stalled.load(Ordering::Relaxed) {
            return;
        }
        let name = self
            .call(
                dest,
                path,
                "org.freedesktop.DBus.Properties",
                "Get",
                Some((ACCESSIBLE, "Name").to_variant()),
            )
            .and_then(|reply| reply.child_value(0).as_variant())
            .and_then(|name| name.str().map(str::to_owned))
            .unwrap_or_default();
        let role = self
            .call(dest, path, ACCESSIBLE, "GetRoleName", None)
            .and_then(|reply| reply.get::<(String,)>())
            .map(|(role,)| role)
            .unwrap_or_default();
        let state = self
            .call(dest, path, ACCESSIBLE, "GetState", None)
            .and_then(|reply| reply.get::<(Vec<u32>,)>())
            .map(|(state,)| state)
            .unwrap_or_default();
        let has = |bit: u32| state.first().is_some_and(|low| low >> bit & 1 == 1);
        nodes.push(Node {
            depth,
            role,
            name,
            sensitive: has(SENSITIVE),
            focused: has(FOCUSED),
            focusable: has(FOCUSABLE),
            chosen: has(CHECKED) || has(PRESSED) || has(SELECTED),
            expanded: has(EXPANDED),
            modal: has(MODAL),
            showing: has(SHOWING),
            dest: dest.to_owned(),
            path: path.to_owned(),
        });
        let children = self
            .call(dest, path, ACCESSIBLE, "GetChildren", None)
            .and_then(|reply| reply.get::<(Vec<(String, ObjectPath)>,)>())
            .map(|(children,)| children)
            .unwrap_or_default();
        for (dest, path) in children {
            self.walk(&dest, path.as_str(), depth + 1, nodes);
        }
    }

    /// What every app on the bus (the app under test alone) shows now. When the app does not
    /// answer (see `walk`) it is what it showed at the last whole read, never an empty screen:
    /// a wait for something to be gone, or a read right after a wait, would take that for a
    /// real answer. Only before any whole read is it empty. In the closure of a loop of Koema Comp's
    /// that [`asking`] runs, it is the tree read while Koema Comp kept running, and does not wait.
    pub fn screen(&self) -> Screen {
        let given = READING.with_borrow_mut(|reading| match reading {
            Reading::Refuses(wanted) => {
                *wanted = Some(self);
                panic::resume_unwind(Box::new(Refused))
            }
            Reading::Has(seen, screen) if std::ptr::eq(*seen, self) => Some(screen.clone()),
            _ => None,
        });
        if let Some(screen) = given {
            return screen;
        }
        // a closure of a test may read the screen more than once before Koema Comp gets its turn:
        // the reads right after one that gave up would only wait 5 s each for the same thing
        if (*self.gave_up.lock().unwrap()).is_some_and(|at| at.elapsed() < Duration::from_millis(200)) {
            return Screen(self.last.lock().unwrap().clone());
        }
        let mut nodes = Vec::new();
        self.stalled.store(false, Ordering::Relaxed);
        self.walk(
            "org.a11y.atspi.Registry",
            "/org/a11y/atspi/accessible/root",
            0,
            &mut nodes,
        );
        // half a tree would pass for the whole one
        if self.stalled.load(Ordering::Relaxed) {
            *self.gave_up.lock().unwrap() = Some(Instant::now());
            return Screen(self.last.lock().unwrap().clone());
        }
        nodes.retain(|node| node.showing);
        *self.last.lock().unwrap() = nodes.clone();
        Screen(nodes)
    }

    /// Where `node` is in its window, from the window's top: its top and its bottom.
    pub fn top_and_bottom(&self, node: &Node) -> (i32, i32) {
        let (_, y, _, height) = self.extents(node);
        (y, y + height)
    }

    /// Where `node` is in its window, from the window's top left: its x, y, width and height, as
    /// GTK 4.24 gives them, without the paddings and borders of the widgets above it.
    pub fn extents(&self, node: &Node) -> (i32, i32, i32, i32) {
        self.place(node)
            .unwrap_or_else(|| panic!("{node:?} has no place"))
    }

    /// [`extents`](Self::extents), or `None` for a node that went away since it was read.
    #[allow(dead_code)] // the Painel's tests read no node that goes away
    pub fn place(&self, node: &Node) -> Option<(i32, i32, i32, i32)> {
        // 1: relative to the window
        let args = Some((1u32,).to_variant());
        let reply = self.call(
            &node.dest,
            &node.path,
            "org.a11y.atspi.Component",
            "GetExtents",
            args,
        );
        Some(reply?.get::<((i32, i32, i32, i32),)>()?.0)
    }

    /// What a screen reader says of `node` after its name: GTK's is the tooltip.
    #[allow(dead_code)] // the Painel's tests read no tooltip
    pub fn description(&self, node: &Node) -> String {
        let args = Some((ACCESSIBLE, "Description").to_variant());
        let properties = "org.freedesktop.DBus.Properties";
        let reply = self.call(&node.dest, &node.path, properties, "Get", args);
        reply
            .and_then(|reply| reply.child_value(0).as_variant())
            .and_then(|description| description.str().map(str::to_owned))
            .unwrap_or_default()
    }

    /// Where `node`, a slider, is: its value as a screen reader is told it.
    #[allow(dead_code)] // only the shell asserts a slider's place
    pub fn value(&self, node: &Node) -> f64 {
        let args = Some(("org.a11y.atspi.Value", "CurrentValue").to_variant());
        let properties = "org.freedesktop.DBus.Properties";
        let reply = self.call(&node.dest, &node.path, properties, "Get", args);
        reply
            .and_then(|reply| reply.child_value(0).as_variant())
            .and_then(|value| value.get::<f64>())
            .unwrap_or_else(|| panic!("{node:?} has no value"))
    }

    /// What a screen reader is told a slider's value is, in words (`org.a11y.atspi.Value.Text`),
    /// or `None` when the slider gives none.
    #[allow(dead_code)] // only the Acessibilidade page asks
    pub fn value_text(&self, node: &Node) -> Option<String> {
        let args = Some(("org.a11y.atspi.Value", "Text").to_variant());
        let properties = "org.freedesktop.DBus.Properties";
        let reply = self.call(&node.dest, &node.path, properties, "Get", args)?;
        reply
            .child_value(0)
            .as_variant()
            .and_then(|value| value.get::<String>())
            .filter(|text| !text.is_empty())
    }

    /// The text a screen reader reads in `node`, an entry: what is typed there, or what stands
    /// for it while it is hidden.
    #[allow(dead_code)] // only the shell asks a password
    pub fn text(&self, node: &Node) -> String {
        let args = Some((0i32, -1i32).to_variant());
        let reply = self.call(&node.dest, &node.path, "org.a11y.atspi.Text", "GetText", args);
        reply
            .and_then(|reply| reply.get::<(String,)>())
            .map(|(text,)| text)
            .unwrap_or_default()
    }

    /// The lines `node`, a label, is laid out in, as its layout breaks them (a word broken in two
    /// is two lines); whatever the label shows past its last line (an ellipsis) is not in them.
    #[allow(dead_code)] // only the shell's tests ask
    pub fn lines(&self, node: &Node) -> Vec<String> {
        let mut lines = Vec::new();
        let mut at = 0i32;
        // LINE is AT-SPI's granularity 3; a label is never more than a few lines here
        while lines.len() < 8 {
            let args = Some((at, 3u32).to_variant());
            let reply = self.call(
                &node.dest,
                &node.path,
                "org.a11y.atspi.Text",
                "GetStringAtOffset",
                args,
            );
            let Some((line, _, end)) = reply.and_then(|reply| reply.get::<(String, i32, i32)>()) else {
                break;
            };
            if end <= at || line.is_empty() {
                break;
            }
            lines.push(line.trim_end().to_owned());
            at = end;
        }
        lines
    }

    /// Clicks `node`, as the pointer would: a button's own action, or a switch's. GTK gives one to its buttons
    /// alone: a label only in the role of a button, as the shell's clock, offers copying its
    /// text and the like, which would click nothing, so this fails there.
    pub fn click(&self, node: &Node) {
        let action = "org.a11y.atspi.Action";
        // GetName's names, not GetActions', which GTK translates
        let name = |index: i32| {
            self.call(
                &node.dest,
                &node.path,
                action,
                "GetName",
                Some((index,).to_variant()),
            )
            .and_then(|reply| reply.get::<(String,)>())
            .map(|(name,)| name)
        };
        let names: Vec<String> = (0..).map_while(name).collect();
        let click = (names.iter())
            .position(|name| ["click", "activate", "toggle"].contains(&name.as_str()))
            .unwrap_or_else(|| panic!("{node:?} cannot be clicked, its actions are {names:?}"));
        let done = self.call(
            &node.dest,
            &node.path,
            action,
            "DoAction",
            Some((click as i32,).to_variant()),
        );
        assert!(done.is_some(), "{node:?} has no action");
    }
}

impl Drop for Seen {
    fn drop(&mut self) {
        let _ = self.registry.kill();
        let _ = self.registry.wait();
    }
}

impl Node {
    /// How deep in its window's tree it is.
    #[allow(dead_code)] // only the shell's tests ask
    pub fn depth(&self) -> usize {
        self.depth
    }
}

impl Screen {
    /// The first `role` named `name`.
    pub fn find(&self, role: &str, name: &str) -> Option<&Node> {
        self.0.iter().find(|node| node.role == role && node.name == name)
    }

    /// Whether a label says `text`, whole.
    pub fn says(&self, text: &str) -> bool {
        self.find("label", text).is_some()
    }

    /// `start` and everything inside it.
    fn within(&self, start: usize) -> &[Node] {
        let depth = self.0[start].depth;
        let end = (self.0[start + 1..].iter())
            .position(|node| node.depth <= depth)
            .map_or(self.0.len(), |after| start + 1 + after);
        &self.0[start..end]
    }

    /// What the window named `name` shows: the shell has one of each kind on every monitor.
    #[allow(dead_code)] // the Painel's tests read its one window whole
    pub fn window(&self, name: &str) -> Screen {
        let found = (0..self.0.len()).find(|&i| self.0[i].role == "window" && self.0[i].name == name);
        Screen(found.map(|i| self.within(i).to_vec()).unwrap_or_default())
    }

    /// What is inside the first `role` named `name`, as the items of a list.
    #[allow(dead_code)] // the shell's tests read no list
    pub fn named(&self, role: &str, name: &str) -> Screen {
        let found = (0..self.0.len()).find(|&i| self.0[i].role == role && self.0[i].name == name);
        Screen(found.map(|i| self.within(i).to_vec()).unwrap_or_default())
    }

    /// What is inside the first `role` that has a label saying `title`, as an option's card.
    pub fn inside(&self, role: &str, title: &str) -> Screen {
        let found = (0..self.0.len())
            .filter(|&i| self.0[i].role == role)
            .map(|i| self.within(i))
            .find(|nodes| {
                nodes
                    .iter()
                    .any(|node| node.role == "label" && node.name == title)
            });
        Screen(found.map(<[Node]>::to_vec).unwrap_or_default())
    }

    /// The place of the innermost `role` that has a label saying `title` inside it.
    fn innermost(&self, role: &str, title: &str) -> Option<usize> {
        (0..self.0.len()).rfind(|&i| {
            self.0[i].role == role
                && (self.within(i).iter()).any(|node| node.role == "label" && node.name == title)
        })
    }

    /// What is inside the innermost `role` that has a label saying `title`, as an option's line:
    /// a scrolled window is a group too, which holds the whole page.
    pub fn holding(&self, role: &str, title: &str) -> Screen {
        let found = self.innermost(role, title);
        Screen(found.map(|i| self.within(i).to_vec()).unwrap_or_default())
    }

    /// The innermost `role` that has a label saying `title` inside it: that node, whole.
    pub fn holder(&self, role: &str, title: &str) -> Option<&Node> {
        self.innermost(role, title).map(|i| &self.0[i])
    }

    /// Every `role`, in order.
    pub fn all(&self, role: &str) -> Vec<&Node> {
        self.0.iter().filter(|node| node.role == role).collect()
    }

    /// Everything shown, in order.
    #[allow(dead_code)] // the shell's tests read by role
    pub fn nodes(&self) -> &[Node] {
        &self.0
    }

    /// The names of every `role`, in order.
    pub fn names(&self, role: &str) -> Vec<&str> {
        (self.0.iter())
            .filter(|node| node.role == role && !node.name.is_empty())
            .map(|node| node.name.as_str())
            .collect()
    }

    /// What can be used: the nodes that are sensitive and are in no node that is not (GTK says
    /// a list that is off is off, and the toggle button inside it is on).
    #[allow(dead_code)] // only the Painel's search test reads it
    pub fn usable(&self) -> Vec<&Node> {
        let mut off: Option<usize> = None;
        let mut usable = Vec::new();
        for node in &self.0 {
            if off.is_some_and(|depth| node.depth <= depth) {
                off = None;
            }
            match (off, node.sensitive) {
                (None, false) => off = Some(node.depth),
                (None, true) => usable.push(node),
                (Some(_), _) => {}
            }
        }
        usable
    }

    /// The lines of the page shown, as the page mounted them and read off the tree alone, apart
    /// from anything the Painel's search knows: each a `group` in a section of a page (a tab panel
    /// of the stack) with no other group between it and the page, as (its place in the tree, the
    /// title of its section, its name). The title is the first child, a label, of the nearest
    /// thing around the line that opens with one; the name is the line's first label. What is no
    /// line: the stack and the title bar (groups too, with no section) and the group a colour
    /// button has inside its line.
    #[allow(dead_code)] // only the Painel's search test reads lines
    pub fn page_lines(&self) -> Vec<(usize, String, String)> {
        let nodes = &self.0;
        (0..nodes.len())
            .filter(|&i| nodes[i].role == "group")
            .filter_map(|i| {
                let name = self.within(i).iter().find(|node| node.role == "label")?;
                let mut depth = nodes[i].depth;
                let (mut section, mut on_a_page) = (None, false);
                for j in (0..i).rev() {
                    // only what is around the line: the nearest thing at each level up
                    if nodes[j].depth >= depth {
                        continue;
                    }
                    depth = nodes[j].depth;
                    match nodes[j].role.as_str() {
                        "tab panel" => {
                            on_a_page = true;
                            break;
                        }
                        // inside a line, not a line
                        "group" => return None,
                        _ => {}
                    }
                    let first = nodes.get(j + 1).filter(|first| first.depth == depth + 1);
                    if section.is_none()
                        && let Some(first) = first.filter(|first| first.role == "label")
                    {
                        section = Some(first.name.clone());
                    }
                }
                Some((i, section.filter(|_| on_a_page)?, name.name.clone()))
            })
            .collect()
    }

    /// For a failed assertion: every named thing, a line each.
    pub fn dump(&self) -> String {
        (self.0.iter())
            .filter(|node| !node.name.is_empty())
            .map(|node| {
                let (s, f, c) = (
                    if node.sensitive { "" } else { " (off)" },
                    if node.focused { " (focus)" } else { "" },
                    if node.chosen { " (chosen)" } else { "" },
                );
                format!(
                    "{}{} {:?}{s}{f}{c}\n",
                    "  ".repeat(node.depth),
                    node.role,
                    node.name
                )
            })
            .collect()
    }
}
