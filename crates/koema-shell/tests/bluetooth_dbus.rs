//! The Bluetooth's D-Bus source, against a fake BlueZ on a private D-Bus bus that each test
//! starts and stops (`private_bus`, `private_bluez`). Nothing here reads
//! `DBUS_SYSTEM_BUS_ADDRESS`: the BlueZ of whoever runs the tests is never touched.

#[allow(dead_code)]
mod private_bluez;
#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gio::prelude::*;
use glib::variant::ToVariant;
use koema_shell::bluetooth::{Question, Service, Shown, UNBLOCK, dbus::Source};
use private_bluez::{Bluez, Connect, Pairing, battery, device, device_path, with};
use private_bus::Bus;

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// The contexts a test runs.
trait Contexts {
    fn run(&self);
}

impl Contexts for glib::MainContext {
    fn run(&self) {
        while self.iteration(false) {}
    }
}

struct Both<'a>(&'a glib::MainContext, &'a glib::MainContext);

impl Contexts for Both<'_> {
    fn run(&self) {
        self.0.run();
        self.1.run();
    }
}

/// Runs the main context until `done` holds; fails after a few seconds.
fn until(context: &impl Contexts, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        context.run();
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The proof ADR 0007 asked for: gio's client-side copy of a service's list of objects, built
/// without blocking, tells a source that is not `Send` of a property that changed, of an object
/// that came, and of the service going and coming back. But it tells it on the global main
/// context, not on the one of the thread that asked: without the global one run here, nothing
/// arrives. Two tests doing so in one binary would run each other's handlers on the wrong
/// thread, so the sources subscribe to the signals themselves (`system_objects`), and this is
/// the one test that runs the global context.
#[test]
fn gios_object_manager_client_tells_a_local_source_what_changes_on_the_global_context() {
    in_own_context(|own| {
        let global = glib::MainContext::default();
        let _acquired = global.acquire().expect("no other test runs the global context");
        // `until` runs both
        let context = &Both(own, &global);
        let bus = Bus::start("bluetooth-gio-proof");
        let connection = bus.connect();
        let flags = gio::DBusObjectManagerClientFlags::DO_NOT_AUTO_START;

        // with no owner it is built all the same, empty
        let made = Rc::new(RefCell::new(None));
        let client = gio::DBusObjectManagerClient::new_future(&connection, flags, private_bluez::NAME, "/");
        glib::spawn_future_local({
            let made = made.clone();
            async move { *made.borrow_mut() = Some(client.await) }
        });
        until(context, "the client, with no service", || made.borrow().is_some());
        let client = made
            .take()
            .unwrap()
            .expect("a client though nobody owns the name");
        assert_eq!(client.name_owner(), None);
        assert!(client.objects().is_empty());

        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let log = seen.clone();
        client.connect_local("interface-proxy-properties-changed", false, move |values| {
            let path = values[1].get::<gio::DBusObjectProxy>().unwrap().object_path();
            let interface = values[2].get::<gio::DBusProxy>().unwrap().interface_name();
            let changed = values[3].get::<glib::Variant>().unwrap();
            log.borrow_mut().push(format!("{path} {interface} {changed}"));
            None
        });
        let log = seen.clone();
        client.connect_local("object-added", false, move |values| {
            let path = values[1].get::<gio::DBusObject>().unwrap().object_path();
            log.borrow_mut().push(format!("added {path}"));
            None
        });
        let log = seen.clone();
        client.connect_local("notify::name-owner", false, move |values| {
            let client = values[0].get::<gio::DBusObjectManagerClient>().unwrap();
            log.borrow_mut()
                .push(format!("owner {}", client.name_owner().is_some()));
            None
        });
        let said = |what: &str| seen.borrow().iter().any(|line| line == what);

        // the service comes: its objects are listed
        let bluez = Bluez::start(
            &bus.address,
            Some("off"),
            vec![device("Fone", "audio-headset", true, false)],
        );
        until(context, "the service's objects", || {
            said("owner true") && client.objects().len() == 3
        });
        let adapter =
            DBusObjectManagerExt::interface(&client, private_bluez::ADAPTER, "org.bluez.Adapter1").unwrap();
        let adapter = adapter.downcast::<gio::DBusProxy>().unwrap();
        assert_eq!(
            adapter.cached_property("Powered").unwrap().get::<bool>(),
            Some(false)
        );

        // a property changes: told, and the copy has the new value with no call
        bluez.set_power_state("on");
        until(context, "the change", || {
            said("/org/bluez/hci0 org.bluez.Adapter1 {'Powered': <true>}")
        });
        assert_eq!(
            adapter.cached_property("Powered").unwrap().get::<bool>(),
            Some(true)
        );

        // an object comes
        bluez.service.add(
            &private_bluez::device_path(2),
            device("Teclado", "input-keyboard", true, false),
        );
        until(context, "the new device", || {
            said(&format!("added {}", private_bluez::device_path(2)))
        });

        // the service goes: no owner, no objects; and comes back
        bluez.service.quit();
        until(context, "the service gone", || {
            said("owner false") && client.objects().is_empty()
        });
        seen.borrow_mut().clear();
        let _again = Bluez::start(&bus.address, Some("on"), vec![]);
        until(context, "the service back", || {
            said("owner true") && client.objects().len() == 2
        });
    });
}

/// A source on `bus`, with `rfkill` for the system's block, and how often it said it changed.
fn source(bus: Option<&Bus>, rfkill: &str) -> (Source, Rc<Cell<u32>>) {
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let connection = bus.map(Bus::connect);
    let rfkill = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(rfkill);
    let source = Source::start(connection.as_ref(), rfkill, move |_| count.set(count.get() + 1));
    (source, notified)
}

/// The devices shown, each as its name and state.
fn devices(shown: &Shown) -> Vec<(String, String)> {
    (shown.devices.iter())
        .map(|device| (device.name.clone(), device.state.clone()))
        .collect()
}

fn listed(names: &[(&str, &str)]) -> Vec<(String, String)> {
    names
        .iter()
        .map(|(name, state)| (name.to_string(), state.to_string()))
        .collect()
}

/// Runs the context for a while, for what must not happen.
fn a_while(context: &glib::MainContext) {
    for _ in 0..20 {
        context.run();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_paired_devices_show_and_a_click_connects_and_disconnects_them() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-devices");
        let bluez = Bluez::start(
            &bus.address,
            Some("on"),
            vec![
                device("Teclado", "input-keyboard", true, false),
                device("Fone", "audio-headset", true, true),
                device("De passagem", "phone", false, false),
            ],
        );
        let (source, notified) = source(Some(&bus), "rfkill-unused");
        assert_eq!(source.service(), Service::Absent, "nothing until BlueZ answers");
        until(context, "the paired devices, by name", || {
            devices(&source.shown()) == listed(&[("Fone", "Conectado"), ("Teclado", "")])
        });
        assert!(notified.get() > 0);
        let shown = source.shown();
        assert!(shown.on && shown.available && shown.connected);
        assert_eq!(shown.status, "Conectado a Fone");

        // a click on the one connected disconnects it; on the other, connects it
        source.click(&device_path(2));
        until(context, "disconnected", || {
            !bluez.connected(2) && source.shown().status == "Ligado"
        });
        source.click(&device_path(1));
        until(context, "connected", || {
            devices(&source.shown()) == listed(&[("Fone", ""), ("Teclado", "Conectado")])
        });
        assert!(bluez.connected(1));

        // one that takes its time says so, and a second click on it asks nothing
        bluez.script.lock().unwrap().connect = Connect::Waits;
        source.click(&device_path(2));
        until(context, "trying", || {
            devices(&source.shown())[0] == ("Fone".into(), "Conectando…".into())
        });
        until(context, "BlueZ asked", || bluez.service.calls().len() == 3);
        let asked = 3;
        source.click(&device_path(2));
        a_while(context);
        assert_eq!(bluez.service.calls().len(), asked, "nothing asked while trying");
        assert!(source.shown().devices[0].trying);
        // refused in the end: the error in plain words (BlueZ's own in the log), the device free again
        bluez.script.lock().unwrap().connect = Connect::Fails("br-connection-page-timeout");
        until(context, "the error", || source.shown().error.is_some());
        let shown = source.shown();
        assert_eq!(
            shown.error.as_deref(),
            Some("Não foi possível conectar a Fone. Deixe-o ligado e perto, e tente de novo.")
        );
        assert_eq!(devices(&shown)[0], ("Fone".into(), String::new()));
        // the next thing asked takes the error away
        bluez.script.lock().unwrap().connect = Connect::Works;
        source.click(&device_path(2));
        assert_eq!(source.shown().error, None);
        until(context, "connected at last", || bluez.connected(2));

        // what BlueZ announces and the row does not show is not told
        let told = notified.get();
        bluez.service.set(
            &device_path(1),
            "org.bluez.Device1",
            "RSSI",
            (-60i16).to_variant(),
        );
        bluez.service.set(
            &device_path(3),
            "org.bluez.Device1",
            "Alias",
            "Outro".to_variant(),
        );
        a_while(context);
        assert_eq!(notified.get(), told, "a signal strength, and a device not paired");

        // one paired now is listed, renamed it follows, and unpaired it leaves
        bluez
            .service
            .add(&device_path(4), device("Mouse", "input-mouse", true, false));
        until(context, "the new one", || source.shown().devices.len() == 3);
        bluez.service.set(
            &device_path(4),
            "org.bluez.Device1",
            "Alias",
            "Alto-falante".to_variant(),
        );
        until(context, "its new name, first", || {
            source.shown().devices[0].name == "Alto-falante"
        });
        bluez.service.remove(&device_path(4));
        until(context, "gone", || source.shown().devices.len() == 2);

        // turned off and on: BlueZ is asked, and what it says is shown
        source.switch(false);
        until(context, "off", || !bluez.powered() && !source.shown().on);
        assert_eq!(source.shown().status, "Desligado");
        assert!(source.shown().devices.is_empty());
        source.click(&device_path(2));
        source.switch(true);
        until(context, "on", || bluez.powered() && source.shown().on);
        // and by another program
        bluez.set_power_state("off");
        until(context, "off by itself", || !source.shown().on);

        // BlueZ refusing says why, and nothing changes
        bluez.script.lock().unwrap().power_allowed = false;
        source.switch(true);
        until(context, "the refusal", || source.shown().error.is_some());
        assert!(!source.shown().on && !bluez.powered());
        // an error is about the state it came in: it goes when the radio changes
        bluez.set_power_state("on");
        until(context, "on by another program, the error gone", || {
            source.shown().on && source.shown().error.is_none()
        });
    });
}

