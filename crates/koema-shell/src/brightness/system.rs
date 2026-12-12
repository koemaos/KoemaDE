//! The brightness's real source: the kernel's folder of backlights, read, and logind on the
//! system bus, asked for a change (`SetBrightness` on the caller's own session: no password,
//! and only for the session in front).
//!
//! The folder and the bus are the caller's: the shell passes `/sys/class/backlight` and the
//! system bus, tests a folder and a bus of their own. logind is never started by this.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

use gettextrs::gettext;
use glib::variant::ToVariant;

use super::{Backlight, Shown};
use crate::system_objects::TIMEOUT_MS;

const NAME: &str = "org.freedesktop.login1";
/// The caller's own session, whichever it is.
const SESSION: &str = "/org/freedesktop/login1/session/auto";

/// The backlight of the screen, of those in the folder `dir`: of several, the kind the kernel
/// says to prefer, then the first by name. `None` without the folder, or with nothing in it
/// that reads as a backlight.
// shortcut: `brightness` is read, which is what was asked last; a firmware that dims by itself may only show in `actual_brightness`, which some drivers report wrongly. Choose by driver, as Waybar does, when a real notebook shows the need
pub fn read(dir: &Path) -> Option<Backlight> {
    let text = |device: &Path, file: &str| std::fs::read_to_string(device.join(file)).unwrap_or_default();
    (std::fs::read_dir(dir).ok()?)
        .filter_map(|entry| {
            let device = entry.ok()?.path();
            let name = device.file_name()?.to_str()?.to_owned();
            let backlight = super::backlight(
                &name,
                &text(&device, "brightness"),
                &text(&device, "max_brightness"),
            )?;
            Some((super::rank(&text(&device, "type")), name, backlight))
        })
        .min_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)))
        .map(|(_, _, backlight)| backlight)
}

/// One folder of backlights and logind on one bus. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    /// `None` without a system bus.
    connection: Option<gio::DBusConnection>,
    dir: PathBuf,
    backlight: RefCell<Option<Backlight>>,
    /// Whether logind is on the bus, as last asked.
    service: Cell<bool>,
    /// Whether logind refused the last change; until the row is made anew.
    refused: Cell<bool>,
    /// How many times the bus was asked whether logind is there: only the last answer counts.
    asked: Cell<u64>,
    /// The step asked of logind last, while a change is not answered: logind answers once the
    /// write is done, and a backlight can be slow to write. A slide is compared with this, and
    /// nothing read meanwhile is shown: it would be an older step, and pull the slider back.
    asking: Cell<Option<u32>>,
    /// How many changes are not answered yet.
    unanswered: Cell<u32>,
    changed: Box<dyn Fn(&Source)>,
}

impl Source {
    /// Reads `dir` now; `changed` is called each time what is shown changes. Nothing is read
    /// again, nor asked of the bus, until [`Source::refresh`] or [`Source::read`].
    pub fn start(
        connection: Option<&gio::DBusConnection>,
        dir: PathBuf,
        changed: impl Fn(&Source) + 'static,
    ) -> Self {
        let backlight = read(&dir);
        let source = Self(Rc::new(Inner {
            connection: connection.cloned(),
            dir,
            backlight: RefCell::new(backlight),
            service: Cell::default(),
            refused: Cell::default(),
            asked: Cell::default(),
            asking: Cell::default(),
            unanswered: Cell::default(),
            changed: Box::new(changed),
        }));
        // asked at once too: the first row made is then not dimmed for a moment
        source.ask_service();
        source
    }

    pub fn backlight(&self) -> Option<Backlight> {
        self.0.backlight.borrow().clone()
    }

    /// What the row shows; `None` without a screen the system dims.
    pub fn shown(&self) -> Option<Shown> {
        let backlight = self.backlight()?;
        Some(super::shown(
            &backlight,
            self.0.service.get(),
            self.0.refused.get(),
        ))
    }

    /// As the row is made: the folder is read anew, a refusal is forgotten, and the bus is
    /// asked whether logind is there.
    pub fn refresh(&self) {
        self.0.refused.set(false);
        self.read();
        self.ask_service();
    }

    fn ask_service(&self) {
        let Some(connection) = self.0.connection.clone() else {
            return;
        };
        let asked = self.0.asked.get() + 1;
        self.0.asked.set(asked);
        let reply = connection.call_future(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(NAME,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            TIMEOUT_MS,
        );
        let this = self.clone();
        glib::spawn_future_local(async move {
            let there = reply.await.ok().and_then(|reply| reply.get::<(bool,)>());
            if this.0.asked.get() == asked
                && this.0.service.replace(there == Some((true,))) != (there == Some((true,)))
            {
                (this.0.changed)(&this);
            }
        });
    }

    /// Reads the folder anew, as on a timer while a row is on screen: the notebook's own keys,
    /// and other programs, change the brightness without a word to anyone.
    pub fn read(&self) {
        if self.0.unanswered.get() > 0 {
            return;
        }
        let now = read(&self.0.dir);
        if *self.0.backlight.borrow() != now {
            *self.0.backlight.borrow_mut() = now;
            (self.0.changed)(self);
        }
    }

    /// The slider was moved to `position`, in percent: asks logind for that brightness, never
    /// less than the floor. Nothing while the slider takes no finger.
    pub fn slide(&self, position: f64) {
        let (Some(backlight), Some(connection)) = (self.backlight(), self.0.connection.clone()) else {
            return;
        };
        if !self.shown().is_some_and(|shown| shown.enabled) {
            return;
        }
        // against what was asked last, if that is not answered yet
        let heading_for = Backlight {
            value: self.0.asking.get().unwrap_or(backlight.value),
            ..backlight.clone()
        };
        let Some(step) = super::slid(&heading_for, position) else {
            return;
        };
        self.ask(&backlight, connection, step);
    }

    /// A brightness key: asks logind for 5% more or less than what was asked last. Returns the
    /// percent it heads for; `None` without a screen the system dims, or one logind will change.
    pub fn key(&self, up: bool) -> Option<u32> {
        let (backlight, connection) = (self.backlight()?, self.0.connection.clone()?);
        if !self.shown().is_some_and(|shown| shown.enabled) {
            return None;
        }
        let value = self.0.asking.get().unwrap_or(backlight.value);
        let step = super::keyed(&backlight, value, up);
        if let Some(step) = step {
            self.ask(&backlight, connection, step);
        }
        Some(super::percent(&Backlight {
            value: step.unwrap_or(value),
            ..backlight
        }))
    }

    fn ask(&self, backlight: &Backlight, connection: gio::DBusConnection, step: u32) {
        self.0.asking.set(Some(step));
        self.0.unanswered.set(self.0.unanswered.get() + 1);
        let reply = connection.call_future(
            Some(NAME),
            SESSION,
            "org.freedesktop.login1.Session",
            "SetBrightness",
            Some(&("backlight", backlight.name.as_str(), step).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT_MS,
        );
        let this = self.clone();
        glib::spawn_future_local(async move {
            let reply = reply.await;
            let left = this.0.unanswered.get() - 1;
            this.0.unanswered.set(left);
            if left == 0 {
                this.0.asking.set(None);
            }
            match reply {
                // what logind wrote is read back, once nothing more is on its way
                Ok(_) => this.read(),
                Err(mut error) => {
                    gio::DBusError::strip_remote_error(&mut error);
                    eprintln!("{} {}", gettext("Koema Shell: brilho:"), error.message());
                    this.0.refused.set(true);
                    *this.0.backlight.borrow_mut() = read(&this.0.dir);
                    (this.0.changed)(&this);
                }
            }
        });
    }
}
