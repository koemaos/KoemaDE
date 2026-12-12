//! "Dados dos widgets": the Bluetooth of the Ajustes rápidos and of the Ilha, fed what BlueZ
//! would report.

use koema_shell::bluetooth::{
    Ask, Asked, Asking, Device, Found, MAX_ERROR, MAX_NAME, Power, Question, Service, Switch, UNBLOCK_WAIT,
    clicked, code, forgotten, found_name, kind, nearby, pairable, pairing_failure, passkey, pin_acceptable,
    power, sample, shown, switched, turned_on_after,
};

fn device(n: u8, name: &str, connected: bool) -> Device {
    Device {
        path: format!("/org/bluez/hci0/dev_{n}"),
        name: name.to_owned(),
        icon: "audio-headset".to_owned(),
        connected,
        address: format!("00:00:00:00:00:{n:02X}"),
        class: None,
        battery: None,
    }
}

fn adapter(power: Power, devices: Vec<Device>) -> Service {
    Service::Adapter { power, devices }
}

#[test]
fn the_radio_is_read_from_the_power_state_and_from_powered_without_one() {
    assert_eq!(power(Some("on"), true), Power::On);
    assert_eq!(power(Some("off"), false), Power::Off);
    assert_eq!(power(Some("off-blocked"), false), Power::Blocked);
    assert_eq!(power(Some("off-enabling"), false), Power::Changing);
    assert_eq!(power(Some("on-disabling"), true), Power::Changing);
    // an older BlueZ, or a state not known yet
    assert_eq!(power(None, true), Power::On);
    assert_eq!(power(Some("something-new"), false), Power::Off);
}

#[test]
fn without_the_service_or_an_adapter_there_is_nothing_to_switch_and_the_row_says_why() {
    let absent = shown(&Service::Absent, &Asked::default());
    assert!(!absent.available && !absent.switchable && !absent.on);
    assert_eq!(absent.status, "O serviço de Bluetooth não está rodando");
    assert_eq!(
        absent.tooltip,
        "Bluetooth: O serviço de Bluetooth não está rodando"
    );
    let none = shown(&Service::NoAdapter, &Asked::default());
    assert!(!none.available && !none.switchable);
    assert_eq!(none.status, "Nenhum adaptador Bluetooth");
    assert_eq!(switched(&Service::Absent, true), None);
    assert_eq!(switched(&Service::NoAdapter, true), None);
}

#[test]
fn off_blocked_and_changing_show_no_devices() {
    let devices = vec![device(1, "Fone", false)];
    let off = shown(&adapter(Power::Off, devices.clone()), &Asked::default());
    assert!(off.available && off.switchable && !off.on && off.devices.is_empty());
    assert_eq!(off.status, "Desligado");
    let blocked = shown(&adapter(Power::Blocked, devices.clone()), &Asked::default());
    assert!(blocked.switchable && !blocked.on);
    assert_eq!(blocked.status, "Bloqueado pelo sistema");
    let changing = shown(&adapter(Power::Changing, devices), &Asked::default());
    assert!(changing.available && !changing.switchable);
    assert_ne!(off.icons, sample().icons, "off has its own icon");
}

#[test]
fn on_lists_the_devices_by_name_and_says_which_are_connected() {
    let service = adapter(
        Power::On,
        vec![
            device(1, "teclado", false),
            device(2, "Fone", true),
            device(3, "Alto-falante", false),
        ],
    );
    let on = shown(&service, &Asked::default());
    assert!(on.on && on.connected);
    let names: Vec<_> = on
        .devices
        .iter()
        .map(|d| (d.name.as_str(), d.state.as_str()))
        .collect();
    assert_eq!(
        names,
        [("Alto-falante", ""), ("Fone", "Conectado"), ("teclado", "")]
    );
    assert_eq!(on.status, "Conectado a Fone");
    assert_eq!(on.tooltip, "Bluetooth: Conectado a Fone");

    let two = adapter(Power::On, vec![device(1, "A", true), device(2, "B", true)]);
    assert_eq!(shown(&two, &Asked::default()).status, "2 aparelhos conectados");
    let none = shown(
        &adapter(Power::On, vec![device(1, "A", false)]),
        &Asked::default(),
    );
    assert_eq!(none.status, "Ligado");
    assert!(!none.connected);
    assert_ne!(none.icons, on.icons, "connected has its own icon");
    assert_eq!(sample().status, "Ligado");
}

