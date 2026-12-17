//! Whether this account is under a Controle parental, read from AccountsService the way
//! `koema_shell::accounts::parental` reads it (that crate is the shell: a launcher does not link
//! it, and the Loja's tests compare the two answers). Blocking, short: it is asked once, before an
//! AppImage starts.
//!
//! An account with a Controle parental has no AppImage and no AUR: the Loja turns them off, and
//! this refuses to start one that was installed before. An administrator is never limited; no
//! service or no malcontent interface is no limit; an answer that is there but cannot be read is a
//! limit (the strictest, as the shell decides).

use std::collections::HashMap;

use glib::{Variant, variant::ToVariant};

const ACCOUNTS: &str = "org.freedesktop.Accounts";
const ACCOUNTS_PATH: &str = "/org/freedesktop/Accounts";
const USER: &str = "org.freedesktop.Accounts.User";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const INTERFACE: &str = "com.endlessm.ParentalControls.AppFilter";
/// The entry of `AppFilter` that is the administrator's choice to show apps with no rating.
const SHOW_UNRATED: &str = "koema:show-unrated";
const TIMEOUT_MS: i32 = 2000;

/// Whether the account of `uid` is limited, on the system bus of this session.
pub fn limited(uid: u32) -> bool {
    match gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) {
        Ok(bus) => limited_on(&bus, uid),
        Err(_) => false,
    }
}

/// Whether the account of `uid` is limited, as the service on `bus` says.
pub fn limited_on(bus: &gio::DBusConnection, uid: u32) -> bool {
    let call = |path: &str, interface: &str, method: &str, args: Variant| {
        let once = || {
            bus.call_sync(
                Some(ACCOUNTS),
                path,
                interface,
                method,
                Some(&args),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                TIMEOUT_MS,
                gio::Cancellable::NONE,
            )
        };
        let mut reply = once();
        // a slow answer of a busy login is asked again, as the shell does
        for _ in 0..3 {
            if !matches!(&reply, Err(error) if error.matches(gio::IOErrorEnum::TimedOut)) {
                break;
            }
            reply = once();
        }
        reply
    };
    let found = match call(ACCOUNTS_PATH, ACCOUNTS, "FindUserById", (i64::from(uid),).to_variant()) {
        // a service that is there and does not answer is not "no service"
        Err(error) if error.matches(gio::IOErrorEnum::TimedOut) => return true,
        found => found.ok(),
    };
    let Some(path) = found
        .and_then(|found| found.get::<(glib::variant::ObjectPath,)>())
        .map(|found| found.0.to_string())
    else {
        return false;
    };
    let administrator = call(&path, PROPERTIES, "Get", (USER, "AccountType").to_variant())
        .ok()
        .and_then(|reply| reply.get::<(Variant,)>()?.0.get::<i32>())
        == Some(1);
    if administrator {
        return false;
    }
    match call(&path, PROPERTIES, "GetAll", (INTERFACE,).to_variant()) {
        Err(error) => !matches!(
            gio::DBusError::remote_error(&error).as_deref(),
            Some(
                "org.freedesktop.DBus.Error.InvalidArgs"
                    | "org.freedesktop.DBus.Error.UnknownInterface"
                    | "org.freedesktop.Accounts.User.UnknownInterface"
                    | "org.freedesktop.DBus.Error.ServiceUnknown"
                    | "org.freedesktop.DBus.Error.NameHasNoOwner"
            )
        ),
        // what cannot be read is the strictest
        Ok(reply) => reply
            .get::<(HashMap<String, Variant>,)>()
            .and_then(|(values,)| limits_in(&values))
            .unwrap_or(true),
    }
}

/// Whether the values of the interface limit anything: an age, an app, the installing. `None`
/// for an answer of another type or another rating kind.
fn limits_in(values: &HashMap<String, Variant>) -> Option<bool> {
    let (allowlist, list) = values.get("AppFilter")?.get::<(bool, Vec<String>)>()?;
    let (kind, oars) = match values.get("OarsFilter") {
        Some(value) => value.get::<(String, HashMap<String, String>)>()?,
        None => ("oars-1.1".to_owned(), HashMap::new()),
    };
    if kind != "oars-1.0" && kind != "oars-1.1" {
        return None;
    }
    let install = match values.get("AllowUserInstallation") {
        Some(value) => value.get::<bool>()?,
        None => true,
    };
    Some(!oars.is_empty() || list.iter().any(|entry| entry != SHOW_UNRATED) || allowlist || !install)
}
