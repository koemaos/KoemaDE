//! The Usuários page's card of the computer's accounts: the list (photo, name, login name and type),
//! Adicionar conta, and for each account Tornar administrador / Tornar comum, Apagar (asking
//! whether to delete the home folder too) and Login automático. The accounts are AccountsService's
//! ([`koema_shell::accounts::users`]); the automatic login is greetd's (`[initial_session]` of
//! `/etc/greetd/koemaos.toml`, read here and written by the root helper `koema-painel-autologin`
//! that `pkexec` runs, so that the Koema's own password window asks for the password).
//!
//! Three states for what is asked of the system: the service or the greetd file absent (dimmed, and
//! it says why), free (nothing is asked of the person: the change is made) and the administrator's
//! password (the polkit agent asks it; every call allows the interactive authorization). The own
//! account is not deleted and the last administrator does not lose the type: the buttons are
//! dimmed and the reason is on the row.
//!
//! What the services say is shown as plain text, already cut by the model. The initial password of
//! a new account is the entries' text and nothing else, as the page's other passwords are.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_autologin::Action;
use koema_painel::usuarios::{
    Autologin, autologin_command, autologin_failure_text, autologin_state, greetd_file,
};
use koema_shell::accounts::{
    Kind, Listed, absent_text, clean_name, delete_block, demote_block, own_uid, users::Source, valid_login,
};

use crate::{
    layout::{self, Group},
    network_view::{escape, labelled, note, secret_line, status_label, wrapped},
    service::ServiceLine,
    usuarios_view::{typed, wipe},
};

/// The side of a photo in the list.
const PHOTO: i32 = 48;

struct View {
    source: Source,
    own: u32,
    /// The section of the accounts and its card, with a row for each account and under it what the
    /// services say.
    accounts: (gtk::Box, Group),
    rows: RefCell<Vec<gtk::Box>>,
    /// The section that adds an account: its line, the form and the question before a delete.
    adding: (gtk::Box, Group),
    add_line: ServiceLine,
    /// Why the automatic login is dimmed, when the greetd file is not there.
    login_note: gtk::Label,
    /// What the accounts service refused.
    error: gtk::Label,
    /// What the helper of the automatic login ended with, when it failed.
    result: gtk::Label,
    add: gtk::Button,
    form: Form,
    confirm: Confirm,
    autologin: RefCell<Autologin>,
    /// Set while the helper runs (the password window may be open).
    busy: Cell<bool>,
    /// Set while the rows are being made: their switches say nothing then.
    building: Cell<bool>,
    monitor: RefCell<Option<gio::FileMonitor>>,
}

/// The form of a new account.
struct Form {
    root: gtk::Box,
    name: gtk::Entry,
    login: gtk::Entry,
    /// The login the name suggested last: a login that still says it was not edited.
    suggested: RefCell<String>,
    administrator: gtk::CheckButton,
    at_first_login: gtk::CheckButton,
    passwords: gtk::Box,
    password: gtk::Entry,
    again: gtk::Entry,
    reveals: Vec<gtk::ToggleButton>,
    cancel: gtk::Button,
    create: gtk::Button,
    /// Set while the account is being made.
    running: Cell<bool>,
}

/// The question before an account is deleted.
struct Confirm {
    root: gtk::Box,
    question: gtk::Label,
    files: gtk::CheckButton,
    cancel: gtk::Button,
    delete: gtk::Button,
    target: RefCell<Option<Listed>>,
}

