//! The Idioma page, in the Sistema group: the language of the system, Português (Brasil), English
//! or Español, which is `systemd-localed`'s `LANG` (`org.freedesktop.locale1`) and so what the login
//! screen, the Koema Shell, Koema Comp and the Painel start in. The model is here, the cards are
//! `src/idioma_view.rs`. Nothing is written to `~/.config/koema/` (ADR 0008): the service keeps
//! `/etc/locale.conf`. A change is read by programs when they start, so it takes effect at the
//! next session.
//!
//! The bus is the caller's: the Painel passes the system bus, tests a private one with a fake
//! service, so that no test can change the language of the machine it runs on. The change allows
//! the interactive authorization: the polkit agent of the session asks the password (the service's
//! own policy; KoemaOS has no rule that frees it).
//!
//! What systemd-localed does with a `SetLocale` (systemd `src/locale/localed.c`): a variable that
//! is not sent keeps its value (`locale_context_merge`), so an old `LC_MESSAGES` in
//! `/etc/locale.conf` would beat the new `LANG`; and when `LANG` is sent without `LANGUAGE`, the
//! service sets `LANGUAGE` from its fallback table (`find_language_fallback`, e.g. `pt_BR:pt`) if
//! `LANG` has an entry there, else leaves the old one, which `gettext` reads before `LANG`.
//! [`request`] sends what is needed so that the language chosen is the one the programs start in.

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};

use crate::Page;

pub const ID: &str = "idioma";

const SERVICE: &str = "org.freedesktop.locale1";
const PATH: &str = "/org/freedesktop/locale1";
/// How long a change is waited for: an administrator may be typing a password.
const CHANGE_TIMEOUT_MS: i32 = 120_000;

/// What the page offers: the `LANG` it sets and the language's name in itself, which is not
/// translated: a person who cannot read the page's language finds theirs.
///
/// Español is one catalogue for every country: it writes `es_MX.UTF-8`, but a system already on
/// any `es_*` (es_AR, es_ES, ...) is Español as it is, and choosing it changes nothing.
pub const LANGUAGES: [(&str, &str); 3] = [
    ("pt_BR.UTF-8", "Português (Brasil)"),
    ("en_US.UTF-8", "English"),
    ("es_MX.UTF-8", "Español"),
];

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "preferences-desktop-locale-symbolic",
        name: gettext("Idioma"),
        about: gettext("O idioma do sistema e dos programas."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}

/// The language the `LANG` of the system is, by its place in [`LANGUAGES`]; `None` for another
/// (or for none, which is the C locale).
pub fn offered(lang: &str) -> Option<usize> {
    let code = |name: &str| name.split(['.', '@']).next().unwrap_or_default().to_owned();
    let language = |name: &str| name.split(['_', '.', '@']).next().unwrap_or_default().to_owned();
    LANGUAGES.iter().position(|(offered, _)| {
        // one catalogue serves every `es_*` and Portuguese is every `pt_*` (pt_PT, say)
        code(offered) == code(lang)
            || (matches!(language(offered).as_str(), "es" | "pt") && language(offered) == language(lang))
    })
}

/// The value of `name` among the `Locale` property's `KEY=value` lines; none when it is absent
/// or empty.
fn variable<'a>(locale: &'a [String], name: &str) -> Option<&'a str> {
    (locale.iter())
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .filter(|value| !value.is_empty())
}

/// The language the texts start in, as the C library picks it: `LC_MESSAGES`, else `LANG`; empty
/// when the service has neither.
pub fn messages_of(locale: &[String]) -> String {
    variable(locale, "LC_MESSAGES")
        .or(variable(locale, "LANG"))
        .unwrap_or_default()
        .to_owned()
}

/// The lines to send to make `lang` the language: its `LANG`, and `LC_MESSAGES` and `LANGUAGE`
/// only when the service has one that is not `lang` (a clean file stays with `LANG` alone).
pub fn request(lang: &str, locale: &[String]) -> Vec<String> {
    let mut lines = vec![format!("LANG={lang}")];
    for name in ["LC_MESSAGES", "LANGUAGE"] {
        if variable(locale, name).is_some_and(|value| value != lang) {
            lines.push(format!("{name}={lang}"));
        }
    }
    lines
}

/// Reads the `Locale` property (`KEY=value` lines) on `connection`, then calls `done` with it;
/// `None` when the service does not answer.
pub fn read(connection: &gio::DBusConnection, done: impl FnOnce(Option<Vec<String>>) + 'static) {
    let reply = connection.call_future(
        Some(SERVICE),
        PATH,
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&(SERVICE, "Locale").to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        5_000,
    );
    glib::spawn_future_local(async move {
        let locale = reply
            .await
            .ok()
            .and_then(|reply| reply.try_child_get::<glib::Variant>(0).ok().flatten())
            .and_then(|value| value.get::<Vec<String>>());
        done(locale);
    });
}

