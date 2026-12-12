//! The network's D-Bus source, against a fake NetworkManager on a private D-Bus bus that each
//! test starts and stops (`private_bus`, `private_nm`). Nothing here reads
//! `DBUS_SYSTEM_BUS_ADDRESS`: the NetworkManager of whoever runs the tests is never touched.

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_nm;
#[allow(dead_code)]
mod private_objects;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::network::{
    Security, Service, Shown,
    dbus::Source,
    enterprise::{Eap, Form, Provisioning},
};
use private_bus::Bus;
use private_nm::{Connect, Nm, ap, ap_path, ap_with};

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

/// A source on `bus`, and how often it said it changed.
fn source(bus: Option<&Bus>) -> (Source, Rc<Cell<u32>>) {
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let connection = bus.map(Bus::connect);
    let source = Source::start(connection.as_ref(), move |_| count.set(count.get() + 1));
    (source, notified)
}

/// The networks shown, each as its name, whether it has a password and its state.
fn networks(shown: &Shown) -> Vec<(String, bool, String)> {
    (shown.networks.iter())
        .map(|network| (network.name.clone(), network.secured, network.state.clone()))
        .collect()
}

fn listed(networks: &[(&str, bool, &str)]) -> Vec<(String, bool, String)> {
    (networks.iter())
        .map(|(name, secured, state)| (name.to_string(), *secured, state.to_string()))
        .collect()
}

/// How many times `method` was called.
fn calls(nm: &Nm, method: &str) -> usize {
    (nm.service.calls().iter())
        .filter(|call| call.ends_with(&format!(" {method}")))
        .count()
}

#[test]
fn the_networks_in_range_show_once_each_the_strongest_first_and_follow_the_air() {
    in_own_context(|context| {
        let bus = Bus::start("network-list");
        let aps = vec![
            ap(b"Casa", 70, true),
            ap(b"Casa", 40, true),
            ap(b"Mercado", 85, false),
            // the same name without a password is another network
            ap(b"Casa", 60, false),
            // one that hides its name
            ap(b"", 90, false),
            // bytes that are no text
            ap(b"\xff\xfeRede\n", 20, false),
        ];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[(b"Casa", true)]);
        let (source, notified) = source(Some(&bus));
        until(
            context,
            "the networks, each once, and what may be clicked",
            || {
                let shown = source.shown();
                networks(&shown)
                    == listed(&[
                        ("Mercado", false, ""),
                        ("Casa", false, ""),
                        ("Casa", true, ""),
                        ("\u{fffd}\u{fffd}Rede\u{fffd}", false, ""),
                    ])
                    && shown.networks.iter().all(|network| network.clickable)
            },
        );
        let shown = source.shown();
        assert!(shown.on && shown.available && shown.switchable);
        assert_eq!(shown.status, "Sem conexão");
        assert_eq!(shown.tooltip, "Wi-Fi: sem conexão");

        // a signal that moves within its level is nothing to tell
        let told = notified.get();
        nm.set_strength(1, 72);
        nm.set_strength(2, 45);
        a_while(context);
        assert_eq!(notified.get(), told);
        // across a level, the order follows
        nm.set_strength(1, 90);
        until(context, "the stronger first", || {
            source.shown().networks[0].secured
        });
        assert_eq!(networks(&source.shown())[1].0, "Mercado");

        // one that comes in range is listed, one that goes leaves
        nm.add_ap(9, ap(b"Vizinho", 50, true));
        until(context, "the new one", || source.shown().networks.len() == 5);
        let new = source
            .shown()
            .networks
            .into_iter()
            .find(|network| network.name == "Vizinho")
            .unwrap();
        assert!(
            new.clickable && new.asks_password,
            "a new network with a password asks it"
        );
        nm.remove_ap(9);
        nm.remove_ap(3);
        until(context, "two gone", || source.shown().networks.len() == 3);
    });
}

