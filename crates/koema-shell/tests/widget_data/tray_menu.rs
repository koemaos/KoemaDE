//! A tray item's menu: a simulated source reports the item and its menu's layout, as the D-Bus
//! source would, and the model says what the menu shows and when it is open.

use koema_shell::tray::{
    Item, Tray,
    menu::{self, Entry, Layout, Toggle},
};

fn entry(id: i32, label: &str) -> Layout {
    Layout {
        id,
        label: label.into(),
        ..Layout::default()
    }
}

fn separator(id: i32) -> Layout {
    Layout {
        id,
        separator: true,
        ..Layout::default()
    }
}

fn shown(id: i32, label: &str) -> Entry {
    Entry {
        id,
        label: label.into(),
        enabled: true,
        toggle: Toggle::None,
        submenu: vec![],
    }
}

#[test]
fn a_menu_shows_its_entries_in_sections_where_the_separators_were() {
    let layout = [
        separator(1),
        entry(2, "_Abrir"),
        Layout {
            disabled: true,
            ..entry(3, "Sincronizando...")
        },
        separator(4),
        Layout {
            hidden: true,
            ..entry(5, "Depurar")
        },
        separator(6),
        Layout {
            toggle: Toggle::Check(true),
            ..entry(7, "Não perturbe")
        },
        Layout {
            toggle: Toggle::Radio(false),
            ..entry(8, "Online")
        },
        Layout {
            toggle: Toggle::Radio(true),
            ..entry(9, "Ausente")
        },
        Layout {
            children: vec![entry(11, "Loja"), separator(12), entry(13, "Biblioteca")],
            ..entry(10, "Ir para")
        },
        separator(14),
        Layout {
            hidden: true,
            ..entry(15, "Escondido")
        },
        separator(16),
        entry(17, "Sair"),
        separator(18),
    ];
    assert_eq!(
        menu::sections(&layout),
        vec![
            vec![
                shown(2, "_Abrir"),
                Entry {
                    enabled: false,
                    ..shown(3, "Sincronizando...")
                },
            ],
            vec![
                Entry {
                    toggle: Toggle::Check(true),
                    ..shown(7, "Não perturbe")
                },
                Entry {
                    toggle: Toggle::Radio(false),
                    ..shown(8, "Online")
                },
                Entry {
                    toggle: Toggle::Radio(true),
                    ..shown(9, "Ausente")
                },
                Entry {
                    submenu: vec![vec![shown(11, "Loja")], vec![shown(13, "Biblioteca")]],
                    ..shown(10, "Ir para")
                },
            ],
            vec![shown(17, "Sair")],
        ],
        "hidden entries left out, and no empty section from separators at the ends, in a row or \
         around hidden entries; the label keeps its mnemonic underscore"
    );
}

fn with_menu(path: &str) -> Item {
    Item {
        icon_name: "steam".into(),
        menu: path.into(),
        ..Item::default()
    }
}

const STEAM: &str = ":1.9/org/ayatana/NotificationItem/steam";
const CHAT: &str = "chat/StatusNotifierItem";

#[test]
fn a_menu_opens_empty_shows_what_its_app_answers_follows_changes_and_closes() {
    let mut tray = Tray::default();
    tray.update(STEAM, with_menu("/MenuBar"));
    tray.update(CHAT, with_menu(""));
    assert_eq!(tray.menu(), None, "no menu open at first");

    assert_eq!(tray.open_menu(CHAT), None, "an item without a menu opens none");
    assert_eq!(
        tray.open_menu("gone/StatusNotifierItem"),
        None,
        "nor does an item not there"
    );
    assert_eq!(tray.menu(), None);

    assert_eq!(
        tray.open_menu(STEAM),
        Some("/MenuBar".into()),
        "where to ask for it"
    );
    let open = tray.menu().expect("open");
    assert_eq!(
        (open.address.as_str(), open.sections.as_ref()),
        (STEAM, None),
        "until its app answers"
    );

    assert!(
        !tray.menu_changed(CHAT, &[entry(1, "Outro")]),
        "another item's menu is not the one open"
    );
    assert!(tray.menu_changed(STEAM, &[entry(1, "Loja"), entry(2, "Sair")]));
    assert_eq!(
        tray.menu().unwrap().sections,
        Some(vec![vec![shown(1, "Loja"), shown(2, "Sair")]])
    );
    assert!(
        !tray.menu_changed(STEAM, &[entry(1, "Loja"), entry(2, "Sair")]),
        "the same menu again changes nothing"
    );
    assert!(
        tray.menu_changed(STEAM, &[entry(2, "Sair")]),
        "the app changed it while open"
    );
    assert_eq!(tray.menu().unwrap().sections, Some(vec![vec![shown(2, "Sair")]]));

    assert!(!tray.close_menu(CHAT), "only the menu open closes");
    assert!(tray.close_menu(STEAM));
    assert_eq!(tray.menu(), None);
    assert!(!tray.close_menu(STEAM), "closed once");
    assert!(
        !tray.menu_changed(STEAM, &[entry(1, "Loja")]),
        "an answer after it closed opens nothing"
    );
    assert_eq!(tray.menu(), None);
}

#[test]
fn a_menu_closes_when_it_is_empty_or_its_item_goes() {
    let mut tray = Tray::default();
    tray.update(STEAM, with_menu("/MenuBar"));
    tray.open_menu(STEAM);
    assert!(tray.menu_changed(
        STEAM,
        &[Layout {
            hidden: true,
            ..entry(1, "Loja")
        }]
    ));
    assert_eq!(tray.menu(), None, "nothing to show: the menu closes");

    tray.open_menu(STEAM);
    tray.menu_changed(STEAM, &[entry(1, "Loja")]);
    tray.remove(STEAM);
    assert_eq!(tray.menu(), None, "the app quit");

    tray.update(STEAM, with_menu("/MenuBar"));
    tray.open_menu(STEAM);
    tray.clear();
    assert_eq!(tray.menu(), None, "the registry went");

    tray.update(STEAM, with_menu("/MenuBar"));
    tray.update(CHAT, with_menu("/Menu"));
    tray.open_menu(STEAM);
    tray.open_menu(CHAT);
    assert_eq!(tray.menu().unwrap().address, CHAT, "one menu open at a time");
    tray.remove(STEAM);
    assert!(tray.menu().is_some(), "another item going leaves it open");
}

#[test]
fn a_left_click_opens_the_menu_of_an_item_that_is_only_a_menu() {
    let only_a_menu = |path| Item {
        item_is_menu: true,
        ..with_menu(path)
    };
    let mut tray = Tray::default();
    tray.update("a/StatusNotifierItem", only_a_menu("/MenuBar"));
    tray.update("b/StatusNotifierItem", with_menu("/MenuBar"));
    tray.update("c/StatusNotifierItem", only_a_menu(""));
    tray.update("d/StatusNotifierItem", only_a_menu("/NO_DBUSMENU"));
    let opens: Vec<bool> = tray.shown().iter().map(|item| item.click_opens_menu).collect();
    assert_eq!(
        opens,
        [true, false, false, false],
        "without a menu to open, the click activates"
    );
    assert_eq!(
        tray.open_menu("d/StatusNotifierItem"),
        None,
        "the path Qt gives for no menu"
    );
}
