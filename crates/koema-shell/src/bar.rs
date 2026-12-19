//! What a Barra de Tarefas holds: its zones and the GTK view of each widget. Every name given
//! with `add_css_class` here is a Tema's name for that element, documented in
//! `themes/koema-escuro.css`.

mod apps;
mod battery;
mod bluetooth;
mod brightness;
mod calendar;
mod caps_lock_feedback;
mod capture_bar;
mod card;
mod clock;
pub mod island_keys;
mod keyboard_layout;
pub mod keys;
mod media;
mod media_keys;
mod network;
mod notices;
pub(crate) mod panel;
mod panel_parts;
mod power_menu;
mod preview;
mod privacy;
mod quick_row;
mod quick_settings;
mod recording;
mod screenshots;
mod sharing;
mod start_menu;
mod switcher;
mod tiling_feedback;
mod tiling_switch;
mod timer;
mod usage;
mod volume;
mod weather;
mod widget_panel;

pub use clock::follow_format as follow_clock;
pub use workspaces::follow as follow_workspace_switcher;

use koema_config::shell::{Alignment, Size};

thread_local! {
    /// The alignment and the size `shell.toml` chooses, and every bar.
    static LAYOUT: std::cell::RefCell<(Alignment, Size, Vec<gtk::glib::WeakRef<gtk::Box>>)> = Default::default();
}

/// Puts every bar in `alignment` and `size`, now and from now on.
pub fn follow_layout(alignment: Alignment, size: Size) {
    LAYOUT.with_borrow_mut(|(aligned, sized, bars)| {
        (*aligned, *sized) = (alignment, size);
        bars.retain(|bar| bar.upgrade().is_some());
        for bar in bars.iter().filter_map(|bar| bar.upgrade()) {
            lay_out(&bar, alignment, size);
        }
    });
}

/// How much of `monitor`'s height the Barra de Tarefas takes at the bottom, as it is on screen;
/// nothing when the monitor has none.
pub(crate) fn taskbar_height_on(monitor: &gtk::gdk::Monitor) -> i32 {
    // a bar being made or laid out again has it borrowed: that moment's height is not known yet
    LAYOUT.with(|layout| {
        let Ok(layout) = layout.try_borrow() else { return 0 };
        let windows = layout.2.iter().filter_map(|bar| bar.upgrade()?.root());
        let on = windows.filter_map(|root| root.downcast::<gtk::Window>().ok());
        on.filter(|window| gtk4_layer_shell::LayerShell::monitor(window).as_ref() == Some(monitor))
            .map(|window| window.height())
            .max()
            .unwrap_or(0)
    })
}

fn lay_out(bar: &gtk::Box, alignment: Alignment, size: Size) {
    zones::size(bar, size);
    if let Some(zones) = bar.first_child().and_downcast::<gtk::CenterBox>() {
        zones::align(&zones, alignment);
    }
}
mod workspaces;
pub use start_menu::follow_symbol;
mod tray;

use std::rc::Rc;

use gettextrs::gettext;
use gtk4::{self as gtk, gio, prelude::*};

use koema_shell::{notifications::dbus as notifications, zones};

use crate::koema_comp::KoemaComp;

