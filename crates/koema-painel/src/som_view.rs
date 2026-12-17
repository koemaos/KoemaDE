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
use gtk4::{self as gtk, glib, pango, prelude::*};
use koema_shell::volume::{App, Device, FALLBACK_ICON, pulse::Source};

use crate::layout::{self, Group, Line};
use crate::network_view::{note, wrapped};

/// How long what a slider asked is waited for before the server's word is taken again.
const WAIT: Duration = Duration::from_secs(1);

/// The most letters of a device's name that its list shows, the button and the rows: a longer one,
/// as a server writes the name of a card and its port, is cut with an ellipsis, with the whole of it
/// in the tooltip, and does not make the page, and the window, as wide as the name.
const DEVICE_NAME_CHARS: i32 = 34;

/// Makes `list` show each name cut at [`DEVICE_NAME_CHARS`] letters.
fn cut_long_names(list: &gtk::DropDown) {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            let label = gtk::Label::builder()
                .xalign(0.0)
                .use_markup(false)
                .ellipsize(pango::EllipsizeMode::End)
                .max_width_chars(DEVICE_NAME_CHARS)
                .build();
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let (Some(label), Some(name)) = (
            item.child().and_downcast::<gtk::Label>(),
            item.item().and_downcast::<gtk::StringObject>(),
        ) {
            label.set_label(&name.string());
            label.set_tooltip_text(Some(&name.string()));
        }
    });
    list.set_factory(Some(&factory));
}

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
        slider.set_width_request(200);
        slider.set_valign(gtk::Align::Center);
        let value = gtk::Label::builder().width_chars(5).xalign(1.0).build();
        value.add_css_class("slider-number");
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

/// Saída or Entrada: a section of its own, with the devices to choose from (when there are
/// two or more) and the volume of the chosen one.
struct Section {
    /// The title and the card.
    root: gtk::Box,
    /// What the line of the volume says of the device chosen.
    status: gtk::Label,
    /// The line that says there is no device at all.
    none: gtk::Box,
    /// The line of the devices, shown only with more than one.
    devices: gtk::Box,
    /// The list of the devices, at the end of their line.
    list: gtk::DropDown,
    /// The devices listed, each by the server's name and its description.
    listed: Rc<RefCell<Vec<(String, String)>>>,
    control: Rc<Control>,
    /// The line of the volume, shown while there is a device.
    volume: gtk::Box,
    /// The server's name of the default, which the control sets.
    target: Rc<RefCell<String>>,
    /// Set while the list is given what the server says, which it must not send back: a device
    /// plugged in must never change the default.
    showing: Rc<Cell<bool>>,
}

