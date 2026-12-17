//! The Koema's own polkit authentication agent: when a system service asks for an administrator's
//! password, the Koema Shell asks it in a window of its own and passes it to polkit's helper
//! ([`session`]), which checks it through PAM: the Koema never decides whether it is right.
//!
//! This file is the pure part: what polkitd asks ([`Request`]), who is asked, and PAM's words in
//! the user's language. The agent on the bus is [`dbus::Source`]; the helper is behind
//! [`Helper`], so that tests need no polkit.

use std::collections::HashMap;

use gettextrs::{dgettext, gettext, ngettext};

use crate::notifications::cut;

pub mod agent;
pub mod dbus;
pub mod session;

/// The most letters of each text that polkitd or PAM sends: it is all laid out as text.
pub const MAX_ACTION: usize = 200;
pub const MAX_MESSAGE: usize = 500;
pub const MAX_DETAIL: usize = 200;
pub const MAX_DETAILS: usize = 20;
pub const MAX_PAM: usize = 300;

/// What polkitd's `BeginAuthentication` asks, as plain, cut text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub action_id: String,
    /// What the action is, in the language the agent registered with.
    pub message: String,
    /// A plain icon name, or none.
    pub icon: Option<String>,
    /// The action's details (the program, the command line), by key.
    pub details: Vec<(String, String)>,
    /// What the helper is given to tell polkitd who answered; never shown.
    pub cookie: String,
    /// The administrators who may answer, in polkitd's order.
    pub uids: Vec<u32>,
}

type Identity = (String, HashMap<String, glib::Variant>);

impl Request {
    /// The arguments of `BeginAuthentication`, `(sssa{ss}sa(sa{sv}))`; `None` for anything else.
    /// Identities that are not users are left out.
    pub fn parse(args: &glib::Variant) -> Option<Self> {
        let (action_id, message, icon, details, cookie, identities) = args.get::<(
            String,
            String,
            String,
            HashMap<String, String>,
            String,
            Vec<Identity>,
        )>()?;
        let mut details: Vec<(String, String)> = (details.iter())
            .map(|(key, value)| (plain(key, MAX_DETAIL), plain(value, MAX_DETAIL)))
            .collect();
        details.sort();
        details.truncate(MAX_DETAILS);
        Some(Self {
            action_id: plain(&action_id, MAX_ACTION),
            message: own_words(&action_id).unwrap_or_else(|| plain(&message, MAX_MESSAGE)),
            icon: Some(icon).filter(|icon| safe_icon(icon)),
            details,
            cookie,
            uids: (identities.iter())
                .filter(|(kind, _)| kind == "unix-user")
                .filter_map(|(_, details)| details.get("uid")?.get::<u32>())
                .collect(),
        })
    }
}

/// The actions the Painel and the Koema Shell ask for themselves that polkitd words in English in a
/// Portuguese session, worded in the session's language by their `action_id` (never by the message).
/// polkitd words an action from the translations of the action's own policy file: `malcontent`'s says
/// `pt-BR` and polkitd looks for `pt_BR`, so the Controle parental asked in English, and NetworkManager's
/// has no Portuguese at all. Every other action keeps what polkitd sent.
fn own_words(action_id: &str) -> Option<String> {
    Some(match action_id {
        "com.endlessm.ParentalControls.AppFilter.ChangeAny" => {
            gettext("É preciso a senha de administrador para mudar os limites de outra conta.")
        }
        "com.endlessm.ParentalControls.AppFilter.ChangeOwn" => {
            gettext("É preciso a senha de administrador para mudar os limites da sua conta.")
        }
        "com.endlessm.ParentalControls.AppFilter.ReadAny" => {
            gettext("É preciso a senha de administrador para ver os limites de outra conta.")
        }
        "com.endlessm.ParentalControls.AppFilter.ReadOwn" => {
            gettext("É preciso a senha de administrador para ver os limites da sua conta.")
        }
        "org.freedesktop.NetworkManager.network-control" => {
            gettext("É preciso a senha de administrador para ligar ou desligar uma conexão de rede.")
        }
        "org.freedesktop.NetworkManager.settings.modify.own"
        | "org.freedesktop.NetworkManager.settings.modify.system" => {
            gettext("É preciso a senha de administrador para mudar uma conexão de rede.")
        }
        "org.freedesktop.NetworkManager.wifi.scan" => {
            gettext("É preciso a senha de administrador para procurar redes Wi-Fi.")
        }
        _ => return None,
    })
}

/// The user this session runs as.
pub fn own_uid() -> u32 {
    std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").expect("/proc is mounted"))
}

/// Who is asked first: `own` when polkitd lists it, else the first one.
pub fn first_uid(uids: &[u32], own: u32) -> Option<u32> {
    uids.iter()
        .copied()
        .find(|uid| *uid == own)
        .or(uids.first().copied())
}

/// Whether `desktops` (`XDG_CURRENT_DESKTOP`) is the Koema's session: Koema Comp sets it only there.
pub fn in_koema(desktops: Option<&str>) -> bool {
    desktops.is_some_and(|desktops| desktops.split(':').any(|desktop| desktop == "Koema"))
}

