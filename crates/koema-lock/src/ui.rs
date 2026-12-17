//! The lock screen: `ext-session-lock-v1` through `gtk4-session-lock`, one window on each
//! monitor (also on one plugged in while the session is locked), in the Tema of the user who
//! locked. Each window has the clock and the date over a card with the account's photo and name,
//! the password field, what PAM said (`.password-notice`), what went wrong (`.password-error`)
//! and a hint when Caps Lock is on, as the login screen's card is built (the Tema's
//! `.password-window`, over an opaque `.lock-backdrop` of its own).
//!
//! It shows nothing of the session: no notification, no window title, no power button and no
//! media control. The session is unlocked only when the [`Authenticator`] says yes; every other
//! way out (the compositor taking the lock back, a crash, a kill) leaves the session locked,
//! which is Koema Comp's rule and the reason there is no `unlock` outside the one below.
//!
//! The password is only the entry's text: it goes to the check in one piece, and what is left
//! of it here (the field, the copy for the check) is erased. It is never in a log or in a name a
//! screen reader is told.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_session_lock::Instance;
use koema_config::{appearance::ColorScheme, shell::Clock};
use koema_shell::{
    accessibility::scale_text,
    accounts::{self, Account, dbus::Source as Accounts},
    clock,
    theme::Themes,
};

use crate::authenticator::{Authenticator, Password, texts};

/// Where the Tema's rules go: the same priority as in the shell, above the user-level ones.
const TEMA_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 2;
/// Under every Tema: one written before this screen existed still leaves it legible, and the
/// parts the Tema does not know (the clock, the photo) have a size.
const FALLBACK_CSS: &str = ".password-window { padding: 18px; border-radius: 12px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); } \
    .lock-clock { font-size: 72px; font-weight: 300; } \
    .lock-date { font-size: 20px; } \
    .lock-photo { border-radius: 48px; } \
    .lock-caps { font-size: 12px; }";
const PHOTO_SIZE: i32 = 96;
const ENTRY_WIDTH: i32 = 24;

/// One window, on one monitor.
struct Card {
    window: gtk::ApplicationWindow,
    entry: gtk::Entry,
    photo: gtk::Image,
    name: gtk::Label,
    time: gtk::Label,
    date: gtk::Label,
    /// What PAM said (`.password-notice`) and what went wrong (`.password-error`).
    notices: gtk::Label,
    error: gtk::Label,
    caps: gtk::Label,
}

struct Lock {
    _hold: gio::ApplicationHoldGuard,
    app: gtk::Application,
    instance: Instance,
    authenticator: Arc<dyn Authenticator>,
    /// The login name PAM is asked about: the uid's, never what anything typed.
    user: String,
    clock: Clock,
    accounts: RefCell<Option<Accounts>>,
    cards: RefCell<Vec<Rc<Card>>>,
    /// A check is on its way: nothing else is sent until its answer.
    busy: Cell<bool>,
}

/// What the screen says of the locking failing. One line, on stderr.
fn cannot_lock() -> ! {
    eprintln!(
        "koema-lock: {}",
        gettext(
            "não foi possível bloquear a sessão: ela já está bloqueada por outro programa, ou o compositor recusou."
        )
    );
    std::process::exit(1);
}

/// Locks the session, shows the screens and waits for the password. Returns when the session
/// is unlocked.
pub fn run(authenticator: Arc<dyn Authenticator>) -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.koema.Lock")
        // no session bus needed, and a second lock screen is a mistake, not an activation
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let authenticator = RefCell::new(Some(authenticator));
    app.connect_activate(move |app| {
        if let Some(authenticator) = authenticator.take() {
            start(app, authenticator);
        }
    });
    app.run_with_args::<&str>(&[])
}

