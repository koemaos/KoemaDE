//! The notification service against real clients, each on a private bus that the test starts
//! and stops (`private_bus`). Nothing here reads `DBUS_SESSION_BUS_ADDRESS`: the session bus of
//! whoever runs the tests, where another program may answer for the notifications, is never
//! touched.

mod private_bus;

use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use glib::{Variant, variant::ToVariant};
use koema_shell::notifications::{
    Image, Timeout, Urgency,
    dbus::{CAPABILITIES, NAME, Owner, PATH, Service},
};
use private_bus::Bus;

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

/// Runs the main context for a while, for what must not happen.
fn a_while(context: &glib::MainContext) {
    let end = Instant::now() + Duration::from_millis(150);
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Calls `method` of `interface` on whoever has `bus`, from `client`, and waits for the answer:
/// the service is on this same thread, so a blocking call would never get one.
fn call_on(
    context: &glib::MainContext,
    client: &gio::DBusConnection,
    (bus, path, interface): (&str, &str, &str),
    method: &str,
    args: Option<Variant>,
) -> Result<Variant, glib::Error> {
    let reply = client.call_future(
        Some(bus),
        path,
        interface,
        method,
        args.as_ref(),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        2000,
    );
    let got = Rc::new(RefCell::new(None));
    let put = got.clone();
    glib::spawn_future_local(async move {
        *put.borrow_mut() = Some(reply.await);
    });
    until(context, method, || got.borrow().is_some());
    got.take().unwrap()
}

/// Calls the notification service.
fn call(
    context: &glib::MainContext,
    client: &gio::DBusConnection,
    method: &str,
    args: Option<Variant>,
) -> Result<Variant, glib::Error> {
    call_on(context, client, (NAME, PATH, NAME), method, args)
}

/// Asks the bus for `NAME` as a program that neither replaces nor leaves the queue; the reply
/// is 1 for the owner, 2 for a place in the queue.
fn request_name(context: &glib::MainContext, connection: &gio::DBusConnection, flags: u32) -> u32 {
    let bus = (
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    );
    let reply = call_on(
        context,
        connection,
        bus,
        "RequestName",
        Some((NAME, flags).to_variant()),
    );
    reply.unwrap().get::<(u32,)>().unwrap().0
}

fn release_name(context: &glib::MainContext, connection: &gio::DBusConnection) {
    let bus = (
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    );
    call_on(
        context,
        connection,
        bus,
        "ReleaseName",
        Some((NAME,).to_variant()),
    )
    .unwrap();
}

type Hints = HashMap<&'static str, Variant>;

/// A `Notify` from `client`; its id, or the error.
fn notify(
    context: &glib::MainContext,
    client: &gio::DBusConnection,
    (replaces, icon, summary, body): (u32, &str, &str, &str),
    actions: &[&str],
    hints: Hints,
    timeout: i32,
) -> u32 {
    let args = (
        "um aplicativo",
        replaces,
        icon,
        summary,
        body,
        actions.to_vec(),
        hints,
        timeout,
    );
    let reply = call(context, client, "Notify", Some(args.to_variant())).unwrap();
    reply.get::<(u32,)>().unwrap().0
}

type Heard = Rc<RefCell<Vec<(u32, u32)>>>;

/// The `NotificationClosed` signals `client` hears from now on, as (id, reason).
fn closed_heard(client: &gio::DBusConnection) -> (Heard, gio::SignalSubscription) {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let put = heard.clone();
    let subscription = client.subscribe_to_signal(
        None,
        Some(NAME),
        Some("NotificationClosed"),
        Some(PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| put.borrow_mut().extend(signal.parameters.get::<(u32, u32)>()),
    );
    (heard, subscription)
}

/// The service on `bus`, once the name is its own.
fn started(context: &glib::MainContext, bus: &Bus) -> Service {
    let service = Service::start(&bus.connect(), |_| {}).expect("the service starts");
    until(context, "the Koema Shell owns the name", || {
        service.owner() == Owner::Ours
    });
    service
}

/// A program that answers `GetServerInformation` as `name`, on its own connection.
fn other_program(bus: &Bus, name: &'static str) -> (gio::DBusConnection, gio::RegistrationId) {
    let connection = bus.connect();
    let info = gio::DBusNodeInfo::for_xml(
        r#"<node><interface name="org.freedesktop.Notifications">
            <method name="GetServerInformation">
              <arg type="s" direction="out"/><arg type="s" direction="out"/>
              <arg type="s" direction="out"/><arg type="s" direction="out"/>
            </method></interface></node>"#,
    )
    .unwrap()
    .lookup_interface(NAME)
    .unwrap();
    let registration = connection
        .register_object(PATH, &info)
        .method_call(move |_, _, _, _, _, _, invocation| {
            invocation.return_value(Some(&(name, "alguém", "1", "1.2").to_variant()));
        })
        .build()
        .unwrap();
    (connection, registration)
}

#[test]
fn the_koema_shell_says_what_it_is_and_exactly_what_it_does() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-information");
        let _service = started(context, &bus);
        let client = bus.connect();

        let (mut capabilities,) = call(context, &client, "GetCapabilities", None)
            .unwrap()
            .get::<(Vec<String>,)>()
            .unwrap();
        capabilities.sort();
        assert_eq!(
            capabilities,
            ["actions", "body", "body-markup", "icon-static", "persistence"]
        );
        assert_eq!(capabilities, CAPABILITIES);

        let information = call(context, &client, "GetServerInformation", None).unwrap();
        let (name, vendor, version, spec) = information.get::<(String, String, String, String)>().unwrap();
        assert_eq!(
            (name.as_str(), vendor.as_str(), spec.as_str()),
            ("Koema Shell", "KoemaOS", "1.3")
        );
        assert!(!version.is_empty());
    });
}

