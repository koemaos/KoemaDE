//! The tray's D-Bus source, against fake apps on a private D-Bus bus that each test starts and
//! stops (`private_bus`). Every party connects to that bus's address; nothing here reads
//! `DBUS_SESSION_BUS_ADDRESS`, so the session bus of whoever runs the tests is never touched.
//!
//! Each "shell", fake app and fake watcher has its own connection: an app that crashes or a
//! shell that restarts is that connection closing.

mod private_bus;
#[allow(dead_code)] // on_its_own_thread is for the tests with Koema Comp
mod private_tray;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use glib::{Variant, variant::ToVariant};
use koema_shell::tray::{
    Icon, Pixmap,
    dbus::Source,
    menu::{Entry, Toggle},
};
use private_bus::{Bus, owner};
use private_tray::*;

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

/// The well-known names `connection` owns.
fn names_of(probe: &gio::DBusConnection, connection: &gio::DBusConnection) -> Vec<String> {
    let unique = connection.unique_name().unwrap().to_string();
    let (names,) = call(probe, "ListNames", ().to_variant())
        .get::<(Vec<String>,)>()
        .unwrap();
    let mut owned: Vec<String> = names
        .into_iter()
        .filter(|name| !name.starts_with(':') && owner(probe, name).as_deref() == Some(unique.as_str()))
        .collect();
    owned.sort();
    owned
}

const WATCHER_XML: &str = r#"<node><interface name="org.kde.StatusNotifierWatcher">
  <method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
  <method name="RegisterStatusNotifierHost"><arg type="s" direction="in"/></method>
  <property name="RegisteredStatusNotifierItems" type="as" access="read"/>
  <property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
  <property name="ProtocolVersion" type="i" access="read"/>
  <signal name="StatusNotifierItemRegistered"><arg type="s"/></signal>
  <signal name="StatusNotifierItemUnregistered"><arg type="s"/></signal>
</interface></node>"#;

/// Another desktop's watcher, as Plasma's in window mode, but lazier: it never says an item went,
/// so the shell has to see that by itself.
struct ForeignWatcher {
    connection: gio::DBusConnection,
    items: Rc<RefCell<Vec<String>>>,
    hosts: Rc<RefCell<Vec<String>>>,
}

impl ForeignWatcher {
    fn start(bus: &Bus) -> Self {
        let connection = bus.connect();
        let items = Rc::new(RefCell::new(Vec::<String>::new()));
        let hosts = Rc::new(RefCell::new(Vec::new()));
        connection
            .register_object(WATCHER_PATH, &node(WATCHER_XML, WATCHER))
            .method_call({
                let (items, hosts) = (items.clone(), hosts.clone());
                move |connection, sender, _, _, method, args, invocation| {
                    let (service,) = args.get::<(String,)>().unwrap();
                    if method == "RegisterStatusNotifierHost" {
                        hosts.borrow_mut().push(service);
                    } else {
                        // as Plasma's: the name and the default path, or the caller and a path
                        let item = match service.starts_with('/') {
                            true => format!("{}{service}", sender.unwrap()),
                            false => format!("{service}/StatusNotifierItem"),
                        };
                        items.borrow_mut().push(item.clone());
                        connection
                            .emit_signal(
                                None,
                                WATCHER_PATH,
                                WATCHER,
                                "StatusNotifierItemRegistered",
                                Some(&(item,).to_variant()),
                            )
                            .unwrap();
                    }
                    invocation.return_value(None);
                }
            })
            .property({
                let items = items.clone();
                move |_, _, _, _, property| match property {
                    "RegisteredStatusNotifierItems" => items.borrow().to_variant(),
                    "IsStatusNotifierHostRegistered" => true.to_variant(),
                    "ProtocolVersion" => 0.to_variant(),
                    _ => unreachable!(),
                }
            })
            .build()
            .unwrap();
        own(&connection, WATCHER);
        Self {
            connection,
            items,
            hosts,
        }
    }
}

fn shown(source: &Source) -> Vec<(String, Icon, String)> {
    source
        .shown()
        .into_iter()
        .map(|item| (item.address, item.icon, item.tooltip))
        .collect()
}