#[test]
fn bluez_absent_coming_going_and_without_an_adapter() {
    in_own_context(|context| {
        // no system bus at all
        let (none, _) = source(None, "rfkill-unused");
        assert_eq!(none.service(), Service::Absent);
        none.switch(true);
        assert!(!none.shown().available);

        // a bus, and nobody there: nothing to tell
        let bus = Bus::start("bluetooth-absent");
        let (source, notified) = source(Some(&bus), "rfkill-unused");
        a_while(context);
        assert_eq!(notified.get(), 0);
        assert_eq!(source.service(), Service::Absent);
        assert_eq!(source.shown().status, "O serviço de Bluetooth não está rodando");

        // BlueZ comes, with no adapter; then one is plugged in
        let bluez = Bluez::start(&bus.address, None, vec![]);
        until(context, "BlueZ, without an adapter", || {
            source.service() == Service::NoAdapter
        });
        assert!(!source.shown().available);
        bluez.service.add(private_bluez::ADAPTER, Bluez::adapter("off"));
        until(context, "the adapter, off", || source.shown().available);
        assert!(source.shown().switchable && !source.shown().on);
        source.switch(true);
        until(context, "on", || source.shown().on);

        // BlueZ goes: absent; and comes back: followed again
        bluez.service.quit();
        until(context, "absent again", || source.service() == Service::Absent);
        let again = Bluez::start(
            &bus.address,
            Some("on"),
            vec![device("Fone", "audio-headset", true, false)],
        );
        until(context, "back, with its device", || {
            source.shown().devices.len() == 1
        });
        source.click(&device_path(1));
        until(context, "and answering", || again.connected(1));
    });
}

