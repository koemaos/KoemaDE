//! The Avisos on screen: one layer surface for each Notificação the service says has one, in the
//! bottom right corner of the monitor the user is on, right above the Barra de Tarefas (and the
//! faixa de erros), stacked upwards. An Aviso never takes the keyboard and reserves no room: the
//! windows stay where they are. Each is its own surface so that each has its own Desfoque.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use koema_shell::notifications::{Image, MAX_PIXELS, Notification, Urgency, dbus::Service};

use crate::koemawm::Koemawm;

/// The Tema's name for an Aviso.
const CLASS: &str = "notification";
/// An Aviso's width; its height is what its text takes.
const WIDTH: i32 = 360;
/// Between an Aviso and the monitor's edge, the bar, and the next Aviso: the layer surface's
/// margins, as the Desfoque covers the whole surface.
const GAP: i32 = 8;
/// The key of the action a click on the Aviso itself is.
const DEFAULT: &str = "default";
/// The Tema's name for the entry of a Notificação in the Histórico.
const ENTRY_CLASS: &str = "calendar-panel-notification";
/// The letters a label of a card asks for: it takes the card's width, never widens it.
const NARROW: i32 = 12;
/// The most buttons of an Aviso: the app says how many actions it sends, and they share a row.
const MAX_BUTTONS: usize = 3;
/// The side of an Aviso's picture.
const PICTURE: i32 = 48;
/// The biggest picture file read: any program on the bus names the file, and it is decoded on
/// the main loop. Its pixels are held to [`MAX_PIXELS`] too, as a small file may declare many.
const MAX_FILE: u64 = 4 * 1024 * 1024;

struct Aviso {
    /// What it shows now.
    notification: Notification,
    window: gtk::ApplicationWindow,
    monitor: gdk::Monitor,
}

#[derive(Default)]
struct Avisos {
    app: Option<gtk::Application>,
    service: Option<Service>,
    koemawm: Option<Rc<Koemawm>>,
    /// From the bottom one up, as the service lists them.
    shown: Vec<Aviso>,
}

thread_local! {
    static AVISOS: RefCell<Avisos> = RefCell::default();
    /// Under every Tema: a Tema written before the Avisos existed still leaves them legible.
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(
            ".notification { padding: 12px; background: rgb(26, 31, 39); color: rgb(230, 233, 239); }",
        );
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_FALLBACK);
        }
        provider
    };
}

/// Shows the Avisos of `service` from now on.
pub fn follow(app: &gtk::Application, service: &Service, koemawm: Option<Rc<Koemawm>>) {
    FALLBACK.with(|_| ());
    AVISOS.with_borrow_mut(|avisos| {
        avisos.app = Some(app.clone());
        avisos.service = Some(service.clone());
        avisos.koemawm = koemawm;
    });
    service.follow(|_| show());
    // a window in tela cheia in front, as koemaWM's window list tells it: the Avisos that arrive
    // are kept off, and an urgent one goes over the window
    if let Some(koemawm) = AVISOS.with_borrow(|avisos| avisos.koemawm.clone()) {
        let (weak, service) = (Rc::downgrade(&koemawm), service.clone());
        koemawm.on_dispatch(move |changed| {
            let Some(koemawm) = weak.upgrade().filter(|_| changed) else {
                return;
            };
            let fullscreen = koemawm.received.borrow().fullscreen_in_front();
            if fullscreen != service.fullscreen() {
                service.set_fullscreen(fullscreen);
                show();
            }
        });
    }
    // an Aviso is never moved: when its monitor goes, `show` makes it anew where the user is
    if let Some(display) = gdk::Display::default() {
        display.monitors().connect_items_changed(|_, _, _, _| {
            glib::idle_add_local_once(show);
        });
    }
}