/// The data sources every bar and the Ilha read, one of each for the whole shell, and its one
/// Painel.
#[derive(Clone)]
pub struct Sources {
    pub clocks: clock::Clocks,
    /// The events of the calendar and the next one, which the clock, the Ilha's Widget and the
    /// Painel do calendário all show.
    calendars: calendar::Calendars,
    /// None when Koema Comp offers no window list (a shell started by hand elsewhere).
    open_apps: Option<apps::OpenApps>,
    panels: panel::Panels,
    start_buttons: start_menu::Buttons,
    /// What the Menu Iniciar draws on besides the apps.
    start: start_menu::Parts,
    trays: tray::Trays,
    /// None when Koema Comp's protocols are not there (GTK not on Wayland).
    pub keyboard_layouts: Option<keyboard_layout::KeyboardLayouts>,
    /// For the Ilha's Áreas de Trabalho.
    pub koema_comp: Option<Rc<KoemaComp>>,
    /// The Ilha's media Widget's players; none without a session bus.
    pub media: media::Media,
    /// The Ilha's volume; with no sound server, no output.
    pub volumes: volume::Volumes,
    /// The Ilha's timer, stopwatch and Pomodoro, which count for the whole Shell.
    timers: timer::Timers,
    /// The weather of the city chosen, asked of nobody until one is.
    weathers: weather::Weathers,
    /// What uses the microphone and the camera and whether the screen is captured, which the
    /// Ilha's privacy Widget and the sign on the Barra de Tarefas show.
    privacies: privacy::Privacies,
    /// The Bluetooth; without a system bus, or BlueZ on it, absent.
    bluetooths: bluetooth::Bluetooths,
    /// The network; without a system bus, or NetworkManager on it, absent.
    networks: network::Networks,
    /// The Ilha's processor, memory and network speed, sampled while a Widget or a Painel looks.
    usages: usage::Usages,
    /// The brightness of a screen the system dims; without one, nothing.
    brightnesses: brightness::Brightnesses,
    /// The battery and the power plan, which the Ilha's battery Widget shows; a machine without a
    /// battery has none.
    batteries: battery::Batteries,
    /// The power menu; without a system bus, or logind on it, absent.
    powers: power_menu::PowerMenus,
    /// The Notificações the apps send; none without a session bus.
    pub notifications: Option<notifications::Service>,
    /// The Ilha's Widgets of the Notificações; none without a session bus.
    pub notices: Option<Rc<notices::Notices>>,
    /// Looks for updates and tells of them; none without a session bus, or with `shell.toml`'s
    /// `updates_notice` off. Kept to go on.
    _updates_notice: Option<Rc<koema_shell::updates::notice::Notice>>,
    /// Tells of USB sticks and external disks plugged in; none without both buses. Kept to go on.
    _disks_notice: Option<Rc<koema_shell::disks::Notice>>,
    /// Tells of the user's print jobs that ended or failed; none without a session bus. Kept to go on.
    _printers_notice: Option<Rc<koema_shell::printers::notice::Notice>>,
}

/// The click on the aviso de atualizações: the Painel de Configurações on its Atualizações page,
/// or brought there if it is open.
fn open_updates_page() {
    open_page(koema_shell::updates::notice::PAGE);
}

/// The Painel de Configurações on the page `page`, or brought there if it is open.
pub(crate) fn open_page(page: &str) {
    let command = format!("koema-painel --pagina {page}");
    let launched = koema_shell::accounts::parental::launch_command(&command);
    if let Err(error) = launched {
        eprintln!(
            "{} {error}",
            gettext("Koema Shell: não abriu o Painel de Configurações:")
        );
    }
}

