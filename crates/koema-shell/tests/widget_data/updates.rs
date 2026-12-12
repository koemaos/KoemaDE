//! "Dados dos widgets": the Atualizações page's words, from what PackageKit would say.

use koema_shell::updates::{
    Activity, Outcome, Running, Update, absent_text, call_failure_text, error_text, exit_text, header_text,
    outcome_text, package_name, restarts_computer, running_text, size_text, total_size,
};

fn update(size: Option<u64>) -> Update {
    Update::from_id("koema-a;2.0-1;x86_64;extra", size).unwrap()
}

#[test]
fn a_package_id_is_name_version_architecture_and_repository() {
    let update = update(Some(10));
    assert_eq!(
        (
            update.name.as_str(),
            update.version.as_str(),
            update.repo.as_str()
        ),
        ("koema-a", "2.0-1", "extra")
    );
    assert_eq!(
        update.id, "koema-a;2.0-1;x86_64;extra",
        "kept as said, for the update"
    );
    // not four fields, or no name: no update
    for id in [
        "koema-a;2.0",
        "koema-a;2.0;x86_64",
        ";2.0;x86_64;extra",
        "a;b;c;d;e",
        "",
    ] {
        assert_eq!(Update::from_id(id, None), None, "{id:?}");
    }
    assert_eq!(
        package_name("koema-a;2.0-1;x86_64;extra").as_deref(),
        Some("koema-a")
    );
    assert_eq!(package_name(""), None);
}

#[test]
fn text_from_the_service_is_plain_and_cut() {
    let long = "x".repeat(300);
    let update = Update::from_id(&format!("{long};1\n2\u{7};x86_64;re\tpo"), None).unwrap();
    assert_eq!(
        update.name.chars().count(),
        101,
        "a hundred letters and the ellipsis"
    );
    assert!(update.name.ends_with('…'));
    assert_eq!(update.version, "1 2 ", "no control character on a line");
    assert_eq!(update.repo, "re po");
    assert_eq!(
        update.id.chars().count(),
        300 + ";1\n2\u{7};x86_64;re\tpo".chars().count()
    );
}

#[test]
fn an_error_code_is_said_in_plain_words() {
    let text = |code| error_text(code);
    assert_eq!(
        text(2),
        "Sem conexão com a internet. Confira a rede e tente de novo."
    );
    assert_eq!(text(10), text(43), "a download that failed, either way");
    assert!(text(10).starts_with("Não foi possível baixar os pacotes."));
    assert_eq!(text(48), "O sistema não autorizou.");
    for locked in [26, 66, 67] {
        assert!(text(locked).contains("pacman"), "{locked}");
    }
    for signature in [5, 30, 31, 40, 50, 51] {
        assert!(
            text(signature).starts_with("Um pacote não tem uma assinatura confiável"),
            "{signature}"
        );
    }
    assert_eq!(text(46), "Não há espaço livre no disco para atualizar.");
    assert_eq!(text(17), "Foi cancelado.");
    // anything else: the transaction failed, nothing of the service's own
    for other in [0, 4, 16, 58, 999] {
        assert_eq!(
            text(other),
            "Não foi possível terminar. Tente de novo.",
            "{other}"
        );
    }
}

#[test]
fn the_exit_and_the_dbus_error_of_a_call_have_words_too() {
    assert_eq!(exit_text(3), "Foi cancelado.");
    assert_eq!(exit_text(8), error_text(30), "untrusted");
    assert_eq!(exit_text(2), error_text(0));
    for refused in [
        "org.freedesktop.PackageKit.Transaction.RefusedByPolicy",
        "org.freedesktop.PackageKit.Transaction.Denied",
        "org.freedesktop.DBus.Error.AccessDenied",
    ] {
        assert_eq!(
            call_failure_text(refused),
            "O sistema não autorizou.",
            "{refused}"
        );
    }
    assert_eq!(
        call_failure_text("org.freedesktop.DBus.Error.NoReply"),
        error_text(0)
    );
    assert_eq!(call_failure_text(""), error_text(0));
}

#[test]
fn a_size_is_in_decimal_units_with_a_decimal_comma() {
    for (bytes, text) in [
        (0, "0 B"),
        (950, "950 B"),
        (1_500, "1,5 kB"),
        (12_000, "12 kB"),
        (999_400, "999 kB"),
        (999_500, "1,0 MB"),
        (112_400_000, "112 MB"),
        (2_345_000_000, "2,3 GB"),
        (u64::MAX, "18446744074 GB"),
    ] {
        assert_eq!(size_text(bytes), text, "{bytes}");
    }
}