#[test]
fn a_notification_is_kept_replaced_and_closed_and_its_app_is_told_once() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-life");
        let changes = Rc::new(RefCell::new(0));
        let counted = changes.clone();
        let service = Service::start(&bus.connect(), move |_| *counted.borrow_mut() += 1).unwrap();
        until(context, "the Koema Shell owns the name", || {
            service.owner() == Owner::Ours
        });
        let client = bus.connect();
        let other = bus.connect();
        let (heard, _kept) = closed_heard(&client);
        let (others, _kept) = closed_heard(&other);

        let before = *changes.borrow();
        let hints: Hints = [
            ("urgency", 2u8.to_variant()),
            ("resident", true.to_variant()),
            ("desktop-entry", "org.exemplo.App".to_variant()),
            ("category", "im.received".to_variant()),
            ("image-path", "file:///tmp/a%20foto.png".to_variant()),
            ("x-some-vendor-hint", 7i32.to_variant()),
        ]
        .into();
        let actions = ["default", "Abrir", "reply", "Responder", "sem rótulo"];
        let id = notify(
            context,
            &client,
            (0, "mail-unread", "Olá", "<b>oi</b> <a href='x'>ali</a>"),
            &actions,
            hints,
            0,
        );
        assert!(id != 0);
        assert!(
            *changes.borrow() > before,
            "whoever shows the Notificações is told"
        );
        let kept = service.history();
        assert_eq!(kept.len(), 1);
        let n = &kept[0];
        assert_eq!(
            (n.id, n.app_name.as_str(), n.summary.as_str()),
            (id, "um aplicativo", "Olá")
        );
        assert_eq!(n.sender, client.unique_name().unwrap());
        assert_eq!(n.body, "<b>oi</b> ali");
        assert_eq!((n.urgency, n.timeout), (Urgency::Critical, Timeout::Never));
        assert!(n.resident && !n.transient);
        assert_eq!(n.desktop_entry.as_deref(), Some("org.exemplo.App"));
        assert_eq!(n.category.as_deref(), Some("im.received"));
        assert_eq!(
            n.image,
            Some(Image::File(PathBuf::from("/tmp/a foto.png"))),
            "over the app's icon"
        );
        let keys: Vec<_> = n
            .actions
            .iter()
            .map(|a| (a.key.as_str(), a.label.as_str()))
            .collect();
        assert_eq!(keys, [("default", "Abrir"), ("reply", "Responder")]);

        // replaced in place, with the same id; an id that names none makes a new one
        let again = notify(
            context,
            &client,
            (id, "", "Olá de novo", ""),
            &[],
            Hints::new(),
            3000,
        );
        assert_eq!(again, id);
        let new = notify(context, &client, (4242, "", "outra", ""), &[], Hints::new(), -1);
        assert!(new != 4242 && new != id && new != 0);
        let kept = service.history();
        let summaries: Vec<_> = kept.iter().map(|n| n.summary.as_str()).collect();
        assert_eq!(summaries, ["outra", "Olá de novo"]);
        assert_eq!(
            (kept[1].urgency, kept[1].timeout),
            (Urgency::Normal, Timeout::Millis(3000))
        );
        assert_eq!((kept[1].image.clone(), kept[0].timeout), (None, Timeout::Default));

        // closed by the app: it hears it, with the reason, and nobody else does
        call(context, &client, "CloseNotification", Some((id,).to_variant())).unwrap();
        until(context, "the app hears it closed", || !heard.borrow().is_empty());
        assert_eq!(*heard.borrow(), [(id, 3)]);
        assert_eq!(service.history().len(), 1);
        // one that is gone: no error, and no second signal
        call(context, &client, "CloseNotification", Some((id,).to_variant())).unwrap();
        call(context, &client, "CloseNotification", Some((0u32,).to_variant())).unwrap();
        a_while(context);
        assert_eq!(*heard.borrow(), [(id, 3)]);
        assert_eq!(*others.borrow(), [], "another program is not told");
    });
}

