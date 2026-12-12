//! What every Painel does on screen, whatever its content: a layer surface of its own over the
//! windows, next to the widget that opened it on that bar's monitor, with the keyboard while it
//! is open. When it opens and closes is the model's, [`koema_shell::panel`].

use std::{cell::RefCell, rc::Rc};

use gdk4_wayland::prelude::WaylandSurfaceExtManual;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use koema_shell::panel as model;

use crate::koemawm::Koemawm;

/// Between a bar of the Ilha and a Painel opened from it, as between the Ilha and the monitor's
/// edge.
const GAP: i32 = 8;

/// Makes the Painel `content` is in as big as its content is now, after it changed while shown:
/// gtk4-layer-shell takes a new height only from a new default size. Nothing outside a window.
pub fn fit(content: &impl IsA<gtk::Widget>) {
    if let Some(window) = content.root().and_downcast::<gtk::Window>() {
        let (_, width, _, _) = window.measure(gtk::Orientation::Horizontal, -1);
        let (_, height, _, _) = window.measure(gtk::Orientation::Vertical, width);
        window.set_default_size(width, height);
    }
}

/// The one Painel of the session.
#[derive(Clone)]
pub struct Panels(Rc<RefCell<Open>>);

#[derive(Default)]
struct Open {
    model: model::Panels<gtk::Widget>,
    /// The Painel shown, with the widget that opened it.
    shown: Option<(gtk::Widget, gtk::ApplicationWindow)>,
    /// Told where each Painel opens from; none when GTK is not on Wayland.
    koemawm: Option<Rc<Koemawm>>,
}

impl Panels {
    pub fn new(koemawm: Option<Rc<Koemawm>>) -> Self {
        Self(Rc::new(RefCell::new(Open {
            koemawm,
            ..Open::default()
        })))
    }

    /// Makes a click on `widget` open a Painel of `content()`, which the Tema names `class` and a
    /// screen reader `name`, or close it.
    pub fn opens(
        &self,
        widget: &impl IsA<gtk::Widget>,
        class: &'static str,
        name: String,
        content: impl Fn() -> gtk::Widget + 'static,
    ) {
        let (name, content) = (Rc::new(name), Rc::new(content));
        let click = gtk::GestureClick::new();
        let panels = self.clone();
        let (named, made) = (name.clone(), content.clone());
        click.connect_released(move |click, _, _, _| {
            let widget = click.widget().expect("a gesture in use is on its widget");
            panels.toggle(&widget, class, &named, &*made);
        });
        widget.add_controller(click);
        // and Enter, with the bar on the keyboard
        let panels = self.clone();
        super::keys::item(widget, move |widget| {
            panels.toggle(widget, class, &name, &*content)
        });
    }

    /// What a click on `widget` does: opens its Painel of `content()`, which the Tema names
    /// `class` and a screen reader `name`, closing any other, or closes it. Also for opening one
    /// without the pointer.
    pub fn toggle(
        &self,
        widget: &gtk::Widget,
        class: &'static str,
        name: &str,
        content: impl Fn() -> gtk::Widget,
    ) {
        let opened = {
            let mut open = self.0.borrow_mut();
            open.model.clicked(widget.clone());
            open.model.open() == Some(widget)
        };
        self.sync();
        if opened {
            self.show(widget, class, name, content());
        }
    }

    /// Whether `widget`'s Painel is the one open.
    pub fn is_open(&self, widget: &gtk::Widget) -> bool {
        self.0.borrow().model.open() == Some(widget)
    }

    /// Makes a press anywhere on `bar` close the Painel, unless it is on the Painel's own widget.
    /// A press on the bar does not take the keyboard from the Painel, so koemaWM does not tell.
    pub fn closed_by_presses_on(&self, bar: &gtk::Box) {
        let press = gtk::GestureClick::new();
        press.set_button(0); // any button
        // before the widget under the press, which may handle it
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        let panels = self.clone();
        press.connect_pressed(move |press, _, x, y| {
            let bar = press.widget().expect("a gesture in use is on its widget");
            let picked = bar.pick(x, y, gtk::PickFlags::DEFAULT);
            let on = |widget: &gtk::Widget| {
                picked
                    .as_ref()
                    .is_some_and(|p| p == widget || p.is_ancestor(widget))
            };
            panels.0.borrow_mut().model.pressed_on_bar(on);
            panels.sync();
        });
        bar.add_controller(press);
    }

