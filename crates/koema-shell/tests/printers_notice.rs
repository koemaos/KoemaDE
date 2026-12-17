//! The Aviso of a print job that ended: what the watch tells of, against a fake CUPS on
//! a private socket, and the Aviso itself on a private session bus. Never the machine's CUPS.

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_cups;
#[allow(dead_code)]
mod private_objects;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use koema_shell::{
    notifications::dbus::{Owner, Service},
    printers::{
        Client, Error,
        notice::{Outcome, Told, Watch, post, quietly},
    },
};
use private_bus::Bus;

fn setup(
    name: &str,
) -> (
    Watch,
    std::sync::Arc<std::sync::Mutex<private_cups::World>>,
    PathBuf,
) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("cups.sock");
    let world = private_cups::start(&socket);
    (Watch::new(Client::new(&socket, "ana")), world, socket)
}

fn job(id: i32, state: i32) -> (i32, String, String, i32) {
    (id, "Sala".into(), format!("doc{id}.pdf"), state)
}

fn told(id: i32, outcome: Outcome) -> Told {
    Told {
        id,
        printer: "Sala".into(),
        name: format!("doc{id}.pdf"),
        outcome,
    }
}

#[test]
fn the_first_look_tells_nothing_and_each_ended_job_is_told_once() {
    let (mut watch, world, _) = setup("printers-notice-ended");
    {
        // history from before the Shell: not news
        let mut world = world.lock().unwrap();
        world.jobs = vec![job(3, 9), job(4, 8), job(5, 5)];
    }
    assert_eq!(watch.look(), Ok(vec![]));
    assert_eq!(watch.look(), Ok(vec![]), "nothing changed");
    {
        let mut world = world.lock().unwrap();
        world.jobs = vec![
            job(3, 9),
            job(4, 8),
            job(5, 9), // the one that was printing is done
            job(6, 8), // a job that failed
            job(7, 7), // cancelled by the user: no Aviso
            job(8, 7), // cancelled at the printer's panel
        ];
        world.reasons = vec![(7, "job-canceled-by-user"), (8, "job-canceled-at-device")];
    }
    assert_eq!(
        watch.look(),
        Ok(vec![
            told(5, Outcome::Done),
            told(6, Outcome::Failed),
            told(8, Outcome::CanceledAtPrinter)
        ])
    );
    assert_eq!(watch.look(), Ok(vec![]), "each is told once");
}

#[test]
fn a_stopped_job_is_told_once_while_it_stays_stopped() {
    let (mut watch, world, _) = setup("printers-notice-stopped");
    world.lock().unwrap().jobs = vec![job(2, 6)];
    assert_eq!(watch.look(), Ok(vec![]), "stopped before the Shell started");
    world.lock().unwrap().jobs = vec![job(2, 6), job(3, 6)];
    assert_eq!(watch.look(), Ok(vec![told(3, Outcome::Stopped)]));
    assert_eq!(watch.look(), Ok(vec![]));
    // restarted by the user (pending), then stopped again: told again
    world.lock().unwrap().jobs = vec![job(2, 6), job(3, 3)];
    assert_eq!(watch.look(), Ok(vec![]));
    world.lock().unwrap().jobs = vec![job(2, 6), job(3, 6)];
    assert_eq!(watch.look(), Ok(vec![told(3, Outcome::Stopped)]));
}

#[test]
fn cups_not_there_is_nothing_to_tell_and_nothing_forgotten() {
    let (mut watch, world, socket) = setup("printers-notice-absent");
    world.lock().unwrap().jobs = vec![job(1, 9)];
    assert_eq!(watch.look(), Ok(vec![]));
    // the socket goes away (CUPS stopped): the look says nothing, then CUPS is back with a new job
    let moved = socket.with_extension("away");
    std::fs::rename(&socket, &moved).unwrap();
    assert_eq!(watch.look(), Ok(vec![]));
    std::fs::rename(&moved, &socket).unwrap();
    world.lock().unwrap().jobs = vec![job(1, 9), job(2, 9)];
    assert_eq!(watch.look(), Ok(vec![told(2, Outcome::Done)]));
}