#[test]
fn a_radio_the_system_blocks_is_unblocked_first_and_turned_on_when_free() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-blocked");
        let bluez = Bluez::start(&bus.address, Some("off-blocked"), vec![]);
        let rfkill = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rfkill-blocked");
        std::fs::write(&rfkill, []).unwrap();
        let (source, _) = source(Some(&bus), "rfkill-blocked");
        until(context, "blocked", || {
            source.shown().status == "Bloqueado pelo sistema"
        });
        assert!(source.shown().switchable);

        source.switch(true);
        assert_eq!(
            std::fs::read(&rfkill).unwrap(),
            UNBLOCK,
            "the kernel's event that unblocks Bluetooth"
        );
        a_while(context);
        assert_eq!(bluez.service.calls(), Vec::<String>::new());
        assert!(!bluez.powered(), "BlueZ is not asked while the radio is blocked");
        // the kernel frees it, BlueZ says so: now it is asked
        bluez.set_power_state("off");
        until(context, "turned on", || bluez.powered() && source.shown().on);

        // a device that cannot be written: the reason is shown, and nothing is asked
        bluez.set_power_state("off-blocked");
        until(context, "blocked again", || {
            source.shown().status == "Bloqueado pelo sistema"
        });
        std::fs::remove_file(&rfkill).unwrap();
        source.switch(true);
        let error = source.shown().error.expect("why it could not be unblocked");
        assert!(
            error.starts_with("Não foi possível desbloquear o Bluetooth: "),
            "{error}"
        );
        bluez.set_power_state("off");
        until(context, "free by other means", || {
            source.shown().status == "Desligado"
        });
        a_while(context);
        assert!(!bluez.powered(), "not turned on behind the user's back");
    });
}

