//! The Som page's view over the sound server, as [`koema_shell::volume::pulse::Source`] follows it:
//! Saída and Entrada (the devices to choose the default from, and the default's volume and mute) and
//! Aplicativos (a row for each program that plays sound). Without a sound server the page says so
//! and has no control. Nothing here asks an administrator's password: a control is either absent
//! (no server) or free.
//!
//! Everything from the server (a description, a program's name) is shown as plain text, already cut
//! by the model. A change the server tells does not come back as a change asked, and a slider being
//! moved is not pulled back by the server's older answers.

use std::{cell::Cell, cell::RefCell, rc::Rc, time::Duration};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, pango, prelude::*};
use koema_shell::volume::{App, Device, FALLBACK_ICON, pulse::Source};

use crate::network_view::{card, head, note, status_label, wrapped};

/// How long what a slider asked is waited for before the server's word is taken again.
const WAIT: Duration = Duration::from_secs(1);

/// A volume slider with its mute button and its percent: a device's or a program's.
struct Control {
    row: gtk::Box,
    mute: gtk::Button,
    icon: gtk::Image,
    slider: gtk::Scale,
    value: gtk::Label,
    /// Set while the slider is given what the server says, which its handler must not send.
    showing: Cell<bool>,
    /// What the server last said, in percent.
    shown: Cell<u32>,
    muted: Cell<bool>,
    /// What the slider asked and the server has not said yet: until then the server's older
    /// answers do not move the slider.
    asked: Cell<Option<u32>>,
    /// The mute button's icon, sounding and muted.
    icons: [&'static str; 2],
}

/// The mute button's icons of an output or a program.
const SPEAKER: [&str; 2] = ["audio-volume-high-symbolic", "audio-volume-muted-symbolic"];
/// The mute button's icons of a microphone.
const MICROPHONE: [&str; 2] = [
    "microphone-sensitivity-high-symbolic",
    "microphone-sensitivity-muted-symbolic",
];

impl Control {
    fn new(
        icons: [&'static str; 2],
        set_percent: impl Fn(u32) + 'static,
        set_muted: impl Fn(bool) + 'static,
    ) -> Rc<Self> {
        let icon = gtk::Image::from_icon_name(icons[0]);
        let mute = gtk::Button::builder().child(&icon).build();
        mute.add_css_class("flat");
        let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
        slider.set_draw_value(false);
        slider.set_width_request(160);
        slider.set_valign(gtk::Align::Center);
        let value = gtk::Label::builder().width_chars(5).xalign(1.0).build();
        value.add_css_class("card-description");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&mute);
        row.append(&slider);
        row.append(&value);
        let control = Rc::new(Self {
            row,
            mute,
            icon,
            slider,
            value,
            showing: Cell::new(false),
            shown: Cell::new(0),
            muted: Cell::new(false),
            asked: Cell::new(None),
            icons,
        });
        control.mute.connect_clicked(glib::clone!(
            #[weak]
            control,
            move |_| set_muted(!control.muted.get())
        ));
        control.slider.connect_value_changed(glib::clone!(
            #[weak]
            control,
            move |slider| {
                let asked = slider.value().round() as u32;
                if control.showing.get() || asked == control.shown.get().min(100) {
                    return;
                }
                control.asked.set(Some(asked));
                set_percent(asked);
                // a server that never says it: its word is taken again
                glib::timeout_add_local_once(
                    WAIT,
                    glib::clone!(
                        #[weak]
                        control,
                        move || {
                            control.asked.set(None);
                            control.move_to(control.shown.get());
                        }
                    ),
                );
            }
        ));
        control
    }

    fn move_to(&self, percent: u32) {
        self.showing.set(true);
        self.slider.set_value(f64::from(percent.min(100)));
        self.showing.set(false);
    }

