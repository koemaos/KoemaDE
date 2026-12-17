//! The month of the Painel do calendário: the name of the month and the year, the arrows, the
//! columns and the days. Only one day takes the keyboard at a time (the chosen one), and the
//! arrows, Page Up, Page Down, Home and Enter are the grid's: the same keys as the model's
//! [`koema_shell::calendar::month::Key`].

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_shell::{
    accessibility::{length_follows_text, text_scale},
    calendar::{
        month::{Key, Month},
        words,
    },
    events::time::Date,
};

/// How wide and high a day is, in px. A multiple of 4, and a target that is easy to hit.
pub const DAY: i32 = 40;

/// From this text scale on a column is named by its initial: at three letters the names of the
/// columns, which are not wider than the days, touch (at 1,25 they still have room).
const INITIALS_FROM: f64 = 1.5;

/// What a person did on the month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Chose a day, with the pointer.
    Pick(Date),
    /// A key that moves the chosen day.
    Key(Key),
    /// Enter on the chosen day: open it.
    Open,
    /// The arrow for the month before or after, or the button for the current one.
    Shift(i64),
    Today,
}

struct Day {
    button: gtk::ToggleButton,
    number: gtk::Label,
    mark: gtk::Box,
}

pub struct MonthView {
    pub root: gtk::Box,
    name: gtk::Label,
    year: gtk::Label,
    head: gtk::Box,
    today: gtk::Button,
    heads: Vec<gtk::Label>,
    days: Vec<Day>,
    /// The day each button stands for now, which a click says.
    dates: Rc<RefCell<Vec<Date>>>,
}

fn arrow(icon: &str, label: &str, action: Action, on: &Rc<dyn Fn(Action)>) -> gtk::Button {
    // the arrow and its target grow with the text, as the month's name beside it does
    let image = gtk::Image::from_icon_name(icon);
    length_follows_text(&image, "pixel-size", 16);
    let button = gtk::Button::builder().child(&image).build();
    for property in ["width-request", "height-request"] {
        length_follows_text(&button, property, 32);
    }
    button.add_css_class("calendar-step");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    let on = on.clone();
    button.connect_clicked(move |_| on(action));
    button
}

impl MonthView {
    pub fn new(on: Rc<dyn Fn(Action)>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("calendar-month");
        root.set_size_request(DAY * 7, -1);
        root.set_hexpand(false);

        let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        head.add_css_class("calendar-month-head");
        let name = gtk::Label::builder()
            .xalign(0.0)
            .valign(gtk::Align::Baseline)
            .build();
        name.add_css_class("calendar-month-name");
        let year = gtk::Label::builder()
            .xalign(0.0)
            .valign(gtk::Align::Baseline)
            .build();
        year.add_css_class("calendar-month-year");
        let title = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        title.set_hexpand(true);
        title.set_valign(gtk::Align::Center);
        title.append(&name);
        title.append(&year);
        head.append(&title);
        let today = gtk::Button::with_label(&gettext("Hoje"));
        today.add_css_class("calendar-today");
        let on_today = on.clone();
        today.connect_clicked(move |_| on_today(Action::Today));
        head.append(&today);
        head.append(&arrow(
            "go-previous-symbolic",
            &gettext("Mês anterior"),
            Action::Shift(-1),
            &on,
        ));
        head.append(&arrow(
            "go-next-symbolic",
            &gettext("Mês seguinte"),
            Action::Shift(1),
            &on,
        ));
        root.append(&head);

        let columns = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        columns.add_css_class("calendar-weekdays");
        let heads: Vec<gtk::Label> = (0..7)
            .map(|_| {
                let label = gtk::Label::new(None);
                label.set_size_request(DAY, -1);
                label.add_css_class("calendar-weekday");
                label.set_can_target(false);
                columns.append(&label);
                label
            })
            .collect();
        root.append(&columns);

        let grid = gtk::Grid::new();
        grid.add_css_class("calendar-days");
        let dates = Rc::new(RefCell::new(vec![
            Date {
                year: 1,
                month: 1,
                day: 1
            };
            42
        ]));
        let days: Vec<Day> = (0..42)
            .map(|at| {
                let number = gtk::Label::new(None);
                number.set_halign(gtk::Align::Center);
                number.set_valign(gtk::Align::Center);
                let mark = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                mark.add_css_class("calendar-day-mark");
                mark.set_halign(gtk::Align::Center);
                mark.set_valign(gtk::Align::End);
                mark.set_can_target(false);
                let content = gtk::Overlay::new();
                content.set_child(Some(&number));
                content.add_overlay(&mark);
                let button = gtk::ToggleButton::builder().child(&content).build();
                button.add_css_class("calendar-day");
                button.set_size_request(DAY, DAY);
                button.set_focus_on_click(false);
                grid.attach(&button, at % 7, at / 7, 1, 1);
                let (on, dates) = (on.clone(), dates.clone());
                button.connect_clicked(move |_| {
                    // read first: the answer draws the month again, which writes `dates`
                    let day = dates.borrow()[at as usize];
                    on(Action::Pick(day));
                });
                Day { button, number, mark }
            })
            .collect();
        root.append(&grid);
        let this = Self {
            root,
            name,
            year,
            head,
            today,
            heads,
            days,
            dates,
        };
        this.keys(&grid, &on);
        this
    }

