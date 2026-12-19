//! The Painel do volume, which the Ilha's volume Widget opens: the output and the input in use,
//! each with the choice of the others, and a volume for each program that plays. All of it is
//! the sound server's, as [`koema_shell::volume::pulse::Source::mixer`] has it, and follows it
//! until the Painel closes.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, pango, prelude::*};
use koema_config::movement;
use koema_shell::volume::{self, App, Device, Mixer, Output, pulse::Source};

use super::Volumes;
use crate::bar::panel::{self, Panels};

/// How wide the Painel is, with its padding.
const WIDTH: i32 = 360;
/// How high the list of programs gets before it scrolls: the Painel must fit a small monitor, with
/// the text at 1,5 too. The Tema's 4 px above the list are not in it: 244 less those.
const MAX_APPS_HEIGHT: i32 = 240;
/// How far one turn of the wheel scrolls the list of programs, in px.
const SCROLL_STEP: f64 = 48.0;
/// The most letters of a name before it is cut with an ellipsis, so that a long one never widens
/// the Painel.
const NAME_WIDTH: i32 = 34;
/// How long a volume the server has not confirmed yet keeps its older answers from moving the
/// slider.
const WAIT: Duration = Duration::from_secs(1);

impl Volumes {
    /// The Painel's content, made anew each time it opens, which follows the server until it goes.
    pub fn panel(&self, panels: &Panels) -> gtk::Widget {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("volume-panel");
        root.set_size_request(WIDTH, -1);

        let output = Section::new(&self.source, false);
        let input = Section::new(&self.source, true);
        let apps = Apps::new(&self.source);
        // the parts scroll as a whole when the Painel is taller than its monitor has room for
        // even with the list of programs given up (both lists of devices open, many devices)
        let parts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        parts.append(&output.root);
        parts.append(&rule());
        parts.append(&input.root);
        parts.append(&rule());
        parts.append(&apps.root);
        root.append(
            &gtk::ScrolledWindow::builder()
                .child(&parts)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .kinetic_scrolling(false)
                .focusable(false)
                .build(),
        );
        // out of what scrolls: the way to the page of the sound settings is always there
        root.append(&rule());
        root.append(&footer(panels));

        let weak = root.downgrade();
        let show = move |mixer: &Mixer| {
            let Some(root) = weak.upgrade() else { return };
            let changed = [
                output.show(mixer.output(), &mixer.outputs),
                input.show(mixer.input(), &mixer.inputs),
                apps.show(&mixer.apps),
            ];
            // the Painel's size is its content's: asked again when a row came or went
            if changed.contains(&true) {
                panel::fit(&root);
            }
        };
        show(&self.source.mixer());
        let mut views = self.contents.borrow_mut();
        views.retain(|(root, _)| root.upgrade().is_some());
        views.push((root.downgrade(), Rc::new(show)));
        drop(views);
        root.upcast()
    }
}

/// Gives the keyboard to the first thing in `head` once it is made anew, when it had it before.
fn defer_focus(head: &gtk::Box, focused: bool) {
    if !focused {
        return;
    }
    let head = head.downgrade();
    glib::idle_add_local_once(move || {
        if let Some(first) = head.upgrade().and_then(|head| head.first_child()) {
            first.grab_focus();
        }
    });
}

/// The thin line between the three parts.
fn rule() -> gtk::Separator {
    let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
    rule.add_css_class("volume-rule");
    rule
}

/// The title of a part, small and quiet.
fn title(text: &str) -> gtk::Label {
    let title = gtk::Label::builder().label(text).xalign(0.0).build();
    title.add_css_class("volume-title");
    title
}

/// A row of an icon in its column and a name: the name starts where the sliders below do, which
/// is the mute button's 32 px and the 8 px after it.
fn line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}

/// A line of text that is cut with an ellipsis instead of widening the Painel.
fn name(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(NAME_WIDTH)
        .build()
}

/// A device's name in a row: with `detail`, what tells it from the devices of the same name, in
/// quiet text in a line of its own under it.
fn device_name(description: &str, detail: Option<&str>) -> gtk::Widget {
    let Some(detail) = detail else {
        return name(description).upcast();
    };
    let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
    lines.set_hexpand(true);
    lines.set_valign(gtk::Align::Center);
    let detail = name(detail);
    // cut in the middle: what tells two names apart is often at their end
    detail.set_ellipsize(pango::EllipsizeMode::Middle);
    detail.add_css_class("volume-detail");
    lines.append(&name(description));
    lines.append(&detail);
    lines.upcast()
}