/// Makes the surfaces agree with what the service says is on screen.
fn show() {
    let Some((app, service)) =
        AVISOS.with_borrow(|avisos| Some((avisos.app.clone()?, avisos.service.clone()?)))
    else {
        return;
    };
    let wanted = service.on_screen();
    // those that ended, and those whose monitor went: the latter are shown again where the user is
    let gone: Vec<_> = AVISOS.with_borrow_mut(|avisos| {
        let stays =
            |aviso: &Aviso| aviso.monitor.is_valid() && wanted.iter().any(|n| n.id == aviso.notification.id);
        let (kept, gone) = std::mem::take(&mut avisos.shown).into_iter().partition(stays);
        avisos.shown = kept;
        gone
    });
    for aviso in gone {
        aviso.window.destroy();
    }
    let Some(monitor) = monitor_of_the_user() else {
        return;
    };
    let locked = session_locked();
    AVISOS.with_borrow_mut(|avisos| {
        let mut shown = std::mem::take(&mut avisos.shown);
        for notification in wanted {
            match shown
                .iter_mut()
                .find(|aviso| aviso.notification.id == notification.id)
            {
                // replaced: the same surface, in place
                Some(aviso) if aviso.notification != notification => {
                    fill(&aviso.window, &notification, &service);
                    // not again for buttons that went with their app
                    let said = |n: &Notification| (n.summary.clone(), n.body.clone());
                    if said(&aviso.notification) != said(&notification) {
                        announce(&aviso.window, &notification, locked);
                    }
                    aviso.notification = notification;
                }
                Some(_) => {}
                None => shown.push(Aviso {
                    window: window_on(&app, &monitor, &notification, &service, locked),
                    notification,
                    monitor: monitor.clone(),
                }),
            }
        }
        // each above the ones under it on its monitor
        for (index, aviso) in shown.iter().enumerate() {
            let below = shown[..index]
                .iter()
                .filter(|below| below.monitor == aviso.monitor);
            let bottom = below.map(|below| height(&below.window) + GAP).sum::<i32>() + GAP;
            aviso.window.set_margin(Edge::Bottom, bottom);
            // an urgent one over a window in tela cheia, which is in front of the layer of the
            // others
            let urgent = aviso.notification.urgency == Urgency::Critical;
            let layer = if urgent && service.fullscreen() {
                Layer::Overlay
            } else {
                Layer::Top
            };
            if aviso.window.layer() != layer {
                aviso.window.set_layer(layer);
            }
            // gtk4-layer-shell takes a new height only from a new default size
            aviso.window.set_default_size(WIDTH, height(&aviso.window));
        }
        avisos.shown = shown;
    });
}

/// Whether koemaWM says the session is locked, as of now: what it already sent is taken in first,
/// since a notification may be handled before the main loop reads the socket. A koemaWM that
/// does not tell the lock (older than version 17) is never said to be locked.
fn session_locked() -> bool {
    AVISOS.with_borrow(|avisos| {
        avisos.koemawm.as_ref().is_some_and(|koemawm| {
            koemawm.catch_up();
            koemawm.received.borrow().session_locked
        })
    })
}

/// The monitor the user is on, as koemaWM tells it; the first one from a koemaWM that does not.
fn monitor_of_the_user() -> Option<gdk::Monitor> {
    let monitors: Vec<gdk::Monitor> = gdk::Display::default()?.monitors().iter().flatten().collect();
    let told = AVISOS.with_borrow(|avisos| avisos.koemawm.as_ref()?.received.borrow().active_output.clone());
    let of_output = monitors.iter().find(|monitor| {
        let output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()
            .and_then(|monitor| monitor.wl_output());
        output.is_some() && output == told
    });
    of_output.or(monitors.first()).cloned()
}

/// The height the content of an Aviso takes at [`WIDTH`].
fn height(window: &gtk::ApplicationWindow) -> i32 {
    let content = window.child().expect("an Aviso has its content");
    content.measure(gtk::Orientation::Vertical, WIDTH).1
}

fn window_on(
    app: &gtk::Application,
    monitor: &gdk::Monitor,
    notification: &Notification,
    service: &Service,
    locked: bool,
) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::new(app);
    window.init_layer_shell(); // before the window is realised
    window.set_monitor(Some(monitor));
    window.set_layer(Layer::Top);
    window.set_namespace(Some("koema-notification"));
    window.set_anchor(Edge::Bottom, true);
    window.set_anchor(Edge::Right, true);
    window.set_margin(Edge::Right, GAP);
    // whoever is typing goes on typing
    window.set_keyboard_mode(KeyboardMode::None);
    // the Aviso draws everything, as the bar does
    window.remove_css_class("background");
    fill(&window, notification, service);
    window.set_default_size(WIDTH, height(&window));
    window.connect_map(|window| crate::blur::request(window, CLASS));
    window.present();
    announce(&window, notification, locked);
    window
}

