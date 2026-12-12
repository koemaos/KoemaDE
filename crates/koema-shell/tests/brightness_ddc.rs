//! The source of the external monitors' brightness, against a fake `ddcutil` (the script
//! `fake_ddcutil.sh`, reached through a link in a folder of each test's own). No test here runs
//! the real program but the one marked `ignore`, which only reads.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::brightness::ddc::{Source, displays, luminance};

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// Runs the main context until `done` holds; fails after some seconds.
fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A folder for the test `name` with the fake program in it, and two monitors that answer.
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ddcutil-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    link(&dir);
    let block = |n: u32, bus: u32, connector: &str, model: &str| {
        format!(
            "Display {n}\n   I2C bus:          /dev/i2c-{bus}\n   DRM connector:    card1-{connector}\n   Monitor:          ACM:{model}:SN{n}\n\n"
        )
    };
    let detect = block(1, 5, "DP-1", "Tela A") + &block(2, 12, "DP-3", "Tela B");
    std::fs::write(dir.join("detect"), detect).unwrap();
    std::fs::write(dir.join("bus-5"), "90\n").unwrap();
    std::fs::write(dir.join("bus-12"), "40\n").unwrap();
    dir
}

/// The fake program, in `dir`, as a link: a script this process wrote could not always be run
/// at once ("text file busy").
fn link(dir: &Path) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_ddcutil.sh");
    std::os::unix::fs::symlink(script, dir.join("ddcutil")).unwrap();
}

/// What the fake was run with, in order.
fn calls(dir: &Path) -> Vec<String> {
    let calls = std::fs::read_to_string(dir.join("calls")).unwrap_or_default();
    calls.lines().map(str::to_owned).collect()
}

fn writes(dir: &Path) -> Vec<String> {
    calls(dir)
        .into_iter()
        .filter(|call| call.contains("setvcp"))
        .collect()
}

/// A source for the fake in `dir`, and how often it said it changed.
fn source(dir: &Path, patience: Duration) -> (Source, Rc<Cell<u32>>) {
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let source = Source::start(dir.join("ddcutil"), patience, move |_| count.set(count.get() + 1));
    (source, notified)
}

const PATIENCE: Duration = Duration::from_secs(5);

/// Each monitor as its bus, its value and its maximum.
fn lights(source: &Source) -> Vec<(u32, u32, u32)> {
    (source.monitors().iter())
        .map(|monitor| (monitor.display.bus, monitor.light.value, monitor.light.max))
        .collect()
}

/// What `ddcutil detect --terse` writes, as ddcutil 3.0.2 writes it
/// (`ddc_display_ref_reports.c` and `i2c_report_active_bus` in `i2c_bus_core.c`): each monitor a
/// block whose first line says whether it answers. Only a `Display N` does; a monitor without
/// DDC/CI, or with it turned off in its own menu, is an `Invalid display`, with the same lines
/// under it. None of the others is offered a brightness control.
#[test]
fn of_ddcutils_report_only_the_monitors_that_answer_are_taken() {
    let block = |head: &str, bus: u32, connector: &str| {
        format!(
            "{head}\n   I2C bus:          /dev/i2c-{bus}\n   DRM connector:    card1-{connector}\n   drm_connector_id: 1{bus}\n   Monitor:          ACM:Tela {bus}:SN{bus}\n\n"
        )
    };
    let report = [
        block("Display 1", 5, "DP-1"),
        block("Invalid display", 6, "HDMI-A-1"),
        block("Phantom display", 7, "DP-2"),
        block("Busy display", 8, "DP-3"),
        block("DDC_disabled", 9, "DP-4"),
        block("Removed display", 10, "DP-5"),
        block("Display 2", 12, "DP-6"),
    ]
    .concat();
    let taken: Vec<(u32, String, String)> = (displays(&report).into_iter())
        .map(|display| (display.bus, display.connector, display.model))
        .collect();
    assert_eq!(
        taken,
        [
            (5, "DP-1".into(), "Tela 5".into()),
            (12, "DP-6".into(), "Tela 12".into())
        ]
    );
}

