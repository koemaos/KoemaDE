//! "Dados dos widgets": the own account and the password change, fed what AccountsService and
//! `passwd` would say.

use koema_shell::accounts::{
    Kind, MAX_ERROR, MAX_NAME, absent_text, clean_name,
    passwd::{Heard, Outcome, Prompt, hear, weak_text},
    refusal_text,
};

#[test]
fn the_account_type_is_an_administrator_or_a_common_user() {
    assert_eq!(Kind::from_accounts(1), Kind::Administrator);
    assert_eq!(Kind::from_accounts(0), Kind::Standard);
    assert_eq!(
        Kind::from_accounts(7),
        Kind::Standard,
        "what is not an administrator is common"
    );
    assert_eq!(Kind::Administrator.name(), "Administrador");
    assert_eq!(Kind::Standard.name(), "Comum");
}

#[test]
fn a_real_name_is_plain_trimmed_and_cut() {
    assert_eq!(clean_name("  Maria Souza \n"), "Maria Souza");
    assert_eq!(
        clean_name("Maria\u{0}\u{7}\tSouza"),
        "MariaSouza",
        "no control characters"
    );
    assert_eq!(
        clean_name("Maria: Souza"),
        "Maria Souza",
        "usermod refuses a colon"
    );
    assert_eq!(clean_name("   "), "");
    assert_eq!(clean_name("João Conceição"), "João Conceição", "accents are kept");
    let long = "ã".repeat(MAX_NAME + 50);
    assert_eq!(clean_name(&long).chars().count(), MAX_NAME);
}

#[test]
fn each_question_passwd_asks_is_recognised() {
    assert_eq!(hear("Current password: "), Heard::Prompt(Prompt::Current));
    assert_eq!(hear("New password: "), Heard::Prompt(Prompt::New));
    assert_eq!(hear("Retype new password: "), Heard::Prompt(Prompt::Retype));
    // after an answer's own end of line, and in the older words
    assert_eq!(hear("\r\nNew password: "), Heard::Prompt(Prompt::New));
    assert_eq!(hear("(current) UNIX password: "), Heard::Prompt(Prompt::Current));
    assert_eq!(hear("Enter new UNIX password: "), Heard::Prompt(Prompt::New));
    assert_eq!(hear("Retype new UNIX password: "), Heard::Prompt(Prompt::Retype));
    // half of a line is not a question yet
    assert_eq!(hear("Current pass"), Heard::Nothing);
    assert_eq!(hear(""), Heard::Nothing);
    // a question of no kind it knows ends the change
    assert!(matches!(
        hear("Secret password: "),
        Heard::Done(Outcome::Failed(_))
    ));
}

#[test]
fn each_result_passwd_says_is_recognised() {
    let done = |text: &str| hear(text);
    assert_eq!(
        done("\r\npasswd: Authentication failure\r\npasswd: password unchanged\r\n"),
        Heard::Done(Outcome::WrongCurrent)
    );
    assert_eq!(
        done(
            "\r\nSorry, passwords do not match.\r\npasswd: Failed preliminary check by password service\r\n"
        ),
        Heard::Done(Outcome::Mismatch)
    );
    // the same password: the result, though it asks the new one again right after
    assert_eq!(
        done("\r\nThe password has not been changed.\r\nNew password: "),
        Heard::Done(Outcome::Unchanged)
    );
    assert_eq!(
        done("\r\npasswd: password updated successfully\r\n"),
        Heard::Done(Outcome::Changed)
    );
}

#[test]
fn a_weak_password_is_what_comes_after_bad_password() {
    assert_eq!(
        hear("\r\nBAD PASSWORD: The password is shorter than 8 characters\r\nNew password: "),
        Heard::Done(Outcome::Weak(
            "The password is shorter than 8 characters".to_owned()
        ))
    );
    // not complete until its line is
    assert_eq!(hear("BAD PASSWORD: The password is sh"), Heard::Nothing);
    // cut, as what comes from outside
    let long = format!("BAD PASSWORD: {}\r\n", "x".repeat(MAX_ERROR * 2));
    let Heard::Done(Outcome::Weak(why)) = hear(&long) else {
        panic!("weak");
    };
    assert!(why.chars().count() <= MAX_ERROR + 1, "{}", why.len());
}

#[test]
fn what_is_unknown_is_nothing_yet() {
    assert_eq!(hear("passwd: something nobody foresaw\r\n"), Heard::Nothing);
    assert_eq!(
        hear("passwd: Authentication failure"),
        Heard::Nothing,
        "its line is not complete"
    );
}

#[test]
fn every_outcome_has_plain_words_and_never_shows_a_control_character() {
    assert_eq!(Outcome::Changed.text(), "A senha foi trocada.");
    assert_eq!(Outcome::WrongCurrent.text(), "A senha atual não está certa.");
    assert_eq!(
        Outcome::Mismatch.text(),
        "A nova senha e a confirmação não são iguais."
    );
    assert_eq!(
        Outcome::Unchanged.text(),
        "A nova senha precisa ser diferente da atual."
    );
    assert_eq!(
        Outcome::Weak("The password is too simple".to_owned()).text(),
        "A senha foi recusada por ser fraca. (The password is too simple)"
    );
    assert_eq!(
        Outcome::Failed("no space left".to_owned()).text(),
        "Não foi possível trocar a senha. no space left"
    );
    assert_eq!(
        Outcome::Failed(String::new()).text(),
        "Não foi possível trocar a senha."
    );
    assert!(!Outcome::TimedOut.text().is_empty() && !Outcome::NotRun.text().is_empty());
    let Heard::Done(Outcome::Failed(line)) = hear("Weird\u{1b}[31m password: ") else {
        panic!("failed");
    };
    assert!(!line.contains('\u{1b}'), "{line:?}");
}

