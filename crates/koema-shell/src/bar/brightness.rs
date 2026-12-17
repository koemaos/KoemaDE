//! The brightness on screen: a row of the Ajustes rápidos for the screen the system dims, as
//! [`koema_shell::brightness`] says, and one for each external monitor that answers over the
//! cable ([`koema_shell::brightness::ddc`]), each with a slider that asks its source. There is
//! a row only for what is there, which is looked for each time the Painel opens; the monitors
//! take some tenths of a second to answer, so their rows are the last opening's until they do.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_shell::brightness::{
    self, MIN_PERCENT, ddc,
    system::Source,
    view::{island_brightness, show_brightness},
    widget,
};

use super::panel::{self, Panels};

mod content;

/// How often the kernel's folder is read while a row is on screen: the notebook's own keys
/// change the brightness without a word to anyone.
const READ_EVERY: Duration = Duration::from_secs(1);

/// How long a run of `ddcutil` may take before it is killed.
const PATIENCE: Duration = Duration::from_secs(10);

/// What shows the brightness on a row of the Ajustes rápidos; `false` once the row is gone.
type Rows = Rc<RefCell<Vec<Box<dyn Fn(&Source) -> bool>>>>;
/// The same, for the monitors' rows.
type MonitorRows = Rc<RefCell<Vec<Box<dyn Fn(&ddc::Source) -> bool>>>>;

/// The slider of a monitor on a row, by bus, with its value's label and what is set while it is
/// moved to where the monitor is.
type Sliders = Vec<(u32, gtk::Scale, gtk::Label, Rc<Cell<bool>>)>;

#[derive(Clone)]
pub struct Brightnesses {
    source: Source,
    rows: Rows,
    monitors: ddc::Source,
    monitor_rows: MonitorRows,
}

impl Brightnesses {
    /// The backlights of `dir`, changed through logind on `system_bus`, and the monitors that
    /// `ddcutil`, the program at `program`, reaches over the cable.
    pub fn start(system_bus: Option<&gio::DBusConnection>, dir: PathBuf, program: PathBuf) -> Self {
        let rows = Rows::default();
        let on_rows = rows.clone();
        let source = Source::start(system_bus, dir, move |source| {
            on_rows.borrow_mut().retain(|show| show(source));
        });
        let monitor_rows = MonitorRows::default();
        let on_rows = monitor_rows.clone();
        let monitors = ddc::Source::start(program, PATIENCE, move |monitors| {
            on_rows.borrow_mut().retain(|show| show(monitors));
        });
        Self {
            source,
            rows,
            monitors,
            monitor_rows,
        }
    }

    /// The brightness key: 5% more or less on the screen the system dims or, without one, on the
    /// external monitors read so far; the first Painel reads them, so a key before that only
    /// asks for the reading. `None` where there is nothing to change.
    pub fn key(&self, up: bool) -> Option<koema_shell::osd::Indicator> {
        if self.source.backlight().is_some() {
            return self.source.key(up).map(koema_shell::osd::brightness);
        }
        let monitors = self.monitors.monitors();
        if monitors.is_empty() {
            self.monitors.refresh();
            return None;
        }
        let mut shown = 0;
        for monitor in &monitors {
            let from = brightness::percent(&monitor.light);
            let to = if up {
                from + MIN_PERCENT
            } else {
                from.saturating_sub(MIN_PERCENT)
            };
            self.monitors.slide(monitor.display.bus, f64::from(to.min(100)));
            shown = shown.max(to.clamp(MIN_PERCENT, 100));
        }
        Some(koema_shell::osd::brightness(shown))
    }

    /// Reads the folder of backlights once a second while `widget` lives: the notebook's own keys
    /// change the brightness without a word to anyone.
    fn follows(&self, widget: &impl IsA<gtk::Widget>) {
        let (weak, source) = (
            widget.upcast_ref::<gtk::Widget>().downgrade(),
            self.source.clone(),
        );
        glib::timeout_add_local(READ_EVERY, move || {
            if weak.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            source.read();
            glib::ControlFlow::Continue
        });
    }

