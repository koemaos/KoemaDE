//! The Painel of the weather Widget: the sky now, the next 24 hours, the credit the licence asks
//! for and the button that asks again; and, in place of them, the search for a city (the page it
//! opens on while no city is chosen). All of it is what [`koema_shell::weather`] says, drawn again
//! by [`View::show`] at each change and each half minute (the age of the forecast) until the Painel
//! closes; nothing here keeps a forecast.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_config::weather::City;
use koema_shell::weather::{
    self, city as cities,
    forecast::{Forecast, Hour},
    state::{State, age_text, retry_text},
    system::{Search, Service},
    units::{self, System},
};

use super::Weathers;
use crate::bar::panel::{self, Panels};

/// How wide the Painel is, with its padding.
const WIDTH: i32 = 392;

/// How long the person has to stop typing before the cities are searched for.
const SEARCH_DELAY: Duration = Duration::from_millis(400);

/// How often the Painel looks at the clock again, for how old the forecast is.
const TICK: Duration = Duration::from_secs(30);

/// A chance of rain under this is not worth a number on an hour.
const WORTH_SAYING: u8 = 10;

fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class(class);
    label.set_xalign(0.0);
    label
}

/// A label that wraps, for a sentence.
fn sentence(class: &str) -> gtk::Label {
    let label = label("", class);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_max_width_chars(1);
    label.set_hexpand(true);
    label
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    match on {
        true => widget.add_css_class(class),
        false => widget.remove_css_class(class),
    }
}

/// A button with an icon alone, with the name a screen reader reads and a tooltip.
fn icon_button(icon: &str, name: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("weather-icon-button");
    button.set_tooltip_text(Some(name));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}

/// A link to `uri`, which the system's browser opens, and which closes the Painel. It is the
/// licence's own credit, so the text is not translated.
fn link(text: &str, uri: &str, panels: &Panels) -> gtk::LinkButton {
    let link = gtk::LinkButton::with_label(uri, text);
    link.add_css_class("weather-link");
    link.set_halign(gtk::Align::Start);
    let panels = panels.clone();
    link.connect_activate_link(move |link| {
        if let Err(error) = gio::AppInfo::launch_default_for_uri(&link.uri(), None::<&gio::AppLaunchContext>)
        {
            eprintln!("koema-shell: weather: the link did not open: {error}");
        }
        panels.close();
        glib::Propagation::Stop
    });
    link
}

/// The seconds since 1970, for the hours of the city.
fn now_unix() -> i64 {
    glib::real_time() / 1_000_000
}

/// What the Painel is made of, and what it remembers.
struct View {
    service: Service,
    /// Weak: the closure that shows the weather on the Painel is kept by [`Weathers`] until the
    /// Painel goes, and must not keep it.
    root: glib::WeakRef<gtk::Box>,
    /// The two pages: one shows, and it is as high as it is.
    forecast_page: gtk::Box,
    search_page: gtk::Box,
    // the head
    head: gtk::Box,
    city: gtk::Label,
    region: gtk::Label,
    change: gtk::Button,
    refresh: gtk::Button,
    // the forecast page
    status: gtk::Box,
    status_icon: gtk::Image,
    status_text: gtk::Label,
    now: gtk::Box,
    now_icon: gtk::Image,
    temperature: gtk::Label,
    condition: gtk::Label,
    range: gtk::Label,
    details: gtk::Label,
    hours_title: gtk::Label,
    hours: gtk::ScrolledWindow,
    hours_row: gtk::Box,
    updated: gtk::Label,
    // the search page
    heading: gtk::Label,
    back: gtk::Button,
    entry: gtk::Entry,
    message: gtk::Label,
    results_scroll: gtk::ScrolledWindow,
    results: gtk::ListBox,
    // what it remembers
    found: RefCell<Vec<City>>,
    search: RefCell<Option<Search>>,
    typing: RefCell<Option<glib::JoinHandle<()>>>,
    /// The page was asked for: the search, until a city is chosen or the person goes back.
    searching: Cell<bool>,
    /// The hours as drawn, so that they are drawn again only when they changed (and the row
    /// keeps its place when it is scrolled).
    drawn_hours: RefCell<String>,
    /// What the Painel was last made as high as, so that it is made so again only when its
    /// content changed in a way that changes its height.
    layout: RefCell<String>,
    /// The wait before the button that asks again is on.
    reenable: RefCell<Option<glib::JoinHandle<()>>>,
}

