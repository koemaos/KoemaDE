//! The Ilha on screen: on each monitor a layer surface for each of its bars, floating a gap below
//! the top edge, centred and as wide as its Widgets or as wide as the monitor, reserving its room,
//! as `island.toml` says ([`koema_shell::island`] picks the bars and when they are made anew), and
//! changed when the file is saved. It never takes the keyboard, so it is on the Top layer behind a
//! fullscreen window, as the bar is.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use koema_config::{
    Model,
    island::{Bar, Island, Widget, Width},
    koema_comp::MonitorId,
};
use koema_shell::{error_strip::Source, island, theme, zones};

use crate::bar::Sources;

mod fit;
mod tiling;
pub(crate) mod workspaces;

/// The Tema's name for a bar of the Ilha, and its Desfoque's.
const CLASS: &str = "island";
/// From the top edge to a bar, and from a bar to the next: the surface's margin, which stays
/// out of its Desfoque, as a margin in the Tema would not.
const GAP: i32 = 8;
/// How far one turn of the wheel takes a bar that does not fit its monitor, in px.
const SCROLL_STEP: f64 = 48.0;

/// How wide a bar may be on `monitor`: the monitor less the gap the Ilha keeps from each edge,
/// as it keeps one from the top. A monitor on its way out has no width: GTK takes no less than 1.
fn room(monitor: &gdk::Monitor) -> i32 {
    (monitor.geometry().width() - 2 * GAP).max(1)
}

struct Shown {
    island: Island,
    app: gtk::Application,
    sources: Sources,
    /// Each monitor, with its bars in the file's order.
    monitors: Vec<(gdk::Monitor, Vec<OnScreen>)>,
    _file: Vec<gio::FileMonitor>,
}

/// A bar of the Ilha on a monitor.
struct OnScreen {
    bar: Bar,
    window: gtk::ApplicationWindow,
    /// What it draws, the Tema's `.island`.
    content: gtk::Box,
    /// What hides its last Widgets when they do not fit.
    fit: fit::Fit,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// Under every Tema, [`theme::island_fallback`].
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(&theme::island_fallback());
        if let Some(display) = gdk::Display::default() {
            // over the GTK theme, whose buttons it reshapes, and under the Tema
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                crate::TEMA_PRIORITY - 1,
            );
        }
        provider
    };
}

/// Reads `island.toml`, now and whenever it is saved, for the bars of every monitor [`build`]
/// is given.
pub fn follow(app: &gtk::Application, sources: &Sources) {
    FALLBACK.with(|_| ());
    let file: Vec<_> = koema_config::watched(koema_config::dir().join(Island::FILE))
        .into_iter()
        .filter_map(|file| {
            gio::File::for_path(file)
                .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                .ok()
        })
        .collect();
    let pending = Rc::new(Cell::new(false));
    for file in &file {
        let pending = pending.clone();
        file.connect_changed(move |_, _, _, _| {
            // read once the save settles, as the other files are
            if !pending.replace(true) {
                let pending = pending.clone();
                glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                    pending.set(false);
                    reload();
                });
            }
        });
    }
    // a bar with `monitors` waits for its monitor's serial, which may come after the monitor
    if let Some(koema_comp) = &sources.koema_comp {
        koema_comp.on_keyboard_and_monitors(|| {
            SHOWN.with_borrow_mut(|shown| {
                if let Some(shown) = shown {
                    place(shown, false);
                }
            })
        });
    }
    let island = read(&Island::default());
    SHOWN.set(Some(Shown {
        island,
        app: app.clone(),
        sources: sources.clone(),
        monitors: Vec::new(),
        _file: file,
    }));
}

/// How much of `monitor`'s height the bars of the Ilha take at the top, as they are on screen:
/// each one's height and the gap above it. Nothing when the monitor has none.
pub fn height_on(monitor: &gdk::Monitor) -> i32 {
    let taken = |shown: &Option<Shown>| {
        let on = shown.iter().flat_map(|shown| &shown.monitors);
        let bars = on.filter(|(of, _)| of == monitor).flat_map(|(_, bars)| bars);
        bars.map(|bar| GAP + bar.window.height()).sum()
    };
    // a bar being made or taken away has it borrowed: that moment's room is not known yet
    SHOWN.with(|shown| shown.try_borrow().map(|shown| taken(&shown)).unwrap_or_default())
}