fn start(app: &gtk::Application, authenticator: Arc<dyn Authenticator>) {
    if !gtk4_session_lock::is_supported() {
        eprintln!(
            "koema-lock: {}",
            gettext("o compositor não oferece ext-session-lock-v1.")
        );
        std::process::exit(1);
    }
    let mut themes = Themes::new(koema_config::dir());
    if let Err(errors) = themes.reload() {
        for error in errors {
            eprintln!("koema-lock: {} {error}", gettext("configuração:"));
        }
    }
    apply_theme(&themes);

    let uid = accounts::own_uid();
    let lock = Rc::new(Lock {
        // a lock screen without windows yet (before `locked`) is not an application that is done
        _hold: app.hold(),
        app: app.clone(),
        instance: Instance::new(),
        authenticator,
        user: koema_shell::polkit::account(uid).login,
        clock: themes.clock(),
        accounts: RefCell::default(),
        cards: RefCell::default(),
        busy: Cell::new(false),
    });
    lock.instance.connect_failed(|_| cannot_lock());
    let this = lock.clone();
    lock.instance
        .connect_monitor(move |_, monitor| this.add_card(monitor));
    let this = lock.clone();
    lock.instance.connect_unlocked(move |_| {
        // the compositor has the request before this process ends
        if let Some(display) = gdk::Display::default() {
            display.sync();
        }
        this.app.quit();
    });
    let bus = gio::bus_get_sync(gio::BusType::System, None::<&gio::Cancellable>).ok();
    let this = lock.clone();
    let source = Accounts::start(bus.as_ref(), uid, move |_| this.show_account());
    lock.accounts.replace(Some(source));
    let this = lock.clone();
    glib::timeout_add_seconds_local(1, move || {
        this.show_time();
        glib::ControlFlow::Continue
    });

    // the monitors that exist now come through `monitor`, each once
    if !lock.instance.lock() {
        cannot_lock();
    }
}

/// The Tema's CSS and claro ou escuro, as the shell has them.
fn apply_theme(themes: &Themes) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let fallback = gtk::CssProvider::new();
    // opaque, unlike the Tema's `.password-backdrop` (a veil over a desktop): there is no desktop
    // to show here. A Tema that wants another look says `.lock-backdrop`.
    let accessibility = themes.accessibility();
    let (background, color) = match (themes.color_scheme(), accessibility.high_contrast) {
        (ColorScheme::Light, false) => ("rgb(243, 245, 248)", "rgb(27, 31, 36)"),
        (ColorScheme::Dark, false) => ("rgb(22, 27, 34)", "rgb(241, 244, 248)"),
        (ColorScheme::Light, true) => ("rgb(255, 255, 255)", "rgb(0, 0, 0)"),
        (ColorScheme::Dark, true) => ("rgb(0, 0, 0)", "rgb(255, 255, 255)"),
    };
    fallback.load_from_string(&scale_text(
        &format!("{FALLBACK_CSS} .lock-backdrop {{ background: {background}; color: {color}; }}"),
        accessibility.text_scale,
    ));
    gtk::style_context_add_provider_for_display(&display, &fallback, gtk::STYLE_PROVIDER_PRIORITY_FALLBACK);
    let tema = gtk::CssProvider::new();
    tema.load_from_string(themes.css());
    gtk::style_context_add_provider_for_display(&display, &tema, TEMA_PRIORITY);
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_interface_color_scheme(match themes.color_scheme() {
            ColorScheme::Light => gtk::InterfaceColorScheme::Light,
            ColorScheme::Dark => gtk::InterfaceColorScheme::Dark,
        });
        koema_shell::accessibility::apply_to_gtk_with(&settings, &accessibility, &themes.motion());
    }
}

/// The account's photo, or `None` for the default avatar. AccountsService names a file even for
/// an account that never had a photo (one that is not there, or not readable): a `GtkImage`
/// given such a file shows "image missing", so the file is decoded first, as the Painel does.
fn photo(file: Option<&std::path::Path>) -> Option<gdk::Texture> {
    gdk::Texture::from_filename(file?).ok()
}

