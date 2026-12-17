//! "Dados dos widgets": the network of the Ajustes rápidos and of the Ilha, fed what
//! NetworkManager would report.

use koema_shell::network::enterprise::{Eap, Field, Form, Provisioning, path_acceptable};
use koema_shell::network::{
    AccessPoint, Ask, Cable, Details, MAX_ERROR, Permissions, Primary, Saved, Security, Service, Wifi,
    acceptable, clicked, enterprise, forgotten, hidden_acceptable, hidden_name_acceptable, joined,
    joined_enterprise, joins_hidden, level, name, permissions, primary, protection, sample, scans, shown,
    switched,
};

const FREE: Option<Permissions> = Some(Permissions {
    switch: true,
    connect: true,
    add: true,
    scan: true,
    system: true,
});

fn ap(n: u32, ssid: &[u8], strength: u8, secured: bool) -> AccessPoint {
    AccessPoint {
        path: format!("/ap/{n}"),
        ssid: ssid.to_vec(),
        strength,
        secured,
        personal: secured,
        sae_only: false,
        enterprise: false,
    }
}

fn on(
    aps: Vec<AccessPoint>,
    active: Option<u32>,
    connecting: Option<u32>,
    saved: &[(&[u8], bool)],
) -> Service {
    Service::Present {
        wifi: Wifi::On {
            aps,
            active: active.map(|n| format!("/ap/{n}")),
            connecting: connecting.map(|n| format!("/ap/{n}")),
        },
        primary: Primary::None,
        saved: (saved.iter().enumerate())
            .map(|(n, (ssid, secured))| Saved {
                path: format!("/saved/{}", 9 - n),
                ssid: ssid.to_vec(),
                secured: *secured,
                own: false,
            })
            .collect(),
        cable: Cable::NoDevice,
        wifi_details: None,
    }
}

fn present(wifi: Wifi, primary: Primary) -> Service {
    Service::Present {
        wifi,
        primary,
        saved: Vec::new(),
        cable: Cable::NoDevice,
        wifi_details: None,
    }
}

#[test]
fn a_name_is_bytes_from_the_air_shown_as_text() {
    assert_eq!(name(b"Casa"), "Casa");
    assert_eq!(name("Café ☕".as_bytes()), "Café ☕");
    // bytes that are no text, and what is not printed
    assert_eq!(name(b"\xffRede\n\x1b[31m"), "\u{fffd}Rede\u{fffd}\u{fffd}[31m");
    // markup is only letters
    assert_eq!(name(b"<b>Casa</b>&amp;"), "<b>Casa</b>&amp;");
    // 32 bytes, the longest a name is, are kept whole
    assert_eq!(name(&[b'a'; 32]).chars().count(), 32);
    assert_eq!(
        name(&[b'a'; 40]).chars().count(),
        33,
        "more is no name: cut, with an ellipsis"
    );
}

#[test]
fn a_signal_has_five_levels() {
    assert_eq!(
        [0, 4, 5, 29, 30, 54, 55, 79, 80, 100].map(level),
        [0, 0, 1, 1, 2, 2, 3, 3, 4, 4]
    );
}

#[test]
fn the_primary_connection_is_read_by_its_type() {
    assert_eq!(primary(""), Primary::None);
    assert_eq!(primary("802-3-ethernet"), Primary::Wired);
    assert_eq!(primary("802-11-wireless"), Primary::Wifi);
    assert_eq!(primary("bridge"), Primary::Other);
}

#[test]
fn an_action_is_free_only_when_networkmanager_says_yes() {
    let answers = |action: &str| match action {
        "org.freedesktop.NetworkManager.enable-disable-wifi" => Some("yes".to_owned()),
        "org.freedesktop.NetworkManager.network-control" => Some("auth".to_owned()),
        "org.freedesktop.NetworkManager.wifi.scan" => Some("no".to_owned()),
        _ => None,
    };
    assert_eq!(
        permissions(answers),
        Permissions {
            switch: true,
            connect: false,
            add: false,
            scan: false,
            system: false
        }
    );
}