/// The windows of the bars of the Ilha on `monitor`, top to bottom (the file's order, which is the
/// order they are stacked in). Nothing while the bars are being made or taken away.
pub fn windows_on(monitor: &gdk::Monitor) -> Vec<gtk::ApplicationWindow> {
    SHOWN.with(|shown| {
        let Ok(shown) = shown.try_borrow() else {
            return Vec::new();
        };
        let on = shown.iter().flat_map(|shown| &shown.monitors);
        let bars = on.filter(|(of, _)| of == monitor).flat_map(|(_, bars)| bars);
        bars.map(|bar| bar.window.clone()).collect()
    })
}

/// The bars of the Ilha on `monitor` that show something, top to bottom, each with what it draws.
/// A bar with no Widget to show is transparent, and nothing to hang an Aviso from.
pub fn drawn_on(monitor: &gdk::Monitor) -> Vec<(gtk::ApplicationWindow, gtk::Box)> {
    SHOWN.with(|shown| {
        let Ok(shown) = shown.try_borrow() else {
            return Vec::new();
        };
        let on = shown.iter().flat_map(|shown| &shown.monitors);
        let bars = on.filter(|(of, _)| of == monitor).flat_map(|(_, bars)| bars);
        let drawn = bars.filter(|bar| bar.content.opacity() > 0.0);
        drawn
            .map(|bar| (bar.window.clone(), bar.content.clone()))
            .collect()
    })
}

/// The windows of every bar of the Ilha, on every monitor.
pub fn all_windows() -> Vec<gtk::ApplicationWindow> {
    SHOWN.with(|shown| {
        let Ok(shown) = shown.try_borrow() else {
            return Vec::new();
        };
        let bars = shown
            .iter()
            .flat_map(|shown| &shown.monitors)
            .flat_map(|(_, bars)| bars);
        bars.map(|bar| bar.window.clone()).collect()
    })
}

/// The Ilha's bars on `monitor`, until the monitor goes.
pub fn build(monitor: &gdk::Monitor) {
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else { return };
        // a monitor gone took its bars along
        shown.monitors.retain(|(monitor, _)| monitor.is_valid());
        let bars = made(shown, monitor);
        shown.monitors.push((monitor.clone(), bars));
    });
    crate::avisos::refresh();
}

/// Whether the Ilha has a bar on `monitor` now.
pub fn has_bars_on(monitor: &gdk::Monitor) -> bool {
    SHOWN.with_borrow(|shown| {
        shown
            .as_ref()
            .is_some_and(|shown| (shown.monitors.iter()).any(|(on, bars)| on == monitor && !bars.is_empty()))
    })
}

/// `island.toml` as it is now, with `in_force` kept for what has an error, which the faixa de
/// erros shows.
fn read(in_force: &Island) -> Island {
    let loaded = koema_config::load(&koema_config::dir(), in_force);
    for warning in &loaded.warnings {
        eprintln!("{} {warning}", gettext("Koema Shell: aviso de configuração:"));
    }
    for error in &loaded.errors {
        eprintln!(
            "{} {error}",
            gettext("Koema Shell: erro no arquivo da Ilha, a Ilha em vigor continua:")
        );
    }
    crate::errors::report(Source::Island, loaded.errors);
    loaded.config
}

fn reload() {
    let Some(in_force) = SHOWN.with_borrow(|shown| shown.as_ref().map(|shown| shown.island.clone())) else {
        return;
    };
    let island = read(&in_force);
    if island == in_force {
        return;
    }
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else { return };
        shown.island = island;
        place(shown, true);
    });
}

