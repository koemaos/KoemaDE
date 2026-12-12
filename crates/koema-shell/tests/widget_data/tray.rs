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
fn items_show_in_the_order_they_arrive_with_their_icon_and_tooltip() {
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
    assert!(tray.update(":1.7/StatusNotifierItem", item("NeedsAttention")));
    assert_eq!(shown(&tray)[0].1, named("chat-unread"));
    tray.update(":1.7/StatusNotifierItem", item("Active"));
    assert_eq!(shown(&tray)[0].1, named("chat"));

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