#[test]
fn the_service_texts_are_plain_and_cut() {
    assert_eq!(
        refusal_text("org.freedesktop.DBus.Error.AccessDenied", "polkit said no"),
        "Não foi possível mudar a conta: o sistema não autorizou."
    );
    let said = refusal_text(
        "org.freedesktop.Accounts.Error.Failed",
        &format!("a\n{}", "b".repeat(1000)),
    );
    assert!(
        !said.contains('\n') && said.chars().count() < MAX_ERROR + 60,
        "{said}"
    );
    assert!(said.starts_with("Não foi possível mudar a conta. a b"));
    assert_eq!(
        absent_text(),
        "O serviço de contas de usuários não está instalado ou não está rodando."
    );
}

#[test]
fn the_weak_reasons_are_told_in_portuguese() {
    for (english, portuguese) in [
        (
            "The password is shorter than 8 characters",
            "A senha tem menos de 8 caracteres.",
        ),
        (
            "The password contains less than 2 character classes",
            "A senha mistura menos de 2 tipos de caractere (letras, números, símbolos).",
        ),
        (
            "The password contains less than 1 digits",
            "A senha tem menos de 1 números.",
        ),
        (
            "The password contains less than 3 uppercase letters",
            "A senha tem menos de 3 letras maiúsculas.",
        ),
        (
            "The password contains less than 3 lowercase letters",
            "A senha tem menos de 3 letras minúsculas.",
        ),
        (
            "The password contains less than 1 non-alphanumeric characters",
            "A senha tem menos de 1 símbolos (como ! ou #).",
        ),
        (
            "The password contains monotonic sequence longer than 4 characters",
            "A senha tem uma sequência de mais de 4 caracteres (como abcd ou 1234).",
        ),
        (
            "The password contains more than 3 characters of the same class consecutively",
            "A senha tem mais de 3 caracteres do mesmo tipo em seguida.",
        ),
        (
            "The password contains more than 2 same characters consecutively",
            "A senha tem o mesmo caractere mais de 2 vezes em seguida.",
        ),
        (
            "The password is the same as the old one",
            "A nova senha é igual à atual.",
        ),
        (
            "The password is a palindrome",
            "A senha é igual lida de trás para frente.",
        ),
        (
            "The password differs with case changes only",
            "A senha só muda de maiúsculas para minúsculas em relação à atual.",
        ),
        (
            "The password is too similar to the old one",
            "A senha é parecida demais com a atual.",
        ),
        (
            "The password is just rotated old one",
            "A senha é parecida demais com a atual.",
        ),
        (
            "The password contains the user name in some form",
            "A senha tem o nome do usuário.",
        ),
        (
            "The password contains words from the real name of the user in some form",
            "A senha tem partes do nome da pessoa.",
        ),
        (
            "The password contains forbidden words in some form",
            "A senha tem palavras proibidas.",
        ),
        (
            "The password contains too few digits",
            "A senha tem poucos números.",
        ),
        (
            "The password contains too few uppercase letters",
            "A senha tem poucas letras maiúsculas.",
        ),
        (
            "The password contains too few lowercase letters",
            "A senha tem poucas letras minúsculas.",
        ),
        (
            "The password contains too few non-alphanumeric characters",
            "A senha tem poucos símbolos (como ! ou #).",
        ),
        ("The password is too short", "A senha é curta demais."),
        (
            "The password does not contain enough character classes",
            "A senha precisa misturar mais tipos de caractere (letras, números e símbolos).",
        ),
        (
            "The password contains too long of a monotonic character sequence",
            "A senha tem uma sequência longa demais (como abcd ou 1234).",
        ),
        (
            "The password contains too many characters of the same class consecutively",
            "A senha tem tipos de caractere iguais demais em seguida.",
        ),
        (
            "The password contains too many same characters consecutively",
            "A senha tem o mesmo caractere repetido demais em seguida.",
        ),
        (
            "The password fails the dictionary check",
            "A senha foi recusada pelo dicionário de senhas fracas.",
        ),
        ("No password supplied", "Nenhuma senha foi informada."),
        (
            "The password fails the dictionary check - it is based on a dictionary word",
            "A senha é parecida demais com uma palavra do dicionário.",
        ),
        (
            "The password fails the dictionary check - it is based on a (reversed) dictionary word",
            "A senha é uma palavra do dicionário escrita de trás para frente.",
        ),
        (
            "The password fails the dictionary check - it is based on your username",
            "A senha é parecida demais com o nome do usuário.",
        ),
        (
            "The password fails the dictionary check - it is too short",
            "A senha é curta demais.",
        ),
        (
            "The password fails the dictionary check - it is WAY too short",
            "A senha é curta demais.",
        ),
        (
            "The password fails the dictionary check - it is too simplistic/systematic",
            "A senha é simples demais ou segue um padrão.",
        ),
        (
            "The password fails the dictionary check - it is all whitespace",
            "A senha só tem espaços.",
        ),
        (
            "The password fails the dictionary check - it does not contain enough DIFFERENT characters",
            "A senha tem poucos caracteres diferentes.",
        ),
        (
            "The password fails the dictionary check - it is derived from your password entry",
            "A senha é parecida demais com os dados do usuário.",
        ),
    ] {
        assert_eq!(weak_text(english), portuguese, "{english}");
    }
    // What is not known keeps its English words, after a plain sentence.
    for odd in ["The password is shorter than x characters", "Something new"] {
        assert_eq!(
            weak_text(odd),
            format!("A senha foi recusada por ser fraca. ({odd})")
        );
    }
}