/// Forgetting calls `RemoveDevice` on the adapter, the list follows, and a
/// refusal is shown in BlueZ's words; a device that is not listed asks nothing.
#[test]
fn forgetting_a_device_asks_the_adapter_to_remove_it_and_the_list_follows() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-forget");
        let bluez = Bluez::start(
            &bus.address,
            Some("on"),
            vec![
                device("Teclado", "input-keyboard", true, false),
                device("Fone", "audio-headset", true, true),
            ],
        );
        let (source, _) = source(Some(&bus), "rfkill-unused");
        until(context, "both listed", || source.shown().devices.len() == 2);
        // not paired with this adapter: nothing asked
        source.forget(&device_path(9));
        a_while(context);
        assert!(bluez.service.calls().is_empty());

        // refused: in plain words (BlueZ's in the log), the device stays
        bluez.script.lock().unwrap().remove_fails = Some("not-ready");
        source.forget(&device_path(1));
        until(context, "the refusal", || {
            (source.shown().error).is_some_and(|error| error.starts_with("Não foi possível esquecer "))
        });
        assert_eq!(source.shown().devices.len(), 2);

        // accepted: gone from BlueZ and from the list, and the error with the next ask
        bluez.script.lock().unwrap().remove_fails = None;
        source.forget(&device_path(1));
        assert_eq!(source.shown().error, None);
        until(context, "forgotten", || {
            devices(&source.shown()) == listed(&[("Fone", "Conectado")])
        });
        assert_eq!(
            bluez.service.calls(),
            [
                format!("{} RemoveDevice", private_bluez::ADAPTER),
                format!("{} RemoveDevice", private_bluez::ADAPTER),
            ]
        );
        assert!(!bluez.service.tree().contains_key(&device_path(1)));
    });
}

/// The type, the address and the battery of a device come from BlueZ, the
/// battery only while the device has `org.bluez.Battery1`.
#[test]
fn the_details_follow_the_address_the_class_and_the_battery_interface() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-details");
        let mouse = with(
            with(
                device("Mouse", "", true, false),
                "Address",
                "AA:BB:CC:DD:EE:01".to_variant(),
            ),
            "Class",
            0x2580u32.to_variant(),
        );
        let bluez = Bluez::start(&bus.address, Some("on"), vec![mouse]);
        let (source, _) = source(Some(&bus), "rfkill-unused");
        until(context, "listed", || source.shown().devices.len() == 1);
        let details = || source.shown().devices[0].details.clone();
        // no icon: the class says what it is (a peripheral, major class 5)
        assert_eq!(details().summary(), "Periférico · AA:BB:CC:DD:EE:01");

        bluez
            .service
            .add_interface(&device_path(1), "org.bluez.Battery1", battery(55));
        until(context, "the battery", || details().battery == Some(55));
        assert!(details().summary().ends_with("Bateria 55%"));
        bluez.service.set(
            &device_path(1),
            "org.bluez.Battery1",
            "Percentage",
            54u8.to_variant(),
        );
        until(context, "the battery changed", || details().battery == Some(54));
        bluez
            .service
            .remove_interface(&device_path(1), "org.bluez.Battery1");
        until(context, "the battery gone", || details().battery.is_none());
        assert_eq!(source.shown().devices.len(), 1, "the device stays");
    });
}

/// A BlueZ with the adapter on, a paired and trusted device 1 and a paired one that is not,
/// and, once a client looks for devices, three others: a named one that pairs with no question
/// (4), one that has no name (6) and the ones each test scripts.
fn pairing_bluez(bus: &Bus, found: Vec<(u8, private_objects::Interfaces)>) -> Bluez {
    let trusted = with(
        device("Fone", "audio-headset", true, false),
        "Trusted",
        true.to_variant(),
    );
    let bluez = Bluez::start(
        &bus.address,
        Some("on"),
        vec![trusted, device("Teclado", "input-keyboard", true, false)],
    );
    let appear = found.into_iter().map(|(n, device)| (device_path(n), device));
    bluez.script.lock().unwrap().appear = appear.collect();
    bluez
}

fn nearby_names(source: &Source) -> Vec<String> {
    source.nearby().into_iter().map(|device| device.name).collect()
}