/// Makes anew, in the file's order, the bars of each monitor whose bars must be; with `refill`,
/// puts the Widgets in force in the others.
fn place(shown: &mut Shown, refill: bool) {
    shown.monitors.retain(|(monitor, _)| monitor.is_valid());
    let mut monitors = std::mem::take(&mut shown.monitors);
    for (monitor, bars) in &mut monitors {
        let wanted = island::bars_on(&shown.island, identity(shown, monitor).as_ref());
        let before: Vec<Bar> = bars.iter().map(|shown| shown.bar.clone()).collect();
        if island::remade(&before, &wanted) {
            // all of them, before the new ones: Koema Comp stacks them in the order they are made
            for gone in bars.drain(..) {
                gone.window.destroy();
            }
            *bars = made(shown, monitor);
        } else if refill {
            for (on_screen, wanted) in bars.iter_mut().zip(wanted) {
                fill(&on_screen.fit, &wanted, &shown.island, &shown.sources, monitor);
                on_screen.bar = wanted;
            }
        }
    }
    shown.monitors = monitors;
    // where the Avisos hang from may have moved or gone
    crate::avisos::refresh();
}

/// `monitor` as `island.toml` names it, `None` until Koema Comp told its serial; without Koema Comp's
/// protocols, by its connector, as a monitor that gives no serial.
fn identity(shown: &Shown, monitor: &gdk::Monitor) -> Option<MonitorId> {
    match &shown.sources.koema_comp {
        Some(koema_comp) => koema_comp.monitor_id(monitor),
        None => Some(MonitorId::Connector(monitor.connector()?.into())),
    }
}

/// The bars of the Ilha in force on `monitor`, made now in the file's order.
fn made(shown: &Shown, monitor: &gdk::Monitor) -> Vec<OnScreen> {
    island::bars_on(&shown.island, identity(shown, monitor).as_ref())
        .into_iter()
        .map(|bar| {
            let (window, content, fit) = window_on(shown, monitor, &bar);
            OnScreen {
                bar,
                window,
                content,
                fit,
            }
        })
        .collect()
}