#[test]
fn a_click_connects_and_what_becomes_of_it_shows_later() {
    in_own_context(|context| {
        let bus = Bus::start("network-connect");
        let aps = vec![ap(b"Casa", 70, true), ap(b"Mercado", 60, false)];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[(b"Casa", true)]);
        let (source, _) = source(Some(&bus));
        until(context, "the networks, free to click", || {
            source.shown().networks.len() == 2 && source.shown().networks[0].clickable
        });

        // the saved one: accepted at once, connecting for a while, then connected
        nm.script.lock().unwrap().connect = Connect::Waits;
        source.click(b"Casa", true);
        until(context, "connecting", || {
            source.shown().status == "Conectando a Casa…"
        });
        assert_eq!(
            networks(&source.shown())[0],
            ("Casa".into(), true, "Conectando…".into())
        );
        assert_eq!(calls(&nm, "ActivateConnection"), 1);
        assert_eq!(source.shown().error, None);
        // the device names the access point from the start: that is not yet being connected
        assert!(!source.shown().networks[0].in_use);
        assert_eq!(nm.active_ap(), ap_path(1));
        // the saved connection is named, not left for NetworkManager to choose
        assert_eq!(nm.activated(), ["/org/freedesktop/NetworkManager/Settings/1"]);
        nm.script.lock().unwrap().connect = Connect::Works;
        until(context, "connected", || {
            source.shown().status == "Conectado a Casa"
        });
        let shown = source.shown();
        assert!(shown.networks[0].in_use);
        assert_eq!(shown.networks[0].state, "Conectada");
        assert_eq!(shown.tooltip, "Wi-Fi: Casa");
        assert_eq!(nm.active_ap(), ap_path(1));

        // a click on the one in use disconnects, by the device
        source.click(b"Casa", true);
        until(context, "disconnected", || source.shown().status == "Sem conexão");
        assert_eq!(calls(&nm, "Disconnect"), 1);
        assert_eq!(source.shown().error, None, "leaving a network is no failure");

        // accepted, then failing: said by name
        nm.script.lock().unwrap().connect = Connect::Fails;
        source.click(b"Casa", true);
        until(context, "the failure", || source.shown().error.is_some());
        assert_eq!(
            source.shown().error.as_deref(),
            Some("Não foi possível conectar a Casa")
        );
        assert_eq!(source.shown().status, "Sem conexão");
        assert_eq!(nm.saved(), 1, "the connection that was saved before stays");
        // refused at once: NetworkManager's words
        nm.script.lock().unwrap().connect = Connect::Refused("no secrets");
        source.click(b"Casa", true);
        until(context, "the refusal", || {
            source.shown().error.as_deref() == Some("no secrets")
        });

        // an open network not known yet: saved for this user only, and connected
        nm.script.lock().unwrap().connect = Connect::Works;
        source.click(b"Mercado", false);
        assert_eq!(
            source.shown().error,
            None,
            "the next thing asked takes the error away"
        );
        until(context, "connected to the open one", || {
            source.shown().status == "Conectado a Mercado"
        });
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 1);
        let added = nm.added().remove(0).print(false).to_string();
        let user = glib::user_name().to_str().unwrap().to_owned();
        assert!(
            added.contains(&format!("'permissions': <['user:{user}:']>")),
            "of the user's own, or it asks an administrator's password: {added}"
        );
        assert_eq!(nm.saved(), 2);
        // known now: the next time it is the saved connection
        source.click(b"Mercado", false);
        until(context, "left", || source.shown().status == "Sem conexão");
        source.click(b"Mercado", false);
        until(context, "back by the saved connection", || {
            calls(&nm, "ActivateConnection") == 4
        });
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 1);
    });
}

#[test]
fn a_new_network_that_cannot_be_joined_is_not_left_saved() {
    in_own_context(|context| {
        let bus = Bus::start("network-forget");
        let nm = Nm::start(
            &bus.address,
            Some(true),
            false,
            vec![ap(b"Mercado", 60, false)],
            &[],
        );
        let (source, _) = source(Some(&bus));
        until(context, "the network, free to click", || {
            source
                .shown()
                .networks
                .first()
                .is_some_and(|network| network.clickable)
        });
        nm.script.lock().unwrap().connect = Connect::Fails;
        source.click(b"Mercado", false);
        until(context, "the failure", || source.shown().error.is_some());
        until(context, "its connection forgotten", || {
            calls(&nm, "Delete") == 1 && nm.saved() == 0
        });
    });
}

#[test]
fn nothing_is_asked_until_networkmanager_says_it_is_free() {
    in_own_context(|context| {
        let bus = Bus::start("network-permissions");
        let aps = vec![ap(b"Casa", 70, true), ap(b"Mercado", 60, false)];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[(b"Casa", true)]);
        // NetworkManager does not say what this user may do
        nm.script.lock().unwrap().permission = None;
        let (source, _) = source(Some(&bus));
        until(context, "the networks", || source.shown().networks.len() == 2);
        let shown = source.shown();
        assert!(!shown.switchable && shown.networks.iter().all(|network| !network.clickable));
        assert_eq!(shown.why, "Aguardando o serviço de rede");
        source.click(b"Casa", true);
        source.click(b"Mercado", false);
        source.switch(false);
        source.scan();
        a_while(context);
        // only what is read: what this user may do, and the saved connection's network
        let mut asked: Vec<String> = (nm.service.calls().iter())
            .map(|call| call.rsplit(' ').next().unwrap().to_owned())
            .collect();
        asked.sort();
        assert_eq!(asked, ["GetPermissions", "GetSettings"]);
        assert!(nm.wifi_enabled());

        // it would ask an administrator's password: dimmed, saying so, and nothing sent
        nm.permissions_change(Some("auth"));
        until(context, "the answer", || {
            source.shown().why == "Esta ação pede a senha de administrador"
        });
        assert!(source.shown().networks.iter().all(|network| !network.clickable));
        source.click(b"Casa", true);
        source.switch(false);
        source.scan();
        a_while(context);
        assert_eq!(calls(&nm, "ActivateConnection") + calls(&nm, "RequestScan"), 0);
        assert!(nm.wifi_enabled());
        // the first question, given up on meanwhile, does not undo the answer
        std::thread::sleep(Duration::from_millis(2100));
        a_while(context);
        assert_eq!(source.shown().why, "Esta ação pede a senha de administrador");

        // free: a search of networks, refused or not, shows nothing; the switch switches
        nm.permissions_change(Some("yes"));
        until(context, "free", || source.shown().switchable);
        nm.script.lock().unwrap().scan_refused =
            Some("Scanning not allowed immediately following previous scan");
        source.scan();
        until(context, "the search asked", || calls(&nm, "RequestScan") == 1);
        a_while(context);
        assert_eq!(source.shown().error, None);
        source.switch(false);
        until(context, "off", || !nm.wifi_enabled() && !source.shown().on);
        assert_eq!(source.shown().status, "Desligado");
        assert!(source.shown().networks.is_empty());
        source.scan();
        a_while(context);
        assert_eq!(calls(&nm, "RequestScan"), 1, "no search with the Wi-Fi off");
        // refused by NetworkManager: its words, and nothing changes
        nm.script.lock().unwrap().switch_allowed = false;
        source.switch(true);
        until(context, "the refusal", || source.shown().error.is_some());
        assert!(!source.shown().on);
    });
}

