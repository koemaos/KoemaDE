//! The aviso de disco ligado, against a fake UDisks2 on a private system bus and the
//! notification service on a private session bus (`private_bus`, `private_udisks`). Nothing here
//! reads `DBUS_*_BUS_ADDRESS`: the real UDisks2 of the machine that runs the tests is never
//! asked, nothing is mounted or ejected, and no file manager is started (the opener is a seam).

#[allow(dead_code)]
mod private_bus;
#[allow(dead_code)]
mod private_objects;
#[allow(dead_code)]
mod private_udisks;

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::{
    disks::{Notice, VOLUMES},
    notifications::dbus::{Owner, Service},
};
use private_bus::Bus;
use private_udisks::{Udisks, block, block_path, drive, drive_path, locked, stick};

fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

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

fn a_while(context: &glib::MainContext) {
    let end = Instant::now() + Duration::from_millis(250);
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The notification service, the watch, and what "Abrir" asked the file manager to open.
struct Setup {
    service: Service,
    _notice: Option<Notice>,
    opened: Rc<RefCell<Vec<String>>>,
    _session: Bus,
}

fn start(context: &glib::MainContext, session: &str, system: Option<&Bus>) -> Setup {
    let session = Bus::start(session);
    let connection = session.connect();
    let service = Service::start(&connection, |_| {}).expect("the service starts");
    until(context, "the Koema Shell owns the name", || {
        service.owner() == Owner::Ours
    });
    let opened = Rc::new(RefCell::new(Vec::new()));
    let kept = opened.clone();
    let notice = Notice::start(&connection, system.map(Bus::connect).as_ref(), move |uri| {
        kept.borrow_mut().push(uri.to_owned());
    });
    // let the first list of the fake be read: what is in it is not told of
    a_while(context);
    Setup {
        service,
        _notice: notice,
        opened,
        _session: session,
    }
}

/// Waits until the Shell knows the id the server gave the notice of the drive `name`, as a click
/// can only come after it.
fn known(context: &glib::MainContext, setup: &Setup, name: &str) -> u32 {
    let drive = drive_path(name);
    let notice = setup._notice.as_ref().unwrap();
    until(context, "the id", || notice.shown(&drive).is_some());
    notice.shown(&drive).unwrap()
}

/// A stick plugged in as UDisks2 does: the drive, then its partitions.
fn plug(udisks: &Udisks, name: &str, interfaces: private_objects::Interfaces, labels: &[&str]) {
    udisks.service.add(&drive_path(name), interfaces);
    for (n, label) in labels.iter().enumerate() {
        udisks.service.add(
            &block_path(&format!("{name}{}", n + 1)),
            block(name, label, false, false),
        );
    }
}

fn calls(udisks: &Udisks) -> Vec<String> {
    udisks
        .service
        .calls()
        .into_iter()
        .filter(|call| !call.contains("DBus."))
        .collect()
}

#[test]
fn one_notice_per_drive_with_the_label_and_the_two_actions() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-one");
        let udisks = Udisks::start(&system.address, Vec::new());
        let setup = start(context, "disks-session-one", Some(&system));
        // a stick with two partitions: one notice, named by the first label
        plug(&udisks, "stick", stick(), &["FOTOS", "COPIA"]);
        until(context, "the notice", || setup.service.count() == 1);
        a_while(context);
        assert_eq!(setup.service.count(), 1, "one per drive, not per partition");
        let notice = setup.service.history().remove(0);
        assert_eq!(notice.app_name, "Koema Shell");
        assert_eq!(notice.summary, "Disco conectado");
        assert_eq!(notice.body, "FOTOS");
        let keys: Vec<_> = notice.actions.iter().map(|action| action.key.as_str()).collect();
        assert_eq!(keys, ["abrir", "ejetar"]);
        assert_eq!(setup.service.on_screen().len(), 1);

        // without a label: its size and model
        plug(
            &udisks,
            "other",
            drive("SanDisk", "Cruzer", "usb", true, false, true),
            &[""],
        );
        until(context, "the second notice", || setup.service.count() == 2);
        let body = setup.service.history().remove(0).body;
        assert!(body.starts_with("Disco de "), "{body}");
        assert!(body.ends_with("(SanDisk Cruzer)"), "{body}");

        // taken out: its notice goes with it; plugged again: told again
        udisks.service.remove(&block_path("stick1"));
        udisks.service.remove(&block_path("stick2"));
        udisks.service.remove(&drive_path("stick"));
        until(context, "its notice gone", || setup.service.count() == 1);
        plug(&udisks, "stick", stick(), &["FOTOS"]);
        until(context, "the notice again", || setup.service.count() == 2);
        a_while(context);
        assert_eq!(setup.service.count(), 2);
    });
}

