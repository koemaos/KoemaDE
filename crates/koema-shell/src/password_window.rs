//! The window where the Koema asks an administrator's password for polkit: a layer surface on
//! the Overlay layer over every monitor's content, with the keyboard to itself, and a card in
//! the middle in the Tema's words (`.password-backdrop`, `.password-window`). It shows what
//! [`Source::asking`] says and answers through [`Source`]; the password is only ever the
//! entry's text, which goes to [`Source::answer`] and is erased at once.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use koema_shell::polkit::{
    account,
    dbus::{Asking, Environment, Source},
};

/// What the window has asked for the Tema's rules: a name for each part.
const BACKDROP: &str = "password-backdrop";
const CARD: &str = "password-window";
/// In both Adwaita and Breeze, as an action's own icon may be in neither.
const GENERIC_ICON: &str = "system-lock-screen-symbolic";

/// Under every Tema: one written before this window existed still leaves it legible.
const FALLBACK_CSS: &str = ".password-backdrop { background: rgba(0, 0, 0, 0.45); } \
    .password-window { padding: 18px; border-radius: 12px; background: rgb(26, 31, 39); color: rgb(230, 233, 239); }";

struct Shown {
    window: gtk::ApplicationWindow,
    /// polkitd's cookie for the request this window is for.
    cookie: String,
    users: gtk::DropDown,
    prompt: gtk::Label,
    entry: gtk::Entry,
    message: gtk::Label,
    authenticate: gtk::Button,
    /// The uids of the dropdown's rows.
    uids: Vec<u32>,
}

thread_local! {
    static SHOWN: RefCell<Option<Rc<Shown>>> = const { RefCell::new(None) };
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(FALLBACK_CSS);
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_FALLBACK);
        }
        provider
    };
}

/// Starts the session's polkit agent on `system_bus`, with `helper`, and shows its requests.
pub fn start(
    app: &gtk::Application,
    system_bus: Option<&gio::DBusConnection>,
    helper: Box<dyn koema_shell::polkit::Helper>,
    report: impl Fn(Option<String>) + 'static,
) -> Source {
    FALLBACK.with(|_| ());
    let app = app.clone();
    Source::start(
        system_bus,
        Environment::from_env(),
        helper,
        move |source| follow(&app, source),
        report,
    )
}

/// Brings the window to what `source` is asking now.
fn follow(app: &gtk::Application, source: &Source) {
    let Some(asking) = source.asking() else {
        if let Some(shown) = SHOWN.take() {
            shown.window.destroy();
        }
        return;
    };
    let current = SHOWN.with_borrow(|shown| shown.clone());
    let shown = match current {
        Some(shown) if shown.cookie == asking.request.cookie => shown,
        old => {
            if let Some(old) = old {
                old.window.destroy();
            }
            let shown = Rc::new(build(app, source, &asking));
            SHOWN.set(Some(shown.clone()));
            shown.window.present();
            shown
        }
    };
    update(&shown, &asking);
}