#[test]
fn networkmanager_absent_coming_going_without_wifi_and_on_a_cable() {
    in_own_context(|context| {
        // no system bus at all
        let (none, _) = source(None);
        assert_eq!(none.service(), Service::Absent);
        none.switch(true);
        none.scan();
        assert!(!none.shown().available);

        // a bus, and nobody there: nothing to tell
        let bus = Bus::start("network-absent");
        let (source, notified) = source(Some(&bus));
        a_while(context);
        assert_eq!(notified.get(), 0);
        assert_eq!(source.shown().status, "O serviço de rede não está rodando");

        // a machine on a cable, with no Wi-Fi device
        let nm = Nm::start(&bus.address, None, true, vec![], &[]);
        until(context, "the cable", || source.shown().tooltip == "Rede cabeada");
        let shown = source.shown();
        assert!(!shown.available && !shown.switchable);
        assert_eq!(shown.status, "Rede cabeada em uso. Nenhum aparelho de Wi-Fi");
        nm.set_wired(false);
        until(context, "unplugged", || source.shown().tooltip == "Sem rede");
        assert_eq!(source.shown().status, "Nenhum aparelho de Wi-Fi");

        // NetworkManager goes: absent; and comes back, with a Wi-Fi switched off, on the cable
        nm.service.quit();
        until(context, "absent again", || source.service() == Service::Absent);
        let again = Nm::start(&bus.address, Some(false), true, vec![ap(b"Casa", 70, true)], &[]);
        until(context, "back, the Wi-Fi off", || source.shown().switchable);
        let shown = source.shown();
        assert!(shown.available && !shown.on && shown.networks.is_empty());
        assert_eq!(shown.status, "Desligado. Rede cabeada em uso");
        assert_eq!(shown.tooltip, "Rede cabeada");
        source.switch(true);
        until(context, "on, with its network", || {
            again.wifi_enabled() && source.shown().networks.len() == 1
        });
        assert_eq!(source.shown().status, "Rede cabeada em uso");
    });
}

#[test]
fn giving_up_a_connection_on_its_way_is_no_failure() {
    in_own_context(|context| {
        let bus = Bus::start("network-give-up");
        let aps = vec![
            ap(b"Casa", 70, true),
            ap(b"Mercado", 60, false),
            ap(b"Padaria", 50, false),
        ];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[(b"Casa", true)]);
        let (source, _) = source(Some(&bus));
        until(context, "the networks, free to click", || {
            source.shown().networks.len() == 3 && source.shown().networks[0].clickable
        });
        nm.script.lock().unwrap().connect = Connect::Waits;

        // two clicks before NetworkManager answers the first: asked once
        source.click(b"Casa", true);
        source.click(b"Casa", true);
        source.click(b"Mercado", false);
        until(context, "connecting", || {
            source.shown().status == "Conectando a Casa…"
        });
        a_while(context);
        assert_eq!(calls(&nm, "ActivateConnection"), 1);
        assert_eq!(
            calls(&nm, "Disconnect") + calls(&nm, "AddAndActivateConnection"),
            0
        );

        // a click on the one on its way gives it up
        source.click(b"Casa", true);
        until(context, "given up", || source.shown().status == "Sem conexão");
        a_while(context);
        assert_eq!(calls(&nm, "Disconnect"), 1);
        assert_eq!(source.shown().error, None, "giving up is no failure");

        // a click on another network meanwhile: the first is given up, with nothing to say
        source.click(b"Casa", true);
        until(context, "connecting again", || {
            source.shown().status == "Conectando a Casa…"
        });
        source.click(b"Mercado", false);
        until(context, "on its way to the other", || {
            source.shown().status == "Conectando a Mercado…"
        });
        a_while(context);
        assert_eq!(source.shown().error, None);
        // a new network given up is not left saved
        assert_eq!(nm.saved(), 2);
        source.click(b"Padaria", false);
        until(context, "the one before forgotten", || calls(&nm, "Delete") == 1);
        until(context, "on its way to a third", || {
            source.shown().status == "Conectando a Padaria…"
        });
        // the Wi-Fi switched off on the way: given up, and its connection forgotten too
        source.switch(false);
        until(context, "off", || !source.shown().on);
        until(context, "the third forgotten", || {
            calls(&nm, "Delete") == 2 && nm.saved() == 1
        });
        assert_eq!(source.shown().error, None);
    });
}