/// `text` from outside as one line of plain text: control characters become spaces, the ends
/// are trimmed, and it is cut to `most` letters.
fn plain(text: &str, most: usize) -> String {
    let line: String = (text.chars())
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect();
    cut(line.trim(), most)
}

/// Whether `icon` is a name the icon theme can be asked for: letters, digits and `-_.+` only,
/// so polkitd's caller cannot make the window look up a path.
fn safe_icon(icon: &str) -> bool {
    (1..=100).contains(&icon.len())
        && icon
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || "-_.+".contains(letter))
        && !icon.starts_with('.')
}

/// What PAM said, in the user's language, as plain text. The helper loads no translations: the
/// password's question, the locked account and the minutes left are done here, the rest by the
/// `Linux-PAM` catalog, and what it lacks is shown as it came.
pub fn pam_text(text: &str) -> String {
    let said = text.trim();
    let number = |before: &str, after: &str| -> Option<u32> {
        said.strip_prefix(before)?.strip_suffix(after)?.parse().ok()
    };
    let shown = if said == "Password:" {
        gettext("Senha")
    } else if let Some(count) = number("The account is locked due to ", " failed logins.") {
        // TRANSLATORS: PAM's "The account is locked due to {n} failed logins."; {n} is a number
        gettext("A conta foi travada depois de {n} tentativas de entrada erradas.")
            .replace("{n}", &count.to_string())
    } else if let Some(count) =
        number("(", " minutes left to unlock)").or(number("(", " minute left to unlock)"))
    {
        // TRANSLATORS: PAM's "({n} minutes left to unlock)", after a locked account; {n} is a number
        ngettext(
            "({n} minuto para destravar)",
            "({n} minutos para destravar)",
            count,
        )
        .replace("{n}", &count.to_string())
    } else {
        dgettext("Linux-PAM", text)
    };
    plain(&shown, MAX_PAM)
}

/// What a try that failed says: its own errors and information, or, as a wrong password brings
/// none, words of the Koema's own.
pub fn failure_text(said: &[String]) -> String {
    if said.is_empty() {
        gettext("A senha não está certa. Tente de novo.")
    } else {
        said.join("\n")
    }
}

/// What the helper says during a try, in its order.
pub use session::Event;

/// One try, as the agent holds it: the same two things [`session::Session`] does.
pub trait Conversation {
    /// Answers the last [`Event::Request`], then erases `answer`.
    fn respond(&self, answer: &mut String);
    /// Ends the try.
    fn cancel(&self);
}

impl Conversation for session::Session {
    fn respond(&self, answer: &mut String) {
        session::Session::respond(self, answer);
    }
    fn cancel(&self) {
        session::Session::cancel(self);
    }
}

/// Where tries come from: polkit's helper, or a script in a test.
pub trait Helper {
    /// Starts a try for `uid` and `cookie`, `event` called with what the helper says on this
    /// thread's main context; `None` when it cannot be started.
    fn start(&self, uid: u32, cookie: &str, event: Box<dyn Fn(Event)>) -> Option<Box<dyn Conversation>>;
}

/// The real helper, through `libpolkit-agent-1`.
pub struct Polkit;

impl Helper for Polkit {
    fn start(&self, uid: u32, cookie: &str, event: Box<dyn Fn(Event)>) -> Option<Box<dyn Conversation>> {
        let session = session::Session::start(uid, cookie, event)?;
        Some(Box::new(session))
    }
}

/// Who an account is, as the window names a user to type for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub login: String,
    /// The real name in the passwd database (its first comment field), when it has one.
    pub name: Option<String>,
}

impl Account {
    /// The name shown: "Real Name (login)", or the login alone.
    pub fn shown(&self) -> String {
        match &self.name {
            Some(name) => format!("{name} ({})", self.login),
            None => self.login.clone(),
        }
    }
}

/// The account `uid` in `passwd`, a copy of `/etc/passwd`; a uid it lacks is shown as `#uid`.
pub fn account_in(passwd: &str, uid: u32) -> Account {
    let fields = passwd.lines().map(|line| line.split(':').collect::<Vec<_>>());
    let found = fields
        .into_iter()
        .find(|f| f.len() > 4 && f[2].parse() == Ok(uid));
    match found {
        Some(f) => Account {
            login: plain(f[0], 100),
            name: Some(plain(f[4].split(',').next().unwrap_or_default(), 100))
                .filter(|name| !name.is_empty() && name != f[0]),
        },
        None => Account {
            login: format!("#{uid}"),
            name: None,
        },
    }
}

/// The account `uid` of this machine, read from `/etc/passwd` (read only).
pub fn account(uid: u32) -> Account {
    account_in(&std::fs::read_to_string("/etc/passwd").unwrap_or_default(), uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_are_named_by_their_real_name_and_login() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\nana:x:1000:1000:Ana Souza,,,:/home/ana:/bin/fish\n";
        assert_eq!(account_in(passwd, 1000).shown(), "Ana Souza (ana)");
        assert_eq!(account_in(passwd, 0).shown(), "root");
        assert_eq!(account_in(passwd, 7).shown(), "#7");
    }
}
