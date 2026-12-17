//! The Ilha's Widgets of the processor and memory and of the network speed, and the Painéis they
//! open, in the real shell on a headless Koema Comp. The machine they look at is made of files: a
//! folder of frames, one for each sample, that the shell takes at once (`KOEMA_USAGE_FRAMES`), so
//! that the figures are known to the digit; or, for what has to be seen sampling, files that the
//! test changes (`KOEMA_USAGE_ROOT`). Never this machine's `/proc` and `/sys`.

use std::path::Path;

use super::{
    seen::{Node, Screen},
    *,
};

/// What the machine is: its cores, its memory and swap in kibibytes, and the card that carries
/// the network (its name, and whether it is a radio), if any.
pub struct Machine {
    pub cores: u32,
    pub memory_kib: u64,
    pub swap_kib: u64,
    pub card: Option<(&'static str, bool)>,
    /// The model of the processor `/proc/cpuinfo` says: made up, never this machine's.
    pub cpu_model: Option<&'static str>,
}

impl Machine {
    /// Four cores, 16 GB of memory, no swap, and a cable.
    pub fn new() -> Self {
        Self {
            cores: 4,
            memory_kib: 16_000_000,
            swap_kib: 0,
            card: Some(("enp3s0", false)),
            cpu_model: Some(MODEL),
        }
    }

    /// The `cpuinfo` of the folder `/` stands for in the test (`KOEMA_USAGE_ROOT`, which the Painel
    /// reads when it opens): one block for each core, in the way the kernel writes it.
    pub fn write_cpuinfo(&self, runtime_dir: &Path) {
        let proc = runtime_dir.join("usage/proc");
        std::fs::create_dir_all(&proc).unwrap();
        let file = proc.join("cpuinfo");
        let Some(model) = self.cpu_model else {
            let _ = std::fs::remove_file(file);
            return;
        };
        let blocks: String = (0..self.cores)
            .map(|core| format!("processor\t: {core}\nvendor_id\t: KoemaTest\nmodel name\t: {model}\ncpu MHz\t\t: 3000.000\n\n"))
            .collect();
        std::fs::write(file, blocks).unwrap();
    }
}

/// The processor the test machines have, invented.
pub const MODEL: &str = "Koema Testchip 9000 CPU @ 3.00GHz";

/// What it does during one interval of two seconds, in percent of what it has and in bytes per
/// second.
#[derive(Clone, Copy)]
pub struct Moment {
    pub cpu: f64,
    pub memory: f64,
    pub swap: f64,
    pub down: f64,
    pub up: f64,
}

impl Moment {
    pub const fn new(cpu: f64, memory: f64, down: f64, up: f64) -> Self {
        Self {
            cpu,
            memory,
            swap: 0.0,
            down,
            up,
        }
    }
}

impl Machine {
    /// Writes `usage-frames` in `runtime_dir`: a first frame to compare the next with, and one for
    /// each of `moments`, each a folder shaped like `/`. The shell started after this replays
    /// them. Seconds between two frames: the shell's two.
    pub fn write(&self, runtime_dir: &Path, moments: &[Moment]) {
        self.write_cpuinfo(runtime_dir);
        let frames = runtime_dir.join("usage-frames");
        let _ = std::fs::remove_dir_all(&frames);
        let seconds = koema_shell::usage::INTERVAL.as_secs_f64();
        let (mut busy, mut idle, mut down, mut up) = (0u64, 0u64, 0f64, 0f64);
        for n in 0..=moments.len() {
            if let Some(moment) = n.checked_sub(1).map(|n| moments[n]) {
                // a thousand ticks of each core in an interval
                busy += (moment.cpu * 10.0).round() as u64;
                idle += ((100.0 - moment.cpu) * 10.0).round() as u64;
                down += moment.down * seconds;
                up += moment.up * seconds;
            }
            let frame = frames.join(format!("{n:04}"));
            let moment = moments
                .get(n.saturating_sub(1))
                .copied()
                .unwrap_or(Moment::new(0.0, 0.0, 0.0, 0.0));
            std::fs::create_dir_all(frame.join("proc/net")).unwrap();
            let cores = u64::from(self.cores);
            let ticks = |busy: u64, idle: u64| format!(" {busy} 0 0 {idle} 0 0 0 0 0 0\n");
            let mut stat = format!("cpu {}", ticks(busy * cores, idle * cores));
            for core in 0..self.cores {
                stat += &format!("cpu{core}{}", ticks(busy, idle));
            }
            std::fs::write(frame.join("proc/stat"), stat).unwrap();
            let free = |total: u64, used: f64| (total as f64 * (1.0 - used / 100.0)).round() as u64;
            std::fs::write(
                frame.join("proc/meminfo"),
                format!(
                    "MemTotal: {} kB\nMemAvailable: {} kB\nSwapTotal: {} kB\nSwapFree: {} kB\n",
                    self.memory_kib,
                    free(self.memory_kib, moment.memory),
                    self.swap_kib,
                    free(self.swap_kib, moment.swap),
                ),
            )
            .unwrap();
            let mut net_dev =
                "Inter-|   Receive\n face |bytes\n    lo: 99 1 0 0 0 0 0 0 99 1 0 0 0 0 0 0\n".to_owned();
            std::fs::create_dir_all(frame.join("sys/class/net/lo")).unwrap();
            if let Some((name, wireless)) = self.card {
                net_dev += &format!("{name}: {down:.0} 1 0 0 0 0 0 0 {up:.0} 1 0 0 0 0 0 0\n");
                std::fs::create_dir_all(frame.join("sys/class/net").join(name).join("device")).unwrap();
                if wireless {
                    std::fs::create_dir_all(frame.join("sys/class/net").join(name).join("wireless")).unwrap();
                }
            }
            std::fs::write(frame.join("proc/net/dev"), net_dev).unwrap();
        }
    }
}

/// The figures every test starts from: the processor at 23%, the memory at 58%, the cable
/// carrying 1,5 MB/s down and 120 kB/s up, after a few samples that were different.
pub fn usual() -> Vec<Moment> {
    vec![
        Moment::new(10.0, 40.0, 100_000.0, 10_000.0),
        Moment::new(60.0, 50.0, 800_000.0, 90_000.0),
        Moment::new(35.0, 55.0, 2_500_000.0, 400_000.0),
        Moment::new(23.0, 58.0, 1_500_000.0, 120_000.0),
    ]
}

/// A shell on one monitor whose Ilha has `widgets` in its middle, looking at the machine of
/// `frames` (the one `machine` writes when it is `Some`), with the bar of the Ilha up.
struct World {
    seen: Seen,
    koema_comp: KoemaComp,
    shell: ShellSupervisor,
    bar: Rectangle<i32, Logical>,
}

impl World {
    fn start(name: &str, widgets: &str, machine: &Machine, moments: &[Moment]) -> Self {
        Self::start_with(name, widgets, machine, moments, "")
    }