#[test]
fn each_network_shows_once_the_strongest_level_first_then_by_name() {
    let service = on(
        vec![
            ap(1, b"beta", 60, true),
            ap(2, b"Alfa", 62, true),
            ap(3, b"beta", 90, true),
            ap(4, b"gama", 10, false),
            ap(5, b"", 99, false),
            // the same name, open: another network
            ap(6, b"Alfa", 58, false),
        ],
        Some(1),
        None,
        &[(b"beta", true)],
    );
    let shown = shown(&service, FREE, None);
    let rows: Vec<_> = (shown.networks.iter())
        .map(|n| (n.name.as_str(), n.secured, n.in_use, n.icon))
        .collect();
    assert_eq!(
        rows,
        [
            // in use through its weaker access point, shown by its stronger
            ("beta", true, true, "network-wireless-signal-excellent-symbolic"),
            ("Alfa", false, false, "network-wireless-signal-good-symbolic"),
            ("Alfa", true, false, "network-wireless-signal-good-symbolic"),
            ("gama", false, false, "network-wireless-signal-weak-symbolic"),
        ]
    );
    assert_eq!(shown.status, "Conectado a beta");
    assert_eq!(shown.tooltip, "Wi-Fi: beta");
    assert_eq!(shown.icons, ["network-wireless-signal-excellent-symbolic"; 2]);
    assert_eq!(shown.networks[0].state, "Conectada");
}

#[test]
fn a_click_connects_a_known_or_open_network_and_leaves_the_one_in_use() {
    let aps = vec![
        ap(1, b"salva", 60, true),
        ap(2, b"aberta", 60, false),
        ap(3, b"nova", 60, true),
        ap(4, b"salva", 80, true),
        // an open network with the name of a saved one with a password: not that one
        ap(5, b"salva", 70, false),
    ];
    // two saved connections for the one network: the first by path is the one
    let saved: &[(&[u8], bool)] = &[(b"salva", true), (b"salva", true)];
    let idle = on(aps.clone(), None, None, saved);
    // the saved connection, through the network's strongest access point
    assert_eq!(
        clicked(&idle, FREE, b"salva", true),
        Some(Ask::Activate {
            connection: "/saved/8".into(),
            ap: "/ap/4".into()
        })
    );
    assert_eq!(
        clicked(&idle, FREE, b"aberta", false),
        Some(Ask::Add { ap: "/ap/2".into() })
    );
    assert_eq!(
        clicked(&idle, FREE, b"salva", false),
        Some(Ask::Add { ap: "/ap/5".into() })
    );
    // a new network with a common password: the click asks the password
    assert_eq!(clicked(&idle, FREE, b"nova", true), Some(Ask::Password));
    let join = joined(&idle, FREE, b"nova").expect("what joining it asks for");
    assert_eq!((join.ap.as_str(), join.key_mgmt), ("/ap/3", "wpa-psk"));
    // only such a click is answered with a join
    assert_eq!(joined(&idle, FREE, b"salva"), None);
    assert_eq!(joined(&idle, FREE, b"aberta"), None);
    assert_eq!(joined(&idle, None, b"nova"), None);
    let new = shown(&idle, FREE, None)
        .networks
        .into_iter()
        .find(|n| n.name == "nova")
        .unwrap();
    assert!(new.clickable && new.asks_password && new.why.is_empty());
    assert_eq!(clicked(&idle, FREE, b"longe", false), None, "not in range");

    let using = on(aps.clone(), Some(1), None, saved);
    assert_eq!(clicked(&using, FREE, b"salva", true), Some(Ask::Disconnect));
    // on its way: a click gives up
    let trying = on(aps, None, Some(2), saved);
    let shown = shown(&trying, FREE, None);
    assert_eq!(shown.status, "Conectando a aberta…");
    assert_eq!(
        shown.networks.iter().find(|n| n.name == "aberta").unwrap().state,
        "Conectando…"
    );
    assert_eq!(clicked(&trying, FREE, b"aberta", false), Some(Ask::Disconnect));
}

#[test]
fn what_is_not_free_is_dimmed_says_why_and_asks_nothing() {
    let service = on(
        vec![ap(1, b"salva", 60, true), ap(2, b"aberta", 60, false)],
        None,
        None,
        &[(b"salva", true)],
    );
    // not answered yet
    let unknown = shown(&service, None, None);
    assert!(unknown.available && unknown.on && !unknown.switchable);
    assert_eq!(unknown.why, "Aguardando o serviço de rede");
    assert!(
        unknown
            .networks
            .iter()
            .all(|n| !n.clickable && n.why == unknown.why)
    );
    assert_eq!(clicked(&service, None, b"salva", true), None);
    assert!(!switched(&service, None, false) && !scans(&service, None));

    // connecting is free, saving is not: the saved one connects, the open one would ask a password
    let some = Some(Permissions {
        switch: false,
        connect: true,
        add: false,
        scan: true,
        system: false,
    });
    let shown = shown(&service, some, None);
    assert_eq!(shown.why, "Esta ação pede a senha de administrador");
    let by_name = |name: &str| shown.networks.iter().find(|n| n.name == name).unwrap();
    assert!(by_name("salva").clickable);
    assert!(!by_name("aberta").clickable);
    assert_eq!(by_name("aberta").why, "Esta ação pede a senha de administrador");
    assert_eq!(clicked(&service, some, b"aberta", false), None);
    assert!(!switched(&service, some, false) && scans(&service, some));
}