impl Sources {
    /// `koema-comp`: Koema Comp's protocols, if GTK is on Wayland; `bus`: the session bus, if there
    /// is one; `system_bus`: the system's, if there is one.
    pub fn start(
        koema_comp: Option<Rc<KoemaComp>>,
        bus: Option<gio::DBusConnection>,
        system_bus: Option<gio::DBusConnection>,
    ) -> Self {
        let keyboard_layouts = koema_comp.as_ref().map(keyboard_layout::KeyboardLayouts::start);
        // before anything lists or launches an app: they obey it
        koema_shell::accounts::parental::start_session(system_bus.as_ref(), koema_shell::accounts::own_uid());
        let open_apps = koema_comp.clone().and_then(apps::OpenApps::start);
        let panels = panel::Panels::new(koema_comp.clone());
        let start_buttons = start_menu::Buttons::default();
        let powers = power_menu::PowerMenus::start(system_bus.as_ref(), koema_comp.clone());
        let watchers = start_menu::AccountWatchers::default();
        let on_account = watchers.clone();
        let start = start_menu::Parts {
            panels: panels.clone(),
            powers: powers.clone(),
            account: koema_shell::accounts::dbus::Source::start(
                system_bus.as_ref(),
                koema_shell::accounts::own_uid(),
                move |source| on_account.borrow_mut().retain(|show| show(source)),
            ),
            watchers,
        };
        // Koema Comp's taskbar gesture: that monitor's bar asks for the keyboard
        if let Some(koema_comp) = &koema_comp {
            let weak = Rc::downgrade(koema_comp);
            koema_comp.on_dispatch(move |_| {
                let Some(koema_comp) = weak.upgrade() else {
                    return;
                };
                let (asked, island_asked) = {
                    let mut received = koema_comp.received.borrow_mut();
                    (
                        std::mem::take(&mut received.taskbar_keyboards),
                        std::mem::take(&mut received.island_keyboards),
                    )
                };
                let monitors = gtk::gdk::Display::default().map(|d| d.monitors());
                let find = |output: &wayland_client::protocol::wl_output::WlOutput| {
                    monitors
                        .iter()
                        .flat_map(|list| list.iter::<gtk::gdk::Monitor>().flatten())
                        .find(|m| {
                            m.downcast_ref::<gdk4_wayland::WaylandMonitor>()
                                .and_then(|m| m.wl_output())
                                .as_ref()
                                == Some(output)
                        })
                };
                for output in asked {
                    if let Some(monitor) = find(&output) {
                        keys::take(&monitor);
                    }
                }
                for output in island_asked {
                    // the Ilha is behind a window in tela cheia, and a keyboard on a bar nobody
                    // sees is a trap: the window keeps it
                    if koema_comp.received.borrow().fullscreen_in_front() {
                        continue;
                    }
                    if let Some(monitor) = find(&output) {
                        island_keys::take(&monitor);
                    }
                }
            });
        }
        if let Some(open_apps) = &open_apps {
            let (start, start_buttons) = (start.clone(), start_buttons.clone());
            open_apps.on_start_menu(move |open_apps, output| start_buttons.toggle(&start, open_apps, output));
        }
        let notifications = bus.as_ref().and_then(|bus| {
            notifications::Service::start(bus, |service| {
                let text = calendar::other_owner(service);
                crate::errors::tell(koema_shell::error_strip::Source::Notifications, text);
                calendar::refresh(service);
            })
        });
        // the kernel's folder of backlights; another one for tests, which have no such screen
        let backlights =
            std::env::var_os("KOEMA_BACKLIGHT_DIR").unwrap_or_else(|| "/sys/class/backlight".into());
        // the program that speaks to external monitors over the cable; likewise
        let ddcutil = std::env::var_os("KOEMA_DDCUTIL").unwrap_or_else(|| "ddcutil".into());
        let updates_notice = bus.as_ref().and_then(|bus| {
            koema_shell::updates::notice::Notice::start_if_wanted(
                &koema_config::dir(),
                bus,
                system_bus.as_ref(),
                koema_shell::updates::notice::Timing::DEFAULT,
                koema_shell::updates::notice::memory_path(),
                open_updates_page,
            )
            .map(Rc::new)
        });
        let disks_notice = bus.as_ref().and_then(|bus| {
            koema_shell::disks::Notice::start(
                bus,
                system_bus.as_ref(),
                koema_shell::disks::open_in_file_manager,
            )
            .map(Rc::new)
        });
        let printers_notice = bus.as_ref().map(|bus| {
            Rc::new(koema_shell::printers::notice::Notice::start(
                bus,
                koema_shell::printers::Client::system(),
            ))
        });
        let brightnesses =
            brightness::Brightnesses::start(system_bus.as_ref(), backlights.into(), ddcutil.into());
        let (media, volumes) = (media::Media::start(bus.clone()), volume::Volumes::start());
        let timers = timer::Timers::start(bus.clone());
        let privacies = privacy::Privacies::start(&volumes, koema_comp.clone());
        // the volume, microphone, brightness and media keys Koema Comp takes as shortcuts
        if let Some(koema_comp) = &koema_comp {
            let exclusive = bus.as_ref().map(koema_shell::exclusive::Exclusive::start);
            media_keys::follow(koema_comp, volumes.clone(), brightnesses.clone(), media.clone(), exclusive);
            // the window switcher Koema Comp runs, drawn
            switcher::follow(koema_comp);
            // what the screen says when the Tiling turns on or off
            tiling_feedback::follow(koema_comp);
            // and when Caps Lock does
            caps_lock_feedback::follow(koema_comp);
            // the capture bar Koema Comp asks for
            capture_bar::follow(koema_comp);
            // the screenshots Koema Comp takes, told as an aviso
            if let Some(bus) = &bus {
                screenshots::follow(koema_comp, bus);
            }
        }
        let networks = network::Networks::start(system_bus.as_ref());
        // the events of the calendar, and the Avisos of their reminders
        let calendars = calendar::Calendars::start(bus.clone(), panels.clone(), notifications.clone());
        Self {
            usages: usage::Usages::start(networks.clone()),
            _updates_notice: updates_notice,
            _disks_notice: disks_notice,
            _printers_notice: printers_notice,
            brightnesses,
            batteries: battery::Batteries::start(system_bus.as_ref()),
            notices: notifications.as_ref().map(notices::Notices::start),
            notifications,
            clocks: clock::Clocks::start(),
            calendars,
            open_apps,
            panels,
            start_buttons,
            media,
            trays: tray::Trays::start(bus),
            keyboard_layouts,
            powers,
            start,
            koema_comp,
            volumes,
            timers,
            weathers: weather::Weathers::start(),
            privacies,
            bluetooths: bluetooth::Bluetooths::start(system_bus.as_ref()),
            networks,
        }
    }