    /// [`start`](Self::start) with `appearance`, the whole `appearance.toml`.
    fn start_with(
        name: &str,
        widgets: &str,
        machine: &Machine,
        moments: &[Moment],
        appearance: &str,
    ) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            &format!("[[bar]]\nname = \"main\"\ncenter = [{widgets}]\n"),
        );
        std::fs::write(runtime_dir.join("config/koema/appearance.toml"), appearance).unwrap();
        machine.write(&runtime_dir, moments);
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        let bars = koema_comp.run_until(&mut shell, "the bar of the Ilha", |k, s| k.islands(s, 1));
        let bar = bars[0][0].geometry;
        Self {
            seen,
            koema_comp,
            shell,
            bar,
        }
    }

    fn ilha(&self) -> Screen {
        island_window(&self.seen.screen(), "main", "headless-1")
    }

    /// The Widget called `name`, once the shell has given it what it says (`says` is the start of
    /// its description).
    fn widget(&mut self, name: &str, says: &str) -> Node {
        let seen = &self.seen;
        self.koema_comp
            .run_until(&mut self.shell, &format!("the Widget {name}"), |_, _| {
                let ilha = island_window(&seen.screen(), "main", "headless-1");
                let node = ilha.find("button", name)?;
                seen.description(node).starts_with(says).then(|| node.clone())
            })
    }

    /// Where the pointer goes to click `node`.
    fn on(&self, node: &Node) -> (f64, f64) {
        let (x, y, width, height) = self.seen.extents(node);
        (
            f64::from(self.bar.loc.x + x + width / 2),
            f64::from(self.bar.loc.y + y + height / 2),
        )
    }
}

