//! The pinned and open apps' view and its real sources: Koema Comp's window list and Áreas de
//! Trabalho, through [`crate::koema_comp`], the system's app files and the pinned file. What each bar
//! shows, what a click does and what an icon's menu offers is the model's,
//! [`koema_shell::apps`].

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use gdk4_wayland::prelude::WaylandSurfaceExtManual;
use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_shell::{
    apps::{self, Action, App, Click, Icon},
    error_strip::Source,
    pinned, window_title, zones,
};
use wayland_client::{Proxy, protocol::wl_output::WlOutput};

use crate::koema_comp::{Handle, KoemaComp};

/// The icon of a window of no known app (freedesktop icon naming).
pub(super) const GENERIC_ICON: &str = "application-x-executable";

/// The open apps of every bar, from one window list for the whole shell.
#[derive(Clone)]
pub struct OpenApps {
    shared: Rc<Shared>,
}

struct Shared {
    koema_comp: Rc<KoemaComp>,
    installed: RefCell<Installed>,
    /// The pinned apps' file ids, as the pinned file lists them.
    pinned: RefCell<Vec<String>>,
    views: RefCell<Vec<View>>,
    titles: RefCell<Vec<TitleView>>,
    /// What the Menu Iniciar's keyboard gesture does, given its monitor.
    on_start_menu: RefCell<Option<StartMenu>>,
    /// The prévia de janela, one for all the bars.
    preview: Rc<super::preview::Preview>,
    _app_files: gio::AppInfoMonitor,
    /// The pinned file, saved by the Painel de Configurações or by hand.
    _pinned_file: Vec<gio::FileMonitor>,
}

type StartMenu = Box<dyn Fn(&OpenApps, &WlOutput)>;

/// The system's app files, for the model and for their icons.
pub(super) struct Installed {
    apps: Vec<App>,
    infos: Vec<gio::AppInfo>,
}

impl Installed {
    pub(super) fn read() -> Self {
        let control = koema_shell::accounts::parental::current();
        let (apps, infos) = gio::AppInfo::all()
            .into_iter()
            .filter(|info| control.allows(info))
            .filter_map(|info| {
                let wm_class = info
                    .downcast_ref::<gio_unix::DesktopAppInfo>()
                    .and_then(|file| file.startup_wm_class())
                    .map(String::from);
                let app = App {
                    id: info.id()?.into(),
                    name: info.display_name().into(),
                    wm_class,
                };
                Some((app, info))
            })
            .unzip();
        Self { apps, infos }
    }

    fn info(&self, id: &str) -> Option<&gio::AppInfo> {
        self.infos.iter().find(|info| info.id().as_deref() == Some(id))
    }

    fn icon(&self, id: &str) -> Option<gio::Icon> {
        self.info(id)?.icon()
    }

    /// The icon of the app whose window has `app_id`; none for a window of no known app.
    pub(super) fn icon_of_window(&self, app_id: &str) -> Option<gio::Icon> {
        self.icon(&apps::app_of(app_id, &self.apps)?.id)
    }
}

/// The apps the pinned file pins, or the default ones of `installed`.
fn read_pinned(installed: &Installed) -> Result<Vec<String>, koema_config::FileError> {
    Ok(pinned::read(&koema_config::dir())?.unwrap_or_else(|| pinned::default(&installed.infos)))
}

/// The Ilha's title of the active window on one monitor.
struct TitleView {
    label: glib::WeakRef<gtk::Label>,
    monitor: WlOutput,
    max_length: u32,
}

/// The open apps zone of one bar.
struct View {
    zone: glib::WeakRef<gtk::Box>,
    monitor: WlOutput,
    shown: Vec<Icon<Handle>>,
    /// Where Koema Comp was last told each window's button is, relative to the bar's surface.
    told: Vec<(Handle, [i32; 4])>,
}