#[test]
fn what_the_apps_send_is_read_in_each_of_its_spellings_and_nothing_odd_stops_the_service() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-hints");
        let service = started(context, &bus);
        let client = bus.connect();
        let newest = |service: &Service| service.history().remove(0);
        let send = |hints: Hints, icon: &str| {
            notify(context, &client, (0, icon, "x", ""), &[], hints, -1);
            newest(&service)
        };

        // the urgency as a byte or as an integer; anything else is normal
        assert_eq!(
            send([("urgency", 0u8.to_variant())].into(), "").urgency,
            Urgency::Low
        );
        assert_eq!(
            send([("urgency", 2i32.to_variant())].into(), "").urgency,
            Urgency::Critical
        );
        assert_eq!(
            send([("urgency", 9u8.to_variant())].into(), "").urgency,
            Urgency::Normal
        );
        assert_eq!(
            send([("urgency", "alta".to_variant())].into(), "").urgency,
            Urgency::Normal
        );
        assert!(
            send([("transient", true.to_variant())].into(), "").id != 0,
            "the newest kept is another"
        );
        assert!(
            send(
                [("transient", "sim".to_variant()), ("resident", 1i32.to_variant())].into(),
                ""
            )
            .id != 0
        );

        // the picture: pixels, then the path, then the app's icon, each by its names
        let pixels = |width: i32, bytes: usize| {
            (width, 1i32, width * 4, true, 8i32, 4i32, vec![7u8; bytes]).to_variant()
        };
        for key in ["image-data", "image_data", "icon_data"] {
            let hints: Hints = [(key, pixels(2, 8)), ("image-path", "outro".to_variant())].into();
            match send(hints, "icone").image {
                Some(Image::Pixels(got)) => assert_eq!((got.width, got.bytes.len()), (2, 8), "{key}"),
                other => panic!("{key}: {other:?}"),
            }
        }
        for key in ["image-path", "image_path"] {
            let image = send([(key, "face-smile".to_variant())].into(), "icone").image;
            assert_eq!(image, Some(Image::Named("face-smile".to_owned())), "{key}");
        }
        assert_eq!(
            send(Hints::new(), "icone").image,
            Some(Image::Named("icone".to_owned()))
        );
        assert_eq!(
            send(Hints::new(), "/usr/share/x.png").image,
            Some(Image::File("/usr/share/x.png".into()))
        );
        // pixels that do not agree with their bytes, or of another shape: the next picture
        let short: Hints = [
            ("image-data", pixels(2, 3)),
            ("image_path", "reserva".to_variant()),
        ]
        .into();
        assert_eq!(send(short, "").image, Some(Image::Named("reserva".to_owned())));
        assert_eq!(send([("image-data", "nada".to_variant())].into(), "").image, None);

        // a call with other arguments, or of another name, is refused, and the service goes on
        let bad = call(context, &client, "Notify", Some(("só isto",).to_variant()));
        assert!(bad.is_err());
        assert!(call(context, &client, "Inexistente", None).is_err());
        let before = service.history().len();
        notify(
            context,
            &client,
            (0, "", "depois de tudo", "a < b & c"),
            &[],
            Hints::new(),
            -5,
        );
        let last = newest(&service);
        assert_eq!(service.history().len(), before + 1);
        assert_eq!(
            (last.body.as_str(), last.timeout),
            ("a &lt; b &amp; c", Timeout::Default)
        );
    });
}

#[test]
fn past_its_limit_the_history_tells_the_app_of_the_oldest_that_it_went() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-limit");
        let service = started(context, &bus);
        let client = bus.connect();
        let (heard, _kept) = closed_heard(&client);
        let first = notify(context, &client, (0, "", "a primeira", ""), &[], Hints::new(), -1);
        for _ in 0..koema_shell::notifications::MAX_HISTORY {
            notify(context, &client, (0, "", "mais uma", ""), &[], Hints::new(), -1);
        }
        until(context, "the app hears of the oldest", || {
            !heard.borrow().is_empty()
        });
        assert_eq!(*heard.borrow(), [(first, 4)]);
        assert_eq!(service.history().len(), koema_shell::notifications::MAX_HISTORY);
    });
}

