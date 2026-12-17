//! The Controle parental below the window: the policy's answers, the Fila asking again when a task
//! starts, how long the reader takes, and the AppImage launcher agreeing with the shell's reader.
//! A made-up AccountsService on the test's own bus; nothing of this machine's accounts is asked.

#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_bus/mod.rs"]
mod private_bus;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_objects/mod.rs"]
mod private_objects;
#[allow(dead_code)]
#[path = "../../koema-shell/tests/private_accounts/mod.rs"]
mod private_accounts;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use glib::variant::ToVariant;
use koema_loja::{
    policy,
    queue::{End, Origin, Queue, Spec, State},
};
use koema_shell::accounts::{own_uid, parental};

fn pump(what: &str, mut done: impl FnMut() -> bool) {
    let context = glib::MainContext::ref_thread_default();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn spec(origin: Origin, removing: bool, ran: &Rc<Cell<u32>>) -> Spec {
    let ran = ran.clone();
    Spec {
        title: "x".to_owned(),
        icon: Default::default(),
        source: "x".to_owned(),
        key: format!("{origin:?}{removing}"),
        removing,
        from: origin,
        run: Box::new(move |_| {
            ran.set(ran.get() + 1);
            Box::pin(async { End::Done("feito".to_owned()) })
        }),
    }
}

fn state_of(queue: &Queue, origin: Origin, removing: bool) -> State {
    queue.of(&format!("{origin:?}{removing}")).unwrap().state()
}

/// One test body: the session's reader is one per thread, so the states follow each other here.
#[test]
fn the_policy_and_the_fila_follow_the_account_and_ask_again_when_a_task_starts() {
    let bus = private_bus::Bus::start("loja-politica");
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("icons-loja-politica");
    std::fs::create_dir_all(&dir).unwrap();
    let uid = own_uid();
    let accounts = private_accounts::Accounts::start(&bus.address, uid, "maria", "Maria Exemplo", false, &dir);
    accounts.enable_parental(uid);
    let connection = bus.connect();

    // before the reader: nothing is known, so nothing from outside and no installing (and, with no
    // reader started at all, nothing is limited)
    assert!(policy::ready() && policy::may_install());
    let started = Instant::now();
    parental::start_session(Some(&connection), uid);
    assert!(!policy::ready() && !policy::may_install() && !policy::outside_sources_allowed());
    pump("the first answer", policy::ready);
    eprintln!("MEASURE the reader answered in {:?}", started.elapsed());
    // no limit: all open
    assert!(policy::may_install() && policy::may_install_flatpak() && policy::outside_sources_allowed() && policy::appimages_allowed());

    let queue = Queue::default();
    let ran = Rc::new(Cell::new(0));
    // a limit comes: an age. Installing is still allowed, AppImage and the AUR are not
    accounts.set_parental_elsewhere(uid, "OarsFilter", ("oars-1.1", std::collections::HashMap::from([("violence-realistic".to_owned(), "mild".to_owned())])).to_variant());
    pump("the age", || !policy::outside_sources_allowed());
    assert!(policy::may_install() && !policy::appimages_allowed());
    queue.add(spec(Origin::Outside, false, &ran));
    queue.add(spec(Origin::Repository, false, &ran));
    pump("the tasks end", || queue.active() == 0);
    assert!(matches!(state_of(&queue, Origin::Outside, false), State::Failed { .. }), "{:?}", state_of(&queue, Origin::Outside, false));
    assert!(matches!(state_of(&queue, Origin::Repository, false), State::Done(_)));
    assert_eq!(ran.get(), 1, "only the repository's task ran");
    let State::Failed { what, .. } = state_of(&queue, Origin::Outside, false) else { unreachable!() };
    assert!(what.contains("AppImage") && what.contains("AUR"), "{what}");

    // the system-wide permission is apart: a Flatpak waits for it, the repositories do not
    accounts.set_parental_elsewhere(uid, "AllowSystemInstallation", false.to_variant());
    pump("the system installing", || !policy::may_install_flatpak());
    assert!(policy::may_install());
    ran.set(0);
    queue.dismiss_ended();
    queue.add(spec(Origin::Flatpak, false, &ran));
    queue.add(spec(Origin::Repository, false, &ran));
    pump("the tasks end", || queue.active() == 0);
    assert!(matches!(state_of(&queue, Origin::Flatpak, false), State::Failed { .. }));
    assert!(matches!(state_of(&queue, Origin::Repository, false), State::Done(_)));
    assert_eq!(ran.get(), 1);

    // no installing at all: nothing is installed, but a removal goes on (polkit and malcontent say
    // what the account may take off; the Fila does not say it again)
    accounts.set_parental_elsewhere(uid, "AllowUserInstallation", false.to_variant());
    pump("no installing", || !policy::may_install());
    ran.set(0);
    queue.dismiss_ended();
    queue.add(spec(Origin::Repository, false, &ran));
    queue.add(spec(Origin::Repository, true, &ran));
    pump("the tasks end", || queue.active() == 0);
    let State::Failed { what, .. } = state_of(&queue, Origin::Repository, false) else { panic!("an install was not refused") };
    assert_eq!(what, "Quem administra o computador escolheu que esta conta não instala aplicativos.");
    assert!(matches!(state_of(&queue, Origin::Repository, true), State::Done(_)));
    assert_eq!(ran.get(), 1);

    // a limit that came while a task waited is the one that counts when its turn comes: the task
    // in front holds the turn while the limit arrives
    accounts.set_parental_elsewhere(uid, "AllowUserInstallation", true.to_variant());
    accounts.set_parental_elsewhere(uid, "AllowSystemInstallation", true.to_variant());
    pump("installing again", policy::may_install);
    queue.dismiss_ended();
    ran.set(0);
    let gate = Rc::new(Cell::new(false));
    let first = {
        let (gate, ran) = (gate.clone(), ran.clone());
        Spec {
            title: "primeiro".to_owned(),
            icon: Default::default(),
            source: "x".to_owned(),
            key: "primeiro".to_owned(),
            removing: true,
            from: Origin::Repository,
            run: Box::new(move |_| {
                Box::pin(async move {
                    while !gate.get() {
                        glib::timeout_future(Duration::from_millis(5)).await;
                    }
                    ran.set(ran.get() + 1);
                    End::Done("feito".to_owned())
                })
            }),
        }
    };
    queue.add(first);
    queue.add(spec(Origin::Repository, false, &ran));
    accounts.set_parental_elsewhere(uid, "AllowUserInstallation", false.to_variant());
    pump("the limit", || !policy::may_install());
    gate.set(true);
    pump("the tasks end", || queue.active() == 0);
    assert!(matches!(state_of(&queue, Origin::Repository, false), State::Failed { .. }));
    assert_eq!(ran.get(), 1, "only the first ran");
}

/// The launcher of the AppImages reads AccountsService by itself (it does not link the shell): it
/// must say what the shell's reader says, for every state the shell tells apart.
#[test]
fn the_appimage_launcher_agrees_with_the_shells_reader() {
    // a context of its own: the other test of this file uses the default one at the same time
    glib::MainContext::new().with_thread_default(launcher_and_shell).unwrap();
}

fn launcher_and_shell() {
    let bus = private_bus::Bus::start("loja-lancador");
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("icons-loja-lancador");
    std::fs::create_dir_all(&dir).unwrap();
    let (admin, child) = (1000, 1001);
    let accounts = private_accounts::Accounts::start(&bus.address, admin, "maria", "Maria", true, &dir);
    accounts.add_user(child, "joao", "Joao", false);
    let connection = bus.connect();
    // the two readers, asked the same at each state
    let launcher = |uid: u32| {
        let said = koema_appimage::account::limited_on(&connection, uid);
        let shell = parental::Source::start(Some(&connection), uid, |_| {});
        pump("the shell's reader", || shell.ready());
        assert_eq!(said, !shell.control().allows_outside_sources(), "the launcher and the shell disagree: {:?}", shell.control());
        said
    };
    let oars = |value: &str| ("oars-1.1", std::collections::HashMap::from([("violence-cartoon".to_owned(), value.to_owned())])).to_variant();
    // no interface: no limit
    assert!(!launcher(child));
    accounts.enable_parental(child);
    assert!(!launcher(child), "the defaults limit nothing");
    // each limit
    accounts.set_parental_elsewhere(child, "OarsFilter", oars("none"));
    assert!(launcher(child));
    accounts.set_parental_elsewhere(child, "OarsFilter", ("oars-1.1", std::collections::HashMap::<String, String>::new()).to_variant());
    accounts.set_parental_elsewhere(child, "AppFilter", (false, vec!["/usr/bin/x".to_owned()]).to_variant());
    assert!(launcher(child));
    // the administrator's choice to show what has no rating limits nothing by itself
    accounts.set_parental_elsewhere(child, "AppFilter", (false, vec![parental::SHOW_UNRATED.to_owned()]).to_variant());
    assert!(!launcher(child));
    accounts.set_parental_elsewhere(child, "AppFilter", (true, Vec::<String>::new()).to_variant());
    assert!(launcher(child));
    accounts.set_parental_elsewhere(child, "AppFilter", (false, Vec::<String>::new()).to_variant());
    accounts.set_parental_elsewhere(child, "AllowUserInstallation", false.to_variant());
    assert!(launcher(child));
    // an account that is not there, and an administrator, are not limited
    assert!(!launcher(4242));
    accounts.enable_parental(admin);
    accounts.set_parental_elsewhere(admin, "OarsFilter", oars("none"));
    assert!(!launcher(admin));
    // what cannot be read is the strictest, as the shell reads it
    accounts.set_parental_elsewhere(child, "AllowUserInstallation", true.to_variant());
    accounts.script.lock().unwrap().answer = Some(("não é o que se espera",).to_variant());
    assert!(launcher(child));
    accounts.script.lock().unwrap().answer = None;
    accounts.script.lock().unwrap().get_error = Some("org.freedesktop.DBus.Error.AccessDenied");
    assert!(launcher(child));
    // a service that is there and never answers is not the same as none
    accounts.script.lock().unwrap().stuck = true;
    assert!(launcher(child));
}