#[test]
fn the_header_says_updated_or_how_many_and_how_big() {
    assert_eq!(header_text(0, None), "O sistema está atualizado");
    assert_eq!(header_text(0, Some(5)), "O sistema está atualizado");
    assert_eq!(header_text(1, Some(1_500)), "1 atualização · 1,5 kB");
    assert_eq!(header_text(3, Some(112_400_000)), "3 atualizações · 112 MB");
    assert_eq!(
        header_text(2, None),
        "2 atualizações",
        "no size when the backend gives none"
    );
    // the sum: the sizes given, saturating; none given, none
    assert_eq!(
        total_size(&[update(Some(1)), update(None), update(Some(2))]),
        Some(3)
    );
    assert_eq!(total_size(&[update(None)]), None);
    assert_eq!(
        total_size(&[update(Some(u64::MAX)), update(Some(5))]),
        Some(u64::MAX)
    );
    assert_eq!(total_size(&[]), None);
}

#[test]
fn what_is_happening_is_searching_downloading_or_installing() {
    use Activity::*;
    // a search is a search, whatever PackageKit's status says
    for status in [0, 7, 8, 21, 9] {
        assert_eq!(Activity::from_status(false, status), Searching, "{status}");
    }
    for (status, activity) in [
        (8, Downloading),
        (20, Downloading),
        (25, Downloading),
        (9, Installing),
        (10, Installing),
        (16, Installing),
        (36, Installing),
        (1, Preparing),
        (13, Preparing),
        (14, Preparing),
    ] {
        assert_eq!(Activity::from_status(true, status), activity, "{status}");
    }
    let running = |activity, package: Option<&str>| Running {
        activity,
        percentage: Some(5),
        package: package.map(str::to_owned),
    };
    assert_eq!(
        running_text(&running(Downloading, Some("koema-a"))),
        "Baixando · koema-a"
    );
    assert_eq!(running_text(&running(Installing, None)), "Instalando");
    assert_eq!(running_text(&running(Searching, None)), "Procurando atualizações");
    assert_eq!(running_text(&running(Preparing, None)), "Preparando");
}

#[test]
fn the_result_and_the_restart_have_their_words() {
    assert_eq!(
        outcome_text(&Outcome::Updated { restart: false }),
        "O sistema foi atualizado."
    );
    assert_eq!(
        outcome_text(&Outcome::Updated { restart: true }),
        "O sistema foi atualizado. Reinicie o computador para terminar."
    );
    assert_eq!(
        outcome_text(&Outcome::Failed("Deu errado.".to_owned())),
        "Deu errado."
    );
    // `system` and `security-system` ask for the computer; the application and the session do not
    assert!([4, 6].into_iter().all(restarts_computer));
    assert!([0, 1, 2, 3, 5].into_iter().all(|kind| !restarts_computer(kind)));
    assert!(absent_text().starts_with("O serviço de atualizações"));
}

/// PackageKit upgrades what `pacman.conf` holds back, so the page reads it itself.
#[test]
fn the_packages_pacman_conf_holds_back_are_read_from_its_options() {
    use koema_shell::updates::{held, held_text};
    let conf = "\
#IgnorePkg   = linux
[options]
HoldPkg     = pacman glibc
IgnorePkg   = linux nvidia # kept for now
IgnoreGroup=gnome
#IgnorePkg = mesa
Include = /etc/pacman.d/outro

[core]
IgnorePkg = not-an-option
Include = /etc/pacman.d/mirrorlist
";
    assert_eq!(held(conf), ["linux", "nvidia", "gnome"]);
    assert!(held("[options]\nHoldPkg = pacman\n").is_empty());
    assert!(held("").is_empty());
    let text = held_text(&held(conf));
    assert!(
        text.contains("linux, nvidia, gnome") && text.contains("sudo pacman -Syu"),
        "{text}"
    );
}

#[test]
fn the_notice_says_how_many_updates_wait() {
    assert_eq!(
        koema_shell::updates::notice_texts(1),
        ("Atualizações disponíveis".to_owned(), "1 atualização".to_owned())
    );
    assert_eq!(koema_shell::updates::notice_texts(3).1, "3 atualizações");
}