/// A notice whose drive is gone kept its buttons on screen and in the
/// Histórico, and they did nothing (the Shell had forgotten the id); plugged again, the drive got
/// a second notice beside it.
#[test]
fn a_drive_that_goes_takes_its_open_notice_and_plugged_again_has_exactly_one() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-gone");
        let udisks = Udisks::start(&system.address, Vec::new());
        let setup = start(context, "disks-session-gone", Some(&system));
        plug(&udisks, "stick", stick(), &["FOTOS"]);
        until(context, "the notice", || setup.service.count() == 1);
        known(context, &setup, "stick");
        udisks.service.remove(&block_path("stick1"));
        udisks.service.remove(&drive_path("stick"));
        until(context, "the notice closed with the drive", || {
            setup.service.count() == 0
        });
        assert!(setup.service.on_screen().is_empty());

        plug(&udisks, "stick", stick(), &["FOTOS"]);
        until(context, "the notice again", || setup.service.count() == 1);
        a_while(context);
        assert_eq!(setup.service.count(), 1);
        assert_eq!(setup.service.on_screen().len(), 1);
        // and its buttons work
        known(context, &setup, "stick");
        setup.service.invoke(setup.service.history()[0].id, "abrir", None);
        until(context, "the folder", || !setup.opened.borrow().is_empty());
    });
}

/// The "Pode remover" notice has no buttons and says something true after the drive is gone: it
/// stays, and is not taken for the "Disco conectado" one.
#[test]
fn the_safe_to_remove_notice_stays_when_the_ejected_drive_goes() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-gone-eject");
        let udisks = Udisks::start(&system.address, Vec::new());
        let setup = start(context, "disks-session-gone-eject", Some(&system));
        plug(&udisks, "stick", stick(), &["FOTOS"]);
        until(context, "the notice", || setup.service.count() == 1);
        let id = setup.service.history()[0].id;
        known(context, &setup, "stick");
        setup.service.invoke(id, "ejetar", None);
        until(context, "the safe notice", || {
            setup.service.history()[0].summary == "Pode remover FOTOS com segurança"
        });
        udisks.service.remove(&block_path("stick1"));
        udisks.service.remove(&drive_path("stick"));
        a_while(context);
        assert_eq!(setup.service.count(), 1);
        assert_eq!(
            setup.service.history()[0].summary,
            "Pode remover FOTOS com segurança"
        );
    });
}

#[test]
fn what_was_there_at_the_start_and_what_is_not_external_say_nothing() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-quiet");
        // a stick already plugged in when the session starts
        let udisks = Udisks::start(
            &system.address,
            vec![
                (drive_path("old"), stick()),
                (block_path("old1"), block("old", "ANTIGO", false, false)),
            ],
        );
        let setup = start(context, "disks-session-quiet", Some(&system));
        a_while(context);
        assert_eq!(
            setup.service.count(),
            0,
            "no notice, no summary, for what was there"
        );
        // an internal disk, a system block on USB, an ignored one
        plug(
            &udisks,
            "internal",
            drive("ATA", "Samsung SSD", "ata", false, false, false),
            &["SISTEMA"],
        );
        udisks.service.add(&drive_path("usbsys"), stick());
        udisks
            .service
            .add(&block_path("usbsys1"), block("usbsys", "RAIZ", true, false));
        udisks.service.add(&drive_path("usbign"), stick());
        udisks
            .service
            .add(&block_path("usbign1"), block("usbign", "X", false, true));
        // a drive with no file system (an empty card reader)
        udisks.service.add(&drive_path("reader"), stick());
        a_while(context);
        assert_eq!(setup.service.count(), 0);
        // but a card put in the reader later is told of
        udisks
            .service
            .add(&block_path("reader1"), block("reader", "CARTAO", false, false));
        until(context, "the card", || setup.service.count() == 1);
        assert_eq!(setup.service.history()[0].body, "CARTAO");
    });
}