#[test]
fn the_monitors_are_read_only_when_asked_and_one_that_does_not_answer_is_left_out() {
    in_own_context(|context| {
        let dir = folder("read");
        let (source, notified) = source(&dir, PATIENCE);
        for _ in 0..20 {
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(calls(&dir), Vec::<String>::new(), "nothing is run until asked");
        assert!(source.monitors().is_empty() && !source.busy());

        // asked, as when the Painel opens: the list, then each monitor, one run at a time
        source.refresh();
        source.refresh();
        until(context, "read", || !source.busy());
        assert_eq!(lights(&source), [(5, 90, 100), (12, 40, 100)]);
        assert_eq!(
            calls(&dir),
            [
                "detect --terse",
                "--bus 5 getvcp 10 --terse",
                "--bus 12 getvcp 10 --terse"
            ],
            "asked twice at once, read once"
        );
        assert_eq!(notified.get(), 1);
        let names: Vec<(String, String)> = (source.monitors().into_iter())
            .map(|monitor| (monitor.display.connector, monitor.display.model))
            .collect();
        assert_eq!(
            names,
            [("DP-1".into(), "Tela A".into()), ("DP-3".into(), "Tela B".into())]
        );

        // the same again: nothing to tell
        source.refresh();
        until(context, "read again", || !source.busy());
        assert_eq!(notified.get(), 1);
        // one stops answering, the other has a maximum that is not 100
        std::fs::remove_file(dir.join("bus-5")).unwrap();
        std::fs::write(dir.join("max-12"), "255\n").unwrap();
        source.refresh();
        until(context, "one left", || !source.busy());
        assert_eq!(lights(&source), [(12, 40, 255)]);
        assert_eq!(notified.get(), 2);
    });
}

#[test]
fn of_many_slides_while_a_run_is_under_way_only_the_last_is_written() {
    in_own_context(|context| {
        let dir = folder("slides");
        std::fs::write(dir.join("max-12"), "255\n").unwrap();
        let (source, _) = source(&dir, PATIENCE);
        source.refresh();
        until(context, "read", || !source.busy());
        // every run takes its time now, as the real program does
        std::fs::write(dir.join("sleep"), "0.3\n").unwrap();

        // ten slides in a row: the first is written at once, and of the rest only the last
        for position in [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 25.0] {
            source.slide(5, position);
        }
        // shown at once where the finger is, written or not yet
        assert_eq!(lights(&source)[0], (5, 25, 100));
        // another monitor meanwhile, and one that is not there
        source.slide(12, 0.0);
        source.slide(99, 50.0);
        until(context, "written", || !source.busy());
        assert_eq!(
            writes(&dir),
            [
                "--bus 5 --noverify setvcp 10 10",
                "--bus 5 --noverify setvcp 10 25",
                // the floor of a maximum of 255, never 0
                "--bus 12 --noverify setvcp 10 13",
            ]
        );
        assert_eq!(std::fs::read_to_string(dir.join("bus-5")).unwrap(), "25\n");
        assert_eq!(lights(&source), [(5, 25, 100), (12, 13, 255)]);
        // there already: nothing is run
        source.slide(5, 25.0);
        assert!(!source.busy());
    });
}

#[test]
fn a_write_goes_ahead_of_the_reads_that_wait_and_a_late_read_does_not_undo_it() {
    in_own_context(|context| {
        let dir = folder("order");
        let (source, _) = source(&dir, PATIENCE);
        source.refresh();
        until(context, "read", || !source.busy());
        std::fs::write(dir.join("sleep"), "0.3\n").unwrap();
        std::fs::remove_file(dir.join("calls")).unwrap();

        // the Painel opens again, and the finger moves while the first monitor is being read
        source.refresh();
        until(context, "the first monitor being read", || calls(&dir).len() == 2);
        source.slide(5, 60.0);
        until(context, "done", || !source.busy());
        assert_eq!(
            calls(&dir),
            [
                "detect --terse",
                "--bus 5 getvcp 10 --terse",
                "--bus 5 --noverify setvcp 10 60",
                "--bus 12 getvcp 10 --terse",
            ],
            "the write before the read that waited"
        );
        // what was read of it is older than what the finger asked
        assert_eq!(lights(&source), [(5, 60, 100), (12, 40, 100)]);
    });
}

#[test]
fn a_program_that_is_not_there_fails_or_hangs_leaves_no_monitors_and_the_next_run_works() {
    in_own_context(|context| {
        let dir = folder("broken");
        let (source, notified) = source(&dir, Duration::from_millis(400));
        // not installed
        std::fs::remove_file(dir.join("ddcutil")).unwrap();
        source.refresh();
        until(context, "given up", || !source.busy());
        assert!(source.monitors().is_empty());
        assert_eq!(notified.get(), 0, "none as before: nothing to tell");
        // installed since
        link(&dir);
        source.refresh();
        until(context, "read", || !source.busy());
        assert_eq!(source.monitors().len(), 2);

        // it fails: no monitors
        std::fs::write(dir.join("fail"), "").unwrap();
        source.refresh();
        until(context, "failed", || !source.busy());
        assert!(source.monitors().is_empty());
        std::fs::remove_file(dir.join("fail")).unwrap();
        source.refresh();
        until(context, "back", || !source.busy());
        assert_eq!(source.monitors().len(), 2);

        // it hangs, with a child of its own holding the pipe: killed, the wait given up
        std::fs::write(dir.join("hang"), "").unwrap();
        let started = Instant::now();
        source.refresh();
        until(context, "killed", || !source.busy());
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        assert!(source.monitors().is_empty());
        std::fs::remove_file(dir.join("hang")).unwrap();
        source.refresh();
        until(context, "back again", || !source.busy());
        assert_eq!(source.monitors().len(), 2);

        // gone between the reading and a slide: the monitor that could not be written leaves
        std::fs::remove_file(dir.join("ddcutil")).unwrap();
        source.slide(5, 50.0);
        until(context, "the write failed", || !source.busy());
        assert_eq!(lights(&source), [(12, 40, 100)]);
    });
}

/// The real `ddcutil` of this machine, read only: that what it prints is what the reader
/// expects, and that the source finds it by its bare name, as the shell runs it, and reads the
/// same. Nothing is written: `slide` is never called. Prints numbers, never a monitor's name.
/// Run by hand: `cargo test -p koema-shell --test brightness_ddc -- --ignored --nocapture`.
#[test]
#[ignore]
fn the_real_ddcutil_is_read_as_expected() {
    let run = |args: &[&str]| {
        let output = std::process::Command::new("ddcutil")
            .args(args)
            .output()
            .expect("ddcutil runs");
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    };
    let (ok, report) = run(&["detect", "--terse"]);
    let found = displays(&report);
    println!("detect: ok {ok}, {} monitor(s) that answer", found.len());
    let mut expected = Vec::new();
    for display in found {
        let bus = display.bus.to_string();
        let (ok, report) = run(&["--bus", &bus, "getvcp", "10", "--terse"]);
        let light = luminance(&report);
        println!(
            "bus {bus}: connector known {}, model known {}, getvcp ok {ok}, brightness {light:?}",
            !display.connector.is_empty(),
            !display.model.is_empty()
        );
        let (value, max) = light.expect("the terse line is as expected");
        expected.push((display.bus, value, max));
    }
    // the source, with the bare name the shell gives it
    in_own_context(|context| {
        let source = Source::start("ddcutil".into(), PATIENCE, |_| {});
        source.refresh();
        until(context, "read by the source", || !source.busy());
        println!("the source: {:?}", lights(&source));
        assert_eq!(lights(&source), expected);
    });
}
