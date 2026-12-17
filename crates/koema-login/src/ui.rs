//! The login screen: a card in the middle of the screen in the Tema's words (the classes of the
//! password window of the shell: `.password-backdrop`, `.password-window`, `.password-error`), with
//! the user, whatever greetd asks next, the messages PAM sent, and the buttons to reboot and power
//! off. It follows greetd's conversation one answer at a time: nothing is typed ahead, because
//! what is asked after the user depends on the account (a password that expired has no "Password:"
//! first, only "New password:").
//!
//! The password is only ever the entry's text: it goes to greetd in one request, and is erased in
//! the screen's memory and in greetd's socket buffer. It is never in a log, a tooltip or a name
//! that a screen reader is told.

use std::{
    cell::RefCell,
    io,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_config::appearance::ColorScheme;
use koema_shell::{
    power_menu::{self, Action, Session, dbus::Source as Power},
    wallpaper::plumagem,
};

use crate::{
    greetd::{Client, MessageType, Request, Response},
    pam,
};

/// Where the Tema's rules go: the same priority as in the shell, above the user-level ones.
const TEMA_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 2;
/// Under every Tema: one written before this screen existed still leaves it legible.
const FALLBACK_CSS: &str = ".password-backdrop { background: rgb(22, 27, 34); } \
    .password-window { padding: 18px; border-radius: 12px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); }";

pub struct Config {
    /// greetd's socket, `GREETD_SOCK`.
    pub socket: PathBuf,
    /// What greetd starts when the login is done: the Koema's session.
    pub session: Vec<String>,
    /// The Tema's CSS.
    pub css: String,
    /// Claro ou escuro, the Tema's: which Plumagem is behind the card.
    pub scheme: ColorScheme,
    /// Acessibilidade, as the system's file has it.
    pub accessibility: koema_config::appearance::Accessibility,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    /// Nothing asked of greetd: the user can be typed.
    Idle,
    /// A session being configured: greetd asks, and the screen answers.
    Auth,
    /// `start_session` sent: the screen ends as soon as greetd says so.
    Starting,
    /// `cancel_session` sent; `restart` asks the same user again right after.
    Cancelling { restart: bool },
    /// There is no greetd to talk to.
    Broken,
}

/// What greetd asked that the person answers: the label of the field.
struct Question {
    label: String,
    /// What is typed is shown (a `visible` message).
    echo: bool,
}

struct State {
    stage: Stage,
    /// A request is on its way: nothing else is sent until its answer.
    busy: bool,
    /// The messages PAM sent in this attempt, in its order.
    notices: Vec<String>,
    /// What went wrong, until the user starts again or gives up: it stays over the next attempt
    /// that is made for them, as after a wrong password.
    errors: Vec<String>,
    question: Option<Question>,
    /// A question was shown in this attempt: an error then is a refusal, and the same user is
    /// asked again; before one, it is only said, so that a greetd that always fails is no loop.
    asked: bool,
    user: String,
}

struct Ui {
    window: gtk::ApplicationWindow,
    user: gtk::Entry,
    question: gtk::Label,
    answer: gtk::Entry,
    /// What PAM said (`.password-notice`), and under it what went wrong (`.password-error`).
    notices: gtk::Label,
    notes: gtk::Label,
    enter: gtk::Button,
    cancel: gtk::Button,
    restart: gtk::Button,
    power_off: gtk::Button,
    state: RefCell<State>,
    client: Option<Arc<Mutex<Client>>>,
    session: Vec<String>,
    power: RefCell<Option<Power>>,
    /// Said by logind when an action was refused.
    power_error: RefCell<Option<String>>,
}

pub fn run(config: Config) -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.koema.Login")
        // no session bus here, and a second screen would be a mistake, not an activation
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let config = Rc::new(config);
    app.connect_activate(move |app| build(app, &config));
    app.run_with_args::<&str>(&[])
}

/// Whether the kernel's command line is the one of the boot menu's "vídeo seguro" entry
/// (`koema.video=seguro`, put there by koema-hw's /etc/grub.d file).
fn is_safe_video(command_line: &str) -> bool {
    command_line
        .split_whitespace()
        .any(|word| word == "koema.video=seguro")
}

