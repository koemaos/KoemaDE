//! Koema Shell: the KoemaOS desktop interface, a Wayland client of Koema Comp. For now it shows
//! a Barra de Tarefas with the open apps and a clock, anchored to the bottom edge of each monitor, with a Desfoque
//! behind it, and the Ilha at the top edge, drawn by the Tema in force. The models are in the library (`lib.rs`); this is the
//! GTK interface over them.

// gtk4-layer-shell has to be loaded before libwayland-client, or every bar, the Ilha and the
// Avisos become plain windows ("Failed to initialize layer surface"; gtk4-layer-shell's
// `linking.md`). A release build links libwayland-client directly (seen in the Arch package,
// ): the program asks for gtk4-layer-shell itself, ahead of its crates.
#[link(name = "gtk4-layer-shell")]
unsafe extern "C" {}

mod avisos;
mod bar;
mod blur;
mod desktop;
mod errors;
mod island_bars;
mod koema_comp;
mod password_window;
mod scripted_helper;

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use koema_config::appearance::{Accessibility, ColorScheme, Motion};
use koema_shell::accessibility::settings_of;
use koema_shell::{
    error_strip::Source,
    theme::{ELEMENTS, Themes},
};

const TEXT_DOMAIN: &str = "koema-shell";
// shortcut: fixed system locale dir; take it from the install prefix once packaging exists
const LOCALE_DIR: &str = "/usr/share/locale";

/// The Tema's CSS priority: over the user's `gtk-4.0/gtk.css` (GTK's `USER`), which may import
/// a whole GTK theme, as the copy of the developer's in the window mode does. The fallback under
/// the Tema stays over it too.
const TEMA_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 2;

fn main() -> glib::ExitCode {
    // GTK calls setlocale itself during init; the domain only has to be bound before any text.
    // SAFETY: first thing in `main`, before any thread exists.
    unsafe { koema_config::language::init(TEXT_DOMAIN, LOCALE_DIR) };

    // Never fall back to X11: the shell only makes sense as a client of Koema Comp.
    gdk::set_allowed_backends("wayland");

    let app = gtk::Application::builder()
        .application_id("org.koemaos.KoemaShell")
        // one shell per Koema Comp, even when several share a D-Bus session
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(build_taskbars);
    app.run()
}

/// A bar, the Ilha and a papel de parede on each monitor there is and on each one plugged in
/// later. They go away with their monitor, when Koema Comp closes them.
fn build_taskbars(app: &gtk::Application) {
    // the shell outlives its last bar: with no monitor left, it waits for one to come
    std::mem::forget(app.hold());

    let display = gdk::Display::default().expect("GTK is initialised");
    follow_themes(&display);
    let koema_comp = koema_comp::KoemaComp::start(&display);
    if let Some(koema_comp) = &koema_comp {
        errors::follow(koema_comp);
    }
    blur::start(koema_comp.as_deref());
    // the system's services (BlueZ, NetworkManager) are read from its bus; a machine without
    // one has none
    let system_bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok();
    if let Some(bus) = &system_bus {
        // GLib would end the shell when this bus closes, as when its daemon is restarted
        // shortcut: its services then stay absent until the shell restarts; connect again if that ever matters
        bus.set_exit_on_close(false);
    }
    // the session's polkit agent (only in the Koema's own session), and its password window
    // the tests' helper (KOEMA_POLKIT_HELPER) in place of polkit's, which would run PAM on this
    // machine's real accounts
    let helper: Box<dyn koema_shell::polkit::Helper> = match scripted_helper::Scripted::from_env() {
        Some(scripted) => Box::new(scripted),
        None => Box::new(koema_shell::polkit::Polkit),
    };
    let polkit = password_window::start(app, system_bus.as_ref(), helper, |text| {
        errors::tell(Source::Polkit, text)
    });
    std::mem::forget(polkit);
    // the session bus: GApplication's connection has exit-on-close on, so the Shell ends (SIGTERM) when that bus closes and Koema Comp starts it again (accepted)
    let sources = bar::Sources::start(koema_comp, app.dbus_connection(), system_bus);
    if app.dbus_connection().is_none() {
        restart_when_the_session_bus_returns(app);
    }
    if let Some(notifications) = &sources.notifications {
        avisos::follow(app, notifications, sources.koema_comp.clone());
    }
    island_bars::follow(app, &sources);

    let monitors = display.monitors();
    for monitor in monitors.iter::<gdk::Monitor>().flatten() {
        desktop::build(app, &monitor);
        build_taskbar(app, &monitor, &sources);
        island_bars::build(&monitor);
        errors::build(app, &monitor);
    }
    monitors.connect_items_changed(glib::clone!(
        #[weak]
        app,
        move |monitors, position, _, added| {
            for monitor in (position..position + added).filter_map(|i| monitors.item(i)) {
                desktop::build(&app, monitor.downcast_ref().unwrap());
                build_taskbar(&app, monitor.downcast_ref().unwrap(), &sources);
                island_bars::build(monitor.downcast_ref().unwrap());
                errors::build(&app, monitor.downcast_ref().unwrap());
            }
        }
    ));
}