#[test]
fn the_wifi_off_blocked_missing_or_the_service_absent() {
    let absent = shown(&Service::Absent, FREE, None);
    assert!(!absent.available && !absent.switchable);
    assert_eq!(absent.status, "O serviço de rede não está rodando");
    assert_eq!(absent.tooltip, "Rede: O serviço de rede não está rodando");
    assert_eq!(absent.icons[0], "network-offline-symbolic");
    // no connection of any kind, which alto contraste draws in the colour of the text; not the Wi-Fi
    // that is off or the cable that is in use
    assert!(absent.offline());

    let off = present(Wifi::Off { blocked: false }, Primary::None);
    let shown_off = shown(&off, FREE, None);
    assert!(shown_off.available && shown_off.switchable && !shown_off.on && !shown_off.offline());
    assert_eq!(
        (shown_off.status.as_str(), shown_off.tooltip.as_str()),
        ("Desligado", "Wi-Fi desligado")
    );
    assert!(switched(&off, FREE, true) && !switched(&off, FREE, false) && !scans(&off, FREE));

    // a switch of the machine: the Wi-Fi's own cannot lift it
    let blocked = shown(&present(Wifi::Off { blocked: true }, Primary::None), FREE, None);
    assert!(blocked.available && !blocked.switchable);
    assert_eq!(blocked.status, "Bloqueado por uma chave do aparelho");

    let none = shown(&present(Wifi::NoDevice, Primary::None), FREE, None);
    assert!(!none.available);
    assert_eq!(
        (none.status.as_str(), none.tooltip.as_str()),
        ("Nenhum aparelho de Wi-Fi", "Sem rede")
    );
}

#[test]
fn on_a_cable_the_row_says_so_and_the_widget_shows_the_cable() {
    let wired_off = shown(&present(Wifi::Off { blocked: false }, Primary::Wired), FREE, None);
    assert_eq!(wired_off.status, "Desligado. Rede cabeada em uso");
    assert_eq!(wired_off.tooltip, "Rede cabeada");
    assert_eq!(wired_off.icons[0], "network-wired-symbolic");
    assert_eq!(sample().tooltip, "Rede cabeada");
    assert_eq!(sample().status, "Rede cabeada em uso. Nenhum aparelho de Wi-Fi");

    // the Wi-Fi on beside the cable: the list, and the cable as the state
    let both = Service::Present {
        wifi: Wifi::On {
            aps: vec![ap(1, b"Casa", 70, false)],
            active: None,
            connecting: None,
        },
        primary: Primary::Wired,
        saved: Vec::new(),
        cable: Cable::NoDevice,
        wifi_details: None,
    };
    let shown_both = shown(&both, FREE, None);
    assert_eq!(shown_both.status, "Rede cabeada em uso");
    assert_eq!(shown_both.networks.len(), 1);
    assert_eq!(shown_both.icons[0], "network-wired-symbolic");

    // something else carries the traffic, a bridge: the Widget still says there is a network
    let other = shown(&present(Wifi::NoDevice, Primary::Other), FREE, None);
    assert_eq!(other.tooltip, "Rede conectada");
    let idle = shown(
        &present(
            Wifi::On {
                aps: vec![],
                active: None,
                connecting: None,
            },
            Primary::None,
        ),
        FREE,
        None,
    );
    assert_eq!(
        (idle.status.as_str(), idle.tooltip.as_str()),
        ("Sem conexão", "Wi-Fi: sem conexão")
    );
}

#[test]
fn an_error_is_cut() {
    let long = "e".repeat(MAX_ERROR + 50);
    let shown = shown(&Service::Absent, None, Some(&long));
    assert_eq!(shown.error.unwrap().chars().count(), MAX_ERROR + 1);
}

/// How an access point is protected, by NetworkManager's flags.
#[test]
fn the_protection_is_read_from_the_access_points_flags() {
    // (asks a password, a common one does, only the newer kind)
    assert_eq!(protection(0, 0, 0), (false, false, false), "open");
    assert_eq!(protection(1, 0, 0x188), (true, true, false), "WPA2 personal");
    assert_eq!(protection(1, 0x188, 0), (true, true, false), "WPA personal");
    assert_eq!(
        protection(1, 0, 0x588),
        (true, true, false),
        "WPA2 and WPA3 personal"
    );
    assert_eq!(protection(1, 0, 0x488), (true, true, true), "WPA3 personal only");
    assert_eq!(protection(1, 0, 0x288), (true, false, false), "a company's login");
    assert_eq!(protection(1, 0, 0), (true, false, false), "WEP");
    assert_eq!(
        protection(0, 0, 0x888),
        (true, false, false),
        "encrypted without a password"
    );
    assert_eq!(
        protection(0, 0, 0x1000),
        (false, false, false),
        "open, offering encryption too"
    );
}