/// Why GRUB chose the safe video by itself (`koema.motivo=`, the mark koema-hw keeps): `tentado`,
/// `seguro`; nothing when the user picked the entry.
fn safe_video_reason(command_line: &str) -> Option<&str> {
    command_line
        .split_whitespace()
        .find_map(|word| word.strip_prefix("koema.motivo="))
        .filter(|why| !why.is_empty())
}

fn build(app: &gtk::Application, config: &Config) {
    if let Some(display) = gdk::Display::default() {
        let fallback = gtk::CssProvider::new();
        fallback.load_from_string(FALLBACK_CSS);
        gtk::style_context_add_provider_for_display(
            &display,
            &fallback,
            gtk::STYLE_PROVIDER_PRIORITY_FALLBACK,
        );
        let tema = gtk::CssProvider::new();
        tema.load_from_string(&config.css);
        gtk::style_context_add_provider_for_display(&display, &tema, TEMA_PRIORITY);
        if let Some(settings) = gtk::Settings::default() {
            koema_shell::accessibility::apply_to_gtk(&settings, &config.accessibility);
        }
    }
    let window = gtk::ApplicationWindow::new(app);
    window.remove_css_class("background");
    // what a screen reader says of the window
    window.set_title(Some(&gettext("Entrar")));

    let title = gtk::Label::builder()
        .label(gettext("Entrar"))
        .xalign(0.0)
        .css_classes(["title-3"])
        .build();
    let user_label = gtk::Label::builder()
        .label(gettext("Usuário"))
        .xalign(0.0)
        .build();
    let user = gtk::Entry::builder().hexpand(true).build();
    user.update_property(&[gtk::accessible::Property::Label(&gettext("Usuário"))]);
    let question = gtk::Label::builder().xalign(0.0).visible(false).build();
    let answer = gtk::Entry::builder()
        // GTK's secure memory, erased when the text changes
        .buffer(&gtk::PasswordEntryBuffer::new())
        .visibility(false)
        .input_purpose(gtk::InputPurpose::Password)
        .hexpand(true)
        .visible(false)
        .build();
    let message = |class: &str| {
        gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(48)
            .css_classes([class])
            .visible(false)
            .build()
    };
    let notices = message("password-notice");
    let notes = message("password-error");
    // the "vídeo seguro" entry of the boot menu: say so, or the slow drawing looks like a fault
    let safe_video = message("password-notice");
    let command_line = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    if is_safe_video(&command_line) {
        safe_video.set_label(&match safe_video_reason(&command_line) {
            // the trial of a new driver or kernel never reached the screen, and GRUB came here
            Some("tentado") => gettext(
                "Vídeo seguro: o último início não chegou à tela, e o KoemaOS voltou sozinho para este modo. O driver da placa de vídeo não foi carregado. Para consertar, entre, abra um terminal e rode: sudo koema-hw instalar",
            ),
            Some("seguro") => gettext(
                "Vídeo seguro: depois de uma atualização faltou o driver da placa de vídeo para o kernel novo. Para consertar, entre, abra um terminal e rode: sudo koema-hw instalar",
            ),
            _ => gettext(
                "Vídeo seguro: o driver da placa de vídeo não foi carregado. Para voltar ao normal, reinicie e escolha KoemaOS no menu.",
            ),
        });
        safe_video.set_visible(true);
    }
    let cancel = gtk::Button::with_label(&gettext("Cancelar"));
    let enter = gtk::Button::with_label(&gettext("Entrar"));
    enter.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    buttons.append(&cancel);
    buttons.append(&enter);
    let restart = gtk::Button::with_label(&gettext("Reiniciar"));
    let power_off = gtk::Button::with_label(&gettext("Desligar"));
    let power = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    power.set_halign(gtk::Align::Start);
    power.append(&restart);
    power.append(&power_off);

    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("password-window");
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);
    card.set_hexpand(true);
    card.set_vexpand(true);
    for child in [
        title.upcast_ref::<gtk::Widget>(),
        safe_video.upcast_ref(),
        user_label.upcast_ref(),
        user.upcast_ref(),
        question.upcast_ref(),
        answer.upcast_ref(),
        notices.upcast_ref(),
        notes.upcast_ref(),
        buttons.upcast_ref(),
        power.upcast_ref(),
    ] {
        card.append(child);
    }
    let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
    backdrop.add_css_class("password-backdrop");
    backdrop.append(&card);
    let screen = gtk::Overlay::new();
    if !config.accessibility.high_contrast {
        screen.set_child(Some(&wallpaper(config.scheme)));
    }
    screen.add_overlay(&backdrop);
    screen.set_measure_overlay(&backdrop, true);
    window.set_child(Some(&screen));

    let (client, failed) = match Client::connect(&config.socket) {
        Ok(client) => (Some(Arc::new(Mutex::new(client))), None),
        Err(error) => (
            None,
            Some(
                gettext("Não foi possível falar com o greetd ({error}).")
                    .replace("{error}", &error.to_string()),
            ),
        ),
    };
    let ui = Rc::new(Ui {
        window: window.clone(),
        user,
        question,
        answer,
        notices,
        notes,
        enter,
        cancel,
        restart,
        power_off,
        state: RefCell::new(State {
            stage: if client.is_some() {
                Stage::Idle
            } else {
                Stage::Broken
            },
            busy: false,
            notices: Vec::new(),
            errors: failed.into_iter().collect(),
            question: None,
            asked: false,
            user: String::new(),
        }),
        client,
        session: config.session.clone(),
        power: RefCell::default(),
        power_error: RefCell::default(),
    });
    connect(&ui);
    ui.render();
    window.fullscreen();
    window.present();
    ui.user.grab_focus();
    follow_logind(&ui);
}

