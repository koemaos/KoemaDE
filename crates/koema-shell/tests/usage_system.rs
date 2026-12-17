//! The machine's use, read from a folder of files made like `/proc` and `/sys`, and sampled by a timer
//! that runs only while somebody watches. Nothing here reads the machine's own `/proc`: that is the
//! example `examples/usage_here.rs`'s.
//!
//! The timer is GLib's, on the default main context, which one thread can run at a time: the tests
//! take turns.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Mutex,
    time::{Duration, Instant},
};

use koema_shell::usage::{
    network::{Link, Rate, Wanted},
    system::{Source, links},
};

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A short interval, so the tests wait for tens of milliseconds, not for seconds.
const INTERVAL: Duration = Duration::from_millis(20);

/// An empty folder shaped like `/` for the test `name`: a processor, 1 GB of memory with a quarter
/// in use, and a cable with a wireless card.
fn root(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("usage-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    for dir in [
        "proc/net",
        "sys/class/net/enp4s0/device",
        "sys/class/net/wlan0/device",
        "sys/class/net/wlan0/wireless",
        "sys/class/net/lo",
        "sys/class/net/docker0",
    ] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(
        root.join("proc/meminfo"),
        "MemTotal: 1000000 kB\nMemAvailable: 750000 kB\n",
    )
    .unwrap();
    write(&root, 0, 0);
    root
}

/// The files at `busy` ticks of work and `bytes` carried by the cable, with the idle at 1000 always.
fn write(root: &Path, busy: u64, bytes: u64) {
    std::fs::write(
        root.join("proc/stat"),
        format!("cpu  {busy} 0 0 1000 0 0 0 0 0 0\ncpu0 {busy} 0 0 1000 0 0 0 0 0 0\n"),
    )
    .unwrap();
    std::fs::write(
        root.join("proc/net/dev"),
        format!(
            "Inter-|   Receive\n face |bytes\n    lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0\nenp4s0: {bytes} 1 0 0 0 0 0 0 {bytes} 1 0 0 0 0 0 0\n wlan0: 7 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0\n"
        ),
    )
    .unwrap();
}

/// Runs the default main context until `done` holds; fails after a few seconds.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let context = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        context.iteration(false);
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Runs it for `times` intervals, for what must not happen.
fn a_while(times: u32) {
    let context = glib::MainContext::default();
    let end = Instant::now() + INTERVAL * times;
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A source on `root` and how many times it said it changed.
fn source(root: &Path) -> (Source, Rc<Cell<u32>>) {
    let samples = Rc::new(Cell::new(0));
    let counted = samples.clone();
    (
        Source::start(root.to_owned(), INTERVAL, move |_| counted.set(counted.get() + 1)),
        samples,
    )
}

#[test]
fn the_cards_are_told_from_what_the_kernel_makes() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let root = root("links");
    let mut found = links(&root.join("sys/class/net"));
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let told: Vec<_> = found
        .iter()
        .map(|link| (link.name.as_str(), link.physical, link.wireless))
        .collect();
    assert_eq!(
        told,
        [
            ("docker0", false, false),
            ("enp4s0", true, false),
            ("lo", false, false),
            ("wlan0", true, true)
        ]
    );
    // no such folder: no interface, not a failure
    assert_eq!(links(&root.join("nowhere")), Vec::<Link>::new());
}

#[test]
fn nothing_is_read_and_no_timer_runs_while_nobody_watches() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (source, samples) = source(&root("idle"));
    a_while(10);
    assert_eq!(samples.get(), 0);
    assert_eq!(source.sampler().consumers(), 0);
    assert_eq!(source.sampler().next(), None);
    assert_eq!(source.sampler().memory, None);
}