#[test]
fn a_password_is_acceptable_by_the_kind_of_network() {
    assert!(acceptable("12345678", false));
    assert!(acceptable(&"a".repeat(63), false));
    assert!(
        acceptable(&"0aF9".repeat(16), false),
        "the key itself, 64 hexadecimal digits"
    );
    assert!(!acceptable("", false) && !acceptable("1234567", false));
    assert!(
        !acceptable(&"g".repeat(64), false),
        "64 letters that are no hexadecimal key"
    );
    // any letters, counted in bytes, as NetworkManager's own check does
    assert!(acceptable("senhaçã123", false));
    assert!(acceptable("çççç", false), "eight bytes");
    assert!(
        !acceptable(&"ç".repeat(32), false),
        "64 bytes that are no hexadecimal key"
    );
    // the newer kind takes any length, but not nothing
    assert!(acceptable("123", true) && acceptable("senhaçã", true));
    assert!(!acceptable("", true));
}

#[test]
fn a_network_that_takes_no_common_password_is_dimmed_and_one_with_both_kinds_joins_by_the_right_one() {
    let other = |n: u32, ssid: &[u8], strength: u8| AccessPoint {
        personal: false,
        ..ap(n, ssid, strength, true)
    };
    let newer = AccessPoint {
        sae_only: true,
        ..ap(5, b"nova3", 50, true)
    };
    let service = on(
        vec![
            other(1, b"empresa", 80),
            // one name, a company's access point stronger than the personal one
            other(2, b"mista", 90),
            ap(3, b"mista", 40, true),
            ap(4, b"mista", 60, true),
            newer,
        ],
        None,
        None,
        &[],
    );
    let shown = shown(&service, FREE, None);
    let by_name = |name: &str| shown.networks.iter().find(|n| n.name == name).unwrap();
    assert!(!by_name("empresa").clickable && !by_name("empresa").asks_password);
    assert_eq!(
        by_name("empresa").why,
        "Este tipo de rede fica para a página Rede"
    );
    assert_eq!(clicked(&service, FREE, b"empresa", true), None);
    assert_eq!(joined(&service, FREE, b"empresa"), None);
    // the strongest of those that take a common password
    assert!(by_name("mista").asks_password);
    assert_eq!(joined(&service, FREE, b"mista").unwrap().ap, "/ap/4");
    let join = joined(&service, FREE, b"nova3").unwrap();
    assert_eq!((join.key_mgmt, join.sae_only), ("sae", true));
    assert!(by_name("nova3").sae_only && !by_name("mista").sae_only);

    // saving is not free: the password is not asked, the row says why
    let no_saving = Some(Permissions {
        add: false,
        ..FREE.unwrap()
    });
    let dimmed = koema_shell::network::shown(&service, no_saving, None).networks;
    assert!(dimmed.iter().all(|n| !n.asks_password && !n.clickable));
    assert_eq!(joined(&service, no_saving, b"mista"), None);
}

fn saved(path: &str, ssid: &[u8], own: bool) -> Saved {
    Saved {
        path: path.to_owned(),
        ssid: ssid.to_vec(),
        secured: true,
        own,
    }
}

