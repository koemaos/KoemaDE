//! The aviso de atualizações, against a fake PackageKit on a private system bus and the
//! notification service on a private session bus (`private_bus`, `private_packagekit`). Nothing
//! here reads `DBUS_*_BUS_ADDRESS`: no PackageKit and no notification service of the machine that
//! runs the tests is ever asked, and nothing is ever updated.

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;
#[allow(dead_code)]
mod private_packagekit;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::{
    notifications::dbus::{Owner, Service},
    updates::notice::{ICON, Notice, Timing},
};
use private_bus::Bus;
use private_packagekit::{Package, Packagekit};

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

/// Runs the main context for a while, for what must not happen.
fn a_while(context: &glib::MainContext) {
    let end = Instant::now() + Duration::from_millis(150);
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The checks come each 200 ms, the first after 100 ms.
const TIMING: Timing = Timing {
    first: Duration::from_millis(100),
    every: Duration::from_millis(200),
};

/// The notification service and the watch on updates, each on a bus of its own, and how many times
/// the click on the Notificação opened the Painel.
struct Setup {
    // the buses last: they outlive what is on them
    service: Service,
    notice: Notice,
    opened: Rc<Cell<u32>>,
    _session: Bus,
}

/// Starts the service on a private session bus (`session`) and the watch on `system`'s bus, if any.
fn start(context: &glib::MainContext, session: &str, system: Option<&Bus>) -> Setup {
    start_with(context, session, system, None)
}

/// [`start`], keeping what was told of in the file `memory`.
fn start_with(
    context: &glib::MainContext,
    session: &str,
    system: Option<&Bus>,
    memory: Option<std::path::PathBuf>,
) -> Setup {
    let session = Bus::start(session);
    let connection = session.connect();
    let service = Service::start(&connection, |_| {}).expect("the service starts");
    until(context, "the Koema Shell owns the name", || {
        service.owner() == Owner::Ours
    });
    let opened = Rc::new(Cell::new(0));
    let count = opened.clone();
    // the same connection for both, as the shell has one
    let notice = Notice::start(
        &connection,
        system.map(Bus::connect).as_ref(),
        TIMING,
        memory,
        move || count.set(count.get() + 1),
    );
    Setup {
        service,
        notice,
        opened,
        _session: session,
    }
}

fn two() -> Vec<Package> {
    vec![
        Package::new("linux", "6.2.1-1", Some(120_000_000)),
        Package::new("koema-a", "2.0-1", Some(1_500)),
    ]
}

/// What the fake was asked, without the `SetHints` before each.
fn methods(pk: &Packagekit) -> Vec<String> {
    (pk.asked().into_iter())
        .map(|asked| asked.method)
        .filter(|method| method != "SetHints")
        .collect()
}

#[test]
fn the_first_check_comes_after_the_delay_and_tells_the_count_once_and_again_for_new_updates() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-count");
        let pk = Packagekit::start(&system.address, two());
        let setup = start(context, "updates-notice-session-count", Some(&system));
        // nothing is asked before the delay (the context has not run yet)
        assert!(pk.asked().is_empty());
        until(context, "the notice", || setup.service.count() == 1);

        let asked = methods(&pk);
        assert_eq!(
            &asked[..3],
            ["RefreshCache", "GetUpdates", "GetDetails"],
            "{asked:?}"
        );
        let refresh = pk.asked_of("RefreshCache");
        assert!(!refresh[0].force, "the database of PackageKit, not forced");
        assert!(
            !refresh[0].interactive,
            "no password is asked for a check nobody asked for"
        );
        let hints = &pk.asked_of("SetHints")[0].hints;
        assert!(hints.contains(&"interactive=false".to_owned()), "{hints:?}");
        assert!(hints.contains(&"background=true".to_owned()), "{hints:?}");

        let notice = setup.service.history().remove(0);
        assert_eq!(notice.app_name, "Koema Shell");
        assert_eq!(notice.summary, "Atualizações disponíveis");
        assert_eq!(notice.body, "2 atualizações");
        assert_eq!(
            notice.image,
            Some(koema_shell::notifications::Image::Named(ICON.to_owned()))
        );
        assert_eq!(notice.actions.len(), 1);
        assert_eq!(notice.actions[0].key, "default");
        assert_eq!(setup.service.on_screen().len(), 1, "it is shown");

        // the same updates at the checks that follow: no new notice
        until(context, "two more checks", || {
            pk.asked_of("RefreshCache").len() >= 3
        });
        a_while(context);
        assert_eq!(setup.service.count(), 1);
        assert_eq!(setup.service.history()[0].body, "2 atualizações");

        // a new update: told again, in the place of the old one
        let shown = setup.service.history()[0].id;
        pk.script
            .lock()
            .unwrap()
            .updates
            .push(Package::new("koema-b", "3-1", Some(7)));
        until(context, "the new notice", || {
            setup.service.history()[0].body == "3 atualizações"
        });
        assert_eq!(setup.service.count(), 1);
        assert_eq!(setup.service.history()[0].id, shown);
    });
}

