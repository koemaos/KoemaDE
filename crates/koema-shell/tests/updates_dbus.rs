//! The updates' D-Bus source, against a fake PackageKit on a private D-Bus bus that each test
//! starts and stops (`private_bus`, `private_packagekit`). Nothing here reads
//! `DBUS_SYSTEM_BUS_ADDRESS`: the PackageKit of whoever runs the tests is never asked anything,
//! and nothing is ever updated.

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

use koema_shell::updates::{Activity, Outcome, Running, dbus::Source};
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

/// A source on `bus`, and how often it said it changed.
fn source(bus: Option<&Bus>) -> (Source, Rc<Cell<u32>>) {
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let connection = bus.map(Bus::connect);
    let source = Source::start(connection.as_ref(), move |_| count.set(count.get() + 1));
    (source, notified)
}

fn two() -> Vec<Package> {
    vec![
        Package::new("linux", "6.2.1-1", Some(120_000_000)),
        Package::new("koema-a", "2.0-1", Some(1_500)),
    ]
}

/// The names of the updates the source lists, if it lists any.
fn names(source: &Source) -> Option<Vec<String>> {
    Some(source.updates()?.into_iter().map(|update| update.name).collect())
}

/// What the fake was asked, without the `SetHints` before each.
fn methods(pk: &Packagekit) -> Vec<String> {
    (pk.asked().into_iter())
        .map(|asked| asked.method)
        .filter(|method| method != "SetHints")
        .collect()
}

#[test]
fn the_list_has_name_version_repo_and_size_and_the_calls_are_made_as_the_page_needs() {
    in_own_context(|context| {
        let bus = Bus::start("updates-list");
        let mut updates = two();
        // one the backend gives no size for, and one that IgnorePkg blocks: not an update to make
        updates.push(Package::new("nosize", "1-1", None));
        let mut blocked = Package::new("held", "9-9", Some(5));
        blocked.info = 9;
        updates.push(blocked);
        let pk = Packagekit::start(&bus.address, updates);
        let (source, notified) = source(Some(&bus));
        assert!(!source.ready(), "nothing until PackageKit answers");
        source.refresh();
        until(context, "the list", || source.updates().is_some());
        assert!(source.ready() && notified.get() > 0);

        let listed = source.updates().unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|update| (
                    update.name.as_str(),
                    update.version.as_str(),
                    update.repo.as_str(),
                    update.size
                ))
                .collect::<Vec<_>>(),
            [
                ("linux", "6.2.1-1", "extra", Some(120_000_000)),
                ("koema-a", "2.0-1", "extra", Some(1_500)),
                ("nosize", "1-1", "extra", None),
            ],
            "the download size, not the installed one"
        );
        // the ids as the service gave them, for the update
        assert_eq!(listed[0].id, "linux;6.2.1-1;x86_64;extra");
        assert_eq!(source.running(), None);
        assert_eq!(source.outcome(), None);

        // GetUpdates with no filter, GetDetails for the ids listed; the hints of a person waiting
        assert_eq!(methods(&pk), ["GetUpdates", "GetDetails"]);
        let asked = pk.asked();
        assert!(asked.iter().all(|asked| asked.interactive), "{asked:?}");
        assert_eq!(asked[0].method, "SetHints");
        for hint in ["interactive=true", "background=false"] {
            assert!(asked[0].hints.iter().any(|h| h == hint), "{:?}", asked[0].hints);
        }
        assert!(asked[0].hints.iter().any(|hint| hint.starts_with("locale=")));
        assert_eq!(pk.asked_of("GetUpdates")[0].flags, 0);
        assert_eq!(
            pk.asked_of("GetDetails")[0].ids.len(),
            3,
            "the blocked one is not asked about"
        );
    });
}

#[test]
fn an_empty_list_is_an_updated_system_and_asks_no_details() {
    in_own_context(|context| {
        let bus = Bus::start("updates-empty");
        let pk = Packagekit::start(&bus.address, Vec::new());
        let (source, _) = source(Some(&bus));
        source.refresh();
        until(context, "the list", || source.updates().is_some());
        assert_eq!(source.updates(), Some(Vec::new()));
        assert_eq!(methods(&pk), ["GetUpdates"]);
        // nothing to update: the button does nothing
        source.update_all();
        assert_eq!(source.running(), None);
        assert_eq!(methods(&pk), ["GetUpdates"]);
    });
}

