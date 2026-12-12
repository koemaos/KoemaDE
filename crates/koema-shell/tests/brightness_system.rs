//! The brightness's source, against a folder of backlights of the test's own and a fake logind
//! on a private D-Bus bus (`private_bus`, `private_logind`). Nothing here reads
//! `/sys/class/backlight` nor `DBUS_SYSTEM_BUS_ADDRESS`: the screen and the logind of whoever
//! runs the tests are never touched.

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_logind;
#[allow(dead_code)]
mod private_objects;

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::brightness::system::{Source, read};
use private_bus::Bus;
use private_logind::Logind;

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// Runs the main context until `done` holds; fails after a few seconds.
fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs the context for a while, for what must not happen.
fn a_while(context: &glib::MainContext) {
    for _ in 0..20 {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// An empty folder of backlights for the test `name`.
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("backlight-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A backlight in `dir`, as the kernel shows one.
fn device(dir: &Path, name: &str, kind: &str, brightness: &str, max: &str) {
    let device = dir.join(name);
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("type"), format!("{kind}\n")).unwrap();
    std::fs::write(device.join("brightness"), format!("{brightness}\n")).unwrap();
    std::fs::write(device.join("max_brightness"), format!("{max}\n")).unwrap();
}

/// A source on `bus` and `dir`, and how often it said it changed.
fn source(bus: Option<&Bus>, dir: &Path) -> (Source, Rc<Cell<u32>>) {
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let connection = bus.map(Bus::connect);
    let source = Source::start(connection.as_ref(), dir.to_owned(), move |_| {
        count.set(count.get() + 1)
    });
    (source, notified)
}

#[test]
fn the_folder_is_read_and_what_is_no_backlight_is_no_screen() {
    let dir = folder("read");
    assert_eq!(read(&dir.join("not there")), None);
    assert_eq!(read(&dir), None, "an empty folder");
    // files that say nothing, a maximum of 0, a value above the maximum, a file in the way
    device(&dir, "empty", "raw", "", "");
    device(&dir, "zero", "raw", "0", "0");
    device(&dir, "over", "raw", "9", "8");
    device(&dir, "words", "raw", "bright", "very");
    std::fs::write(dir.join("a file"), "7").unwrap();
    std::fs::create_dir_all(dir.join("no files")).unwrap();
    assert_eq!(read(&dir), None);

    // of several, the kind the kernel says to prefer, then the first by name
    device(&dir, "radeon_bl0", "raw", "10", "255");
    assert_eq!(read(&dir).unwrap().name, "radeon_bl0");
    device(&dir, "thinkpad_screen", "platform", "3", "15");
    assert_eq!(read(&dir).unwrap().name, "thinkpad_screen");
    device(&dir, "acpi_video1", "firmware", "40", "100");
    device(&dir, "acpi_video0", "firmware", "50", "100");
    let chosen = read(&dir).unwrap();
    assert_eq!(
        (chosen.name.as_str(), chosen.value, chosen.max),
        ("acpi_video0", 50, 100)
    );
}

#[test]
fn a_slide_asks_logind_and_what_changes_outside_is_read() {
    in_own_context(|context| {
        let dir = folder("slide");
        device(&dir, "intel_backlight", "raw", "120", "400");
        let bus = Bus::start("brightness-slide");
        let logind = Logind::start(&bus.address);
        logind.script.lock().unwrap().backlights = Some(dir.clone());
        let (source, notified) = source(Some(&bus), &dir);
        // read at once; dimmed until the bus says logind is there
        assert_eq!(source.shown().unwrap().percent, 30);
        assert!(!source.shown().unwrap().enabled);
        source.slide(50.0);
        until(context, "logind there: live", || source.shown().unwrap().enabled);
        assert_eq!(logind.dimmed(), vec![], "nothing asked while dimmed");

        // a slide: logind is asked for the step, writes it, and it is read back
        source.slide(50.0);
        until(context, "50%", || source.shown().unwrap().percent == 50);
        assert_eq!(
            logind.dimmed(),
            [("backlight".to_owned(), "intel_backlight".to_owned(), 200)]
        );
        // there already: nothing asked
        source.slide(50.0);
        // to the bottom: the floor, never 0
        source.slide(0.0);
        until(context, "the floor", || source.shown().unwrap().percent == 5);
        assert_eq!(logind.dimmed().len(), 2);
        assert_eq!(logind.dimmed()[1].2, 20);

        // the notebook's own keys: seen when read, shown as it is, even below the floor
        let told = notified.get();
        std::fs::write(dir.join("intel_backlight/brightness"), "4\n").unwrap();
        source.read();
        assert_eq!(source.shown().unwrap().text, "1%");
        assert_eq!(notified.get(), told + 1);
        source.read();
        assert_eq!(notified.get(), told + 1, "nothing changed, nothing told");
        a_while(context);
        assert_eq!(logind.dimmed().len(), 2, "what is read is never written back");
    });
}

#[test]
fn a_refusal_dims_the_row_until_it_is_made_anew() {
    in_own_context(|context| {
        let dir = folder("refused");
        device(&dir, "intel_backlight", "raw", "120", "400");
        let bus = Bus::start("brightness-refused");
        let logind = Logind::start(&bus.address);
        logind.script.lock().unwrap().backlights = Some(dir.clone());
        logind.script.lock().unwrap().in_foreground = false;
        let (source, _) = source(Some(&bus), &dir);
        source.refresh();
        until(context, "live", || source.shown().unwrap().enabled);

        // another session is in front: refused, dimmed with why, the value as it was
        source.slide(80.0);
        until(context, "refused", || !source.shown().unwrap().enabled);
        let shown = source.shown().unwrap();
        assert_eq!(shown.why, "O sistema não deixou mudar o brilho desta tela");
        assert_eq!(shown.percent, 30);
        // nothing more is asked while dimmed
        source.slide(90.0);
        a_while(context);
        assert_eq!(logind.dimmed().len(), 1);

        // the row made anew: live again, and in front now it works
        logind.script.lock().unwrap().in_foreground = true;
        source.refresh();
        assert!(source.shown().unwrap().enabled);
        source.slide(80.0);
        until(context, "80%", || source.shown().unwrap().percent == 80);
    });
}

#[test]
fn without_logind_the_row_is_dimmed_and_without_a_screen_there_is_none() {
    in_own_context(|context| {
        let dir = folder("absent");
        // no screen the system dims: nothing to show, with or without logind
        let (none, _) = source(None, &dir);
        none.refresh();
        none.slide(50.0);
        assert_eq!(none.shown(), None);

        // a screen, and no system bus
        device(&dir, "intel_backlight", "raw", "120", "400");
        none.read();
        let shown = none.shown().expect("the screen appeared");
        assert_eq!(shown.why, "O serviço de sessão (logind) não está rodando");
        none.slide(50.0);

        // a bus with nobody on it, then logind comes, seen when the row is made anew
        let bus = Bus::start("brightness-absent");
        let (source, _) = source(Some(&bus), &dir);
        source.refresh();
        a_while(context);
        assert!(!source.shown().unwrap().enabled);
        let logind = Logind::start(&bus.address);
        logind.script.lock().unwrap().backlights = Some(dir.clone());
        source.refresh();
        until(context, "live", || source.shown().unwrap().enabled);
        // the screen goes: no row
        std::fs::remove_dir_all(dir.join("intel_backlight")).unwrap();
        source.read();
        assert_eq!(source.shown(), None);
        source.slide(50.0);
        a_while(context);
        assert_eq!(logind.dimmed(), vec![]);
    });
}

#[test]
fn a_slide_is_against_what_was_asked_last_and_nothing_read_meanwhile_is_shown() {
    in_own_context(|context| {
        let dir = folder("slow");
        device(&dir, "intel_backlight", "raw", "120", "400");
        let bus = Bus::start("brightness-slow");
        let logind = Logind::start(&bus.address);
        logind.script.lock().unwrap().backlights = Some(dir.clone());
        let (source, notified) = source(Some(&bus), &dir);
        // asked at the start too: live without the row being made
        until(context, "live", || source.shown().unwrap().enabled);

        // a slow backlight: up to 50%, then back to where it was before logind answers
        logind.script.lock().unwrap().brightness_waits = true;
        source.slide(50.0);
        source.slide(50.0);
        source.slide(30.0);
        until(context, "both asked", || logind.dimmed().len() == 2);
        let steps: Vec<u32> = logind.dimmed().iter().map(|asked| asked.2).collect();
        assert_eq!(steps, [200, 120], "the second is not taken for there already");
        // read on the timer meanwhile: the old step is not shown as news
        let told = notified.get();
        std::fs::write(dir.join("intel_backlight/brightness"), "77\n").unwrap();
        source.read();
        assert_eq!(notified.get(), told);
        assert_eq!(source.shown().unwrap().percent, 30);

        // answered: the last one asked is where the screen ends
        logind.script.lock().unwrap().brightness_waits = false;
        until(context, "answered", || {
            std::fs::read_to_string(dir.join("intel_backlight/brightness")).unwrap() == "120\n"
        });
        a_while(context);
        assert_eq!(source.shown().unwrap().percent, 30);
        // and reads count again
        std::fs::write(dir.join("intel_backlight/brightness"), "200\n").unwrap();
        source.read();
        assert_eq!(source.shown().unwrap().percent, 50);
    });
}
