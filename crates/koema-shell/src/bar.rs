//! What a Barra de Tarefas holds: its zones and the GTK view of each widget. Every name given
//! with `add_css_class` here is a Tema's name for that element, documented in
//! `themes/koema-escuro.css`.

mod apps;
mod bluetooth;
mod brightness;
mod calendar;
mod clock;
mod keyboard_layout;
pub mod keys;
mod media;
mod media_keys;
mod network;
mod notices;
mod panel;
mod power_menu;
mod preview;
mod quick_row;
mod quick_settings;
mod screenshots;
mod sharing;
mod start_menu;
mod switcher;
mod volume;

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

use crate::koemawm::Koemawm;

/// The data sources every bar and the Ilha read, one of each for the whole shell, and its one
/// Painel.
#[derive(Clone)]
pub struct Sources {
    pub clocks: clock::Clocks,
    /// None when koemaWM offers no window list (a shell started by hand elsewhere).
    open_apps: Option<apps::OpenApps>,
    panels: panel::Panels,
    start_buttons: start_menu::Buttons,
    trays: tray::Trays,
    /// None when koemaWM's protocols are not there (GTK not on Wayland).
    pub keyboard_layouts: Option<keyboard_layout::KeyboardLayouts>,
    /// For the Ilha's Áreas de Trabalho.
    pub koemawm: Option<Rc<Koemawm>>,
    /// The Ilha's media Widget's players; none without a session bus.
    pub media: media::Media,
    /// The Ilha's volume; with no sound server, no output.
    pub volumes: volume::Volumes,
    /// The Bluetooth; without a system bus, or BlueZ on it, absent.
    bluetooths: bluetooth::Bluetooths,
    /// The network; without a system bus, or NetworkManager on it, absent.
    networks: network::Networks,
    /// The brightness of a screen the system dims; without one, nothing.
    brightnesses: brightness::Brightnesses,
    /// The power menu; without a system bus, or logind on it, absent.
    powers: power_menu::PowerMenus,
    /// The Notificações the apps send; none without a session bus.
    pub notifications: Option<notifications::Service>,
    /// The Ilha's Widgets of the Notificações; none without a session bus.
    pub notices: Option<Rc<notices::Notices>>,
    /// Looks for updates and tells of them; none without a session bus. Kept to go on.
    _updates_notice: Option<Rc<koema_shell::updates::notice::Notice>>,
    /// Tells of USB sticks and external disks plugged in; none without both buses. Kept to go on.
    _disks_notice: Option<Rc<koema_shell::disks::Notice>>,
    /// Tells of the user's print jobs that ended or failed; none without a session bus. Kept to go on.
    _printers_notice: Option<Rc<koema_shell::printers::notice::Notice>>,
}

/// The click on the aviso de atualizações: the Painel de Configurações on its Atualizações page,
/// or brought there if it is open.
fn open_updates_page() {
    let command = format!("koema-painel --pagina {}", koema_shell::updates::notice::PAGE);
    let launched = gio::AppInfo::create_from_commandline(&command, None, gio::AppInfoCreateFlags::NONE)
        .and_then(|info| info.launch(&[], None::<&gio::AppLaunchContext>));
    if let Err(error) = launched {
        eprintln!("{} {error}", gettext("Koema Shell: atualizações:"));
    }
}