#[test]
fn forgetting_asks_the_own_or_the_system_action_of_each_saved_connection() {
    let service = Service::Present {
        wifi: Wifi::NoDevice,
        primary: Primary::None,
        saved: vec![saved("/s/2", b"Zeca", true), saved("/s/1", b"casa", false)],
        cable: Cable::NoDevice,
        wifi_details: None,
    };
    // no Wi-Fi device: nothing to forget it for
    assert!(shown(&service, FREE, None).saved.is_empty());
    let on = |saved| Service::Present {
        wifi: Wifi::On {
            aps: Vec::new(),
            active: None,
            connecting: None,
        },
        primary: Primary::None,
        saved,
        cable: Cable::NoDevice,
        wifi_details: None,
    };
    let service = on(vec![saved("/s/2", b"Zeca", true), saved("/s/1", b"casa", false)]);
    // in range or not, by name, whatever the case
    let listed = shown(&service, FREE, None).saved;
    assert_eq!(
        listed.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["casa", "Zeca"]
    );
    assert!(listed.iter().all(|s| s.forgettable && s.why.is_empty()));
    assert!(forgotten(&service, FREE, "/s/1") && !forgotten(&service, FREE, "/s/9"));

    // the user's own is free while the system's is not, and the reverse
    let own_only = Some(Permissions {
        system: false,
        ..FREE.unwrap()
    });
    assert!(forgotten(&service, own_only, "/s/2") && !forgotten(&service, own_only, "/s/1"));
    let why = shown(&service, own_only, None).saved;
    assert_eq!(why[0].why, "Esta ação pede a senha de administrador");
    let system_only = Some(Permissions {
        add: false,
        ..FREE.unwrap()
    });
    assert!(!forgotten(&service, system_only, "/s/2") && forgotten(&service, system_only, "/s/1"));
    // until NetworkManager has answered nothing is free
    assert!(!forgotten(&service, None, "/s/1"));
    assert_eq!(
        shown(&service, None, None).saved[0].why,
        "Aguardando o serviço de rede"
    );
    // a name that is not text is shown as text, cut
    let long = vec![b'a'; 32];
    let service = on(vec![saved(
        "/s/3",
        &[long.clone(), b"\x07".to_vec()].concat(),
        true,
    )]);
    let cut = shown(&service, FREE, None).saved[0].name.clone();
    assert!(cut.ends_with('…') && !cut.contains('\u{7}'), "{cut}");
}

#[test]
fn a_hidden_network_is_joined_by_its_name_in_bytes_and_a_password_of_its_kind() {
    assert!(hidden_name_acceptable("Casa") && hidden_name_acceptable(&"a".repeat(32)));
    assert!(!hidden_name_acceptable("") && !hidden_name_acceptable(&"a".repeat(33)));
    // 32 bytes, not letters: 17 of two bytes are 34
    assert!(!hidden_name_acceptable(&"é".repeat(17)) && hidden_name_acceptable(&"é".repeat(16)));
    assert!(!hidden_name_acceptable("a\nb") && !hidden_name_acceptable("a\0"));

    assert!(hidden_acceptable("Casa", Security::Open, ""));
    assert!(!hidden_acceptable("Casa", Security::Open, "senha qualquer"));
    assert!(hidden_acceptable("Casa", Security::Wpa, "12345678"));
    assert!(!hidden_acceptable("Casa", Security::Wpa, "1234567"));
    // the newer kind takes any length but none
    assert!(hidden_acceptable("Casa", Security::Wpa3, "1") && !hidden_acceptable("Casa", Security::Wpa3, ""));
    assert!(!hidden_acceptable("", Security::Wpa, "12345678"));
    assert_eq!(
        [Security::Open, Security::Wpa, Security::Wpa3].map(Security::key_mgmt),
        [None, Some("wpa-psk"), Some("sae")]
    );

    // asked of a Wi-Fi that is on, and of saving and connecting being free
    let off = present(Wifi::Off { blocked: false }, Primary::None);
    assert!(!joins_hidden(&off, FREE));
    let service = on(Vec::new(), None, None, &[]);
    assert!(joins_hidden(&service, FREE));
    assert!(!joins_hidden(&service, None));
    let no_saving = Some(Permissions {
        add: false,
        ..FREE.unwrap()
    });
    let shown = shown(&service, no_saving, None);
    assert!(!shown.hidden);
    assert_eq!(shown.hidden_why, "Esta ação pede a senha de administrador");
}

#[test]
fn the_cable_and_the_details_are_shown_as_the_device_says() {
    let with = |cable| Service::Present {
        wifi: Wifi::NoDevice,
        primary: Primary::None,
        saved: Vec::new(),
        cable,
        wifi_details: None,
    };
    let cable = |cable| shown(&with(cable), FREE, None).cable;
    assert!(!cable(Cable::NoDevice).visible);
    let unplugged = cable(Cable::Unplugged);
    assert!(unplugged.visible && !unplugged.dimmed);
    assert_eq!(unplugged.status, "Desconectado");
    let details = Details {
        ipv4: vec!["192.168.0.5/24".to_owned()],
        gateway: vec!["192.168.0.1".to_owned()],
        dns: vec!["1.1.1.1".to_owned()],
        ..Details::default()
    };
    let up = cable(Cable::Plugged {
        up: true,
        details: Some(details.clone()),
    });
    assert_eq!(
        (up.status.as_str(), up.details),
        ("Conectado", Some(details.clone()))
    );
    // plugged in but no connection: said so, no details
    let down = cable(Cable::Plugged {
        up: false,
        details: Some(details.clone()),
    });
    assert_eq!(
        (down.status.as_str(), down.details),
        ("Cabo ligado, sem conexão", None)
    );
    // without the service the card is there, dimmed
    let absent = shown(&Service::Absent, FREE, None).cable;
    assert!(absent.visible && absent.dimmed);
    assert_eq!(absent.status, "O serviço de rede não está rodando");

    // the Wi-Fi's details show only while a network is in use
    let wifi = |active: Option<u32>| Service::Present {
        wifi: Wifi::On {
            aps: vec![ap(1, b"Casa", 70, true)],
            active: active.map(|n| format!("/ap/{n}")),
            connecting: None,
        },
        primary: Primary::None,
        saved: Vec::new(),
        cable: Cable::NoDevice,
        wifi_details: Some(details.clone()),
    };
    assert_eq!(shown(&wifi(Some(1)), FREE, None).details, Some(details.clone()));
    assert_eq!(shown(&wifi(None), FREE, None).details, None);
}