#[test]
fn watching_samples_the_files_every_interval_and_the_last_to_stop_watching_stops_it() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let root = root("watch");
    // each sample finds the processor 100 ticks busier and the cable 4000 bytes fuller
    let ticks = Rc::new(Cell::new(0u32));
    let source = {
        let (root, ticks) = (root.clone(), ticks.clone());
        Source::start(root.clone(), INTERVAL, move |_| {
            ticks.set(ticks.get() + 1);
            write(&root, 100 * u64::from(ticks.get()), 4000 * u64::from(ticks.get()));
        })
    };
    let watch = source.watch();
    assert_eq!(source.sampler().consumers(), 1);
    until("the first samples", || ticks.get() >= 3);
    // the processor was 100 busy of 100 in the span between two samples
    assert_eq!(source.sampler().cpu.percent, Some(100.0));
    assert_eq!(source.sampler().memory.map(|memory| memory.percent()), Some(25.0));
    let rate = source.sampler().network.rate.expect("two samples of the cable");
    // 4000 bytes in about 20 ms, however long the machine took: both ways alike, and moving
    assert!(rate.down > 1000.0 && rate.down == rate.up, "{rate:?}");
    assert!(!source.sampler().cpu.history.values().is_empty());

    // a second Widget watching changes nothing; the first leaving, neither
    let second = source.watch();
    assert_eq!(source.sampler().consumers(), 2);
    drop(watch);
    let before = ticks.get();
    until("still sampling", || ticks.get() >= before + 2);

    // the last leaves: nothing more is sampled, nothing wakes
    drop(second);
    assert_eq!(source.sampler().next(), None);
    a_while(2);
    let stopped = ticks.get();
    a_while(10);
    assert_eq!(ticks.get(), stopped, "no sample after the last watch went");

    // looking again starts over
    let again = source.watch();
    assert_eq!(source.sampler().cpu.percent, None);
    until("sampling again", || ticks.get() >= stopped + 2);
    drop(again);
}

#[test]
fn the_network_in_use_is_chosen_and_changed_while_watching() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let root = root("wanted");
    let count = Rc::new(Cell::new(0u64));
    let source = {
        let (root, count) = (root.clone(), count.clone());
        // the radio carries 100 bytes more at each sample, the cable nothing
        Source::start(root.clone(), INTERVAL, move |_| {
            count.set(count.get() + 1);
            std::fs::write(
                root.join("proc/net/dev"),
                format!(
                    "    lo: 0 1 0 0 0 0 0 0 0 1 0 0 0 0 0 0\nenp4s0: 5000 1 0 0 0 0 0 0 5000 1 0 0 0 0 0 0\n wlan0: {} 1 0 0 0 0 0 0 0 1 0 0 0 0 0 0\n",
                    100 * count.get()
                ),
            )
            .unwrap();
        })
    };
    source.set_wanted(Wanted::Wifi);
    let _watch = source.watch();
    until("the radio's rate", || source.sampler().network.rate.is_some());
    assert!(source.sampler().network.rate.unwrap().down > 0.0);
    // the connection in use became the cable: from the next sample, nothing moves on it
    source.set_wanted(Wanted::Wired);
    let seen = count.get();
    until("the cable's rate", || count.get() >= seen + 2);
    assert_eq!(source.sampler().network.rate, Some(Rate { down: 0.0, up: 0.0 }));
}

/// A folder of frames: for each of `loads` (ticks of work since the start, bytes on the cable
/// since the start), a folder shaped like `/`.
fn frames(name: &str, loads: &[(u64, u64)]) -> PathBuf {
    let frames = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("usage-{name}"));
    let _ = std::fs::remove_dir_all(&frames);
    for (n, (busy, bytes)) in loads.iter().enumerate() {
        write(&root(&format!("{name}/{n:04}")), *busy, *bytes);
    }
    frames
}

/// A source that replays `frames`, and how many times it said it changed.
fn source_of_frames(frames: &Path) -> (Source, Rc<Cell<u32>>) {
    let samples = Rc::new(Cell::new(0));
    let counted = samples.clone();
    (
        Source::replay(frames.to_owned(), INTERVAL, move |_| {
            counted.set(counted.get() + 1)
        }),
        samples,
    )
}

#[test]
fn a_replay_takes_every_frame_at_once_on_a_clock_of_its_own_and_then_holds_the_last() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // the files' idle never moves, so every tick between two frames is work: 100% both times
    let frames = frames("replay", &[(0, 0), (1000, 40_000), (4000, 100_000)]);
    let (source, samples) = source_of_frames(&frames);
    assert_eq!(samples.get(), 0, "nothing is read before the first watch");
    let watch = source.watch();
    assert_eq!(samples.get(), 1, "all of it at once, and told once");
    let sampler = source.sampler();
    assert_eq!(sampler.cpu.history.values(), [100.0, 100.0]);
    // frames are one interval apart on the clock of the replay, 20 ms: 40 000 bytes and then 60 000
    assert_eq!(sampler.network.down.values(), [2_000_000.0, 3_000_000.0]);
    let rate = sampler.network.rate.unwrap();
    assert_eq!((rate.down, rate.up), (3_000_000.0, 3_000_000.0));
    drop(sampler);
    // held: nothing more is read, with somebody watching
    a_while(10);
    assert_eq!(samples.get(), 1);
    assert_eq!(source.sampler().network.down.values(), [2_000_000.0, 3_000_000.0]);
    drop(watch);
}