    /// Shows `percent` and `muted` of what is called `name`; a stream whose volume cannot be
    /// changed (`!adjustable`) has the mute button alone.
    fn show(&self, name: &str, percent: u32, muted: bool, adjustable: bool) {
        self.shown.set(percent);
        self.muted.set(muted);
        if self.asked.get() == Some(percent) {
            self.asked.set(None);
        }
        if self.asked.get().is_none() {
            self.move_to(percent);
        }
        let text = format!("{percent}%");
        self.value.set_label(&text);
        self.value.set_visible(adjustable);
        self.slider.set_visible(adjustable);
        let label = gettext("Volume de {name}").replace("{name}", name);
        self.slider.update_property(&[
            gtk::accessible::Property::Label(&label),
            gtk::accessible::Property::ValueText(&text),
        ]);
        self.icon.set_icon_name(Some(self.icons[usize::from(muted)]));
        let label = match muted {
            true => gettext("Ativar o som de {name}"),
            false => gettext("Silenciar {name}"),
        }
        .replace("{name}", name);
        self.mute.set_tooltip_text(Some(&label));
        self.mute
            .update_property(&[gtk::accessible::Property::Label(&label)]);
    }
}

/// Saída or Entrada: the devices to choose from, and the volume of the chosen one.
struct Section {
    card: gtk::Box,
    status: gtk::Label,
    none: gtk::Label,
    choices: gtk::Box,
    /// The devices listed, by the server's name, with the button that chooses each.
    radios: RefCell<Vec<(String, gtk::CheckButton)>>,
    control: Rc<Control>,
    /// The server's name of the default, which the control sets.
    target: Rc<RefCell<String>>,
    source: Source,
    pick: fn(&Source, &str),
    /// Set while the buttons are given what the server says, which they must not send.
    showing: Rc<Cell<bool>>,
}

impl Section {
    fn new(
        source: &Source,
        // the card's, and the mute button's
        (icon, mute_icons): (&str, [&'static str; 2]),
        title: &str,
        none: &str,
        pick: fn(&Source, &str),
        set_percent: fn(&Source, &str, u32),
        set_mute: fn(&Source, &str, bool),
    ) -> Self {
        let target = Rc::new(RefCell::new(String::new()));
        let control = Control::new(
            mute_icons,
            {
                let (source, target) = (source.clone(), target.clone());
                move |percent| {
                    // not held across the call: the source tells the page of its change at once
                    let name = target.borrow().clone();
                    set_percent(&source, &name, percent);
                }
            },
            {
                let (source, target) = (source.clone(), target.clone());
                move |muted| {
                    let name = target.borrow().clone();
                    set_mute(&source, &name, muted);
                }
            },
        );
        // a device's slider takes the card's width; a program's shares it with the name
        control.slider.set_hexpand(true);
        let status = status_label();
        status.set_use_markup(false);
        let section = Self {
            card: card(),
            status,
            none: gtk::Label::builder().label(none).xalign(0.0).build(),
            choices: gtk::Box::new(gtk::Orientation::Vertical, 4),
            radios: RefCell::default(),
            control,
            target,
            source: source.clone(),
            pick,
            showing: Rc::new(Cell::new(false)),
        };
        section.card.append(&head(icon, title, &section.status, None));
        section.none.add_css_class("card-description");
        section.card.append(&section.none);
        section.card.append(&section.choices);
        section.card.append(&section.control.row);
        section
    }

    fn show(&self, devices: &[Device]) {
        let mut radios = self.radios.borrow_mut();
        if !radios
            .iter()
            .map(|(name, _)| name)
            .eq(devices.iter().map(|device| &device.name))
        {
            while let Some(child) = self.choices.first_child() {
                self.choices.remove(&child);
            }
            radios.clear();
            for device in devices {
                let radio = gtk::CheckButton::new();
                radio.set_child(Some(
                    &gtk::Label::builder()
                        .xalign(0.0)
                        .use_markup(false)
                        .ellipsize(pango::EllipsizeMode::End)
                        .label(&device.description)
                        .build(),
                ));
                radio.update_property(&[gtk::accessible::Property::Label(&device.description)]);
                if let Some((_, first)) = radios.first() {
                    radio.set_group(Some(first));
                }
                radio.connect_toggled(glib::clone!(
                    #[strong(rename_to = source)]
                    self.source,
                    #[strong(rename_to = showing)]
                    self.showing,
                    #[strong(rename_to = name)]
                    device.name,
                    #[strong(rename_to = pick)]
                    self.pick,
                    move |radio| {
                        if radio.is_active() && !showing.get() {
                            pick(&source, &name);
                        }
                    }
                ));
                self.choices.append(&radio);
                radios.push((device.name.clone(), radio));
            }
        }
        let default = devices.iter().find(|device| device.default);
        self.showing.set(true);
        if let Some(default) = default
            && let Some((_, radio)) = radios.iter().find(|(name, _)| *name == default.name)
        {
            radio.set_active(true);
        }
        self.showing.set(false);
        self.choices.set_visible(devices.len() > 1);
        self.none.set_visible(devices.is_empty());
        self.control.row.set_visible(default.is_some());
        self.status
            .set_label(default.map_or("", |device| &device.description));
        if let Some(default) = default {
            self.target.replace(default.name.clone());
            self.control
                .show(&default.description, default.percent, default.muted, true);
        }
    }
}

/// A program's row: its icon and name, and its volume.
struct Row {
    index: u32,
    root: gtk::Box,
    icon: gtk::Image,
    /// The icon name shown now, to ask the theme again only when it changes.
    icon_name: RefCell<String>,
    name: gtk::Label,
    control: Rc<Control>,
}

struct View {
    source: Source,
    missing: gtk::Label,
    output: Section,
    input: Section,
    apps: gtk::Box,
    apps_none: gtk::Label,
    apps_card: gtk::Box,
    rows: RefCell<Vec<Row>>,
}

/// Puts the page on `column`, following the sound server the Painel's environment names (libpulse's
/// own lookup).
pub fn attach(column: &gtk::Box) {
    let source = Source::start(None, |_| {});
    let view = Rc::new(View::new(&source));
    view.build(column);
    view.refresh();
    let weak = Rc::downgrade(&view);
    source.watch(move |_| {
        if let Some(view) = weak.upgrade() {
            view.refresh();
        }
    });
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

impl View {
    fn new(source: &Source) -> Self {
        Self {
            source: source.clone(),
            missing: wrapped(),
            output: Section::new(
                source,
                ("audio-speakers-symbolic", SPEAKER),
                &gettext("Saída"),
                &gettext("Nenhuma saída de som"),
                Source::set_default_output,
                Source::set_output_percent,
                Source::set_output_mute,
            ),
            input: Section::new(
                source,
                ("audio-input-microphone-symbolic", MICROPHONE),
                &gettext("Entrada"),
                &gettext("Nenhum microfone"),
                Source::set_default_input,
                Source::set_input_percent,
                Source::set_input_mute,
            ),
            apps: gtk::Box::new(gtk::Orientation::Vertical, 8),
            apps_none: gtk::Label::builder()
                .label(gettext("Nenhum aplicativo tocando som"))
                .xalign(0.0)
                .build(),
            apps_card: card(),
            rows: RefCell::default(),
        }
    }

    fn build(&self, column: &gtk::Box) {
        column.append(&self.missing);
        column.append(&self.output.card);
        column.append(&self.input.card);
        let status = status_label();
        self.apps_card.append(&head(
            "applications-multimedia-symbolic",
            &gettext("Aplicativos"),
            &status,
            None,
        ));
        status.set_visible(false);
        self.apps_none.add_css_class("card-description");
        self.apps_card.append(&self.apps_none);
        self.apps_card.append(&self.apps);
        column.append(&self.apps_card);
    }

    fn refresh(&self) {
        let mixer = self.source.mixer();
        // the cards wait for the server's first answer; without a server, only the note
        let none = mixer.server != Some(true);
        let missing = (mixer.server == Some(false)).then(|| gettext("O servidor de som não está rodando"));
        note(&self.missing, missing.as_deref());
        for card in [&self.output.card, &self.input.card, &self.apps_card] {
            card.set_visible(!none);
        }
        self.output.show(&mixer.outputs);
        self.input.show(&mixer.inputs);
        self.show_apps(&mixer.apps);
    }

    /// The programs: a row that came is added at the end, one that went is taken away, and the others
    /// are not touched, so that the keyboard stays where it is.
    fn show_apps(&self, apps: &[App]) {
        let mut rows = self.rows.borrow_mut();
        rows.retain(|row| {
            let stays = apps.iter().any(|app| app.index == row.index);
            if !stays {
                self.apps.remove(&row.root);
            }
            stays
        });
        for app in apps {
            if !rows.iter().any(|row| row.index == app.index) {
                rows.push(self.row(app.index));
            }
        }
        for row in rows.iter() {
            if let Some(app) = apps.iter().find(|app| app.index == row.index) {
                row.show(app);
            }
        }
        self.apps_none.set_visible(apps.is_empty());
    }

    fn row(&self, index: u32) -> Row {
        let source = self.source.clone();
        let control = Control::new(
            SPEAKER,
            {
                let source = source.clone();
                move |percent| source.set_app_percent(index, percent)
            },
            move |muted| source.set_app_mute(index, muted),
        );
        let icon = gtk::Image::new();
        icon.set_pixel_size(24);
        let name = gtk::Label::builder()
            .hexpand(true)
            .xalign(0.0)
            .use_markup(false)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        root.append(&icon);
        root.append(&name);
        root.append(&control.row);
        self.apps.append(&root);
        Row {
            index,
            root,
            icon,
            icon_name: RefCell::default(),
            name,
            control,
        }
    }
}

impl Row {
    fn show(&self, app: &App) {
        self.name.set_label(&app.name);
        if *self.icon_name.borrow() != app.icon {
            self.icon.set_from_gicon(&gio::ThemedIcon::from_names(&[
                app.icon.as_str(),
                FALLBACK_ICON,
                // Breeze has no symbolic one
                "audio-x-generic",
            ]));
            self.icon_name.replace(app.icon.clone());
        }
        self.control
            .show(&app.name, app.percent, app.muted, app.adjustable);
    }
}