#[test]
fn a_device_being_tried_says_so_and_takes_no_click() {
    let service = adapter(
        Power::On,
        vec![device(1, "Fone", false), device(2, "Mouse", true)],
    );
    assert_eq!(
        clicked(&service, &Asked::default(), "/org/bluez/hci0/dev_1"),
        Some(Ask::Connect)
    );
    assert_eq!(
        clicked(&service, &Asked::default(), "/org/bluez/hci0/dev_2"),
        Some(Ask::Disconnect)
    );
    assert_eq!(
        clicked(&service, &Asked::default(), "/org/bluez/hci0/dev_9"),
        None,
        "not listed"
    );
    let asked = Asked {
        trying: vec!["/org/bluez/hci0/dev_1".into(), "/org/bluez/hci0/dev_2".into()],
        error: None,
    };
    let trying = shown(&service, &asked);
    assert_eq!(trying.devices[0].state, "Conectando…");
    assert_eq!(trying.devices[1].state, "Desconectando…");
    assert!(trying.devices.iter().all(|device| device.trying));
    assert_eq!(clicked(&service, &asked, "/org/bluez/hci0/dev_1"), None);
    // nor while off
    let off = adapter(Power::Off, vec![device(1, "Fone", false)]);
    assert_eq!(clicked(&off, &Asked::default(), "/org/bluez/hci0/dev_1"), None);
}

#[test]
fn what_comes_from_outside_is_cut() {
    let long = "n".repeat(MAX_NAME + 30);
    let service = adapter(Power::On, vec![device(1, &long, true)]);
    let asked = Asked {
        trying: Vec::new(),
        error: Some("e".repeat(MAX_ERROR + 30)),
    };
    let shown = shown(&service, &asked);
    assert_eq!(
        shown.devices[0].name.chars().count(),
        MAX_NAME + 1,
        "the limit and an ellipsis"
    );
    assert!(shown.devices[0].name.ends_with('…'));
    assert_eq!(shown.error.unwrap().chars().count(), MAX_ERROR + 1);
    // markup is only letters
    let service = adapter(Power::On, vec![device(1, "<b>Fone</b> &amp;", false)]);
    assert_eq!(
        koema_shell::bluetooth::shown(&service, &Asked::default()).devices[0].name,
        "<b>Fone</b> &amp;"
    );
}

#[test]
fn the_switch_asks_bluez_or_lifts_the_block_first() {
    assert_eq!(
        switched(&adapter(Power::Off, vec![]), true),
        Some(Switch::Power(true))
    );
    assert_eq!(
        switched(&adapter(Power::On, vec![]), false),
        Some(Switch::Power(false))
    );
    assert_eq!(
        switched(&adapter(Power::Blocked, vec![]), true),
        Some(Switch::Unblock)
    );
    // already there, or on its way
    assert_eq!(switched(&adapter(Power::On, vec![]), true), None);
    assert_eq!(switched(&adapter(Power::Off, vec![]), false), None);
    assert_eq!(switched(&adapter(Power::Blocked, vec![]), false), None);
    assert_eq!(switched(&adapter(Power::Changing, vec![]), true), None);
}

/// A block lifted at once is followed by turning on; one that stayed for long is not, so the
/// Bluetooth never turns itself on later.
#[test]
fn the_wish_to_turn_on_after_unblocking_expires() {
    use std::time::Duration;
    assert!(turned_on_after(Duration::from_millis(30)));
    assert!(turned_on_after(UNBLOCK_WAIT));
    assert!(!turned_on_after(UNBLOCK_WAIT + Duration::from_secs(1)));
    assert!(!turned_on_after(Duration::from_secs(3 * 3600)));
}

#[test]
fn a_paired_device_can_be_forgotten_while_bluez_lists_it() {
    let one = device(1, "Fone", false);
    let service = adapter(Power::On, vec![one.clone()]);
    assert!(forgotten(&service, &one.path));
    assert!(!forgotten(&service, "/org/bluez/hci0/dev_9"), "not listed");
    // off, the list is still BlueZ's
    assert!(forgotten(&adapter(Power::Off, vec![one.clone()]), &one.path));
    assert!(!forgotten(&Service::NoAdapter, &one.path));
    assert!(!forgotten(&Service::Absent, &one.path));
}

#[test]
fn the_kind_of_a_device_is_said_in_words_from_its_icon_or_its_class() {
    assert_eq!(kind("audio-headset", None), "Fone com microfone");
    assert_eq!(kind("input-keyboard", Some(0)), "Teclado");
    // no icon BlueZ knows: the major class says it, the phone's being 2
    assert_eq!(kind("", Some(0x5a020c)), "Celular");
    assert_eq!(kind("", Some(0x240404)), "Áudio e vídeo");
    assert_eq!(kind("", None), "Aparelho Bluetooth");
    // a class of no major class this knows
    assert_eq!(kind("", Some(0x1f00)), "Aparelho Bluetooth");
}