fn company(n: u32, ssid: &[u8], strength: u8) -> AccessPoint {
    AccessPoint {
        personal: false,
        enterprise: true,
        ..ap(n, ssid, strength, true)
    }
}

#[test]
fn a_company_network_is_known_by_its_flags_and_joined_by_the_rede_page_only() {
    // 0x200: 802.1X; a network that also takes a common password is a personal one
    assert!(enterprise(0, 0x288) && enterprise(0x288, 0) && !enterprise(0, 0x188) && !enterprise(0, 0));
    let service = on(
        vec![company(1, b"Empresa", 70), ap(2, b"Casa", 20, true)],
        None,
        None,
        &[],
    );
    let shown = shown(&service, FREE, None);
    let empresa = &shown.networks[0];
    assert_eq!(empresa.name, "Empresa");
    // the Ajustes rápidos' row still says it is not theirs; the Rede page reads `enterprise`
    assert!(empresa.enterprise && !empresa.clickable && !empresa.asks_password);
    assert_eq!(empresa.why, "Este tipo de rede fica para a página Rede");
    assert!(!shown.networks[1].enterprise);
    assert_eq!(
        joined_enterprise(&service, FREE, b"Empresa"),
        Some("/ap/1".to_owned())
    );
    assert_eq!(joined_enterprise(&service, FREE, b"Casa"), None);
    assert_eq!(joined_enterprise(&service, FREE, b"Longe"), None);
    // not while saving asks an administrator's password, nor while nothing is known
    let locked = Some(Permissions {
        add: false,
        ..FREE.unwrap()
    });
    assert!(!self::shown(&service, locked, None).networks[0].enterprise);
    assert_eq!(joined_enterprise(&service, locked, b"Empresa"), None);
    assert_eq!(joined_enterprise(&service, None, b"Empresa"), None);
    // saved already: a click connects with it, there is nothing new to ask
    let saved = on(
        vec![company(1, b"Empresa", 70)],
        None,
        None,
        &[(b"Empresa", true)],
    );
    assert!(!self::shown(&saved, FREE, None).networks[0].enterprise);
    assert_eq!(joined_enterprise(&saved, FREE, b"Empresa"), None);
    // of two access points, the stronger
    let two = on(
        vec![company(1, b"Empresa", 40), company(2, b"Empresa", 80)],
        None,
        None,
        &[],
    );
    assert_eq!(
        joined_enterprise(&two, FREE, b"Empresa"),
        Some("/ap/2".to_owned())
    );
    // a network that has a personal access point too is asked a password, not a login
    let mixed = on(
        vec![company(1, b"Mista", 40), ap(2, b"Mista", 30, true)],
        None,
        None,
        &[],
    );
    assert!(!self::shown(&mixed, FREE, None).networks[0].enterprise);
}

fn filled(eap: Eap) -> Form {
    let mut form = Form::new(eap);
    form.identity = "ana".into();
    form.password = "segredo".into();
    form.client_cert = "/certs/ana.pem".into();
    form.private_key = "/certs/ana.key".into();
    form
}

fn text(properties: &std::collections::HashMap<String, glib::Variant>, key: &str) -> Option<String> {
    properties.get(key)?.get::<String>()
}