#[test]
fn an_owner_that_never_says_who_it_is_is_told_as_another_program_all_the_same() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-silent-owner");
        // it has the name and no object to answer with
        let silent = bus.connect();
        assert_eq!(request_name(context, &silent, 0), 1);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let put = seen.clone();
        let service = Service::start(&bus.connect(), move |service| {
            put.borrow_mut().push(service.owner())
        })
        .unwrap();
        until(context, "whoever shows the owner is told", || {
            !seen.borrow().is_empty()
        });
        a_while(context);
        assert_eq!(seen.borrow().last(), Some(&Owner::Other(None)));
        assert_eq!(service.owner(), Owner::Other(None));
    });
}

#[test]
fn with_another_owner_the_koema_shell_waits_says_who_it_is_and_takes_the_name_when_it_goes() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-owner");
        let probe = bus.connect();
        let (first, _first_object) = other_program(&bus, "primeiro");
        let (second, _second_object) = other_program(&bus, "segundo");
        assert_eq!(
            request_name(context, &first, 0),
            1,
            "the first program owns the name"
        );
        assert_eq!(
            request_name(context, &second, 0),
            2,
            "the second waits in the queue"
        );

        let seen = Rc::new(RefCell::new(Vec::new()));
        let put = seen.clone();
        let shell = bus.connect();
        let service = Service::start(&shell, move |service| put.borrow_mut().push(service.owner())).unwrap();
        assert_eq!(service.owner(), Owner::Other(None));
        until(context, "the owner says who it is", || {
            service.owner() == Owner::Other(Some("primeiro".to_owned()))
        });
        assert_eq!(
            private_bus::owner(&probe, NAME),
            first.unique_name().map(Into::into)
        );

        // a Notify goes to the owner, not to the Koema Shell; one sent to the Koema Shell's own
        // connection is refused
        let client = bus.connect();
        let args = (
            "app",
            0u32,
            "",
            "x",
            "",
            Vec::<String>::new(),
            Hints::new(),
            -1i32,
        )
            .to_variant();
        let own = shell.unique_name().unwrap();
        assert!(call_on(context, &client, (own.as_str(), PATH, NAME), "Notify", Some(args)).is_err());
        assert_eq!(service.history().len(), 0);

        // the name passes to the other program that waited before the Koema Shell
        release_name(context, &first);
        until(context, "the next owner says who it is", || {
            service.owner() == Owner::Other(Some("segundo".to_owned()))
        });

        // that one goes: the bus hands the name to the Koema Shell, with no restart
        second.close_sync(None::<&gio::Cancellable>).unwrap();
        until(context, "the Koema Shell owns the name", || {
            service.owner() == Owner::Ours
        });
        assert_eq!(
            private_bus::owner(&probe, NAME),
            shell.unique_name().map(Into::into)
        );
        assert_eq!(seen.borrow().last(), Some(&Owner::Ours));
        let id = notify(context, &client, (0, "", "agora sim", ""), &[], Hints::new(), -1);
        assert_eq!(service.history()[0].id, id);

        // a program that asks to replace the owner does not get the name
        const REPLACE_EXISTING: u32 = 2;
        assert_ne!(request_name(context, &first, REPLACE_EXISTING), 1);
        a_while(context);
        assert_eq!(service.owner(), Owner::Ours);
        assert_eq!(
            private_bus::owner(&probe, NAME),
            shell.unique_name().map(Into::into)
        );
    });
}

fn summaries(notifications: Vec<koema_shell::notifications::Notification>) -> Vec<String> {
    notifications.into_iter().map(|n| n.summary).collect()
}