fn named(name: &str) -> Icon {
    Icon::Named {
        name: name.into(),
        theme_path: String::new(),
    }
}

#[test]
fn as_the_watcher_the_shell_shows_an_item_follows_its_changes_and_drops_it_when_its_app_quits() {
    in_own_context(|context| {
        let bus = Bus::start("watcher");
        let probe = bus.connect();
        let shell = bus.connect();
        let source = Source::start(&shell, |_| {});
        until(context, "the shell is the watcher", || {
            owner(&probe, WATCHER) == shell.unique_name().map(Into::into)
        });

        let app = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        until(context, "the item shows", || {
            shown(&source) == [(app.address.clone(), named("chat"), "Bate-papo".into())]
        });

        app.set_icon("chat-unread");
        until(context, "the new icon shows", || {
            shown(&source)[0].1 == named("chat-unread")
        });
        app.set_tooltip("Bate-papo: 3 mensagens");
        until(context, "the new tooltip shows", || {
            shown(&source)[0].2 == "Bate-papo: 3 mensagens"
        });
        app.set_status("NeedsAttention");
        until(context, "the attention icon shows", || {
            shown(&source)[0].1 == named("chat-alert")
        });
        app.set_status("Active");
        until(context, "its own icon shows again", || {
            shown(&source)[0].1 == named("chat-unread")
        });

        app.quit();
        until(context, "the item goes", || source.shown().is_empty());
        // asynchronous: the watcher answers on this thread's main context
        let reply = probe.call_future(
            Some(WATCHER),
            WATCHER_PATH,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(WATCHER, "RegisteredStatusNotifierItems").to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            1000,
        );
        let registered = Rc::new(RefCell::new(None));
        glib::spawn_future_local({
            let registered = registered.clone();
            async move { *registered.borrow_mut() = Some(reply.await.unwrap()) }
        });
        until(context, "the watcher answers", || registered.borrow().is_some());
        assert_eq!(
            registered
                .take()
                .unwrap()
                .get::<(Variant,)>()
                .unwrap()
                .0
                .get::<Vec<String>>(),
            Some(vec![]),
            "the watcher forgot it too"
        );
    });
}

#[test]
fn many_changes_in_a_row_are_read_once_more_not_once_each() {
    in_own_context(|context| {
        let bus = Bus::start("burst");
        let shell = bus.connect();
        let source = Source::start(&shell, |_| {});
        let app = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        until(context, "the item shows", || source.shown().len() == 1);
        assert_eq!(app.reads.get(), 1);

        for n in 0..20 {
            app.set_icon(&format!("chat-{n}"));
        }
        until(context, "the last icon shows and is read again", || {
            shown(&source)[0].1 == named("chat-19") && app.reads.get() >= 3
        });
        // one read while the signals came, one more for those that came during it
        let end = Instant::now() + Duration::from_millis(200);
        until(context, "any other read", || Instant::now() >= end);
        assert_eq!(app.reads.get(), 3);
    });
}