/// Puts the accounts card on `column`, following AccountsService on `system_bus` and the greetd
/// file.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let view = Rc::new_cyclic(|weak: &std::rc::Weak<View>| {
        let weak = weak.clone();
        let source = Source::start(system_bus, move |_| {
            if let Some(view) = weak.upgrade() {
                view.show();
            }
        });
        View {
            source,
            own: own_uid(),
            accounts: layout::section(&gettext("Contas do computador")),
            rows: RefCell::default(),
            adding: layout::section(&gettext("Adicionar uma conta")),
            add_line: ServiceLine::new(
                "list-add-symbolic",
                &gettext("Adicionar conta"),
                &gettext("Uma pessoa a mais para usar este computador, com a senha dela."),
            ),
            login_note: wrapped(),
            error: wrapped(),
            result: wrapped(),
            add: gtk::Button::with_label(&gettext("Adicionar conta")),
            form: Form::new(),
            confirm: Confirm::new(),
            autologin: RefCell::new(autologin_state()),
            busy: Cell::new(false),
            building: Cell::new(false),
            monitor: RefCell::default(),
        }
    });
    view.build(column);
    view.watch_greetd_file();
    view.show();
    column.connect_destroy(move |_| {
        view.form.forget();
        let _ = &view;
    });
}

impl Form {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_visible(false);
        let name = gtk::Entry::builder()
            .max_length(koema_shell::accounts::MAX_NAME as i32)
            .hexpand(true)
            .build();
        name.update_property(&[gtk::accessible::Property::Label(&gettext("Nome da nova conta"))]);
        let login = gtk::Entry::builder().max_length(32).hexpand(true).build();
        login.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Nome de login da nova conta",
        ))]);
        let administrator = gtk::CheckButton::with_label(&gettext("Administrador"));
        let at_first_login = gtk::CheckButton::with_label(&gettext("Definir a senha no primeiro login"));
        at_first_login.set_active(true);
        let secret = |label: String| {
            let (line, entry, reveal) = secret_line();
            // GTK's secure memory, erased when the text changes
            entry.set_buffer(&gtk::PasswordEntryBuffer::new());
            entry.update_property(&[gtk::accessible::Property::Label(&label)]);
            (labelled(&label, &line), entry, reveal)
        };
        let (password_line, password, reveal_password) = secret(gettext("Senha inicial"));
        let (again_line, again, reveal_again) = secret(gettext("Repetir a senha inicial"));
        let passwords = gtk::Box::new(gtk::Orientation::Vertical, 8);
        passwords.append(&password_line);
        passwords.append(&again_line);
        passwords.set_visible(false);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let create = gtk::Button::with_label(&gettext("Criar conta"));
        create.add_css_class("suggested-action");
        create.set_sensitive(false);
        buttons.append(&cancel);
        buttons.append(&create);
        root.append(&labelled(&gettext("Nome"), &name));
        root.append(&labelled(&gettext("Nome de login"), &login));
        root.append(&administrator);
        root.append(&at_first_login);
        root.append(&passwords);
        root.append(&buttons);
        Self {
            root,
            name,
            login,
            suggested: RefCell::default(),
            administrator,
            at_first_login,
            passwords,
            password,
            again,
            reveals: vec![reveal_password, reveal_again],
            cancel,
            create,
            running: Cell::new(false),
        }
    }

    /// Empties the form and hides what the entries held.
    fn forget(&self) {
        for entry in [&self.name, &self.login, &self.password, &self.again] {
            entry.set_text("");
        }
        self.suggested.borrow_mut().clear();
        self.administrator.set_active(false);
        self.at_first_login.set_active(true);
        for reveal in &self.reveals {
            reveal.set_active(false);
        }
    }

    /// Whether Criar conta may be pressed: a login that is a login, and a password that agrees
    /// with its repetition unless it is set at the first login.
    fn ready(&self) -> bool {
        if self.running.get() || !valid_login(&self.login.text()) {
            return false;
        }
        if self.at_first_login.is_active() {
            return true;
        }
        let (password, again) = (typed(&self.password), typed(&self.again));
        let agree = !password.is_empty() && password == again;
        wipe(password);
        wipe(again);
        agree
    }
}

/// The login a name suggests: its first word, lower case, with only the letters `a-z`, digits,
/// `_` and `-`.
fn suggest_login(name: &str) -> String {
    name.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-')
        .take(32)
        .collect()
}