#[test]
fn an_error_goes_when_the_wifi_changes_and_a_connection_it_starts_itself_shows() {
    in_own_context(|context| {
        let bus = Bus::start("network-error");
        let aps = vec![ap(b"Casa", 70, true), ap(b"Mercado", 60, false)];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[(b"Casa", true)]);
        let (source, _) = source(Some(&bus));
        until(context, "the networks, free to click", || {
            source.shown().networks.len() == 2 && source.shown().networks[0].clickable
        });
        nm.script.lock().unwrap().connect = Connect::Fails;
        source.click(b"Casa", true);
        until(context, "the failure", || source.shown().error.is_some());
        // it stays while nothing changes, and goes with the Wi-Fi switched off
        a_while(context);
        assert!(source.shown().error.is_some());
        source.switch(false);
        until(context, "off, the error gone", || {
            !source.shown().on && source.shown().error.is_none()
        });
        source.switch(true);
        until(context, "on", || source.shown().on);

        // and with a network coming into use
        source.click(b"Casa", true);
        until(context, "the failure again", || source.shown().error.is_some());
        nm.script.lock().unwrap().connect = Connect::Works;
        source.click(b"Casa", true);
        until(context, "connected, nothing to say", || {
            source.shown().status == "Conectado a Casa" && source.shown().error.is_none()
        });
        source.click(b"Casa", true);
        until(context, "left", || source.shown().status == "Sem conexão");

        // NetworkManager connecting by itself names no access point on the connection: the
        // device's is shown as being connected to
        nm.connects_by_itself(2);
        until(context, "connecting by itself", || {
            source.shown().status == "Conectando a Mercado…"
        });
        assert!(!source.shown().networks.iter().any(|network| network.in_use));
    });
}

/// The settings the fake was sent for the connection added last, as text.
fn added(nm: &Nm) -> String {
    nm.added()
        .last()
        .expect("a connection added")
        .print(false)
        .to_string()
}

/// A new network with a common password, joined with the password typed.
#[test]
fn a_new_network_is_joined_with_its_password_and_a_wrong_one_leaves_nothing_saved() {
    in_own_context(|context| {
        let bus = Bus::start("network-password");
        let aps = vec![ap(b"Nova", 90, true), ap(b"Mercado", 30, false)];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[]);
        let (source, _) = source(Some(&bus));
        until(context, "the network asks its password", || {
            source
                .shown()
                .networks
                .first()
                .is_some_and(|network| network.asks_password)
        });
        // a click sends nothing: the password is asked first
        source.click(b"Nova", true);
        a_while(context);
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 0);

        // one that cannot be a password sends nothing either
        source.join(b"Nova", "curta");
        source.join(b"Nova", "");
        // nor does a join of a network that asks none, or is not in range
        source.join(b"Mercado", "senha-certa");
        source.join(b"Longe", "senha-certa");
        a_while(context);
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 0);

        // the wrong one: accepted, then failing for want of the right secret
        source.join(b"Nova", "senha-errada");
        source.join(b"Nova", "senha-errada");
        until(context, "the password did not serve", || {
            source.shown().error.as_deref() == Some("A senha de Nova não serviu")
        });
        assert_eq!(
            calls(&nm, "AddAndActivateConnection"),
            1,
            "a second join before the answer asks nothing"
        );
        until(context, "its connection forgotten", || {
            calls(&nm, "Delete") == 1 && nm.saved() == 0
        });
        until(context, "the password is asked again", || {
            source.shown().networks[0].asks_password
        });

        // the right one: what NetworkManager is sent, and connected
        source.join(b"Nova", "senha-certa");
        assert_eq!(source.shown().error, None);
        until(context, "connected", || {
            source.shown().status == "Conectado a Nova"
        });
        let sent = added(&nm);
        let user = glib::user_name().to_str().unwrap().to_owned();
        for part in [
            "'psk': <'senha-certa'>".to_owned(),
            "'key-mgmt': <'wpa-psk'>".to_owned(),
            // kept by NetworkManager itself: nobody else in the session would
            "'psk-flags': <uint32 0>".to_owned(),
            format!("'permissions': <['user:{user}:']>"),
        ] {
            assert!(sent.contains(&part), "{part} in what was sent");
        }
        assert_eq!(nm.saved(), 1);
        // saved now: the next time a click connects, with no password asked
        source.click(b"Nova", true);
        until(context, "left", || source.shown().status == "Sem conexão");
        assert!(!source.shown().networks[0].asks_password);
        source.click(b"Nova", true);
        until(context, "back by the saved connection", || {
            source.shown().status == "Conectado a Nova"
        });
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 2);
    });
}

#[test]
fn a_join_that_fails_otherwise_says_only_what_is_true_and_never_the_services_words() {
    in_own_context(|context| {
        let bus = Bus::start("network-password-fails");
        let nm = Nm::start(&bus.address, Some(true), false, vec![ap(b"Nova", 70, true)], &[]);
        let (source, _) = source(Some(&bus));
        until(context, "the network asks its password", || {
            source
                .shown()
                .networks
                .first()
                .is_some_and(|network| network.asks_password)
        });

        // the network goes out of range on the way: failed, for no reason told
        nm.script.lock().unwrap().connect = Connect::Waits;
        source.join(b"Nova", "senha-certa");
        until(context, "connecting", || {
            source.shown().status == "Conectando a Nova…"
        });
        nm.remove_ap(1);
        until(context, "out of range", || source.shown().networks.is_empty());
        nm.script.lock().unwrap().connect = Connect::Fails;
        until(context, "the failure", || source.shown().error.is_some());
        assert_eq!(
            source.shown().error.as_deref(),
            Some("Não foi possível conectar a Nova. A senha pode estar errada")
        );
        until(context, "its connection forgotten", || nm.saved() == 0);
        nm.add_ap(1, ap(b"Nova", 70, true));
        until(context, "in range again, asking its password", || {
            source
                .shown()
                .networks
                .first()
                .is_some_and(|network| network.asks_password)
        });

        // refused at once: NetworkManager's words may repeat what it was sent, and are not shown
        nm.script.lock().unwrap().connect = Connect::Refused("psk 'senha-certa' is not acceptable");
        source.join(b"Nova", "senha-certa");
        until(context, "the refusal", || source.shown().error.is_some());
        assert_eq!(
            source.shown().error.as_deref(),
            Some("O serviço de rede recusou a conexão a Nova")
        );

        // given up on the way: no failure, and nothing left saved
        nm.script.lock().unwrap().connect = Connect::Waits;
        source.join(b"Nova", "senha-certa");
        until(context, "connecting again", || {
            source.shown().status == "Conectando a Nova…"
        });
        source.click(b"Nova", true);
        until(context, "given up", || {
            source.shown().status == "Sem conexão" && nm.saved() == 0
        });
        assert_eq!(source.shown().error, None);

        // not free to save: nothing is sent
        nm.permissions_change(Some("auth"));
        until(context, "dimmed", || !source.shown().networks[0].clickable);
        let sent = calls(&nm, "AddAndActivateConnection");
        source.join(b"Nova", "senha-certa");
        a_while(context);
        assert_eq!(calls(&nm, "AddAndActivateConnection"), sent);
    });
}