/// Puts what `notification` says in `window`, in place of what was there.
fn fill(window: &gtk::ApplicationWindow, notification: &Notification, service: &Service) {
    // what a screen reader says of the surface
    window.set_title(Some(&format!(
        "{}: {}",
        app_name(notification),
        notification.summary
    )));
    let aviso = card(notification, service, false);
    aviso.set_size_request(WIDTH, -1);
    // the pointer over it holds its time
    let id = notification.id;
    let motion = gtk::EventControllerMotion::new();
    let (entered, left) = (service.clone(), service.clone());
    motion.connect_enter(move |_, _, _| entered.hover(id, true));
    motion.connect_leave(move |_| left.hover(id, false));
    aviso.add_controller(motion);
    window.set_child(Some(&aviso));
}

/// The name of the app of `notification`, for one that gives none too.
fn app_name(notification: &Notification) -> String {
    match notification.app_name.as_str() {
        "" => gettext("Notificação"),
        name => name.to_owned(),
    }
}

/// What `notification` says, with its buttons: an Aviso, or with `entry` its entry in the
/// Histórico, which the Tema names apart, shows when it arrived, and has a button for the
/// default action too, as only the pointer reaches a click on the card itself.
pub fn card(notification: &Notification, service: &Service, entry: bool) -> gtk::Box {
    let id = notification.id;
    let app_name = app_name(notification);
    let aviso = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    aviso.add_css_class(if entry { ENTRY_CLASS } else { CLASS });
    if let Some(picture) = picture(notification) {
        picture.set_valign(gtk::Align::Start);
        picture.add_css_class("notification-picture");
        aviso.append(&picture);
    }
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);

    let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    // what an app says of itself is text, never markup
    let app = gtk::Label::new(Some(&app_name));
    app.add_css_class("notification-app");
    app.set_xalign(0.0);
    app.set_hexpand(true);
    app.set_ellipsize(gtk::pango::EllipsizeMode::End);
    app.set_max_width_chars(NARROW);
    top.append(&app);
    if notification.urgency == Urgency::Critical {
        aviso.add_css_class("critical");
        // said in words too: colour alone does not tell everyone
        let urgent = gtk::Label::new(Some(&gettext("Urgente")));
        urgent.add_css_class("notification-urgent");
        top.append(&urgent);
    }
    if let Some(at) = glib::DateTime::from_unix_local(notification.at)
        .ok()
        .filter(|_| entry)
    {
        let time = gtk::Label::new(at.format("%H:%M").ok().as_deref());
        time.add_css_class("notification-time");
        top.append(&time);
    }
    let dismiss = gtk::Button::from_icon_name("window-close-symbolic");
    dismiss.add_css_class("notification-dismiss");
    dismiss.set_tooltip_text(Some(&gettext("Dispensar")));
    dismiss.update_property(&[gtk::accessible::Property::Label(&gettext("Dispensar"))]);
    let dismissed = service.clone();
    // out of the click: it closes the surface the button is on
    dismiss.connect_clicked(move |_| {
        let service = dismissed.clone();
        glib::idle_add_local_once(move || service.dismiss(id));
    });
    top.append(&dismiss);
    text.append(&top);

    let summary = gtk::Label::new(Some(&notification.summary));
    summary.add_css_class("notification-summary");
    lines(&summary, 2);
    text.append(&summary);
    if !notification.body.is_empty() {
        let body = gtk::Label::new(None);
        // filtered by the model: only what a label takes
        body.set_markup(&notification.body);
        body.add_css_class("notification-body");
        lines(&body, 4);
        text.append(&body);
    }
    // what the app offers besides the click on the Aviso itself; none once the app is gone
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.add_css_class("notification-actions");
    buttons.set_homogeneous(true);
    let (default, offered): (Vec<_>, Vec<_>) = notification
        .actions
        .iter()
        .partition(|action| action.key == DEFAULT);
    let default = default.into_iter().take(if entry { 1 } else { 0 });
    for action in default.chain(offered.into_iter().take(MAX_BUTTONS)) {
        let name = match action.label.as_str() {
            "" => gettext("Abrir"),
            label => label.to_owned(),
        };
        let button = gtk::Button::with_label(&name);
        button.add_css_class("notification-action");
        if let Some(label) = button.child().and_downcast::<gtk::Label>() {
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(NARROW);
        }
        let (service, key) = (service.clone(), action.key.clone());
        button.connect_clicked(move |_| invoke(&service, id, &key));
        buttons.append(&button);
    }
    if buttons.first_child().is_some() {
        text.append(&buttons);
    }
    aviso.append(&text);

    // a click anywhere else on it is the default action, when the app has one
    if notification.actions.iter().any(|action| action.key == DEFAULT) {
        aviso.add_css_class("activatable");
        let click = gtk::GestureClick::new();
        let clicked = service.clone();
        click.connect_released(move |click, _, _, _| {
            click.set_state(gtk::EventSequenceState::Claimed);
            invoke(&clicked, id, DEFAULT);
        });
        aviso.add_controller(click);
    }
    aviso
}

