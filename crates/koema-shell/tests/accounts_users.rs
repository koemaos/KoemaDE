//! The accounts list and its changes, against a fake AccountsService on a private D-Bus bus that
//! each test starts and stops. Nothing here reads `DBUS_SYSTEM_BUS_ADDRESS`: the accounts of
//! whoever runs the tests are never asked anything, and never changed.

#[allow(dead_code)]
mod private_accounts;
#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::accounts::{
    Account, Kind, Listed, delete_block, demote_block, hash, users::Source, valid_login,
};
use private_accounts::Accounts;
use private_bus::Bus;

const UID: u32 = 1000;

fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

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

fn icons(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("icons-users-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The service with maria (1000, administrator), and a source following it.
fn open(name: &str) -> (Bus, Accounts, Source, Rc<Cell<u32>>) {
    let bus = Bus::start(name);
    let accounts = Accounts::start(&bus.address, UID, "maria", "Maria Souza", true, &icons(name));
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let source = Source::start(Some(&bus.connect()), move |_| count.set(count.get() + 1));
    (bus, accounts, source, notified)
}

fn logins(source: &Source) -> Vec<String> {
    source
        .accounts()
        .into_iter()
        .map(|listed| listed.account.user_name)
        .collect()
}

#[test]
fn the_accounts_are_listed_and_the_service_coming_and_going_is_followed() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("users-list");
        assert!(!source.ready());
        until(context, "the list", || logins(&source) == ["maria"]);
        let maria = &source.accounts()[0];
        assert_eq!((maria.uid, maria.account.kind), (1000, Kind::Administrator));
        assert_eq!(maria.account.real_name, "Maria Souza");
        accounts.add_user(1001, "joao", "Joao Lima", false);
        until(context, "the other account", || {
            logins(&source) == ["maria", "joao"]
        });
        assert_eq!(source.accounts()[1].account.kind, Kind::Standard);
        // the type changed elsewhere is followed
        accounts.service.set(
            &source.accounts()[1].path,
            "org.freedesktop.Accounts.User",
            "AccountType",
            glib::variant::ToVariant::to_variant(&1i32),
        );
        until(context, "the promotion", || {
            source.accounts()[1].is_administrator()
        });
    });
}

#[test]
fn without_a_service_or_a_bus_there_are_no_accounts_and_nothing_is_asked() {
    in_own_context(|context| {
        let bus = Bus::start("users-absent");
        let source = Source::start(Some(&bus.connect()), |_| {});
        until(context, "asked once", || source.ready());
        assert!(source.accounts().is_empty());
        let none = Source::start(None, |_| {});
        assert!(none.ready() && none.accounts().is_empty());
        none.delete(1001, true);
        none.set_kind("/x", Kind::Standard);
        none.create("ana", "Ana", Kind::Standard, None, |made| assert!(!made));
        while context.iteration(false) {}
        assert!(none.error().is_none());
    });
}

#[test]
fn an_account_is_created_with_a_password_to_set_at_the_first_login() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("users-create-first");
        until(context, "the list", || !source.accounts().is_empty());
        let done = Rc::new(Cell::new(None));
        let told = done.clone();
        source.create("ana", "  Ana: Lima ", Kind::Administrator, None, move |made| {
            told.set(Some(made))
        });
        until(context, "created", || {
            done.get().is_some() && logins(&source) == ["maria", "ana"]
        });
        assert_eq!(done.get(), Some(true));
        let script = accounts.script.lock().unwrap();
        assert_eq!(script.created, [("ana".to_owned(), "Ana Lima".to_owned(), 1)]);
        assert_eq!(script.modes, [("ana".to_owned(), 1)]);
        assert!(script.passwords.is_empty());
        assert_eq!(script.interactive, [true, true], "both calls allowed the prompt");
        drop(script);
        assert_eq!(source.accounts()[1].uid, 1001);
        assert_eq!(accounts.kind_of("ana"), Some(1));
        assert!(source.error().is_none());
    });
}

#[test]
fn an_account_is_created_with_an_initial_password_given_only_as_a_hash() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("users-create-password");
        until(context, "the list", || !source.accounts().is_empty());
        let done = Rc::new(Cell::new(None));
        let told = done.clone();
        source.create(
            "ana",
            "Ana",
            Kind::Standard,
            Some("uma senha boa".to_owned()),
            move |made| told.set(Some(made)),
        );
        until(context, "created", || {
            done.get().is_some() && logins(&source) == ["maria", "ana"]
        });
        let script = accounts.script.lock().unwrap();
        assert!(script.modes.is_empty());
        let [(who, hashed)] = &script.passwords[..] else {
            panic!("one password: {:?}", script.passwords)
        };
        assert_eq!(who, "ana");
        assert!(hashed.starts_with("$y$") && !hashed.contains("senha"), "{hashed}");
        assert!(hash::verify("uma senha boa", hashed) && !hash::verify("outra", hashed));
        assert_ne!(
            hash::crypt("uma senha boa").unwrap(),
            *hashed,
            "a new salt each time"
        );
        assert_eq!(accounts.kind_of("ana"), Some(0));
    });
}

