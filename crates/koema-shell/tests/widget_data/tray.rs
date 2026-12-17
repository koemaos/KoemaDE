//! The tray: a simulated source reports items arriving, changing and going, as the D-Bus source
//! would, and the model says what the tray shows, in order.

use koema_shell::tray::{Icon, Item, Pixmap, Tray};

fn named(name: &str) -> Icon {
    Icon::Named {
        name: name.into(),
        theme_path: String::new(),
    }
}

fn chat(icon: &str, tooltip: &str) -> Item {
    Item {
        title: "Bate-papo".into(),
        icon_name: icon.into(),
        tool_tip_title: tooltip.into(),
        ..Item::default()
    }
}

/// What the tray shows, as (address, icon, tooltip).
fn shown(tray: &Tray) -> Vec<(String, Icon, String)> {
    tray.shown()
        .into_iter()
        .map(|item| (item.address, item.icon, item.tooltip))
        .collect()
}

#[test]
fn items_show_with_their_icon_and_tooltip() {
    let mut tray = Tray::default();
    assert!(tray.shown().is_empty(), "no item, nothing shown");
    tray.update(":1.7/StatusNotifierItem", chat("chat", "Bate-papo: conectado"));
    tray.update(
        "org.kde.StatusNotifierItem-42-1/StatusNotifierItem",
        Item {
            icon_name: "audio-volume-high".into(),
            tool_tip_title: "Volume".into(),
            tool_tip_description: "Alto-falantes: 80%".into(),
            ..Item::default()
        },
    );
    assert_eq!(
        shown(&tray),
        [
            (
                ":1.7/StatusNotifierItem".into(),
                named("chat"),
                "Bate-papo: conectado".into()
            ),
            (
                "org.kde.StatusNotifierItem-42-1/StatusNotifierItem".into(),
                named("audio-volume-high"),
                "Volume\nAlto-falantes: 80%".into()
            ),
        ]
    );
}

#[test]
fn a_change_shows_in_place_and_an_item_that_goes_leaves_no_gap() {
    let mut tray = Tray::default();
    assert!(tray.update("a/StatusNotifierItem", chat("chat", "Bate-papo")));
    tray.update("b/StatusNotifierItem", chat("mail", "Correio"));
    tray.update("c/StatusNotifierItem", chat("music", "Música"));

    assert!(tray.update(
        "a/StatusNotifierItem",
        chat("chat-unread", "Bate-papo: 3 mensagens"),
    ));
    assert!(
        !tray.update(
            "a/StatusNotifierItem",
            chat("chat-unread", "Bate-papo: 3 mensagens"),
        ),
        "read again unchanged: nothing new to show, the buttons stay"
    );
    assert_eq!(
        shown(&tray)[0],
        (
            "a/StatusNotifierItem".into(),
            named("chat-unread"),
            "Bate-papo: 3 mensagens".into()
        ),
        "the new icon and text, still first, and once"
    );
    assert_eq!(tray.shown().len(), 3);

    tray.remove("b/StatusNotifierItem");
    tray.remove("not-there/StatusNotifierItem");
    let addresses: Vec<_> = tray.shown().into_iter().map(|item| item.address).collect();
    assert_eq!(addresses, ["a/StatusNotifierItem", "c/StatusNotifierItem"]);

    tray.clear();
    assert!(tray.shown().is_empty(), "the registry went: no item left");
}

#[test]
fn without_a_tooltip_the_title_is_the_text() {
    let mut tray = Tray::default();
    tray.update("a/StatusNotifierItem", chat("chat", ""));
    assert_eq!(tray.shown()[0].tooltip, "Bate-papo");
}

#[test]
fn the_icon_comes_from_the_theme_the_largest_valid_pixmap_or_a_generic_one() {
    let red = |size: i32| Pixmap {
        width: size,
        height: size,
        argb: [255, 255, 0, 0].repeat((size * size) as usize),
    };
    let icon_of = |item: Item| {
        let mut tray = Tray::default();
        tray.update("a/StatusNotifierItem", item);
        tray.shown().remove(0).icon
    };

    assert_eq!(
        icon_of(Item {
            icon_name: "steam".into(),
            icon_theme_path: "/opt/steam/icons".into(),
            icon_pixmap: vec![red(16)],
            ..Item::default()
        }),
        Icon::Named {
            name: "steam".into(),
            theme_path: "/opt/steam/icons".into()
        },
        "a name wins over pixels, and keeps the app's own icon folder"
    );
    assert_eq!(
        icon_of(Item {
            icon_pixmap: vec![red(16), red(32), red(22)],
            ..Item::default()
        }),
        Icon::Pixmap(red(32)),
        "the largest: GTK scales it down to the bar"
    );
    let wide = Pixmap {
        width: 4,
        height: 2,
        argb: vec![9; 4 * 2 * 4],
    };
    assert_eq!(
        icon_of(Item {
            icon_pixmap: vec![wide.clone()],
            ..Item::default()
        }),
        Icon::Pixmap(wide),
        "width and height each their own"
    );
    let short = Pixmap {
        width: 64,
        height: 64,
        argb: vec![0; 10],
    };
    let empty = Pixmap {
        width: 0,
        height: 0,
        argb: vec![],
    };
    assert_eq!(
        icon_of(Item {
            icon_pixmap: vec![red(16), short, empty],
            ..Item::default()
        }),
        Icon::Pixmap(red(16)),
        "pixels that do not fill their size are skipped"
    );
    assert_eq!(
        icon_of(Item {
            icon_pixmap: vec![Pixmap {
                width: -1,
                height: -4,
                argb: vec![0; 16],
            }],
            ..Item::default()
        }),
        named("application-x-executable"),
        "nothing usable: the generic icon, never an empty space"
    );
}