    /// Makes a click on `button`, on either bar, open and close the Ajustes rápidos.
    fn opens_quick_settings(&self, button: &gtk::Button) {
        let (panels, volumes) = (self.panels.clone(), self.volumes.clone());
        let (bluetooths, networks) = (self.bluetooths.clone(), self.networks.clone());
        let (powers, brightnesses) = (self.powers.clone(), self.brightnesses.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Ajustes rápidos");
            panels.toggle(button.upcast_ref(), "quick-settings", &name, || {
                quick_settings::content(&volumes, &brightnesses, &networks, &bluetooths, &powers)
            });
        });
    }

    /// The Ilha's network: a click opens the Painel do Wi-Fi below it.
    pub fn network(&self) -> gtk::Button {
        let button = self.networks.view();
        let (panels, networks) = (self.panels.clone(), self.networks.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Rede");
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                networks.panel(&panels)
            });
        });
        button
    }

    /// The Ilha's Bluetooth: a click opens the Painel do Bluetooth below it.
    pub fn bluetooth(&self) -> gtk::Button {
        let button = self.bluetooths.view();
        let (panels, bluetooths) = (self.panels.clone(), self.bluetooths.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Bluetooth");
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                bluetooths.panel(&panels)
            });
        });
        button
    }

    /// The Ilha's media: a click on its title opens the Painel de mídia below it, the buttons ask
    /// the player.
    pub fn media(&self) -> gtk::Box {
        self.media.view(&self.panels)
    }

    /// The Ilha's volume: a click opens the Painel do volume below it, the middle button mutes,
    /// the wheel changes the volume.
    pub fn volume(&self) -> gtk::Button {
        let button = self.volumes.view();
        let (panels, volumes) = (self.panels.clone(), self.volumes.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Volume");
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                volumes.panel(&panels)
            });
        });
        button
    }

    /// The Ilha's battery: not there on a machine without one; a click opens its Painel below it.
    pub fn battery(&self) -> gtk::Button {
        self.batteries.view(&self.panels)
    }

    /// The Ilha's brightness: the wheel changes it, a click opens its Painel below it.
    pub fn brightness(&self) -> gtk::Button {
        self.brightnesses.view(&self.panels)
    }

    /// The Ilha's processor and memory: a click opens the Painel of both below it.
    pub fn cpu_memory(&self) -> gtk::Button {
        self.usages.cpu_memory(&self.panels)
    }

    /// The Ilha's network speed: a click opens its Painel below it.
    pub fn network_speed(&self) -> gtk::Button {
        self.usages.network_speed(&self.panels)
    }

    /// The Ilha's privacy Widget on `monitor`: what uses the microphone and the camera and
    /// whether the screen is captured, gone while nothing is; a click opens its Painel below it.
    pub fn privacy(&self, monitor: &gtk::gdk::Monitor) -> gtk::Button {
        self.privacies.view(monitor, &self.panels)
    }

    /// The Ilha's timer: a click opens its Painel below it, the middle button pauses and
    /// continues what it shows.
    pub fn timer(&self) -> gtk::Button {
        self.timers.view(&self.panels)
    }

    /// The Ilha's weather: the temperature of the city chosen, which a click turns into the
    /// Painel below it.
    pub fn weather(&self) -> gtk::Button {
        self.weathers.view(&self.panels)
    }

    /// The Ilha's Widget of the Tiling on `monitor`: a click opens its Painel do Widget, the
    /// middle button turns the Tiling on and off. None without Koema Comp's protocols.
    pub fn tiling(&self, monitor: &gtk::gdk::Monitor) -> Option<gtk::Button> {
        Some(tiling_switch::view(
            self.koema_comp.as_ref()?,
            &self.panels,
            monitor,
        ))
    }
    /// The Ilha's button of the Ajustes rápidos, which opens them below it.
    pub fn quick_settings(&self) -> gtk::Button {
        let button = zones::island_quick_settings();
        self.opens_quick_settings(&button);
        button
    }

    /// The Ilha's calendar: the date and the next event, which opens the Painel do calendário
    /// below it, the one the clock of the Barra de Tarefas opens.
    pub fn calendar(&self) -> gtk::Button {
        let button = self.calendars.widget();
        self.opens_the_calendar(&button);
        button
    }

    /// Makes a click on `button`, a Widget of the Ilha, open and close the Painel do calendário.
    fn opens_the_calendar(&self, button: &gtk::Button) {
        let (panels, calendars, notifications) = (
            self.panels.clone(),
            self.calendars.clone(),
            self.notifications.clone(),
        );
        button.connect_clicked(move |button| {
            let name = gettext("Calendário");
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                calendars.content(&panels, notifications.as_ref())
            });
        });
    }

    /// The Ilha's count of Notificações, which opens the Painel with the Histórico in it; `None`
    /// without a session bus.
    pub fn notification_count(&self) -> Option<gtk::Button> {
        let notices = self.notices.clone()?;
        let count = notices.count();
        let panels = self.panels.clone();
        count.connect_clicked(move |count| {
            let name = gettext("Notificações");
            panels.toggle(count.upcast_ref(), panel::WIDGET_PANEL, &name, || notices.panel());
        });
        Some(count)
    }

    /// Makes a press anywhere on `bar`, a bar of the Ilha, close the Painel, as on the Barra de
    /// Tarefas.
    pub fn closes_the_painel(&self, bar: &gtk::Box) {
        self.panels.closed_by_presses_on(bar);
    }

    /// The icon of the app whose window has `app_id`, for the Ilha's Pilha; the generic one
    /// without the app files.
    pub fn app_image(&self, app_id: &str) -> gtk::Image {
        match &self.open_apps {
            Some(open_apps) => open_apps.image_of(app_id),
            None => gtk::Image::from_icon_name("application-x-executable"),
        }
    }

    /// The Ilha's title of the active window on `monitor`, cut to `max_length` letters; empty
    /// for good without the window list. It is always as wide as the longest title it shows, so
    /// that the Widgets beside it keep their places whatever the title says.
    pub fn window_title(&self, monitor: &gtk::gdk::Monitor, max_length: u32) -> gtk::Label {
        let label = zones::island_window_title(None);
        zones::keep_title_width(&label, max_length);
        if let Some(open_apps) = &self.open_apps {
            open_apps.show_window_title(&label, monitor, max_length);
        }
        label
    }
}