/// What a screen reader says of a device: its name, and what tells it from its twins.
fn said(description: &str, detail: Option<&str>) -> String {
    match detail {
        Some(detail) => format!("{description}, {detail}"),
        None => description.to_owned(),
    }
}

/// The words that say a part has nothing to show, in place of its controls, in the same columns.
fn nothing(text: &str) -> gtk::Box {
    let icon = gtk::Image::from_icon_name("action-unavailable-symbolic");
    icon_column(&icon);
    let row = line();
    row.add_css_class("volume-none");
    row.append(&icon);
    row.append(&name(text));
    row
}

/// The icon in a column of its own, which the mute button below it shares: the icons stand in
/// one line.
fn icon_column(image: &gtk::Image) {
    image.set_size_request(32, -1);
    image.add_css_class("volume-icon");
}

/// The button that opens the page of the Painel de Configurações for the sound, and the Painel
/// goes: what is there to change is changed there.
fn footer(panels: &Panels) -> gtk::Button {
    let icon = gtk::Image::from_icon_name("preferences-system-symbolic");
    icon_column(&icon);
    let line = line();
    line.append(&icon);
    let text = gettext("Configurações de som");
    line.append(&name(&text));
    let button = gtk::Button::builder().child(&line).build();
    button.update_property(&[gtk::accessible::Property::Label(&text)]);
    button.add_css_class("flat");
    button.add_css_class("volume-footer");
    let panels = panels.clone();
    button.connect_clicked(move |_| {
        let command = format!("koema-painel --pagina {}", koema_shell::volume::PAGE);
        let launched = koema_shell::accounts::parental::launch_command(&command);
        if let Err(error) = launched {
            eprintln!("{} {error}", gettext("Koema Shell: volume:"));
        }
        panels.close();
    });
    button
}

/// The button that mutes, the slider and the volume in percent: a device's or a program's.
struct Control {
    row: gtk::Box,
    mute: gtk::Button,
    icon: gtk::Image,
    slider: gtk::Scale,
    value: gtk::Label,
    /// A microphone's, which has its own icons.
    input: bool,
    /// Set while the slider is given what the server says, which its handler must not send.
    showing: Cell<bool>,
    /// What the server last said, in percent.
    shown: Cell<u32>,
    muted: Cell<bool>,
    /// What the slider asked and the server has not said yet: until then the server's older
    /// answers do not move the slider.
    asked: Cell<Option<u32>>,
}