impl Lock {
    fn add_card(self: &Rc<Self>, monitor: &gdk::Monitor) {
        let card = Rc::new(build_card());
        self.cards.borrow_mut().push(card.clone());
        self.connect(&card);
        self.show_account();
        self.show_time();
        // before `present`: the library wants an unrealized window
        self.instance.assign_window_to_monitor(&card.window, monitor);
        card.window.present();
        card.entry.grab_focus();
        update_caps(&card);
    }

    fn connect(self: &Rc<Self>, card: &Rc<Card>) {
        let this = self.clone();
        let from = card.clone();
        card.entry.connect_activate(move |_| this.submit(&from));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let from = card.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            update_caps(&from);
            if key == gdk::Key::Escape {
                from.entry.set_text("");
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        let from = card.clone();
        keys.connect_key_released(move |_, _, _, _| update_caps(&from));
        card.window.add_controller(keys);
    }

    /// The photo and the name, in every window.
    fn show_account(&self) {
        let account = self.accounts.borrow().as_ref().and_then(Accounts::account);
        let name = match &account {
            Some(Account {
                real_name, user_name, ..
            }) if !real_name.is_empty() => {
                if real_name == user_name {
                    user_name.clone()
                } else {
                    real_name.clone()
                }
            }
            Some(Account { user_name, .. }) => user_name.clone(),
            None => self.user.clone(),
        };
        for card in self.cards.borrow().iter() {
            card.name.set_label(&name);
            let file = account.as_ref().and_then(|account| account.icon_file.as_deref());
            match photo(file) {
                Some(texture) => card.photo.set_paintable(Some(&texture)),
                None => card.photo.set_icon_name(Some("avatar-default-symbolic")),
            }
            card.photo.set_pixel_size(PHOTO_SIZE);
        }
    }

    /// The time and the date, in every window. The date is always there: it is the screen to
    /// look at while away, not the bar.
    fn show_time(&self) {
        let Ok(now) = glib::DateTime::now_local() else {
            return;
        };
        let format = match self.clock {
            Clock::Hours24 | Clock::Hours24Date => Clock::Hours24Date,
            Clock::Hours12 | Clock::Hours12Date => Clock::Hours12Date,
        };
        let text = clock::text(&now, format);
        let (time, date) = text.split_once('\n').unwrap_or((&text, ""));
        for card in self.cards.borrow().iter() {
            card.time.set_label(time);
            card.date.set_label(date);
        }
    }

    /// Enter in the field of `card`: the password goes to the check, off the main thread.
    fn submit(self: &Rc<Self>, card: &Rc<Card>) {
        let typed = card.entry.text();
        if typed.is_empty() || self.busy.replace(true) {
            return;
        }
        let password = Password::new(&typed);
        self.clear_fields();
        self.set_sensitive(false);
        let this = self.clone();
        let from = card.clone();
        glib::spawn_future_local(async move {
            let authenticator = this.authenticator.clone();
            let user = this.user.clone();
            let verdict = gio::spawn_blocking(move || authenticator.check(&user, password)).await;
            match verdict {
                Ok(verdict) if verdict.granted => {
                    // the instance's `unlocked` ends the application. Before the compositor said
                    // `locked` (a password typed within its first second) there is no lock to
                    // let go of yet: it is let go of when it is there.
                    if this.instance.is_locked() {
                        this.instance.unlock();
                    } else {
                        this.instance.connect_locked(|instance| instance.unlock());
                    }
                }
                Ok(verdict) => {
                    let (notices, error) = texts(&verdict);
                    this.show_refusal(&notices, error.as_deref());
                    this.finish(&from);
                }
                Err(_) => {
                    let error = gettext("Não foi possível conferir a senha.");
                    this.show_refusal(&[], Some(&error));
                    this.finish(&from);
                }
            }
        });
    }

    fn finish(&self, card: &Card) {
        self.busy.set(false);
        self.set_sensitive(true);
        card.entry.grab_focus();
    }

    fn show_refusal(&self, notices: &[String], error: Option<&str>) {
        for card in self.cards.borrow().iter() {
            show_lines(&card.notices, &notices.join("\n"));
            show_lines(&card.error, error.unwrap_or_default());
        }
    }

    fn clear_fields(&self) {
        for card in self.cards.borrow().iter() {
            card.entry.set_text("");
        }
    }

    fn set_sensitive(&self, sensitive: bool) {
        for card in self.cards.borrow().iter() {
            card.entry.set_sensitive(sensitive);
        }
    }
}

fn show_lines(label: &gtk::Label, text: &str) {
    label.set_label(text);
    label.set_visible(!text.is_empty());
}

fn update_caps(card: &Card) {
    let on = gdk::Display::default()
        .and_then(|display| display.default_seat())
        .and_then(|seat| seat.keyboard())
        .is_some_and(|keyboard| keyboard.is_caps_locked());
    card.caps.set_visible(on);
}

fn build_card() -> Card {
    let window = gtk::ApplicationWindow::builder().build();
    window.remove_css_class("background");
    // what a screen reader says of the window
    window.set_title(Some(&gettext("Tela bloqueada")));

    let time = gtk::Label::builder().css_classes(["lock-clock"]).build();
    let date = gtk::Label::builder().css_classes(["lock-date"]).build();
    let photo = gtk::Image::builder()
        .pixel_size(PHOTO_SIZE)
        .css_classes(["lock-photo"])
        .overflow(gtk::Overflow::Hidden)
        .halign(gtk::Align::Center)
        .build();
    let name = gtk::Label::builder().css_classes(["title-3"]).build();
    let entry = gtk::Entry::builder()
        // GTK's secure memory, erased when the text changes
        .buffer(&gtk::PasswordEntryBuffer::new())
        .visibility(false)
        .input_purpose(gtk::InputPurpose::Password)
        .placeholder_text(gettext("Senha"))
        .width_chars(ENTRY_WIDTH)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label(&gettext("Senha"))]);
    let message = |class: &str| {
        gtk::Label::builder()
            .wrap(true)
            .max_width_chars(40)
            .justify(gtk::Justification::Center)
            .css_classes([class])
            .visible(false)
            .build()
    };
    let notices = message("password-notice");
    let error = message("password-error");
    let caps = message("lock-caps");
    caps.set_label(&gettext("Caps Lock está ligado."));

    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("password-window");
    card.set_halign(gtk::Align::Center);
    for child in [
        photo.upcast_ref::<gtk::Widget>(),
        name.upcast_ref(),
        entry.upcast_ref(),
        notices.upcast_ref(),
        error.upcast_ref(),
        caps.upcast_ref(),
    ] {
        card.append(child);
    }
    let middle = gtk::Box::new(gtk::Orientation::Vertical, 24);
    middle.set_halign(gtk::Align::Center);
    middle.set_valign(gtk::Align::Center);
    middle.set_hexpand(true);
    middle.set_vexpand(true);
    for child in [
        time.upcast_ref::<gtk::Widget>(),
        date.upcast_ref(),
        card.upcast_ref(),
    ] {
        middle.append(child);
    }
    let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
    backdrop.add_css_class("lock-backdrop");
    backdrop.append(&middle);
    window.set_child(Some(&backdrop));
    gtk::prelude::GtkWindowExt::set_focus(&window, Some(&entry));
    Card {
        window,
        entry,
        photo,
        name,
        time,
        date,
        notices,
        error,
        caps,
    }
}

#[cfg(test)]
mod tests {
    use super::photo;

    #[test]
    fn a_photo_that_is_not_there_or_not_a_picture_is_the_default_avatar() {
        let dir = std::env::temp_dir().join(format!("koema-lock-photo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = dir.join("not-a-picture");
        std::fs::write(&text, "no").unwrap();
        assert!(photo(None).is_none());
        assert!(photo(Some(&dir.join("missing"))).is_none());
        assert!(photo(Some(&text)).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