/// Has a screen reader say the Aviso of `window`, which never takes the focus. Only once the
/// window is presented: before that, GTK has nobody to tell.
fn announce(window: &gtk::ApplicationWindow, notification: &Notification, locked: bool) {
    // locked, the one at the lock screen may be anybody, and the room hears the reader: nothing
    // of a notification is said, not even its app
    if locked {
        return;
    }
    let said = match notification.urgency {
        Urgency::Critical => gtk::AccessibleAnnouncementPriority::High,
        _ => gtk::AccessibleAnnouncementPriority::Medium,
    };
    if let (Some(aviso), Some(title)) = (window.child(), window.title()) {
        aviso.announce(&title, said);
        // GTK 4.24's announcement never reached Orca 51 (seen in the VM): Orca is told directly
        // shortcut: a stack where both work says the Aviso twice; drop one then
        koema_shell::accessibility::say(&title);
    }
}

/// The user chose the action `key` of the Notificação `id`: its app gets a token of the Koema
/// Shell's, as an app launched from the bar does, which koemaWM takes to bring its window to
/// the user.
fn invoke(service: &Service, id: u32, key: &str) {
    let context = gdk::Display::default().map(|display| display.app_launch_context());
    let token = context.and_then(|context| context.startup_notify_id(None::<&gio::AppInfo>, &[]));
    let (service, key) = (service.clone(), key.to_owned());
    // out of the click: it may close the surface clicked
    glib::idle_add_local_once(move || service.invoke(id, &key, token.as_deref()));
}

/// A label of an Aviso: from the left, wrapped, cut after `count` lines.
fn lines(label: &gtk::Label, count: i32) {
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_lines(count);
    label.set_max_width_chars(NARROW);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
}

/// The picture of a Notificação; none when it names none, or one that cannot be shown.
fn picture(notification: &Notification) -> Option<gtk::Image> {
    let image = match notification.image.as_ref()? {
        Image::Pixels(pixels) => {
            let format = if pixels.has_alpha {
                gdk::MemoryFormat::R8g8b8a8
            } else {
                gdk::MemoryFormat::R8g8b8
            };
            let bytes = glib::Bytes::from(&pixels.bytes[..]);
            let stride = usize::try_from(pixels.rowstride).ok()?;
            let texture = gdk::MemoryTexture::new(pixels.width, pixels.height, format, &bytes, stride);
            gtk::Image::from_paintable(Some(&texture))
        }
        Image::File(file) => {
            // shortcut: decoded on the main loop, so only a regular file of a few megabytes; load it aside if a big picture is ever seen holding the shell
            let regular = std::fs::metadata(file).is_ok_and(|file| file.is_file() && file.len() <= MAX_FILE);
            // read from the file's header, before anything is decoded
            let (_, width, height) = regular
                .then(|| gtk::gdk_pixbuf::Pixbuf::file_info(file))
                .flatten()?;
            let bytes = usize::try_from(width)
                .ok()?
                .checked_mul(usize::try_from(height).ok()?)?
                .checked_mul(4)?;
            let texture = (bytes <= MAX_PIXELS)
                .then(|| gdk::Texture::from_filename(file).ok())
                .flatten()?;
            gtk::Image::from_paintable(Some(&texture))
        }
        // the one name Breeze lacks that the Shell's own aviso uses (see the Painel's `icon`)
        Image::Named(name) if name == koema_shell::updates::notice::ICON => {
            gtk::Image::from_gicon(&gio::ThemedIcon::from_names(&[
                name,
                "system-software-update-symbolic",
            ]))
        }
        Image::Named(name) => gtk::Image::from_icon_name(name),
    };
    image.set_pixel_size(PICTURE);
    Some(image)
}