#[test]
fn the_texts_name_the_job_and_the_printer() {
    let (summary, body) = told(5, Outcome::Done).texts();
    assert_eq!(
        (summary.as_str(), body.as_str()),
        ("Impressão concluída", "doc5.pdf\nSala")
    );
    assert_eq!(told(5, Outcome::Failed).texts().0, "A impressão falhou");
    assert_eq!(
        told(5, Outcome::CanceledAtPrinter).texts().0,
        "Impressão cancelada na impressora"
    );
    assert_eq!(told(5, Outcome::Stopped).texts().0, "A impressão parou");
}

#[test]
fn the_aviso_reaches_the_notification_service() {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let session = Bus::start("printers-notice-session");
            let connection = session.connect();
            let service = Service::start(&connection, |_| {}).expect("the service starts");
            let until = |what: &str, mut done: Box<dyn FnMut() -> bool>| {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !done() {
                    while context.iteration(false) {}
                    assert!(Instant::now() < deadline, "timed out waiting: {what}");
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            let owner = service.clone();
            until("the name", Box::new(move || owner.owner() == Owner::Ours));
            context.block_on(post(&connection, &told(9, Outcome::Failed)));
            let counted = service.clone();
            until("the Aviso", Box::new(move || counted.count() == 1));
            let notice = service.history().remove(0);
            assert_eq!(notice.app_name, "Koema Shell");
            assert_eq!(notice.summary, "A impressão falhou");
            assert_eq!(notice.body, "doc9.pdf\nSala");
        })
        .unwrap();
}

#[test]
fn a_long_job_finishing_after_a_newer_short_one_is_still_told() {
    let (mut watch, world, _) = setup("printers-notice-order");
    world.lock().unwrap().jobs = vec![job(10, 5), job(9, 9)];
    assert_eq!(watch.look(), Ok(vec![]));
    // 11 was short and ended first; 10 ends later, with an id below the newest of the history
    world.lock().unwrap().jobs = vec![job(10, 5), job(11, 9), job(9, 9)];
    assert_eq!(watch.look(), Ok(vec![told(11, Outcome::Done)]));
    world.lock().unwrap().jobs = vec![job(10, 9), job(11, 9), job(9, 9)];
    assert_eq!(watch.look(), Ok(vec![told(10, Outcome::Done)]));
    assert_eq!(watch.look(), Ok(vec![]));
}

#[test]
fn a_stopped_job_resumed_and_completed_is_told_when_it_completes() {
    let (mut watch, world, _) = setup("printers-notice-resumed");
    world.lock().unwrap().jobs = vec![job(3, 6), job(4, 9)];
    assert_eq!(watch.look(), Ok(vec![]));
    world.lock().unwrap().jobs = vec![job(3, 3), job(4, 9)];
    assert_eq!(watch.look(), Ok(vec![]));
    world.lock().unwrap().jobs = vec![job(3, 9), job(4, 9)];
    assert_eq!(watch.look(), Ok(vec![told(3, Outcome::Done)]));
}

#[test]
fn another_users_jobs_are_never_told() {
    let (mut watch, world, _) = setup("printers-notice-others");
    assert_eq!(watch.look(), Ok(vec![]));
    {
        let mut world = world.lock().unwrap();
        world.jobs = vec![job(20, 9), job(21, 6), job(22, 9)];
        world.others = vec![20, 21];
    }
    assert_eq!(watch.look(), Ok(vec![told(22, Outcome::Done)]));
}

#[test]
fn an_empty_name_gets_a_text_and_a_failed_look_is_no_news() {
    let mut nameless = told(5, Outcome::Done);
    nameless.name = String::new();
    assert_eq!(nameless.texts().1, "Trabalho 5\nSala");
    assert_eq!(quietly(|| panic!("a look that panics")), vec![]);
    assert_eq!(quietly(|| Err(Error::Absent)), vec![]);
    assert_eq!(
        quietly(|| Ok(vec![told(1, Outcome::Done)])),
        vec![told(1, Outcome::Done)]
    );
}