/// A shell born with no session bus has no Avisos and no tray, and GLib never connects it later:
/// it asks every 2 s whether the bus is back and, once it is, ends cleanly so Koema Comp starts it
/// again (it does for any end), now with a bus. Meanwhile it stays up: no restart loop.
fn restart_when_the_session_bus_returns(app: &gtk::Application) {
    eprintln!(
        "{}",
        gettext("Koema Shell: sem barramento de sessão; confiro a cada 2 s se ele voltou.")
    );
    glib::timeout_add_seconds_local(
        2,
        glib::clone!(
            #[weak]
            app,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                // a fresh connection, not `bus_get`'s cached one, which would keep the failure;
                // dropped at once, and a plain connection (not exit-on-close) cannot end the shell
                let reachable =
                    gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE)
                        .and_then(|address| {
                            gio::DBusConnection::for_address_sync(
                                &address,
                                gio::DBusConnectionFlags::AUTHENTICATION_CLIENT,
                                None,
                                gio::Cancellable::NONE,
                            )
                        })
                        .map(|probe| {
                            let _ = probe.close_sync(gio::Cancellable::NONE);
                        })
                        .is_ok();
                if !reachable {
                    return glib::ControlFlow::Continue;
                }
                eprintln!(
                    "{}",
                    gettext(
                        "Koema Shell: o barramento de sessão voltou; saio para o Koema Comp me reiniciar."
                    )
                );
                app.quit();
                glib::ControlFlow::Break
            }
        ),
    );
}

/// The title of a surface on `monitor`, which a screen reader says: what it is, and on which
/// monitor by its connector, as a session has one of each kind on every monitor.
fn on_monitor(what: &str, monitor: &gdk::Monitor) -> String {
    // TRANSLATORS: a surface of the Koema Shell and its monitor, as "Barra de Tarefas do monitor DP-1"
    gettext("{what} do monitor {monitor}")
        .replace("{what}", what)
        .replace("{monitor}", &monitor.connector().unwrap_or_default())
}