#[test]
fn each_method_asks_its_own_fields_and_conectar_waits_for_the_required_ones() {
    let names = |eap: Eap| -> Vec<&str> {
        // the label's own words are enough to tell the fields apart
        eap.fields()
            .iter()
            .map(|field| match field {
                Field::Identity => "identity",
                Field::AnonymousIdentity => "anonymous",
                Field::Password => "password",
                Field::CaCert => "ca",
                Field::ClientCert => "client",
                Field::PrivateKey => "key",
                Field::PrivateKeyPassword => "key-password",
                Field::PacFile => "pac",
            })
            .collect()
    };
    assert_eq!(names(Eap::Peap), ["identity", "anonymous", "password", "ca"]);
    assert_eq!(names(Eap::Ttls), ["identity", "anonymous", "password", "ca"]);
    assert_eq!(
        names(Eap::Tls),
        ["identity", "ca", "client", "key", "key-password"]
    );
    assert_eq!(names(Eap::Leap), ["identity", "password"]);
    assert_eq!(
        names(Eap::Fast),
        ["identity", "anonymous", "password", "ca", "pac"]
    );
    assert_eq!(names(Eap::Pwd), ["identity", "password"]);
    assert_eq!(
        Eap::ALL.map(Eap::label),
        ["PEAP", "TTLS", "TLS", "LEAP", "FAST", "PWD"]
    );

    // what each needs before "Conectar", and nothing of what it does not ask
    for eap in [Eap::Peap, Eap::Ttls, Eap::Leap, Eap::Pwd] {
        let mut form = Form::new(eap);
        assert_eq!(form.rule().as_deref(), Some("Digite o usuário"), "{eap:?}");
        form.identity = "ana".into();
        assert_eq!(form.rule().as_deref(), Some("Digite a senha"), "{eap:?}");
        form.password = "segredo".into();
        assert!(
            form.acceptable(),
            "{eap:?}: the network's certificate is optional or none"
        );
    }
    let mut tls = Form::new(Eap::Tls);
    tls.identity = "ana".into();
    tls.password = "not asked by TLS".into();
    assert_eq!(tls.rule().as_deref(), Some("Escolha o certificado do usuário"));
    tls.client_cert = "/certs/ana.pem".into();
    assert_eq!(tls.rule().as_deref(), Some("Escolha a chave do usuário"));
    tls.private_key = "/certs/ana.key".into();
    assert!(
        tls.acceptable(),
        "the key's password is optional: the key may be unlocked"
    );
    // a file is a whole path, also where it is optional
    for bad in ["ana.pem", "~/ana.pem", "certs/ana.pem", "/a\nb", "/a\u{1b}b"] {
        tls.ca_cert = bad.into();
        assert!(!tls.acceptable() && !path_acceptable(bad), "{bad:?}");
    }
    tls.ca_cert = "/certs/ca.pem".into();
    assert!(tls.acceptable() && !path_acceptable(&format!("/{}", "a".repeat(4096))));

    // FAST: a PAC file or the provisioning, either
    let mut fast = Form::new(Eap::Fast);
    fast.identity = "ana".into();
    fast.password = "segredo".into();
    assert!(fast.acceptable(), "provisioning is on by default");
    fast.provisioning = Provisioning::Off;
    assert!(!fast.acceptable());
    fast.pac_file = "/certs/ana.pac".into();
    assert!(fast.acceptable());
    // what a method does not show is not judged
    let mut peap = filled(Eap::Peap);
    peap.client_cert = "relative".into();
    assert!(peap.acceptable());
    // the form never prints its secrets
    assert!(!format!("{:?}", filled(Eap::Peap)).contains("segredo"));
}

