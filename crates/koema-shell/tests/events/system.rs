//! The calendar file on the machine: written whole or not at all, watched, and never written over
//! when it is a file the person can still mend. Each test runs its own GLib main context, so they
//! do not wait for each other.

use std::{
    cell::Cell,
    ffi::OsString,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use glib::MainContext;
use koema_shell::events::{
    event::Event,
    ics::ParseErrorKind,
    store::Store,
    system::{Calendar, Error, Problem, path_in},
    time::When,
};

use crate::{date, store};

const GOOGLE: &str = include_str!("fixtures/google.ics");

/// Runs `test` with a main context of its own as the thread's, where the monitor and the timers
/// of the calendar are.
fn in_a_loop(test: impl FnOnce(&MainContext)) {
    let context = MainContext::new();
    context
        .with_thread_default(|| test(&context))
        .expect("the context is ours");
}

fn a_while(context: &MainContext, time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn until(context: &MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        context.iteration(false);
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A new, empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("events-system-{name}"));
    // an earlier run that left a folder it could not write in
    let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o755));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// The calendar at `path`, and how many times it said it changed.
fn open(path: &Path) -> (Rc<Calendar>, Rc<Cell<u32>>) {
    let changes = Rc::new(Cell::new(0));
    let counted = changes.clone();
    (
        Calendar::open(path.to_owned(), move || counted.set(counted.get() + 1)),
        changes,
    )
}

fn an_event(title: &str, day: u8) -> Event {
    Event::new(
        title,
        When::Date(date(2026, 12, day)),
        When::Date(date(2026, 12, day + 1)),
        1_797_000_000,
    )
}

fn titles(calendar: &Calendar) -> Vec<String> {
    calendar
        .store()
        .events()
        .map(|event| event.title.clone())
        .collect()
}

/// Whether the person running the tests is stopped by a folder with no write permission; root is not.
fn permissions_hold(folder: &Path) -> bool {
    let probe = folder.join("probe");
    fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
    let held = fs::write(&probe, b"x").is_err();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
    let _ = fs::remove_file(probe);
    held
}

fn list(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_calendar_is_in_the_data_folder_of_the_user() {
    let os = |text: &str| Some(OsString::from(text));
    assert_eq!(
        path_in(os("/data"), os("/home/ana")),
        Some(PathBuf::from("/data/koema/calendar.ics"))
    );
    assert_eq!(
        path_in(os(""), os("/home/ana")),
        Some(PathBuf::from("/home/ana/.local/share/koema/calendar.ics"))
    );
    assert_eq!(
        path_in(None, os("/home/ana")),
        Some(PathBuf::from("/home/ana/.local/share/koema/calendar.ics"))
    );
    assert_eq!(
        path_in(os("/data"), None),
        Some(PathBuf::from("/data/koema/calendar.ics"))
    );
    assert_eq!(path_in(None, None), None);
}

#[test]
fn a_calendar_that_is_not_there_is_empty_and_the_file_comes_with_the_first_event() {
    in_a_loop(|_| {
        let path = folder("first").join("data/koema/calendar.ics");
        let (calendar, changes) = open(&path);
        assert!(calendar.store().is_empty() && calendar.problem().is_none());
        assert!(
            path.parent().unwrap().is_dir() && !path.exists(),
            "the folder is made, the file waits for an event"
        );

        calendar
            .change(|store| store.add(an_event("Primeiro", 14)))
            .unwrap();
        assert_eq!(changes.get(), 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), calendar.store().to_text());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600,
            "private to the user"
        );
        assert_eq!(
            list(path.parent().unwrap()),
            ["calendar.ics"],
            "no temporary file is left"
        );

        // another program of the user, or the next login
        let (again, _) = open(&path);
        assert_eq!(titles(&again), ["Primeiro"]);
    });
}

#[test]
fn a_file_the_user_made_keeps_its_permissions_and_a_link_stays_a_link() {
    in_a_loop(|_| {
        let dir = folder("modes");
        let path = dir.join("calendar.ics");
        fs::write(&path, store(GOOGLE).to_text()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let (calendar, _) = open(&path);
        calendar.change(|store| store.add(an_event("Novo", 14))).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o644);

        // a calendar kept in another folder and linked here
        let elsewhere = dir.join("sync");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("agenda.ics"), "").unwrap();
        let link = dir.join("linked.ics");
        symlink(elsewhere.join("agenda.ics"), &link).unwrap();
        let (linked, _) = open(&link);
        linked
            .change(|store| store.add(an_event("Na nuvem", 14)))
            .unwrap();
        assert!(
            fs::symlink_metadata(&link).unwrap().file_type().is_symlink(),
            "the link is still a link"
        );
        assert!(
            fs::read_to_string(elsewhere.join("agenda.ics"))
                .unwrap()
                .contains("SUMMARY:Na nuvem")
        );
        assert_eq!(list(&elsewhere), ["agenda.ics"]);
    });
}