/// The Plumagem of `scheme`, whole on the monitor, under the Tema's veil. It is decoded off GTK's
/// thread and shows when it is ready: the field takes the keys meanwhile.
fn wallpaper(scheme: ColorScheme) -> gtk::Picture {
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let shown = picture.downgrade();
    glib::spawn_future_local(async move {
        let decode = move || gdk::Texture::from_bytes(&glib::Bytes::from_static(plumagem(scheme)));
        if let (Ok(Ok(texture)), Some(picture)) = (gio::spawn_blocking(decode).await, shown.upgrade()) {
            picture.set_paintable(Some(&texture));
        }
    });
    picture
}

fn connect(ui: &Rc<Ui>) {
    let this = ui.clone();
    ui.user.connect_activate(move |_| this.submit());
    let this = ui.clone();
    ui.answer.connect_activate(move |_| this.submit());
    let this = ui.clone();
    ui.enter.connect_clicked(move |_| this.submit());
    let this = ui.clone();
    ui.cancel.connect_clicked(move |_| this.give_up());
    let this = ui.clone();
    ui.restart.connect_clicked(move |_| this.act(Action::Restart));
    let this = ui.clone();
    ui.power_off.connect_clicked(move |_| this.act(Action::PowerOff));
    let escape = gtk::EventControllerKey::new();
    escape.set_propagation_phase(gtk::PropagationPhase::Capture);
    let this = ui.clone();
    escape.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            this.give_up();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    ui.window.add_controller(escape);
}

/// The buttons that reboot and power off follow what logind says is free, on the system bus.
fn follow_logind(ui: &Rc<Ui>) {
    let this = ui.clone();
    glib::spawn_future_local(async move {
        let Ok(bus) = gio::bus_get_future(gio::BusType::System).await else {
            return;
        };
        let changed = this.clone();
        let source = Power::start(Some(&bus), move |source| {
            *changed.power_error.borrow_mut() = source.shown(Session::default()).error;
            changed.render();
        });
        *this.power.borrow_mut() = Some(source);
        this.render();
    });
}

impl Ui {
    /// What the person did with Enter or the button: the user typed, or an answer given.
    fn submit(self: &Rc<Self>) {
        let (stage, busy, asked) = {
            let state = self.state.borrow();
            (state.stage, state.busy, state.question.is_some())
        };
        if busy {
            return;
        }
        match stage {
            Stage::Idle => {
                let user = self.user.text().trim().to_owned();
                if user.is_empty() {
                    return;
                }
                {
                    let mut state = self.state.borrow_mut();
                    state.stage = Stage::Auth;
                    state.errors.clear();
                    state.user = user.clone();
                }
                self.send(Request::CreateSession { username: user });
            }
            Stage::Auth if asked => {
                // the password leaves the entry only here, and the entry is emptied after it
                let response = typed(&self.answer);
                self.answer.set_text("");
                self.state.borrow_mut().question = None;
                self.send(Request::PostAuthMessageResponse {
                    response: Some(response),
                });
            }
            _ => {}
        }
    }