/// The Painel of the weather.
pub fn content(weathers: &Weathers, panels: &Panels) -> gtk::Widget {
    let service = weathers.service();
    let (view, root) = View::new(service.clone(), panels);
    let view = Rc::new(view);
    view.connect();
    view.typed();
    // the keyboard starts on the first control of the page it opens on: the field of the search,
    // or the button that changes the city
    let on_map = Rc::downgrade(&view);
    root.connect_map(move |_| {
        if let Some(view) = on_map.upgrade() {
            match view.search_page.is_visible() {
                true => view.entry.grab_focus(),
                false => view.change.grab_focus(),
            };
        }
    });
    // looking: nothing is asked of anyone without somebody looking, and a Painel is somebody
    let watch = service.watch();
    // the Painel owns what shows it (`Weathers` holds it weakly), so both go together: a search
    // that was waiting for the typing to stop, or on its way, goes with the Painel that is closed
    let owned = view.clone();
    root.connect_destroy(move |_| {
        let _ = (&watch, &owned);
    });
    // when the weather changes
    weathers.follows(root.upcast_ref(), {
        let view = Rc::downgrade(&view);
        move |_| {
            if let Some(view) = view.upgrade() {
                view.show();
            }
        }
    });
    // a Painel that stays open says how old what it shows is
    let weak = Rc::downgrade(&view);
    glib::MainContext::ref_thread_default().spawn_local(async move {
        loop {
            glib::timeout_future(TICK).await;
            match weak.upgrade() {
                Some(view) if view.root.upgrade().is_some() => view.show(),
                _ => break,
            }
        }
    });
    view.show();
    root.upcast()
}

impl View {
    fn new(service: Service, panels: &Panels) -> (Self, gtk::Box) {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.add_css_class("weather-panel");
        root.set_size_request(WIDTH, -1);

        // the head: the city, and the two buttons
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let names = gtk::Box::new(gtk::Orientation::Vertical, 0);
        names.set_hexpand(true);
        names.set_valign(gtk::Align::Center);
        let city = label(&gettext("Clima"), "weather-city");
        city.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let region = label("", "weather-region");
        region.set_ellipsize(gtk::pango::EllipsizeMode::End);
        names.append(&city);
        names.append(&region);
        let change = icon_button("mark-location-symbolic", &gettext("Mudar de cidade"));
        let refresh = icon_button("view-refresh-symbolic", &gettext("Atualizar"));
        head.append(&names);
        head.append(&change);
        head.append(&refresh);
        root.append(&head);

        // the forecast page
        let forecast = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        status.add_css_class("weather-status");
        let status_icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        status_icon.set_valign(gtk::Align::Start);
        let status_text = sentence("weather-status-text");
        status.append(&status_icon);
        status.append(&status_text);
        forecast.append(&status);

        let now = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let big = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let now_icon = gtk::Image::new();
        now_icon.add_css_class("weather-now-icon");
        now_icon.set_pixel_size(48);
        now_icon.set_valign(gtk::Align::Center);
        let sky = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sky.set_hexpand(true);
        sky.set_valign(gtk::Align::Center);
        let temperature = label("", "weather-temperature");
        let condition = label("", "weather-condition");
        condition.set_ellipsize(gtk::pango::EllipsizeMode::End);
        sky.append(&temperature);
        sky.append(&condition);
        let range = label("", "weather-range");
        range.set_valign(gtk::Align::Center);
        range.set_xalign(1.0);
        big.append(&now_icon);
        big.append(&sky);
        big.append(&range);
        let details = sentence("weather-details");
        now.append(&big);
        now.append(&details);
        forecast.append(&now);

        let hours_title = label(&gettext("Próximas 24 horas"), "weather-section");
        let hours_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let hours = gtk::ScrolledWindow::builder()
            // a group, so that the name a screen reader says for the row is heard
            .accessible_role(gtk::AccessibleRole::Group)
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&hours_row)
            .build();
        hours.add_css_class("weather-hours");
        // the keyboard scrolls it (GTK binds only Ctrl and the Page keys to a scrolled window with
        // nothing to focus inside: the arrows go a third of a view each), and a screen reader
        // names it
        hours.set_focusable(true);
        let keys = gtk::EventControllerKey::new();
        let adjustment = hours.hadjustment();
        keys.connect_key_pressed(move |_, key, _, _| {
            let step = adjustment.page_size() / 3.0;
            let to = match key {
                gdk::Key::Right => adjustment.value() + step,
                gdk::Key::Left => adjustment.value() - step,
                _ => return glib::Propagation::Proceed,
            };
            let end = (adjustment.upper() - adjustment.page_size()).max(adjustment.lower());
            adjustment.set_value(to.clamp(adjustment.lower(), end));
            glib::Propagation::Stop
        });
        hours.add_controller(keys);
        hours.update_property(&[gtk::accessible::Property::Label(&hours_title.label())]);
        forecast.append(&hours_title);
        forecast.append(&hours);