#[test]
fn a_write_that_fails_changes_nothing_on_disk_or_in_memory() {
    in_a_loop(|context| {
        let dir = folder("fails");
        if !permissions_hold(&dir) {
            eprintln!("skipped: the user running the tests is not held back by permissions");
            return;
        }
        let path = dir.join("calendar.ics");
        let (calendar, changes) = open(&path);
        calendar.change(|store| store.add(an_event("Antes", 14))).unwrap();
        let on_disk = fs::read(&path).unwrap();
        let before = changes.get();

        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let result = calendar.change(|store| store.add(an_event("Depois", 15)));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();

        let error = result.expect_err("the folder cannot be written in");
        assert!(matches!(error, Error::Io(_)), "{error:?}");
        assert!(error.text().starts_with("Erro no arquivo:"), "{}", error.text());
        assert_eq!(titles(&calendar), ["Antes"], "memory is as it was");
        assert_eq!(fs::read(&path).unwrap(), on_disk, "the file is as it was");
        assert_eq!(list(&dir), ["calendar.ics"], "no temporary file");
        a_while(context, Duration::from_millis(300));
        assert_eq!(
            changes.get(),
            before,
            "nobody was told of a change that did not happen"
        );
        // and it works again once it can
        calendar
            .change(|store| store.add(an_event("Depois", 15)))
            .unwrap();
        assert_eq!(titles(&calendar), ["Antes", "Depois"]);
    });
}

#[test]
fn a_change_that_is_not_allowed_writes_nothing() {
    in_a_loop(|_| {
        let path = folder("refused").join("calendar.ics");
        let (calendar, changes) = open(&path);
        let mut bad = an_event("Ruim", 14);
        bad.end = When::Date(date(2026, 12, 14));
        let error = calendar.change(|store| store.add(bad)).unwrap_err();
        assert!(matches!(error, Error::Event(_)));
        assert_eq!(error.text(), "O fim do evento não pode ser antes do início.");
        assert!(!path.exists());
        assert_eq!(changes.get(), 0);
    });
}

#[test]
fn what_the_calendar_wrote_itself_is_not_taken_for_a_change() {
    in_a_loop(|context| {
        let path = folder("own").join("calendar.ics");
        let (calendar, changes) = open(&path);
        for day in [14, 15, 16] {
            calendar
                .change(|store| store.add(an_event("Um", day)))
                .unwrap_or_else(|error| panic!("{error}"));
        }
        a_while(context, Duration::from_millis(700));
        assert_eq!(
            changes.get(),
            3,
            "one for each of its own changes and none for what the monitor saw"
        );
    });
}

#[test]
fn a_file_written_by_someone_else_is_read_whether_it_is_written_in_place_or_replaced() {
    in_a_loop(|context| {
        let dir = folder("outside");
        let path = dir.join("calendar.ics");
        let (calendar, changes) = open(&path);
        assert!(calendar.store().is_empty());

        // written in place, as an editor does
        fs::write(&path, store(GOOGLE).to_text()).unwrap();
        until(context, "the file written in place", || changes.get() >= 1);
        assert_eq!(calendar.store().len(), 4);
        assert!(calendar.problem().is_none());

        // replaced by a rename, as a sync program does
        let new = dir.join("incoming.tmp");
        fs::write(&new, store(GOOGLE).to_text().replace("Natal", "Natal da familia")).unwrap();
        fs::rename(&new, &path).unwrap();
        until(context, "the file replaced", || {
            titles(&calendar).contains(&"Natal da familia".to_string())
        });
        assert_eq!(calendar.store().len(), 4);

        // deleted, and put back from a backup
        let backup = dir.join("backup");
        fs::copy(&path, &backup).unwrap();
        fs::remove_file(&path).unwrap();
        until(context, "the file deleted", || calendar.store().is_empty());
        fs::copy(&backup, &path).unwrap();
        until(context, "the file back", || calendar.store().len() == 4);
        assert!(calendar.problem().is_none());
    });
}