impl OpenApps {
    /// Follows Koema Comp's window list, Área list and Koema protocol, and the app files, from
    /// GLib's main loop. `None` when Koema Comp offers not all three to this connection.
    pub fn start(koema_comp: Rc<KoemaComp>) -> Option<Self> {
        if !koema_comp.lists {
            return None;
        }
        let installed = Installed::read();
        let pinned = read_pinned(&installed).unwrap_or_else(|error| {
            eprintln!(
                "{} {error}",
                gettext("Koema Shell: erro no arquivo dos fixados, a barra começa sem fixados:")
            );
            crate::errors::report(Source::Pinned, vec![error]);
            Vec::new()
        });
        let app_files = gio::AppInfoMonitor::get();
        let pinned_file: Vec<_> = koema_config::watched(koema_config::dir().join(pinned::FILE))
            .into_iter()
            .filter_map(|file| {
                gio::File::for_path(file)
                    .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                    .ok()
            })
            .collect();
        let shared = Rc::new(Shared {
            preview: super::preview::Preview::new(koema_comp.clone()),
            koema_comp: koema_comp.clone(),
            installed: RefCell::new(installed),
            pinned: RefCell::new(pinned),
            views: RefCell::new(Vec::new()),
            titles: RefCell::new(Vec::new()),
            on_start_menu: RefCell::new(None),
            _app_files: app_files.clone(),
            _pinned_file: pinned_file.clone(),
        });
        let weak = Rc::downgrade(&shared);
        app_files.connect_changed(move |_| {
            if let Some(shared) = weak.upgrade() {
                *shared.installed.borrow_mut() = Installed::read();
                shared.show();
            }
        });

        // a change of the Controle parental is obeyed at once, without logging out
        let weak = Rc::downgrade(&shared);
        koema_shell::accounts::parental::on_change(move || {
            if let Some(shared) = weak.upgrade() {
                // what is pinned by default is a choice among the apps there are now
                let installed = Installed::read();
                let pinned = read_pinned(&installed);
                *shared.installed.borrow_mut() = installed;
                if let Ok(pinned) = pinned {
                    *shared.pinned.borrow_mut() = pinned;
                }
                shared.show();
            }
        });

        let pending = Rc::new(std::cell::Cell::new(false));
        for pinned_file in &pinned_file {
            let (weak, pending) = (Rc::downgrade(&shared), pending.clone());
            pinned_file.connect_changed(move |_, _, _, _| {
                // read once the save settles: an editor that empties the file before writing it
                // would show the default apps for a moment
                if pending.replace(true) {
                    return;
                }
                let (weak, pending) = (weak.clone(), pending.clone());
                glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                    pending.set(false);
                    let Some(shared) = weak.upgrade() else { return };
                    // a file with an error keeps the apps pinned until now
                    let read = read_pinned(&shared.installed.borrow());
                    crate::errors::report(Source::Pinned, read.as_ref().err().cloned().into_iter().collect());
                    match read {
                        Ok(apps) if *shared.pinned.borrow() != apps => {
                            *shared.pinned.borrow_mut() = apps;
                            shared.show();
                        }
                        Ok(_) => {}
                        Err(error) => eprintln!(
                            "{} {error}",
                            gettext("Koema Shell: erro no arquivo dos fixados, os fixados continuam:")
                        ),
                    }
                });
            });
        }

        let weak = Rc::downgrade(&shared);
        koema_comp.on_dispatch(move |changed| {
            if let Some(shared) = weak.upgrade() {
                shared.dispatched(changed);
            }
        });
        Some(Self { shared })
    }

    /// Pins the app with file id `app` to every bar, after those pinned already, or unpins it,
    /// and saves the pinned file (see [`pinned::set`]). Ids of apps not installed now stay in the
    /// file. With a pinned file that does not read, the bar changes but the file is kept as it is.
    pub fn set_pinned(&self, app: &str, pin: bool) {
        let shown = self.shared.pinned.borrow().clone();
        let saved = pinned::set(&koema_config::dir(), app, pin, &shown);
        crate::errors::report(
            Source::Pinned,
            saved.as_ref().err().cloned().into_iter().collect(),
        );
        let apps = saved.unwrap_or_else(|error| {
            eprintln!(
                "{} {error}",
                gettext("Koema Shell: os fixados não foram gravados:")
            );
            let mut apps = shown;
            pinned::toggle(&mut apps, app, pin);
            apps
        });
        *self.shared.pinned.borrow_mut() = apps;
        self.shared.show();
    }

    /// Opens a new window of the app with file id `app`, by its file's `new-window` action when
    /// it declares one, so that a running app opens it here instead of showing one it has open
    /// elsewhere. GDK hands it an activation token, by which Koema Comp gives its window the focus;
    /// `from`, what was clicked, Koema Comp is told with the token, for the window to open from it.
    pub fn launch(&self, app: &str, from: Option<&gtk::Widget>) {
        if let Some(info) = self.shared.installed.borrow().info(app) {
            self.launch_info(info, from);
        }
    }

    /// [`Self::launch`] for the app `info` describes.
    pub fn launch_info(&self, info: &gio::AppInfo, from: Option<&gtk::Widget>) {
        launch(info, from.map(|widget| (&self.shared.koema_comp, widget)));
    }

    /// Whether the app with file id `app` is pinned.
    pub fn is_pinned(&self, app: &str) -> bool {
        self.shared.pinned.borrow().iter().any(|id| id == app)
    }

    /// Makes the Menu Iniciar's keyboard gesture, which Koema Comp tells with the monitor it is
    /// for, call `act`.
    pub fn on_start_menu(&self, act: impl Fn(&OpenApps, &WlOutput) + 'static) {
        *self.shared.on_start_menu.borrow_mut() = Some(Box::new(act));
    }

    /// A new pinned and open apps zone, for the bar on `monitor`; it stops being shown when
    /// the bar goes.
    pub fn view(&self, monitor: &gdk::Monitor) -> gtk::Box {
        let zone = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        zone.add_css_class("taskbar-apps");
        let wl_output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()
            .and_then(|monitor| monitor.wl_output());
        if let Some(monitor) = wl_output {
            self.shared.views.borrow_mut().push(View {
                zone: zone.downgrade(),
                monitor,
                shown: Vec::new(),
                told: Vec::new(),
            });
            self.shared.show();
        }
        // the buttons have their places only once the bar is laid out, and GTK tells no widget
        // it moved: look after each frame of the bar
        let weak = Rc::downgrade(&self.shared);
        let connected = std::cell::Cell::new(false);
        zone.connect_map(move |zone| {
            let Some(clock) = zone.frame_clock().filter(|_| !connected.replace(true)) else {
                return;
            };
            let weak = weak.clone();
            clock.connect_after_paint(move |_| {
                if let Some(shared) = weak.upgrade() {
                    shared.tell_targets();
                }
            });
        });
        zone
    }

    /// The icon of the app whose window has `app_id`, or the generic one.
    pub fn image_of(&self, app_id: &str) -> gtk::Image {
        let installed = self.shared.installed.borrow();
        let app = apps::app_of(app_id, &installed.apps);
        match app.and_then(|app| installed.icon(&app.id)) {
            Some(gicon) => gtk::Image::from_gicon(&gicon),
            None => gtk::Image::from_icon_name(GENERIC_ICON),
        }
    }

    /// Keeps `label`, a [`zones::island_window_title`], showing the title of the active window
    /// on `monitor`, cut to `max_length` letters, until it goes.
    pub fn show_window_title(&self, label: &gtk::Label, monitor: &gdk::Monitor, max_length: u32) {
        let wl_output = monitor
            .downcast_ref::<gdk4_wayland::WaylandMonitor>()
            .and_then(|monitor| monitor.wl_output());
        if let Some(monitor) = wl_output {
            self.shared.titles.borrow_mut().push(TitleView {
                label: label.downgrade(),
                monitor,
                max_length,
            });
            self.shared.show_titles();
        }
    }
}