#[test]
fn one_update_is_told_in_the_singular() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-one");
        let _pk = Packagekit::start(&system.address, vec![Package::new("linux", "6-1", None)]);
        let setup = start(context, "updates-notice-session-one", Some(&system));
        until(context, "the notice", || setup.service.count() == 1);
        assert_eq!(setup.service.history()[0].body, "1 atualização");
    });
}

#[test]
fn no_updates_is_no_notice() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-zero");
        let pk = Packagekit::start(&system.address, Vec::new());
        let setup = start(context, "updates-notice-session-zero", Some(&system));
        until(context, "two checks", || pk.asked_of("GetUpdates").len() >= 2);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
    });
}

#[test]
fn without_packagekit_there_is_nothing() {
    in_own_context(|context| {
        // a bus with no PackageKit on it, and a watch on no system bus at all
        let system = Bus::start("updates-notice-system-absent");
        let setup = start(context, "updates-notice-session-absent", Some(&system));
        a_while(context);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
        let setup = start(context, "updates-notice-session-nobus", None);
        a_while(context);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
    });
}

/// `shell.toml`'s `updates_notice = false` (what the installation image writes for its live
/// user): PackageKit is never asked, not even to refresh, and nothing is told. Without the key, or
/// without the file, the watch is on.
#[test]
fn with_the_key_off_in_shell_toml_packagekit_is_never_asked() {
    in_own_context(|context| {
        let dir = std::env::temp_dir().join(format!("koema-aviso-chave-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let system = Bus::start("updates-notice-system-off");
        let pk = Packagekit::start(&system.address, two());
        let session = Bus::start("updates-notice-session-off");
        let connection = session.connect();
        let service = Service::start(&connection, |_| {}).expect("the service starts");
        until(context, "the Koema Shell owns the name", || {
            service.owner() == Owner::Ours
        });
        let start = || {
            Notice::start_if_wanted(&dir, &connection, Some(&system.connect()), TIMING, None, || {})
        };

        std::fs::write(dir.join("shell.toml"), "updates_notice = false\n").unwrap();
        assert!(start().is_none());
        a_while(context);
        a_while(context);
        assert_eq!(methods(&pk), Vec::<String>::new(), "nothing is asked of PackageKit");
        assert_eq!(service.count(), 0);

        // a key that is not a boolean is an error of the file, and the watch stays on
        for text in ["updates_notice = \"no\"\n", "theme = \"Koema Claro\"\n"] {
            std::fs::write(dir.join("shell.toml"), text).unwrap();
            assert!(start().is_some(), "{text}");
        }
        std::fs::remove_file(dir.join("shell.toml")).unwrap();
        let notice = start().expect("on without the file");
        until(context, "the notice", || service.count() == 1);
        drop(notice);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn a_refusal_is_no_notice_and_no_list_is_asked() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-refused");
        let pk = Packagekit::start(&system.address, two());
        pk.script.lock().unwrap().refused = Some("org.freedesktop.PackageKit.Transaction.RefusedByPolicy");
        let setup = start(context, "updates-notice-session-refused", Some(&system));
        until(context, "two checks", || pk.asked_of("RefreshCache").len() >= 2);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
        assert!(pk.asked_of("GetUpdates").is_empty());
    });
}

#[test]
fn with_nao_perturbe_on_the_notice_goes_to_the_historico_without_an_aviso() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-quiet");
        let _pk = Packagekit::start(&system.address, two());
        let setup = {
            // on before the first check is made
            let session = Bus::start("updates-notice-session-quiet");
            let connection = session.connect();
            let service = Service::start(&connection, |_| {}).expect("the service starts");
            until(context, "the Koema Shell owns the name", || {
                service.owner() == Owner::Ours
            });
            service.set_do_not_disturb(true);
            let notice = Notice::start(&connection, Some(&system.connect()), TIMING, None, || {});
            (service, notice, session)
        };
        until(context, "the notice", || setup.0.count() == 1);
        assert_eq!(setup.0.history()[0].summary, "Atualizações disponíveis");
        assert!(setup.0.on_screen().is_empty(), "no Aviso");
    });
}