fn build_taskbar(app: &gtk::Application, monitor: &gdk::Monitor, sources: &bar::Sources) {
    let window = gtk::ApplicationWindow::new(app);
    window.set_title(Some(&on_monitor(&gettext("Barra de Tarefas"), monitor)));

    window.init_layer_shell(); // before the window is realised
    window.set_monitor(Some(monitor));
    // the bar goes with its monitor; this runs before gtk4-layer-shell's own handler, which
    // would move the bar to another monitor
    monitor.connect_invalidate(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    // and with Koema Comp closing it, as for a bar asked for on a monitor already gone
    window.set_respect_close(true);
    window.set_layer(Layer::Top);
    window.set_namespace(Some("koema-taskbar"));
    for edge in [Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    // width 0: Koema Comp gives the full width; height 0: the bar's, from the Tema
    window.set_default_size(0, 0);
    follow_height(&window);
    bar::keys::follow(&window);
    // the window only holds the bar, which draws everything: without this class GTK's own
    // theme paints no background of its own behind it
    window.remove_css_class("background");
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("taskbar"); // a Tema's name for it, documented in koema-escuro.css
    bar::fill(&bar, sources, monitor);
    window.set_child(Some(&bar));
    window.auto_exclusive_zone_enable();

    // once: a second effects object for the same wl_surface would be a protocol error
    let requested = std::cell::Cell::new(false);
    window.connect_map(move |window| {
        if !requested.replace(true) {
            blur::request(window.downcast_ref().unwrap(), "taskbar");
        }
    });
    window.present();
}

/// Keeps a layer `window` as high as its content, which a new Tema can change while it is shown,
/// as for a bar as wide as its monitor. GTK lays the surface out again after the restyle, but
/// gtk4-layer-shell 1.3 takes a new height only when the default size changes: there, it goes to
/// the new height for a moment.
fn follow_height(window: &gtk::ApplicationWindow) {
    window.connect_realize(|window| {
        let surface = window.surface().expect("a realised window has a surface");
        let asked = std::cell::Cell::new(0);
        surface.connect_layout(glib::clone!(
            #[weak]
            window,
            move |_, _, _| {
                let (_, height, _, _) = window.measure(gtk::Orientation::Vertical, -1);
                if asked.replace(height) != height {
                    window.set_default_size(0, height);
                    window.set_default_size(0, 0);
                }
            }
        ));
    });
}

/// The Tema in force on every bar, read again when its file or the configuration is saved.
struct Theming {
    themes: Themes,
    /// The one provider GTK draws with; a Tema goes into it only once it has no error.
    provider: gtk::CssProvider,
    monitors: Vec<gio::FileMonitor>,
    reload_pending: bool,
}

fn follow_themes(display: &gdk::Display) {
    let provider = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(display, &provider, TEMA_PRIORITY);
    let mut themes = Themes::new(koema_config::dir());
    report(Source::Themes, themes.reload());
    provider.load_from_string(themes.css());
    announce(themes.color_scheme());
    announce_accessibility(&themes.accessibility(), &themes.motion());
    blur::follow(&themes);
    bar::follow_symbol(&themes);
    bar::follow_clock(themes.clock());
    bar::follow_workspace_switcher(themes.workspace_switcher());
    let (alignment, size) = themes.taskbar_layout();
    bar::follow_layout(alignment, size);
    report(
        Source::Wallpaper,
        desktop::follow(&themes).map_err(|error| vec![error]),
    );
    let theming = Rc::new(RefCell::new(Theming {
        themes,
        provider,
        monitors: Vec::new(),
        reload_pending: false,
    }));
    watch(&theming);
}

/// Tells claro ou escuro to GTK's own parts of the shell (menus, popovers) and, in Koema's own
/// session, to the apps that follow the system: through the setting the desktop portal reads,
/// `org.gnome.desktop.interface color-scheme`. Never in the window mode, whose host session
/// shares that setting: its apps would change too.
fn announce(scheme: ColorScheme) {
    let (gtk_scheme, setting) = match scheme {
        ColorScheme::Light => (gtk::InterfaceColorScheme::Light, "prefer-light"),
        ColorScheme::Dark => (gtk::InterfaceColorScheme::Dark, "prefer-dark"),
    };
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_interface_color_scheme(gtk_scheme);
    }
    // Koema Comp sets it only in the real session
    let in_koema = std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop == "Koema"));
    // gio::Settings aborts on a schema or key that is not installed
    let schema = gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup("org.gnome.desktop.interface", true))
        .filter(|schema| schema.has_key("color-scheme"));
    let (true, Some(schema)) = (in_koema, schema) else {
        return;
    };
    let interface = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
    if interface.string("color-scheme") != setting
        && let Err(error) = interface.set_string("color-scheme", setting)
    {
        eprintln!(
            "{} {error}",
            gettext("Koema Shell: claro ou escuro não foi anunciado aos aplicativos:")
        );
    }
}