    /// A new view of the Ilha's brightness, showing the screen the system dims now and at each
    /// change until it goes. A click opens the Painel below it; the wheel changes the brightness
    /// by the rule of the brightness keys, 5% a step, and shows no Indicador: the Widget's own
    /// figure is what it did.
    pub fn view(&self, panels: &Panels) -> gtk::Button {
        // the rows of the Painéis and views closed since go now
        let source = self.source.clone();
        self.rows.borrow_mut().retain(|show| show(&source));
        self.source.refresh();
        let button = island_brightness(&widget::shown(self.source.shown().as_ref()));
        let show = {
            let button = button.downgrade();
            move |source: &Source| match button.upgrade() {
                Some(button) => {
                    show_brightness(&button, &widget::shown(source.shown().as_ref()));
                    true
                }
                None => false,
            }
        };
        self.rows.borrow_mut().push(Box::new(show));
        self.follows(&button);
        let scroll = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        let source = self.source.clone();
        scroll.connect_scroll(move |_, _, steps| {
            // up is the negative way, as GTK counts them
            for _ in 0..steps.abs().round().min(20.0) as u32 {
                source.key(steps < 0.0);
            }
            glib::Propagation::Stop
        });
        button.add_controller(scroll);
        let (brightnesses, panels) = (self.clone(), panels.clone());
        button.connect_clicked(move |button| {
            let name = gettext("Brilho");
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                brightnesses.panel(&panels)
            });
        });
        button
    }

    /// The rows of the brightness, made when the Painel opens: the screen the system dims, if
    /// there is one, then the external monitors.
    pub fn rows(&self) -> Vec<gtk::Box> {
        let mut rows = self.backlight_rows();
        rows.push(self.monitors_row());
        rows
    }

    /// One box for the external monitors, a slider each; empty and unseen without one. It shows
    /// those of the last reading at once and asks for a new one.
    fn monitors_row(&self) -> gtk::Box {
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 8);
        rows.add_css_class("quick-settings-monitors");
        let sliders: RefCell<Sliders> = RefCell::default();
        // what the rows were made for: the monitors, and whether they are told apart by name
        let made: RefCell<Option<(Vec<u32>, bool)>> = RefCell::default();
        let (weak, backlight) = (rows.downgrade(), self.source.clone());
        let show = move |source: &ddc::Source| {
            let Some(rows) = weak.upgrade() else { return false };
            let monitors = source.monitors();
            let labels = ddc::labels(&monitors);
            // with one brightness alone on the Painel there is nothing to tell apart
            let named = monitors.len() > 1 || backlight.shown().is_some();
            let now = (
                monitors
                    .iter()
                    .map(|monitor| monitor.display.bus)
                    .collect::<Vec<u32>>(),
                named,
            );
            // made anew only when the monitors change: a slider stays under the finger
            if made.borrow().as_ref() != Some(&now) {
                while let Some(child) = rows.first_child() {
                    rows.remove(&child);
                }
                *sliders.borrow_mut() = (monitors.iter().zip(&labels))
                    .map(|(monitor, label)| {
                        let (row, slider, text, showing) = monitor_row(label, named);
                        let (source, bus, shown) = (source.clone(), monitor.display.bus, showing.clone());
                        slider.connect_value_changed(move |slider| {
                            if !shown.get() {
                                source.slide(bus, slider.value());
                            }
                        });
                        rows.append(&row);
                        (bus, slider, text, showing)
                    })
                    .collect();
                *made.borrow_mut() = Some(now);
            }
            for ((_, slider, text, showing), monitor) in sliders.borrow().iter().zip(&monitors) {
                let percent = brightness::percent(&monitor.light);
                // left where the finger put it while it stands for the step the monitor is at
                if !brightness::stands_for(&monitor.light, slider.value()) {
                    showing.set(true);
                    slider.set_value(f64::from(percent));
                    showing.set(false);
                }
                let percent = format!("{percent}%");
                text.set_label(&percent);
                slider.update_property(&[gtk::accessible::Property::ValueText(&percent)]);
            }
            rows.set_visible(!monitors.is_empty());
            super::panel::fit(&rows);
            true
        };
        // the rows of the Painéis closed since go now
        let monitors = self.monitors.clone();
        self.monitor_rows.borrow_mut().retain(|show| show(&monitors));
        show(&self.monitors);
        self.monitor_rows.borrow_mut().push(Box::new(show));
        self.monitors.refresh();
        rows
    }

    /// One row for the screen the system dims, none without one.
    fn backlight_rows(&self) -> Vec<gtk::Box> {
        // the rows of the Painéis closed since go now
        let source = self.source.clone();
        self.rows.borrow_mut().retain(|show| show(&source));
        self.source.refresh();
        if self.source.shown().is_none() {
            return Vec::new();
        }
        let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
        row.add_css_class("quick-settings-brightness");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let icon = gtk::Image::from_icon_name("display-brightness-symbolic");
        let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, f64::from(MIN_PERCENT), 100.0, 5.0);
        slider.adjustment().set_page_increment(5.0);
        slider.set_hexpand(true);
        slider.update_property(&[gtk::accessible::Property::Label(&gettext("Brilho"))]);
        let text = gtk::Label::new(None);
        text.add_css_class("quick-settings-value");
        let why = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(1)
            .visible(false)
            .build();
        why.add_css_class("quick-settings-status");
        line.append(&icon);
        line.append(&slider);
        line.append(&text);
        row.append(&line);
        row.append(&why);

        // set while the slider is moved to where the screen is, which asks for nothing
        let showing = Rc::new(Cell::new(false));
        let (source, shown) = (self.source.clone(), showing.clone());
        slider.connect_value_changed(move |slider| {
            if !shown.get() {
                source.slide(slider.value());
            }
        });
        let show = {
            let (row, slider) = (row.downgrade(), slider.downgrade());
            move |source: &Source| {
                let (Some(row), Some(slider)) = (row.upgrade(), slider.upgrade()) else {
                    return false;
                };
                // the screen went with the Painel open: nothing to show until it opens again
                let (Some(backlight), Some(shown)) = (source.backlight(), source.shown()) else {
                    row.set_visible(false);
                    super::panel::fit(&row);
                    return true;
                };
                row.set_visible(true);
                // left where the finger put it while it stands for the step the screen is at
                if !brightness::stands_for(&backlight, slider.value()) || !shown.enabled {
                    showing.set(true);
                    slider.set_value(f64::from(shown.percent));
                    showing.set(false);
                }
                text.set_label(&shown.text);
                slider.update_property(&[
                    gtk::accessible::Property::ValueText(&shown.text),
                    gtk::accessible::Property::Description(&shown.why),
                ]);
                row.set_sensitive(shown.enabled);
                // its own state too, which is what a screen reader is told
                slider.set_sensitive(shown.enabled);
                why.set_label(&shown.why);
                why.set_visible(!shown.enabled);
                super::panel::fit(&row);
                true
            }
        };
        show(&self.source);
        self.rows.borrow_mut().push(Box::new(show));
        let (weak, source) = (row.downgrade(), self.source.clone());
        glib::timeout_add_local(READ_EVERY, move || {
            if weak.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            source.read();
            glib::ControlFlow::Continue
        });
        vec![row]
    }
}

/// A monitor's row: its name, when there is more than one brightness to tell apart, and the
/// slider with its value. The slider, the value's label and what is set while the slider is
/// moved to where the monitor is are returned with it.
fn monitor_row(label: &str, named: bool) -> (gtk::Box, gtk::Scale, gtk::Label, Rc<Cell<bool>>) {
    let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
    row.add_css_class("quick-settings-brightness");
    // a name from the monitor itself: plain text
    let name = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .visible(named)
        .build();
    name.add_css_class("quick-settings-status");
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, f64::from(MIN_PERCENT), 100.0, 5.0);
    slider.adjustment().set_page_increment(5.0);
    slider.set_hexpand(true);
    let said = match named {
        // TRANSLATORS: the brightness slider of one monitor among several, {monitor} its name
        true => gettext("Brilho de {monitor}").replace("{monitor}", label),
        false => gettext("Brilho"),
    };
    slider.update_property(&[gtk::accessible::Property::Label(&said)]);
    let text = gtk::Label::new(None);
    text.add_css_class("quick-settings-value");
    line.append(&gtk::Image::from_icon_name("display-brightness-symbolic"));
    line.append(&slider);
    line.append(&text);
    row.append(&name);
    row.append(&line);
    (row, slider, text, Rc::default())
}