impl Control {
    fn new(input: bool, set_percent: impl Fn(u32) + 'static, set_muted: impl Fn(bool) + 'static) -> Rc<Self> {
        let icon = gtk::Image::new();
        let mute = gtk::Button::builder().child(&icon).build();
        mute.add_css_class("flat");
        mute.add_css_class("volume-mute");
        // 0 to 100 as the Ilha's wheel, the Ajustes rápidos and the arrow keys: 5% a step
        let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 5.0);
        slider.set_draw_value(false);
        slider.set_round_digits(0);
        slider.adjustment().set_page_increment(5.0);
        slider.set_hexpand(true);
        slider.set_valign(gtk::Align::Center);
        slider.add_css_class("volume-slider");
        // the percent has the room of its widest, so the slider never moves with it
        let value = gtk::Label::builder().width_chars(4).xalign(1.0).build();
        value.add_css_class("volume-value");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("volume-control");
        row.append(&mute);
        row.append(&slider);
        row.append(&value);
        let control = Rc::new(Self {
            row,
            mute,
            icon,
            slider,
            value,
            input,
            showing: Cell::new(false),
            shown: Cell::new(0),
            muted: Cell::new(false),
            asked: Cell::new(None),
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
                let output = Output {
                    percent: control.shown.get(),
                    muted: control.muted.get(),
                };
                let Some(asked) =
                    volume::slid(Some(&output), slider.value()).filter(|_| !control.showing.get())
                else {
                    return;
                };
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

    /// Shows `percent` and `muted` of what is called `who`; a stream whose volume cannot be
    /// changed (`!adjustable`) has the mute button alone.
    fn show(&self, who: &str, percent: u32, muted: bool, adjustable: bool) {
        self.shown.set(percent);
        self.muted.set(muted);
        if self.asked.get() == Some(percent) {
            self.asked.set(None);
        }
        if self.asked.get().is_none() {
            self.move_to(percent);
        }
        let text = volume::percent_text(percent);
        self.value.set_label(&text);
        self.value.set_visible(adjustable);
        self.slider.set_visible(adjustable);
        let label = gettext("Volume de {name}").replace("{name}", who);
        self.slider.update_property(&[
            gtk::accessible::Property::Label(&label),
            gtk::accessible::Property::ValueText(&text),
        ]);
        self.icon
            .set_icon_name(Some(volume::level_icon(percent, muted, self.input)));
        let label = match muted {
            true => gettext("Ativar o som de {name}"),
            false => gettext("Silenciar {name}"),
        }
        .replace("{name}", who);
        self.mute.set_tooltip_text(Some(&label));
        self.mute
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        match muted {
            true => self.row.add_css_class("muted"),
            false => self.row.remove_css_class("muted"),
        }
    }
}

/// The output's part or the input's: the one in use, the choice of the others, its volume.
struct Section {
    root: gtk::Box,
    /// The device in use and the list of the others, made anew when the devices change.
    head: gtk::Box,
    none: gtk::Box,
    control: Rc<Control>,
    /// The server's name of the device in use, which the control's setters act on.
    target: Rc<RefCell<String>>,
    /// The devices the head was made for, with which is in use and what tells it from a twin.
    made: RefCell<Vec<(String, bool, Option<String>)>>,
    /// The list of the devices in the head, when it is one that folds.
    list: RefCell<Option<gtk::Revealer>>,
    source: Source,
    input: bool,
}

impl Section {
    fn new(source: &Source, input: bool) -> Rc<Self> {
        let target = Rc::new(RefCell::new(String::new()));
        let control = Control::new(
            input,
            {
                let (source, target) = (source.clone(), target.clone());
                move |percent| {
                    // not held across the call: the source tells the Painel of its change at once
                    let name = target.borrow().clone();
                    match input {
                        true => source.set_input_percent(&name, percent),
                        false => source.set_output_percent(&name, percent),
                    }
                }
            },
            {
                let (source, target) = (source.clone(), target.clone());
                move |muted| {
                    let name = target.borrow().clone();
                    match input {
                        true => source.set_input_mute(&name, muted),
                        false => source.set_output_mute(&name, muted),
                    }
                }
            },
        );
        let (none, head) = (
            nothing(&match input {
                true => gettext("Nenhum microfone"),
                false => gettext("Nenhuma saída de som"),
            }),
            gtk::Box::new(gtk::Orientation::Vertical, 0),
        );
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.add_css_class("volume-section");
        root.append(&title(&match input {
            true => gettext("Entrada"),
            false => gettext("Saída"),
        }));
        root.append(&none);
        root.append(&head);
        root.append(&control.row);
        Rc::new(Self {
            root,
            head,
            none,
            control,
            target,
            made: RefCell::default(),
            list: RefCell::default(),
            source: source.clone(),
            input,
        })
    }

    /// Shows `current` among `devices`; whether the Painel's size changed.
    fn show(self: &Rc<Self>, current: Option<&Device>, devices: &[Device]) -> bool {
        let details = volume::told_apart(devices);
        let key: Vec<(String, bool, Option<String>)> = (devices.iter().zip(&details))
            .map(|(device, detail)| (device.name.clone(), device.default, detail.clone()))
            .collect();
        let remade = *self.made.borrow() != key;
        if remade {
            // the same devices with another in use, the list open: a choice was made, and the
            // list folds instead of going
            let same = (self.made.borrow().iter())
                .map(|(name, ..)| name)
                .eq(key.iter().map(|(name, ..)| name));
            let open = (self.list.borrow().as_ref()).is_some_and(|list| list.reveals_child());
            self.make_head(current, devices, &details, same && open);
            self.made.replace(key);
        }
        self.none.set_visible(devices.is_empty());
        self.control.row.set_visible(current.is_some());
        if let Some(device) = current {
            self.target.replace(device.name.clone());
            self.control
                .show(&device.description, device.percent, device.muted, true);
        }
        remade
    }

    /// The device in use, and, when there are others, the button that opens the list of all;
    /// `fold` for the list to be made open and fold at once, as it does after a choice.
    fn make_head(
        self: &Rc<Self>,
        current: Option<&Device>,
        devices: &[Device],
        details: &[Option<String>],
        fold: bool,
    ) {
        // the keyboard stays where it was: on the button that opens the list
        let focused = self.head.focus_child().is_some();
        while let Some(child) = self.head.first_child() {
            self.head.remove(&child);
        }
        self.list.replace(None);
        defer_focus(&self.head, focused);
        let icon_of = |device: &Device| {
            let icon = gtk::Image::from_icon_name(volume::device_icon(device, self.input));
            icon_column(&icon);
            icon
        };
        // a list of one is the device, not a choice
        let Some(current) = current.filter(|_| devices.len() > 1) else {
            if let Some(device) = current {
                let line = line();
                line.add_css_class("volume-current");
                line.append(&icon_of(device));
                line.append(&name(&device.description));
                self.head.append(&line);
            } else if !devices.is_empty() {
                // devices and none in use: the list, which is the way to choose
                self.head.append(&self.choices(devices, details, true));
            }
            return;
        };
        let line = line();
        line.append(&icon_of(current));
        let detail = devices
            .iter()
            .position(|device| device.name == current.name)
            .and_then(|place| details[place].as_deref());
        line.append(&device_name(&current.description, detail));
        let chevron = gtk::Image::from_icon_name("pan-down-symbolic");
        chevron.add_css_class("volume-chevron");
        line.append(&chevron);
        let button = gtk::Button::builder().child(&line).build();
        button.add_css_class("flat");
        button.add_css_class("volume-device");
        if detail.is_some() {
            button.add_css_class("volume-twin");
        }
        let tooltip = match self.input {
            true => gettext("Trocar o microfone"),
            false => gettext("Trocar a saída de som"),
        };
        button.set_tooltip_text(Some(&tooltip));
        button.update_property(&[gtk::accessible::Property::Label(&format!(
            "{tooltip}: {}",
            said(&current.description, detail)
        ))]);
        button.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
        // the list slides open and shut over the Regra de movimento's usual time (and is simply
        // there or not with "Menos movimento", which GTK keeps its transitions for)
        let list = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(movement::NORMAL.as_millis() as u32)
            .child(&self.choices(devices, details, true))
            .reveal_child(fold)
            .visible(fold)
            .build();
        // out of the screen, and of the accessibility tree, once it is shut
        list.connect_child_revealed_notify(|list| {
            if !list.reveals_child() {
                list.set_visible(false);
            }
        });
        let shown = list.clone();
        button.connect_clicked(move |button| {
            let open = !shown.reveals_child();
            // on the screen before it is asked to open, to open from nothing
            if open {
                shown.set_visible(true);
            }
            shown.set_reveal_child(open);
            follow(&shown);
            chevron.set_icon_name(Some(if open {
                "pan-up-symbolic"
            } else {
                "pan-down-symbolic"
            }));
            button.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
            match open {
                true => button.add_css_class("open"),
                false => button.remove_css_class("open"),
            }
        });
        self.head.append(&button);
        self.head.append(&list);
        if fold {
            list.set_reveal_child(false);
            follow(&list);
        }
        self.list.replace(Some(list));
    }

    /// The list of every device, the one in use marked, a click on another making it the
    /// server's default and folding the list.
    fn choices(self: &Rc<Self>, devices: &[Device], details: &[Option<String>], open: bool) -> gtk::Box {
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list.add_css_class("volume-choices");
        list.set_visible(open);
        let mut first: Option<gtk::ToggleButton> = None;
        for (device, detail) in devices.iter().zip(details) {
            let line = line();
            let icon = gtk::Image::from_icon_name(volume::device_icon(device, self.input));
            icon_column(&icon);
            line.append(&icon);
            line.append(&device_name(&device.description, detail.as_deref()));
            let mark = gtk::Image::from_icon_name("object-select-symbolic");
            mark.set_visible(device.default);
            mark.add_css_class("volume-mark");
            line.append(&mark);
            let choice = gtk::ToggleButton::builder()
                .child(&line)
                .active(device.default)
                .build();
            choice.add_css_class("flat");
            choice.add_css_class("volume-choice");
            if detail.is_some() {
                choice.add_css_class("volume-twin");
            }
            choice.update_property(&[gtk::accessible::Property::Label(&said(
                &device.description,
                detail.as_deref(),
            ))]);
            // one of them at a time, as the server has one default
            match &first {
                Some(first) => choice.set_group(Some(first)),
                None => first = Some(choice.clone()),
            }
            // weak: the section keeps this button, which would keep the section alive
            let (section, chosen) = (Rc::downgrade(self), device.name.clone());
            // the head is made anew with the new default, and the list folded
            choice.connect_clicked(move |_| {
                let Some(section) = section.upgrade() else { return };
                match section.input {
                    true => section.source.set_default_input(&chosen),
                    false => section.source.set_default_output(&chosen),
                }
            });
            list.append(&choice);
        }
        list
    }
}

/// Asks for the Painel's size at every frame while `list` moves, and once it stands: the surface
/// takes a size only when it is asked for one, and the Painel is as big as its content.
fn follow(list: &gtk::Revealer) {
    list.add_tick_callback(|list, _| {
        panel::fit(list);
        match list.is_child_revealed() == list.reveals_child() {
            true => glib::ControlFlow::Break,
            false => glib::ControlFlow::Continue,
        }
    });
}

/// A turn of the wheel over a slider of the list scrolls `list` while it has more to show, so a
/// volume does not change on the way past it; with nothing to scroll, the slider has the wheel.
fn scrolls(list: &gtk::ScrolledWindow) -> gtk::EventControllerScroll {
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    // before the slider, which would take it
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    let list = list.downgrade();
    wheel.connect_scroll(move |_, _, steps| {
        let Some(list) = list.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let adjustment = list.vadjustment();
        let room = adjustment.upper() - adjustment.page_size();
        if room <= 0.0 {
            return glib::Propagation::Proceed;
        }
        adjustment.set_value((adjustment.value() + steps * SCROLL_STEP).clamp(0.0, room));
        glib::Propagation::Stop
    });
    wheel
}

/// Puts on `icon` the icon `name` of a program, or the fallback when the theme has none of that
/// name. Asked of the theme, not left to a list of names: the theme in use answers with the first
/// of them it has, before another theme has the one asked for.
fn app_icon(icon: &gtk::Image, name: &str) {
    let theme = gtk::IconTheme::for_display(&icon.display());
    let named = if theme.has_icon(name) {
        name
    } else {
        volume::FALLBACK_ICON
    };
    if icon.icon_name().as_deref() != Some(named) {
        icon.set_icon_name(Some(named));
    }
}

/// The part of the programs that play: a row for each, its volume apart from the others'.
struct Apps {
    root: gtk::Box,
    none: gtk::Box,
    scroll: gtk::ScrolledWindow,
    list: gtk::Box,
    rows: RefCell<Vec<(u32, gtk::Image, Rc<Control>)>>,
    source: Source,
}

impl Apps {
    fn new(source: &Source) -> Rc<Self> {
        let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_APPS_HEIGHT)
            .focusable(false)
            .build();
        scroll.add_css_class("volume-apps");
        let none = nothing(&gettext("Nenhum aplicativo tocando"));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.add_css_class("volume-section");
        root.append(&title(&gettext("Aplicativos")));
        root.append(&none);
        root.append(&scroll);
        Rc::new(Self {
            root,
            none,
            scroll,
            list,
            rows: RefCell::default(),
            source: source.clone(),
        })
    }

    /// Shows `apps`; whether the Painel's size changed.
    fn show(self: &Rc<Self>, apps: &[App]) -> bool {
        let same = (self.rows.borrow().iter().map(|(index, ..)| *index)).eq(apps.iter().map(|app| app.index));
        if !same {
            self.make_rows(apps);
        }
        self.none.set_visible(apps.is_empty());
        self.scroll.set_visible(!apps.is_empty());
        for (app, (_, icon, control)) in apps.iter().zip(self.rows.borrow().iter()) {
            // the number of a stream that ended can go to another program, and a program can change
            // its icon while it plays: a row keeps no icon but the one its program has now
            app_icon(icon, &app.icon);
            control.show(&app.name, app.percent, app.muted, app.adjustable);
        }
        !same
    }

    fn make_rows(&self, apps: &[App]) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let mut rows = Vec::new();
        for app in apps {
            let index = app.index;
            let control = Control::new(
                false,
                {
                    let source = self.source.clone();
                    move |percent| source.set_app_percent(index, percent)
                },
                {
                    let source = self.source.clone();
                    move |muted| source.set_app_mute(index, muted)
                },
            );
            control.slider.add_controller(scrolls(&self.scroll));
            let icon = gtk::Image::new();
            app_icon(&icon, &app.icon);
            icon.set_pixel_size(24);
            icon_column(&icon);
            let head = line();
            head.append(&icon);
            let who = name(&app.name);
            who.add_css_class("volume-app-name");
            head.append(&who);
            let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
            row.add_css_class("volume-app");
            row.append(&head);
            row.append(&control.row);
            self.list.append(&row);
            rows.push((index, icon, control));
        }
        self.rows.replace(rows);
    }
}