fn window_on(
    shown: &Shown,
    monitor: &gdk::Monitor,
    bar: &Bar,
) -> (gtk::ApplicationWindow, gtk::Box, fit::Fit) {
    let window = gtk::ApplicationWindow::new(&shown.app);
    // TRANSLATORS: a bar of the Ilha by the name island.toml gives it, as "Barra “main” da Ilha"
    let what = gettext("Barra “{bar}” da Ilha").replace("{bar}", &bar.name);
    window.set_title(Some(&crate::on_monitor(&what, monitor)));
    window.init_layer_shell(); // before the window is realised
    window.set_monitor(Some(monitor));
    // as the bar does: never moved to another monitor
    monitor.connect_invalidate(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    window.set_respect_close(true);
    window.set_layer(Layer::Top);
    window.set_namespace(Some("koema-island"));
    // never the keyboard on its own: only Koema Comp's gesture makes the bar ask for it
    crate::bar::island_keys::follow(&window);
    window.set_anchor(Edge::Top, true);
    window.set_margin(Edge::Top, GAP);
    match bar.width {
        // anchored to neither side, Koema Comp centres it; the surface takes its content's size
        // also when that shrinks, which it otherwise never does
        Width::Content => window.set_resizable(false),
        // width 0: Koema Comp gives the whole width
        Width::Full => {
            window.set_anchor(Edge::Left, true);
            window.set_anchor(Edge::Right, true);
            window.set_default_size(0, 0);
            crate::follow_height(&window);
        }
    }
    // the bar draws everything, as the Barra de Tarefas does
    window.remove_css_class("background");
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    content.add_css_class(CLASS);
    // a width of 0 is a protocol error without both side anchors, and an empty bar may have none
    content.set_size_request(1, -1);
    // never wider than the monitor: what stretches gives way (the song's title is cut with an
    // ellipsis, down to its floor), then the last Widgets that do not fit are hidden, and what is
    // left still reachable, by scrolling the bar
    let held = gtk::ScrolledWindow::builder()
        .child(&content)
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .propagate_natural_height(true)
        .max_content_width(room(monitor))
        .focusable(false)
        .build();
    let fit = fit::Fit::new(&content, &held);
    fill(&fit, bar, &shown.island, &shown.sources, monitor);
    edit_menu(&content);
    shown.sources.closes_the_painel(&content);
    // GTK commits no frame when it has nothing to draw, so a bar empty from the start got no
    // buffer at all (and, inferred, an emptied one kept its last frame): an empty drawing is
    // always over the bar
    let canvas = gtk::DrawingArea::new();
    canvas.set_draw_func(|_, _, _, _| {});
    canvas.set_can_target(false);
    // a mouse's wheel turns up and down: over a bar that does not fit, it takes the bar sideways,
    // unless the Widget under it has the wheel for itself (the volume's)
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let across = held.hadjustment();
    wheel.connect_scroll(move |_, _, steps| {
        let out = across.upper() - across.page_size();
        if out <= 0.0 {
            return glib::Propagation::Proceed;
        }
        across.set_value((across.value() + steps * SCROLL_STEP).clamp(0.0, out));
        glib::Propagation::Stop
    });
    held.add_controller(wheel);
    monitor.connect_geometry_notify(glib::clone!(
        #[weak]
        held,
        move |monitor| held.set_max_content_width(room(monitor))
    ));
    let overlay = gtk::Overlay::builder().child(&held).build();
    overlay.add_overlay(&canvas);
    window.set_child(Some(&overlay));
    window.auto_exclusive_zone_enable();

    // once: a second effects object for the same wl_surface would be a protocol error
    let requested = Cell::new(false);
    let drawn = content.clone().upcast::<gtk::Widget>();
    window.connect_map(move |window| {
        if !requested.replace(true) {
            crate::blur::request_while_drawn(window, CLASS, Some(&drawn));
            // the Avisos hang from the bar as wide as it is now, wherever it is: told when it
            // is laid out again
            if let Some(surface) = window.surface() {
                surface.connect_layout(|_, _, _| crate::avisos::refresh());
            }
        }
    });
    window.present();
    (window, content, fit)
}

/// The menu of a right click on a bar of the Ilha, with "Editar a Ilha", which opens the Painel de
/// Configurações on the page of the Ilha. A Widget that answers a right click itself (the Tiling
/// layout) keeps it: the menu is of what is left of the bar.
fn edit_menu(content: &gtk::Box) {
    let menu = gio::Menu::new();
    menu.append(Some(&gettext("Editar a Ilha")), Some("island.edit"));
    let actions = gio::SimpleActionGroup::new();
    let edit = gio::SimpleAction::new("edit", None);
    edit.connect_activate(|_, _| crate::bar::open_page(koema_shell::island::PAGE));
    actions.add_action(&edit);
    content.insert_action_group("island", Some(&actions));
    let right = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
    right.connect_pressed(glib::clone!(
        #[weak]
        content,
        move |_, _, x, y| {
            // the Widget that answers a right click itself, which a gesture does not keep from
            // reaching here too, is left alone
            let mut at = content.pick(x, y, gtk::PickFlags::DEFAULT);
            while let Some(widget) = at {
                if widget.has_css_class("island-tiling-layout") {
                    return;
                }
                at = widget.parent().filter(|parent| *parent != content);
            }
            let popover = gtk::PopoverMenu::from_model(Some(&menu));
            popover.add_css_class("island-menu");
            popover.set_position(gtk::PositionType::Bottom);
            popover.set_has_arrow(false);
            popover.set_parent(&content);
            popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            // taken off the bar once closed, after the item's action ran
            popover.connect_closed(|popover| {
                let popover = popover.clone();
                glib::idle_add_local_once(move || popover.unparent());
            });
            popover.popup();
        }
    ));
    content.add_controller(right);
}

/// Puts the Widgets of `bar` on `monitor` in `content`, in place of those it had.
fn fill(fit: &fit::Fit, bar: &Bar, island: &Island, sources: &Sources, monitor: &gdk::Monitor) {
    let content = &fit.content();
    fit.clear();
    // the menu of a right click, open meanwhile, stays
    let mut child = content.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if !widget.is::<gtk::Popover>() {
            content.remove(&widget);
        }
    }
    let views = |names: &[String]| -> Vec<gtk::Widget> {
        (names.iter())
            .filter_map(|name| island.widget(name))
            .filter_map(|widget| view(&widget, sources, monitor))
            .map(|view| fit.place(view))
            .collect()
    };
    let (left, center, right) = (views(&bar.left), views(&bar.center), views(&bar.right));
    // a Widget that comes or goes may leave the bar with nothing, or with something again
    for view in left.iter().chain(&center).chain(&right) {
        view.connect_visible_notify(glib::clone!(
            #[weak]
            content,
            move |_| show_if_drawn(&content)
        ));
    }
    content.prepend(&zones::island(bar.width, &left, &center, &right));
    show_if_drawn(content);
    fit.settle();
}

