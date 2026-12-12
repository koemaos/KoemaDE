//! What PAM says, through greetd, in the Koema's own sentences. PAM speaks English unless the
//! process of greetd has another language, so the known messages are matched by their English
//! text (the sentences of Linux-PAM 1.7: `pam_faillock`, `pam_unix`, `pam_pwquality`) and
//! the failures by the code greetd names; anything else is shown as it came, which is also how
//! a PAM that already speaks another language is shown.

use gettextrs::{gettext, ngettext};

/// The question of a `secret` or `visible` message, as the field's label.
pub fn prompt(text: &str) -> String {
    let asked = text.trim().trim_end_matches(':').trim();
    match asked {
        "Password" => gettext("Senha:"),
        "Current password" | "(current) UNIX password" => gettext("Senha atual:"),
        "New password" | "Enter new UNIX password" => gettext("Nova senha:"),
        "Retype new password" | "Retype new UNIX password" => gettext("Repita a nova senha:"),
        _ => text.trim().to_owned(),
    }
}

/// The text of an `info` or `error` message.
pub fn notice(text: &str) -> String {
    let said = text.trim();
    let number = |from: &str| {
        from.split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse::<u32>()
            .ok()
    };
    if let Some(failed) = said
        .strip_prefix("The account is locked due to ")
        .filter(|rest| rest.ends_with(" failed logins."))
        .and_then(number)
    {
        return ngettext(
            "A conta está travada por {n} tentativa de senha errada.",
            "A conta está travada por {n} tentativas de senha erradas.",
            failed,
        )
        .replace("{n}", &failed.to_string());
    }
    if let Some(minutes) = said
        .strip_prefix('(')
        .filter(|rest| rest.ends_with(" left to unlock)"))
        .and_then(number)
    {
        return ngettext(
            "Falta {n} minuto para destravar.",
            "Faltam {n} minutos para destravar.",
            minutes,
        )
        .replace("{n}", &minutes.to_string());
    }
    if let Some(days) = said
        .strip_prefix("Warning: your password will expire in ")
        .and_then(number)
    {
        return ngettext(
            "Atenção: a senha vence em {n} dia.",
            "Atenção: a senha vence em {n} dias.",
            days,
        )
        .replace("{n}", &days.to_string());
    }
    if let Some(reason) = said.strip_prefix("BAD PASSWORD: ") {
        // the reason is pam_pwquality's, in the language of the process of greetd
        return gettext("A senha nova é fraca demais. ({reason})").replace("{reason}", reason);
    }
    if said.starts_with("You are required to change your password immediately") {
        return gettext("A senha venceu: é preciso trocá-la agora.");
    }
    if let Some(user) = said.strip_prefix("Changing password for ") {
        let user = user.trim_end_matches('.');
        return gettext("Trocando a senha de {user}.").replace("{user}", user);
    }
    match said {
        "Your account has expired; please contact your system administrator." => {
            gettext("Esta conta expirou. Fale com o administrador do sistema.")
        }
        "You must choose a shorter password." => gettext("A senha nova é longa demais."),
        "You must choose a longer password." => gettext("A senha nova é curta demais."),
        "Password has been already used. Choose another." => {
            gettext("Essa senha já foi usada. Escolha outra.")
        }
        "No password has been supplied." => gettext("Nenhuma senha foi digitada."),
        "The password has not been changed." => gettext("A senha não foi trocada."),
        "Sorry, passwords do not match." => gettext("As duas digitações da senha nova não são iguais."),
        "Authentication failure" => gettext("Senha incorreta."),
        _ => said.to_owned(),
    }
}

/// What a failure greetd reports (`error`, whose description is `<pam function>: <CODE>`) says.
pub fn failure(description: &str) -> String {
    let code = description.rsplit(": ").next().unwrap_or(description);
    match code {
        "AUTH_ERR" => gettext("Senha incorreta."),
        "USER_UNKNOWN" => gettext("Usuário ou senha incorretos."),
        "MAXTRIES" => gettext("Tentativas demais. Espere um pouco e tente de novo."),
        "ACCT_EXPIRED" => gettext("Esta conta expirou. Fale com o administrador do sistema."),
        "CRED_EXPIRED" | "CRED_INSUFFICIENT" | "PERM_DENIED" => gettext("Esta conta não pode entrar agora."),
        "NEW_AUTHTOK_REQD" => gettext("A senha venceu e não pôde ser trocada."),
        "AUTHTOK_ERR" => gettext(
            "A senha nova foi recusada: é fraca demais, ou as duas digitações não são iguais. Tente de novo.",
        ),
        _ => description.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_questions_of_pam_are_the_labels_of_the_field() {
        assert_eq!(prompt("Password: "), "Senha:");
        assert_eq!(prompt("Current password: "), "Senha atual:");
        assert_eq!(prompt("New password: "), "Nova senha:");
        assert_eq!(prompt("Retype new password: "), "Repita a nova senha:");
        // as it came: a question of another PAM module, or of another language
        assert_eq!(prompt("Token: "), "Token:");
    }

    #[test]
    fn a_locked_account_says_how_many_failures_and_how_long_is_left() {
        assert_eq!(
            notice("The account is locked due to 3 failed logins."),
            "A conta está travada por 3 tentativas de senha erradas."
        );
        assert_eq!(
            notice("(15 minutes left to unlock)"),
            "Faltam 15 minutos para destravar."
        );
        assert_eq!(
            notice("(1 minute left to unlock)"),
            "Falta 1 minuto para destravar."
        );
    }

    #[test]
    fn an_expired_password_and_a_weak_new_one_are_said_in_the_koemas_words() {
        assert_eq!(
            notice("You are required to change your password immediately (administrator enforced)."),
            "A senha venceu: é preciso trocá-la agora."
        );
        assert_eq!(
            notice("You are required to change your password immediately (password expired)."),
            "A senha venceu: é preciso trocá-la agora."
        );
        assert_eq!(
            notice("Changing password for maria."),
            "Trocando a senha de maria."
        );
        assert_eq!(
            notice("BAD PASSWORD: The password is shorter than 8 characters"),
            "A senha nova é fraca demais. (The password is shorter than 8 characters)"
        );
        assert_eq!(
            failure("pam_chauthtok: AUTHTOK_ERR"),
            "A senha nova foi recusada: é fraca demais, ou as duas digitações não são iguais. Tente de novo."
        );
    }

    #[test]
    fn the_failures_by_their_code() {
        assert_eq!(failure("pam_authenticate: AUTH_ERR"), "Senha incorreta.");
        assert_eq!(
            failure("pam_acct_mgmt: ACCT_EXPIRED"),
            "Esta conta expirou. Fale com o administrador do sistema."
        );
    }

    #[test]
    fn what_is_not_known_is_shown_as_it_came() {
        assert_eq!(notice("  Something new.\n"), "Something new.");
        assert_eq!(notice("A conta está travada."), "A conta está travada.");
        assert_eq!(failure("session not active"), "session not active");
        assert_eq!(failure("pam_authenticate: STRANGE"), "pam_authenticate: STRANGE");
        // the number is missing: not a sentence of ours to make
        assert_eq!(
            notice("The account is locked due to many failed logins."),
            "The account is locked due to many failed logins."
        );
    }
}