#[test]
fn the_details_have_the_address_and_the_battery_only_when_the_device_tells_it() {
    let mut mouse = device(1, "Mouse", true);
    mouse.icon = "input-mouse".to_owned();
    let service = adapter(Power::On, vec![mouse.clone()]);
    let said = shown(&service, &Asked::default());
    assert_eq!(said.devices[0].details.summary(), "Mouse · 00:00:00:00:00:01");
    assert_eq!(said.devices[0].details.battery, None);

    mouse.battery = Some(80);
    let service = adapter(Power::On, vec![mouse.clone()]);
    let details = shown(&service, &Asked::default()).devices.remove(0).details;
    assert_eq!(details.summary(), "Mouse · 00:00:00:00:00:01 · Bateria 80%");

    // a percentage out of range is cut at 100
    mouse.battery = Some(250);
    let service = adapter(Power::On, vec![mouse]);
    let details = shown(&service, &Asked::default()).devices.remove(0).details;
    assert_eq!(details.battery, Some(100));
}

#[test]
fn an_address_from_outside_is_cut() {
    let mut odd = device(1, "Fone", false);
    odd.address = "A".repeat(500);
    let said = shown(&adapter(Power::On, vec![odd]), &Asked::default());
    assert!(said.devices[0].details.address.chars().count() <= MAX_NAME + 1);
}

fn found(n: u8, alias: &str, name: &str) -> Found {
    Found {
        path: format!("/org/bluez/hci0/dev_{n}"),
        alias: alias.to_owned(),
        name: name.to_owned(),
        address: format!("AA:BB:CC:00:00:{n:02X}"),
        icon: "phone".to_owned(),
        class: None,
    }
}

/// A found device is listed by its name; one BlueZ only knows by its address
/// (its alias is the address with dashes) has none, and is not listed.
#[test]
fn a_found_device_is_named_by_its_alias_or_name_and_one_with_neither_is_not_listed() {
    assert_eq!(found_name(&found(1, "Celular", "")).as_deref(), Some("Celular"));
    // the alias BlueZ makes of the address is no name; the device's own name is
    assert_eq!(
        found_name(&found(2, "AA-BB-CC-00-00-02", "Fone")).as_deref(),
        Some("Fone")
    );
    assert_eq!(found_name(&found(3, "AA-BB-CC-00-00-03", "")), None);
    assert_eq!(found_name(&found(4, "AA:BB:CC:00:00:04", "  ")), None);
    assert_eq!(found_name(&found(5, "", "")), None);
    let all = [
        found(1, "Zebra", ""),
        found(2, "AA-BB-CC-00-00-02", ""),
        found(3, "alfa", ""),
    ];
    let listed = nearby(&all, &[]);
    let names: Vec<_> = listed.iter().map(|device| device.name.as_str()).collect();
    assert_eq!(names, ["alfa", "Zebra"], "by name, the nameless left out");
    assert_eq!(listed[0].kind, "Celular");
    assert!(
        listed
            .iter()
            .all(|device| device.state.is_empty() && !device.pairing)
    );
}

#[test]
fn a_device_being_paired_says_so_and_takes_no_click() {
    let all = [
        found(1, "Fone", ""),
        found(2, "Mouse", ""),
        found(3, "AA-BB-CC-00-00-03", ""),
    ];
    let pairing = vec!["/org/bluez/hci0/dev_1".to_owned()];
    let listed = nearby(&all, &pairing);
    assert_eq!((listed[0].state.as_str(), listed[0].pairing), ("Pareando…", true));
    assert_eq!((listed[1].state.as_str(), listed[1].pairing), ("", false));
    assert!(
        !pairable(&all, &pairing, "/org/bluez/hci0/dev_1"),
        "already pairing"
    );
    assert!(pairable(&all, &pairing, "/org/bluez/hci0/dev_2"));
    assert!(
        !pairable(&all, &pairing, "/org/bluez/hci0/dev_3"),
        "no name, not listed"
    );
    assert!(!pairable(&all, &pairing, "/org/bluez/hci0/dev_9"), "not found");
}

#[test]
fn what_comes_from_a_found_device_is_cut() {
    let long = "n".repeat(MAX_NAME + 30);
    let listed = nearby(&[found(1, &long, "")], &[]);
    assert_eq!(listed[0].name.chars().count(), MAX_NAME + 1);
    assert!(listed[0].name.ends_with('…'));
}