/// Each Notificação gets an Aviso for its time, three at most; the one that
/// leaves by itself stays in the Histórico and its app hears nothing, but a passing one ends;
/// the user's dismissal and the app's close take the Aviso along.
#[test]
fn avisos_come_stay_their_time_and_go_and_only_what_ends_is_told_to_the_app() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-avisos");
        let service = started(context, &bus);
        let follows = Rc::new(RefCell::new(0));
        let counted = follows.clone();
        service.follow(move |_| *counted.borrow_mut() += 1);
        let client = bus.connect();
        let (heard, _kept) = closed_heard(&client);
        let on_screen = |service: &Service| summaries(service.on_screen());

        // one that stays in the Histórico, and a passing one, both for a moment
        let kept = notify(context, &client, (0, "", "fica", ""), &[], Hints::new(), 150);
        let passing = notify(
            context,
            &client,
            (0, "", "passa", ""),
            &[],
            [("transient", true.to_variant())].into(),
            150,
        );
        assert_eq!(on_screen(&service), ["fica", "passa"]);
        assert!(*follows.borrow() >= 2, "whoever draws the Avisos is told too");
        until(context, "both Avisos leave by themselves", || {
            service.on_screen().is_empty()
        });
        until(context, "the app hears the passing one ended", || {
            !heard.borrow().is_empty()
        });
        a_while(context);
        assert_eq!(*heard.borrow(), [(passing, 1)], "expired; of the other, nothing");
        assert_eq!(summaries(service.history()), ["fica"]);

        // the pointer over an Aviso holds it
        let held = notify(context, &client, (0, "", "segura", ""), &[], Hints::new(), 100);
        service.hover(held, true);
        a_while(context);
        a_while(context);
        assert_eq!(on_screen(&service), ["segura"]);
        service.hover(held, false);
        until(context, "it leaves once the pointer does", || {
            service.on_screen().is_empty()
        });

        // replaced after its Aviso left: it shows again, in place in the Histórico
        assert_eq!(
            notify(
                context,
                &client,
                (kept, "", "fica, de novo", ""),
                &[],
                Hints::new(),
                0
            ),
            kept
        );
        assert_eq!(on_screen(&service), ["fica, de novo"]);
        assert_eq!(summaries(service.history()), ["segura", "fica, de novo"]);

        // three at most; the fourth waits, and comes in when the user dismisses one. The third
        // leaves by itself, long after the test: with none on screen that does, the oldest would
        // leave for the fourth
        let second = notify(context, &client, (0, "", "dois", ""), &[], Hints::new(), 0);
        let third = notify(context, &client, (0, "", "três", ""), &[], Hints::new(), 600_000);
        let fourth = notify(context, &client, (0, "", "quatro", ""), &[], Hints::new(), 0);
        assert_eq!(on_screen(&service), ["fica, de novo", "dois", "três"]);
        // the middle one replaced: in its place, not at the end
        assert_eq!(
            notify(
                context,
                &client,
                (second, "", "dois, de novo", ""),
                &[],
                Hints::new(),
                0
            ),
            second
        );
        assert_eq!(on_screen(&service), ["fica, de novo", "dois, de novo", "três"]);
        heard.borrow_mut().clear();
        service.dismiss(second);
        assert_eq!(on_screen(&service), ["fica, de novo", "três", "quatro"]);
        until(context, "the app hears of the dismissal", || {
            !heard.borrow().is_empty()
        });
        assert_eq!(*heard.borrow(), [(second, 2)]);
        assert!(
            !summaries(service.history()).contains(&"dois, de novo".to_owned()),
            "gone for good"
        );
        service.dismiss(second);

        // closed by the app: its Aviso goes with it
        call(context, &client, "CloseNotification", Some((third,).to_variant())).unwrap();
        assert_eq!(on_screen(&service), ["fica, de novo", "quatro"]);
        service.dismiss(fourth);
        service.dismiss(kept);
        a_while(context);
        assert_eq!(*heard.borrow(), [(second, 2), (third, 3), (fourth, 2), (kept, 2)]);
        assert_eq!(on_screen(&service), [""; 0]);
    });
}

/// An Aviso that asks for twenty seconds: seen once to stay over a minute in a machine of a
/// capture. It leaves twenty seconds after it came, plus what a hold of the pointer lasted: this
/// is the whole run, on the real clock, with the hold in the middle.
#[test]
fn an_aviso_that_asks_for_twenty_seconds_leaves_after_twenty_seconds_plus_the_hold() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-vinte-segundos");
        let service = started(context, &bus);
        let client = bus.connect();
        let came = Instant::now();
        let id = notify(context, &client, (0, "", "vinte", ""), &[], Hints::new(), 20_000);
        // the context runs until `moment`, and says whether the Aviso is on screen
        let on_screen = |until: Duration| {
            while came.elapsed() < until {
                while context.iteration(false) {}
                std::thread::sleep(Duration::from_millis(5));
            }
            !service.on_screen().is_empty()
        };
        assert!(on_screen(Duration::from_secs(3)));
        service.hover(id, true);
        assert!(on_screen(Duration::from_millis(4500)));
        service.hover(id, false);
        // 20 s from the start and 1.5 s held: on screen at 21.2 s, gone by 22.3 s
        assert!(
            on_screen(Duration::from_millis(21_200)),
            "a hold adds what it lasted"
        );
        assert!(
            !on_screen(Duration::from_millis(22_300)),
            "it leaves after its twenty seconds"
        );
        assert_eq!(service.history().len(), 1, "it stays in the Histórico");
    });
}