/// Fills a bar with its zones, as in Windows 11: in the centre the Menu Iniciar button and the
/// apps, on the right the tray, the button of the Ajustes rápidos and the clock.
pub fn fill(bar: &gtk::Box, sources: &Sources, monitor: &gtk::gdk::Monitor) {
    let start_button = start_menu::button(&sources.start, sources.open_apps.clone());
    sources.start_buttons.add(&start_button, monitor);
    // the pinned and open apps
    let apps = match &sources.open_apps {
        Some(open_apps) => open_apps.view(monitor),
        None => zones::zone("taskbar-apps"),
    };
    let clock = sources.clocks.view(sources.calendars.says_to_the_clock());
    sources.calendars.opens_from(&clock);
    {
        let (panels, calendars, notifications) = (
            sources.panels.clone(),
            sources.calendars.clone(),
            sources.notifications.clone(),
        );
        clock.connect_clicked(move |clock| {
            let name = gettext("Calendário");
            panels.toggle(clock.upcast_ref(), "calendar-panel", &name, || {
                calendars.content(&panels, notifications.as_ref())
            });
        });
    }
    let quick = zones::quick_settings_button();
    sources.opens_quick_settings(&quick);
    let koema_comp = sources
        .koema_comp
        .as_ref()
        .filter(|koema_comp| koema_comp.can_show_desktop());
    let show_desktop = koema_comp.map(|koema_comp| show_desktop_strip(koema_comp, monitor));
    // the tray: the apps in the background
    let zones = zones::zones(
        &start_button,
        &apps,
        &sources.trays.view(),
        &quick,
        &clock,
        show_desktop.as_ref(),
        sources
            .koema_comp
            .as_ref()
            .map(|koema_comp| workspaces::view(koema_comp, monitor))
            .as_ref(),
    );
    // the sign of a captured screen, first on the right
    if let (Some(koema_comp), Some(right)) =
        (&sources.koema_comp, zones.end_widget().and_downcast::<gtk::Box>())
    {
        right.prepend(&sharing::view(koema_comp, monitor, &sources.privacies));
        // and the sign of a recording of the screen, before it
        right.prepend(&recording::view(koema_comp));
    }
    bar.append(&zones);
    sources.panels.closed_by_presses_on(bar);
    LAYOUT.with_borrow_mut(|(alignment, size, bars)| {
        lay_out(bar, *alignment, *size);
        bars.push(bar.downgrade());
    });
}