/// A source that is shown the page, once BlueZ's objects have come.
fn attended(context: &glib::MainContext, bus: &Bus) -> Source {
    let (source, _) = source(Some(bus), "rfkill-unused");
    until(context, "BlueZ's objects", || source.shown().available);
    source.attend();
    source
}

/// While the page is shown and the radio on, the agent is registered and made
/// the default one, the adapter looks for devices and is visible; what is not shown any more is
/// given back, a visibility the user had set elsewhere included.
#[test]
fn the_agent_the_discovery_and_the_visibility_last_only_while_the_page_is_shown() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-sessao-da-pagina");
        let found = vec![
            (4, device("Celular", "phone", false, false)),
            (
                6,
                with(
                    device("AA-BB-CC-00-00-06", "", false, false),
                    "Address",
                    "AA:BB:CC:00:00:06".to_variant(),
                ),
            ),
        ];
        let bluez = pairing_bluez(&bus, found);
        let (source, _) = source(Some(&bus), "rfkill-unused");
        until(context, "BlueZ's objects", || source.shown().available);
        a_while(context);
        assert!(
            bluez.events().is_empty(),
            "nothing asked while the page is not shown"
        );
        assert!(source.nearby().is_empty());

        source.attend();
        until(context, "the agent, the discovery and the visibility", || {
            bluez.agent() == (true, true) && bluez.discovering() && bluez.discoverable()
        });
        let events = bluez.events();
        let at = |what: &str| events.iter().position(|event| event == what).expect(what);
        assert!(at("RegisterAgent KeyboardDisplay") < at("RequestDefaultAgent"));
        assert!(events.contains(&"Discoverable true".to_owned()));
        // found while looking: by name, the one with none left out
        until(context, "the found device", || {
            nearby_names(&source) == ["Celular"]
        });
        assert!(source.attending());

        // the page goes: all given back, and the list with it
        source.leave();
        until(context, "all given back", || {
            bluez.agent() == (false, false) && !bluez.discovering() && !bluez.discoverable()
        });
        assert!(source.nearby().is_empty() && !source.attending());
        let events = bluez.events();
        assert_eq!(
            events.last().map(String::as_str),
            Some("UnregisterAgent"),
            "{events:?}"
        );
        assert!(events.contains(&"StopDiscovery".to_owned()));

        // shown again: the same; and the radio off ends it, on starts it again
        source.attend();
        until(context, "again", || bluez.agent().0 && bluez.discovering());
        source.switch(false);
        until(context, "the radio off, all given back", || {
            !bluez.powered() && !bluez.agent().0 && !source.attending()
        });
        source.switch(true);
        until(context, "the radio on, again", || {
            bluez.powered() && bluez.agent().0 && source.attending()
        });
    });
}

/// A visibility the user set elsewhere is not turned off by the page going.
#[test]
fn a_visibility_set_elsewhere_stays_when_the_page_goes() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-visivel-de-antes");
        let bluez = pairing_bluez(&bus, vec![]);
        bluez.set_discoverable(true);
        let source = attended(context, &bus);
        until(context, "attended", || bluez.agent().0 && bluez.discovering());
        source.leave();
        until(context, "left", || !bluez.agent().0 && !bluez.discovering());
        assert!(bluez.discoverable(), "still visible, as the user left it");
        let events = bluez.events();
        assert!(
            !events.iter().any(|event| event.starts_with("Discoverable")),
            "{events:?}"
        );
    });
}

/// The program ending cannot leave BlueZ's answers to the main loop: `leave_now` waits for them.
#[test]
fn leaving_for_good_gives_everything_back_before_it_returns() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-sessao-final");
        let bluez = pairing_bluez(&bus, vec![]);
        let source = attended(context, &bus);
        until(context, "attended", || {
            bluez.agent() == (true, true) && bluez.discovering() && bluez.discoverable()
        });
        source.leave_now();
        assert!(!bluez.agent().0 && !bluez.discovering() && !bluez.discoverable());
    });
}

