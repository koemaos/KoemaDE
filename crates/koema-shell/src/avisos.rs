//! The Avisos on screen: one layer surface for each Notificação the service says has one, on the
//! monitor the user is on. With the Ilha on that monitor an Aviso hangs from it, as the Painel of
//! a Widget does: under the Widget of notifications (under the middle of the bar when it is not
//! there), born from it and going back into it, stacked downwards. Without the Ilha it is in the
//! bottom right corner, right above the Barra de Tarefas (and the faixa de erros), stacked
//! upwards. While a Painel of the Ilha is open its monitor's Avisos give way to it, their time
//! held. An Aviso never takes the keyboard and reserves no room: the windows stay where they are.
//! Each is its own surface so that each has its own Desfoque.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use gdk4_wayland::prelude::WaylandSurfaceExtManual;
use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use koema_shell::{
    notifications::{Image, MAX_PIXELS, Notification, REMINDER, Urgency, dbus::Service},
    panel as model,
    usage::view::{Icon, sized_glyph},
};

use crate::{bar::panel, island_bars, koema_comp::KoemaComp};

/// The Tema's name for an Aviso.
const CLASS: &str = "notification";
/// An Aviso's width; its height is what its text takes.
const WIDTH: i32 = 360;
/// The narrowest an Aviso gets under a narrow Ilha, where it follows the Ilha's width.
const MIN_WIDTH: i32 = 280;
/// Between an Aviso and the monitor's edge, the bar, and the next Aviso: the layer surface's
/// margins, as the Desfoque covers the whole surface.
const GAP: i32 = 8;
/// The key of the action a click on the Aviso itself is.
const DEFAULT: &str = "default";
/// How long an Aviso waits for the Widget of notifications to be laid out, and how many times.
const SETTLE: Duration = Duration::from_millis(25);
const MAX_SETTLING: u32 = 20;
/// The Tema's name for the Widget of the Ilha that counts the Notificações.
const NOTIFICATIONS: &str = "island-notifications";
/// The Tema's name for the entry of a Notificação in the Histórico.
const ENTRY_CLASS: &str = "calendar-panel-notification";
/// The letters a label of a card asks for: it takes the card's width, never widens it.
const NARROW: i32 = 12;
/// The most buttons of an Aviso: the app says how many actions it sends, and they share a row.
const MAX_BUTTONS: usize = 3;
/// The side of an Aviso's picture.
const PICTURE: i32 = 48;
/// The side of the icon a Lembrete's Aviso draws, in the middle of [`PICTURE`]'s room: 2 px
/// strokes, where the icon theme's block fills the 48.
const REMINDER_PICTURE: i32 = 32;
/// The biggest picture file read: any program on the bus names the file, and it is decoded on
/// the main loop. Its pixels are held to [`MAX_PIXELS`] too, as a small file may declare many.
const MAX_FILE: u64 = 4 * 1024 * 1024;

/// Where an Aviso is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hang {
    /// In the bottom right corner, above the Barra de Tarefas.
    Corner,
    /// Under the Ilha, born from it.
    Ilha,
}

/// Where the Avisos of a monitor with the Ilha hang from.
struct Spot {
    /// What each is born from and goes back into: the Widget of notifications, else the bar.
    origin: gtk::Widget,
    /// The bar the origin is in.
    bar: gtk::ApplicationWindow,
    /// The Widget of notifications has come to the bar and has not been laid out yet: where it
    /// ends up, and where the bar does, is not known for a frame or two.
    settling: bool,
}

struct Aviso {
    /// What it shows now.
    notification: Notification,
    window: gtk::ApplicationWindow,
    monitor: gdk::Monitor,
    hang: Hang,
}

#[derive(Default)]
struct Avisos {
    app: Option<gtk::Application>,
    service: Option<Service>,
    koema_comp: Option<Rc<KoemaComp>>,
    /// In the order the service lists them: the first is the one nearest the Ilha, or at the
    /// bottom of the corner.
    shown: Vec<Aviso>,
    /// The Avisos the service has on screen that have no surface, because a Painel of the Ilha is
    /// open: their time is held for as long.
    held: HashSet<u32>,
    /// What each Aviso on screen was said as (its title and its text): a Notificação is said once,
    /// as it comes, and not again each time its surface is made anew or comes out of the Ilha.
    said: HashMap<u32, (String, String)>,
}