#[test]
fn a_file_that_does_not_read_keeps_the_events_says_why_and_is_not_written_over() {
    in_a_loop(|context| {
        let path = folder("broken").join("calendar.ics");
        fs::write(&path, store(GOOGLE).to_text()).unwrap();
        let (calendar, changes) = open(&path);
        assert_eq!(calendar.store().len(), 4);

        // the user edits it and the text is not a calendar
        fs::write(&path, "isto nao e um calendario\n").unwrap();
        until(context, "the problem", || calendar.problem().is_some());
        assert_eq!(calendar.store().len(), 4, "what was in memory stays");
        let Some(Problem::Invalid(error)) = calendar.problem() else {
            panic!("{:?}", calendar.problem())
        };
        assert_eq!(error.kind, ParseErrorKind::NotCalendar);
        assert_eq!(changes.get(), 1, "the screen is told, to show the problem");
        let said = calendar.problem().unwrap().text();
        assert!(
            said.starts_with("O arquivo do calendário não pôde ser lido:"),
            "{said}"
        );

        // a change is refused, and the file is the user's
        let refused = calendar
            .change(|store| store.add(an_event("Novo", 14)))
            .unwrap_err();
        assert!(matches!(refused, Error::Blocked(_)), "{refused:?}");
        assert!(refused.text().contains("Corrija o arquivo"), "{}", refused.text());
        assert_eq!(fs::read_to_string(&path).unwrap(), "isto nao e um calendario\n");
        assert_eq!(calendar.store().len(), 4);

        // cut short, as a copy that did not finish is
        let whole = store(GOOGLE).to_text();
        fs::write(&path, &whole[..whole.len() / 2]).unwrap();
        until(
            context,
            "the cut file",
            || matches!(calendar.problem(), Some(Problem::Invalid(error)) if matches!(error.kind, ParseErrorKind::Unclosed(_))),
        );
        assert_eq!(calendar.store().len(), 4);

        // mended: it is read and works again
        fs::write(&path, store(GOOGLE).to_text().replace("Natal", "Natal mendado")).unwrap();
        until(context, "the mended file", || calendar.problem().is_none());
        assert!(titles(&calendar).contains(&"Natal mendado".to_string()));
        calendar.change(|store| store.add(an_event("Novo", 14))).unwrap();
        assert_eq!(calendar.store().len(), 5);
    });
}

#[test]
fn a_file_that_does_not_read_can_be_put_aside_and_is_not_deleted() {
    in_a_loop(|_| {
        let dir = folder("aside");
        let path = dir.join("calendar.ics");
        let (calendar, changes) = open(&path);
        assert_eq!(
            calendar.set_aside().unwrap(),
            None,
            "nothing is wrong, nothing is moved"
        );

        fs::write(&path, "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:cortado").unwrap();
        calendar.reload();
        assert!(calendar.problem().is_some());
        let aside = calendar.set_aside().unwrap().expect("it is moved");
        assert_eq!(aside, dir.join("calendar.ics.invalid"));
        assert_eq!(
            fs::read_to_string(&aside).unwrap(),
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:cortado",
            "all of it, as it was"
        );
        assert!(!path.exists() && calendar.problem().is_none() && calendar.store().is_empty());
        let told = changes.get();
        assert!(told >= 2);

        calendar.change(|store| store.add(an_event("Novo", 14))).unwrap();
        assert_eq!(titles(&calendar), ["Novo"]);
        // the second time the name is another one: the first is not written over
        fs::write(&path, "outro lixo").unwrap();
        calendar.reload();
        assert_eq!(
            calendar.set_aside().unwrap(),
            Some(dir.join("calendar.ics.invalid.2"))
        );
        assert_eq!(list(&dir), ["calendar.ics.invalid", "calendar.ics.invalid.2"]);
    });
}

#[test]
fn a_change_goes_on_top_of_the_file_as_it_is_now_not_on_what_was_read_before() {
    in_a_loop(|_| {
        let path = folder("fresh").join("calendar.ics");
        let (calendar, _) = open(&path);
        calendar.change(|store| store.add(an_event("A", 14))).unwrap();
        // someone else adds one, and the monitor has not been heard yet
        let mut theirs = store(&fs::read_to_string(&path).unwrap());
        theirs.add(an_event("B", 15)).unwrap();
        fs::write(&path, theirs.to_text()).unwrap();
        calendar.change(|store| store.add(an_event("C", 16))).unwrap();
        assert_eq!(titles(&calendar), ["A", "B", "C"]);
        assert_eq!(titles(&open(&path).0), ["A", "B", "C"]);
    });
}

#[test]
fn a_file_written_in_pieces_is_read_when_it_settles() {
    in_a_loop(|context| {
        let path = folder("pieces").join("calendar.ics");
        let (calendar, changes) = open(&path);
        let text = store(GOOGLE).to_text();
        for end in [50, 400, 800, text.len() / 2] {
            fs::write(&path, &text[..end]).unwrap();
        }
        fs::write(&path, &text).unwrap();
        until(context, "the whole file", || calendar.store().len() == 4);
        a_while(context, Duration::from_millis(400));
        assert!(calendar.problem().is_none(), "{:?}", calendar.problem());
        assert!(
            changes.get() <= 2,
            "{} calls for five writes in a row",
            changes.get()
        );
    });
}