/// A join that fails before the client reads the answer: the active connection came and went
/// by then, and the failure must still show, with its reason, and leave nothing saved.
#[test]
fn a_join_whose_connection_is_gone_before_the_answer_is_read_still_fails_and_is_forgotten() {
    in_own_context(|context| {
        let bus = Bus::start("network-gone-before-reply");
        let nm = Nm::start(&bus.address, Some(true), false, vec![ap(b"Nova", 70, true)], &[]);
        let (source, _) = source(Some(&bus));
        until(context, "the network asks its password", || {
            source
                .shown()
                .networks
                .first()
                .is_some_and(|network| network.asks_password)
        });
        nm.script.lock().unwrap().connect = Connect::GoneBeforeReply;
        source.join(b"Nova", "senha-errada");
        until(context, "the password did not serve", || {
            source.shown().error.as_deref() == Some("A senha de Nova não serviu")
        });
        until(context, "its connection forgotten", || nm.saved() == 0);
    });
}

#[test]
fn the_kinds_of_network_this_does_not_join_are_dimmed_and_the_newer_personal_kind_is_joined_as_such() {
    in_own_context(|context| {
        let bus = Bus::start("network-kinds");
        let aps = vec![
            ap_with(b"Empresa", 80, 1, 0, private_nm::ENTERPRISE),
            ap_with(b"Antiga", 70, 1, 0, 0),
            ap_with(b"Sem senha cifrada", 60, 0, 0, private_nm::OWE),
            ap_with(b"Nova3", 50, 1, 0, private_nm::SAE),
        ];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[]);
        let (source, _) = source(Some(&bus));
        until(context, "the networks, and what is free", || {
            source.shown().networks.len() == 4 && source.shown().networks[3].asks_password
        });
        let shown = source.shown();
        for network in &shown.networks[..3] {
            assert!(!network.clickable && !network.asks_password, "{}", network.name);
            assert_eq!(network.why, "Este tipo de rede fica para a página Rede");
            source.click(&network.ssid, true);
            source.join(&network.ssid, "senha-certa");
        }
        a_while(context);
        assert_eq!(
            calls(&nm, "AddAndActivateConnection") + calls(&nm, "ActivateConnection"),
            0
        );

        // the newer personal kind takes a password of any length, and is asked for as such
        nm.script.lock().unwrap().password = "abc";
        source.join(b"Nova3", "abc");
        until(context, "connected", || {
            source.shown().status == "Conectado a Nova3"
        });
        assert!(added(&nm).contains("'key-mgmt': <'sae'>"));
    });
}

#[test]
fn a_saved_connection_is_forgotten_by_its_own_action_and_the_list_follows() {
    in_own_context(|context| {
        let bus = Bus::start("network-forget-saved");
        let aps = vec![ap(b"Casa", 70, true)];
        // "Longe" is saved but not in range
        let nm = Nm::start(
            &bus.address,
            Some(true),
            false,
            aps,
            &[(b"Casa", true), (b"Longe", true)],
        );
        let (source, notified) = source(Some(&bus));
        let names = |source: &Source| -> Vec<String> {
            (source.shown().saved.iter())
                .map(|saved| format!("{}:{}", saved.name, saved.forgettable))
                .collect()
        };
        until(context, "both saved, free to forget", || {
            names(&source) == ["Casa:true", "Longe:true"]
        });
        let paths: Vec<String> = source
            .shown()
            .saved
            .iter()
            .map(|saved| saved.path.clone())
            .collect();

        // a connection every user may use is the system's action: not free, nothing is asked
        nm.system_permission_changes(Some("auth"));
        until(context, "the system's action not free", || {
            names(&source) == ["Casa:false", "Longe:false"]
        });
        assert_eq!(
            source.shown().saved[0].why,
            "Esta ação pede a senha de administrador"
        );
        source.forget(&paths[0]);
        a_while(context);
        assert_eq!(calls(&nm, "Delete"), 0);
        nm.system_permission_changes(None);
        until(context, "free again", || {
            names(&source) == ["Casa:true", "Longe:true"]
        });

        // one that is not saved is not asked for
        source.forget("/org/freedesktop/NetworkManager/Settings/99");
        a_while(context);
        assert_eq!(calls(&nm, "Delete"), 0);

        // the one out of range goes, and the list says so
        let told = notified.get();
        source.forget(&paths[1]);
        until(context, "one forgotten", || names(&source) == ["Casa:true"]);
        assert_eq!(nm.saved(), 1);
        assert!(nm.service.calls().contains(&format!("{} Delete", paths[1])));
        assert!(notified.get() > told);
    });
}