thread_local! {
    static AVISOS: RefCell<Avisos> = RefCell::default();
    /// Whether a [`refresh`] waits for the main loop.
    static REFRESHING: Cell<bool> = const { Cell::new(false) };
    /// How many times an Aviso has waited for the Widget of notifications to be laid out.
    static SETTLING: Cell<u32> = const { Cell::new(0) };
    /// Under every Tema: a Tema written before the Avisos existed still leaves them legible.
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(
            ".notification { padding: 12px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); }",
        );
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_FALLBACK);
        }
        provider
    };
}

/// Shows the Avisos of `service` from now on.
pub fn follow(app: &gtk::Application, service: &Service, koema_comp: Option<Rc<KoemaComp>>) {
    FALLBACK.with(|_| ());
    AVISOS.with_borrow_mut(|avisos| {
        avisos.app = Some(app.clone());
        avisos.service = Some(service.clone());
        avisos.koema_comp = koema_comp;
    });
    service.follow(|_| show());
    // a window in tela cheia in front, as Koema Comp's window list tells it: the Avisos that arrive
    // are kept off, and an urgent one goes over the window
    if let Some(koema_comp) = AVISOS.with_borrow(|avisos| avisos.koema_comp.clone()) {
        let (weak, service) = (Rc::downgrade(&koema_comp), service.clone());
        koema_comp.on_dispatch(move |changed| {
            let Some(koema_comp) = weak.upgrade().filter(|_| changed) else {
                return;
            };
            let fullscreen = koema_comp.received.borrow().fullscreen_in_front();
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

/// Makes the surfaces agree with what the service says is on screen, as soon as the main loop is
/// free: for what the Ilha and the Painéis do, which come in bursts.
pub fn refresh() {
    if !REFRESHING.replace(true) {
        glib::idle_add_local_once(|| {
            REFRESHING.set(false);
            show();
        });
    }
}

/// [`refresh`] after `delay`: the Avisos that come out of the Ilha when a Painel of it closes wait
/// for the Painel to be back inside it.
pub fn refresh_in(delay: Duration) {
    glib::timeout_add_local_once(delay, show);
}

/// Makes the surfaces agree with what the service says is on screen.
fn show() {
    let Some((app, service)) =
        AVISOS.with_borrow(|avisos| Some((avisos.app.clone()?, avisos.service.clone()?)))
    else {
        return;
    };
    let wanted = service.on_screen();
    let fullscreen = service.fullscreen();
    // under the Ilha when the monitor has one drawn; an urgent one over a window in tela cheia, in
    // front of the Ilha, has nothing to hang from
    let hang_of = |monitor: &gdk::Monitor, notification: &Notification| {
        let over_the_window = fullscreen && notification.urgency == Urgency::Critical;
        match island_bars::drawn_on(monitor).is_empty() || over_the_window {
            true => Hang::Corner,
            false => Hang::Ilha,
        }
    };
    // a Painel of the Ilha has the room of the Avisos that hang from it
    let gives_way = |monitor: &gdk::Monitor, hang: Hang| hang == Hang::Ilha && panel::island_open_on(monitor);
    // those that ended, those whose monitor went, and those that are not where they would be now
    // (the Ilha came or went, a Painel opened): the latter are shown again, where the user is, if
    // the Painel lets them
    let gone: Vec<_> = AVISOS.with_borrow_mut(|avisos| {
        let stays = |aviso: &Aviso| {
            let Some(notification) = wanted.iter().find(|n| n.id == aviso.notification.id) else {
                return false;
            };
            let hang = hang_of(&aviso.monitor, notification);
            aviso.monitor.is_valid() && hang == aviso.hang && !gives_way(&aviso.monitor, hang)
        };
        let (kept, gone) = std::mem::take(&mut avisos.shown).into_iter().partition(stays);
        avisos.shown = kept;
        gone
    });
    for aviso in gone {
        // the pointer's hold on it goes with its surface: no leave comes from a surface destroyed
        service.hover(aviso.notification.id, false);
        aviso.window.destroy();
    }
    let monitor = monitor_of_the_user();
    let locked = session_locked();
    AVISOS.with_borrow_mut(|avisos| {
        let mut shown = std::mem::take(&mut avisos.shown);
        for notification in wanted.iter().cloned() {
            match shown
                .iter_mut()
                .find(|aviso| aviso.notification.id == notification.id)
            {
                // replaced: the same surface, in place
                Some(aviso) if aviso.notification != notification => {
                    fill(&aviso.window, &notification, &service);
                    aviso.notification = notification;
                }
                Some(_) => {}
                None => {
                    let Some(monitor) = &monitor else { continue };
                    let hang = hang_of(monitor, &notification);
                    if gives_way(monitor, hang) {
                        continue;
                    }
                    let place = (hang == Hang::Ilha).then(|| spot(monitor)).flatten();
                    // the Widget that comes with the first Notificação is not laid out yet: it
                    // waits a frame or two, held, to be born from where the Widget ends up
                    let settling = place.as_ref().is_some_and(|place| place.settling);
                    if settling && SETTLING.replace(SETTLING.get() + 1) < MAX_SETTLING {
                        glib::timeout_add_local_once(SETTLE, show);
                        continue;
                    }
                    SETTLING.set(0);
                    shown.push(Aviso {
                        window: window_on(
                            &app,
                            monitor,
                            &notification,
                            &service,
                            (hang, place.as_ref()),
                            avisos.koema_comp.as_deref(),
                        ),
                        notification,
                        monitor: monitor.clone(),
                        hang,
                    });
                }
            }
        }
        // said once, as it comes, with a surface or not: a Painel of the Ilha open takes the
        // surface, not the Notificação, and not again for buttons that went with their app
        let said_before = std::mem::take(&mut avisos.said);
        for notification in &wanted {
            let text = (notification.summary.clone(), notification.body.clone());
            if said_before.get(&notification.id) != Some(&text) {
                let aviso = shown
                    .iter()
                    .find(|aviso| aviso.notification.id == notification.id);
                announce(aviso.map(|aviso| &aviso.window), notification, locked);
            }
            avisos.said.insert(notification.id, text);
        }
        // each one after the ones before it on its monitor, its way
        for (index, aviso) in shown.iter().enumerate() {
            let before = shown[..index]
                .iter()
                .filter(|before| before.monitor == aviso.monitor && before.hang == aviso.hang);
            let room = before.map(|before| height(before) + GAP).sum::<i32>() + GAP;
            match aviso.hang {
                Hang::Corner => aviso.window.set_margin(Edge::Bottom, room),
                Hang::Ilha => {
                    aviso.window.set_margin(Edge::Top, room);
                    // under what it hangs from, which moves with the Ilha
                    let left =
                        spot(&aviso.monitor).and_then(|spot| left_under(&spot, &aviso.monitor, width(aviso)));
                    aviso.window.set_margin(Edge::Left, left.unwrap_or(model::EDGE));
                }
            }
            // an urgent one over a window in tela cheia, which is in front of the layer of the
            // others
            let urgent = aviso.notification.urgency == Urgency::Critical;
            let layer = if urgent && fullscreen {
                Layer::Overlay
            } else {
                Layer::Top
            };
            if aviso.window.layer() != layer {
                aviso.window.set_layer(layer);
            }
            // gtk4-layer-shell takes a new height only from a new default size
            aviso.window.set_default_size(width(aviso), height(aviso));
        }
        avisos.shown = shown;
    });
    // an Aviso the service has on screen and that has no surface (a Painel of the Ilha is open, or
    // there is no monitor) keeps its time: the pointer's way of holding it
    let (hold, release) = AVISOS.with_borrow_mut(|avisos| {
        let on_screen: HashSet<u32> = avisos.shown.iter().map(|aviso| aviso.notification.id).collect();
        let waiting: HashSet<u32> = wanted
            .iter()
            .map(|n| n.id)
            .filter(|id| !on_screen.contains(id))
            .collect();
        let hold: Vec<_> = waiting.difference(&avisos.held).copied().collect();
        let release: Vec<_> = avisos.held.difference(&waiting).copied().collect();
        avisos.held = waiting;
        (hold, release)
    });
    for id in hold {
        service.hover(id, true);
    }
    for id in release {
        service.hover(id, false);
    }
}

/// Where the Avisos of a monitor with the Ilha hang from: the Widget of notifications, in the
/// first bar that has it laid out; else the bar nearest the Avisos, whole. Nothing without a bar
/// that draws.
fn spot(monitor: &gdk::Monitor) -> Option<Spot> {
    let bars = island_bars::drawn_on(monitor);
    let mut settling = false;
    for (bar, content) in &bars {
        match notifications_in(content.upcast_ref()) {
            Some((widget, true)) => {
                return Some(Spot {
                    origin: widget,
                    bar: bar.clone(),
                    settling: false,
                });
            }
            Some((_, false)) => settling = true,
            None => {}
        }
    }
    let (bar, content) = bars.last()?;
    Some(Spot {
        origin: content.clone().upcast(),
        bar: bar.clone(),
        settling,
    })
}

/// What a card that comes out of the Ilha on `monitor` is born from: where the Avisos hang from.
pub(crate) fn origin_on(monitor: &gdk::Monitor) -> Option<gtk::Widget> {
    spot(monitor).map(|spot| spot.origin)
}

/// The Widget of notifications under `widget`, and whether it has a size on screen yet; none when
/// it is not on the bar or is hidden.
fn notifications_in(widget: &gtk::Widget) -> Option<(gtk::Widget, bool)> {
    if widget.has_css_class(NOTIFICATIONS) {
        return widget
            .is_visible()
            .then(|| (widget.clone(), widget.is_mapped() && widget.width() > 0));
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        if let Some(found) = notifications_in(&next) {
            return Some(found);
        }
        child = next.next_sibling();
    }
    None
}

/// How far from the monitor's left edge an Aviso goes to hang from `spot`: a tab of the bar, under
/// what it comes from. `None` before that is laid out.
fn left_under(spot: &Spot, monitor: &gdk::Monitor, width: i32) -> Option<i32> {
    let at = spot.origin.compute_bounds(&spot.bar)?;
    let monitor_width = monitor.geometry().width();
    let bar_width = spot.bar.width();
    let bar_left = model::bar_left(monitor_width, bar_width, spot.bar.is_anchor(Edge::Left));
    let place = (bar_left + at.x().round() as i32, at.width().round() as i32);
    Some(model::left_margin_under(
        monitor_width,
        place,
        width,
        (bar_left, bar_width),
        model::EDGE,
    ))
}

/// Whether Koema Comp says the session is locked, as of now: what it already sent is taken in first,
/// since a notification may be handled before the main loop reads the socket. A Koema Comp that
/// does not tell the lock (older than version 17) is never said to be locked.
fn session_locked() -> bool {
    AVISOS.with_borrow(|avisos| {
        avisos.koema_comp.as_ref().is_some_and(|koema_comp| {
            koema_comp.catch_up();
            koema_comp.received.borrow().session_locked
        })
    })
}

/// The monitor the user is on, as Koema Comp tells it; the first one from a Koema Comp that does not.
fn monitor_of_the_user() -> Option<gdk::Monitor> {
    let monitors: Vec<gdk::Monitor> = gdk::Display::default()?.monitors().iter().flatten().collect();
    let told = AVISOS.with_borrow(|avisos| {
        avisos
            .koema_comp
            .as_ref()?
            .received
            .borrow()
            .active_output
            .clone()
    });
    let of_output = monitors.iter().find(|monitor| {
        let output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()
            .and_then(|monitor| monitor.wl_output());
        output.is_some() && output == told
    });
    of_output.or(monitors.first()).cloned()
}

/// The width of an Aviso: [`WIDTH`], less under a narrow Ilha.
fn width(aviso: &Aviso) -> i32 {
    width_for(aviso.hang, spot(&aviso.monitor).as_ref())
}

/// [`width`] before there is an [`Aviso`]: hanging as `hang` from `spot`.
fn width_for(hang: Hang, spot: Option<&Spot>) -> i32 {
    match (hang, spot) {
        (Hang::Ilha, Some(spot)) => model::width_under(spot.bar.width(), MIN_WIDTH, WIDTH),
        _ => WIDTH,
    }
}

/// The height the content of an Aviso takes at its width.
fn height(aviso: &Aviso) -> i32 {
    content_height(&aviso.window, width(aviso))
}

fn content_height(window: &gtk::ApplicationWindow, width: i32) -> i32 {
    let content = window.child().expect("an Aviso has its content");
    content.set_size_request(width, -1);
    content.measure(gtk::Orientation::Vertical, width).1
}

fn window_on(
    app: &gtk::Application,
    monitor: &gdk::Monitor,
    notification: &Notification,
    service: &Service,
    (hang, spot): (Hang, Option<&Spot>),
    koema_comp: Option<&KoemaComp>,
) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::new(app);
    window.init_layer_shell(); // before the window is realised
    window.set_monitor(Some(monitor));
    window.set_layer(Layer::Top);
    window.set_namespace(Some("koema-notification"));
    match hang {
        Hang::Corner => {
            window.set_anchor(Edge::Bottom, true);
            window.set_anchor(Edge::Right, true);
            window.set_margin(Edge::Right, GAP);
        }
        // hung from the top edge, which is how Koema Comp knows it is born from the Ilha
        Hang::Ilha => {
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Left, true);
        }
    }
    // whoever is typing goes on typing
    window.set_keyboard_mode(KeyboardMode::None);
    // the Aviso draws everything, as the bar does
    window.remove_css_class("background");
    fill(&window, notification, service);
    let width = width_for(hang, spot);
    window.set_default_size(width, content_height(&window, width));
    window.connect_map(|window| crate::blur::request(window, CLASS));
    // told, before it has its layer surface, what it is born from and goes back into
    if let (Some(koema_comp), Some(spot)) = (koema_comp, spot) {
        WidgetExt::realize(&window);
        let surface = window.surface().and_then(|surface| {
            surface
                .downcast_ref::<gdk4_wayland::WaylandSurface>()?
                .wl_surface()
        });
        if let Some(surface) = surface {
            koema_comp.set_panel_origin(&surface, &spot.origin);
        }
    }
    window.present();
    window
}

/// Puts what `notification` says in `window`, in place of what was there.
fn fill(window: &gtk::ApplicationWindow, notification: &Notification, service: &Service) {
    // what a screen reader says of the surface
    window.set_title(Some(&title_of(notification)));
    let aviso = card(notification, service, false);
    // the pointer over it holds its time
    let id = notification.id;
    let motion = gtk::EventControllerMotion::new();
    let (entered, left) = (service.clone(), service.clone());
    motion.connect_enter(move |_, _, _| entered.hover(id, true));
    motion.connect_leave(move |_| left.hover(id, false));
    aviso.add_controller(motion);
    window.set_child(Some(&aviso));
}

/// What a screen reader says of the Aviso of `notification`: its app, then its title.
fn title_of(notification: &Notification) -> String {
    format!("{}: {}", app_name(notification), notification.summary)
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
    // in rows that wrap, so that on a narrow card each button stays whole
    let buttons = gtk::FlowBox::new();
    buttons.add_css_class("notification-actions");
    buttons.set_homogeneous(true);
    buttons.set_selection_mode(gtk::SelectionMode::None);
    buttons.set_column_spacing(6);
    buttons.set_row_spacing(6);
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
        button.set_hexpand(true);
        buttons.append(&button);
        // the button takes the focus, not the cell around it
        if let Some(cell) = button.parent() {
            cell.set_focusable(false);
            cell.set_hexpand(true);
        }
    }
    let count = buttons.observe_children().n_items();
    if count > 0 {
        // one row when they fit, each as wide as the others and all of the card's width
        buttons.set_max_children_per_line(count);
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

/// Has a screen reader say the Aviso of `notification`, which never takes the focus: through
/// `window`, once it is presented (before that, GTK has nobody to tell), when it has one, and to
/// Orca directly.
fn announce(window: Option<&gtk::ApplicationWindow>, notification: &Notification, locked: bool) {
    // locked, the one at the lock screen may be anybody, and the room hears the reader: nothing
    // of a notification is said, not even its app
    if locked {
        return;
    }
    let said = match notification.urgency {
        Urgency::Critical => gtk::AccessibleAnnouncementPriority::High,
        _ => gtk::AccessibleAnnouncementPriority::Medium,
    };
    let title = title_of(notification);
    if let Some(aviso) = window.and_then(|window| window.child()) {
        aviso.announce(&title, said);
    }
    // GTK 4.24's announcement never reached Orca 51 (seen in the VM): Orca is told directly
    // shortcut: a stack where both work says the Aviso twice; drop one then
    koema_shell::accessibility::say(&title);
}

/// The user chose the action `key` of the Notificação `id`: its app gets a token of the Koema
/// Shell's, as an app launched from the bar does, which Koema Comp takes to bring its window to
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

/// The picture in `file`, as it is shown; none for one that cannot be: a file that is not a regular
/// one, that is big, or that declares many pixels. It comes from outside (a Notificação, a player).
pub fn file_texture(file: &std::path::Path) -> Option<gdk::Texture> {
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
    (bytes <= MAX_PIXELS)
        .then(|| gdk::Texture::from_filename(file).ok())
        .flatten()
}

/// The picture of a Notificação; none when it names none, or one that cannot be shown. The icon
/// of a Lembrete's Aviso is not the icon theme's calendar, a solid block that outweighs the
/// title, but a thin one the Shell draws itself, in the colour of the text.
fn picture(notification: &Notification) -> Option<gtk::Widget> {
    let reminder = notification.category.as_deref() == Some(REMINDER);
    // one that came with a picture of its own keeps it
    if reminder && matches!(notification.image, Some(Image::Named(_))) {
        let glyph = sized_glyph(Icon::Calendar, REMINDER_PICTURE);
        // in the room of the other pictures, with the glyph in the middle of it
        let margin = (PICTURE - REMINDER_PICTURE) / 2;
        glyph.set_margin_start(margin);
        glyph.set_margin_end(margin);
        glyph.set_margin_top(margin);
        glyph.set_margin_bottom(margin);
        return Some(glyph.upcast());
    }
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
        Image::File(file) => gtk::Image::from_paintable(Some(&file_texture(file)?)),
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
    Some(image.upcast())
}
