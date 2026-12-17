//! The Usuários page's cards over the own account: Sua conta (the photo, the name, the login name
//! and the type, as [`koema_shell::accounts::dbus::Source`] follows AccountsService) and Senha
//! (the password, changed by the system's `passwd` as [`koema_shell::accounts::passwd`] drives it).
//! Without AccountsService the first card is dimmed and says so; the password does not need it.
//! The calls allow the interactive authorization: for the own account the policy asks nothing, and
//! if it did, the session's polkit agent (the Koema's own prompt) is who asks.
//!
//! What the services say is shown as plain text, already cut by the model. The three passwords
//! are the entries' text and nothing else: each entry has GTK's secure buffer, they are read once
//! into `String`s that the driver zeroes after writing them to `passwd`'s terminal, the entries
//! are emptied at once, and they are in no tooltip, description, message or log.

use std::{
    cell::{Cell, RefCell},
    ffi::CStr,
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_shell::accounts::{
    Account, MAX_NAME, absent_text, clean_name,
    dbus::Source,
    own_uid,
    passwd::{self, Outcome},
};

use crate::{
    layout::{self, Group},
    network_view::{escape, labelled, note, secret_line, wrapped},
    service::ServiceLine,
};

/// The side of the photo on the page.
const PHOTO: i32 = 64;

struct View {
    source: Source,
    /// The section of the own account and its card.
    account: (gtk::Box, Group),
    /// The lines of the photo and the name, which the service's absence puts out of reach; the other
    /// two only say what the service tells and are not there without it.
    photo_line: ServiceLine,
    name_line: ServiceLine,
    login_line: ServiceLine,
    kind_line: ServiceLine,
    photo: gtk::Button,
    picture: gtk::Image,
    /// The file the picture shows, so that it is only read again when it is another.
    shown_file: RefCell<Option<std::path::PathBuf>>,
    name: gtk::Entry,
    /// The name last put in the entry from the service: an entry that still says it was not edited.
    synced: RefCell<String>,
    error: gtk::Label,
    password: Password,
}

/// The password card: a button that opens the form, and the form.
struct Password {
    /// The section and its card.
    section: (gtk::Box, Group),
    line: ServiceLine,
    open: gtk::Button,
    form: gtk::Box,
    current: gtk::Entry,
    new: gtk::Entry,
    again: gtk::Entry,
    reveals: Vec<gtk::ToggleButton>,
    cancel: gtk::Button,
    change: gtk::Button,
    result: gtk::Label,
    /// Set while `passwd` runs.
    running: Cell<bool>,
}

/// Puts the cards on `column`, following AccountsService on `system_bus`; without one, it is
/// absent.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let view = Rc::new_cyclic(|weak: &std::rc::Weak<View>| {
        let weak = weak.clone();
        let source = Source::start(system_bus, own_uid(), move |_| {
            if let Some(view) = weak.upgrade() {
                view.show();
            }
        });
        View {
            source,
            account: layout::section(&gettext("Sua conta")),
            photo_line: ServiceLine::new(
                "avatar-default-symbolic",
                &gettext("Foto"),
                &gettext("A foto que aparece no login e nas contas."),
            ),
            name_line: ServiceLine::new("document-edit-symbolic", &gettext("Nome"), ""),
            login_line: ServiceLine::new("system-users-symbolic", &gettext("Nome de login"), ""),
            kind_line: ServiceLine::new("security-high-symbolic", &gettext("Tipo de conta"), ""),
            photo: gtk::Button::new(),
            picture: gtk::Image::from_icon_name("avatar-default-symbolic"),
            shown_file: RefCell::default(),
            name: gtk::Entry::builder()
                .max_length(MAX_NAME as i32)
                .hexpand(true)
                .build(),
            synced: RefCell::default(),
            error: wrapped(),
            password: Password::new(),
        }
    });
    view.build(column);
    view.show();
    crate::contas_view::attach(column, system_bus);
    crate::parental_view::attach(column, system_bus);
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        view.password.forget();
        let _ = &view;
    });
}

/// What is typed in `entry`, copied once from its buffer's own memory into the one `String` that
/// is zeroed after: `entry.text()` would leave a copy of its own behind, never erased.
pub(crate) fn typed(entry: &gtk::Entry) -> String {
    use glib::translate::ToGlibPtr;
    let buffer = entry.buffer();
    // SAFETY: a live buffer's own NUL-ended text, read before anything can change it
    let bytes = unsafe { CStr::from_ptr(gtk::ffi::gtk_entry_buffer_get_text(buffer.to_glib_none().0)) };
    let mut typed = String::with_capacity(bytes.count_bytes());
    typed.push_str(std::str::from_utf8(bytes.to_bytes()).unwrap_or_default());
    typed
}