    /// Cancelar, or Escape: back to the user, whatever greetd had asked.
    fn give_up(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            if state.busy || !matches!(state.stage, Stage::Auth) {
                return;
            }
            state.stage = Stage::Cancelling { restart: false };
            state.errors.clear();
            state.notices.clear();
            state.question = None;
        }
        self.answer.set_text("");
        self.send(Request::CancelSession);
    }

    fn act(&self, action: Action) {
        if let Some(power) = self.power.borrow().as_ref() {
            power.act(action);
        }
    }

    /// Sends `request` where greetd is, without holding the screen: PAM can take its time (a wrong
    /// password is made to wait), and the answer comes back to be handled here.
    fn send(self: &Rc<Self>, request: Request) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.state.borrow_mut().busy = true;
        self.render();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let reply = gio::spawn_blocking(move || {
                client
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .call(request)
            })
            .await
            .unwrap_or_else(|_| Err(io::Error::other("the conversation with greetd stopped")));
            this.state.borrow_mut().busy = false;
            this.handle(reply);
            this.render();
        });
    }

    /// greetd's answer.
    fn handle(self: &Rc<Self>, reply: io::Result<Response>) {
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                let mut state = self.state.borrow_mut();
                state.stage = Stage::Broken;
                state.question = None;
                state.errors.push(
                    gettext("A conversa com o greetd falhou ({error}).")
                        .replace("{error}", &error.to_string()),
                );
                return;
            }
        };
        let stage = self.state.borrow().stage;
        match (stage, reply) {
            (Stage::Cancelling { restart }, _) => {
                let user = self.state.borrow().user.clone();
                if restart {
                    self.state.borrow_mut().stage = Stage::Auth;
                    self.state.borrow_mut().asked = false;
                    self.state.borrow_mut().notices.clear();
                    self.send(Request::CreateSession { username: user });
                } else {
                    self.state.borrow_mut().stage = Stage::Idle;
                }
            }
            (Stage::Starting, Response::Success) => {
                // greetd ends this screen in five seconds, and the session begins when it does
                std::process::exit(0);
            }
            (Stage::Auth, Response::Success) => {
                self.state.borrow_mut().stage = Stage::Starting;
                self.send(Request::StartSession {
                    cmd: self.session.clone(),
                    env: Vec::new(),
                });
            }
            (
                Stage::Auth,
                Response::AuthMessage {
                    auth_message_type: MessageType::Info | MessageType::Error,
                    auth_message,
                },
            ) => {
                // read first: PAM is answered with nothing, and goes on
                self.state.borrow_mut().notices.push(pam::notice(&auth_message));
                self.send(Request::PostAuthMessageResponse { response: None });
            }
            (
                Stage::Auth,
                Response::AuthMessage {
                    auth_message_type: kind,
                    auth_message,
                },
            ) => {
                let mut state = self.state.borrow_mut();
                state.asked = true;
                state.question = Some(Question {
                    label: pam::prompt(&auth_message),
                    echo: kind == MessageType::Visible,
                });
                // a new question: the field is empty, whatever the last one held
                drop(state);
                self.answer.set_text("");
            }
            (Stage::Auth | Stage::Starting, Response::Error { description, .. }) => {
                {
                    let mut state = self.state.borrow_mut();
                    let said = pam::failure(&description);
                    if state.errors.last() != Some(&said) {
                        state.errors.push(said);
                    }
                    state.question = None;
                    // refused after being asked: the same user is asked again, with the
                    // refusal said over it
                    let restart = state.stage == Stage::Auth && state.asked;
                    state.stage = Stage::Cancelling { restart };
                }
                self.send(Request::CancelSession);
            }
            _ => {}
        }
    }

    /// The widgets as the state says.
    fn render(&self) {
        let state = self.state.borrow();
        let idle = state.stage == Stage::Idle;
        let asking = state.question.is_some() && !state.busy;
        self.user.set_sensitive(idle && !state.busy);
        self.user.set_editable(idle);
        match &state.question {
            Some(question) => {
                self.question.set_label(&question.label);
                self.question.set_visible(true);
                self.answer.set_visible(true);
                self.answer
                    .update_property(&[gtk::accessible::Property::Label(&question.label)]);
                self.answer.set_visibility(question.echo);
                self.answer.set_input_purpose(if question.echo {
                    gtk::InputPurpose::FreeForm
                } else {
                    gtk::InputPurpose::Password
                });
            }
            None => {
                self.question.set_visible(false);
                self.answer.set_visible(false);
            }
        }
        let was_asked = self.answer.is_sensitive();
        self.answer.set_sensitive(asking);
        self.enter.set_sensitive(!state.busy && (idle || asking));
        self.cancel
            .set_visible(!matches!(state.stage, Stage::Idle | Stage::Broken));
        self.cancel
            .set_sensitive(!state.busy && state.stage == Stage::Auth);
        let power_error = self.power_error.borrow();
        let (notices, errors) = lines(&state, power_error.as_deref());
        self.notices.set_label(&notices);
        self.notices.set_visible(!notices.is_empty());
        self.notes.set_label(&errors);
        self.notes.set_visible(!errors.is_empty());
        let power = self.power.borrow();
        let free = |action| {
            power
                .as_ref()
                .is_some_and(|power| power_menu::allowed(power.service(), Session::default(), action))
        };
        self.restart.set_sensitive(free(Action::Restart));
        self.power_off.set_sensitive(free(Action::PowerOff));
        // the keyboard goes where the person types next
        if asking && !was_asked {
            self.answer.grab_focus();
        } else if idle && !state.busy && !self.user.has_focus() {
            self.user.grab_focus();
        }
    }
}