type Said = Rc<RefCell<Vec<(String, u32, String)>>>;

/// Every signal of the service `client` hears from now on, in order: its name, the id, and the
/// text it carries (the reason, for a `NotificationClosed`).
fn all_heard(client: &gio::DBusConnection) -> (Said, gio::SignalSubscription) {
    let heard = Said::default();
    let put = heard.clone();
    let subscription = client.subscribe_to_signal(
        None,
        Some(NAME),
        None,
        Some(PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            let said = signal.parameters.get::<(u32, String)>().or_else(|| {
                let (id, reason) = signal.parameters.get::<(u32, u32)>()?;
                Some((id, reason.to_string()))
            });
            put.borrow_mut()
                .extend(said.map(|(id, text)| (signal.signal_name.to_owned(), id, text)));
        },
    );
    (heard, subscription)
}

/// An action the user chooses reaches the app that sent the Notificação,
/// and only it: first the activation token, then the action; then the Notificação goes, unless
/// it is resident. An app that left the bus leaves its Notificações with nothing to choose.
#[test]
fn an_action_chosen_reaches_its_app_alone_token_first_and_the_notification_goes_unless_resident() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-actions");
        let service = started(context, &bus);
        let (client, other) = (bus.connect(), bus.connect());
        let (heard, _kept) = all_heard(&client);
        let (others, _kept) = all_heard(&other);
        let said = |name: &str, id: u32, text: &str| (name.to_owned(), id, text.to_owned());
        let actions = ["default", "Abrir", "responder", "Responder"];

        let first = notify(context, &client, (0, "", "uma", ""), &actions, Hints::new(), 0);
        let shown = service.on_screen().remove(0).actions;
        let pairs: Vec<_> = shown.iter().map(|a| (a.key.as_str(), a.label.as_str())).collect();
        assert_eq!(pairs, [("default", "Abrir"), ("responder", "Responder")]);

        // one the app does not offer: nothing
        service.invoke(first, "apagar", Some("um-token"));
        a_while(context);
        assert!(heard.borrow().is_empty() && service.on_screen().len() == 1);

        service.invoke(first, "responder", Some("um-token"));
        until(context, "the app hears all of it", || heard.borrow().len() == 3);
        assert_eq!(
            *heard.borrow(),
            [
                said("ActivationToken", first, "um-token"),
                said("ActionInvoked", first, "responder"),
                said("NotificationClosed", first, "2"),
            ],
            "the token first; then it goes, as dismissed"
        );
        assert!(service.on_screen().is_empty() && service.history().is_empty());
        // gone: nothing more to choose
        service.invoke(first, "default", None);

        // a resident one stays, to be chosen again; with no token, the action alone
        heard.borrow_mut().clear();
        let hints: Hints = [("resident", true.to_variant())].into();
        let resident = notify(context, &client, (0, "", "fica", ""), &actions, hints, 0);
        service.invoke(resident, "default", None);
        service.invoke(resident, "default", Some("outro"));
        until(context, "the app hears three signals", || {
            heard.borrow().len() == 3
        });
        a_while(context);
        assert_eq!(
            *heard.borrow(),
            [
                said("ActionInvoked", resident, "default"),
                said("ActivationToken", resident, "outro"),
                said("ActionInvoked", resident, "default"),
            ]
        );
        assert_eq!(summaries(service.on_screen()), ["fica"]);
        assert!(others.borrow().is_empty(), "no other program hears of it");

        // the app leaves the bus: its Notificação stays, with nothing to choose
        let follows = Rc::new(RefCell::new(0));
        let counted = follows.clone();
        service.follow(move |_| *counted.borrow_mut() += 1);
        let stays = notify(
            context,
            &other,
            (0, "", "de outro", ""),
            &actions,
            Hints::new(),
            0,
        );
        let told = *follows.borrow();
        client.close_sync(None::<&gio::Cancellable>).unwrap();
        until(context, "the buttons go", || {
            service.on_screen()[0].actions.is_empty()
        });
        assert!(*follows.borrow() > told, "whoever draws it is told");
        assert_eq!(summaries(service.on_screen()), ["fica", "de outro"]);
        assert_eq!(service.on_screen()[1].actions.len(), 2, "the other app's stay");
        service.invoke(resident, "default", Some("tarde"));
        service.invoke(stays, "default", None);
        until(context, "the other app hears its own", || {
            others.borrow().len() == 2
        });
        assert_eq!(
            *others.borrow(),
            [
                said("ActionInvoked", stays, "default"),
                said("NotificationClosed", stays, "2")
            ]
        );
    });
}

