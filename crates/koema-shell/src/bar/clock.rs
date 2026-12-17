//! The clock's view and its real source, the system clock. What it shows and when it changes is
//! the model's, [`koema_shell::clock`], in the format `shell.toml` chooses.

use std::{
    cell::{Cell, RefCell},
    os::fd::{AsRawFd, OwnedFd},
    rc::Rc,
};

use gtk4::{self as gtk, gio, glib, glib::TimeSpan, prelude::*};
use koema_config::shell::Clock;
use koema_shell::{calendar::source::Now, clock, zones};
use rustix::time::{
    Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create, timerfd_settime,
};

/// Puts the time into a clock; false once the clock is gone.
type Show = Box<dyn Fn(&str) -> bool>;

thread_local! {
    /// The format in force and the clock of every bar and every Ilha, all shown again together at
    /// each turn of the minute and when the format changes.
    static SHOWN: RefCell<(Clock, Vec<Show>)> = Default::default();
    /// Whether the clocks are being shown, and whether they are to be shown once more after.
    static SHOWING: Cell<bool> = const { Cell::new(false) };
    static AGAIN: Cell<bool> = const { Cell::new(false) };
    /// The time the clocks and the calendar read: the system's, or the one a test moves it to.
    static NOW: Now = Now::from_environment();
}

/// The time the clocks and the calendar read.
pub fn time() -> Now {
    NOW.with(Now::clone)
}

/// The format the clocks show in now.
pub fn format() -> Clock {
    SHOWN.with_borrow(|shown| shown.0)
}

/// Calls `f` now and at each turn of the minute and each time the clocks are shown again (the
/// format or the zone changed), until it says false.
pub fn on_each_minute(f: impl Fn() -> bool + 'static) {
    follow(move |_| f());
}

/// Shows every clock again, for what they say besides the time having changed.
pub fn show_again() {
    show();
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

    /// A new clock, for one bar; it stops being shown when the bar goes. It is a button: a click
    /// on it opens the calendar. `says` gives what the calendar adds to it: the tooltip, and the
    /// next event when there is one to show.
    pub fn view(&self, says: Rc<dyn Fn() -> (String, Option<String>)>) -> gtk::Button {
        let clock = zones::taskbar_clock();
        let weak = clock.downgrade();
        follow(move |text| {
            weak.upgrade()
                .inspect(|clock| {
                    let (tooltip, next) = says();
                    zones::show_clock(clock, text, &tooltip, next.as_deref());
                })
                .is_some()
        });
        clock
    }

    /// Shows the time on `label` now and at each change, until it goes.
    pub fn show_on(&self, label: &gtk::Label) {
        let weak = label.downgrade();
        follow(move |text| weak.upgrade().inspect(|label| label.set_text(text)).is_some());
    }
}

/// Shows the time with `show` now, and at each change until it says its clock is gone.
fn follow(show: impl Fn(&str) -> bool + 'static) {
    let format = SHOWN.with_borrow(|shown| shown.0);
    show(&clock::text(&now(), format));
    SHOWN.with_borrow_mut(|shown| shown.1.push(Box::new(show)));
}

fn now() -> glib::DateTime {
    time().get()
}

/// Shows every clock the time. The clocks are taken out of `SHOWN` meanwhile: what a clock does
/// may ask for the format, or for every clock to be shown again (the calendar's next event
/// changed), and neither may find `SHOWN` borrowed. A request made meanwhile is served once the
/// pass is done, so that every clock says what it came to.
fn show() {
    if SHOWING.replace(true) {
        AGAIN.set(true);
        return;
    }
    loop {
        AGAIN.set(false);
        let (text, mut clocks) =
            SHOWN.with_borrow_mut(|(format, clocks)| (clock::text(&now(), *format), std::mem::take(clocks)));
        clocks.retain(|show| show(&text));
        // the clocks made meanwhile come after these
        SHOWN.with_borrow_mut(|shown| {
            clocks.append(&mut shown.1);
            shown.1 = clocks;
        });
        if !AGAIN.get() {
            break;
        }
    }
    SHOWING.set(false);
}

/// Sets the timer to the model's next update.
fn arm(timer: &OwnedFd) {
    let mut next = clock::next_update(&now());
    // a clock moved for a test turns its minute at another instant of the real one
    if let Some(moved) = time().offset() {
        next = next
            .add(TimeSpan::from_microseconds(-moved.as_microseconds()))
            .expect("a time near the system's is within GLib's years");
    }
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
