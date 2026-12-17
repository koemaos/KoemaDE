//! The aviso de atualizações: the Koema Shell looks for updates some minutes after it starts and
//! then once a day (`RefreshCache` without force, then the list: PackageKit's own database, the
//! same list as the Atualizações page), and when the list has updates it has not told of, it
//! posts one Notificação of its own. It posts it as any app does, with `Notify` on the session
//! bus, so the server's rules hold for it as for the others (the Não perturbe sends it to the
//! Histórico) and it is the server that is asked, whoever it is; the click on it comes back as
//! `ActionInvoked`.
//!
//! The check is in the background (no password is asked for it); without PackageKit, or when it
//! refuses or fails, nothing is said but a line in the log.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use glib::{Variant, variant::ToVariant};

use super::{dbus::Source, notice_texts};
use crate::notifications::dbus::{NAME, PATH};

/// The icon of the Notificação (Adwaita's; the Aviso falls back to Breeze's name).
pub const ICON: &str = "software-update-available-symbolic";
/// The page of the Painel de Configurações the click opens.
pub const PAGE: &str = "atualizacoes";
/// How long `Notify` is waited for.
const TIMEOUT_MS: i32 = 2000;

/// When the Koema Shell looks.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// After the shell starts.
    pub first: Duration,
    /// Then, again and again.
    pub every: Duration,
}

impl Timing {
    /// About 5 minutes after the login, then once a day, as GNOME does.
    pub const DEFAULT: Self = Self {
        first: Duration::from_secs(5 * 60),
        every: Duration::from_secs(24 * 60 * 60),
    };
}

/// The watch on PackageKit. Dropping it stops the checks.
pub struct Notice(Rc<Inner>);

/// The file the Koema Shell keeps what it told of in: `$XDG_STATE_HOME/koema/`, else
/// `~/.local/state/koema/`. None without a home.
pub fn memory_path() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|state| !state.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(state.join("koema/atualizacoes-avisadas"))
}

struct Inner {
    source: Source,
    session: gio::DBusConnection,
    /// Runs when the Notificação is clicked: opens the Painel on the page.
    opener: Box<dyn Fn()>,
    /// A check was asked and its end is not seen yet.
    waiting: Cell<bool>,
    /// The ids of the updates the user was told of, kept in `memory` across logins: an update left
    /// alone is not told of again (decided by the owner, 2026-12-06), only new ones.
    announced: RefCell<BTreeSet<String>>,
    memory: Option<PathBuf>,
    /// The id the server gave the Notificação on screen or in the Histórico, 0 for none.
    shown: Cell<u32>,
    timer: RefCell<Option<glib::JoinHandle<()>>>,
    heard: RefCell<Option<gio::SignalSubscription>>,
}

impl Notice {
    /// [`Notice::start`], unless the `shell.toml` of the configuration folder `config` says
    /// `updates_notice = false`: then nothing is watched and PackageKit is never asked (a system
    /// that runs from an installation image has nothing to update).
    // shortcut: the key is read once, here: a change holds from the next login; follow the file as the clock's key is followed if anyone needs it at once
    pub fn start_if_wanted(
        config: &Path,
        session: &gio::DBusConnection,
        system: Option<&gio::DBusConnection>,
        timing: Timing,
        memory: Option<PathBuf>,
        opener: impl Fn() + 'static,
    ) -> Option<Self> {
        let shell = koema_config::load(config, &koema_config::shell::Shell::default()).config;
        (shell.updates_notice).then(|| Self::start(session, system, timing, memory, opener))
    }