/// BlueZ releasing the agent (it went) means there is nothing to unregister when the page goes;
/// the page that went is not asked about a service either.
#[test]
fn a_released_agent_is_not_unregistered_and_a_service_is_authorized_only_for_a_trusted_device() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-agente-liberado");
        let bluez = pairing_bluez(&bus, vec![]);
        let source = attended(context, &bus);
        until(context, "attended", || bluez.agent().0 && bluez.discovering());
        let uuid = "0000110b-0000-1000-8000-00805f9b34fb";
        // 1 is paired and trusted, 2 only paired
        bluez.authorize_service(1, uuid);
        until(context, "the trusted one's service", || {
            bluez.answers() == ["AuthorizeService ok"]
        });
        bluez.authorize_service(2, uuid);
        until(context, "the other's service", || bluez.answers().len() == 2);
        assert_eq!(bluez.answers()[1], "AuthorizeService org.bluez.Error.Rejected");
        bluez.authorize_service(9, uuid);
        until(context, "an unknown device's", || bluez.answers().len() == 3);
        assert_eq!(bluez.answers()[2], "AuthorizeService org.bluez.Error.Rejected");

        bluez.tell_agent("Release");
        until(context, "released", || bluez.answers().len() == 4);
        source.leave();
        until(context, "left", || !bluez.discovering());
        a_while(context);
        assert!(
            !bluez.events().contains(&"UnregisterAgent".to_owned()),
            "{:?}",
            bluez.events()
        );
    });
}

/// A pairing that asks the user to confirm a code: the question has the code, Parear answers once
/// and BlueZ pairs; the device is then trusted and connected; Cancelar answers Rejected, once,
/// and nothing is trusted.
#[test]
fn a_pairing_with_a_code_to_confirm_is_answered_once_and_ends_trusted_and_connected() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-parear-confirmacao");
        let found = vec![
            (4, device("Celular", "phone", false, false)),
            (5, device("Caixa", "audio-card", false, false)),
        ];
        let bluez = pairing_bluez(&bus, found);
        bluez.pairing(4, Pairing::Confirm(123_456));
        bluez.pairing(5, Pairing::Confirm(7));
        let source = attended(context, &bus);
        until(context, "both found", || {
            nearby_names(&source) == ["Caixa", "Celular"]
        });

        // no: the question says what to compare, Cancelar answers Rejected
        source.pair(&device_path(5));
        let asking = loop_until_asking(context, &source);
        assert_eq!(asking.device, "Caixa");
        assert_eq!(asking.question, Question::Confirm(7));
        assert_eq!(asking.text(), "Confirme que o código 000007 aparece em Caixa");
        assert_eq!(source.nearby()[0].state, "Pareando…");
        source.refuse();
        assert!(source.asking().is_none());
        until(context, "refused, said in plain words", || {
            source.shown().error.is_some()
        });
        assert_eq!(
            source.shown().error.as_deref(),
            Some("O pareamento foi cancelado.")
        );
        assert_eq!(bluez.answers(), ["RequestConfirmation org.bluez.Error.Rejected"]);
        assert!(!bluez.events().iter().any(|event| event.starts_with("Trusted")));
        assert_eq!(
            nearby_names(&source),
            ["Caixa", "Celular"],
            "both still found, none pairing"
        );
        assert!(source.nearby().iter().all(|device| !device.pairing));
        // a second Cancelar answers nothing
        source.refuse();
        source.confirm();
        a_while(context);
        assert_eq!(bluez.answers().len(), 1);

        // yes: paired, trusted, connected, and no longer found
        source.pair(&device_path(4));
        assert_eq!(source.shown().error, None, "a new try takes the error away");
        let asking = loop_until_asking(context, &source);
        assert_eq!(asking.text(), "Confirme que o código 123456 aparece em Celular");
        source.confirm();
        source.confirm();
        until(context, "paired and connected", || {
            devices(&source.shown()).contains(&("Celular".to_owned(), "Conectado".to_owned()))
        });
        assert_eq!(bluez.answers()[1], "RequestConfirmation ok");
        assert_eq!(bluez.answers().len(), 2, "answered once");
        assert!(bluez.events().contains(&format!("Trusted {}", device_path(4))));
        assert!(bluez.connected(4));
        assert_eq!(nearby_names(&source), ["Caixa"]);
        assert!(source.asking().is_none() && source.shown().error.is_none());
    });
}

/// The asking, once BlueZ has called the agent.
fn loop_until_asking(context: &glib::MainContext, source: &Source) -> koema_shell::bluetooth::Asking {
    until(context, "a question", || source.asking().is_some());
    source.asking().unwrap()
}