/// The strip at the edge of `monitor`'s bar: a press asks Koema Comp for that monitor's desktop, and
/// its name follows what Koema Comp says a press does.
fn show_desktop_strip(koema_comp: &Rc<KoemaComp>, monitor: &gtk::gdk::Monitor) -> gtk::Button {
    let strip = zones::show_desktop_strip(koema_comp.desktop_is_shown(monitor));
    let (weak, on) = (Rc::downgrade(koema_comp), monitor.clone());
    strip.connect_clicked(move |_| {
        if let Some(koema_comp) = weak.upgrade() {
            koema_comp.show_desktop(&on);
        }
    });
    let (weak, on, named) = (Rc::downgrade(koema_comp), monitor.clone(), strip.downgrade());
    // shortcut: a bar made anew leaves this callback registered, idle once its strip is gone;
    // unregister it if bars come to be made anew often
    koema_comp.on_dispatch(move |changed| {
        if let (true, Some(koema_comp), Some(strip)) = (changed, weak.upgrade(), named.upgrade()) {
            zones::set_desktop_shown(&strip, koema_comp.desktop_is_shown(&on));
        }
    });
    strip
}

/// A menu opened from `widget` on a bar, named `class` for the Tema, pointing at it. It hangs
/// from the widget's zone, which stays when the bar is shown again and its widgets made anew, and
/// is taken off the zone once closed, after the chosen item's action ran. `None` for a widget not
/// in a zone.
fn menu(
    widget: &impl IsA<gtk::Widget>,
    class: &str,
    model: Option<&gio::MenuModel>,
) -> Option<gtk::PopoverMenu> {
    let zone = widget.parent()?;
    let bounds = widget.compute_bounds(&zone)?;
    let popover = gtk::PopoverMenu::from_model(model);
    popover.add_css_class(class);
    popover.set_position(gtk::PositionType::Top);
    popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
        bounds.x() as i32,
        bounds.y() as i32,
        bounds.width() as i32,
        bounds.height() as i32,
    )));
    popover.set_parent(&zone);
    popover.connect_closed(|popover| {
        let popover = popover.clone();
        gtk::glib::idle_add_local_once(move || popover.unparent());
    });
    Some(popover)
}

/// Takes the widgets off `zone`, but not a [`menu`] open from it, which stays.
fn clear(zone: &gtk::Box) {
    let mut child = zone.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if !widget.is::<gtk::Popover>() {
            zone.remove(&widget);
        }
    }
}