        let updated = label("", "weather-updated");
        forecast.append(&updated);

        // the search page
        let search = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let back = icon_button("go-previous-symbolic", &gettext("Voltar"));
        let heading = label("", "weather-heading");
        heading.set_hexpand(true);
        top.append(&back);
        top.append(&heading);
        let entry = gtk::Entry::builder()
            .placeholder_text(gettext("Nome da cidade"))
            .primary_icon_name("edit-find-symbolic")
            .activates_default(false)
            .build();
        entry.add_css_class("weather-entry");
        entry.update_property(&[gtk::accessible::Property::Label(&gettext("Buscar cidade"))]);
        let message = sentence("weather-message");
        let results = gtk::ListBox::new();
        results.add_css_class("weather-results");
        results.set_selection_mode(gtk::SelectionMode::None);
        results.update_property(&[gtk::accessible::Property::Label(&gettext("Cidades encontradas"))]);
        let results_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .propagate_natural_height(true)
            .max_content_height(240)
            .child(&results)
            .focusable(false)
            .build();
        results_scroll.add_css_class("weather-results-scroll");
        let privacy = sentence("weather-note");
        privacy.set_label(&gettext(
            "O que você digita é enviado ao Open-Meteo para achar a cidade; a previsão leva só as \
             coordenadas da cidade escolhida.",
        ));
        search.append(&top);
        search.append(&entry);
        search.append(&message);
        search.append(&results_scroll);
        search.append(&privacy);
        search.append(&link(weather::SEARCH_CREDIT, weather::SEARCH_CREDIT_URL, panels));

        search.set_visible(false);
        root.append(&forecast);
        root.append(&search);

        // the credit the licence of the data asks for, on both pages
        let credit = gtk::Box::new(gtk::Orientation::Vertical, 0);
        credit.add_css_class("weather-credit");
        let licence = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        licence.append(&link(weather::CREDIT, weather::CREDIT_URL, panels));
        licence.append(&link(weather::LICENCE, weather::LICENCE_URL, panels));
        credit.append(&licence);
        credit.append(&label(
            &gettext("Valores arredondados e convertidos"),
            "weather-note",
        ));
        root.append(&credit);

