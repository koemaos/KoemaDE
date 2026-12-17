//! `koema-appimage-abrir <id> [arguments]`: starts a kept AppImage. See `koema_appimage::launch`.

use std::{collections::HashMap, ffi::OsString, os::unix::process::CommandExt, process::Command};

use koema_appimage::{Store, launch};

fn notify(text: &str) {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return;
    };
    let body = (
        "koema-loja",
        0u32,
        "",
        "Loja do KoemaOS",
        text,
        Vec::<String>::new(),
        HashMap::<String, glib::Variant>::new(),
        -1i32,
    );
    let _ = bus.call_sync(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "Notify",
        Some(&glib::variant::ToVariant::to_variant(&body)),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    );
}

/// The uid this process runs as (what `/proc/self` belongs to).
fn own_uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").map_or(u32::MAX, |meta| meta.uid())
}

fn main() {
    // SAFETY: first thing in `main`: no thread yet.
    unsafe { koema_appimage::bind_texts("/usr/share/locale") };
    let mut args = std::env::args_os().skip(1);
    let Some(id) = args.next().and_then(|a| a.into_string().ok()) else {
        eprintln!("koema-appimage-abrir <id> [arguments]");
        std::process::exit(2);
    };
    let args: Vec<OsString> = args.collect();
    // an account with a Controle parental has no AppImage: one installed before stays on the disk
    // and is not started from here
    if koema_appimage::account::limited(own_uid()) {
        let said = gettextrs::gettext("Quem administra o computador escolheu que esta conta não usa AppImage nem AUR.");
        notify(&said);
        eprintln!("{said}");
        std::process::exit(1);
    }
    let store = Store::user();
    let target = match launch::target(&store, &id) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if !target.has_previous {
        // only returns if it could not start
        let error = Command::new(&target.program).args(&args).exec();
        eprintln!("{error}");
        std::process::exit(126);
    }
    match launch::watch(&store, &id, &args, launch::GRACE, &notify) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
