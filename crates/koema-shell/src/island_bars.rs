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
    koemawm::MonitorId,
};
use koema_shell::{error_strip::Source, island, theme, zones};

use crate::bar::Sources;

mod tiling;
pub(crate) mod workspaces;

/// The Tema's name for a bar of the Ilha, and its Desfoque's.
const CLASS: &str = "island";
/// From the top edge to a bar, and from a bar to the next: the surface's margin, which stays
/// out of its Desfoque, as a margin in the Tema would not.
const GAP: i32 = 8;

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
    if let Some(koemawm) = &sources.koemawm {
        koemawm.on_keyboard_and_monitors(|| {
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

/// The Ilha's bars on `monitor`, until the monitor goes.
pub fn build(monitor: &gdk::Monitor) {
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else { return };
        // a monitor gone took its bars along
        shown.monitors.retain(|(monitor, _)| monitor.is_valid());
        let bars = made(shown, monitor);
        shown.monitors.push((monitor.clone(), bars));
    });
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
            // all of them, before the new ones: koemaWM stacks them in the order they are made
            for gone in bars.drain(..) {
                gone.window.destroy();
            }
            *bars = made(shown, monitor);
        } else if refill {
            for (on_screen, wanted) in bars.iter_mut().zip(wanted) {
                fill(
                    &on_screen.content,
                    &wanted,
                    &shown.island,
                    &shown.sources,
                    monitor,
                );
                on_screen.bar = wanted;
            }
        }
    }
    shown.monitors = monitors;
}

/// `monitor` as `island.toml` names it, `None` until koemaWM told its serial; without koemaWM's
/// protocols, by its connector, as a monitor that gives no serial.
fn identity(shown: &Shown, monitor: &gdk::Monitor) -> Option<MonitorId> {
    match &shown.sources.koemawm {
        Some(koemawm) => koemawm.monitor_id(monitor),
        None => Some(MonitorId::Connector(monitor.connector()?.into())),
    }
}

/// The bars of the Ilha in force on `monitor`, made now in the file's order.
fn made(shown: &Shown, monitor: &gdk::Monitor) -> Vec<OnScreen> {
    island::bars_on(&shown.island, identity(shown, monitor).as_ref())
        .into_iter()
        .map(|bar| {
            let (window, content) = window_on(shown, monitor, &bar);
            OnScreen { bar, window, content }
        })
        .collect()
}

fn window_on(shown: &Shown, monitor: &gdk::Monitor, bar: &Bar) -> (gtk::ApplicationWindow, gtk::Box) {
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
    window.set_anchor(Edge::Top, true);
    window.set_margin(Edge::Top, GAP);
    match bar.width {
        // anchored to neither side, koemaWM centres it; the surface takes its content's size
        // also when that shrinks, which it otherwise never does
        Width::Content => window.set_resizable(false),
        // width 0: koemaWM gives the whole width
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
    fill(&content, bar, &shown.island, &shown.sources, monitor);
    shown.sources.closes_the_painel(&content);
    // GTK commits no frame when it has nothing to draw, so a bar empty from the start got no
    // buffer at all (and, inferred, an emptied one kept its last frame): an empty drawing is
    // always over the bar
    let canvas = gtk::DrawingArea::new();
    canvas.set_draw_func(|_, _, _, _| {});
    canvas.set_can_target(false);
    let overlay = gtk::Overlay::builder().child(&content).build();
    overlay.add_overlay(&canvas);
    window.set_child(Some(&overlay));
    window.auto_exclusive_zone_enable();

    // once: a second effects object for the same wl_surface would be a protocol error
    let requested = Cell::new(false);
    let drawn = content.clone().upcast::<gtk::Widget>();
    window.connect_map(move |window| {
        if !requested.replace(true) {
            crate::blur::request_while_drawn(window, CLASS, Some(&drawn));
        }
    });
    window.present();
    (window, content)
}

/// Puts the Widgets of `bar` on `monitor` in `content`, in place of those it had.
fn fill(content: &gtk::Box, bar: &Bar, island: &Island, sources: &Sources, monitor: &gdk::Monitor) {
    while let Some(child) = content.first_child() {
        content.remove(&child);
    }
    let views = |names: &[String]| -> Vec<gtk::Widget> {
        (names.iter())
            .filter_map(|name| island.widget(name))
            .filter_map(|widget| view(&widget, sources, monitor))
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
    content.append(&zones::island(bar.width, &left, &center, &right));
    show_if_drawn(content);
}

/// The view of `widget` on `monitor`, fed by its real source; `None` while its type has none.
/// Each Widget adds its arm here, with its view in the library, in [`zones`].
fn view(widget: &Widget, sources: &Sources, monitor: &gdk::Monitor) -> Option<gtk::Widget> {
    match widget {
        Widget::Clock => {
            let clock = zones::island_clock("");
            sources.clocks.show_on(&clock);
            Some(clock.upcast())
        }
        Widget::Workspaces => Some(workspaces::view(sources.koemawm.as_ref()?, monitor).upcast()),
        Widget::KeyboardLayout => Some(sources.keyboard_layouts.as_ref()?.view().upcast()),
        Widget::WindowTitle { max_length } => Some(sources.window_title(monitor, *max_length).upcast()),
        Widget::Media => Some(sources.media.view().upcast()),
        Widget::Volume => Some(sources.volumes.view().upcast()),
        Widget::TilingLayout => Some(tiling::layout(sources.koemawm.as_ref()?, monitor).upcast()),
        Widget::Stack => Some(tiling::stack(sources, sources.koemawm.as_ref()?, monitor).upcast()),
        Widget::Notifications => Some(sources.notification_count()?.upcast()),
        Widget::QuickSettings => Some(sources.quick_settings().upcast()),
        Widget::Bluetooth => Some(sources.bluetooth().upcast()),
        Widget::Network => Some(sources.network().upcast()),
        Widget::DoNotDisturb => Some(sources.notices.as_ref()?.quiet().upcast()),
        Widget::TilingControl {
            tiling,
            monocle,
            floating,
        } => {
            let buttons = [*tiling, *monocle, *floating];
            Some(tiling::control(sources.koemawm.as_ref()?, monitor, buttons).upcast())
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
}