        let view = Self {
            service,
            root: root.downgrade(),
            forecast_page: forecast,
            search_page: search,
            head,
            city,
            region,
            change,
            refresh,
            status,
            status_icon,
            status_text,
            now,
            now_icon,
            temperature,
            condition,
            range,
            details,
            hours_title,
            hours,
            hours_row,
            updated,
            heading,
            back,
            entry,
            message,
            results_scroll,
            results,
            found: RefCell::default(),
            search: RefCell::default(),
            typing: RefCell::default(),
            searching: Cell::new(false),
            drawn_hours: RefCell::default(),
            layout: RefCell::default(),
            reenable: RefCell::default(),
        };
        (view, root)
    }

    /// Makes what the person does do what it says.
    fn connect(self: &Rc<Self>) {
        let weak = |view: &Rc<Self>| Rc::downgrade(view);
        let on = |view: &Rc<Self>, then: fn(&Rc<Self>)| {
            let weak = weak(view);
            move || {
                if let Some(view) = weak.upgrade() {
                    then(&view);
                }
            }
        };
        let open_search = on(self, Self::go_search);
        self.change.connect_clicked(move |_| open_search());
        let back = on(self, |view| {
            view.searching.set(false);
            view.show();
        });
        self.back.connect_clicked(move |_| back());
        let refresh = on(self, |view| {
            view.service.refresh();
            view.show();
        });
        self.refresh.connect_clicked(move |_| refresh());
        let typed = on(self, Self::typed);
        self.entry.connect_changed(move |_| typed());
        // Enter takes the first of the cities
        let first = on(self, |view| view.choose(0));
        self.entry.connect_activate(move |_| first());
        // and the arrow down goes to the list
        let keys = gtk::EventControllerKey::new();
        let on_keys = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let list = on_keys.upgrade().and_then(|view| view.results.row_at_index(0));
            match (key, list) {
                (gdk::Key::Down, Some(row)) => {
                    row.grab_focus();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.entry.add_controller(keys);
        let on_row = Rc::downgrade(self);
        self.results.connect_row_activated(move |_, row| {
            if let Some(view) = on_row.upgrade() {
                view.choose(row.index() as usize);
            }
        });
    }

    /// The search for a city, on its page, empty and with the keyboard in the field.
    fn go_search(self: &Rc<Self>) {
        self.searching.set(true);
        self.entry.set_text("");
        self.typed();
        self.show();
        self.entry.grab_focus();
    }

    /// Lets go of the search that is going on and of the one that waits for the typing to stop.
    fn stop_asking(&self) {
        self.search.borrow_mut().take();
        if let Some(typing) = self.typing.borrow_mut().take() {
            typing.abort();
        }
    }

    /// The text of the search changed: what was being asked is forgotten, and the cities are
    /// asked for when the typing stops.
    fn typed(self: &Rc<Self>) {
        self.stop_asking();
        self.found.borrow_mut().clear();
        while let Some(row) = self.results.first_child() {
            self.results.remove(&row);
        }
        let text = self.entry.text().trim().to_owned();
        if text.chars().count() < cities::MIN_CHARS {
            self.say(&gettext("Digite ao menos duas letras."));
            return;
        }
        self.say("");
        let weak = Rc::downgrade(self);
        let typing = glib::MainContext::ref_thread_default().spawn_local(async move {
            glib::timeout_future(SEARCH_DELAY).await;
            if let Some(view) = weak.upgrade() {
                view.ask(&text);
            }
        });
        *self.typing.borrow_mut() = Some(typing);
    }

    fn ask(self: &Rc<Self>, text: &str) {
        self.say(&gettext("Buscando…"));
        let weak = Rc::downgrade(self);
        let search = self.service.search(text, move |result| {
            if let Some(view) = weak.upgrade() {
                match result {
                    Ok(list) if list.is_empty() => view.say(&gettext("Nenhuma cidade encontrada.")),
                    Ok(list) => view.list(list),
                    Err(problem) => view.say(&problem.text()),
                }
            }
        });
        *self.search.borrow_mut() = Some(search);
    }

    /// The line above the list: what is going on, or nothing.
    fn say(&self, text: &str) {
        self.message.set_label(text);
        self.message.set_visible(!text.is_empty());
        self.results_scroll.set_visible(!self.found.borrow().is_empty());
        self.fit();
    }

    /// Shows the cities found, the first of them under the field.
    fn list(&self, found: Vec<City>) {
        for (index, city) in found.iter().enumerate() {
            let row = gtk::ListBoxRow::new();
            // Enter in the field takes the first one, which the list shows
            set_class(&row, "first", index == 0);
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.add_css_class("weather-result");
            let name = label(&city.name, "weather-result-name");
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            content.append(&name);
            if let Some(place) = place_text(city) {
                let place = label(&place, "weather-result-place");
                place.set_ellipsize(gtk::pango::EllipsizeMode::End);
                content.append(&place);
            }
            row.set_child(Some(&content));
            row.update_property(&[gtk::accessible::Property::Label(&city.label())]);
            self.results.append(&row);
        }
        *self.found.borrow_mut() = found;
        self.say("");
    }

    /// The person chose the city at `index` of the list.
    fn choose(self: &Rc<Self>, index: usize) {
        let Some(city) = self.found.borrow().get(index).cloned() else {
            return;
        };
        match self.service.choose_city(&city) {
            Ok(()) => {
                self.searching.set(false);
                self.entry.set_text("");
                self.show();
            }
            Err(error) => {
                let text = gettext("Não foi possível guardar a cidade: {why}");
                self.say(&text.replace("{why}", &error.to_string()));
            }
        }
    }

    /// Makes the Painel as high as its content is now, when that changed.
    fn fit(&self) {
        let shape = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            self.search_page.is_visible(),
            self.status.is_visible(),
            self.now.is_visible(),
            self.hours.is_visible(),
            self.message.is_visible(),
            self.results_scroll.is_visible(),
            self.found.borrow().len()
        );
        if self.layout.replace(shape.clone()) != shape
            && let Some(root) = self.root.upgrade()
        {
            panel::fit(&root);
        }
    }

    /// Draws everything again from what the service says.
    fn show(self: &Rc<Self>) {
        let state = self.service.state();
        let system = self.service.units();
        let now = now_unix();
        let city = self.service.city();

        // the page: the search while it is asked for, and always while there is no city
        let searching = self.searching.get() || matches!(state, State::NoCity);
        let was_searching = self.search_page.is_visible();
        self.forecast_page.set_visible(!searching);
        self.search_page.set_visible(searching);
        self.change.set_visible(!searching);
        self.refresh.set_visible(!searching);
        self.back.set_visible(searching && city.is_some());
        self.heading.set_label(&match &city {
            Some(_) => gettext("Mudar de cidade"),
            None => gettext("Escolha uma cidade para ver o clima"),
        });
        let name = city
            .as_ref()
            .map_or_else(|| gettext("Clima"), |city| city.name.clone());
        self.city.set_label(&name);
        // the whole name, for the one that is cut with an ellipsis
        self.city.set_tooltip_text(Some(&name));
        let place = city.as_ref().and_then(place_text);
        self.region.set_label(place.as_deref().unwrap_or_default());
        self.region.set_visible(place.is_some() && !searching);
        self.head.set_visible(!searching);
        if searching && !was_searching {
            self.entry.grab_focus();
        }

        self.show_status(&state);
        match state.forecast() {
            Some(forecast) => self.show_forecast(forecast, &state, system, now),
            None => {
                self.now.set_visible(false);
                self.hours_title.set_visible(false);
                self.hours.set_visible(false);
                self.updated.set_visible(false);
            }
        }
        self.show_refresh();
        self.fit();
    }

    /// The line that says why there is no forecast or why it is not new.
    fn show_status(&self, state: &State) {
        let (icon, text) = match state {
            State::Loading => ("view-refresh-symbolic", Some(gettext("Buscando o clima…"))),
            State::Failed { problem, retry_in } => (
                "dialog-warning-symbolic",
                Some(match retry_in {
                    Some(wait) => format!("{}. {}", problem.text(), retry_text(*wait)),
                    None => problem.text(),
                }),
            ),
            State::Old {
                problem: Some(problem),
                ..
            } => ("dialog-warning-symbolic", Some(problem.text())),
            _ => ("dialog-warning-symbolic", None),
        };
        self.status_icon.set_icon_name(Some(icon));
        self.status_text.set_label(text.as_deref().unwrap_or_default());
        self.status.set_visible(text.is_some());
    }

    fn show_forecast(&self, forecast: &Forecast, state: &State, system: System, now: i64) {
        let degrees = |celsius: f64| units::temperature_text(celsius, system);
        self.now.set_visible(true);
        self.now_icon.set_icon_name(Some(forecast.now.icon()));
        self.now_icon
            .update_property(&[gtk::accessible::Property::Label(&forecast.now.condition().text())]);
        self.temperature.set_label(&format!(
            "{}{}",
            units::degrees(forecast.now.temperature, system),
            units::temperature_unit(system)
        ));
        self.condition.set_label(&forecast.now.condition().text());
        // today's highest and lowest, one over the other
        let today = forecast.upcoming(now).first();
        let range = [
            today
                .and_then(|day| day.max)
                .map(|max| gettext("Máx. {t}").replace("{t}", &degrees(max))),
            today
                .and_then(|day| day.min)
                .map(|min| gettext("Mín. {t}").replace("{t}", &degrees(min))),
        ];
        let range: Vec<String> = range.into_iter().flatten().collect();
        self.range.set_label(&range.join("\n"));
        self.range.set_visible(!range.is_empty());
        let now_of = &forecast.now;
        let details: Vec<String> = [
            now_of
                .feels_like
                .map(|t| gettext("Sensação {t}").replace("{t}", &degrees(t))),
            now_of
                .humidity
                .map(|p| gettext("Umidade {p}").replace("{p}", &units::percent_text(p))),
            now_of
                .wind
                .map(|w| gettext("Vento {w}").replace("{w}", &units::speed_text(w, system))),
        ]
        .into_iter()
        .flatten()
        .collect();
        self.details.set_label(&details.join(" · "));
        self.details.set_visible(!details.is_empty());

        self.show_hours(forecast, system, now);

        let updated = match (self.service.asking(), state.age()) {
            (true, _) => gettext("Atualizando…"),
            (false, Some(age)) => gettext("Atualizado {age}").replace("{age}", &age_text(age)),
            (false, None) => String::new(),
        };
        self.updated.set_label(&updated);
        self.updated.set_visible(!updated.is_empty());
    }

    /// The next hours in a row that scrolls; drawn again only when what they say changed.
    fn show_hours(&self, forecast: &Forecast, system: System, now: i64) {
        let hours = forecast.upcoming_hours(now);
        self.hours_title.set_visible(!hours.is_empty());
        self.hours.set_visible(!hours.is_empty());
        let columns: Vec<[String; 4]> = hours
            .iter()
            .map(|hour| hour_texts(forecast, hour, system, now))
            .collect();
        let drawn = format!(
            "{columns:?}{:?}",
            hours.iter().map(Hour::icon).collect::<Vec<_>>()
        );
        if self.drawn_hours.replace(drawn.clone()) == drawn {
            return;
        }
        while let Some(column) = self.hours_row.first_child() {
            self.hours_row.remove(&column);
        }
        for (index, (hour, texts)) in hours.iter().zip(columns).enumerate() {
            self.hours_row.append(&hour_column(hour, texts, index == 0));
        }
    }

    /// The button that asks again: on when the service allows it, and, when it is not yet, on
    /// again as soon as it is.
    fn show_refresh(self: &Rc<Self>) {
        if let Some(wait) = self.reenable.borrow_mut().take() {
            wait.abort();
        }
        let wait = self.service.refresh_in();
        self.refresh.set_sensitive(wait == Some(Duration::ZERO));
        let tooltip = match wait {
            Some(Duration::ZERO) => gettext("Atualizar agora"),
            Some(wait) => gettext("Dá para atualizar de novo em {n} s")
                .replace("{n}", &(wait.as_secs() + 1).to_string()),
            None if self.service.asking() => gettext("Atualizando…"),
            None => gettext("Atualizar"),
        };
        self.refresh.set_tooltip_text(Some(&tooltip));
        if let Some(wait) = wait.filter(|wait| !wait.is_zero()) {
            let weak = Rc::downgrade(self);
            let handle = glib::MainContext::ref_thread_default().spawn_local(async move {
                glib::timeout_future(wait + Duration::from_millis(50)).await;
                if let Some(view) = weak.upgrade() {
                    view.show();
                }
            });
            *self.reenable.borrow_mut() = Some(handle);
        }
    }
}