impl Shared {
    fn dispatched(self: &Rc<Self>, changed: bool) {
        if changed {
            self.show();
            self.show_titles();
            let windows = self.koema_comp.received.borrow().windows();
            self.preview.refresh(&windows);
        }
        // out of the dispatch: opening the Menu reads this shell's apps
        let asked = std::mem::take(&mut self.koema_comp.received.borrow_mut().start_menus);
        if let Some(act) = &*self.on_start_menu.borrow() {
            let open_apps = OpenApps { shared: self.clone() };
            for output in &asked {
                act(&open_apps, output);
            }
        }
    }

    /// Shows the title of the active window again on each monitor's Ilha.
    fn show_titles(&self) {
        let windows = self.koema_comp.received.borrow().windows();
        self.titles.borrow_mut().retain(|view| {
            let Some(label) = view.label.upgrade() else {
                return false;
            };
            let title = window_title::shown(&windows, &view.monitor, view.max_length);
            zones::show_window_title(&label, title.as_ref());
            true
        });
    }

    /// Shows each bar's icons again where they changed.
    fn show(self: &Rc<Self>) {
        let windows = self.koema_comp.received.borrow().windows();
        let installed = self.installed.borrow();
        self.views.borrow_mut().retain_mut(|view| {
            let Some(zone) = view.zone.upgrade() else {
                return false;
            };
            let icons = apps::icons(&windows, &installed.apps, &self.pinned.borrow(), &view.monitor);
            if icons != view.shown {
                super::clear(&zone);
                for icon in &icons {
                    // what the same app's icon showed before, for its marker to change from that;
                    // an app already open when this shell started shows its marker as it is, ready
                    let before = view.shown.iter().find(|before| {
                        before.app == icon.app && (icon.app.is_some() || before.name == icon.name)
                    });
                    let open_at_start = || {
                        let received = self.koema_comp.received.borrow();
                        icon.windows
                            .iter()
                            .any(|window| received.was_open_at_start(window))
                    };
                    let was = match before {
                        Some(before) => apps::marker(before),
                        None if open_at_start() => apps::marker(icon),
                        None => None,
                    };
                    // an app that was already asking for attention does not blink again because
                    // the bar made its button anew for another icon's change
                    let noticed = before.is_some_and(|before| before.attention);
                    zone.append(&self.button(icon, &installed, was, noticed));
                }
                view.shown = icons;
            }
            true
        });
    }