#[test]
fn abrir_mounts_and_opens_the_folder_and_does_not_mount_twice() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-open");
        let udisks = Udisks::start(&system.address, Vec::new());
        let setup = start(context, "disks-session-open", Some(&system));
        plug(&udisks, "stick", stick(), &["FOTOS"]);
        until(context, "the notice", || setup.service.count() == 1);
        let id = setup.service.history()[0].id;
        known(context, &setup, "stick");
        setup.service.invoke(id, "abrir", None);
        until(context, "the folder", || !setup.opened.borrow().is_empty());
        assert_eq!(*setup.opened.borrow(), ["file:///run/media/test/FOTOS"]);
        assert!(udisks.mounted_at(&block_path("stick1")));
        assert!(calls(&udisks).contains(&format!("{} Mount", block_path("stick1"))));
        // "Ejetar" is still offered: the Notificação stays
        assert_eq!(setup.service.count(), 1);
        assert!(!setup.service.on_screen().is_empty());

        // again: it is mounted, so it is only opened
        setup.service.invoke(id, "abrir", None);
        until(context, "the folder again", || setup.opened.borrow().len() == 2);
        let mounts = calls(&udisks)
            .iter()
            .filter(|call| call.ends_with(" Mount"))
            .count();
        assert_eq!(mounts, 1);
    });
}

#[test]
fn abrir_when_the_file_manager_mounted_it_first_opens_that_mount() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-race");
        let udisks = Udisks::start(&system.address, Vec::new());
        udisks.script.lock().unwrap().mount_fails =
            Some("org.freedesktop.UDisks2.Error.AlreadyMounted".to_owned());
        let setup = start(context, "disks-session-race", Some(&system));
        plug(&udisks, "stick", stick(), &["FOTOS"]);
        until(context, "the notice", || setup.service.count() == 1);
        let id = setup.service.history()[0].id;
        known(context, &setup, "stick");
        setup.service.invoke(id, "abrir", None);
        until(context, "the mount was tried", || {
            calls(&udisks).iter().any(|call| call.ends_with(" Mount"))
        });
        // gvfs's mount arrives a moment after
        let mut point = b"/run/media/test/GVFS".to_vec();
        point.push(0);
        udisks.service.set(
            &block_path("stick1"),
            private_udisks::FILESYSTEM,
            "MountPoints",
            glib::variant::ToVariant::to_variant(&vec![point]),
        );
        until(context, "the folder", || !setup.opened.borrow().is_empty());
        assert_eq!(*setup.opened.borrow(), ["file:///run/media/test/GVFS"]);
        assert_eq!(setup.service.count(), 1, "no failure notice");
    });
}

#[test]
fn a_mount_that_fails_says_why_in_portuguese() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-mountfail");
        let udisks = Udisks::start(&system.address, Vec::new());
        udisks.script.lock().unwrap().mount_fails =
            Some("org.freedesktop.UDisks2.Error.UnknownFilesystemType".to_owned());
        let setup = start(context, "disks-session-mountfail", Some(&system));
        plug(&udisks, "stick", stick(), &["FOTOS"]);
        until(context, "the notice", || setup.service.count() == 1);
        known(context, &setup, "stick");
        setup.service.invoke(setup.service.history()[0].id, "abrir", None);
        until(context, "the failure", || {
            setup.service.history()[0].summary == "Não foi possível abrir FOTOS"
        });
        let body = setup.service.history()[0].body.clone();
        assert_eq!(body, "O sistema de arquivos deste disco não é reconhecido.");
        assert!(setup.opened.borrow().is_empty());
    });
}

#[test]
fn ejetar_unmounts_every_file_system_powers_off_and_says_it_is_safe() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-eject");
        let udisks = Udisks::start(&system.address, Vec::new());
        let setup = start(context, "disks-session-eject", Some(&system));
        plug(&udisks, "stick", stick(), &["FOTOS", "COPIA"]);
        until(context, "the notice", || setup.service.count() == 1);
        let id = setup.service.history()[0].id;
        // both are mounted (by the file manager, say)
        for n in [1, 2] {
            let mut point = format!("/run/media/test/P{n}").into_bytes();
            point.push(0);
            udisks.service.set(
                &block_path(&format!("stick{n}")),
                private_udisks::FILESYSTEM,
                "MountPoints",
                glib::variant::ToVariant::to_variant(&vec![point]),
            );
        }
        a_while(context);
        known(context, &setup, "stick");
        setup.service.invoke(id, "ejetar", None);
        until(context, "the safe notice", || {
            setup.service.history()[0].summary == "Pode remover FOTOS com segurança"
        });
        assert!(!udisks.mounted_at(&block_path("stick1")));
        assert!(!udisks.mounted_at(&block_path("stick2")));
        let done = calls(&udisks);
        assert_eq!(
            done,
            [
                format!("{} Unmount", block_path("stick1")),
                format!("{} Unmount", block_path("stick2")),
                format!("{} PowerOff", drive_path("stick")),
            ]
        );
        assert_eq!(setup.service.count(), 1, "in the place of the first");
        assert!(setup.service.history()[0].actions.is_empty());
    });
}