/// With the three places taken by Avisos that stay until dismissed, the oldest leaves the screen for
/// one that arrives: it stays in the Histórico, and its app is told nothing. A Lembrete comes
/// through the Não perturbe, which takes the others.
#[test]
fn the_oldest_aviso_that_stays_leaves_for_one_that_arrives_and_a_lembrete_comes_through_the_nao_perturbe() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-oldest-leaves");
        let service = started(context, &bus);
        let client = bus.connect();
        let (heard, _kept) = closed_heard(&client);
        let on_screen = |service: &Service| summaries(service.on_screen());
        for summary in ["um", "dois", "três"] {
            notify(context, &client, (0, "", summary, ""), &[], Hints::new(), 0);
        }
        assert_eq!(on_screen(&service), ["um", "dois", "três"]);
        notify(context, &client, (0, "", "quatro", ""), &[], Hints::new(), 0);
        until(context, "the oldest leaves for the fourth", || {
            on_screen(&service) == ["dois", "três", "quatro"]
        });
        a_while(context);
        assert!(heard.borrow().is_empty(), "it left the screen: it did not end");
        assert!(summaries(service.history()).contains(&"um".to_owned()));

        service.set_do_not_disturb(true);
        assert_eq!(on_screen(&service), [""; 0]);
        let reminder: Hints = [("category", koema_shell::notifications::REMINDER.to_variant())].into();
        notify(context, &client, (0, "", "lembrete", ""), &[], reminder, 0);
        notify(context, &client, (0, "", "outra", ""), &[], Hints::new(), 0);
        a_while(context);
        assert_eq!(on_screen(&service), ["lembrete"]);
    });
}

/// The Histórico emptied ends every Notificação, the Avisos with them, and
/// each app hears of its own; one that arrives says when.
#[test]
fn an_emptied_historico_takes_the_avisos_along_and_each_app_hears_of_its_own() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-emptied");
        let service = started(context, &bus);
        let (client, other) = (bus.connect(), bus.connect());
        let (heard, _kept) = closed_heard(&client);
        let (others, _kept) = closed_heard(&other);
        let before = glib::DateTime::now_utc().unwrap().to_unix();
        let first = notify(context, &client, (0, "", "uma", ""), &[], Hints::new(), 0);
        let passing = notify(
            context,
            &other,
            (0, "", "passa", ""),
            &[],
            [("transient", true.to_variant())].into(),
            0,
        );
        for _ in 0..3 {
            notify(context, &other, (0, "", "mais", ""), &[], Hints::new(), 0);
        }
        let at = service.history()[0].at;
        assert!((before..=before + 60).contains(&at), "{at} is now");
        assert_eq!(service.on_screen().len(), 3);

        service.dismiss_all();
        assert!(service.on_screen().is_empty() && service.history().is_empty());
        until(context, "both apps hear", || {
            heard.borrow().len() == 1 && others.borrow().len() == 4
        });
        assert_eq!(*heard.borrow(), [(first, 2)]);
        assert!(others.borrow().contains(&(passing, 2)), "the passing one too");
    });
}

