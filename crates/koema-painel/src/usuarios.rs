//! The Usuários page, in the Sistema group after Energia: the session user's own account, which is
//! AccountsService's (the photo, the name, the login name and the type) and the system's `passwd`
//! (the password). It has no option cards and no file: the model is [`koema_shell::accounts`], and
//! the view of its own is `src/usuarios_view.rs`. What is of a system service is read and changed
//! in the service, nothing is written to `~/.config/koema/` (ADR 0008).
//!
//! `KOEMA_PASSWD` is the test seam of the password: the program the page runs instead of
//! `/usr/bin/passwd`. The tests always set it to a fake. The automatic login has two more:
//! `KOEMA_GREETD_CONFIG`, the file read instead of `/etc/greetd/koemaos.toml`, and
//! `KOEMA_AUTOLOGIN_HELPER`, the program run (with `on <user>` or `off`, no `pkexec`) instead of
//! `pkexec /usr/lib/koema/koema-painel-autologin`. The tests always set both.

use std::{ffi::OsString, path::PathBuf, process::Command};

use gettextrs::gettext;

use crate::Page;

pub const ID: &str = "usuarios";

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "system-users-symbolic",
        name: gettext("Usuários"),
        about: gettext("A sua conta, a sua senha e as outras contas deste computador."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}

/// The program that changes the password: `/usr/bin/passwd`, or the one `KOEMA_PASSWD` names.
pub fn passwd_program() -> OsString {
    std::env::var_os("KOEMA_PASSWD").unwrap_or_else(|| koema_shell::accounts::passwd::PASSWD.into())
}

/// The root helper `pkexec` runs for the automatic login (package `koema-painel`).
pub const AUTOLOGIN_HELPER: &str = "/usr/lib/koema/koema-painel-autologin";

/// greetd's file for the KoemaOS: `/etc/greetd/koemaos.toml`, or the one `KOEMA_GREETD_CONFIG` names.
pub fn greetd_file() -> PathBuf {
    std::env::var_os("KOEMA_GREETD_CONFIG").map_or_else(|| koema_autologin::GREETD_FILE.into(), PathBuf::from)
}

/// What the automatic login is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Autologin {
    /// There is no greetd file of the KoemaOS: the switch is dimmed (plain Arch, no `koemaos`).
    Absent,
    Off,
    /// On, for this login name.
    On(String),
}

/// The state, read from the (world-readable) file.
pub fn autologin_state() -> Autologin {
    match std::fs::read_to_string(greetd_file()) {
        Err(_) => Autologin::Absent,
        Ok(text) => koema_autologin::current_user(&text).map_or(Autologin::Off, Autologin::On),
    }
}

/// The command that switches the automatic login: `on <user>` or `off`.
pub fn autologin_command(action: &koema_autologin::Action) -> Command {
    let words: Vec<&str> = match action {
        koema_autologin::Action::On(user) => vec!["on", user],
        koema_autologin::Action::Off => vec!["off"],
    };
    match std::env::var_os("KOEMA_AUTOLOGIN_HELPER") {
        Some(helper) => {
            let mut command = Command::new(helper);
            command.args(words);
            command
        }
        None => {
            let mut command = Command::new("pkexec");
            command.arg(AUTOLOGIN_HELPER).args(words);
            command
        }
    }
}

/// What the page says of a helper that ended with `code` (`None`: it did not start or was killed).
/// 126 and 127 are `pkexec`'s own: the password window was closed, or the password was not accepted.
pub fn autologin_failure_text(code: Option<i32>) -> String {
    match code {
        Some(126 | 127) => gettext(
            "Não foi possível mudar o login automático: a senha de administrador não foi dada ou não foi aceita.",
        ),
        Some(3 | 4) => gettext(
            "Essa conta não pode entrar sozinha: só contas comuns, com um interpretador de comandos de verdade.",
        ),
        Some(8) => gettext(
            "Essa conta ainda não escolheu a senha dela. Entre nela uma vez pela tela de login, escolha a senha, e só então ligue o login automático.",
        ),
        Some(5) => gettext(
            "O login automático não está disponível: o arquivo de configuração do greetd do KoemaOS não existe.",
        ),
        Some(6) => gettext("O arquivo de configuração do greetd não é um arquivo comum e não foi mudado."),
        _ => gettext("Não foi possível gravar a configuração do login automático."),
    }
}

/// The sentence the page always says.
pub fn limit_text() -> String {
    gettext(
        "Isto não é uma barreira contra o terminal nem contra o navegador: quem sabe usá-los ainda consegue abrir ou instalar programas por eles. O controle serve para o dia a dia, não para impedir quem está decidido a dar a volta.",
    )
}

/// What the page says when the files of malcontent are not installed.
pub fn missing_text() -> String {
    gettext("O controle parental precisa do pacote malcontent, que não está instalado neste computador.")
}

pub fn unreadable_text() -> String {
    gettext("Não foi possível ler o controle parental desta conta. Por segurança, ela fica com o limite mais forte.")
}