#[test]
fn a_calendar_that_is_dropped_stops_watching() {
    in_a_loop(|context| {
        let path = folder("dropped").join("calendar.ics");
        let (calendar, changes) = open(&path);
        drop(calendar);
        fs::write(&path, store(GOOGLE).to_text()).unwrap();
        a_while(context, Duration::from_millis(500));
        assert_eq!(changes.get(), 0);
    });
}

#[test]
fn a_file_that_cannot_be_read_is_a_problem_until_it_can() {
    in_a_loop(|_| {
        let dir = folder("unreadable");
        let path = dir.join("calendar.ics");
        fs::write(&path, store(GOOGLE).to_text()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&path).is_ok() {
            eprintln!("skipped: the user running the tests can read any file");
            return;
        }
        let (calendar, _) = open(&path);
        assert!(
            matches!(calendar.problem(), Some(Problem::Unreadable(_))),
            "{:?}",
            calendar.problem()
        );
        assert!(
            calendar
                .problem()
                .unwrap()
                .text()
                .starts_with("Não foi possível ler o arquivo do calendário:")
        );
        assert!(matches!(
            calendar.change(|store| store.add(an_event("x", 14))),
            Err(Error::Blocked(_))
        ));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(calendar.reload());
        assert!(calendar.problem().is_none());
        assert_eq!(calendar.store().len(), 4);
    });
}

#[test]
fn a_file_to_import_comes_in_and_a_file_that_is_not_a_calendar_changes_nothing() {
    in_a_loop(|_| {
        let dir = folder("import");
        let path = dir.join("calendar.ics");
        let outside = dir.join("from-google.ics");
        fs::write(&outside, GOOGLE).unwrap();
        let (calendar, changes) = open(&path);

        let report = calendar.import(&outside).unwrap();
        assert_eq!(
            (report.added, report.updated, report.unchanged, report.ignored),
            (4, 0, 0, 0)
        );
        assert_eq!(calendar.store().len(), 4);
        assert_eq!(fs::read_to_string(&path).unwrap(), calendar.store().to_text());
        assert_eq!(changes.get(), 1);
        let again = calendar.import(&outside).unwrap();
        assert_eq!((again.added, again.updated, again.unchanged), (0, 0, 4));
        assert_eq!(changes.get(), 1, "nothing changed, nobody is told");

        let on_disk = fs::read(&path).unwrap();
        for (name, content) in [
            ("text.ics", &b"so um texto\n"[..]),
            ("empty.ics", b""),
            ("blank.ics", b"  \n\n"),
            ("cut.ics", b"BEGIN:VCALENDAR\nBEGIN:VEVENT\n"),
            (
                "latin1.ics",
                b"BEGIN:VCALENDAR\nSUMMARY:Reuni\xE3o\nEND:VCALENDAR\n",
            ),
        ] {
            let file = dir.join(name);
            fs::write(&file, content).unwrap();
            let error = calendar.import(&file).expect_err(name);
            assert!(matches!(error, Error::Invalid(_)), "{name}: {error:?}");
            assert!(!error.text().is_empty());
            assert_eq!(
                fs::read(&path).unwrap(),
                on_disk,
                "{name}: the calendar is as it was"
            );
            assert_eq!(calendar.store().len(), 4);
        }
        let missing = calendar.import(&dir.join("not-there.ics")).unwrap_err();
        assert!(matches!(missing, Error::Io(_)));
        assert_eq!(changes.get(), 1);

        // a calendar that does not read is not written over by an import either
        fs::write(&path, "lixo").unwrap();
        calendar.reload();
        assert!(matches!(calendar.import(&outside), Err(Error::Blocked(_))));
        assert_eq!(fs::read_to_string(&path).unwrap(), "lixo");
    });
}

#[test]
fn the_texts_for_the_person_are_in_the_session_language_and_say_what_to_do() {
    let blocked = Error::Blocked(Problem::Invalid(Store::parse(b"x\n").unwrap_err()));
    assert_eq!(
        blocked.text(),
        "O arquivo do calendário não pôde ser lido: O arquivo não é um calendário iCalendar (.ics). Corrija o arquivo, ou ponha-o de lado para começar um calendário novo."
    );
    let invalid = Error::Invalid(Store::parse(b"BEGIN:VCALENDAR\nVERSION:2.0\n").unwrap_err());
    assert_eq!(
        invalid.text(),
        "O arquivo não pôde ser lido: O componente VCALENDAR, aberto na linha 1, não foi fechado: o arquivo parece cortado."
    );
}