/// The two blocks of text under the field: what PAM said (a notice: the password expired, a lock's
/// time left), and what went wrong (a refusal, greetd failing, logind saying no). Each has its own
/// style, so a notice does not look like a failure.
fn lines(state: &State, power_error: Option<&str>) -> (String, String) {
    let notices = state.notices.join("\n");
    let errors: Vec<&str> = state
        .errors
        .iter()
        .map(String::as_str)
        .chain(power_error)
        .collect();
    (notices, errors.join("\n"))
}

/// What is typed in `entry`, copied once from its buffer's own memory into the one `String` that
/// is erased after it is sent: `entry.text()` would leave a copy of its own behind, never erased.
fn typed(entry: &gtk::Entry) -> String {
    use glib::translate::ToGlibPtr;
    let buffer = entry.buffer();
    // SAFETY: a live buffer's own NUL-ended text, read before anything can change it
    let bytes =
        unsafe { std::ffi::CStr::from_ptr(gtk::ffi::gtk_entry_buffer_get_text(buffer.to_glib_none().0)) };
    let mut typed = String::with_capacity(bytes.count_bytes());
    typed.push_str(std::str::from_utf8(bytes.to_bytes()).unwrap_or_default());
    typed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(notices: &[&str], errors: &[&str]) -> State {
        State {
            stage: Stage::Auth,
            busy: false,
            notices: notices.iter().map(ToString::to_string).collect(),
            errors: errors.iter().map(ToString::to_string).collect(),
            question: None,
            asked: false,
            user: String::new(),
        }
    }

    #[test]
    fn what_pam_says_is_a_notice_and_a_failure_stays_an_error() {
        let state = state(&["A senha venceu: é preciso trocá-la agora."], &["Senha errada."]);
        assert_eq!(
            lines(&state, Some("O sistema não deixou desligar.")),
            (
                "A senha venceu: é preciso trocá-la agora.".to_string(),
                "Senha errada.\nO sistema não deixou desligar.".to_string()
            )
        );
        assert_eq!(
            lines(&self::state(&[], &[]), None),
            (String::new(), String::new())
        );
    }

    #[test]
    fn safe_video_is_the_word_of_the_boot_entry_and_nothing_like_it() {
        assert!(is_safe_video(
            "BOOT_IMAGE=/vmlinuz-linux root=UUID=1 rw module_blacklist=nvidia koema.video=seguro\n"
        ));
        assert!(!is_safe_video("BOOT_IMAGE=/vmlinuz-linux root=UUID=1 rw"));
        assert!(!is_safe_video("root=UUID=1 koema.video=seguro2"));
        assert_eq!(
            safe_video_reason("rw koema.video=seguro koema.motivo=tentado\n"),
            Some("tentado")
        );
        assert_eq!(
            safe_video_reason("rw koema.video=seguro koema.motivo= quiet"),
            None
        );
        assert_eq!(safe_video_reason("rw koema.video=seguro"), None);
    }
}