/// With the Não perturbe on, or a window in tela cheia in front, a
/// Notificação that is not urgent goes to the Histórico with no Aviso, and a passing one ends at
/// once; an urgent one shows. Turning it on takes the ordinary Avisos off the screen.
#[test]
fn the_nao_perturbe_and_the_tela_cheia_keep_the_avisos_that_are_not_urgent_off() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-quiet");
        let service = started(context, &bus);
        let follows = Rc::new(RefCell::new(0));
        let counted = follows.clone();
        service.follow(move |_| *counted.borrow_mut() += 1);
        let client = bus.connect();
        let (heard, _kept) = closed_heard(&client);
        let on_screen = |service: &Service| summaries(service.on_screen());
        let urgent = || -> Hints { [("urgency", 2u8.to_variant())].into() };
        let passing = || -> Hints { [("transient", true.to_variant())].into() };
        assert!(!service.do_not_disturb(), "it starts off");

        // two on screen, one of them passing; turned on, both leave, and the passing one ends
        notify(context, &client, (0, "", "comum", ""), &[], Hints::new(), 0);
        let gone = notify(context, &client, (0, "", "passageira", ""), &[], passing(), 0);
        notify(context, &client, (0, "", "urgente", ""), &[], urgent(), 0);
        let told = *follows.borrow();
        service.set_do_not_disturb(true);
        assert!(service.do_not_disturb() && *follows.borrow() == told + 1);
        service.set_do_not_disturb(true);
        assert_eq!(*follows.borrow(), told + 1, "nothing changed, nobody told");
        assert_eq!(on_screen(&service), ["urgente"]);
        until(context, "the app hears the passing one ended", || {
            !heard.borrow().is_empty()
        });
        assert_eq!(*heard.borrow(), [(gone, 1)]);

        // while it is on
        notify(context, &client, (0, "", "calada", ""), &[], Hints::new(), 0);
        let ends = notify(
            context,
            &client,
            (0, "", "calada e passageira", ""),
            &[],
            passing(),
            0,
        );
        notify(context, &client, (0, "", "outra urgente", ""), &[], urgent(), 0);
        assert_eq!(on_screen(&service), ["urgente", "outra urgente"]);
        assert_eq!(
            summaries(service.history()),
            ["outra urgente", "calada", "urgente", "comum"],
            "in the Histórico all the same"
        );
        until(context, "the app hears of the other passing one", || {
            heard.borrow().len() == 2
        });
        assert_eq!(heard.borrow()[1], (ends, 1));

        // off again: those that arrive show; the one kept off does not come back
        service.set_do_not_disturb(false);
        notify(context, &client, (0, "", "volta", ""), &[], Hints::new(), 0);
        assert_eq!(on_screen(&service), ["urgente", "outra urgente", "volta"]);

        // a window in tela cheia in front: the same for what arrives, and what is on screen stays
        service.set_fullscreen(true);
        assert!(service.fullscreen() && !service.do_not_disturb());
        service.dismiss(service.on_screen()[0].id);
        notify(context, &client, (0, "", "no filme", ""), &[], Hints::new(), 0);
        notify(
            context,
            &client,
            (0, "", "urgente no filme", ""),
            &[],
            urgent(),
            0,
        );
        assert_eq!(
            on_screen(&service),
            ["outra urgente", "volta", "urgente no filme"]
        );
        service.set_fullscreen(false);
        service.dismiss(service.on_screen()[0].id);
        notify(
            context,
            &client,
            (0, "", "depois do filme", ""),
            &[],
            Hints::new(),
            0,
        );
        assert_eq!(
            on_screen(&service),
            ["volta", "urgente no filme", "depois do filme"]
        );
    });
}

/// An app sends as much text and as many actions as it likes; what is kept,
/// in the Histórico and for the screen, is bounded.
#[test]
fn what_an_app_sends_is_kept_within_bounds() {
    use koema_shell::notifications::{MAX_ACTIONS, MAX_BODY, MAX_NAME, MAX_SUMMARY};
    in_own_context(|context| {
        let bus = Bus::start("notifications-bounds");
        let service = started(context, &bus);
        let client = bus.connect();
        let long = "é".repeat(200_000);
        let key = "k".repeat(10_000);
        let mut actions: Vec<&str> = vec![key.as_str(), "longa demais"];
        for _ in 0..40 {
            actions.extend(["a", long.as_str()]);
        }
        let args = (
            long.as_str(),
            0u32,
            "",
            long.as_str(),
            long.as_str(),
            actions,
            Hints::new(),
            0,
        );
        call(context, &client, "Notify", Some(args.to_variant())).unwrap();
        let kept = service.history().remove(0);
        let letters = |text: &str| text.chars().count();
        assert_eq!(letters(&kept.app_name), MAX_NAME + 1, "cut, with an ellipsis");
        assert_eq!(letters(&kept.summary), MAX_SUMMARY + 1);
        assert_eq!(letters(&kept.body), MAX_BODY + 1);
        assert!(kept.body.ends_with('…') && kept.summary.starts_with('é'));
        assert_eq!(kept.actions.len(), MAX_ACTIONS);
        assert!(
            kept.actions
                .iter()
                .all(|action| action.key == "a" && letters(&action.label) == MAX_NAME + 1)
        );
        assert_eq!(service.count(), 1);
    });
}

/// The session bus going away (a logout under way, a bus restarted) is not the Koema
/// Shell's end: GLib then tells the owner of a name that it lost it with no connection at all.
#[test]
fn the_session_bus_going_away_does_not_end_the_koema_shell() {
    in_own_context(|context| {
        let bus = Bus::start("notifications-bus-gone");
        let service = started(context, &bus);
        drop(bus);
        // nothing to wait for but the end of the test's process, were the shell to abort
        a_while(context);
        drop(service);
    });
}
