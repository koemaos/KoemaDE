//! The own account's D-Bus source, against a fake AccountsService on a private D-Bus bus that each
//! test starts and stops (`private_bus`, `private_accounts`). Nothing here reads
//! `DBUS_SYSTEM_BUS_ADDRESS`: the accounts of whoever runs the tests are never asked anything,
//! and never changed.

#[allow(dead_code)]
mod private_accounts;
#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;

use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::accounts::{
    Account, Kind,
    dbus::{Source, photo_png},
};
use private_accounts::Accounts;
use private_bus::Bus;

const UID: u32 = 4242;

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

/// A source of `uid` on `bus`, and how often it said it changed.
fn source(bus: Option<&Bus>, uid: u32) -> (Source, Rc<Cell<u32>>) {
    let notified = Rc::new(Cell::new(0));
    let count = notified.clone();
    let connection = bus.map(Bus::connect);
    let source = Source::start(connection.as_ref(), uid, move |_| count.set(count.get() + 1));
    (source, notified)
}

fn icons(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("icons-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A PNG of `width` by `height` pixels: red to the left of x 100, green to x 300, blue after.
fn striped(dir: &std::path::Path, width: u32, height: u32) -> PathBuf {
    let file = dir.join("striped.png");
    let mut encoder = png::Encoder::new(std::fs::File::create(&file).unwrap(), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut pixels = Vec::new();
    for _ in 0..height {
        for x in 0..width {
            pixels.extend(match x {
                0..100 => [255, 0, 0],
                100..300 => [0, 255, 0],
                _ => [0, 0, 255],
            });
        }
    }
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    file
}

#[test]
fn the_account_is_read_and_its_changes_are_followed() {
    in_own_context(|context| {
        let bus = Bus::start("accounts-read");
        let accounts = Accounts::start(&bus.address, UID, "maria", "Maria Souza", false, &icons("read"));
        let (source, notified) = source(Some(&bus), UID);
        assert!(!source.ready(), "nothing until the service answers");
        until(context, "the account", || source.account().is_some());
        assert!(source.ready());
        assert_eq!(
            source.account(),
            Some(Account {
                user_name: "maria".to_owned(),
                real_name: "Maria Souza".to_owned(),
                icon_file: None,
                kind: Kind::Standard,
            })
        );
        // another program renames her: `Changed` and the property both say so
        accounts.rename_elsewhere("Maria S. Lima");
        until(context, "the new name", || {
            source
                .account()
                .is_some_and(|account| account.real_name == "Maria S. Lima")
        });
        // and makes her an administrator: only the property says so
        accounts.promote_elsewhere(true);
        until(context, "the new kind", || {
            source
                .account()
                .is_some_and(|account| account.kind == Kind::Administrator)
        });
        assert!(notified.get() >= 3);
        assert_eq!(source.error(), None);
    });
}

#[test]
fn another_user_is_not_the_own_account() {
    in_own_context(|context| {
        let bus = Bus::start("accounts-other-uid");
        let _accounts = Accounts::start(&bus.address, UID, "maria", "Maria Souza", false, &icons("other"));
        let (source, _) = source(Some(&bus), UID + 1);
        until(context, "the question answered", || source.ready());
        assert_eq!(source.account(), None, "the service has no user of that uid");
    });
}

#[test]
fn a_new_name_reaches_the_service_cleaned_and_allowing_the_password_prompt() {
    in_own_context(|context| {
        let bus = Bus::start("accounts-name");
        let accounts = Accounts::start(&bus.address, UID, "maria", "Maria Souza", false, &icons("name"));
        let (source, _) = source(Some(&bus), UID);
        until(context, "the account", || source.account().is_some());
        source.set_real_name("  Maria\u{7} de: Souza \n");
        until(context, "the name kept", || {
            accounts.real_name() == "Maria de Souza"
        });
        until(context, "the name shown", || {
            source
                .account()
                .is_some_and(|account| account.real_name == "Maria de Souza")
        });
        assert_eq!(accounts.script.lock().unwrap().names, ["Maria de Souza"]);
        assert_eq!(accounts.script.lock().unwrap().interactive, [true]);
    });
}

#[test]
fn a_refused_change_is_said_and_leaves_the_name_as_it_was() {
    in_own_context(|context| {
        let bus = Bus::start("accounts-refused");
        let accounts = Accounts::start(
            &bus.address,
            UID,
            "maria",
            "Maria Souza",
            false,
            &icons("refused"),
        );
        let (source, _) = source(Some(&bus), UID);
        until(context, "the account", || source.account().is_some());
        accounts.script.lock().unwrap().refused = Some("org.freedesktop.DBus.Error.AccessDenied");
        source.set_real_name("Outra");
        until(context, "the refusal", || source.error().is_some());
        assert_eq!(
            source.error().as_deref(),
            Some("Não foi possível mudar a conta: o sistema não autorizou.")
        );
        assert_eq!(source.account().unwrap().real_name, "Maria Souza");
        // the next try starts clean
        accounts.script.lock().unwrap().refused = None;
        source.set_real_name("Outra");
        until(context, "the error gone", || source.error().is_none());
        until(context, "the name kept", || accounts.real_name() == "Outra");
    });
}

#[test]
fn a_photo_is_given_to_the_service_as_a_private_square_png_that_is_gone_after() {
    in_own_context(|context| {
        let bus = Bus::start("accounts-photo");
        let dir = icons("photo");
        let accounts = Accounts::start(&bus.address, UID, "maria", "Maria Souza", false, &dir);
        let (source, _) = source(Some(&bus), UID);
        until(context, "the account", || source.account().is_some());
        // a landscape picture, much bigger than the photo
        source.set_icon_from(striped(&dir, 400, 300));
        until(context, "the photo given", || {
            !accounts.script.lock().unwrap().icons.is_empty()
        });
        let call = accounts.script.lock().unwrap().icons[0].clone();
        assert!(call.existed, "the file exists when the service is called");
        assert_eq!(call.mode, 0o600, "readable by the user alone");
        assert_eq!(call.size, Some((256, 256)), "square, of the photo's side");
        assert_eq!(accounts.script.lock().unwrap().interactive, [true]);
        until(context, "the photo shown", || {
            source
                .account()
                .is_some_and(|account| account.icon_file.is_some())
        });
        assert!(
            !call.path.exists(),
            "the temporary file is deleted: {}",
            call.path.display()
        );
        assert_eq!(accounts.icon_file(), dir.join("user4242.png").to_string_lossy());
    });
}

#[test]
fn a_file_that_is_no_image_is_no_photo() {
    in_own_context(|context| {
        let bus = Bus::start("accounts-no-image");
        let dir = icons("no-image");
        let accounts = Accounts::start(&bus.address, UID, "maria", "Maria Souza", false, &dir);
        let (source, _) = source(Some(&bus), UID);
        until(context, "the account", || source.account().is_some());
        let text = dir.join("text.png");
        std::fs::write(&text, "not a picture").unwrap();
        source.set_icon_from(text);
        until(context, "the failure", || source.error().is_some());
        assert_eq!(
            source.error().as_deref(),
            Some("Não foi possível usar essa imagem como foto.")
        );
        assert!(
            accounts.script.lock().unwrap().icons.is_empty(),
            "the service was not asked"
        );
    });
}

#[test]
fn the_photo_is_the_square_at_the_middle() {
    let dir = icons("middle");
    let bytes = photo_png(&striped(&dir, 400, 300)).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (256, 256));
    let channels = info.color_type.samples();
    let at = |x: usize, y: usize| pixels[(y * 256 + x) * channels..][..3].to_vec();
    // the stripes are red, green, blue from the left; the middle of the picture is green, and the
    // cut takes a bit of the red and a bit of the blue
    assert_eq!(at(128, 128), [0, 255, 0]);
    assert!(at(0, 128)[0] > 200, "red at the left edge: {:?}", at(0, 128));
    assert!(
        at(255, 128)[2] > 200,
        "blue at the right edge: {:?}",
        at(255, 128)
    );
    assert!(photo_png(&dir.join("missing.png")).is_err());
}

#[test]
fn without_the_service_there_is_no_account_and_with_no_bus_nothing_is_asked() {
    in_own_context(|context| {
        let bus = Bus::start("accounts-absent");
        let (source, notified) = source(Some(&bus), UID);
        assert!(!source.ready());
        until(context, "the question answered", || source.ready());
        assert_eq!(source.account(), None);
        assert!(notified.get() >= 1, "the page is told that the service is absent");
        source.set_real_name("Qualquer");
        assert_eq!(source.error(), None);

        let (source, _) = self::source(None, UID);
        assert!(source.ready(), "no bus: absent at once");
        assert_eq!(source.account(), None);
    });
}

#[test]
fn the_service_coming_and_going_is_followed() {
    in_own_context(|context| {
        let bus = Bus::start("accounts-comes-and-goes");
        let (source, _) = source(Some(&bus), UID);
        until(context, "absent", || source.ready());
        let accounts = Accounts::start(&bus.address, UID, "maria", "Maria Souza", false, &icons("comes"));
        until(context, "the account", || source.account().is_some());
        accounts.service.quit();
        until(context, "gone", || source.account().is_none());
    });
}