#[test]
fn each_method_makes_the_settings_networkmanager_asks_for_it() {
    let sent = |form: &Form| {
        let settings = form.settings();
        let security = settings["802-11-wireless-security"].clone();
        assert_eq!(text(&security, "key-mgmt").as_deref(), Some("wpa-eap"));
        assert_eq!(security.len(), 1, "no password of a personal network");
        assert_eq!(settings.len(), 2);
        settings["802-1x"].clone()
    };
    let eap = |dot1x: &std::collections::HashMap<String, glib::Variant>| dot1x["eap"].get::<Vec<String>>();

    // PEAP with MSCHAPv2 by default; the anonymous identity and the certificate only if given
    let peap = sent(&filled(Eap::Peap));
    assert_eq!(eap(&peap), Some(vec!["peap".to_owned()]));
    assert_eq!(text(&peap, "identity").as_deref(), Some("ana"));
    assert_eq!(text(&peap, "password").as_deref(), Some("segredo"));
    assert_eq!(text(&peap, "phase2-auth").as_deref(), Some("mschapv2"));
    assert_eq!(peap["password-flags"].get::<u32>(), Some(0));
    for absent in [
        "anonymous-identity",
        "ca-cert",
        "client-cert",
        "private-key",
        "phase2-autheap",
        "pac-file",
    ] {
        assert!(!peap.contains_key(absent), "{absent}");
    }
    let mut with_ca = filled(Eap::Peap);
    with_ca.anonymous_identity = "anonimo@empresa".into();
    with_ca.ca_cert = "/certs/ca.pem".into();
    with_ca.inner = 1;
    let peap = sent(&with_ca);
    assert_eq!(
        text(&peap, "anonymous-identity").as_deref(),
        Some("anonimo@empresa")
    );
    assert_eq!(text(&peap, "phase2-auth").as_deref(), Some("gtc"));
    // a path as the manual says: file://, UTF-8, ended by a NUL byte
    assert_eq!(
        peap["ca-cert"].get::<Vec<u8>>(),
        Some(b"file:///certs/ca.pem\0".to_vec())
    );

    // the server is always checked unless the user chose not to: by the network's own
    // certificate when given, by the system's trusted ones when not
    assert!(!peap.contains_key("system-ca-certs"), "a certificate of its own");
    for method in [Eap::Peap, Eap::Ttls, Eap::Tls, Eap::Fast] {
        let dot1x = sent(&filled(method));
        assert_eq!(dot1x["system-ca-certs"].get::<bool>(), Some(true), "{method:?}");
        let mut unchecked = filled(method);
        unchecked.unverified = true;
        assert!(
            !sent(&unchecked).contains_key("system-ca-certs"),
            "{method:?} unchecked"
        );
    }
    for method in [Eap::Leap, Eap::Pwd] {
        assert!(
            !filled(method).checks_server(),
            "{method:?} has no certificate to check"
        );
    }

    // TTLS: a plain inner method is phase2-auth, an EAP one is phase2-autheap, never both
    let mut ttls = filled(Eap::Ttls);
    let dot1x = sent(&ttls);
    assert_eq!(eap(&dot1x), Some(vec!["ttls".to_owned()]));
    assert_eq!(text(&dot1x, "phase2-auth").as_deref(), Some("mschapv2"));
    ttls.inner = 4;
    let dot1x = sent(&ttls);
    assert_eq!(text(&dot1x, "phase2-autheap").as_deref(), Some("mschapv2"));
    assert!(!dot1x.contains_key("phase2-auth"));

    // TLS: the user's certificate and key as paths, no password, no inner method
    let mut tls = filled(Eap::Tls);
    tls.private_key_password = "chave".into();
    let dot1x = sent(&tls);
    assert_eq!(eap(&dot1x), Some(vec!["tls".to_owned()]));
    assert_eq!(
        dot1x["client-cert"].get::<Vec<u8>>(),
        Some(b"file:///certs/ana.pem\0".to_vec())
    );
    assert_eq!(
        dot1x["private-key"].get::<Vec<u8>>(),
        Some(b"file:///certs/ana.key\0".to_vec())
    );
    assert_eq!(text(&dot1x, "private-key-password").as_deref(), Some("chave"));
    assert_eq!(dot1x["private-key-password-flags"].get::<u32>(), Some(0));
    for absent in [
        "password",
        "password-flags",
        "phase2-auth",
        "phase2-autheap",
        "ca-cert",
    ] {
        assert!(!dot1x.contains_key(absent), "{absent}");
    }
    // an unlocked key sends no password for it
    tls.private_key_password.clear();
    let dot1x = sent(&tls);
    assert!(!dot1x.contains_key("private-key-password") && !dot1x.contains_key("private-key-password-flags"));

    // LEAP and PWD: the login and nothing else
    for (form, key) in [(filled(Eap::Leap), "leap"), (filled(Eap::Pwd), "pwd")] {
        let dot1x = sent(&form);
        assert_eq!(eap(&dot1x), Some(vec![key.to_owned()]));
        let mut keys: Vec<&str> = dot1x.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["eap", "identity", "password", "password-flags"], "{key}");
    }

    // FAST: the PAC file as the string it is, and the provisioning
    let mut fast = filled(Eap::Fast);
    let dot1x = sent(&fast);
    assert_eq!(eap(&dot1x), Some(vec!["fast".to_owned()]));
    assert_eq!(text(&dot1x, "phase1-fast-provisioning").as_deref(), Some("1"));
    assert_eq!(text(&dot1x, "phase2-auth").as_deref(), Some("mschapv2"));
    assert!(!dot1x.contains_key("pac-file"));
    fast.pac_file = "/certs/ana.pac".into();
    fast.provisioning = Provisioning::Off;
    let dot1x = sent(&fast);
    assert_eq!(text(&dot1x, "pac-file").as_deref(), Some("/certs/ana.pac"));
    assert!(!dot1x.contains_key("phase1-fast-provisioning"));
    assert_eq!(Provisioning::ALL.map(Provisioning::key), ["0", "1", "2", "3"]);
}