    /// Tells Koema Comp where each window's button is, relative to its bar's surface
    /// (`set_rectangle` of the window list), for a window minimising into it or coming back
    /// from it: what changed since last told. Grouped windows get their button's.
    fn tell_targets(&self) {
        let mut told = false;
        for view in self.views.borrow_mut().iter_mut() {
            let Some(zone) = view.zone.upgrade() else {
                continue;
            };
            let surface = zone
                .native()
                .and_then(|native| native.surface())
                .and_then(|surface| {
                    surface
                        .downcast_ref::<gdk4_wayland::WaylandSurface>()?
                        .wl_surface()
                });
            let (Some(root), Some(surface)) = (zone.root(), surface) else {
                continue;
            };
            let buttons = std::iter::successors(zone.first_child(), |w| w.next_sibling())
                .filter(|w| !w.is::<gtk::Popover>());
            let mut wanted = Vec::new();
            for (icon, button) in view.shown.iter().zip(buttons) {
                let Some(bounds) = button.compute_bounds(&root) else {
                    continue;
                };
                let rect =
                    [bounds.x(), bounds.y(), bounds.width(), bounds.height()].map(|v| v.round() as i32);
                // not laid out yet: the next frame tells it
                if rect[2] <= 0 || rect[3] <= 0 {
                    continue;
                }
                for handle in &icon.windows {
                    if !view.told.contains(&(handle.clone(), rect)) && handle.is_alive() {
                        handle.set_rectangle(&surface, rect[0], rect[1], rect[2], rect[3]);
                        told = true;
                    }
                    wanted.push((handle.clone(), rect));
                }
            }
            view.told = wanted;
        }
        if told {
            self.koema_comp.flush();
        }
    }