#[test]
fn a_registration_that_is_no_address_is_refused_and_the_tray_goes_on() {
    in_own_context(|context| {
        let bus = Bus::start("nonsense");
        let shell = bus.connect();
        let source = Source::start(&shell, |_| {});
        let probe = bus.connect();
        until(context, "the shell is the watcher", || {
            owner(&probe, WATCHER) == shell.unique_name().map(Into::into)
        });

        let faulty = bus.connect();
        let answers = Rc::new(Cell::new(0));
        // the last one is a name nobody owns: kept, it would never go
        for service in [
            "nonsense",
            "",
            "a.b/not a path",
            "/not a path",
            "org.koema.NinguemTem",
        ] {
            let reply = faulty.call_future(
                Some(WATCHER),
                WATCHER_PATH,
                WATCHER,
                "RegisterStatusNotifierItem",
                Some(&(service,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                1000,
            );
            let answers = answers.clone();
            glib::spawn_future_local(async move {
                assert!(reply.await.is_err(), "refused");
                answers.set(answers.get() + 1);
            });
        }
        until(context, "every faulty registration answered", || {
            answers.get() == 5
        });

        let app = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        until(context, "a good item still shows, alone", || {
            shown(&source) == [(app.address.clone(), named("chat"), "Bate-papo".into())]
        });
    });
}

#[test]
fn an_item_that_answers_with_the_wrong_types_is_left_out() {
    in_own_context(|context| {
        let bus = Bus::start("wrong-types");
        let shell = bus.connect();
        let source = Source::start(&shell, |_| {});
        let probe = bus.connect();
        until(context, "the shell is the watcher", || {
            owner(&probe, WATCHER) == shell.unique_name().map(Into::into)
        });

        // its properties come back as a string instead of a dictionary
        let faulty = bus.connect();
        let properties = r#"<node><interface name="org.freedesktop.DBus.Properties">
          <method name="GetAll">
            <arg type="s" direction="in"/><arg type="s" direction="out"/>
          </method>
        </interface></node>"#;
        let asked = Rc::new(Cell::new(false));
        faulty
            .register_object(
                "/StatusNotifierItem",
                &node(properties, "org.freedesktop.DBus.Properties"),
            )
            .method_call({
                let asked = asked.clone();
                move |connection, _, _, _, _, _, invocation| {
                    asked.set(true);
                    // by hand: gio would not let its own reply carry the wrong type
                    let reply = invocation.message().new_method_reply();
                    reply.set_body(&("nonsense",).to_variant());
                    connection
                        .send_message(&reply, gio::DBusSendMessageFlags::NONE)
                        .unwrap();
                }
            })
            .build()
            .unwrap();
        let reply = faulty.call_future(
            Some(WATCHER),
            WATCHER_PATH,
            WATCHER,
            "RegisterStatusNotifierItem",
            Some(&("/StatusNotifierItem",).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            1000,
        );
        glib::spawn_future_local(async move { reply.await.unwrap() });
        until(context, "the shell read it", || asked.get());

        let app = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        until(context, "a good item still shows, alone", || {
            shown(&source) == [(app.address.clone(), named("chat"), "Bate-papo".into())]
        });
    });
}

#[test]
fn a_click_reaches_an_item_on_its_own_path_and_pixels_show_as_sent() {
    in_own_context(|context| {
        let bus = Bus::start("click");
        let shell = bus.connect();
        let source = Source::start(&shell, |_| {});
        let pixmap = Pixmap {
            width: 2,
            height: 1,
            argb: vec![255, 200, 0, 0, 128, 0, 0, 255],
        };
        let app = FakeApp::start(
            bus.connect(),
            Registration::ByPath,
            "/org/ayatana/NotificationItem/chat",
            Some(pixmap.clone()),
        );
        until(context, "the item shows", || source.shown().len() == 1);
        assert_eq!(source.shown()[0].address, app.address);

        app.set_icon("");
        until(context, "the pixels show", || {
            source.shown()[0].icon == Icon::Pixmap(pixmap.clone())
        });

        source.activate(&app.address, || panic!("the app has the action"));
        until(context, "the app is activated", || app.activations.get() == 1);

        // an item with no such action (Steam's): the caller is told, to open the menu instead
        let refused = Rc::new(Cell::new(false));
        let told = refused.clone();
        source.activate(
            &format!("{}/no/such/item", app.address.split('/').next().unwrap()),
            move || told.set(true),
        );
        until(context, "the refusal is told", || refused.get());
    });
}

#[test]
fn an_existing_watcher_is_used_and_kept_and_when_it_goes_the_shell_takes_its_place() {
    in_own_context(|context| {
        let bus = Bus::start("existing");
        let probe = bus.connect();
        let old_program = bus.connect();
        own(&old_program, "org.koema.Shell");
        own(&old_program, "org.kde.StatusNotifierHost-1-koema");
        let watcher = ForeignWatcher::start(&bus);
        let first = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        until(context, "the app is registered", || {
            watcher.items.borrow().len() == 1
        });

        let shell = bus.connect();
        let source = Source::start(&shell, |_| {});
        until(context, "the item already there shows", || {
            shown(&source) == [(first.address.clone(), named("chat"), "Bate-papo".into())]
        });
        until(context, "the shell registered as a host", || {
            watcher.hosts.borrow().len() == 1
        });
        let host = watcher.hosts.borrow()[0].clone();
        assert!(host.starts_with("org.kde.StatusNotifierHost-"), "{host}");
        assert_eq!(
            owner(&probe, WATCHER),
            watcher.connection.unique_name().map(Into::into),
            "the watcher stays the other's"
        );
        assert_eq!(names_of(&probe, &shell), std::slice::from_ref(&host));
        assert_eq!(
            names_of(&probe, &old_program),
            ["org.kde.StatusNotifierHost-1-koema", "org.koema.Shell"],
            "the old program keeps its names"
        );

        first.quit();
        until(context, "the item goes, without the watcher saying", || {
            source.shown().is_empty()
        });

        let second = FakeApp::start(bus.connect(), Registration::ByPath, "/StatusNotifierItem", None);
        until(context, "a new item shows", || source.shown().len() == 1);

        watcher.connection.close_sync(None::<&gio::Cancellable>).unwrap();
        until(context, "the shell is the watcher", || {
            owner(&probe, WATCHER) == shell.unique_name().map(Into::into)
        });
        until(context, "the item registered again shows", || {
            shown(&source) == [(second.address.clone(), named("chat"), "Bate-papo".into())]
        });
        assert_eq!(names_of(&probe, &shell), [host, WATCHER.to_owned()]);
    });
}

#[test]
fn two_shells_show_the_same_items_and_after_a_restart_the_items_come_back() {
    in_own_context(|context| {
        let bus = Bus::start("restart");
        let probe = bus.connect();
        let first_shell = bus.connect();
        let first = Source::start(&first_shell, |_| {});
        let app = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        until(context, "the first shell shows it", || first.shown().len() == 1);

        let second_shell = bus.connect();
        let second = Source::start(&second_shell, |_| {});
        until(context, "the second shell shows it", || second.shown().len() == 1);

        first_shell.close_sync(None::<&gio::Cancellable>).unwrap();
        until(context, "the second shell is the watcher", || {
            owner(&probe, WATCHER) == second_shell.unique_name().map(Into::into)
        });
        until(context, "the second shell still shows it", || {
            shown(&second) == [(app.address.clone(), named("chat"), "Bate-papo".into())]
        });

        second_shell.close_sync(None::<&gio::Cancellable>).unwrap();
        until(context, "no watcher", || owner(&probe, WATCHER).is_none());
        let restarted_shell = bus.connect();
        let restarted = Source::start(&restarted_shell, |_| {});
        until(
            context,
            "the restarted shell shows it, the app not restarted",
            || shown(&restarted) == [(app.address.clone(), named("chat"), "Bate-papo".into())],
        );
    });
}

fn label(text: &str) -> (&'static str, Variant) {
    ("label", text.to_variant())
}

/// A menu like Steam's: every kind of entry, and one property of the wrong type.
fn steam_menu() -> Vec<Variant> {
    vec![
        menu_entry(1, &[label("_Biblioteca")], &[]),
        menu_entry(2, &[("type", "separator".to_variant())], &[]),
        menu_entry(3, &[label("Loja"), ("enabled", false.to_variant())], &[]),
        menu_entry(4, &[label("Oculto"), ("visible", false.to_variant())], &[]),
        menu_entry(
            5,
            &[
                label("Big Picture"),
                ("toggle-type", "checkmark".to_variant()),
                ("toggle-state", 1i32.to_variant()),
            ],
            &[],
        ),
        menu_entry(
            6,
            &[label("Amigos"), ("children-display", "submenu".to_variant())],
            &[
                menu_entry(
                    7,
                    &[
                        label("Online"),
                        ("toggle-type", "radio".to_variant()),
                        ("toggle-state", 1i32.to_variant()),
                    ],
                    &[],
                ),
                menu_entry(
                    8,
                    &[
                        label("Ausente"),
                        ("toggle-type", "radio".to_variant()),
                        ("toggle-state", 0i32.to_variant()),
                    ],
                    &[],
                ),
            ],
        ),
        menu_entry(9, &[label("Sair"), ("enabled", "sim".to_variant())], &[]),
    ]
}

fn entry(id: i32, label: &str) -> Entry {
    Entry {
        id,
        label: label.into(),
        enabled: true,
        toggle: Toggle::None,
        submenu: vec![],
    }
}

/// What the open menu shows, once its app answered.
fn menu_shown(source: &Source) -> Option<Vec<Vec<Entry>>> {
    source.menu().and_then(|menu| menu.sections)
}

#[test]
fn the_menu_opens_with_what_the_app_sends_and_a_choice_reaches_the_app() {
    in_own_context(|context| {
        let bus = Bus::start("menu");
        let shell = bus.connect();
        let changes = Rc::new(Cell::new(0));
        let source = Source::start(&shell, {
            let changes = changes.clone();
            move |_| changes.set(changes.get() + 1)
        });
        let app = FakeApp::start(
            bus.connect(),
            Registration::ByPath,
            "/org/ayatana/NotificationItem/steam",
            None,
        );
        app.item_is_menu.set(true);
        let menu = FakeMenu::start(&app, &steam_menu());
        until(context, "the item shows", || source.shown().len() == 1);
        assert!(
            source.shown()[0].click_opens_menu,
            "Steam has only a menu: a left click opens it"
        );

        let before = changes.get();
        source.open_menu(&app.address);
        assert_eq!(source.menu().map(|menu| menu.address), Some(app.address.clone()));
        assert_eq!(changes.get(), before, "the caller's own call is not news to it");
        until(context, "the menu shows", || menu_shown(&source).is_some());
        assert!(changes.get() > before, "the app's answer is");
        assert_eq!(
            menu.about_to_show.get(),
            1,
            "the app was told, to fill it if it waits for that"
        );
        assert_eq!(
            menu_shown(&source).unwrap(),
            vec![
                vec![entry(1, "_Biblioteca")],
                vec![
                    Entry {
                        enabled: false,
                        ..entry(3, "Loja")
                    },
                    Entry {
                        toggle: Toggle::Check(true),
                        ..entry(5, "Big Picture")
                    },
                    Entry {
                        submenu: vec![vec![
                            Entry {
                                toggle: Toggle::Radio(true),
                                ..entry(7, "Online")
                            },
                            Entry {
                                toggle: Toggle::Radio(false),
                                ..entry(8, "Ausente")
                            },
                        ]],
                        ..entry(6, "Amigos")
                    },
                    entry(9, "Sair"),
                ],
            ],
            "a property of the wrong type keeps its default"
        );

        source.choose(&app.address, 9);
        assert_eq!(source.menu(), None, "a choice closes the menu");
        until(context, "the app hears of it", || {
            menu.events.borrow().as_slice() == [(9, "clicked".to_owned())]
        });
    });
}

/// The shell and one app with a menu, on a fresh bus, the item shown.
fn with_menu_app(
    context: &glib::MainContext,
    name: &str,
    entries: &[Variant],
) -> (Bus, Source, FakeApp, FakeMenu) {
    let bus = Bus::start(name);
    let source = Source::start(&bus.connect(), |_| {});
    let app = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
    let menu = FakeMenu::start(&app, entries);
    until(context, "the item shows", || source.shown().len() == 1);
    (bus, source, app, menu)
}

#[test]
fn a_menu_the_app_changes_while_open_shows_the_change_and_closes_when_the_app_quits() {
    in_own_context(|context| {
        let (_bus, source, app, menu) = with_menu_app(
            context,
            "menu-changes",
            &[menu_entry(1, &[label("Conectar")], &[])],
        );
        source.open_menu(&app.address);
        until(context, "the menu shows", || {
            menu_shown(&source) == Some(vec![vec![entry(1, "Conectar")]])
        });

        menu.set(&[menu_entry(2, &[label("Desconectar")], &[])]);
        until(context, "the new layout shows", || {
            menu_shown(&source) == Some(vec![vec![entry(2, "Desconectar")]])
        });

        // only some properties changed: the app says which, the shell reads the menu again
        *menu.root.borrow_mut() = menu_entry(
            0,
            &[],
            &[menu_entry(
                2,
                &[label("Desconectar"), ("enabled", false.to_variant())],
                &[],
            )],
        );
        let disabled: HashMap<String, Variant> = [("enabled".to_owned(), false.to_variant())].into();
        menu.emit(
            "ItemsPropertiesUpdated",
            (vec![(2i32, disabled)], Vec::<(i32, Vec<String>)>::new()).to_variant(),
        );
        until(context, "the changed property shows", || {
            menu_shown(&source)
                == Some(vec![vec![Entry {
                    enabled: false,
                    ..entry(2, "Desconectar")
                }]])
        });

        menu.set(&[]);
        until(context, "a menu left empty closes", || source.menu().is_none());

        menu.set(&[menu_entry(1, &[label("Conectar")], &[])]);
        source.open_menu(&app.address);
        until(context, "it opens again", || menu_shown(&source).is_some());
        app.quit();
        until(context, "the app quit: its menu closes", || {
            source.menu().is_none()
        });
    });
}

#[test]
fn an_app_that_does_not_answer_for_its_menu_holds_up_nothing() {
    in_own_context(|context| {
        let (bus, source, hung, menu) =
            with_menu_app(context, "menu-hung", &[menu_entry(1, &[label("Abrir")], &[])]);
        *menu.held.borrow_mut() = Some(vec![]);
        source.open_menu(&hung.address);
        until(context, "the app got the call", || {
            menu.held.borrow().as_ref().is_some_and(|held| held.len() == 1)
        });

        let other = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        let other_menu = FakeMenu::start(&other, &[menu_entry(1, &[label("Sair")], &[])]);
        until(context, "the bar goes on: another item shows", || {
            source.shown().len() == 2
        });
        other.set_icon("chat-unread");
        until(context, "and changes", || {
            source.shown()[1].icon == named("chat-unread")
        });
        let started = Instant::now();
        until(context, "the menu closes when the app is too late", || {
            source.menu().is_none()
        });
        assert!(started.elapsed() < Duration::from_secs(3), "in about 2 s");

        source.open_menu(&other.address);
        until(context, "another item's menu opens", || {
            menu_shown(&source) == Some(vec![vec![entry(1, "Sair")]])
        });
        drop(other_menu);
    });
}

#[test]
fn a_menu_that_is_no_menu_closes() {
    in_own_context(|context| {
        let (_bus, source, app, menu) =
            with_menu_app(context, "menu-nonsense", &[menu_entry(1, &[label("Abrir")], &[])]);
        // the root is a string, not an entry
        *menu.root.borrow_mut() = "nonsense".to_variant();
        source.open_menu(&app.address);
        assert!(source.menu().is_some(), "open until the app answers");
        until(context, "it closes", || source.menu().is_none());

        // a child that is no entry is left out, and the rest shows
        *menu.root.borrow_mut() = (
            0i32,
            HashMap::<String, Variant>::new(),
            vec!["nonsense".to_variant(), menu_entry(2, &[label("Sair")], &[])],
        )
            .to_variant();
        source.open_menu(&app.address);
        until(context, "the good entry shows", || {
            menu_shown(&source) == Some(vec![vec![entry(2, "Sair")]])
        });
    });
}

#[test]
fn the_shell_orders_the_items_by_the_id_their_apps_give_not_by_who_registers_first() {
    in_own_context(|context| {
        let bus = Bus::start("ordem");
        let probe = bus.connect();
        let shell = bus.connect();
        let source = Source::start(&shell, |_| {});
        until(context, "the shell is the watcher", || {
            owner(&probe, WATCHER) == shell.unique_name().map(Into::into)
        });
        let zeta = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        *zeta.id.borrow_mut() = "zeta".into();
        until(context, "the first item shows", || source.shown().len() == 1);
        let alfa = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        *alfa.id.borrow_mut() = "Alfa".into();
        until(context, "both items show", || source.shown().len() == 2);
        let addresses: Vec<_> = source.shown().into_iter().map(|item| item.address).collect();
        assert_eq!(
            addresses,
            [alfa.address.clone(), zeta.address.clone()],
            "the one that registered last is first: its id comes first"
        );
        // and a third, between them
        let meio = FakeApp::start(bus.connect(), Registration::ByName, "/StatusNotifierItem", None);
        *meio.id.borrow_mut() = "meio".into();
        until(context, "the three items show", || source.shown().len() == 3);
        let addresses: Vec<_> = source.shown().into_iter().map(|item| item.address).collect();
        assert_eq!(
            addresses,
            [alfa.address.clone(), meio.address.clone(), zeta.address.clone()]
        );
    });
}