/// Asks the service for `lang` as the system's language, given the `locale` it has now (see
/// [`request`]), then calls `done` with nothing or the refusal as text for the page.
pub fn set(
    connection: &gio::DBusConnection,
    lang: &str,
    locale: &[String],
    done: impl FnOnce(Result<(), String>) + 'static,
) {
    let reply = connection.call_future(
        Some(SERVICE),
        PATH,
        SERVICE,
        "SetLocale",
        Some(&(request(lang, locale), true).to_variant()),
        None,
        gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
        CHANGE_TIMEOUT_MS,
    );
    glib::spawn_future_local(async move {
        done(match reply.await {
            Ok(_) => Ok(()),
            Err(mut error) => {
                let name = gio::DBusError::remote_error(&error).unwrap_or_default();
                gio::DBusError::strip_remote_error(&mut error);
                eprintln!(
                    "{} {}",
                    gettext("Painel de Configurações: idioma:"),
                    error.message()
                );
                Err(refusal_text(&name, error.message()))
            }
        });
    });
}

/// Whether this program runs in the Koema's own session (Koema Comp sets `XDG_CURRENT_DESKTOP` only
/// there), the only place the page may end the session: in the window mode that is the
/// developer's own.
pub fn in_koema_session() -> bool {
    koema_shell::polkit::in_koema(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref())
}

/// Ends the session this program runs in, which ends Koema Comp and its programs: the one way the
/// Painel has, with no connection to Koema Comp of its own, to do what the Shell's power menu does.
/// The caller has asked first. Calls `done` with nothing or the refusal as text for the page.
pub fn end_session(connection: &gio::DBusConnection, done: impl FnOnce(Result<(), String>) + 'static) {
    connection.call(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/self",
        "org.freedesktop.login1.Session",
        "Terminate",
        None,
        None,
        gio::DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
        move |reply| {
            done(reply.map(|_| ()).map_err(|mut error| {
                gio::DBusError::strip_remote_error(&mut error);
                let reason: String = (error.message().replace(['\n', '\r'], " ").chars())
                    .take(200)
                    .collect();
                gettext("Não foi possível encerrar a sessão. {reason}").replace("{reason}", &reason)
            }))
        },
    );
}

fn refusal_text(name: &str, reason: &str) -> String {
    if name == "org.freedesktop.DBus.Error.AccessDenied" {
        return gettext("Não foi possível mudar o idioma: o sistema não autorizou.");
    }
    let reason: String = reason.replace(['\n', '\r'], " ").chars().take(200).collect();
    gettext("Não foi possível mudar o idioma. {reason}").replace("{reason}", &reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_lang_is_matched_to_the_offered_ones() {
        assert_eq!(offered("pt_BR.UTF-8"), Some(0));
        assert_eq!(offered("pt_BR"), Some(0));
        assert_eq!(offered("en_US.UTF-8"), Some(1));
        assert_eq!(offered("es_MX.UTF-8"), Some(2));
        // one catalogue for every country: any es_* is Español
        for lang in ["es_AR.UTF-8", "es_ES.UTF-8", "es_419", "es_CL@euro", "es"] {
            assert_eq!(offered(lang), Some(2), "{lang}");
        }
        assert_eq!(offered("pt_PT.UTF-8"), Some(0));
        assert_eq!(offered("pt"), Some(0));
        assert_eq!(offered("fr_FR.UTF-8"), None);
        assert_eq!(offered("est_EE.UTF-8"), None);
        assert_eq!(offered(""), None);
    }

    #[test]
    fn the_messages_language_is_lc_messages_else_lang() {
        let lines = |all: &[&str]| all.iter().map(|line| line.to_string()).collect::<Vec<_>>();
        let locale = lines(&["LC_TIME=C", "LANG=en_US.UTF-8"]);
        assert_eq!(messages_of(&locale), "en_US.UTF-8");
        let locale = lines(&["LANG=en_US.UTF-8", "LC_MESSAGES=pt_BR.UTF-8"]);
        assert_eq!(messages_of(&locale), "pt_BR.UTF-8");
        // LANGUAGE is not LANG, and an empty LC_MESSAGES is none
        assert_eq!(messages_of(&lines(&["LANGUAGE=es", "LC_MESSAGES="])), "");
        assert_eq!(messages_of(&[]), "");
    }

    #[test]
    fn a_clean_locale_gets_the_lang_alone_and_an_old_one_is_overridden() {
        let lines = |all: &[&str]| all.iter().map(|line| line.to_string()).collect::<Vec<_>>();
        assert_eq!(request("en_US.UTF-8", &[]), ["LANG=en_US.UTF-8"]);
        assert_eq!(
            request("en_US.UTF-8", &lines(&["LANG=pt_BR.UTF-8"])),
            ["LANG=en_US.UTF-8"]
        );
        assert_eq!(
            request(
                "en_US.UTF-8",
                &lines(&["LANG=en_US.UTF-8", "LC_MESSAGES=pt_BR.UTF-8"])
            ),
            ["LANG=en_US.UTF-8", "LC_MESSAGES=en_US.UTF-8"]
        );
        // the service's own LANGUAGE from an earlier choice (pt_BR:pt) would beat the new LANG
        assert_eq!(
            request("en_US.UTF-8", &lines(&["LANG=pt_BR.UTF-8", "LANGUAGE=pt_BR:pt"])),
            ["LANG=en_US.UTF-8", "LANGUAGE=en_US.UTF-8"]
        );
        // already what is wanted: nothing more to send
        assert_eq!(
            request(
                "en_US.UTF-8",
                &lines(&["LANG=en_US.UTF-8", "LC_MESSAGES=en_US.UTF-8"])
            ),
            ["LANG=en_US.UTF-8"]
        );
    }
}