/// Acessibilidade for GTK's own parts of the shell and, in Koema's own session, for the apps:
/// `text-scaling-factor`, `enable-animations` and `high-contrast`, as [`announce`] does with
/// `color-scheme`, and in the window mode never.
fn announce_accessibility(accessibility: &Accessibility, motion: &Motion) {
    if let Some(settings) = gtk::Settings::default() {
        koema_shell::accessibility::apply_to_gtk_with(&settings, accessibility, motion);
    }
    let in_koema = std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop == "Koema"));
    let interface = settings_of("org.gnome.desktop.interface", "text-scaling-factor", None);
    let a11y = settings_of("org.gnome.desktop.a11y.interface", "high-contrast", None);
    if let (true, Some(interface), Some(a11y)) = (in_koema, interface, a11y) {
        for error in koema_shell::accessibility::publish(&interface, &a11y, accessibility, motion) {
            eprintln!(
                "{} {error}",
                gettext("Koema Shell: acessibilidade não foi anunciada aos aplicativos:")
            );
        }
    }
}

/// Prints why a Tema or the configuration was not taken, and shows it in the faixa de erros
/// in place of what `source` found before.
fn report<T>(source: Source, result: Result<T, Vec<koema_config::FileError>>) {
    let errors = result.err().unwrap_or_default();
    for error in &errors {
        eprintln!(
            "{} {error}",
            gettext("Koema Shell: erro de Tema, o anterior continua:")
        );
    }
    errors::report(source, errors);
}

/// Watches the files [`Themes::watched`] names, existing or not.
fn watch(theming: &Rc<RefCell<Theming>>) {
    let monitors = theming
        .borrow()
        .themes
        .watched()
        .into_iter()
        .filter_map(|path| {
            let monitor = gio::File::for_path(path)
                .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                .ok()?;
            // strong: the monitors keep the Theming alive, for as long as the shell runs
            monitor.connect_changed(glib::clone!(
                #[strong]
                theming,
                move |_, _, _, _| {
                    if !std::mem::replace(&mut theming.borrow_mut().reload_pending, true) {
                        let theming = theming.clone();
                        glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || reload(&theming));
                    }
                }
            ));
            Some(monitor)
        })
        .collect();
    for old in std::mem::replace(&mut theming.borrow_mut().monitors, monitors) {
        old.cancel();
    }
}

fn reload(theming: &Rc<RefCell<Theming>>) {
    let watched = {
        let mut theming = theming.borrow_mut();
        theming.reload_pending = false;
        let watched = theming.themes.watched();
        // what is drawn: also with an error a key keeps its value, and the rest applies
        let drawn = |themes: &Themes| {
            (
                themes.css().to_owned(),
                themes.start_symbol().clone(),
                ELEMENTS.map(|element| themes.blur(element)),
            )
        };
        let (before, scheme) = (drawn(&theming.themes), theming.themes.color_scheme());
        let accessibility = theming.themes.accessibility();
        let motion = theming.themes.motion();
        let clock = theming.themes.clock();
        let switcher = theming.themes.workspace_switcher();
        let layout = theming.themes.taskbar_layout();
        let result = theming.themes.reload();
        if drawn(&theming.themes) != before {
            theming.provider.load_from_string(theming.themes.css());
            blur::follow(&theming.themes);
            bar::follow_symbol(&theming.themes);
            eprintln!("{}", gettext("Koema Shell: Tema aplicado"));
        }
        if theming.themes.clock() != clock {
            bar::follow_clock(theming.themes.clock());
        }
        if theming.themes.workspace_switcher() != switcher {
            bar::follow_workspace_switcher(theming.themes.workspace_switcher());
        }
        if theming.themes.taskbar_layout() != layout {
            let (alignment, size) = theming.themes.taskbar_layout();
            bar::follow_layout(alignment, size);
        }
        if theming.themes.color_scheme() != scheme {
            announce(theming.themes.color_scheme());
        }
        if theming.themes.accessibility() != accessibility || theming.themes.motion() != motion {
            announce_accessibility(&theming.themes.accessibility(), &theming.themes.motion());
        }
        report(Source::Themes, result);
        // also when it did not change: an image that did not open is tried again, and its
        // error stands until it opens
        report(
            Source::Wallpaper,
            desktop::follow(&theming.themes).map_err(|error| vec![error]),
        );
        watched
    };
    // the configuration chose another Tema file
    if theming.borrow().themes.watched() != watched {
        watch(theming);
    }
}