#[test]
fn a_hidden_network_is_joined_with_its_name_and_never_shows_its_password() {
    in_own_context(|context| {
        let bus = Bus::start("network-hidden");
        let nm = Nm::start(&bus.address, Some(true), false, vec![ap(b"Casa", 70, true)], &[]);
        nm.script.lock().unwrap().password = "senhacerta";
        let (source, _) = source(Some(&bus));
        until(context, "the Wi-Fi on", || source.shown().hidden);
        let sent = |nm: &Nm| nm.added().len();

        // what cannot be a name or a password asks nothing
        source.join_hidden("", Security::Open, "");
        source.join_hidden(&"a".repeat(33), Security::Open, "");
        source.join_hidden("Oculta", Security::Wpa, "curta");
        source.join_hidden("Oculta", Security::Open, "senha demais");
        a_while(context);
        assert_eq!(sent(&nm), 0);

        // a wrong password: refused later, nothing stays saved, nothing of it is said
        source.join_hidden("Oculta", Security::Wpa, "senhaerrada");
        until(context, "the password did not serve", || {
            source.shown().error.as_deref() == Some("A senha de Oculta não serviu")
        });
        until(context, "nothing left saved", || nm.saved() == 0);

        // the right one: through no access point, hidden named, sent as typed
        source.join_hidden("Oculta", Security::Wpa, "senhacerta");
        until(context, "connected", || {
            source
                .shown()
                .networks
                .iter()
                .any(|n| n.name == "Oculta" && n.in_use)
        });
        let settings = nm.added().last().unwrap().print(false).to_string();
        assert!(settings.contains("'hidden': <true>"), "{settings}");
        assert!(settings.contains("'key-mgmt': <'wpa-psk'>") && settings.contains("'psk': <'senhacerta'>"));
        assert!(settings.contains("'permissions'"), "the user's own: {settings}");
        assert_eq!(nm.saved(), 1);
        let shown = source.shown();
        assert!(
            !format!("{shown:?}").contains("senhacerta") && !format!("{shown:?}").contains("senhaerrada")
        );

        // an open one, and a WPA3 one
        source.join_hidden("Aberta", Security::Open, "");
        until(context, "the open one connected", || {
            source
                .shown()
                .networks
                .iter()
                .any(|n| n.name == "Aberta" && n.in_use)
        });
        let settings = nm.added().last().unwrap().print(false).to_string();
        assert!(!settings.contains("802-11-wireless-security") && settings.contains("'hidden': <true>"));
        source.join_hidden("Tres", Security::Wpa3, "s");
        until(context, "the WPA3 one asked", || sent(&nm) == 4);
        assert!(
            nm.added()
                .last()
                .unwrap()
                .print(false)
                .to_string()
                .contains("'key-mgmt': <'sae'>")
        );
    });
}

/// The settings the fake was sent for the connection added last, by section and property.
fn sent_settings(
    nm: &Nm,
) -> std::collections::HashMap<String, std::collections::HashMap<String, glib::Variant>> {
    nm.added().last().unwrap().get().expect("settings")
}