#[test]
fn the_two_widgets_show_what_the_machine_says_and_open_their_painel_below_them() {
    const KEY_ESC: u32 = 1;
    let mut world = World::start(
        "usage-widgets",
        "\"cpu_memory\", \"network_speed\"",
        &Machine::new(),
        &usual(),
    );
    let cpu = world.widget("Processador e memória", "Processador 23%");
    assert_eq!(
        world.seen.description(&cpu),
        "Processador 23%, memória 58% (9,5 GB de 16 GB)"
    );
    let network = world.widget("Velocidade da rede", "Descida 1,5 MB/s");
    assert_eq!(
        world.seen.description(&network),
        "Descida 1,5 MB/s, subida 120 kB/s (enp3s0)"
    );
    let below = world.bar.loc.y + world.bar.size.h + 8;
    let painel = |name: &str| {
        world
            .seen
            .screen()
            .window(&format!("{name} do monitor headless-1"))
    };

    // a click on the processor opens its Painel, below the Widget, centred on it, hanging from the
    // top (which is how Koema Comp makes it grow from the Widget)
    let at = world.on(&cpu);
    world.koema_comp.press_and_release(at);
    let open = world
        .koema_comp
        .run_until(&mut world.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    assert_eq!(open.geometry.loc.y, below, "{open:?}");
    assert!(open.from_the_top, "{open:?}");
    let (x, _, width, _) = world.seen.extents(&cpu);
    let widget_centre = world.bar.loc.x + x + width / 2;
    assert!(
        (open.geometry.loc.x + open.geometry.size.w / 2 - widget_centre).abs() <= 16,
        "centred on its Widget: {:?} for {widget_centre}",
        open.geometry
    );
    let origin = open.origin.expect("Koema Comp was told where it opens from");
    assert!(
        origin.contains((widget_centre, world.bar.loc.y + 14)),
        "{origin:?}"
    );
    let says = painel("Processador e memória");
    for text in [
        "Processador",
        "23%",
        "4 núcleos",
        "Memória",
        "58%",
        "9,5 GB de 16 GB",
        "há 2 min",
        "agora",
        MODEL,
    ] {
        assert!(says.says(text), "the Painel says {text}");
    }
    assert!(!says.says("Troca"), "no swap, no line for it");
    // the Widget is marked as open while it is
    assert!(
        world
            .ilha()
            .find("button", "Processador e memória")
            .unwrap()
            .expanded
    );
    // a second click on it closes it
    world.koema_comp.press_and_release(at);
    world
        .koema_comp
        .run_until(&mut world.shell, "closed by its Widget", |k, s| {
            k.no_panel(s, None)
        });
    assert!(
        !world
            .ilha()
            .find("button", "Processador e memória")
            .unwrap()
            .expanded
    );
    // and Esc does
    world.koema_comp.press_and_release(at);
    world
        .koema_comp
        .run_until(&mut world.shell, "open again", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    world.koema_comp.type_key(KEY_ESC);
    world
        .koema_comp
        .run_until(&mut world.shell, "closed by Esc", |k, s| k.no_panel(s, None));

    // the other Widget takes the one Painel: the press of the click closes the first, and its
    // release opens the second
    world.koema_comp.press_and_release(at);
    world
        .koema_comp
        .run_until(&mut world.shell, "open", |k, s| k.panel_with_the_keyboard(s));
    let on_network = world.on(&network);
    world.koema_comp.press_and_release(on_network);
    let open = world
        .koema_comp
        .run_until(&mut world.shell, "the other Painel", |k, s| {
            k.panel_with_the_keyboard(s).filter(|_| {
                world
                    .seen
                    .screen()
                    .window("Velocidade da rede do monitor headless-1")
                    .says("Descida")
            })
        });
    assert_eq!(open.geometry.loc.y, below);
    let says = painel("Velocidade da rede");
    for text in [
        "Rede",
        "Descida",
        "Subida",
        "1,5 MB/s",
        "120 kB/s",
        "enp3s0 · Cabo",
        "há 2 min",
    ] {
        assert!(says.says(text), "the Painel says {text}");
    }
    assert!(says.find("button", "Configurações de rede").is_some());
    assert!(
        !world
            .ilha()
            .find("button", "Processador e memória")
            .unwrap()
            .expanded
    );
    assert!(
        world
            .ilha()
            .find("button", "Velocidade da rede")
            .unwrap()
            .expanded
    );
}

/// What sits between the two rates at a text scale, in px: in the Ilha, from the start of the
/// figure of the descent to the start of the figure of the ascent (the room of the first, the gap,
/// the arrow and its gap: all of it follows the text), and in the Painel, the free space between
/// the two big figures.
fn between_the_rates(name: &str, text_scale: f64) -> (i32, i32) {
    const KEY_ESC: u32 = 1;
    let mut world = World::start_with(
        name,
        "\"network_speed\"",
        &Machine::new(),
        &usual(),
        &format!("[accessibility]\ntext_scale = {text_scale}\n"),
    );
    let network = world.widget("Velocidade da rede", "Descida 1,5 MB/s");
    let ilha = world.ilha();
    let (down, up) = (
        ilha.find("label", "1,5 MB/s").expect("the descent in the Ilha"),
        ilha.find("label", "120 kB/s").expect("the ascent in the Ilha"),
    );
    let in_the_ilha = world.seen.extents(up).0 - world.seen.extents(down).0;
    let at = world.on(&network);
    world.koema_comp.press_and_release(at);
    world
        .koema_comp
        .run_until(&mut world.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "its figures", |_, _| {
            seen.screen()
                .window("Velocidade da rede do monitor headless-1")
                .says("120 kB/s")
                .then_some(())
        });
    let painel = world
        .seen
        .screen()
        .window("Velocidade da rede do monitor headless-1");
    let (down, up) = (
        painel
            .find("label", "1,5 MB/s")
            .expect("the descent in the Painel"),
        painel
            .find("label", "120 kB/s")
            .expect("the ascent in the Painel"),
    );
    let (down_at, _, down_width, _) = world.seen.extents(down);
    let in_the_painel = world.seen.extents(up).0 - (down_at + down_width);
    world.koema_comp.type_key(KEY_ESC);
    (in_the_ilha, in_the_painel)
}

/// At a larger text the room between the two rates grows with it, in the Ilha and in the Painel:
/// the gaps are not a number of pixels that the figures, which grow, eat.
#[test]
fn the_room_between_the_two_rates_grows_with_the_text() {
    let (ilha, painel) = between_the_rates("usage-gap-normal", 1.0);
    let (large_ilha, large_painel) = between_the_rates("usage-gap-large", 1.5);
    // the Ilha's distance is made of things that all grow with the text: 1,5 times, to a pixel
    // or two of rounding
    assert!(
        large_ilha * 2 >= ilha * 3 - 4,
        "the rates are {ilha} px apart in the Ilha, and {large_ilha} px at 1,5"
    );
    // and the Painel's free space is not less than it was, which it was when only the figures grew
    assert!(
        large_painel >= painel,
        "the figures of the Painel are {painel} px apart, and {large_painel} px at 1,5"
    );
}

/// A shell whose machine does `moment` for a few samples, with the card the machine has; the
/// widths of its two Widgets.
fn widths(name: &str, machine: &Machine, moment: Moment) -> (i32, i32) {
    let mut world = World::start(name, "\"cpu_memory\", \"network_speed\"", machine, &[moment; 4]);
    // the figures are there once the first says what the machine does
    let cpu = world.widget("Processador e memória", "Processador ");
    let network = world.widget(
        "Velocidade da rede",
        if machine.card.is_some() {
            "Descida"
        } else {
            "Sem rede"
        },
    );
    (world.seen.extents(&cpu).2, world.seen.extents(&network).2)
}

#[test]
fn the_widgets_keep_their_width_whatever_the_figures_and_with_no_network() {
    let machine = Machine::new();
    let quiet = widths("usage-width-quiet", &machine, Moment::new(9.0, 9.0, 0.0, 0.0));
    let busy = widths(
        "usage-width-busy",
        &machine,
        Moment::new(100.0, 100.0, 888_000_000.0, 999_000.0),
    );
    let middle = widths(
        "usage-width-middle",
        &machine,
        Moment::new(57.0, 12.0, 123_456.0, 7_654_321.0),
    );
    let alone = widths(
        "usage-width-calm",
        &Machine {
            card: None,
            ..Machine::new()
        },
        Moment::new(33.0, 44.0, 0.0, 0.0),
    );
    assert!(quiet.0 > 40 && quiet.1 > 40, "{quiet:?}");
    assert_eq!(quiet, busy, "9% and 0 B/s are as wide as 100% and 888 MB/s");
    assert_eq!(quiet, middle);
    assert_eq!(quiet, alone, "no network in use takes the room of the rates");
}

/// How many times the files of a machine that is not a replay have been opened: the kernel tells
/// (inotify), from outside the shell, so that "nothing is read" is seen and not inferred.
struct Opened {
    inotify: std::os::fd::OwnedFd,
    /// The file's name in the folder that is watched: the file itself is replaced all the time,
    /// and a watch follows the file it was given, not the name.
    name: Vec<u8>,
    count: usize,
}

impl Opened {
    fn of(file: &Path) -> Self {
        use rustix::fs::inotify;
        let inotify = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC).unwrap();
        inotify::add_watch(&inotify, file.parent().unwrap(), inotify::WatchFlags::OPEN).unwrap();
        Self {
            inotify,
            name: file.file_name().unwrap().as_encoded_bytes().to_vec(),
            count: 0,
        }
    }

    /// The openings so far.
    fn count(&mut self) -> usize {
        let mut buffer = [0u8; 4096];
        while let Ok(read) = rustix::io::read(&self.inotify, &mut buffer) {
            // an event is 16 bytes and then the name, as long as the fourth word says, padded
            // with nul bytes
            let mut at = 0;
            while at + 16 <= read {
                let length = u32::from_ne_bytes(buffer[at + 12..at + 16].try_into().unwrap()) as usize;
                let name = &buffer[at + 16..at + 16 + length];
                let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
                if name == self.name.as_slice() {
                    self.count += 1;
                }
                at += 16 + length;
            }
        }
        self.count
    }
}

/// A machine whose processor is half busy and whose cable carries 1 MB/s at every moment: what a
/// thread of the test writes into the files of `root` every ten milliseconds, for as long as it
/// lives. The files are replaced whole, never half written.
struct Machine50 {
    alive: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Machine50 {
    fn start(root: &Path) -> Self {
        std::fs::create_dir_all(root.join("proc/net")).unwrap();
        std::fs::create_dir_all(root.join("sys/class/net/enp3s0/device")).unwrap();
        std::fs::write(
            root.join("proc/meminfo"),
            "MemTotal: 16000000 kB\nMemAvailable: 8000000 kB\n",
        )
        .unwrap();
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (on, root) = (alive.clone(), root.to_owned());
        let thread = thread::spawn(move || {
            let mut n = 0u64;
            while on.load(std::sync::atomic::Ordering::Relaxed) {
                n += 1;
                let put = |path: &str, text: String| {
                    let (to, from) = (root.join(path), root.join(format!("{path}.new")));
                    std::fs::write(&from, text).unwrap();
                    std::fs::rename(from, to).unwrap();
                };
                put(
                    "proc/net/dev",
                    format!(
                        "enp3s0: {} 1 0 0 0 0 0 0 {} 1 0 0 0 0 0 0\n",
                        n * 10_000,
                        n * 1_000
                    ),
                );
                put(
                    "proc/stat",
                    format!(
                        "cpu {} 0 0 {} 0 0 0 0 0 0\ncpu0 {} 0 0 {} 0 0 0 0 0 0\n",
                        n * 5,
                        n * 5,
                        n * 5,
                        n * 5
                    ),
                );
                thread::sleep(Duration::from_millis(10));
            }
        });
        Self {
            alive,
            thread: Some(thread),
        }
    }
}

impl Drop for Machine50 {
    fn drop(&mut self) {
        self.alive.store(false, std::sync::atomic::Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A shell on the files of a machine that moves, sampling every 50 ms, with `widgets` on the Ilha.
fn live_world(name: &str, widgets: &str) -> (World, std::path::PathBuf, Machine50) {
    let runtime_dir = runtime_dir(name);
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        &format!("[[bar]]\nname = \"main\"\ncenter = [{widgets}]\n"),
    );
    std::fs::write(runtime_dir.join("usage-interval"), "50").unwrap();
    let machine = Machine50::start(&runtime_dir.join("usage"));
    let seen = Seen::start(&format!("shell-{name}"));
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let bars = koema_comp.run_until(&mut shell, "the bar of the Ilha", |k, s| k.islands(s, 1));
    let bar = bars[0][0].geometry;
    (
        World {
            seen,
            koema_comp,
            shell,
            bar,
        },
        runtime_dir,
        machine,
    )
}

/// A Painel that is open is somebody looking: the machine is read while it is on screen even with
/// its Widget gone from the bar, and no longer once it has closed.
#[test]
fn an_open_painel_keeps_the_machine_read_until_it_closes() {
    const KEY_ESC: u32 = 1;
    let (mut world, runtime_dir, _machine) = live_world("usage-painel-open", "\"cpu_memory\"");
    let mut opened = Opened::of(&runtime_dir.join("usage/proc/stat"));
    let cpu = world.widget("Processador e memória", "Processador 50%");
    let at = world.on(&cpu);
    world.koema_comp.press_and_release(at);
    world
        .koema_comp
        .run_until(&mut world.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    // its figures follow the machine
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "the Painel's figures", |_, _| {
            let painel = seen
                .screen()
                .window("Processador e memória do monitor headless-1");
            (painel.says("50%") && painel.says("1 núcleo")).then_some(())
        });
    // the Widget leaves the bar with the Painel open
    island(&runtime_dir, "[[bar]]\nname = \"main\"\ncenter = [\"clock\"]\n");
    let wait = |world: &mut World, time: Duration| {
        let end = Instant::now() + time;
        while Instant::now() < end {
            world.koema_comp.turn(&mut world.shell);
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait(&mut world, Duration::from_millis(800));
    assert!(
        world.koema_comp.panel_with_the_keyboard(&world.shell).is_some(),
        "the Painel stays while its Widget is gone"
    );
    let then = opened.count();
    wait(&mut world, Duration::from_millis(500));
    assert!(
        opened.count() > then + 3,
        "the machine is read while the Painel is on screen"
    );
    // closed, a pause of two intervals and nothing more is read
    world.koema_comp.type_key(KEY_ESC);
    world
        .koema_comp
        .run_until(&mut world.shell, "closed by Esc", |k, s| k.no_panel(s, None));
    wait(&mut world, Duration::from_millis(600));
    let stopped = opened.count();
    wait(&mut world, Duration::from_secs(1));
    assert_eq!(
        opened.count(),
        stopped,
        "nothing is read with no Painel open and no Widget"
    );
}

/// The model of the processor is read when the Painel opens: not before, not at every sample, and
/// again at the next opening. Without a file for it the Painel has no line for it.
#[test]
fn the_processor_painel_reads_its_model_when_it_opens_and_not_at_every_sample() {
    const KEY_ESC: u32 = 1;
    let (mut world, runtime_dir, _machine) = live_world("usage-model", "\"cpu_memory\"");
    let cpuinfo = runtime_dir.join("usage/proc/cpuinfo");
    let mut opened = Opened::of(&cpuinfo);
    let cpu = world.widget("Processador e memória", "Processador 50%");
    let at = world.on(&cpu);
    let wait = |world: &mut World, time: Duration| {
        let end = Instant::now() + time;
        while Instant::now() < end {
            world.koema_comp.turn(&mut world.shell);
            thread::sleep(Duration::from_millis(5));
        }
    };
    // opens the Painel and says what it shows, once its figures are there
    let open = |world: &mut World| -> Screen {
        world.koema_comp.press_and_release(at);
        world
            .koema_comp
            .run_until(&mut world.shell, "the Painel", |k, s| {
                k.panel_with_the_keyboard(s)
            });
        let seen = &world.seen;
        world
            .koema_comp
            .run_until(&mut world.shell, "the Painel's figures", |_, _| {
                let painel = seen
                    .screen()
                    .window("Processador e memória do monitor headless-1");
                painel.says("50%").then_some(())
            });
        world
            .seen
            .screen()
            .window("Processador e memória do monitor headless-1")
    };
    let close = |world: &mut World| {
        world.koema_comp.type_key(KEY_ESC);
        world
            .koema_comp
            .run_until(&mut world.shell, "closed by Esc", |k, s| k.no_panel(s, None));
    };

    // no file: the Painel has what it has always had, and nothing was opened
    let painel = open(&mut world);
    assert!(painel.says("Processador") && painel.says("Memória"));
    assert!(!painel.says("Testchip"), "no line for a model nobody told");
    assert_eq!(opened.count(), 0);
    close(&mut world);

    // a model: read once on the opening, however many samples go by with it on screen
    Machine::new().write_cpuinfo(&runtime_dir);
    let written = opened.count();
    let painel = open(&mut world);
    assert!(painel.says(MODEL), "the Painel says the model");
    wait(&mut world, Duration::from_millis(600));
    assert_eq!(
        opened.count(),
        written + 1,
        "one reading for the opening, none for the samples"
    );
    close(&mut world);

    // another opening, another reading: the file is the machine's now, not what it was
    Machine {
        cpu_model: Some("Koema Otherchip 2"),
        ..Machine::new()
    }
    .write_cpuinfo(&runtime_dir);
    let written = opened.count();
    let painel = open(&mut world);
    assert!(painel.says("Koema Otherchip 2") && !painel.says(MODEL));
    assert_eq!(opened.count(), written + 1);
    close(&mut world);
}

/// The processor time the process `pid` has used, in seconds, from `/proc/<pid>/stat`.
fn cpu_seconds(pid: u32) -> f64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    // what follows the command's name, which may hold spaces: the state is the third field, and
    // the time in user mode and in the kernel are the fourteenth and the fifteenth
    let fields: Vec<&str> = stat.rsplit_once(')').unwrap().1.split_whitespace().collect();
    let ticks: f64 = fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap();
    // USER_HZ, which Linux keeps at 100 for the programs that read /proc
    ticks / 100.0
}

/// What the shell costs, in processor time over a minute, with no Widget of the two on the
/// Ilha, with both on it, and with each Painel open; on the files of this machine (`usage-root`
/// says `/`) at the real interval of two seconds. A debug build: a number to compare, not to
/// promise. Prints one line for each.
#[test]
#[ignore]
fn measuring_what_the_usage_widgets_and_their_painel_cost_in_a_minute() {
    let minute = std::env::var("KOEMA_MEASURE_SECONDS")
        .ok()
        .and_then(|seconds| seconds.parse().ok())
        .unwrap_or(60);
    let mut results = Vec::new();
    for (case, widgets, opens, reduce_motion) in [
        ("sem os Widgets", "\"clock\"", None, false),
        (
            "os dois Widgets na Ilha",
            "\"clock\", \"cpu_memory\", \"network_speed\"",
            None,
            false,
        ),
        (
            "os dois Widgets e o Painel do processador aberto",
            "\"clock\", \"cpu_memory\", \"network_speed\"",
            Some("Processador e memória"),
            false,
        ),
        (
            "os dois Widgets e o Painel da rede aberto",
            "\"clock\", \"cpu_memory\", \"network_speed\"",
            Some("Velocidade da rede"),
            false,
        ),
        (
            "os dois Widgets e o Painel do processador aberto, com Menos movimento",
            "\"clock\", \"cpu_memory\", \"network_speed\"",
            Some("Processador e memória"),
            true,
        ),
    ]
    .into_iter()
    // `KOEMA_MEASURE_CASE`: only the cases whose name has this text, to measure one
    .filter(|(case, ..)| {
        std::env::var("KOEMA_MEASURE_CASE").is_ok_and(|only| case.contains(&only))
            || std::env::var("KOEMA_MEASURE_CASE").is_err()
    }) {
        let runtime_dir = runtime_dir("usage-cost");
        pin(&runtime_dir, &[]);
        if reduce_motion {
            std::fs::write(
                runtime_dir.join("config/koema/appearance.toml"),
                "[accessibility]\nreduce_motion = true\n",
            )
            .unwrap();
        }
        island(
            &runtime_dir,
            &format!("[[bar]]\nname = \"main\"\ncenter = [{widgets}]\n"),
        );
        // the shell reads the real `/proc` and `/sys` (only reads them): the folder is named, not linked
        std::fs::write(runtime_dir.join("usage-root"), "/").unwrap();
        let seen = Seen::start("shell-usage-cost");
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        let bars = koema_comp.run_until(&mut shell, "the bar of the Ilha", |k, s| k.islands(s, 1));
        let bar = bars[0][0].geometry;
        if let Some(name) = opens {
            let node = koema_comp.run_until(&mut shell, "the Widget", |_, _| {
                island_window(&seen.screen(), "main", "headless-1")
                    .find("button", name)
                    .cloned()
            });
            let (x, y, width, height) = seen.extents(&node);
            koema_comp.press_and_release((
                f64::from(bar.loc.x + x + width / 2),
                f64::from(bar.loc.y + y + height / 2),
            ));
            koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        }
        let pid = shell.pid().unwrap();
        // a few seconds for the start to settle, then the minute
        let wait = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, time: Duration| {
            let end = Instant::now() + time;
            while Instant::now() < end {
                koema_comp.turn(shell);
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut koema_comp, &mut shell, Duration::from_secs(6));
        let (cpu, clock) = (cpu_seconds(pid), Instant::now());
        wait(&mut koema_comp, &mut shell, Duration::from_secs(minute));
        let used = cpu_seconds(pid) - cpu;
        let elapsed = clock.elapsed().as_secs_f64();
        results.push(format!(
            "{case}: {used:.2} s de processador em {elapsed:.0} s ({:.2}%)",
            used * 100.0 / elapsed
        ));
        eprintln!("{}", results.last().unwrap());
    }
    eprintln!("custo (compilação de depuração):\n{}", results.join("\n"));
}

/// Nothing of the machine is read while no Widget of the two is on a bar and no Painel of theirs
/// is open; the openings of `/proc/stat` are counted from outside the shell. A Widget that leaves
/// a bar and comes back (the file saved again) does not forget what was measured.
#[test]
fn the_machine_is_read_only_while_a_widget_is_on_a_bar_or_a_painel_is_open() {
    let (mut world, runtime_dir, _machine) = live_world("usage-stop", "\"clock\", \"cpu_memory\"");
    let mut opened = Opened::of(&runtime_dir.join("usage/proc/stat"));
    // with a Widget on the bar it is read every interval, and it says what the machine does
    world.widget("Processador e memória", "Processador 50%");
    let before = opened.count();
    world
        .koema_comp
        .run_until(&mut world.shell, "samples keep coming", |_, _| {
            (opened.count() >= before + 5).then_some(())
        });

    // the file saved again, with the Widget in another place: it is made anew, and never goes blank
    // (a figure missing for a moment would say "Medindo")
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"cpu_memory\"]\ncenter = [\"clock\"]\n",
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut moved = false;
    while Instant::now() < deadline {
        world.koema_comp.turn(&mut world.shell);
        let ilha = world.ilha();
        if let Some(node) = ilha.find("button", "Processador e memória") {
            let said = world.seen.description(node);
            assert!(!said.starts_with("Medindo"), "the figures were forgotten: {said}");
            // the node read may be gone by now: the bar is made anew
            moved |= world.seen.place(node).is_some_and(|(x, ..)| x < 20);
        }
        thread::sleep(Duration::from_millis(3));
    }
    assert!(moved, "the Widget is in the other Zona");

    // the Widget leaves: after a pause of two intervals nothing is read any more
    island(&runtime_dir, "[[bar]]\nname = \"main\"\ncenter = [\"clock\"]\n");
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "the Widget gone", |_, _| {
            let ilha = island_window(&seen.screen(), "main", "headless-1");
            ilha.find("button", "Processador e memória")
                .is_none()
                .then_some(())
        });
    let wait = |world: &mut World, time: Duration| {
        let end = Instant::now() + time;
        while Instant::now() < end {
            world.koema_comp.turn(&mut world.shell);
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait(&mut world, Duration::from_millis(600));
    let stopped = opened.count();
    wait(&mut world, Duration::from_secs(2));
    assert_eq!(
        opened.count(),
        stopped,
        "no reading with no Widget on a bar and no Painel open"
    );

    // and it comes back
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"clock\", \"cpu_memory\"]\n",
    );
    world.widget("Processador e memória", "Processador 50%");
    assert!(opened.count() > stopped, "read again");
}