    /// Closes the Painel open, if any: Esc, the keyboard lost, or what it offered done.
    pub fn close(&self) {
        self.0.borrow_mut().model.close();
        self.sync();
    }

    /// Closes the Painel shown if the model no longer has it open.
    fn sync(&self) {
        let gone = {
            let mut open = self.0.borrow_mut();
            let wanted = open.model.open().cloned();
            if open.shown.as_ref().map(|(widget, _)| widget) != wanted.as_ref() {
                open.shown.take()
            } else {
                None
            }
        };
        // GTK destroys the layer surface and koemaWM gives the keyboard back to the window
        if let Some((_, window)) = gone {
            window.destroy();
        }
    }

    /// Closes `window` if it is still the Painel shown.
    fn close_if_shown(&self, window: &gtk::ApplicationWindow) {
        let shown = self.0.borrow().shown.as_ref().is_some_and(|(_, w)| w == window);
        if shown {
            self.close();
        }
    }

    /// A new window each time: the content starts afresh, and the Desfoque is asked for once per
    /// surface.
    fn show(&self, widget: &gtk::Widget, class: &'static str, name: &str, content: gtk::Widget) {
        let bar = widget
            .root()
            .and_downcast::<gtk::ApplicationWindow>()
            .expect("a bar's widget");
        let (Some(app), Some(monitor)) = (bar.application(), bar.monitor()) else {
            return;
        };
        let window = gtk::ApplicationWindow::new(&app);
        window.set_title(Some(&crate::on_monitor(name, &monitor)));
        window.init_layer_shell();
        window.set_monitor(Some(&monitor));
        window.set_layer(Layer::Top);
        window.set_namespace(Some("koema-panel"));
        // koemaWM gives it the keyboard when it shows
        window.set_keyboard_mode(KeyboardMode::OnDemand);
        // above the Barra de Tarefas, below a bar of the Ilha: koemaWM keeps it out of the bar's
        // exclusive zone
        match bar.is_anchor(Edge::Top) {
            true => {
                window.set_anchor(Edge::Top, true);
                window.set_margin(Edge::Top, GAP);
            }
            false => window.set_anchor(Edge::Bottom, true),
        }
        window.set_anchor(Edge::Left, true);
        // the content draws everything, as the bar does
        window.remove_css_class("background");
        content.add_css_class(class);
        window.set_child(Some(&content));

        let (_, width, _, _) = window.measure(gtk::Orientation::Horizontal, -1);
        let at = widget.compute_bounds(&bar).expect("the widget is in its bar");
        let monitor_width = monitor.geometry().width();
        let bar_left = model::bar_left(monitor_width, bar.width(), bar.is_anchor(Edge::Left));
        let place = (bar_left + at.x().round() as i32, at.width().round() as i32);
        window.set_margin(Edge::Left, model::left_margin(monitor_width, place, width));

        let keys = gtk::EventControllerKey::new();
        let panels = self.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            panels.close();
            glib::Propagation::Stop
        });
        window.add_controller(keys);
        // a click outside, in a window or on the desktop, or the monitor gone: koemaWM takes
        // the keyboard
        let panels = self.clone();
        window.connect_is_active_notify(move |window| {
            if window.is_active() {
                return;
            }
            // it blinks false while the Painel's own menu takes the keyboard: look again after
            let (panels, window) = (panels.clone(), window.downgrade());
            glib::idle_add_local_once(move || {
                if let Some(window) = window.upgrade().filter(|w| !w.is_active()) {
                    panels.close_if_shown(&window);
                }
            });
        });
        window.connect_map(move |window| crate::blur::request(window, class));

        // realized, it has its wl_surface but no layer surface yet, which `present` makes: the
        // place goes first on the same connection
        WidgetExt::realize(&window);
        let surface = window.surface().and_then(|surface| {
            surface
                .downcast_ref::<gdk4_wayland::WaylandSurface>()?
                .wl_surface()
        });
        if let (Some(koemawm), Some(surface)) = (&self.0.borrow().koemawm, surface) {
            koemawm.set_panel_origin(&surface, widget);
        }

        self.0.borrow_mut().shown = Some((widget.clone(), window.clone()));
        window.present();
    }
}