#[test]
fn check_now_refreshes_the_cache_by_force_and_then_lists_again() {
    in_own_context(|context| {
        let bus = Bus::start("updates-check");
        let pk = Packagekit::start(&bus.address, two());
        let (source, _) = source(Some(&bus));
        source.refresh();
        until(context, "the list", || source.updates().is_some());
        assert_eq!(names(&source).unwrap(), ["linux", "koema-a"]);

        // another one appears in the repository: only the search finds it
        pk.script
            .lock()
            .unwrap()
            .updates
            .push(Package::new("koema-b", "3-1", Some(7)));
        source.check_now();
        assert_eq!(
            source.running().map(|running| running.activity),
            Some(Activity::Searching),
            "running from the click"
        );
        until(context, "the new list", || {
            names(&source).is_some_and(|names| names.len() == 3)
        });
        until(context, "the end", || source.running().is_none());
        assert_eq!(
            methods(&pk),
            [
                "GetUpdates",
                "GetDetails",
                "RefreshCache",
                "GetUpdates",
                "GetDetails"
            ]
        );
        let refresh = &pk.asked_of("RefreshCache");
        assert_eq!(refresh.len(), 1);
        assert!(refresh[0].force && refresh[0].interactive);
        assert_eq!(
            source.outcome(),
            None,
            "a search that found something says nothing more"
        );
    });
}

#[test]
fn update_all_sends_every_id_only_trusted_shows_progress_and_then_the_result() {
    in_own_context(|context| {
        let bus = Bus::start("updates-all");
        let pk = Packagekit::start(&bus.address, two());
        let (source, _) = source(Some(&bus));
        source.refresh();
        until(context, "the list", || source.updates().is_some());
        let ids: Vec<String> = source
            .updates()
            .unwrap()
            .into_iter()
            .map(|update| update.id)
            .collect();

        source.update_all();
        assert_eq!(
            source.running(),
            Some(Running {
                activity: Activity::Preparing,
                percentage: None,
                package: None
            })
        );
        until(context, "PackageKit asked", || pk.updating());
        let asked = pk.asked_of("UpdatePackages");
        assert_eq!(asked.len(), 1);
        // every id of the list, and only trusted packages (`1 << ONLY_TRUSTED`), asking if needed
        assert_eq!(asked[0].ids, ids);
        assert_eq!(asked[0].flags, 1 << 1);
        assert!(asked[0].interactive);
        // both buttons are busy: another click changes nothing
        source.update_all();
        source.check_now();
        assert_eq!(pk.asked_of("UpdatePackages").len(), 1);
        assert!(pk.asked_of("RefreshCache").is_empty());

        pk.progress(8, 40, &ids[0]);
        until(context, "downloading", || {
            source.running()
                == Some(Running {
                    activity: Activity::Downloading,
                    percentage: Some(40),
                    package: Some("linux".to_owned()),
                })
        });
        pk.progress(9, 101, &ids[1]);
        until(context, "installing", || {
            source.running()
                == Some(Running {
                    activity: Activity::Installing,
                    percentage: None,
                    package: Some("koema-a".to_owned()),
                })
        });
        assert_eq!(source.outcome(), None);

        // it ends, and PackageKit says the list changed while the chain was still going: read after
        pk.finish();
        until(context, "the result", || {
            source.outcome().is_some() && source.running().is_none()
        });
        assert_eq!(source.outcome(), Some(Outcome::Updated { restart: false }));
        assert_eq!(source.updates(), Some(Vec::new()), "the list read again");
        assert_eq!(source.error(), None);
    });
}

#[test]
fn a_package_that_wants_a_restart_says_so() {
    in_own_context(|context| {
        let bus = Bus::start("updates-restart");
        let pk = Packagekit::start(&bus.address, two());
        pk.script.lock().unwrap().restart = Some(4);
        let (source, _) = source(Some(&bus));
        source.refresh();
        until(context, "the list", || source.updates().is_some());
        source.update_all();
        until(context, "PackageKit asked", || pk.updating());
        pk.finish();
        until(context, "the result", || {
            source.outcome().is_some() && source.running().is_none()
        });
        assert_eq!(source.outcome(), Some(Outcome::Updated { restart: true }));
    });
}