/// A company's network, method by method.
#[test]
fn a_company_network_is_joined_with_the_settings_of_each_method_and_never_shows_its_secrets() {
    in_own_context(|context| {
        let bus = Bus::start("network-company");
        let names: Vec<String> = Eap::ALL
            .iter()
            .map(|eap| format!("Empresa {}", eap.label()))
            .collect();
        let mut aps: Vec<_> = names
            .iter()
            .map(|name| ap_with(name.as_bytes(), 60, 1, 0, private_nm::ENTERPRISE))
            .collect();
        aps.push(ap(b"Casa", 70, true));
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[]);
        let (source, _) = source(Some(&bus));
        until(context, "the company's networks, free to join", || {
            source
                .shown()
                .networks
                .iter()
                .filter(|network| network.enterprise)
                .count()
                == 6
        });
        // the row of the Ajustes rápidos still does nothing for them
        assert!(
            source
                .shown()
                .networks
                .iter()
                .filter(|n| n.enterprise)
                .all(|n| !n.clickable)
        );

        let form = |eap: Eap| {
            let mut form = Form::new(eap);
            form.identity = "ana".into();
            form.password = "segredo-da-ana".into();
            form.client_cert = "/certs/ana.pem".into();
            form.private_key = "/certs/ana.key".into();
            form.private_key_password = "segredo-da-chave".into();
            form.ca_cert = "/certs/ca.pem".into();
            form
        };
        // what cannot be sent, and what is not a company's network, asks nothing
        source.join_enterprise(names[0].as_bytes(), &Form::new(Eap::Peap));
        let mut relative = form(Eap::Tls);
        relative.client_cert = "ana.pem".into();
        source.join_enterprise(names[2].as_bytes(), &relative);
        source.join_enterprise(b"Casa", &form(Eap::Peap));
        source.join_enterprise(b"Longe", &form(Eap::Peap));
        a_while(context);
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 0);

        let user = glib::user_name().to_str().unwrap().to_owned();
        let keys = |section: &std::collections::HashMap<String, glib::Variant>| {
            let mut keys: Vec<String> = section.keys().cloned().collect();
            keys.sort();
            keys
        };
        let text = |section: &std::collections::HashMap<String, glib::Variant>, key: &str| {
            section.get(key).and_then(|value| value.get::<String>())
        };
        let path = |section: &std::collections::HashMap<String, glib::Variant>, key: &str| {
            section.get(key).and_then(|value| value.get::<Vec<u8>>())
        };
        for (n, eap) in Eap::ALL.into_iter().enumerate() {
            let mut form = form(eap);
            if eap == Eap::Fast {
                form.pac_file = "/certs/ana.pac".into();
                form.provisioning = Provisioning::Authenticated;
            }
            source.join_enterprise(names[n].as_bytes(), &form);
            // a second before the answer asks nothing
            source.join_enterprise(names[n].as_bytes(), &form);
            until(context, "connected", || {
                source.shown().status == format!("Conectado a {}", names[n])
            });
            assert_eq!(calls(&nm, "AddAndActivateConnection"), n + 1, "{eap:?}");
            let settings = sent_settings(&nm);
            // the connection is the user's own, and the access point names the rest
            let own = settings["connection"]["permissions"].get::<Vec<String>>();
            assert_eq!(own, Some(vec![format!("user:{user}:")]));
            let security = &settings["802-11-wireless-security"];
            assert_eq!(
                keys(security),
                ["key-mgmt"],
                "{eap:?}: no password of a personal network"
            );
            assert_eq!(text(security, "key-mgmt").as_deref(), Some("wpa-eap"));
            let dot1x = &settings["802-1x"];
            assert_eq!(
                dot1x["eap"].get::<Vec<String>>(),
                Some(vec![eap.key().to_owned()])
            );
            assert_eq!(text(dot1x, "identity").as_deref(), Some("ana"));
            let expected: &[&str] = match eap {
                Eap::Peap => &[
                    "ca-cert",
                    "eap",
                    "identity",
                    "password",
                    "password-flags",
                    "phase2-auth",
                ],
                Eap::Ttls => &[
                    "ca-cert",
                    "eap",
                    "identity",
                    "password",
                    "password-flags",
                    "phase2-auth",
                ],
                Eap::Tls => &[
                    "ca-cert",
                    "client-cert",
                    "eap",
                    "identity",
                    "private-key",
                    "private-key-password",
                    "private-key-password-flags",
                ],
                Eap::Leap | Eap::Pwd => &["eap", "identity", "password", "password-flags"],
                Eap::Fast => &[
                    "ca-cert",
                    "eap",
                    "identity",
                    "pac-file",
                    "password",
                    "password-flags",
                    "phase1-fast-provisioning",
                    "phase2-auth",
                ],
            };
            assert_eq!(keys(dot1x), expected, "{eap:?}");
            match eap {
                Eap::Tls => {
                    assert_eq!(
                        path(dot1x, "client-cert"),
                        Some(b"file:///certs/ana.pem\0".to_vec())
                    );
                    assert_eq!(
                        path(dot1x, "private-key"),
                        Some(b"file:///certs/ana.key\0".to_vec())
                    );
                    assert_eq!(
                        text(dot1x, "private-key-password").as_deref(),
                        Some("segredo-da-chave")
                    );
                }
                _ => assert_eq!(text(dot1x, "password").as_deref(), Some("segredo-da-ana")),
            }
            if eap != Eap::Leap && eap != Eap::Pwd {
                assert_eq!(path(dot1x, "ca-cert"), Some(b"file:///certs/ca.pem\0".to_vec()));
            }
            if eap == Eap::Fast {
                assert_eq!(text(dot1x, "pac-file").as_deref(), Some("/certs/ana.pac"));
                assert_eq!(text(dot1x, "phase1-fast-provisioning").as_deref(), Some("2"));
            }
            // nothing of it is shown
            let shown = format!("{:?}", source.shown());
            for secret in ["segredo-da-ana", "segredo-da-chave"] {
                assert!(!shown.contains(secret));
            }
            // out of the way for the next: a click on the one in use leaves it
            source.click(names[n].as_bytes(), true);
            until(context, "left", || source.shown().status == "Sem conexão");
        }
        // saved now: nothing new to ask, a click connects with the saved connection
        assert_eq!(nm.saved(), 6);
        assert!(source.shown().networks.iter().all(|network| !network.enterprise));
        source.join_enterprise(names[0].as_bytes(), &form(Eap::Peap));
        a_while(context);
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 6);
    });
}

#[test]
fn a_company_network_that_the_service_refuses_says_so_without_its_words_and_leaves_nothing_saved() {
    in_own_context(|context| {
        let bus = Bus::start("network-company-refused");
        let aps = vec![ap_with(b"Empresa", 60, 1, 0, private_nm::ENTERPRISE)];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[]);
        let (source, _) = source(Some(&bus));
        until(context, "free to join", || {
            source.shown().networks.first().is_some_and(|n| n.enterprise)
        });
        nm.script.lock().unwrap().connect = Connect::Refused("senha-do-usuario recusada");
        let mut form = Form::new(Eap::Peap);
        form.identity = "ana".into();
        form.password = "senha-do-usuario".into();
        source.join_enterprise(b"Empresa", &form);
        until(context, "the refusal", || source.shown().error.is_some());
        let error = source.shown().error.unwrap();
        assert!(
            error.contains("recusou") && !error.contains("senha-do-usuario"),
            "{error}"
        );
        assert_eq!(nm.saved(), 0);
        // while saving asks an administrator's password, nothing is asked either
        nm.script.lock().unwrap().connect = Connect::Works;
        nm.permissions_change(Some("auth"));
        until(context, "not free", || !source.shown().networks[0].enterprise);
        source.join_enterprise(b"Empresa", &form);
        a_while(context);
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 1);
    });
}