#[test]
fn an_icon_file_that_is_no_small_regular_file_is_not_read() {
    let dir = std::env::temp_dir().join(format!("koema-tray-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("icone.png");
    std::fs::write(&file, b"png").unwrap();
    let big = dir.join("grande.png");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(2 * 1024 * 1024)
        .unwrap();
    let fifo = dir.join("fila");
    let _ = std::process::Command::new("mkfifo").arg(&fifo).status();
    assert!(std::fs::metadata(&fifo).is_ok(), "mkfifo made the FIFO");

    let mut tray = Tray::default();
    let file = file.to_str().unwrap();
    for (address, path) in [
        ("a/A", file),
        ("b/B", "/dev/zero"),
        ("c/C", big.to_str().unwrap()),
    ] {
        tray.update(address, chat(path, "x"));
    }
    tray.update("d/D", chat(fifo.to_str().unwrap(), "x"));
    let icons: Vec<_> = shown(&tray).into_iter().map(|(_, icon, _)| icon).collect();
    let generic = named("application-x-executable");
    assert_eq!(icons, [named(file), generic.clone(), generic.clone(), generic]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_item_that_needs_attention_shows_its_attention_icon_until_it_no_longer_does() {
    let mut tray = Tray::default();
    let item = |status: &str| Item {
        status: status.into(),
        attention_icon_name: "chat-unread".into(),
        ..chat("chat", "Bate-papo")
    };
    tray.update(":1.7/StatusNotifierItem", item("Active"));
    assert_eq!(shown(&tray)[0].1, named("chat"));
    assert!(!tray.shown()[0].attention);
    assert!(tray.update(":1.7/StatusNotifierItem", item("NeedsAttention")));
    assert_eq!(shown(&tray)[0].1, named("chat-unread"));
    assert!(
        tray.shown()[0].attention,
        "the Tema marks it too, in the colour of a warning"
    );
    tray.update(":1.7/StatusNotifierItem", item("Active"));
    assert_eq!(shown(&tray)[0].1, named("chat"));
    assert!(!tray.shown()[0].attention);

    // without an attention icon, its own; a Passive item still shows
    let plain = Item {
        status: "NeedsAttention".into(),
        ..chat("chat", "Bate-papo")
    };
    tray.update(":1.7/StatusNotifierItem", plain);
    assert_eq!(shown(&tray)[0].1, named("chat"));
    tray.update(":1.7/StatusNotifierItem", item("Passive"));
    assert_eq!(shown(&tray).len(), 1);
}

/// An item of the app whose `Id` is `id`.
fn app(id: &str) -> Item {
    Item {
        id: id.into(),
        ..chat("chat", id)
    }
}

#[test]
fn the_items_are_in_the_order_of_their_apps_ids_whoever_registers_first() {
    let items = [
        ("org.kde.StatusNotifierItem-30-1/StatusNotifierItem", "telegram"),
        (":1.9/StatusNotifierItem", "Discord"),
        (":1.4/StatusNotifierItem", "steam"),
    ];
    let order_of = |items: &[(&str, &str)]| -> Vec<String> {
        let mut tray = Tray::default();
        for (address, id) in items {
            tray.update(address, app(id));
        }
        tray.shown().into_iter().map(|item| item.address).collect()
    };
    let expected = [
        ":1.9/StatusNotifierItem",
        ":1.4/StatusNotifierItem",
        "org.kde.StatusNotifierItem-30-1/StatusNotifierItem",
    ];
    // case does not count, and the order the apps arrive in does not either
    assert_eq!(order_of(&items), expected);
    let mut backwards = items;
    backwards.reverse();
    assert_eq!(order_of(&backwards), expected);
    let middle_first = [items[1], items[2], items[0]];
    assert_eq!(order_of(&middle_first), expected);
}

#[test]
fn items_of_one_app_keep_to_their_addresses_and_a_change_of_title_moves_none() {
    let mut tray = Tray::default();
    tray.update("b/StatusNotifierItem", app("nextcloud"));
    tray.update("a/StatusNotifierItem", app("nextcloud"));
    tray.update("c/StatusNotifierItem", app("dropbox"));
    let order = |tray: &Tray| -> Vec<String> { tray.shown().into_iter().map(|item| item.address).collect() };
    let wanted = [
        "c/StatusNotifierItem",
        "a/StatusNotifierItem",
        "b/StatusNotifierItem",
    ];
    assert_eq!(order(&tray), wanted);
    // a title that changes with the app's state: the order is by the id
    tray.update(
        "c/StatusNotifierItem",
        Item {
            title: "Zzz: sincronizando".into(),
            ..app("dropbox")
        },
    );
    assert_eq!(order(&tray), wanted);
}
