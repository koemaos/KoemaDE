//! What shows with no keyboard focus (the window switcher, the Avisos) is said to
//! Orca by hand, over its D-Bus service. A fake Orca on a private bus stands in for it: no real
//! Orca, speech or sound, and the session bus of whoever runs the tests is never touched.

#[allow(dead_code)] // the other tests use more of the private bus
mod private_bus;

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use gio::prelude::*;
use koema_shell::accessibility::say_on;
use private_bus::Bus;

const SERVICE: &str = "org.gnome.Orca1.Service";
const PATH: &str = "/org/gnome/Orca1/Service";
const XML: &str = r#"<node><interface name="org.gnome.Orca1.Service">
    <method name="PresentMessage"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>
</interface></node>"#;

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

#[test]
fn a_message_reaches_orcas_service_and_without_orca_nothing_happens() {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let bus = Bus::start("screen-reader-say");
            let shell = bus.connect();

            // Orca is not there: no error, nothing started
            say_on(&shell, "ninguém ouve");
            while context.iteration(false) {}

            let orca = bus.connect();
            let heard = Rc::new(RefCell::new(Vec::new()));
            let record = heard.clone();
            orca.register_object(PATH, &gio::DBusNodeInfo::for_xml(XML).unwrap().interfaces()[0])
                .method_call(move |_, _, _, _, method, arguments, invocation| {
                    assert_eq!(method, "PresentMessage");
                    record
                        .borrow_mut()
                        .push(arguments.child_value(0).str().unwrap().to_owned());
                    invocation.return_value(Some(&(true,).to_variant()));
                })
                .build()
                .unwrap();
            let owned = Rc::new(RefCell::new(false));
            let flag = owned.clone();
            let _name = gio::bus_own_name_on_connection(
                &orca,
                SERVICE,
                gio::BusNameOwnerFlags::NONE,
                move |_, _| *flag.borrow_mut() = true,
                |_, _| {},
            );
            until(&context, "Orca owns its name", || *owned.borrow());

            say_on(&shell, "Aviso de teste");
            say_on(&shell, "Brave Origin");
            until(&context, "the messages arrive", || heard.borrow().len() == 2);
            assert_eq!(*heard.borrow(), ["Aviso de teste", "Brave Origin"]);
        })
        .unwrap();
}
