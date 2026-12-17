//! Idleness: Koema Comp counts the `[idle]` times itself (see [`State::tick_session`]): after
//! `lock_after` seconds with nobody at the computer the session locks and the monitors go off, and
//! after `suspend_on_battery_after` the computer suspends if it is on battery. An app may keep the
//! screen on while its surface is on a monitor (`zwp-idle-inhibit-v1`) or over D-Bus
//! (`org.freedesktop.ScreenSaver`, see `screensaver.rs`): the times do not run then. Apps are
//! told when the user has done nothing for the time they ask (`ext-idle-notify-v1`).

use std::time::{Duration, Instant};

use smithay::{
    reexports::{
        calloop::LoopHandle,
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    wayland::{
        idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState},
        idle_notify::{IdleNotifierHandler, IdleNotifierState},
    },
};

use crate::{
    State,
    handlers::{compositor::root_surface, xdg_shell::window_for},
};

pub(crate) struct Idle {
    notifier: IdleNotifierState<State>,
    _inhibit: IdleInhibitManagerState,
    /// The surfaces whose apps asked for the screen to be kept on.
    inhibitors: Vec<WlSurface>,
    /// Apps hold the screen on over D-Bus (see [`crate::screensaver`]).
    pub(crate) dbus_inhibited: bool,
    /// Keeps the `org.freedesktop.ScreenSaver` thread alive.
    pub(crate) screensaver: Option<crate::screensaver::Link>,
    /// The user did something since the last dispatch.
    active: bool,
    /// When the user last did something, or an app last held the screen on.
    last_activity: Instant,
    /// An app holds the screen on now.
    inhibited: bool,
    /// The times that ran out since `last_activity`.
    lock_done: bool,
    suspend_done: bool,
}

impl State {
    /// Gives Koema Comp its event loop, for its own timers, and with it the idleness protocols:
    /// their timers run on the loop.
    pub fn set_loop_handle(&mut self, handle: LoopHandle<'static, State>) {
        self.idle = Some(Idle {
            notifier: IdleNotifierState::new(&self.display_handle, handle.clone()),
            _inhibit: IdleInhibitManagerState::new::<State>(&self.display_handle),
            inhibitors: Vec::new(),
            dbus_inhibited: false,
            screensaver: None,
            active: false,
            last_activity: Instant::now(),
            inhibited: false,
            lock_done: false,
            suspend_done: false,
        });
        self.watch_clipboard(&handle);
        self.loop_handle = Some(handle);
    }

    /// The user pressed, moved or touched something. What Koema Comp does by itself (a pointer
    /// told again where it is when a window appears under it) is not activity.
    pub(crate) fn note_activity(&mut self) {
        if let Some(idle) = &mut self.idle {
            idle.active = true;
        }
    }

    /// Turns every monitor off: nothing is drawn and no app is asked for frames, until the user
    /// presses, moves or touches something. Not in the window mode, whose screen is the host's.
    pub fn power_off_monitors(&mut self) -> Result<(), String> {
        if self.window_mode {
            return Err("there is no monitor to turn off in the window mode".into());
        }
        self.monitors_off = true;
        Ok(())
    }

    /// Turns the monitors on again, all of each drawn.
    pub fn power_on_monitors(&mut self) {
        if std::mem::take(&mut self.monitors_off) {
            self.redraw_queued = true;
        }
    }

    /// The `[idle]` times of the koema-comp.toml in force.
    pub fn idle_times(&self) -> koema_config::koema_comp::Idle {
        self.config.idle
    }

    pub fn monitors_off(&self) -> bool {
        self.monitors_off
    }

    /// After each dispatch: whether an app holds the screen on now, and the activity noted.
    /// Once here, not at each event: every call sets each idleness timer again.
    pub(crate) fn refresh_idle(&mut self) {
        let Some(idle) = &self.idle else {
            return;
        };
        // locked, no window is on a monitor: the screen goes off behind the lock screen
        let inhibited = !self.is_locked()
            && (idle.dbus_inhibited
                || idle
                    .inhibitors
                    .iter()
                    .any(|surface| surface.is_alive() && self.is_on_a_monitor(surface)));
        let seat = self.seat.clone();
        let idle = self.idle.as_mut().unwrap();
        idle.inhibitors.retain(|surface| surface.is_alive());
        // not with the monitors off: Smithay tells an idle program "resumed" when a request
        // starts, and a video starting by itself would turn the screen on
        if !self.monitors_off {
            idle.notifier.set_is_inhibited(inhibited);
        }
        idle.inhibited = inhibited;
        if std::mem::take(&mut idle.active) {
            idle.notifier.notify_activity(&seat);
            idle.last_activity = Instant::now();
            idle.lock_done = false;
            idle.suspend_done = false;
        }
    }

    /// Once a second in the real session, with `now` passed in so the tests control time: the
    /// lock screen is reaped, a sleep that waited too long goes on, and the `[idle]` times run.
    /// Without a lock screen to start, the computer neither goes dark nor suspends unlocked.
    pub fn tick_session(&mut self, now: Instant) {
        self.reap_locker();
        self.release_sleep_when_due(now);
        let times = self.config.idle;
        let can_lock = self.can_lock();
        let Some(idle) = self.idle.as_mut().filter(|_| can_lock) else {
            return;
        };
        if idle.inhibited {
            idle.last_activity = now;
        }
        let idle_for = now.saturating_duration_since(idle.last_activity);
        let after = |seconds: u32| seconds > 0 && idle_for >= Duration::from_secs(seconds.into());
        let lock = after(times.lock_after) && !std::mem::replace(&mut idle.lock_done, true);
        let suspend =
            after(times.suspend_on_battery_after) && !std::mem::replace(&mut idle.suspend_done, true);
        if lock {
            self.ask_for_lock();
            let _ = self.power_off_monitors();
        }
        if suspend {
            self.suspend_on_battery();
        }
    }

    /// `surface` is shown: of a layer surface, or of a window that is not minimised, is in an
    /// Área de Trabalho shown and is not behind another window in fullscreen.
    // shortcut: a window wholly covered by ordinary windows still counts; upgrade if an app
    // kept the screen on from behind
    fn is_on_a_monitor(&self, surface: &WlSurface) -> bool {
        let root = root_surface(surface);
        if self.layer_for(&root).is_some() {
            return true;
        }
        let Some(window) = window_for(&self.space, &root) else {
            return false;
        };
        self.output_of(&window)
            .and_then(|output| self.fullscreen_on(&output))
            .is_none_or(|front| front == window)
    }
}

impl IdleNotifierHandler for State {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        // the global that leads here is created with it
        &mut self
            .idle
            .as_mut()
            .expect("idleness protocols without a loop")
            .notifier
    }
}

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        if let Some(idle) = &mut self.idle {
            idle.inhibitors.push(surface);
        }
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        if let Some(idle) = &mut self.idle {
            idle.inhibitors.retain(|held| *held != surface);
        }
    }
}