impl Sources {
    /// `koemawm`: koemaWM's protocols, if GTK is on Wayland; `bus`: the session bus, if there
    /// is one; `system_bus`: the system's, if there is one.
    pub fn start(
        koemawm: Option<Rc<Koemawm>>,
        bus: Option<gio::DBusConnection>,
        system_bus: Option<gio::DBusConnection>,
    ) -> Self {
        let keyboard_layouts = koemawm.as_ref().map(keyboard_layout::KeyboardLayouts::start);
        let open_apps = koemawm.clone().and_then(apps::OpenApps::start);
        let panels = panel::Panels::new(koemawm.clone());
        let start_buttons = start_menu::Buttons::default();
        // koemaWM's taskbar gesture: that monitor's bar asks for the keyboard
        if let Some(koemawm) = &koemawm {
            let weak = Rc::downgrade(koemawm);
            koemawm.on_dispatch(move |_| {
                let Some(koemawm) = weak.upgrade() else {
                    return;
                };
                let asked = std::mem::take(&mut koemawm.received.borrow_mut().taskbar_keyboards);
                let monitors = gtk::gdk::Display::default().map(|d| d.monitors());
                for output in asked {
                    let monitor = monitors
                        .iter()
                        .flat_map(|list| list.iter::<gtk::gdk::Monitor>().flatten())
                        .find(|m| {
                            m.downcast_ref::<gdk4_wayland::WaylandMonitor>()
                                .and_then(|m| m.wl_output())
                                .as_ref()
                                == Some(&output)
                        });
                    if let Some(monitor) = monitor {
                        keys::take(&monitor);
                    }
                }
            });
        }
        if let Some(open_apps) = &open_apps {
            let (panels, start_buttons) = (panels.clone(), start_buttons.clone());
            open_apps
                .on_start_menu(move |open_apps, output| start_buttons.toggle(&panels, open_apps, output));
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
        let updates_notice = bus.as_ref().map(|bus| {
            Rc::new(koema_shell::updates::notice::Notice::start(
                bus,
                system_bus.as_ref(),
                koema_shell::updates::notice::Timing::DEFAULT,
                koema_shell::updates::notice::memory_path(),
                open_updates_page,
            ))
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
        // the volume, microphone, brightness and media keys koemaWM takes as shortcuts
        if let Some(koemawm) = &koemawm {
            media_keys::follow(koemawm, volumes.clone(), brightnesses.clone(), media.clone());
            // the window switcher koemaWM runs, drawn
            switcher::follow(koemawm);
            // the screenshots koemaWM takes, told as an aviso
            if let Some(bus) = &bus {
                screenshots::follow(koemawm, bus);
            }
        }
        Self {
            _updates_notice: updates_notice,
            _disks_notice: disks_notice,
            _printers_notice: printers_notice,
            brightnesses,
            notices: notifications.as_ref().map(notices::Notices::start),
            notifications,
            clocks: clock::Clocks::start(),
            open_apps,
            panels,
            start_buttons,
            media,
            trays: tray::Trays::start(bus),
            keyboard_layouts,
            powers: power_menu::PowerMenus::start(system_bus.as_ref(), koemawm.clone()),
            koemawm,
            volumes,
            bluetooths: bluetooth::Bluetooths::start(system_bus.as_ref()),
            networks: network::Networks::start(system_bus.as_ref()),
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

    /// The Ilha's network, which opens the Ajustes rápidos below it.
    pub fn network(&self) -> gtk::Button {
        let button = self.networks.view();
        self.opens_quick_settings(&button);
        button
    }

    /// The Ilha's Bluetooth, which opens the Ajustes rápidos below it.
    pub fn bluetooth(&self) -> gtk::Button {
        let button = self.bluetooths.view();
        self.opens_quick_settings(&button);
        button
    }

    /// The Ilha's button of the Ajustes rápidos, which opens them below it.
    pub fn quick_settings(&self) -> gtk::Button {
        let button = zones::island_quick_settings();
        self.opens_quick_settings(&button);
        button
    }

    /// The Ilha's count of Notificações, which opens the calendar Painel with the Histórico
    /// below it; `None` without a session bus.
    pub fn notification_count(&self) -> Option<gtk::Button> {
        let count = self.notices.as_ref()?.count();
        let (panels, notifications) = (self.panels.clone(), self.notifications.clone());
        count.connect_clicked(move |count| {
            let name = gettext("Calendário");
            panels.toggle(count.upcast_ref(), "calendar-panel", &name, || {
                calendar::content(notifications.as_ref())
            });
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

    /// The Ilha's title of the active window on `monitor`, cut to `max_length` letters; hidden
    /// for good without the window list.
    pub fn window_title(&self, monitor: &gtk::gdk::Monitor, max_length: u32) -> gtk::Label {
        let label = zones::island_window_title(None);
        if let Some(open_apps) = &self.open_apps {
            open_apps.show_window_title(&label, monitor, max_length);
        }
        label
    }
}

/// Fills a bar with its zones, as in Windows 11: in the centre the Menu Iniciar button and the
/// apps, on the right the tray, the button of the Ajustes rápidos and the clock.
pub fn fill(bar: &gtk::Box, sources: &Sources, monitor: &gtk::gdk::Monitor) {
    let start_button = start_menu::button(&sources.panels, sources.open_apps.clone());
    sources.start_buttons.add(&start_button, monitor);
    // the pinned and open apps
    let apps = match &sources.open_apps {
        Some(open_apps) => open_apps.view(monitor),
        None => zones::zone("taskbar-apps"),
    };
    let clock = sources.clocks.view();
    sources
        .panels
        .opens(&clock, "calendar-panel", gettext("Calendário"), {
            let notifications = sources.notifications.clone();
            move || calendar::content(notifications.as_ref())
        });
    let quick = zones::quick_settings_button();
    sources.opens_quick_settings(&quick);
    let koemawm = sources
        .koemawm
        .as_ref()
        .filter(|koemawm| koemawm.can_show_desktop());
    let show_desktop = koemawm.map(|koemawm| show_desktop_strip(koemawm, monitor));
    // the tray: the apps in the background
    let zones = zones::zones(
        &start_button,
        &apps,
        &sources.trays.view(),
        &quick,
        &clock,
        show_desktop.as_ref(),
        sources
            .koemawm
            .as_ref()
            .map(|koemawm| workspaces::view(koemawm, monitor))
            .as_ref(),
    );
    // the sign of a captured screen, first on the right
    if let (Some(koemawm), Some(right)) = (&sources.koemawm, zones.end_widget().and_downcast::<gtk::Box>()) {
        right.prepend(&sharing::view(koemawm));
    }
    bar.append(&zones);
    sources.panels.closed_by_presses_on(bar);
    LAYOUT.with_borrow_mut(|(alignment, size, bars)| {
        lay_out(bar, *alignment, *size);
        bars.push(bar.downgrade());
    });
}

/// The strip at the edge of `monitor`'s bar: a press asks koemaWM for that monitor's desktop, and
/// its name follows what koemaWM says a press does.
fn show_desktop_strip(koemawm: &Rc<Koemawm>, monitor: &gtk::gdk::Monitor) -> gtk::Button {
    let strip = zones::show_desktop_strip(koemawm.desktop_is_shown(monitor));
    let (weak, on) = (Rc::downgrade(koemawm), monitor.clone());
    strip.connect_clicked(move |_| {
        if let Some(koemawm) = weak.upgrade() {
            koemawm.show_desktop(&on);
        }
    });
    let (weak, on, named) = (Rc::downgrade(koemawm), monitor.clone(), strip.downgrade());
    // shortcut: a bar made anew leaves this callback registered, idle once its strip is gone;
    // unregister it if bars come to be made anew often
    koemawm.on_dispatch(move |changed| {
        if let (true, Some(koemawm), Some(strip)) = (changed, weak.upgrade(), named.upgrade()) {
            zones::set_desktop_shown(&strip, koemawm.desktop_is_shown(&on));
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