pub(crate) fn wipe(secret: String) {
    let mut bytes = secret.into_bytes();
    bytes.fill(0);
    std::hint::black_box(&bytes);
}

impl Password {
    fn new() -> Self {
        let line = |label: String| {
            let (line, entry, reveal) = secret_line();
            // GTK's secure memory, erased when the text changes
            entry.set_buffer(&gtk::PasswordEntryBuffer::new());
            entry.update_property(&[gtk::accessible::Property::Label(&label)]);
            (labelled(&label, &line), entry, reveal)
        };
        let (current_line, current, reveal_current) = line(gettext("Senha atual"));
        let (new_line, new, reveal_new) = line(gettext("Nova senha"));
        let (again_line, again, reveal_again) = line(gettext("Repetir a nova senha"));
        let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
        form.set_visible(false);
        for line in [&current_line, &new_line, &again_line] {
            form.append(line);
        }
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let change = gtk::Button::with_label(&gettext("Trocar"));
        change.add_css_class("suggested-action");
        change.set_sensitive(false);
        buttons.append(&cancel);
        buttons.append(&change);
        form.append(&buttons);
        let open = gtk::Button::with_label(&gettext("Trocar a senha"));
        open.set_valign(gtk::Align::Center);
        Self {
            section: layout::section(&gettext("Senha")),
            line: ServiceLine::new(
                "dialog-password-symbolic",
                &gettext("Senha"),
                &gettext("A senha com que esta conta entra no computador."),
            ),
            open,
            form,
            current,
            new,
            again,
            reveals: vec![reveal_current, reveal_new, reveal_again],
            cancel,
            change,
            result: wrapped(),
            running: Cell::new(false),
        }
    }

    fn entries(&self) -> [&gtk::Entry; 3] {
        [&self.current, &self.new, &self.again]
    }

    /// Empties the entries and hides what they held.
    fn forget(&self) {
        for entry in self.entries() {
            entry.set_text("");
        }
        for reveal in &self.reveals {
            reveal.set_active(false);
        }
    }