#[test]
fn the_click_on_the_notice_opens_the_painel_on_the_page() {
    in_own_context(|context| {
        let system = Bus::start("updates-notice-system-click");
        let _pk = Packagekit::start(&system.address, two());
        let setup = start(context, "updates-notice-session-click", Some(&system));
        // the click is known to the watch once the server's answer to its Notify came back
        until(context, "the notice", || setup.notice.shown() != 0);
        assert_eq!(setup.opened.get(), 0);
        setup
            .service
            .invoke(setup.service.history()[0].id, "default", None);
        until(context, "the opener", || setup.opened.get() == 1);
        a_while(context);
        assert_eq!(setup.opened.get(), 1);
    });
}

/// What was told of is kept across logins: the same updates at the next start are not told of
/// again, a new one is; and what was installed is forgotten.
#[test]
fn what_was_told_of_is_not_told_again_after_a_new_login() {
    in_own_context(|context| {
        let dir = std::env::temp_dir().join(format!("koema-aviso-memoria-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let memory = dir.join("koema/atualizacoes-avisadas");
        let system = Bus::start("updates-notice-system-memory");
        let pk = Packagekit::start(&system.address, two());

        // each login keeps its bus to the end: a bus that goes while the context still runs
        // takes its name from the notification service, which gio cannot take
        let first = start_with(
            context,
            "updates-notice-session-memory-1",
            Some(&system),
            Some(memory.clone()),
        );
        until(context, "the notice", || first.service.count() == 1);
        let told = std::fs::read_to_string(&memory).unwrap();
        assert_eq!(told.lines().count(), 2, "{told}");

        // a new login, the same updates: nothing
        let checks = pk.asked_of("GetUpdates").len();
        let second = start_with(
            context,
            "updates-notice-session-memory-2",
            Some(&system),
            Some(memory.clone()),
        );
        until(context, "a check", || pk.asked_of("GetUpdates").len() > checks);
        a_while(context);
        assert_eq!(second.service.count(), 0);

        // linux installed, koema-b new: told, and linux forgotten
        pk.script.lock().unwrap().updates = vec![
            Package::new("koema-a", "2.0-1", Some(1_500)),
            Package::new("koema-b", "3-1", Some(7)),
        ];
        let third = start_with(
            context,
            "updates-notice-session-memory-3",
            Some(&system),
            Some(memory.clone()),
        );
        until(context, "the new notice", || third.service.count() == 1);
        assert_eq!(third.service.history()[0].body, "2 atualizações");
        let told = std::fs::read_to_string(&memory).unwrap();
        assert!(told.contains("koema-b") && !told.contains("linux"), "{told}");
        std::fs::remove_dir_all(&dir).unwrap();
    });
}