/// The view of `widget` on `monitor`, fed by its real source; `None` while its type has none.
/// Each Widget adds its arm here, with its view in the library, in [`zones`].
fn view(widget: &Widget, sources: &Sources, monitor: &gdk::Monitor) -> Option<gtk::Widget> {
    match widget {
        Widget::Clock => {
            let clock = zones::island_clock("");
            sources.clocks.show_on(&clock);
            // it only shows: the keyboard reaches it for a screen reader to read it
            crate::bar::keys::item(&clock, |_| ());
            clock.add_css_class(crate::bar::island_keys::ITEM);
            Some(clock.upcast())
        }
        Widget::Workspaces => Some(workspaces::view(sources.koema_comp.as_ref()?, monitor).upcast()),
        Widget::KeyboardLayout => Some(sources.keyboard_layouts.as_ref()?.view().upcast()),
        Widget::WindowTitle { max_length } => {
            let title = sources.window_title(monitor, *max_length);
            crate::bar::keys::item(&title, |_| ());
            title.add_css_class(crate::bar::island_keys::ITEM);
            // a title that goes blank is no Widget for the keyboard: it leaves, as one that hides
            title.connect_label_notify(|title| {
                if title.text().is_empty()
                    && title.is_focus()
                    && let Some(window) = title.root().and_downcast::<gtk::Window>()
                {
                    GtkWindowExt::set_focus(&window, gtk::Widget::NONE);
                }
            });
            Some(title.upcast())
        }
        Widget::Media => Some(sources.media().upcast()),
        Widget::Volume => Some(sources.volume().upcast()),
        Widget::TilingLayout => Some(tiling::layout(sources.koema_comp.as_ref()?, monitor).upcast()),
        Widget::Stack => Some(tiling::stack(sources, sources.koema_comp.as_ref()?, monitor).upcast()),
        Widget::Notifications => Some(sources.notification_count()?.upcast()),
        Widget::QuickSettings => Some(sources.quick_settings().upcast()),
        Widget::Bluetooth => Some(sources.bluetooth().upcast()),
        Widget::Network => Some(sources.network().upcast()),
        Widget::CpuMemory => Some(sources.cpu_memory().upcast()),
        Widget::NetworkSpeed => Some(sources.network_speed().upcast()),
        Widget::Timer => Some(sources.timer().upcast()),
        Widget::Calendar => Some(sources.calendar().upcast()),
        Widget::Weather => Some(sources.weather().upcast()),
        Widget::Battery => Some(sources.battery().upcast()),
        Widget::Brightness => Some(sources.brightness().upcast()),
        Widget::DoNotDisturb => Some(sources.notices.as_ref()?.quiet().upcast()),
        Widget::Tiling => Some(sources.tiling(monitor)?.upcast()),
        Widget::Privacy => Some(sources.privacy(monitor).upcast()),
        Widget::TilingControl {
            tiling,
            monocle,
            floating,
        } => {
            let buttons = [*tiling, *monocle, *floating];
            Some(tiling::control(sources.koema_comp.as_ref()?, monitor, buttons).upcast())
        }
    }
}

/// A bar is drawn while one of its Widgets shows something; with none it is transparent, without
/// a Desfoque, and keeps its surface and its room, so that the windows do not move.
fn show_if_drawn(content: &gtk::Box) {
    let children =
        |parent: &gtk::Widget| std::iter::successors(parent.first_child(), |child| child.next_sibling());
    // the Zonas' layout, then each Zona, then its Widgets
    let drawn = (content.first_child().iter())
        .flat_map(children)
        .any(|zone| children(&zone).any(|widget| widget.is_visible()));
    content.set_opacity(if drawn { 1.0 } else { 0.0 });
    crate::avisos::refresh();
}
