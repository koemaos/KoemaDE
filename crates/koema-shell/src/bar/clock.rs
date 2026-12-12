//! The clock's view and its real source, the system clock. What it shows and when it changes is
//! the model's, [`koema_shell::clock`], in the format `shell.toml` chooses.

use std::{
    cell::RefCell,
    os::fd::{AsRawFd, OwnedFd},
};

use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::shell::Clock;
use koema_shell::clock;
use rustix::time::{
    Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create, timerfd_settime,
};

thread_local! {
    /// The format in force and the clock of every bar, all shown again together at each turn of
    /// the minute and when the format changes.
    static SHOWN: RefCell<(Clock, Vec<glib::WeakRef<gtk::Label>>)> = Default::default();
}

/// Shows every clock in `format`, now and from now on.
pub fn follow_format(format: Clock) {
    SHOWN.with_borrow_mut(|shown| shown.0 = format);
    show();
}

#[derive(Clone)]
pub struct Clocks {
    /// The local zone's file: a new zone shows at once, not at the next minute.
    _zone: gio::FileMonitor,
}

impl Clocks {
    /// Wakes at each turn of the minute on the wall clock, and when the system clock is set: a
    /// realtime timer at an absolute instant, cancelled by a clock change. A monotonic timeout
    /// would miss clock changes and run late after a suspend.
    pub fn start() -> Self {
        let timer = timerfd_create(
            TimerfdClockId::Realtime,
            TimerfdFlags::NONBLOCK | TimerfdFlags::CLOEXEC,
        )
        .expect("Linux has timerfd");
        arm(&timer);
        glib_unix::unix_fd_add_local(timer.as_raw_fd(), glib::IOCondition::IN, move |_, _| {
            // the expiry count, or ECANCELED for a clock change: either way, show and re-arm
            let _ = rustix::io::read(&timer, &mut [0; 8]);
            show();
            arm(&timer);
            glib::ControlFlow::Continue
        });

        let zone = gio::File::for_path("/etc/localtime")
            .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
            .expect("a local file can be watched");
        zone.connect_changed(|_, _, _, _| show());
        Self { _zone: zone }
    }

    /// A new clock, for one bar; it stops being shown when the bar goes. A click on it opens the
    /// calendar.
    pub fn view(&self) -> gtk::Label {
        let label = gtk::Label::builder()
            .accessible_role(gtk::AccessibleRole::Button)
            .build();
        label.set_justify(gtk::Justification::Center);
        label.add_css_class("taskbar-clock");
        self.show_on(&label);
        label
    }

    /// Shows the time on `label` now and at each change, until it goes.
    pub fn show_on(&self, label: &gtk::Label) {
        let format = SHOWN.with_borrow(|shown| shown.0);
        label.set_text(&clock::text(&now(), format));
        SHOWN.with_borrow_mut(|shown| shown.1.push(label.downgrade()));
    }
}

fn now() -> glib::DateTime {
    glib::DateTime::now_local().expect("the system clock is readable")
}

fn show() {
    SHOWN.with_borrow_mut(|(format, labels)| {
        let text = clock::text(&now(), *format);
        labels.retain(|label| label.upgrade().inspect(|label| label.set_text(&text)).is_some());
    });
}

/// Sets the timer to the model's next update.
fn arm(timer: &OwnedFd) {
    let next = clock::next_update(&now());
    let at = Itimerspec {
        it_interval: Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        it_value: Timespec {
            tv_sec: next.to_unix(),
            tv_nsec: i64::from(next.microsecond()) * 1000,
        },
    };
    timerfd_settime(
        timer,
        TimerfdTimerFlags::ABSTIME | TimerfdTimerFlags::CANCEL_ON_SET,
        &at,
    )
    .expect("an absolute realtime instant is valid");
}