/// "Distrito de Lisboa, Portugal": where a city is, under its name; none when the service did
/// not say.
fn place_text(city: &City) -> Option<String> {
    let parts: Vec<&str> = city
        .region
        .as_deref()
        .filter(|region| *region != city.name)
        .into_iter()
        .chain(city.country.as_deref())
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// What an hour says: its time, its temperature, its chance of rain (when it is worth saying),
/// and the condition for a screen reader.
fn hour_texts(forecast: &Forecast, hour: &Hour, system: System, now: i64) -> [String; 4] {
    [
        forecast.hour_label(hour, now),
        hour.temperature.map_or_else(
            || "--°".to_owned(),
            |celsius| units::temperature_text(celsius, system),
        ),
        hour.rain_chance
            .filter(|chance| *chance >= WORTH_SAYING)
            .map(units::percent_text)
            .unwrap_or_default(),
        hour.condition().text(),
    ]
}

/// One hour of the row: the time over the sky over the temperature over the chance of rain.
fn hour_column(hour: &Hour, texts: [String; 4], first: bool) -> gtk::Box {
    let [time, temperature, rain, condition] = texts;
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.add_css_class("weather-hour");
    set_class(&column, "now", first);
    let time = gtk::Label::new(Some(&time));
    time.add_css_class("weather-hour-time");
    let icon = gtk::Image::from_icon_name(hour.icon());
    icon.add_css_class("weather-hour-icon");
    icon.set_pixel_size(24);
    icon.set_tooltip_text(Some(&condition));
    icon.update_property(&[gtk::accessible::Property::Label(&condition)]);
    let temperature = gtk::Label::new(Some(&temperature));
    temperature.add_css_class("weather-hour-temperature");
    // empty for a dry hour, so that every column is as high as the next
    let chance = gtk::Label::new(Some(&rain));
    chance.add_css_class("weather-hour-rain");
    if !rain.is_empty() {
        chance.update_property(&[gtk::accessible::Property::Label(
            &gettext("Chance de chuva {p}").replace("{p}", &rain),
        )]);
    }
    chance.set_width_chars(4);
    for part in [
        time.upcast_ref::<gtk::Widget>(),
        icon.upcast_ref(),
        temperature.upcast_ref(),
        chance.upcast_ref(),
    ] {
        column.append(part);
    }
    column
}
