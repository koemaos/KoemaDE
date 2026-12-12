//! "Dados dos widgets": the pedido de senha de administrador, fed what polkitd asks and what
//! PAM says.

use std::collections::HashMap;

use glib::variant::ToVariant;
use koema_shell::polkit::{Request, failure_text, first_uid, in_koema, pam_text};

type Identity = (String, HashMap<String, glib::Variant>);

fn user(uid: u32) -> Identity {
    (
        "unix-user".to_owned(),
        HashMap::from([("uid".to_owned(), uid.to_variant())]),
    )
}

fn begin(icon: &str, message: &str, identities: Vec<Identity>) -> glib::Variant {
    (
        "org.freedesktop.policykit.exec",
        message,
        icon,
        HashMap::from([("program".to_owned(), "/usr/bin/true".to_owned())]),
        "cookie-1",
        identities,
    )
        .to_variant()
}

#[test]
fn a_request_is_read_from_what_polkitd_sends() {
    let group = (
        "unix-group".to_owned(),
        HashMap::from([("gid".to_owned(), 998u32.to_variant())]),
    );
    let request = Request::parse(&begin(
        "dialog-password",
        "Autenticar",
        vec![user(1000), group, user(1001)],
    ))
    .unwrap();
    assert_eq!(request.action_id, "org.freedesktop.policykit.exec");
    assert_eq!(request.message, "Autenticar");
    assert_eq!(request.icon.as_deref(), Some("dialog-password"));
    assert_eq!(
        request.details,
        [("program".to_owned(), "/usr/bin/true".to_owned())]
    );
    assert_eq!(request.cookie, "cookie-1");
    assert_eq!(request.uids, [1000, 1001], "only users, in polkitd's order");
    assert!(Request::parse(&("só um",).to_variant()).is_none());
}

#[test]
fn text_from_polkitd_is_plain_and_cut() {
    let long = "a".repeat(2000);
    let request = Request::parse(&begin("", &format!(" um\u{1b}[31m dois\n{long}"), vec![user(1)])).unwrap();
    assert!(
        request.message.starts_with("um [31m dois "),
        "{:?}",
        request.message
    );
    assert!(request.message.ends_with('…'));
    assert_eq!(
        request.message.chars().count(),
        koema_shell::polkit::MAX_MESSAGE + 1
    );
}

#[test]
fn an_icon_is_a_plain_name_or_none() {
    for icon in [
        "",
        "/etc/passwd",
        "../x",
        ".hidden",
        "a b",
        "ícone",
        &"a".repeat(101),
    ] {
        let request = Request::parse(&begin(icon, "m", vec![user(1)])).unwrap();
        assert_eq!(request.icon, None, "{icon:?}");
    }
}

#[test]
fn the_sessions_own_user_answers_first_when_listed() {
    assert_eq!(first_uid(&[0, 1000, 1001], 1000), Some(1000));
    assert_eq!(first_uid(&[0, 1001], 1000), Some(0), "else the first");
    assert_eq!(first_uid(&[], 1000), None);
}

#[test]
fn pam_words_are_said_in_the_users_language() {
    // no catalog here: the Koema's own words are in pt-BR, PAM's others stay as they came
    assert_eq!(pam_text("Password:"), "Senha");
    assert_eq!(pam_text("Password: "), "Senha");
    assert_eq!(
        pam_text("The account is locked due to 3 failed logins."),
        "A conta foi travada depois de 3 tentativas de entrada erradas."
    );
    assert_eq!(
        pam_text("(10 minutes left to unlock)"),
        "(10 minutos para destravar)"
    );
    assert_eq!(pam_text("(1 minute left to unlock)"), "(1 minuto para destravar)");
    assert_eq!(pam_text("Something PAM made up"), "Something PAM made up");
    // not a number: not the known text
    assert_eq!(
        pam_text("(many minutes left to unlock)"),
        "(many minutes left to unlock)"
    );
}

#[test]
fn pam_words_are_plain_and_cut() {
    assert_eq!(pam_text("\u{7}Oops\n"), "Oops");
    let long = pam_text(&"b".repeat(1000));
    assert_eq!(long.chars().count(), koema_shell::polkit::MAX_PAM + 1);
}

#[test]
fn a_failed_try_says_what_it_heard_or_that_the_password_is_wrong() {
    assert_eq!(failure_text(&[]), "A senha não está certa. Tente de novo.");
    let said = ["Conta travada".to_owned(), "(10 minutos)".to_owned()];
    assert_eq!(failure_text(&said), "Conta travada\n(10 minutos)");
}

#[test]
fn the_koemas_session_is_told_by_its_desktop() {
    assert!(in_koema(Some("Koema")));
    assert!(in_koema(Some("Koema:GNOME")));
    for desktops in [None, Some(""), Some("KDE"), Some("Koemas")] {
        assert!(!in_koema(desktops), "{desktops:?}");
    }
}
