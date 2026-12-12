//! Adding and removing a printer for someone CUPS' own policy refuses: through `cups-pk-helper`,
//! against a fake of it on a private bus (`private_bus`, `private_cupshelper`) and a fake CUPS on a
//! private socket. Nothing here reads `DBUS_SYSTEM_BUS_ADDRESS` or the machine's CUPS.

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_cups;
#[allow(dead_code)]
mod private_cupshelper;
#[allow(dead_code)]
mod private_objects;

use std::path::PathBuf;

use koema_shell::printers::{Admin, Client, Error};
use private_bus::Bus;
use private_cupshelper::Helper;

fn in_own_context<T>(test: impl FnOnce(&glib::MainContext) -> T) -> T {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap()
}

fn add() -> Admin {
    Admin::Add {
        name: "hp_local".into(),
        uri: "ipp://hp.local/ipp/print".into(),
    }
}

#[test]
fn an_add_is_three_calls_that_allow_the_password_prompt() {
    in_own_context(|context| {
        let bus = Bus::start("helper-add");
        let helper = Helper::start(&bus.address);
        let connection = bus.connect();
        context.block_on(add().through_helper(&connection)).unwrap();
        let script = helper.script.lock().unwrap();
        assert_eq!(
            script.calls,
            [
                "PrinterAdd('hp_local', 'ipp://hp.local/ipp/print', 'everywhere', '', '')",
                "PrinterSetEnabled('hp_local', true)",
                "PrinterSetAcceptJobs('hp_local', true, '')",
            ]
        );
        assert_eq!(script.interactive, [true, true, true]);
    });
}

#[test]
fn a_remove_is_one_call_and_what_the_service_says_is_shown() {
    in_own_context(|context| {
        let bus = Bus::start("helper-remove");
        let helper = Helper::start(&bus.address);
        let connection = bus.connect();
        let remove = Admin::Remove { name: "Sala".into() };
        context.block_on(remove.through_helper(&connection)).unwrap();
        assert_eq!(helper.script.lock().unwrap().calls, ["PrinterDelete('Sala',)"]);
        // the service's own error text is a refusal, and the add stops at it
        helper.script.lock().unwrap().answers = "client-error-not-possible".into();
        let refused = context.block_on(add().through_helper(&connection));
        assert!(matches!(&refused, Err(Error::Refused(why)) if why == "client-error-not-possible"));
        assert_eq!(
            helper.script.lock().unwrap().calls.len(),
            2,
            "no enabling of what was not made"
        );
    });
}

#[test]
fn polkit_saying_no_is_not_authorized_and_no_service_is_a_machine_without_the_package() {
    in_own_context(|context| {
        let bus = Bus::start("helper-refused");
        let connection = bus.connect();
        // nothing on the bus answers to the name, and a private bus starts nothing
        let missing = context.block_on(add().through_helper(&connection));
        assert!(
            matches!(&missing, Err(Error::Refused(why)) if why.contains("cups-pk-helper")),
            "{missing:?}"
        );
        let helper = Helper::start(&bus.address);
        for name in [
            "org.freedesktop.PolicyKit1.Error.NotAuthorized",
            "org.freedesktop.DBus.Error.AccessDenied",
        ] {
            helper.script.lock().unwrap().refused = Some(name);
            assert_eq!(
                context.block_on(add().through_helper(&connection)),
                Err(Error::NotAuthorized),
                "{name}"
            );
        }
    });
}

#[test]
fn cups_refusing_is_what_sends_the_page_to_the_helper() {
    // CUPS says no to a user outside `wheel` on its socket: `Admin::ipp` is that refusal, which the
    // view answers with the helper (the page's own test covers the click)
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("printers-admin-refused");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("cups.sock");
    let world = private_cups::start(&socket);
    let client = Client::new(&socket, "bia");
    let plan = client.plan_add("10.0.0.5").unwrap();
    assert_eq!(plan.name(), "10_0_0_5");
    world.lock().unwrap().admin_needs_auth = true;
    assert_eq!(plan.ipp(&client), Err(Error::NotAuthorized));
    assert_eq!(
        Admin::Remove { name: "Sala".into() }.ipp(&client),
        Err(Error::NotAuthorized)
    );
    // the same one goes through once CUPS lets the caller in (a user of `wheel`)
    world.lock().unwrap().admin_needs_auth = false;
    assert_eq!(plan.ipp(&client), Ok(()));
}

#[test]
fn an_add_that_cannot_enable_the_queue_deletes_it_and_says_why() {
    in_own_context(|context| {
        let bus = Bus::start("helper-enable-fails");
        let helper = Helper::start(&bus.address);
        let connection = bus.connect();
        helper.script.lock().unwrap().enable_answers = "client-error-not-possible".into();
        let failed = context.block_on(add().through_helper(&connection));
        assert!(matches!(&failed, Err(Error::Refused(why)) if why == "client-error-not-possible"));
        let calls = helper.script.lock().unwrap().calls.clone();
        assert_eq!(
            calls.last().map(String::as_str),
            Some("PrinterDelete('hp_local',)")
        );
        assert_eq!(calls.len(), 3, "added, enabled (refused), deleted: {calls:?}");
    });
}

#[test]
fn the_helper_breaking_is_not_blamed_on_cups() {
    in_own_context(|context| {
        let bus = Bus::start("helper-broken");
        let helper = Helper::start(&bus.address);
        let connection = bus.connect();
        helper.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.Failed");
        let failed = context.block_on(add().through_helper(&connection)).unwrap_err();
        assert!(matches!(failed, Error::Helper(_)), "{failed:?}");
        assert!(!failed.text().contains("CUPS"), "{}", failed.text());
    });
}