#[test]
fn a_drive_that_ejects_is_ejected_not_powered_off() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-eject2");
        let udisks = Udisks::start(&system.address, Vec::new());
        let setup = start(context, "disks-session-eject2", Some(&system));
        plug(
            &udisks,
            "card",
            drive("Generic", "Reader", "usb", true, true, true),
            &["CARTAO"],
        );
        until(context, "the notice", || setup.service.count() == 1);
        known(context, &setup, "card");
        setup
            .service
            .invoke(setup.service.history()[0].id, "ejetar", None);
        until(context, "the safe notice", || {
            setup.service.history()[0].summary == "Pode remover CARTAO com segurança"
        });
        assert_eq!(calls(&udisks), [format!("{} Eject", drive_path("card"))]);
    });
}

#[test]
fn a_busy_disk_is_not_ejected_and_the_notice_says_why() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-busy");
        let udisks = Udisks::start(&system.address, Vec::new());
        let setup = start(context, "disks-session-busy", Some(&system));
        plug(&udisks, "stick", stick(), &["FOTOS"]);
        until(context, "the notice", || setup.service.count() == 1);
        known(context, &setup, "stick");
        setup.service.invoke(setup.service.history()[0].id, "abrir", None);
        until(context, "mounted", || udisks.mounted_at(&block_path("stick1")));
        a_while(context);
        udisks.script.lock().unwrap().unmount_fails =
            Some("org.freedesktop.UDisks2.Error.DeviceBusy".to_owned());
        setup
            .service
            .invoke(setup.service.history()[0].id, "ejetar", None);
        until(context, "the failure", || {
            setup.service.history()[0].summary == "Não foi possível ejetar FOTOS"
        });
        let notice = setup.service.history().remove(0);
        assert_eq!(
            notice.body,
            "Há arquivos em uso no disco. Feche os programas que os usam e tente de novo."
        );
        assert!(!notice.body.contains("busy") && !notice.body.contains("DeviceBusy"));
        assert!(
            !calls(&udisks).iter().any(|call| call.ends_with(" PowerOff")),
            "a disk in use is not powered off"
        );
        assert_eq!(notice.actions.len(), 2, "it can be tried again");
        // the file is closed: the second try works
        udisks.script.lock().unwrap().unmount_fails = None;
        setup.service.invoke(notice.id, "ejetar", None);
        until(context, "the safe notice", || {
            setup.service.history()[0].summary == "Pode remover FOTOS com segurança"
        });
    });
}

#[test]
fn an_encrypted_volume_is_handed_to_the_file_manager() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-crypt");
        let udisks = Udisks::start(&system.address, Vec::new());
        let setup = start(context, "disks-session-crypt", Some(&system));
        udisks.service.add(&drive_path("vault"), stick());
        udisks.service.add(&block_path("vault1"), locked("vault"));
        until(context, "the notice", || setup.service.count() == 1);
        let body = setup.service.history()[0].body.clone();
        assert!(body.contains("senha"), "{body}");
        known(context, &setup, "vault");
        setup.service.invoke(setup.service.history()[0].id, "abrir", None);
        until(context, "the file manager", || !setup.opened.borrow().is_empty());
        assert_eq!(*setup.opened.borrow(), [VOLUMES]);
        a_while(context);
        assert!(calls(&udisks).is_empty(), "no mount, no password dialog of ours");
    });
}

#[test]
fn without_udisks2_there_is_nothing_and_nothing_breaks() {
    in_own_context(|context| {
        // a bus with no UDisks2 on it
        let system = Bus::start("disks-system-absent");
        let setup = start(context, "disks-session-absent", Some(&system));
        a_while(context);
        assert_eq!(setup.service.count(), 0);
        // and no system bus at all
        let setup = start(context, "disks-session-nobus", None);
        a_while(context);
        assert_eq!(setup.service.count(), 0);
    });
}

#[test]
fn udisks2_coming_after_the_shell_does_not_tell_of_what_it_lists() {
    in_own_context(|context| {
        let system = Bus::start("disks-system-late");
        let setup = start(context, "disks-session-late", Some(&system));
        let udisks = Udisks::start(
            &system.address,
            vec![
                (drive_path("old"), stick()),
                (block_path("old1"), block("old", "ANTIGO", false, false)),
            ],
        );
        a_while(context);
        assert_eq!(setup.service.count(), 0);
        plug(&udisks, "new", stick(), &["NOVO"]);
        until(context, "the notice", || setup.service.count() == 1);
        assert_eq!(setup.service.history()[0].body, "NOVO");
    });
}