fn build(app: &gtk::Application, source: &Source, asking: &Asking) -> Shown {
    let window = gtk::ApplicationWindow::new(app);
    window.init_layer_shell(); // before the window is realised
    window.set_layer(Layer::Overlay);
    window.set_namespace(Some("koema-password"));
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::Exclusive);
    window.remove_css_class("background");
    // what a screen reader says of the surface
    window.set_title(Some(&gettext("Autenticação necessária")));

    let request = &asking.request;
    let icon_name = request
        .icon
        .as_deref()
        .filter(|icon| {
            gdk::Display::default().is_some_and(|d| gtk::IconTheme::for_display(&d).has_icon(icon))
        })
        .unwrap_or(GENERIC_ICON);
    let icon = gtk::Image::from_icon_name(icon_name);
    icon.set_pixel_size(48);
    icon.set_valign(gtk::Align::Start);
    let title = gtk::Label::builder()
        .label(gettext("Autenticação necessária"))
        .xalign(0.0)
        .css_classes(["title-3"])
        .build();
    let message = gtk::Label::builder()
        .label(&request.message)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(48)
        .selectable(false)
        .build();
    let texts = gtk::Box::new(gtk::Orientation::Vertical, 6);
    texts.append(&title);
    texts.append(&message);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    head.append(&icon);
    head.append(&texts);

    // who types: a choice among several administrators, else the one
    let accounts: Vec<String> = request.uids.iter().map(|uid| account(*uid).shown()).collect();
    let names: Vec<&str> = accounts.iter().map(String::as_str).collect();
    let users = gtk::DropDown::from_strings(&names);
    // TRANSLATORS: names the list of administrators of whom polkit asks the password
    (users).update_property(&[gtk::accessible::Property::Label(&gettext("Quem digita a senha"))]);
    let user = gtk::Label::builder().xalign(0.0).build();
    users.set_visible(accounts.len() > 1);
    user.set_visible(accounts.len() <= 1);
    user.set_label(accounts.first().map_or("", String::as_str));

    let prompt = gtk::Label::builder().xalign(0.0).build();
    let entry = gtk::Entry::builder()
        // GTK's secure memory, erased when the text changes
        .buffer(&gtk::PasswordEntryBuffer::new())
        .visibility(false)
        .input_purpose(gtk::InputPurpose::Password)
        .hexpand(true)
        .sensitive(false)
        .build();
    let error = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(48)
        .css_classes(["password-error"])
        .visible(false)
        .build();
    let cancel = gtk::Button::with_label(&gettext("Cancelar"));
    let authenticate = gtk::Button::with_label(&gettext("Autenticar"));
    authenticate.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    buttons.append(&cancel);
    buttons.append(&authenticate);

    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class(CARD);
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);
    card.set_hexpand(true);
    card.set_vexpand(true);
    for child in [
        head.upcast_ref::<gtk::Widget>(),
        user.upcast_ref(),
        users.upcast_ref(),
        prompt.upcast_ref(),
        entry.upcast_ref(),
        error.upcast_ref(),
        buttons.upcast_ref(),
    ] {
        card.append(child);
    }
    let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
    backdrop.add_css_class(BACKDROP);
    backdrop.append(&card);
    window.set_child(Some(&backdrop));

    // the password leaves the entry only here, and the entry is emptied after it
    let submit = glib::clone!(
        #[strong]
        source,
        #[weak]
        entry,
        move || {
            let mut typed = typed(&entry);
            source.answer(&mut typed);
            entry.set_text("");
        }
    );
    let again = submit.clone();
    entry.connect_activate(move |_| again());
    authenticate.connect_clicked(move |_| submit());
    let giving_up = source.clone();
    cancel.connect_clicked(move |_| giving_up.cancel());
    let escape = gtk::EventControllerKey::new();
    escape.set_propagation_phase(gtk::PropagationPhase::Capture);
    let giving_up = source.clone();
    escape.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            giving_up.cancel();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    window.add_controller(escape);
    let chosen = source.clone();
    let uids = request.uids.clone();
    let of_rows = uids.clone();
    users.connect_selected_notify(move |users| {
        if let Some(uid) = of_rows.get(users.selected() as usize) {
            chosen.choose(*uid);
        }
    });

    Shown {
        window,
        cookie: request.cookie.clone(),
        users,
        prompt,
        entry,
        message: error,
        authenticate,
        uids,
    }
}

/// What `asking` changes in the window: who, the question, the last thing said, what can be
/// pressed.
fn update(shown: &Shown, asking: &Asking) {
    let row = shown.uids.iter().position(|uid| *uid == asking.uid);
    if let Some(row) = row.filter(|row| shown.users.selected() as usize != *row) {
        shown.users.set_selected(row as u32);
    }
    match &asking.prompt {
        Some(prompt) => {
            shown.prompt.set_label(&prompt.text);
            shown.prompt.set_visible(true);
            (shown.entry).update_property(&[gtk::accessible::Property::Label(&prompt.text)]);
            shown.entry.set_visibility(prompt.echo);
            shown.entry.set_input_purpose(if prompt.echo {
                gtk::InputPurpose::FreeForm
            } else {
                gtk::InputPurpose::Password
            });
        }
        None => shown.prompt.set_visible(false),
    }
    shown
        .message
        .set_label(asking.message.as_deref().unwrap_or_default());
    shown.message.set_visible(asking.message.is_some());
    let asked = asking.prompt.is_some();
    let was_asked = shown.entry.is_sensitive();
    shown.entry.set_sensitive(asked);
    shown.authenticate.set_sensitive(asked);
    // a new question: the keyboard goes to the entry, which is empty
    if asked && !was_asked {
        shown.entry.set_text("");
        shown.entry.grab_focus();
    }
}

/// What is typed in `entry`, copied once from its buffer's own memory into the one `String` that
/// [`koema_shell::polkit::dbus::Source::answer`] erases: `entry.text()` would leave a copy of
/// its own behind, never erased.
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