    /// The button of `icon`, whose marker shows `was` at first and goes to what `icon` says once
    /// the bar drew it so, for the Tema's transition to run: the bar makes its buttons anew at
    /// each change, and a style that never was drawn does not change by a transition.
    fn button(
        self: &Rc<Self>,
        icon: &Icon<Handle>,
        installed: &Installed,
        was: Option<apps::Marker>,
        noticed: bool,
    ) -> gtk::Button {
        let gicon = icon.app.as_deref().and_then(|id| installed.icon(id));
        let image = match &gicon {
            Some(gicon) => gtk::Image::from_gicon(gicon),
            None => gtk::Image::from_icon_name(GENERIC_ICON),
        };
        let button = koema_shell::zones::app_button(&image, &icon.name);
        self.preview.watch(&button, &icon.windows, gicon.as_ref());
        let marker = apps::marker(icon);
        zones::show_app(&button, marker);
        zones::show_attention(&button, icon.attention, noticed);
        if was != marker {
            zones::show_marker(&button, was);
            let frames = std::cell::Cell::new(0);
            button.add_tick_callback(move |button, _| {
                frames.set(frames.get() + 1);
                if frames.get() < 3 {
                    return glib::ControlFlow::Continue;
                }
                if let Some(button) = button.downcast_ref::<gtk::Button>() {
                    zones::show_marker(button, marker);
                }
                glib::ControlFlow::Break
            });
        }
        self.wired(button, icon)
    }

    /// The clicks and the menu of `icon` on its `button`.
    fn wired(self: &Rc<Self>, button: gtk::Button, icon: &Icon<Handle>) -> gtk::Button {
        let weak = Rc::downgrade(self);
        let clicked = icon.clone();
        button.connect_clicked(move |button| {
            if let Some(open_apps) = upgrade(&weak) {
                open_apps.click(&clicked, button.upcast_ref());
            }
        });

        // the middle button always opens a new window
        if let Some(app) = icon.app.clone() {
            let middle = gtk::GestureClick::builder().button(gdk::BUTTON_MIDDLE).build();
            let weak = Rc::downgrade(self);
            middle.connect_released(move |middle, _, _, _| {
                if let Some(open_apps) = upgrade(&weak) {
                    open_apps.launch(&app, middle.widget().as_ref());
                }
            });
            button.add_controller(middle);
        }

        let (menu, actions) = self.menu(icon);
        let open_menu = Rc::new(move |button: &gtk::Widget| {
            // from the zone: the bar may be shown again, this button made anew, while it is open
            if let Some(popover) = super::menu(button, "taskbar-app-menu", Some(menu.upcast_ref())) {
                popover.insert_action_group("icon", Some(&actions));
                popover.popup();
            }
        });
        let right = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let opens = open_menu.clone();
        right.connect_pressed(move |gesture, _, _, _| {
            if let Some(button) = gesture.widget() {
                opens(&button);
            }
        });
        button.add_controller(right);
        // and the menu key, with the bar on the keyboard
        super::keys::action(&button, "menu", move |button| open_menu(button));
        button
    }

