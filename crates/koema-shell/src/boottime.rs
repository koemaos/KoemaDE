//! The clock that goes on while the machine sleeps (`CLOCK_BOOTTIME`), and an alarm on it. GLib's
//! timeouts and `Instant` run on the monotonic clock, which stops in sleep: a timer set for five
//! minutes then would ring five minutes after the wake, however long the machine slept. The
//! timer, the stopwatch and the Pomodoro ([`crate::timer`]) count on this one instead, as an
//! instant, and wake on an alarm set to it, which rings as soon as the machine wakes if the
//! instant went by in sleep. It does not wake a sleeping machine.
//!
//! Both are for the main thread, on GLib's main loop.
//!
//! A test cannot wait half an hour for a timer, and the Shell it runs is a program of its own, so
//! the clock can be moved from outside: when `KOEMA_BOOTTIME_SKEW` names a file, the
//! milliseconds in it are added to [`now`] and taken off the instants an [`Alarm`] is set to, and
//! [`watch_skew`] tells when the file changes. Without the variable, which is every real
//! session, nothing of this is there.

use std::{
    os::fd::{AsRawFd, OwnedFd},
    path::Path,
    rc::Rc,
    time::Duration,
};

use rustix::time::{
    ClockId, Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, clock_gettime,
    timerfd_create, timerfd_settime,
};

/// The variable that names the file a test moves the clock with.
pub const SKEW_VAR: &str = "KOEMA_BOOTTIME_SKEW";

/// The milliseconds `file` holds as a time; none, or what is not a number, is no time.
pub fn read_skew(file: &Path) -> Duration {
    (std::fs::read_to_string(file).ok())
        .and_then(|text| text.trim().parse::<u64>().ok())
        .map_or(Duration::ZERO, Duration::from_millis)
}

/// How far a test moved the clock; none in a real session.
pub fn skew() -> Duration {
    std::env::var_os(SKEW_VAR).map_or(Duration::ZERO, |file| read_skew(Path::new(&file)))
}

/// The time since the machine booted, sleep included. Any instant given to [`crate::timer`] is
/// on this clock.
pub fn now() -> Duration {
    let time = clock_gettime(ClockId::Boottime);
    Duration::new(time.tv_sec.max(0) as u64, time.tv_nsec as u32) + skew()
}

/// Calls `changed`, on the main loop, each time a test moves the clock; none in a real session.
/// The monitor goes when the value does.
pub fn watch_skew(changed: impl Fn() + 'static) -> Option<gio::FileMonitor> {
    use gio::prelude::{FileExt, FileMonitorExt};
    let file = std::env::var_os(SKEW_VAR)?;
    let monitor = gio::File::for_path(file)
        .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
        .ok()?;
    monitor.connect_changed(move |_, _, _, _| changed());
    Some(monitor)
}

/// One alarm, at an instant on [`now`]'s clock. The interface keeps one for the next instant a
/// timer or a Pomodoro is due ([`crate::timer::Timer::deadline`]) and sets it again after each
/// change; what rings it is the main loop. Dropping it turns it off.
pub struct Alarm {
    timer: Rc<OwnedFd>,
    source: Option<glib::SourceId>,
}

impl Alarm {
    /// Not set: `rings` is called, on the main loop, each time it rings.
    pub fn new(rings: impl Fn() + 'static) -> Self {
        let timer = Rc::new(
            timerfd_create(
                TimerfdClockId::Boottime,
                TimerfdFlags::NONBLOCK | TimerfdFlags::CLOEXEC,
            )
            .expect("Linux has timerfd"),
        );
        let watched = timer.clone();
        let source = glib_unix::unix_fd_add_local(timer.as_raw_fd(), glib::IOCondition::IN, move |_, _| {
            // the count of rings, which also tells the descriptor it was heard
            let _ = rustix::io::read(&*watched, &mut [0; 8]);
            rings();
            glib::ControlFlow::Continue
        });
        Self {
            timer,
            source: Some(source),
        }
    }

    /// Rings once at `at`, instead of any instant set before; at once if it has passed. `None`
    /// turns it off.
    pub fn set(&self, at: Option<Duration>) {
        // the instant is on the moved clock; the descriptor's is on the real one
        let at = at.map(|at| at.saturating_sub(skew()));
        let at = at.map_or(
            // all zero is how a timerfd is turned off
            Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            },
            |at| Timespec {
                tv_sec: at.as_secs() as i64,
                // an instant of zero would turn it off
                tv_nsec: i64::from(at.subsec_nanos()).max(i64::from(at.is_zero())),
            },
        );
        timerfd_settime(
            &*self.timer,
            TimerfdTimerFlags::ABSTIME,
            &Itimerspec {
                it_interval: Timespec {
                    tv_sec: 0,
                    tv_nsec: 0,
                },
                it_value: at,
            },
        )
        .expect("an absolute instant on the boot clock is valid");
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            source.remove();
        }
    }
}