/// A device that asks a PIN or a passkey: what is typed is checked before it is sent, a wrong one
/// is refused by the device and said in plain words, the right one pairs.
#[test]
fn a_pairing_that_asks_a_pin_or_a_passkey_sends_only_what_can_be_sent() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-parear-pin");
        let found = vec![
            (4, device("Fone antigo", "audio-headset", false, false)),
            (5, device("Teclado novo", "input-keyboard", false, false)),
        ];
        let bluez = pairing_bluez(&bus, found);
        bluez.pairing(4, Pairing::Pin("0000"));
        bluez.pairing(5, Pairing::Passkey(42));
        let source = attended(context, &bus);
        until(context, "both found", || source.nearby().len() == 2);

        source.pair(&device_path(4));
        let asking = loop_until_asking(context, &source);
        assert_eq!(
            (asking.text().as_str(), asking.typed()),
            ("Digite o PIN de Fone antigo", true)
        );
        // nothing, or too long, is not sent and the question stays
        assert!(!source.type_in(""));
        assert!(!source.type_in(&"1".repeat(17)));
        a_while(context);
        assert!(source.asking().is_some() && bluez.answers().is_empty());
        // a wrong PIN: the device refuses
        assert!(source.type_in("1234"));
        until(context, "the refusal", || source.shown().error.is_some());
        let error = source.shown().error.unwrap();
        assert!(error.starts_with("Não foi possível parear"), "{error}");
        assert!(!error.contains("org.bluez") && !error.contains("1234"), "{error}");
        assert_eq!(bluez.answers(), ["RequestPinCode ok"]);
        // the right one
        source.pair(&device_path(4));
        loop_until_asking(context, &source);
        assert!(source.type_in("0000"));
        until(context, "paired", || {
            devices(&source.shown())
                .iter()
                .any(|(name, _)| name == "Fone antigo")
        });

        // a passkey: digits only, up to 999999
        source.pair(&device_path(5));
        let asking = loop_until_asking(context, &source);
        assert_eq!(asking.question, Question::Passkey);
        for typed in ["", "12a", "1000000", "-1"] {
            assert!(!source.type_in(typed), "{typed:?}");
        }
        assert!(source.type_in("000042"));
        until(context, "paired with the passkey", || {
            devices(&source.shown())
                .iter()
                .any(|(name, _)| name == "Teclado novo")
        });
        // a PIN is not sent to a question about a passkey, nor the other way round
        assert!(!source.type_in("0000"));
    });
}

/// A code shown to type on the device has no answer: Cancelar ends the pairing, the device going
/// on pairs by itself.
#[test]
fn a_code_to_type_on_the_device_is_shown_until_the_pairing_ends() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-parear-exibir");
        let found = vec![
            (4, device("Teclado", "input-keyboard", false, false)),
            (5, device("Outro teclado", "input-keyboard", false, false)),
        ];
        let bluez = pairing_bluez(&bus, found);
        bluez.pairing(4, Pairing::Display(51));
        bluez.pairing(5, Pairing::Display(52));
        let source = attended(context, &bus);
        until(context, "both found", || source.nearby().len() == 2);

        source.pair(&device_path(4));
        let asking = loop_until_asking(context, &source);
        assert_eq!(asking.text(), "Digite 000051 em Teclado e aperte Enter");
        assert!(!asking.answerable());
        // the device pairs: BlueZ ends the code, and the page with it
        bluez.finish_display(4);
        until(context, "paired, the code gone", || {
            source.asking().is_none() && devices(&source.shown()).iter().any(|(name, _)| name == "Teclado")
        });

        // Cancelar cancels the pairing that showed it
        source.pair(&device_path(5));
        loop_until_asking(context, &source);
        source.refuse();
        until(context, "the pairing cancelled", || {
            bluez.events().iter().any(|event| event == "CancelPairing")
        });
        until(context, "said", || source.shown().error.is_some());
        assert_eq!(
            source.shown().error.as_deref(),
            Some("O pareamento foi cancelado.")
        );
        assert!(source.asking().is_none());
    });
}

