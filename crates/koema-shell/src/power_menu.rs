//! The power menu at the foot of the Ajustes rápidos and of the Menu Iniciar: suspend, restart and
//! power off, which are logind's to do, and lock and quit, which are Koema Comp's. Here is what the
//! row shows and what a click may ask; [`dbus`] speaks to logind.
//!
//! logind is asked beforehand whether each action is free. Only one that is free is offered:
//! nothing here ever makes the system ask a password.

pub mod dbus;

use gettextrs::gettext;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Locks the session: Koema Comp asks for it, as by its shortcut.
    Lock,
    Suspend,
    Restart,
    PowerOff,
    /// Ends the session: Koema Comp quits.
    Quit,
}

/// logind's, in the order of [`Service`].
pub const OF_LOGIND: [Action; 3] = [Action::Suspend, Action::Restart, Action::PowerOff];

/// logind's answer to whether an action may be done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Can {
    Free,
    /// It would ask an administrator's password.
    NeedsPassword,
    /// Not on this machine, forbidden, or held back by a program.
    No,
}

/// logind's word for it: only `yes` is free, `challenge` asks a password, and whatever else it
/// says (`no`, `na`, `inhibited`, or a word of a newer logind) is taken as no.
pub fn can(answer: &str) -> Can {
    match answer {
        "yes" => Can::Free,
        "challenge" => Can::NeedsPassword,
        _ => Can::No,
    }
}

/// What logind said of each of [`OF_LOGIND`]; `None` while it is not there.
pub type Service = Option<[Can; 3]>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonShown {
    pub action: Action,
    pub label: String,
    /// The icon's names, the first the icon theme has: not every theme has one for suspending.
    pub icons: &'static [&'static str],
    /// Whether a click does something; if not, `why`.
    pub sensitive: bool,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Whether logind is there: without it the whole row is dimmed, and says so.
    pub available: bool,
    pub why: String,
    pub buttons: Vec<ButtonShown>,
    pub error: Option<String>,
}

/// What Koema Comp does of the row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Session {
    /// Whether Koema Comp takes the request to quit; with one that does not, there is no button
    /// for it.
    pub can_quit: bool,
    /// Whether Koema Comp says a lock asked for will be answered; the button is dimmed otherwise.
    pub can_lock: bool,
}

/// What the row shows.
pub fn shown(service: Service, session: Session, error: Option<&str>) -> Shown {
    let button = |action: Action, can: Can| {
        let (label, icons): (_, &'static [&'static str]) = match action {
            Action::Lock => (gettext("Bloquear"), &["system-lock-screen-symbolic"]),
            Action::Suspend => (
                gettext("Suspender"),
                &[
                    "system-suspend-symbolic",
                    "weather-clear-night-symbolic",
                    "media-playback-pause-symbolic",
                ],
            ),
            Action::Restart => (gettext("Reiniciar"), &["system-reboot-symbolic"]),
            Action::PowerOff => (gettext("Desligar"), &["system-shutdown-symbolic"]),
            Action::Quit => (gettext("Sair"), &["system-log-out-symbolic"]),
        };
        let why = match (service.is_some(), can) {
            // the row says why
            (false, _) | (true, Can::Free) => String::new(),
            (true, Can::NeedsPassword) => gettext("Esta ação pede a senha de administrador"),
            (true, Can::No) => gettext("O sistema não permite esta ação agora"),
        };
        ButtonShown {
            action,
            label,
            icons,
            sensitive: service.is_some() && can == Can::Free,
            why,
        }
    };
    let of_logind = service.unwrap_or([Can::No; 3]);
    // Koema Comp's, whatever logind says: always there, so that the row keeps its buttons
    let lock = ButtonShown {
        sensitive: session.can_lock,
        why: match session.can_lock {
            true => String::new(),
            false => gettext("O bloqueio de tela não está disponível nesta sessão"),
        },
        ..button(Action::Lock, Can::Free)
    };
    let mut buttons = vec![lock];
    buttons.extend((OF_LOGIND.into_iter().zip(of_logind)).map(|(action, can)| button(action, can)));
    if session.can_quit {
        buttons.push(button(Action::Quit, Can::Free));
    }
    Shown {
        available: service.is_some(),
        why: match service {
            Some(_) => String::new(),
            None => gettext("O serviço de sessão (logind) não está rodando"),
        },
        buttons,
        error: error.map(|error| crate::notifications::cut(error, crate::network::MAX_ERROR)),
    }
}

/// Whether `action` may be asked for now: its button is there and takes a click.
pub fn allowed(service: Service, session: Session, action: Action) -> bool {
    (shown(service, session, None).buttons.iter()).any(|button| button.action == action && button.sensitive)
}

/// What is asked before `action` is done; nothing for one done at once. Suspending is undone by
/// a key; the others close what is open.
pub fn question(action: Action) -> Option<String> {
    match action {
        Action::Lock | Action::Suspend => None,
        Action::Restart => Some(gettext("Reiniciar agora?")),
        Action::PowerOff => Some(gettext("Desligar agora?")),
        Action::Quit => Some(gettext("Sair agora?")),
    }
}