    /// Whether Trocar may be pressed: a new password, and the same one again.
    fn agree(&self) -> bool {
        let (new, again) = (typed(&self.new), typed(&self.again));
        let agree = !new.is_empty() && new == again;
        wipe(new);
        wipe(again);
        agree
    }
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        // Sua conta
        self.picture.set_pixel_size(PHOTO);
        // the round cut is the box's: a GtkImage does not clip its own picture
        let round = gtk::Box::new(gtk::Orientation::Vertical, 0);
        round.add_css_class("avatar");
        round.set_overflow(gtk::Overflow::Hidden);
        round.append(&self.picture);
        self.photo.set_child(Some(&round));
        self.photo.add_css_class("flat");
        self.photo.add_css_class("avatar-button");
        self.photo.set_valign(gtk::Align::Center);
        self.photo.set_tooltip_text(Some(&gettext("Escolher outra foto")));
        self.photo
            .update_property(&[gtk::accessible::Property::Label(&gettext("Foto"))]);
        self.photo.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |button| view.choose_photo(button)
        ));
        self.name
            .update_property(&[gtk::accessible::Property::Label(&gettext("Nome"))]);
        let save = glib::clone!(
            #[weak(rename_to = view)]
            self,
            move || view.save_name()
        );
        let on_enter = save.clone();
        self.name.connect_activate(move |_| on_enter());
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(move |_| save());
        self.name.add_controller(focus);
        self.photo_line.line.end.append(&self.photo);
        self.account.1.append(self.photo_line.root());
        self.name.set_width_chars(22);
        self.name.set_hexpand(false);
        self.name.set_valign(gtk::Align::Center);
        self.name_line.line.end.append(&self.name);
        self.name_line.line.text.append(&self.error);
        self.account.1.append(self.name_line.root());
        self.account.1.append(self.login_line.root());
        self.account.1.append(self.kind_line.root());

        // Senha
        let password = &self.password;
        password.line.line.end.append(&password.open);
        password.line.line.text.append(&password.result);
        password.section.1.append(password.line.root());
        password.form.add_css_class("form-row");
        password.section.1.append(&password.form);
        password.open.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.open_form()
        ));
        password.cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.close_form()
        ));
        escape(&password.section.0, {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(view) = weak.upgrade()
                    && view.password.form.is_visible()
                    && !view.password.running.get()
                {
                    view.close_form();
                }
            }
        });
        password.change.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.change_password()
        ));
        for entry in [&password.new, &password.again] {
            entry.connect_changed(glib::clone!(
                #[weak(rename_to = view)]
                self,
                move |_| view
                    .password
                    .change
                    .set_sensitive(!view.password.running.get() && view.password.agree())
            ));
        }
        // Enter goes on to the next entry, and from the last one changes the password
        let next = |from: &gtk::Entry, to: &gtk::Entry| {
            let to = to.clone();
            from.connect_activate(move |_| {
                to.grab_focus();
            });
        };
        next(&password.current, &password.new);
        next(&password.new, &password.again);
        password.again.connect_activate(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                if view.password.change.is_sensitive() {
                    view.change_password();
                }
            }
        ));
        column.append(&self.account.0);
        column.append(&password.section.0);
    }

    fn show(&self) {
        // nothing is said before the service was asked: "absent" is not known yet
        let ready = self.source.ready();
        let account = self.source.account();
        // without the service the photo and the name wait and say why; the login and the type
        // have nothing to say
        let absent = absent_text();
        let off = (ready && account.is_none()).then_some(absent.as_str());
        self.photo_line.unavailable(off);
        self.name_line.unavailable(off);
        self.login_line.root().set_visible(account.is_some());
        self.kind_line.root().set_visible(account.is_some());
        self.name.set_sensitive(account.is_some());
        self.photo.set_sensitive(account.is_some());
        if let Some(Account {
            user_name,
            real_name,
            icon_file,
            kind,
        }) = &account
        {
            self.login_line.describe(user_name);
            self.kind_line.describe(&kind.name());
            let edited = self.name.text() != *self.synced.borrow();
            if !(edited && self.name.has_focus()) && self.name.text() != *real_name {
                self.name.set_text(real_name);
            }
            self.synced.replace(real_name.clone());
            self.show_photo(icon_file.as_deref());
        } else {
            self.show_photo(None);
        }
        note(&self.error, self.source.error().as_deref());
    }

    /// The photo at `file`, or the generic avatar when there is none or it cannot be read.
    fn show_photo(&self, file: Option<&std::path::Path>) {
        if self.shown_file.borrow().as_deref() == file {
            return;
        }
        self.shown_file.replace(file.map(std::path::Path::to_path_buf));
        // the file as the service has it, read as it is now: a new photo may be the same path
        // shortcut: the file is decoded whole on the main loop; it is the service's own copy,
        // which this page made 256 pixels wide, and a photo from another tool may be bigger
        let texture = file.and_then(|file| gdk::Texture::from_filename(file).ok());
        match texture {
            Some(texture) => self.picture.set_paintable(Some(&texture)),
            None => self.picture.set_icon_name(Some("avatar-default-symbolic")),
        }
    }

    /// The name in the entry, saved if it is not the one the account has.
    fn save_name(&self) {
        let Some(account) = self.source.account() else {
            return;
        };
        let name = clean_name(&self.name.text());
        if name != account.real_name {
            self.source.set_real_name(&name);
        }
        if self.name.text() != name {
            self.name.set_text(&name);
        }
    }

    fn choose_photo(self: &Rc<Self>, button: &gtk::Button) {
        let window = button.root().and_downcast::<gtk::Window>();
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Imagens")));
        filter.add_mime_type("image/*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Escolher uma foto"))
            .filters(&filters)
            .default_filter(&filter)
            .build();
        dialog.open(
            window.as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                move |file| {
                    if let Some(path) = file.ok().and_then(|file| file.path()) {
                        view.source.set_icon_from(path);
                    }
                }
            ),
        );
    }

    fn open_form(&self) {
        let password = &self.password;
        note(&password.result, None);
        password.open.set_visible(false);
        password.form.set_visible(true);
        password.current.grab_focus();
    }

    fn close_form(&self) {
        let password = &self.password;
        password.forget();
        password.form.set_visible(false);
        password.open.set_visible(true);
        password.open.grab_focus();
    }

    /// Gives the three passwords to `passwd` and shows what came of it.
    fn change_password(self: &Rc<Self>) {
        let password = &self.password;
        if password.running.get() || !password.agree() {
            return;
        }
        let (current, new, again) = (
            typed(&password.current),
            typed(&password.new),
            typed(&password.again),
        );
        password.forget();
        password.running.set(true);
        password.form.set_sensitive(false);
        password.change.set_sensitive(false);
        note(&password.result, None);
        let program = koema_painel::usuarios::passwd_program();
        let view = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let outcome =
                gio::spawn_blocking(move || passwd::change(&program, current, new, again, passwd::TIMEOUT))
                    .await
                    .unwrap_or_else(|_| Outcome::Failed(String::new()));
            if let Some(view) = view.upgrade() {
                view.finished(&outcome);
            }
        });
    }

    fn finished(&self, outcome: &Outcome) {
        let password = &self.password;
        password.running.set(false);
        password.form.set_sensitive(true);
        note(&password.result, Some(&outcome.text()));
        match outcome {
            Outcome::Changed => self.close_form(),
            Outcome::Mismatch | Outcome::Unchanged | Outcome::Weak(_) => {
                password.new.grab_focus();
            }
            _ => {
                password.current.grab_focus();
            }
        }
    }
}