    /// The menu of `icon` and the actions its items name, in the group `icon`.
    fn menu(self: &Rc<Self>, icon: &Icon<Handle>) -> (gio::Menu, gio::SimpleActionGroup) {
        let menu = gio::Menu::new();
        let group = gio::SimpleActionGroup::new();
        for action in apps::actions(icon) {
            let (name, label) = match action {
                Action::NewWindow => ("new-window", gettext("Nova janela")),
                Action::Pin => ("pin", gettext("Fixar na Barra de Tarefas")),
                Action::Unpin => ("unpin", gettext("Desafixar da Barra de Tarefas")),
                Action::CloseAll => ("close-all", gettext("Fechar todas as janelas")),
            };
            menu.append(Some(&label), Some(&format!("icon.{name}")));
            let item = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            let icon = icon.clone();
            item.connect_activate(move |_, _| {
                // once the menu is done: pinning shows the bars' icons again, this one's too
                let (weak, icon) = (weak.clone(), icon.clone());
                glib::idle_add_local_once(move || {
                    if let Some(open_apps) = upgrade(&weak) {
                        open_apps.act(action, &icon);
                    }
                });
            });
            group.add_action(&item);
        }
        (menu, group)
    }
}

/// Opens a new window of the app `info` describes, as [`OpenApps::launch`] says, telling
/// Koema Comp it came `from` that widget.
pub fn launch(info: &gio::AppInfo, from: Option<(&Rc<KoemaComp>, &gtk::Widget)>) {
    // the one door every launch of an app of the Shell goes through
    if !koema_shell::accounts::parental::current().allows(info) {
        return;
    }
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let context = display.app_launch_context();
    if let Some((koema_comp, widget)) = from {
        let (koema_comp, widget) = (koema_comp.clone(), widget.clone());
        // GLib tells the token GDK got for the app once it started; none for an app file
        // without StartupNotify=true, whose window then opens in place
        context.connect_launched(move |_, _, platform_data| {
            let dict = glib::VariantDict::new(Some(platform_data));
            let token = ["startup-notification-id", "activation-token"]
                .into_iter()
                .find_map(|key| dict.lookup::<String>(key).ok().flatten());
            if let Some(token) = token {
                koema_comp.set_launch_origin(&token, &widget);
            }
        });
    }
    let file = info.downcast_ref::<gio_unix::DesktopAppInfo>();
    match file.filter(|file| file.list_actions().iter().any(|a| a == "new-window")) {
        Some(file) => file.launch_action("new-window", Some(&context)),
        None => {
            if let Err(error) = info.launch(&[], Some(&context)) {
                let app = info.id().unwrap_or_default();
                eprintln!(
                    "{} {app}: {error}",
                    gettext("Koema Shell: não foi possível abrir")
                );
            }
        }
    }
}

fn upgrade(shared: &Weak<Shared>) -> Option<OpenApps> {
    shared.upgrade().map(|shared| OpenApps { shared })
}

impl OpenApps {
    fn click(&self, icon: &Icon<Handle>, button: &gtk::Widget) {
        let windows = self.shared.koema_comp.received.borrow().windows();
        match apps::click(&windows, icon) {
            Some(Click::Activate(window)) => window.activate(&self.shared.koema_comp.seat),
            Some(Click::Minimize(window)) => window.set_minimized(),
            Some(Click::Launch) => {
                if let Some(app) = &icon.app {
                    self.launch(app, Some(button));
                }
                return;
            }
            None => return,
        }
        self.shared.koema_comp.flush();
    }

    /// Does what the item `action` of `icon`'s menu offers.
    fn act(&self, action: Action, icon: &Icon<Handle>) {
        match (action, icon.app.as_deref()) {
            // shortcut: from the icon's menu the window opens in place; pass the button if
            // it should grow from the icon here too
            (Action::NewWindow, Some(app)) => self.launch(app, None),
            (Action::Pin | Action::Unpin, Some(app)) => self.set_pinned(app, action == Action::Pin),
            (Action::CloseAll, _) => {
                for window in &icon.windows {
                    window.close();
                }
                self.shared.koema_comp.flush();
            }
            _ => {}
        }
    }
}
