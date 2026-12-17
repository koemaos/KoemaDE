//! The session user's own account: what the Painel's Usuários page shows of it and changes. The
//! name, the photo and the account type are AccountsService's ([`dbus`]); the password is changed
//! by the system's own `passwd` ([`passwd`]), driven in a pseudo-terminal as GNOME does. What the
//! services say is shown as plain text, cut: it comes from outside.

use std::path::PathBuf;

use gettextrs::gettext;

use crate::notifications::cut;

pub mod dbus;
pub mod hash;
pub mod parental;
pub mod passwd;
pub mod users;

/// The Painel de Configurações' page of the accounts, which the Menu Iniciar's user opens.
pub const PAGE: &str = "usuarios";
/// The most letters of an error shown: it comes from the service.
pub const MAX_ERROR: usize = 200;
/// The most letters of a real name.
pub const MAX_NAME: usize = 120;
/// The side of the photo AccountsService is given, in pixels.
pub const PHOTO_SIDE: i32 = 256;

/// What AccountsService calls the kind of an account (`AccountType`): 1 is an administrator,
/// which on Arch is being in the group `wheel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Standard,
    Administrator,
}

impl Kind {
    pub fn from_accounts(kind: i32) -> Self {
        if kind == 1 {
            Self::Administrator
        } else {
            Self::Standard
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Standard => gettext("Comum"),
            Self::Administrator => gettext("Administrador"),
        }
    }
}

/// The own account, as AccountsService has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The login name, which this does not change.
    pub user_name: String,
    pub real_name: String,
    /// The photo's file, if the account has one.
    pub icon_file: Option<PathBuf>,
    pub kind: Kind,
}

/// The uid of this session's user, whose account the page shows.
pub fn own_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// A real name as it is saved: no control characters and no `:` (which `usermod -c` refuses),
/// trimmed, and at most [`MAX_NAME`] letters.
pub fn clean_name(typed: &str) -> String {
    let kept: String = typed.chars().filter(|c| !c.is_control() && *c != ':').collect();
    kept.trim().chars().take(MAX_NAME).collect()
}

/// Why the account card is dimmed when AccountsService is not there.
pub fn absent_text() -> String {
    gettext("O serviço de contas de usuários não está instalado ou não está rodando.")
}

/// What the page says when the service refuses or fails to change the account: `name` is the
/// error's name (`org.freedesktop.DBus.Error.AccessDenied` when the policy said no) and `reason`
/// the service's own words, which only an error that is not a "no" repeats.
pub fn refusal_text(name: &str, reason: &str) -> String {
    if matches!(
        name,
        "org.freedesktop.DBus.Error.AccessDenied" | "org.freedesktop.Accounts.Error.PermissionDenied"
    ) {
        return gettext("Não foi possível mudar a conta: o sistema não autorizou.");
    }
    let reason = cut(&reason.replace(['\n', '\r'], " "), MAX_ERROR);
    gettext("Não foi possível mudar a conta. {reason}").replace("{reason}", &reason)
}

/// What the page says of a photo that cannot be used.
pub fn photo_text() -> String {
    gettext("Não foi possível usar essa imagem como foto.")
}

/// An account of the computer, as the list of the Usuários page has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The account's object in AccountsService.
    pub path: String,
    pub uid: u64,
    pub account: Account,
}

impl Listed {
    pub fn is_administrator(&self) -> bool {
        self.account.kind == Kind::Administrator
    }
}

fn sole_administrator(list: &[Listed], account: &Listed) -> bool {
    account.is_administrator() && list.iter().filter(|other| other.is_administrator()).count() == 1
}

/// Why `account` of `list` cannot be deleted: it is the session's own (`own`, a uid) or the last
/// administrator. `None` when it can.
pub fn delete_block(list: &[Listed], account: &Listed, own: u32) -> Option<String> {
    if account.uid == u64::from(own) {
        Some(gettext("A sua própria conta não pode ser apagada."))
    } else if sole_administrator(list, account) {
        Some(gettext("É a única conta de administrador: não pode ser apagada."))
    } else {
        None
    }
}

/// Why `account` of `list` cannot become a common account: it is the last administrator (the
/// group `wheel` is who may ask for a password). `None` when it can.
pub fn demote_block(list: &[Listed], account: &Listed) -> Option<String> {
    sole_administrator(list, account)
        .then(|| gettext("É a única conta de administrador: precisa continuar sendo."))
}

/// A login name as AccountsService takes it (the same shape the automatic login's helper takes).
pub fn valid_login(name: &str) -> bool {
    koema_autologin::valid_login(name)
}

/// What the page says when the account was made but the initial password could not be set (the
/// account then asks for one at the first login).
pub fn password_failed_text() -> String {
    gettext("A conta foi criada, mas a senha não pôde ser definida: ela será pedida no primeiro login.")
}