#[test]
fn a_refusal_and_a_login_that_exists_are_said_in_plain_words() {
    in_own_context(|context| {
        let (_bus, accounts, source, notified) = open("users-refuse");
        until(context, "the list", || !source.accounts().is_empty());
        let done = Rc::new(RefCell::new(Vec::new()));
        let told = done.clone();
        source.create("maria", "Outra", Kind::Standard, None, move |made| {
            told.borrow_mut().push(made)
        });
        until(context, "the refusal", || source.error().is_some());
        let text = source.error().unwrap();
        assert!(text.contains("already exists"), "{text}");
        assert_eq!(*done.borrow(), [false]);
        // the next change clears it, and a "no" of the system is the plain sentence
        accounts.script.lock().unwrap().refused = Some("org.freedesktop.Accounts.Error.PermissionDenied");
        source.delete(1000, false);
        until(context, "the other refusal", || {
            source.error().as_deref() == Some("Não foi possível mudar a conta: o sistema não autorizou.")
        });
        assert_eq!(logins(&source), ["maria"]);
        assert!(notified.get() > 0);
    });
}

#[test]
fn an_account_is_deleted_with_or_without_its_files_and_its_type_is_changed() {
    in_own_context(|context| {
        let (_bus, accounts, source, _) = open("users-delete");
        accounts.add_user(1001, "joao", "Joao", false);
        accounts.add_user(1002, "ana", "Ana", false);
        until(context, "the list", || source.accounts().len() == 3);
        source.delete(1001, true);
        until(context, "deleted", || logins(&source) == ["maria", "ana"]);
        source.delete(1002, false);
        until(context, "deleted too", || logins(&source) == ["maria"]);
        assert_eq!(
            accounts.script.lock().unwrap().deleted,
            [(1001, true), (1002, false)]
        );
        accounts.add_user(1003, "rui", "Rui", false);
        until(context, "rui", || source.accounts().len() == 2);
        let rui = source.accounts()[1].clone();
        source.set_kind(&rui.path, Kind::Administrator);
        until(context, "promoted", || source.accounts()[1].is_administrator());
        source.set_kind(&rui.path, Kind::Standard);
        until(context, "demoted", || !source.accounts()[1].is_administrator());
        let script = accounts.script.lock().unwrap();
        assert_eq!(script.kinds, [("rui".to_owned(), 1), ("rui".to_owned(), 0)]);
        assert!(
            script.interactive.iter().all(|asked| *asked),
            "{:?}",
            script.interactive
        );
    });
}

fn listed(uid: u64, kind: Kind) -> Listed {
    Listed {
        path: format!("/u/{uid}"),
        uid,
        account: Account {
            user_name: format!("u{uid}"),
            real_name: String::new(),
            icon_file: None,
            kind,
        },
    }
}

#[test]
fn the_own_account_and_the_last_administrator_are_kept() {
    let (me, other, boss) = (
        listed(1000, Kind::Administrator),
        listed(1001, Kind::Standard),
        listed(1002, Kind::Administrator),
    );
    let alone = [me.clone(), other.clone()];
    assert!(delete_block(&alone, &me, 1000).is_some(), "own account");
    assert!(delete_block(&alone, &other, 1000).is_none());
    assert!(demote_block(&alone, &me).is_some(), "the last administrator");
    assert!(
        demote_block(&alone, &other).is_none(),
        "a common one has no type to lose"
    );
    let two = [me.clone(), other.clone(), boss.clone()];
    assert!(demote_block(&two, &me).is_none() && demote_block(&two, &boss).is_none());
    assert!(delete_block(&two, &boss, 1000).is_none());
    assert!(
        delete_block(&two, &me, 1000).is_some(),
        "own, even with another administrator"
    );
    // an administrator who is not me and the only one: not deleted either
    let sole = [other.clone(), boss.clone()];
    assert!(delete_block(&sole, &boss, 1001).is_some());
    for good in ["ana", "ana_2", "a-b"] {
        assert!(valid_login(good));
    }
    for bad in ["", "Ana", "1ana", "a b", "ana:"] {
        assert!(!valid_login(bad));
    }
}
