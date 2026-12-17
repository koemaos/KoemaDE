//! The Ilha's weather on screen: one [`Service`] for the whole Shell (which asks the weather
//! service nothing until a city is chosen and something is looking), the Widget of each Ilha that
//! has one, and the Painel it opens. What is asked, and when, is [`koema_shell::weather`]'s; this
//! shows it, on the Widgets and on the Painéis that are open, each time it changes.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::{
    boottime,
    error_strip::Source,
    weather::{
        Endpoints,
        system::{Service, Settings, soup::Client},
        view,
    },
};

use crate::bar::panel::{self, Panels};

mod content;

/// What shows the weather on a Painel, until the Painel goes.
type Content = Rc<dyn Fn(&Service)>;

struct Inner {
    service: Service,
    /// The Widgets of the Ilhas.
    views: RefCell<Vec<glib::WeakRef<gtk::Button>>>,
    /// The Painéis open, and what shows the weather on each.
    contents: RefCell<Vec<(glib::WeakRef<gtk::Widget>, Content)>>,
    /// A test's moves of the clock.
    _skew: RefCell<Option<gio::FileMonitor>>,
    /// The watch on the network, which is made when the first Widget is.
    network: Cell<bool>,
}

/// The one weather of the Shell and what shows it.
#[derive(Clone)]
pub struct Weathers(Rc<Inner>);

/// The settings of the Shell, but for the two that a test gives: the address of a server of its
/// own on this machine (`http://127.0.0.1:<port>`; any other is not taken), which stands for both
/// hosts of the service (and is spoken to without a proxy), and a file
/// for the last forecast in place of the user's own. Without them, what a person has.
fn settings() -> Settings {
    let mut settings = Settings::for_shell();
    let given = std::env::var("KOEMA_WEATHER_SERVER").unwrap_or_default();
    if let Some(server) = koema_shell::weather::local_server(&given) {
        settings.endpoints = Endpoints {
            forecast: format!("{server}/v1/forecast"),
            search: format!("{server}/v1/search"),
        };
        settings.client = Rc::new(Client::new().with_proxy(None));
    }
    if let Some(file) = std::env::var_os("KOEMA_WEATHER_CACHE").filter(|file| !file.is_empty()) {
        settings.cache_file = Some(file.into());
    }
    settings
}

impl Weathers {
    /// Reads `weather.toml` and the kept forecast and watches the file. Nothing is asked of
    /// anyone until a Widget or a Painel looks and a city is chosen.
    pub fn start() -> Self {
        let inner = Rc::new_cyclic(|weak: &std::rc::Weak<Inner>| {
            let on_change = weak.clone();
            Inner {
                service: Service::start(settings(), move |_| {
                    if let Some(inner) = on_change.upgrade() {
                        Weathers(inner).changed();
                    }
                }),
                views: RefCell::default(),
                contents: RefCell::default(),
                _skew: RefCell::default(),
                network: Cell::new(false),
            }
        });
        let weathers = Weathers(inner);
        // a `weather.toml` that is not read is told from the start, with or without the Widget
        crate::errors::report(Source::Weather, weathers.0.service.config_errors().clone());
        // a test that moves the clock: what the forecast's age says is read again at once
        let weak = Rc::downgrade(&weathers.0);
        *weathers.0._skew.borrow_mut() = boottime::watch_skew(move || {
            if let Some(inner) = weak.upgrade() {
                inner.service.check();
            }
        });
        weathers
    }

    fn service(&self) -> &Service {
        &self.0.service
    }

    /// Makes `show` the one that shows the weather on the Painel `root`, until it goes.
    fn follows(&self, root: &gtk::Widget, show: impl Fn(&Service) + 'static) {
        let mut contents = self.0.contents.borrow_mut();
        contents.retain(|(root, _)| root.upgrade().is_some());
        contents.push((root.downgrade(), Rc::new(show)));
    }

    /// The weather changed: every Widget and every Painel is shown it, and a file that is not
    /// read is told on the faixa de erros.
    fn changed(&self) {
        let service = &self.0.service;
        let city = service.city();
        let shown = view::shown(
            &service.state(),
            service.units(),
            city.as_ref().map(|city| city.name.as_str()),
        );
        self.0.views.borrow_mut().retain(|button| {
            button
                .upgrade()
                .inspect(|button| view::show_weather(button, &shown))
                .is_some()
        });
        // a copy: what a Painel shows may ask the service for something
        let shown: Vec<_> = (self.0.contents.borrow().iter())
            .filter(|(root, _)| root.upgrade().is_some())
            .map(|(_, show)| show.clone())
            .collect();
        for show in shown {
            show(service);
        }
        crate::errors::report(Source::Weather, service.config_errors().clone());
    }

    /// The Ilha's weather: a click opens the Painel below it. It looks while it is on a bar.
    pub fn view(&self, panels: &Panels) -> gtk::Button {
        let service = &self.0.service;
        let city = service.city();
        let shown = view::shown(
            &service.state(),
            service.units(),
            city.as_ref().map(|city| city.name.as_str()),
        );
        let button = view::island_weather(&shown);
        // the network coming back is a reason to ask again at once, for a failure that was for
        // want of it; watched only once somebody has the weather on a bar
        if !self.0.network.replace(true) {
            let service = service.clone();
            gio::NetworkMonitor::default().connect_network_changed(move |_, available| {
                service.network_changed(available);
            });
        }
        let watch = service.watch();
        button.connect_destroy(move |_| {
            let _ = &watch;
        });
        self.0.views.borrow_mut().push(button.downgrade());
        let (weathers, panels) = (self.clone(), panels.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Clima");
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                content::content(&weathers, &panels)
            });
        });
        button
    }
}