    /// The keys of the month: in the capture phase, before a button of a day takes them for its
    /// own (an arrow would move the keyboard to another button, Enter would press this one).
    fn keys(&self, grid: &gtk::Grid, on: &Rc<dyn Fn(Action)>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let on = on.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let other =
                gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK;
            if modifiers.intersects(other) {
                return glib::Propagation::Proceed;
            }
            let action = match key {
                gdk::Key::Left => Action::Key(Key::Left),
                gdk::Key::Right => Action::Key(Key::Right),
                gdk::Key::Up => Action::Key(Key::Up),
                gdk::Key::Down => Action::Key(Key::Down),
                gdk::Key::Page_Up => Action::Key(Key::PageUp),
                gdk::Key::Page_Down => Action::Key(Key::PageDown),
                gdk::Key::Home => Action::Key(Key::Home),
                gdk::Key::Return | gdk::Key::KP_Enter => Action::Open,
                _ => return glib::Propagation::Proceed,
            };
            on(action);
            glib::Propagation::Stop
        });
        grid.add_controller(keys);
    }

    /// Draws `month`. `events` says how many events a day has, for a screen reader; `away` says
    /// that it is not the month of today, which the button back to it is for. `focus` gives the
    /// keyboard to the chosen day.
    pub fn show(&self, month: &Month, events: &dyn Fn(Date) -> usize, away: bool, focus: bool) {
        self.name.set_label(&words::month_name(month.year, month.month));
        self.year.set_label(&month.year.to_string());
        self.head
            .update_property(&[gtk::accessible::Property::Label(&words::month_title(
                month.year,
                month.month,
            ))]);
        self.today.set_visible(away);
        let narrow = text_scale() >= INITIALS_FROM;
        for (label, day) in self.heads.iter().zip(month.heads) {
            let name = words::weekday_short(day);
            let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
            label.set_label(if narrow { &initial } else { &name });
            // a screen reader hears the name, not the letter
            label.update_property(&[gtk::accessible::Property::Label(&name)]);
        }
        let mut chosen = None;
        *self.dates.borrow_mut() = month.weeks.iter().flatten().map(|cell| cell.date).collect();
        for (day, cell) in self.days.iter().zip(month.weeks.iter().flatten()) {
            day.number.set_label(&cell.date.day.to_string());
            day.mark.set_visible(cell.marked);
            for (class, on) in [
                ("today", cell.today),
                ("other", !cell.in_month),
                ("marked", cell.marked),
            ] {
                if on {
                    day.button.add_css_class(class);
                } else {
                    day.button.remove_css_class(class);
                }
            }
            day.button.set_active(cell.selected);
            // one day takes the keyboard, the chosen one: the keys move it
            day.button.set_focusable(cell.selected);
            let name = words::day_name(cell.date, events(cell.date), cell.today);
            day.button
                .update_property(&[gtk::accessible::Property::Label(&name)]);
            if cell.selected {
                chosen = Some(&day.button);
            }
        }
        if let (true, Some(button)) = (focus, chosen) {
            button.grab_focus();
        }
    }
}