#[test]
fn a_failed_update_says_why_in_plain_words_and_keeps_the_list() {
    in_own_context(|context| {
        let bus = Bus::start("updates-failed");
        let pk = Packagekit::start(&bus.address, two());
        let (source, _) = source(Some(&bus));
        source.refresh();
        until(context, "the list", || source.updates().is_some());
        for (code, words) in [
            (26, "Outro programa está mexendo nos pacotes"),
            (2, "Sem conexão com a internet."),
            (30, "Um pacote não tem uma assinatura confiável"),
            (16, "Não foi possível terminar."),
        ] {
            source.update_all();
            until(context, "PackageKit asked", || pk.updating());
            pk.fail(code, "alpm: could not lock database /var/lib/pacman/db.lck");
            until(context, "the failure", || {
                source.outcome().is_some() && source.running().is_none()
            });
            let error = source.error().expect("a failure");
            assert!(error.starts_with(words), "{code}: {error}");
            // the service's own words are for the log
            assert!(!error.contains("alpm") && !error.contains("db.lck"), "{error}");
            assert_eq!(
                names(&source).unwrap(),
                ["linux", "koema-a"],
                "the system is as it was"
            );
        }
        // a new try forgets the failure
        source.update_all();
        assert_eq!(source.outcome(), None);
        until(context, "PackageKit asked", || pk.updating());
        pk.finish();
        until(context, "the result", || {
            source.outcome().is_some() && source.running().is_none()
        });
        assert_eq!(source.outcome(), Some(Outcome::Updated { restart: false }));
    });
}

#[test]
fn not_being_authorized_is_a_plain_refusal_both_when_the_call_and_when_the_transaction_says_it() {
    in_own_context(|context| {
        let bus = Bus::start("updates-denied");
        let pk = Packagekit::start(&bus.address, two());
        let (source, _) = source(Some(&bus));
        source.refresh();
        until(context, "the list", || source.updates().is_some());

        // the policy (or the password prompt) said no to the call itself
        pk.script.lock().unwrap().refused = Some("org.freedesktop.PackageKit.Transaction.RefusedByPolicy");
        source.update_all();
        until(context, "the refusal", || {
            source.error().is_some() && source.running().is_none()
        });
        assert_eq!(source.error().as_deref(), Some("O sistema não autorizou."));
        assert!(!pk.updating());
        assert!(
            pk.asked_of("UpdatePackages")[0].interactive,
            "the prompt was allowed"
        );

        // the same for a search
        source.check_now();
        until(context, "the second refusal", || {
            source.running().is_none() && !pk.asked_of("RefreshCache").is_empty()
        });
        assert_eq!(source.error().as_deref(), Some("O sistema não autorizou."));

        // or the transaction ran and said `not-authorized` (48)
        pk.script.lock().unwrap().refused = None;
        source.update_all();
        until(context, "PackageKit asked", || pk.updating());
        pk.fail(48, "not authorized");
        until(context, "the failure", || {
            source.outcome().is_some() && source.running().is_none()
        });
        assert_eq!(source.error().as_deref(), Some("O sistema não autorizou."));
        assert_eq!(names(&source).unwrap().len(), 2);
    });
}

#[test]
fn a_change_of_the_updates_that_packagekit_announces_is_read() {
    in_own_context(|context| {
        let bus = Bus::start("updates-changed");
        let pk = Packagekit::start(&bus.address, two());
        let (source, _) = source(Some(&bus));
        source.refresh();
        until(context, "the list", || source.updates().is_some());

        pk.change_updates(vec![Package::new("only", "1-1", Some(10))]);
        until(context, "the new list", || {
            names(&source) == Some(vec!["only".to_owned()])
        });
        pk.change_updates(Vec::new());
        until(context, "an empty list", || source.updates() == Some(Vec::new()));
    });
}

#[test]
fn the_service_absent_is_known_and_its_return_and_its_going_are_followed() {
    in_own_context(|context| {
        let bus = Bus::start("updates-absent");
        let (source, notified) = source(Some(&bus));
        assert!(!source.ready());
        source.refresh();
        until(context, "asked", || source.ready());
        assert_eq!(
            source.updates(),
            None,
            "no service on the bus: absent, said without a failure"
        );
        assert_eq!(source.error(), None);

        // buttons do nothing without it
        source.update_all();
        assert_eq!(source.running(), None);

        // it comes: nobody asks again, the source does
        let pk = Packagekit::start(&bus.address, two());
        until(context, "its return", || source.updates().is_some());
        assert_eq!(names(&source).unwrap(), ["linux", "koema-a"]);

        // it goes (and the bus cannot start it): absent again
        let before = notified.get();
        pk.service.quit();
        until(context, "its going", || source.updates().is_none());
        assert!(notified.get() > before);

        let _again = Packagekit::start(&bus.address, vec![Package::new("back", "1-1", None)]);
        until(context, "its second return", || {
            names(&source) == Some(vec!["back".to_owned()])
        });
    });
}

#[test]
fn without_a_bus_the_source_is_ready_and_absent_and_does_nothing() {
    in_own_context(|_| {
        let (source, notified) = source(None);
        assert!(source.ready());
        source.refresh();
        source.check_now();
        source.update_all();
        assert_eq!(
            (source.updates(), source.running(), source.outcome()),
            (None, None, None)
        );
        assert_eq!(notified.get(), 0);
    });
}