    /// Starts watching PackageKit on `system` (none: nothing is ever looked for) and posting on
    /// `session`; `opener` is what the click on the Notificação does. What was told of is read
    /// from and kept in the file `memory` (none: only for this run).
    pub fn start(
        session: &gio::DBusConnection,
        system: Option<&gio::DBusConnection>,
        timing: Timing,
        memory: Option<PathBuf>,
        opener: impl Fn() + 'static,
    ) -> Self {
        let announced = (memory.as_ref())
            .and_then(|memory| std::fs::read_to_string(memory).ok())
            .map(|told| told.lines().map(str::to_owned).collect())
            .unwrap_or_default();
        let inner = Rc::new_cyclic(|weak: &std::rc::Weak<Inner>| {
            let source = Source::start(system, {
                let weak = weak.clone();
                move |source| {
                    if let Some(inner) = weak.upgrade() {
                        inner.listed(source);
                    }
                }
            });
            source.set_background(true);
            Inner {
                source,
                session: session.clone(),
                opener: Box::new(opener),
                waiting: Cell::default(),
                announced: RefCell::new(announced),
                memory,
                shown: Cell::default(),
                timer: RefCell::default(),
                heard: RefCell::default(),
            }
        });
        let weak = Rc::downgrade(&inner);
        let heard = session.subscribe_to_signal(
            None,
            Some(NAME),
            Some("ActionInvoked"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            {
                let weak = weak.clone();
                move |signal| {
                    let Some(inner) = weak.upgrade() else { return };
                    if let Some((id, key)) = signal.parameters.get::<(u32, String)>()
                        && id == inner.shown.get()
                        && key == "default"
                    {
                        (inner.opener)();
                    }
                }
            },
        );
        *inner.heard.borrow_mut() = Some(heard);
        let timer = glib::spawn_future_local(async move {
            let mut wait = timing.first;
            loop {
                glib::timeout_future(wait).await;
                let Some(inner) = weak.upgrade() else { return };
                inner.waiting.set(true);
                inner.source.check(false);
                wait = timing.every;
            }
        });
        *inner.timer.borrow_mut() = Some(timer);
        Self(inner)
    }
}

impl Notice {
    /// The id the server gave the Notificação last posted, once it answered; 0 before.
    pub fn shown(&self) -> u32 {
        self.0.shown.get()
    }
}

impl Drop for Notice {
    fn drop(&mut self) {
        if let Some(timer) = self.0.timer.take() {
            timer.abort();
        }
    }
}

impl Inner {
    /// The source said something changed: when it is the end of a check, tell of what is new.
    fn listed(self: &Rc<Self>, source: &Source) {
        if !self.waiting.get() || source.running().is_some() {
            return;
        }
        self.waiting.set(false);
        // absent, or the check failed (the source logged why): nothing to say
        let (Some(updates), None) = (source.updates(), source.error()) else {
            return;
        };
        let ids: BTreeSet<String> = updates.into_iter().map(|update| update.id).collect();
        let mut announced = self.announced.borrow_mut();
        if ids.is_empty() {
            if !announced.is_empty() {
                announced.clear();
                drop(announced);
                self.remember();
            }
            return;
        }
        if ids.is_subset(&announced) {
            return;
        }
        let before = announced.clone();
        // what is no longer listed was installed: forgotten, so the file does not grow
        *announced = ids.clone();
        drop(announced);
        self.remember();
        self.post(ids.len(), before);
    }

    /// Keeps what was told of in `memory`, written whole and then put in place.
    fn remember(&self) {
        let Some(memory) = &self.memory else { return };
        let told: String = self
            .announced
            .borrow()
            .iter()
            .map(|id| format!("{id}\n"))
            .collect();
        let partial = memory.with_extension("novo");
        let kept = memory
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&partial, told))
            .and_then(|()| std::fs::rename(&partial, memory));
        if let Err(error) = kept {
            eprintln!(
                "{} {}: {error}",
                gettext("Koema Shell: atualizações:"),
                memory.display()
            );
        }
    }

    /// Posts the Notificação for `count` updates, in the place of the one before if it is there.
    /// If the server cannot take it, `before` is what was told of, so the next check tries again.
    fn post(self: &Rc<Self>, count: usize, before: BTreeSet<String>) {
        let (summary, body) = notice_texts(count);
        let hints: HashMap<String, Variant> = HashMap::new();
        let args = (
            "Koema Shell",
            self.shown.get(),
            ICON,
            summary,
            body,
            vec!["default".to_owned(), gettext("Ver atualizações")],
            hints,
            -1i32,
        )
            .to_variant();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let told = this
                .session
                .call_future(
                    Some(NAME),
                    PATH,
                    NAME,
                    "Notify",
                    Some(&args),
                    None,
                    gio::DBusCallFlags::NO_AUTO_START,
                    TIMEOUT_MS,
                )
                .await
                .map(|reply| reply.get::<(u32,)>());
            match told {
                Ok(Some((id,))) => this.shown.set(id),
                Ok(None) => {}
                Err(error) => {
                    eprintln!("{} {error}", gettext("Koema Shell: atualizações:"));
                    *this.announced.borrow_mut() = before;
                    this.remember();
                }
            }
        });
    }
}