#[test]
fn the_watch_is_cheap_when_there_is_nothing_to_watch() {
    let (mut watch, world, socket) = setup("printers-notice-idle");
    world.lock().unwrap().jobs = vec![job(2, 9)];
    let asked = || world.lock().unwrap().seen.len();
    assert_eq!(watch.tick(), Ok(vec![]));
    let first = asked();
    assert!(first > 0, "the first tick looks");
    assert_eq!(watch.tick(), Ok(vec![]));
    assert_eq!(asked(), first, "no jobs waiting: the next look is a minute away");
    // a job waiting makes every tick look
    world.lock().unwrap().jobs = vec![job(1, 5)];
    watch.look().unwrap();
    let before = asked();
    watch.tick().unwrap();
    assert!(asked() > before, "jobs not done: every tick looks");
    // no socket: nothing is asked, so nothing is started
    let moved = socket.with_extension("away");
    std::fs::rename(&socket, &moved).unwrap();
    assert_eq!(watch.tick(), Ok(vec![]));
    std::fs::rename(&moved, &socket).unwrap();
}

/// IPP lets a server send any name with its language (`nameWithLanguage`): the job is told by it,
/// as by one without.
#[test]
fn a_job_whose_name_comes_with_its_language_is_told_by_that_name() {
    let (mut watch, world, _) = setup("printers-notice-language");
    world.lock().unwrap().jobs = vec![job(3, 9)];
    assert_eq!(watch.look(), Ok(vec![]));
    {
        let mut world = world.lock().unwrap();
        world.jobs = vec![job(3, 9), job(4, 9), job(5, 9)];
        world.languaged = vec![4];
    }
    assert_eq!(
        watch.look(),
        Ok(vec![told(4, Outcome::Done), told(5, Outcome::Done)])
    );
}

/// CUPS answers a list of jobs from a lighter record for a job it has dropped from memory
/// (`copy_job_attrs`, the answer "from the job structure"), which can lack the name; the job
/// itself has it: a job the list gives no name is asked for it.
#[test]
fn a_job_the_list_gives_no_name_is_asked_for_it() {
    let (mut watch, world, _) = setup("printers-notice-nameless");
    world.lock().unwrap().jobs = vec![job(3, 9)];
    assert_eq!(watch.look(), Ok(vec![]));
    {
        let mut world = world.lock().unwrap();
        world.jobs = vec![job(3, 9), job(4, 9), job(5, 9)];
        world.nameless = vec![4];
    }
    assert_eq!(
        watch.look(),
        Ok(vec![told(4, Outcome::Done), told(5, Outcome::Done)])
    );
}

/// How late the Aviso of a short job is: it began and ended between two looks of a watch with
/// nothing to wait for, which looks once a minute, from a timer that fires every 10 s and a
/// little early (GLib rounds it to whole seconds). Jobs end every 7 s; the clock is the test's.
#[test]
fn the_aviso_of_a_job_that_began_and_ended_between_two_looks_is_at_most_a_minute_late() {
    use koema_shell::printers::notice::{IDLE_INTERVAL, INTERVAL};
    let (mut watch, world, _) = setup("printers-notice-delay");
    let tick = Duration::from_millis(u64::from(INTERVAL) * 1000 - 100);
    let base = Instant::now();
    let ends: Vec<Duration> = (0..60)
        .map(|n| Duration::from_millis(3_000 + 7_000 * n))
        .collect();
    let mut delays = Vec::new();
    for k in 0..90 {
        let now = tick * k;
        world.lock().unwrap().jobs = (ends.iter().enumerate())
            .filter(|(_, end)| **end <= now)
            .map(|(n, _)| job(10 + n as i32, 9))
            .collect();
        for told in watch.tick_at(base + now).unwrap() {
            delays.push(now - ends[(told.id - 10) as usize]);
        }
    }
    let (most, mean) = (
        delays.iter().max().copied().unwrap(),
        delays.iter().sum::<Duration>() / delays.len() as u32,
    );
    eprintln!(
        "the Aviso of a short job: {} told, the latest {most:?}, on average {mean:?}",
        delays.len()
    );
    assert!(
        delays.len() > 30,
        "most of the jobs were told of: {}",
        delays.len()
    );
    assert!(
        most <= Duration::from_secs(IDLE_INTERVAL),
        "at most the idle wait, {IDLE_INTERVAL} s: {most:?}"
    );
}