/// What waits for the user is answered once, whatever ends it: BlueZ cancelling it, the page
/// going, a second question coming; a question that comes with no page shown is refused.
#[test]
fn a_question_is_answered_exactly_once_whatever_ends_it() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-agente-uma-vez");
        let found = vec![
            (4, device("Celular", "phone", false, false)),
            (5, device("Caixa", "audio-card", false, false)),
        ];
        let bluez = pairing_bluez(&bus, found);
        bluez.pairing(4, Pairing::Confirm(1));
        bluez.pairing(5, Pairing::Waits);
        let source = attended(context, &bus);
        until(context, "found", || source.nearby().len() == 2);

        // BlueZ cancels what it asked
        source.pair(&device_path(4));
        loop_until_asking(context, &source);
        bluez.tell_agent("Cancel");
        until(context, "closed", || source.asking().is_none());
        until(context, "answered", || {
            bluez
                .answers()
                .iter()
                .any(|a| a.starts_with("RequestConfirmation"))
        });
        assert_eq!(bluez.answers()[0], "RequestConfirmation org.bluez.Error.Canceled");
        // the pairing it was part of ended with the cancelled question, and said so
        until(context, "the pairing over", || {
            source.nearby().iter().all(|device| !device.pairing)
        });

        // a second question while one waits is refused at once, and the first stays
        source.pair(&device_path(4));
        loop_until_asking(context, &source);
        bluez.incoming_authorization(5);
        until(context, "refused at once", || {
            bluez
                .answers()
                .contains(&"RequestAuthorization org.bluez.Error.Rejected".to_owned())
        });
        assert_eq!(source.asking().unwrap().question, Question::Confirm(1));
        // a question from a device that starts a pairing, answered alone: Parear
        source.confirm();
        until(context, "paired", || {
            devices(&source.shown()).iter().any(|(name, _)| name == "Celular")
        });
        bluez.incoming_authorization(5);
        let asking = loop_until_asking(context, &source);
        assert_eq!(asking.text(), "Caixa quer parear com este computador");
        let before = bluez.answers().len();
        source.confirm();
        until(context, "authorized", || bluez.answers().len() == before + 1);
        assert_eq!(bluez.answers()[before], "RequestAuthorization ok");

        // the page goes with a question open: Rejected, once, and the pairing is cancelled
        source.pair(&device_path(5));
        bluez.incoming_authorization(5);
        until(context, "asked", || source.asking().is_some());
        let before = bluez.answers().len();
        source.leave();
        assert!(source.asking().is_none());
        until(context, "rejected", || bluez.answers().len() == before + 1);
        assert_eq!(
            bluez.answers()[before],
            "RequestAuthorization org.bluez.Error.Rejected"
        );
        until(context, "the pairing cancelled", || {
            bluez.events().iter().any(|event| event == "CancelPairing")
        });
        a_while(context);
        assert_eq!(bluez.answers().len(), before + 1, "nothing answered twice");
        assert_eq!(
            source.shown().error,
            None,
            "a pairing that ended with the page is not news"
        );
    });
}

/// The agent answers BlueZ only: another program on the bus that asks it for a PIN is refused
/// before anything is shown, as what is typed would go back to it.
#[test]
fn the_agent_answers_bluez_only() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-agente-intruso");
        let bluez = pairing_bluez(&bus, vec![(4, device("Celular", "phone", false, false))]);
        let source = attended(context, &bus);
        until(context, "the agent registered", || bluez.agent_at().is_some());
        let (owner, path) = bluez.agent_at().unwrap();
        let intruder = gio::DBusConnection::for_address_sync(
            &bus.address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            gio::Cancellable::NONE,
        )
        .unwrap();
        let answer: Rc<std::cell::RefCell<Option<Result<glib::Variant, glib::Error>>>> = Rc::default();
        let device = glib::variant::ObjectPath::try_from(device_path(4)).unwrap();
        intruder.call(
            Some(&owner),
            &path,
            "org.bluez.Agent1",
            "RequestPinCode",
            Some(&(device,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
            {
                let answer = answer.clone();
                move |reply| *answer.borrow_mut() = Some(reply)
            },
        );
        until(context, "the intruder answered", || answer.borrow().is_some());
        let error = answer.borrow_mut().take().unwrap().unwrap_err();
        assert_eq!(
            gio::DBusError::remote_error(&error).as_deref(),
            Some("org.freedesktop.DBus.Error.AccessDenied")
        );
        assert!(source.asking().is_none(), "nothing asked of the user");
    });
}

/// BlueZ hides the adapter again after its `DiscoverableTimeout` (3 minutes, seen on a real
/// machine with the page open): while the page is shown it is made visible again, and once the
/// page is gone it is left hidden, so a Painel that dies leaves it visible 3 minutes at most.
#[test]
fn the_page_keeps_the_computer_visible_while_it_is_shown_and_no_longer() {
    in_own_context(|context| {
        let bus = Bus::start("bluetooth-visivel-renovado");
        let bluez = pairing_bluez(&bus, vec![(4, device("Celular", "phone", false, false))]);
        let source = attended(context, &bus);
        until(context, "visible", || bluez.discoverable());
        let shown = |events: Vec<String>| {
            events
                .iter()
                .filter(|event| *event == "Discoverable true")
                .count()
        };
        for times in 2..4 {
            bluez.discoverable_times_out();
            until(context, "visible again", || bluez.discoverable());
            assert_eq!(shown(bluez.events()), times);
        }
        source.leave();
        until(context, "hidden when the page goes", || !bluez.discoverable());
        bluez.discoverable_times_out();
        a_while(context);
        assert!(!bluez.discoverable());
        assert_eq!(shown(bluez.events()), 3, "not shown again without the page");
    });
}