impl Confirm {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_visible(false);
        let question = gtk::Label::builder().xalign(0.0).wrap(true).build();
        let files =
            gtk::CheckButton::with_label(&gettext("Apagar também a pasta pessoal e os arquivos da conta"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        let delete = gtk::Button::with_label(&gettext("Apagar a conta"));
        delete.add_css_class("destructive-action");
        buttons.append(&cancel);
        buttons.append(&delete);
        root.append(&question);
        root.append(&files);
        root.append(&buttons);
        Self {
            root,
            question,
            files,
            cancel,
            delete,
            target: RefCell::default(),
        }
    }
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        // what the services say goes under the accounts' card
        self.accounts.0.append(&self.login_note);
        self.accounts.0.append(&self.error);
        self.accounts.0.append(&self.result);
        self.add.set_valign(gtk::Align::Center);
        self.add_line.line.end.append(&self.add);
        self.adding.1.append(self.add_line.root());
        self.form.root.add_css_class("form-row");
        self.adding.1.append(&self.form.root);
        self.confirm.root.add_css_class("form-row");
        self.adding.1.append(&self.confirm.root);
        self.add.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.open_form()
        ));
        let form = &self.form;
        form.cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.close_form()
        ));
        form.create.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.create()
        ));
        form.name.connect_changed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |name| {
                let form = &view.form;
                // the login follows the name while nobody edited it
                if form.login.text() == *form.suggested.borrow() {
                    let suggestion = suggest_login(&name.text());
                    form.suggested.replace(suggestion.clone());
                    form.login.set_text(&suggestion);
                }
            }
        ));
        let check = glib::clone!(
            #[weak(rename_to = view)]
            self,
            move || view.form.create.set_sensitive(view.form.ready())
        );
        for entry in [&form.login, &form.password, &form.again] {
            let check = check.clone();
            entry.connect_changed(move |_| check());
        }
        // Enter goes on to the repetition, and from there creates the account
        form.password.connect_activate(glib::clone!(
            #[weak(rename_to = form_again)]
            form.again,
            move |_| {
                form_again.grab_focus();
            }
        ));
        form.again.connect_activate(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                if view.form.create.is_sensitive() {
                    view.create();
                }
            }
        ));
        form.at_first_login.connect_toggled(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |first| {
                view.form.passwords.set_visible(!first.is_active());
                view.form.create.set_sensitive(view.form.ready());
                if !first.is_active() {
                    view.form.password.grab_focus();
                }
            }
        ));
        escape(&self.adding.0, {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(view) = weak.upgrade() {
                    if view.form.root.is_visible() && !view.form.running.get() {
                        view.close_form();
                    }
                    view.close_confirm();
                }
            }
        });
        let confirm = &self.confirm;
        confirm.cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.close_confirm()
        ));
        confirm.delete.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.delete()
        ));
        column.append(&self.accounts.0);
        column.append(&self.adding.0);
    }

    /// Reads the greetd file again whenever it appears, changes or goes.
    fn watch_greetd_file(self: &Rc<Self>) {
        let file = gio::File::for_path(greetd_file());
        let Ok(monitor) = file.monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) else {
            return;
        };
        let weak = Rc::downgrade(self);
        monitor.connect_changed(move |_, _, _, _| {
            if let Some(view) = weak.upgrade() {
                view.autologin.replace(autologin_state());
                view.show();
            }
        });
        self.monitor.replace(Some(monitor));
    }

    fn show(self: &Rc<Self>) {
        let ready = self.source.ready();
        let accounts = self.source.accounts();
        let absent = ready && accounts.is_empty();
        // without the service nothing can be added: the line says why
        let reason = absent_text();
        self.add_line.unavailable(absent.then_some(reason.as_str()));
        self.add.set_sensitive(!absent);
        self.accounts.0.set_visible(!accounts.is_empty());
        let state = self.autologin.borrow().clone();
        note(
            &self.login_note,
            (state == Autologin::Absent && !absent).then(|| {
                gettext("O login automático precisa do greetd do KoemaOS: o arquivo de configuração dele não existe neste sistema.")
            })
            .as_deref(),
        );
        note(&self.error, self.source.error().as_deref());
        // the rows are made again at each change: they are few, and what they show is the service's
        self.building.set(true);
        for row in self.rows.borrow_mut().drain(..) {
            self.accounts.1.remove(&row);
        }
        for account in &accounts {
            let row = self.row(account, &accounts, &state);
            self.accounts.1.append(&row);
            self.rows.borrow_mut().push(row);
        }
        self.building.set(false);
    }

    /// The row of `account`.
    fn row(self: &Rc<Self>, account: &Listed, all: &[Listed], state: &Autologin) -> gtk::Box {
        let who = &account.account;
        let row = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let picture = gtk::Image::from_icon_name("avatar-default-symbolic");
        picture.set_pixel_size(PHOTO);
        if let Some(texture) = who
            .icon_file
            .as_deref()
            .and_then(|file| gdk::Texture::from_filename(file).ok())
        {
            picture.set_paintable(Some(&texture));
        }
        // the round cut is the box's: a GtkImage does not clip its own picture
        let round = gtk::Box::new(gtk::Orientation::Vertical, 0);
        round.add_css_class("avatar");
        round.set_overflow(gtk::Overflow::Hidden);
        round.append(&picture);
        round.set_valign(gtk::Align::Start);
        top.append(&round);
        let info = gtk::Box::new(gtk::Orientation::Vertical, 2);
        info.set_hexpand(true);
        let shown = if who.real_name.is_empty() {
            &who.user_name
        } else {
            &who.real_name
        };
        let name = gtk::Label::builder()
            .label(clean_name(shown))
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        name.add_css_class("card-name");
        let own = account.uid == u64::from(self.own);
        let mut details = format!("{} · {}", who.user_name, who.kind.name());
        if own {
            details.push_str(" · ");
            details.push_str(&gettext("sua conta"));
        }
        let details = status_label_with(&details);
        info.append(&name);
        info.append(&details);
        let delete_why = delete_block(all, account, self.own);
        let demote_why = demote_block(all, account);
        let why = wrapped();
        let reasons: Vec<String> = delete_why.iter().chain(demote_why.iter()).cloned().collect();
        note(&why, (!reasons.is_empty()).then(|| reasons.join(" ")).as_deref());
        info.append(&why);
        top.append(&info);
        row.append(&top);

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let promote = gtk::Button::with_label(&if account.is_administrator() {
            gettext("Tornar comum")
        } else {
            gettext("Tornar administrador")
        });
        promote.set_sensitive(demote_why.is_none() && !self.busy.get());
        let (path, becomes) = (
            account.path.clone(),
            if account.is_administrator() {
                Kind::Standard
            } else {
                Kind::Administrator
            },
        );
        promote.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.source.set_kind(&path, becomes)
        ));
        let erase = gtk::Button::with_label(&gettext("Apagar"));
        erase.set_sensitive(delete_why.is_none());
        let target = account.clone();
        erase.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.ask_delete(&target)
        ));
        controls.append(&promote);
        controls.append(&erase);
        row.append(&controls);

        // the automatic login
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let label = gtk::Label::builder()
            .label(gettext("Login automático"))
            .hexpand(true)
            .xalign(0.0)
            .build();
        let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
        switch.update_property(&[gtk::accessible::Property::Label(
            &gettext("Login automático de {conta}").replace("{conta}", &who.user_name),
        )]);
        let on = *state == Autologin::On(who.user_name.clone());
        switch.set_active(on);
        let usable = *state != Autologin::Absent && !self.busy.get();
        switch.set_sensitive(usable);
        label.set_sensitive(*state != Autologin::Absent);
        let login = who.user_name.clone();
        switch.connect_active_notify(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |switch| {
                if !view.building.get() {
                    view.switch_autologin(&login, switch.is_active());
                }
            }
        ));
        line.append(&label);
        line.append(&switch);
        row.append(&line);
        row.add_css_class("account-row");
        row
    }

    fn open_form(&self) {
        self.close_confirm();
        self.form.root.set_visible(true);
        self.add.set_visible(false);
        self.form.name.grab_focus();
    }

    fn close_form(&self) {
        self.form.forget();
        self.form.root.set_visible(false);
        self.add.set_visible(true);
        self.add.grab_focus();
    }

    fn close_confirm(&self) {
        self.confirm.root.set_visible(false);
        self.confirm.target.take();
    }

    /// Makes the account: the passwords are read once, and the entries are emptied at once.
    fn create(self: &Rc<Self>) {
        let form = &self.form;
        if !form.ready() {
            return;
        }
        let login = form.login.text().to_string();
        let real_name = form.name.text().to_string();
        let kind = if form.administrator.is_active() {
            Kind::Administrator
        } else {
            Kind::Standard
        };
        let password = (!form.at_first_login.is_active()).then(|| typed(&form.password));
        form.password.set_text("");
        form.again.set_text("");
        form.running.set(true);
        form.root.set_sensitive(false);
        let view = Rc::downgrade(self);
        self.source
            .create(&login, &real_name, kind, password, move |made| {
                if let Some(view) = view.upgrade() {
                    view.form.running.set(false);
                    view.form.root.set_sensitive(true);
                    if made {
                        view.close_form();
                    } else {
                        // refused: what is typed stays, the reason is above
                        view.form.create.set_sensitive(view.form.ready());
                        view.form.login.grab_focus();
                    }
                }
            });
    }

    fn ask_delete(&self, account: &Listed) {
        if self.form.root.is_visible() && !self.form.running.get() {
            self.close_form();
        }
        let shown = if account.account.real_name.is_empty() {
            &account.account.user_name
        } else {
            &account.account.real_name
        };
        self.confirm.question.set_label(
            &gettext("Apagar a conta de {nome} ({login})?")
                .replace("{nome}", &clean_name(shown))
                .replace("{login}", &account.account.user_name),
        );
        self.confirm.files.set_active(false);
        self.confirm.target.replace(Some(account.clone()));
        self.confirm.root.set_visible(true);
        self.confirm.cancel.grab_focus();
        // focusing before the question has a place scrolls the page to the top
        crate::view::bring_into_view_when_laid_out(&self.confirm.root);
    }

    fn delete(&self) {
        let Some(account) = self.confirm.target.take() else {
            return;
        };
        let remove_files = self.confirm.files.is_active();
        self.confirm.root.set_visible(false);
        // asked again against the list as it is now: the rule is the page's, not only the button's
        let all = self.source.accounts();
        if delete_block(&all, &account, self.own).is_none() {
            self.source.delete(account.uid, remove_files);
        }
    }

    /// Switches the automatic login for `login` on or off by the root helper, through `pkexec`.
    fn switch_autologin(self: &Rc<Self>, login: &str, on: bool) {
        let state = self.autologin.borrow().clone();
        if self.busy.get() || state == Autologin::Absent {
            return;
        }
        let wanted = if on {
            Autologin::On(login.to_owned())
        } else {
            Autologin::Off
        };
        // switching off an account that is not the one on is nothing to do
        if state == wanted || (!on && state != Autologin::On(login.to_owned())) {
            return;
        }
        self.busy.set(true);
        note(&self.result, None);
        let action = if on {
            Action::On(login.to_owned())
        } else {
            Action::Off
        };
        let view = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let code = gio::spawn_blocking(move || {
                autologin_command(&action)
                    .status()
                    .map(|status| status.code().unwrap_or(-1))
            })
            .await;
            let code = code.ok().and_then(Result::ok);
            if let Some(view) = view.upgrade() {
                view.busy.set(false);
                view.autologin.replace(autologin_state());
                note(
                    &view.result,
                    (code != Some(0)).then(|| autologin_failure_text(code)).as_deref(),
                );
                view.show();
            }
        });
        // the rows are made again once this switch's own signal is over
        let view = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(view) = view.upgrade() {
                view.show();
            }
        });
    }
}

/// A line under a name, cut at the page's width.
fn status_label_with(text: &str) -> gtk::Label {
    let label = status_label();
    label.set_label(text);
    label
}