#[test]
fn the_cable_and_the_details_of_a_connection_come_from_the_devices() {
    in_own_context(|context| {
        let bus = Bus::start("network-details");
        let nm = Nm::start(
            &bus.address,
            Some(true),
            true,
            vec![ap(b"Casa", 70, true)],
            &[(b"Casa", true)],
        );
        let (source, notified) = source(Some(&bus));
        until(context, "the cable up, no details yet", || {
            let cable = source.shown().cable;
            cable.visible && cable.status == "Conectado"
        });
        assert_eq!(source.shown().cable.details, None);

        // addresses, routers and servers arrive when the service has them
        nm.give_ipv4(
            private_nm::WIRED,
            "192.168.0.5",
            24,
            "192.168.0.1",
            &["1.1.1.1", "8.8.8.8"],
        );
        nm.give_ipv6(
            private_nm::WIRED,
            "fd00::5",
            64,
            "fd00::1",
            &["2001:4860:4860::8888"
                .parse::<std::net::Ipv6Addr>()
                .unwrap()
                .octets()],
        );
        until(context, "the details", || source.shown().cable.details.is_some());
        let details = source.shown().cable.details.unwrap();
        assert_eq!(details.ipv4, ["192.168.0.5/24"]);
        assert_eq!(details.ipv6, ["fd00::5/64"]);
        assert_eq!(details.gateway, ["192.168.0.1", "fd00::1"]);
        assert_eq!(details.dns, ["1.1.1.1", "8.8.8.8", "2001:4860:4860::8888"]);

        // the Wi-Fi's own, once a network is in use, and not before
        nm.give_ipv4(private_nm::WIFI, "10.0.0.7", 8, "10.0.0.1", &["10.0.0.1"]);
        a_while(context);
        assert_eq!(source.shown().details, None);
        let casa = source.shown().networks[0].clone();
        source.click(&casa.ssid, casa.secured);
        until(context, "connected, with its details", || {
            source
                .shown()
                .details
                .is_some_and(|details| details.ipv4 == ["10.0.0.7/8"])
        });

        // unplugged, plugged with no connection, and no cable device at all: each as it is,
        // told as it changes
        let told = notified.get();
        nm.plug(false, false);
        until(context, "unplugged", || {
            source.shown().cable.status == "Desconectado"
        });
        assert_eq!(source.shown().cable.details, None);
        nm.plug(true, false);
        until(context, "plugged, down", || {
            source.shown().cable.status == "Cabo ligado, sem conexão"
        });
        nm.remove_cable();
        until(context, "no cable device", || !source.shown().cable.visible);
        assert!(notified.get() >= told + 3);
    });
}

/// A machine with a second Wi-Fi that NetworkManager leaves alone, listed first: the networks
/// and the joins are those of the device it manages (found in a VM with three radios, where the
/// page showed nothing and joined nothing).
#[test]
fn the_wifi_shown_and_joined_is_the_one_networkmanager_manages() {
    in_own_context(|context| {
        let bus = Bus::start("network-unmanaged");
        let nm = Nm::start(&bus.address, Some(true), false, vec![ap(b"Nova", 90, true)], &[]);
        nm.add_unmanaged_wifi();
        let (source, _) = source(Some(&bus));
        until(context, "the managed device's network", || {
            source
                .shown()
                .networks
                .first()
                .is_some_and(|network| network.asks_password)
        });
        source.join(b"Nova", "senha-certa");
        until(context, "joined through the managed device", || {
            source.shown().networks[0].in_use
        });
        assert_eq!(source.shown().error, None);
        assert_eq!(calls(&nm, "AddAndActivateConnection"), 1);
    });
}

/// A failure blames the password only where it may be the password: a company's network that
/// does not take its login points at all it was given (the server's certificate refused looks
/// the same to NetworkManager, seen in the VM), and a network that gave no address says so.
#[test]
fn a_failure_says_what_may_have_failed() {
    in_own_context(|context| {
        let bus = Bus::start("network-failure-words");
        let aps = vec![
            ap_with(b"Empresa", 70, 1, 0, private_nm::ENTERPRISE),
            ap(b"Nova", 60, true),
        ];
        let nm = Nm::start(&bus.address, Some(true), false, aps, &[]);
        let (source, _) = source(Some(&bus));
        until(context, "both free to join", || {
            source
                .shown()
                .networks
                .iter()
                .filter(|n| n.enterprise || n.asks_password)
                .count()
                == 2
        });
        let mut form = Form::new(Eap::Peap);
        form.identity = "ana".into();
        form.password = "segredo".into();
        let company = "Não foi possível entrar em Empresa: confira o usuário, a senha e o certificado";
        let no_address = |name: &str| format!("Conectou a {name}, mas a rede não deu um endereço");
        for (connect, join_company, said) in [
            // 7: the secrets did not serve, whichever of them it was
            (Connect::FailsBecause(7), true, company.to_owned()),
            (Connect::Fails, true, company.to_owned()),
            // 5: no address came
            (Connect::FailsBecause(5), true, no_address("Empresa")),
            (Connect::FailsBecause(5), false, no_address("Nova")),
        ] {
            nm.script.lock().unwrap().connect = connect;
            match join_company {
                true => source.join_enterprise(b"Empresa", &form),
                false => source.join(b"Nova", "senha-certa"),
            }
            until(context, &said, || {
                source.shown().error.as_deref() == Some(said.as_str())
            });
            until(context, "nothing left saved", || nm.saved() == 0);
        }
    });
}