impl Section {
    fn new(
        source: &Source,
        // the section's icon, and the mute button's
        (icon, mute_icons): (&str, [&'static str; 2]),
        (title, none, devices_name, devices_about, volume_name): (&str, &str, &str, &str, &str),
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
        let (root, group) = layout::section(title);
        // nothing to choose from
        let line = layout::line(Some(icon), none, "");
        line.name.set_use_markup(false);
        group.append(&line.root);
        // the devices, in a list at the end of their line
        let devices = layout::line(Some(icon), devices_name, devices_about);
        let list = gtk::DropDown::from_strings(&[]);
        list.set_valign(gtk::Align::Center);
        cut_long_names(&list);
        list.update_property(&[gtk::accessible::Property::Label(devices_name)]);
        devices.end.append(&list);
        group.append(&devices.root);
        let showing = Rc::new(Cell::new(false));
        let listed: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
        list.connect_selected_notify({
            let (source, showing, listed) = (source.clone(), showing.clone(), listed.clone());
            move |list| {
                if showing.get() {
                    return;
                }
                if let Some((name, _)) = listed.borrow().get(list.selected() as usize) {
                    pick(&source, name);
                }
            }
        });
        // the volume of the one chosen: its name says which
        let volume = layout::line(Some(icon), volume_name, "");
        volume.description.set_use_markup(false);
        volume.description.set_ellipsize(pango::EllipsizeMode::End);
        volume.description.set_lines(1);
        volume.end.append(&control.row);
        group.append(&volume.root);
        Self {
            root,
            status: volume.description,
            none: line.root,
            devices: devices.root,
            list,
            listed,
            control,
            volume: volume.root,
            target,
            showing,
        }
    }

    fn show(&self, devices: &[Device]) {
        let now: Vec<(String, String)> = (devices.iter())
            .map(|device| (device.name.clone(), device.description.clone()))
            .collect();
        let default = devices.iter().position(|device| device.default);
        self.showing.set(true);
        if *self.listed.borrow() != now {
            let labels: Vec<&str> = devices.iter().map(|device| device.description.as_str()).collect();
            self.list.set_model(Some(&gtk::StringList::new(&labels)));
            self.listed.replace(now);
        }
        if let Some(at) = default {
            self.list.set_selected(at as u32);
        }
        self.showing.set(false);
        let default = default.map(|at| &devices[at]);
        self.devices.set_visible(devices.len() > 1);
        self.none.set_visible(devices.is_empty());
        self.volume.set_visible(default.is_some());
        self.status
            .set_label(default.map_or("", |device| &device.description));
        // with a list to choose from, the list already says which it is
        self.status.set_visible(default.is_some() && devices.len() < 2);
        if let Some(default) = default {
            self.target.replace(default.name.clone());
            self.control
                .show(&default.description, default.percent, default.muted, true);
        }
    }
}

/// A program's line: its icon and name, and its volume.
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
    /// The title and the card of Aplicativos, with the lines of the programs in it.
    apps: gtk::Box,
    apps_group: Group,
    /// The line that says no program plays sound.
    apps_none: gtk::Box,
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
        let (apps, apps_group) = layout::section(&gettext("Aplicativos"));
        let none = layout::line(
            Some("applications-multimedia-symbolic"),
            &gettext("Nenhum aplicativo tocando som"),
            "",
        );
        apps_group.append(&none.root);
        Self {
            source: source.clone(),
            missing: wrapped(),
            output: Section::new(
                source,
                ("audio-speakers-symbolic", SPEAKER),
                (
                    &gettext("Saída"),
                    &gettext("Nenhuma saída de som"),
                    &gettext("Aparelho de saída"),
                    &gettext("Onde o som toca."),
                    &gettext("Volume da saída"),
                ),
                Source::set_default_output,
                Source::set_output_percent,
                Source::set_output_mute,
            ),
            input: Section::new(
                source,
                ("audio-input-microphone-symbolic", MICROPHONE),
                (
                    &gettext("Entrada"),
                    &gettext("Nenhum microfone"),
                    &gettext("Aparelho de entrada"),
                    &gettext("De onde o som entra."),
                    &gettext("Volume da entrada"),
                ),
                Source::set_default_input,
                Source::set_input_percent,
                Source::set_input_mute,
            ),
            apps,
            apps_group,
            apps_none: none.root,
            rows: RefCell::default(),
        }
    }

    fn build(&self, column: &gtk::Box) {
        column.append(&self.missing);
        column.append(&self.output.root);
        column.append(&self.input.root);
        column.append(&self.apps);
    }

    fn refresh(&self) {
        let mixer = self.source.mixer();
        // the cards wait for the server's first answer; without a server, only the note
        let none = mixer.server != Some(true);
        let missing = (mixer.server == Some(false)).then(|| gettext("O servidor de som não está rodando"));
        note(&self.missing, missing.as_deref());
        for section in [&self.output.root, &self.input.root, &self.apps] {
            section.set_visible(!none);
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
                self.apps_group.remove(&row.root);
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
        let Line {
            root,
            icon,
            name,
            end,
            ..
        } = layout::line(Some(FALLBACK_ICON), "", "");
        name.set_use_markup(false);
        name.set_wrap(false);
        name.set_ellipsize(pango::EllipsizeMode::End);
        end.append(&control.row);
        // the programs' lines go before the one that says there are none, which is hidden then
        self.apps_group.append(&root);
        Row {
            index,
            root,
            icon: icon.expect("the line has an icon"),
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
            // asked of the theme, not left to a list of names: the theme in use answers with the
            // first of them it has, before another theme has the one asked for
            let theme = gtk::IconTheme::for_display(&self.icon.display());
            self.icon.set_icon_name(Some(koema_painel::first_known(
                // Breeze has no symbolic one
                &[app.icon.as_str(), FALLBACK_ICON, "audio-x-generic"],
                |name| theme.has_icon(name),
            )));
            self.icon_name.replace(app.icon.clone());
        }
        self.control
            .show(&app.name, app.percent, app.muted, app.adjustable);
    }
}