#[test]
fn a_pin_is_one_to_sixteen_characters_and_a_passkey_a_number_up_to_999999() {
    assert!(!pin_acceptable(""));
    assert!(pin_acceptable("0"));
    assert!(pin_acceptable("0000"));
    assert!(pin_acceptable("abc123"), "a PIN may be alphanumeric");
    assert!(pin_acceptable(&"x".repeat(16)));
    assert!(!pin_acceptable(&"x".repeat(17)));
    assert!(pin_acceptable(&"é".repeat(16)), "characters, not bytes");
    assert!(!pin_acceptable("12\n34"), "no control character");

    assert_eq!(passkey(""), None);
    assert_eq!(passkey("0"), Some(0));
    assert_eq!(passkey("000042"), Some(42));
    assert_eq!(passkey("999999"), Some(999_999));
    assert_eq!(passkey("1000000"), None);
    assert_eq!(passkey("12a"), None);
    assert_eq!(passkey("-1"), None);
    assert_eq!(passkey("+1"), None);
    assert_eq!(passkey("١٢"), None, "digits of another script");
}

#[test]
fn a_question_says_what_it_asks_with_the_code_in_six_digits() {
    let asking = |question| Asking {
        path: "/org/bluez/hci0/dev_1".into(),
        device: "Fone".into(),
        question,
    };
    assert_eq!(code(42), "000042");
    let confirm = asking(Question::Confirm(123_456));
    assert_eq!(confirm.text(), "Confirme que o código 123456 aparece em Fone");
    assert!(confirm.answerable() && !confirm.typed());
    assert_eq!(
        asking(Question::Confirm(7)).text(),
        "Confirme que o código 000007 aparece em Fone"
    );
    assert_eq!(
        asking(Question::Authorize).text(),
        "Fone quer parear com este computador"
    );
    let pin = asking(Question::Pin);
    assert_eq!(pin.text(), "Digite o PIN de Fone");
    assert!(pin.answerable() && pin.typed());
    assert!(asking(Question::Passkey).typed());
    let shown = asking(Question::DisplayPasskey(51));
    assert_eq!(shown.text(), "Digite 000051 em Fone e aperte Enter");
    assert!(!shown.answerable() && !shown.typed());
    assert_eq!(
        asking(Question::DisplayPin("012345".into())).text(),
        "Digite 012345 em Fone e aperte Enter"
    );
}

#[test]
fn a_failed_pairing_is_said_in_plain_words_never_in_the_services() {
    for error in [
        "org.bluez.Error.AuthenticationFailed",
        "org.bluez.Error.AuthenticationRejected",
        "org.bluez.Error.AuthenticationCanceled",
        "org.bluez.Error.AuthenticationTimeout",
        "org.bluez.Error.ConnectionAttemptFailed",
        "org.bluez.Error.AlreadyExists",
        "org.bluez.Error.InProgress",
        "org.bluez.Error.Something",
        "",
    ] {
        let said = pairing_failure(error);
        assert!(!said.is_empty() && !said.contains("org.bluez"), "{error}: {said}");
    }
    assert_eq!(
        pairing_failure("org.bluez.Error.AuthenticationCanceled"),
        "O pareamento foi cancelado."
    );
    assert_ne!(
        pairing_failure("org.bluez.Error.AuthenticationFailed"),
        pairing_failure("org.bluez.Error.AuthenticationTimeout")
    );
}

/// BlueZ's words (`br-connection-unknown`, seen on a real phone) stay in the log: the page says
/// what failed in plain words, picked by the reason when it helps.
#[test]
fn a_failure_is_said_in_plain_words_never_in_bluezs() {
    use koema_shell::bluetooth::{Failed, failure};
    let cannot = "Não foi possível conectar a Celular. Deixe-o ligado e perto, e tente de novo.";
    for message in [
        "br-connection-unknown",
        "br-connection-page-timeout",
        "le-connection-abort-by-local",
        "",
        "Input/output error",
    ] {
        assert_eq!(failure(Failed::Connect, "Celular", message), cannot, "{message}");
    }
    assert_eq!(
        failure(Failed::Connect, "Celular", "br-connection-profile-unavailable"),
        "Não foi possível conectar a Celular: ele não oferece nada que este computador saiba usar."
    );
    assert_eq!(
        failure(Failed::Connect, "Celular", "br-connection-key-missing"),
        "Celular recusou a conexão. Se continuar, esqueça o aparelho e pareie de novo."
    );
    assert_eq!(
        failure(Failed::Disconnect, "Celular", "x"),
        "Não foi possível desconectar Celular."
    );
    assert_eq!(
        failure(Failed::Forget, "Celular", "x"),
        "Não foi possível esquecer Celular."
    );
    assert_eq!(
        failure(Failed::PowerOn, "", "x"),
        "Não foi possível ligar o Bluetooth."
    );
    for failed in [
        Failed::Connect,
        Failed::Disconnect,
        Failed::Forget,
        Failed::PowerOn,
        Failed::PowerOff,
    ] {
        assert!(!failure(failed, "C", "br-connection-unknown").contains("br-connection"));
    }
}
