//! What every Painel does on screen, whatever its content: a layer surface of its own over the
//! windows, next to the widget that opened it on that bar's monitor, with the keyboard while it
//! is open. When it opens and closes is the model's, [`koema_shell::panel`].

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gdk4_wayland::prelude::WaylandSurfaceExtManual;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use koema_config::shell::Alignment;
use koema_shell::{panel as model, start_menu};

use crate::koema_comp::KoemaComp;

/// Between a bar of the Ilha and a Painel opened from it, as between the Ilha and the monitor's
/// edge.
const GAP: i32 = 8;

/// Where a Painel opens on its monitor.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// Next to the widget that opened it, centred on it as far as the monitor allows.
    Beside,
    /// The Menu Iniciar's: the gap above the bar and, in the middle of the monitor, or at the left
    /// when the bar's items are.
    Monitor,
}

/// The Tema's name for a Widget while its Painel is on screen.
const OPEN: &str = "open";

/// The Tema's name for the Painel a Widget of the Ilha opens.
pub const WIDGET_PANEL: &str = "widget-panel";

thread_local! {
    /// The widget whose Painel is on screen, for a bar to tell that the keyboard it lost went to
    /// a Painel of its own.
    static OPEN_FROM: RefCell<Option<glib::WeakRef<gtk::Widget>>> = const { RefCell::new(None) };
}

/// Whether a Painel opened from a widget of the bar `window` is on screen.
pub fn open_from(window: &impl IsA<gtk::Widget>) -> bool {
    OPEN_FROM.with_borrow(|from| {
        let widget = from.as_ref().and_then(glib::WeakRef::upgrade);
        let bar: &gtk::Widget = window.upcast_ref();
        widget.is_some_and(|widget| {
            widget
                .root()
                .is_some_and(|root| root.upcast_ref::<gtk::Widget>() == bar)
        })
    })
}

/// Whether a Painel opened from a Widget of the Ilha is on screen on `monitor`: the Avisos of that
/// monitor give way to it.
pub fn island_open_on(monitor: &gdk::Monitor) -> bool {
    crate::island_bars::windows_on(monitor).iter().any(open_from)
}

/// How far from the left edge of the monitor a surface `width` wide goes to hang from `widget`, on
/// the bar `bar`: centred on it as far as the monitor allows, with room for its shadow off the
/// edges, as every Painel is. `None` before the widget is laid out.
pub fn left_beside(
    widget: &gtk::Widget,
    bar: &gtk::ApplicationWindow,
    monitor_width: i32,
    width: i32,
) -> Option<i32> {
    let at = widget.compute_bounds(bar)?;
    let bar_left = model::bar_left(monitor_width, bar.width(), bar.is_anchor(Edge::Left));
    let beside = (bar_left + at.x().round() as i32, at.width().round() as i32);
    Some(model::left_margin_apart(
        monitor_width,
        beside,
        width,
        model::EDGE,
    ))
}

/// How tall `window`, a Painel, may be: what the Ilha at the top of its monitor and the Barra de
/// Tarefas at the bottom leave. What in it can shrink (a list that scrolls) gives the room.
fn room(window: &impl IsA<gtk::Window>) -> i32 {
    window.monitor().map_or(i32::MAX, |monitor| {
        let island = crate::island_bars::height_on(&monitor);
        model::max_height(
            monitor.geometry().height(),
            super::taskbar_height_on(&monitor),
            island,
            GAP,
        )
    })
}

/// Makes the Painel `content` is in as big as its content is now, after it changed while shown,
/// and no taller than its monitor has room for: gtk4-layer-shell takes a new height only from a
/// new default size. Nothing outside a window.
pub fn fit(content: &impl IsA<gtk::Widget>) {
    if let Some(window) = content.root().and_downcast::<gtk::Window>() {
        let (_, width, _, _) = window.measure(gtk::Orientation::Horizontal, -1);
        let (_, height, _, _) = window.measure(gtk::Orientation::Vertical, width);
        window.set_default_size(width, height.min(room(&window)));
    }
}

/// The one Painel of the session.
#[derive(Clone)]
pub struct Panels(Rc<RefCell<Open>>);

/// What keeps the Painel open while it lasts: see [`Panels::hold`].
pub struct Hold(Rc<Cell<u32>>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
}

#[derive(Default)]
struct Open {
    /// How many [`Hold`]s are alive: the Painel does not close for the keyboard going elsewhere.
    holds: Rc<Cell<u32>>,
    model: model::Panels<gtk::Widget>,
    /// The Painel shown, with the widget that opened it.
    shown: Option<(gtk::Widget, gtk::ApplicationWindow)>,
    /// Told where each Painel opens from; none when GTK is not on Wayland.
    koema_comp: Option<Rc<KoemaComp>>,
}

impl Panels {
    pub fn new(koema_comp: Option<Rc<KoemaComp>>) -> Self {
        Self(Rc::new(RefCell::new(Open {
            koema_comp,
            ..Open::default()
        })))
    }

    /// Makes a click on `widget` open a Painel of `content()`, which the Tema names `class` and a
    /// screen reader `name`, or close it, going where `place` says.
    pub fn opens_at(
        &self,
        widget: &impl IsA<gtk::Widget>,
        class: &'static str,
        name: String,
        place: Place,
        content: impl Fn() -> gtk::Widget + 'static,
    ) {
        let (name, content) = (Rc::new(name), Rc::new(content));
        let click = gtk::GestureClick::new();
        let panels = self.clone();
        let (named, made) = (name.clone(), content.clone());
        click.connect_released(move |click, _, _, _| {
            let widget = click.widget().expect("a gesture in use is on its widget");
            panels.toggle_at(&widget, class, &named, place, &*made);
        });
        widget.add_controller(click);
        // and Enter, with the bar on the keyboard
        let panels = self.clone();
        super::keys::item(widget, move |widget| {
            panels.toggle_at(widget, class, &name, place, &*content)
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
        self.toggle_at(widget, class, name, Place::Beside, content);
    }

    /// [`Self::toggle`] for a Painel that goes where `place` says.
    pub fn toggle_at(
        &self,
        widget: &gtk::Widget,
        class: &'static str,
        name: &str,
        place: Place,
        content: impl Fn() -> gtk::Widget,
    ) {
        let opened = {
            let mut open = self.0.borrow_mut();
            open.model.clicked(widget.clone());
            open.model.open() == Some(widget)
        };
        self.sync();
        if opened {
            self.show(widget, class, name, place, content());
        }
    }

    /// Whether `widget`'s Painel is the one open.
    pub fn is_open(&self, widget: &gtk::Widget) -> bool {
        self.0.borrow().model.open() == Some(widget)
    }

    /// Makes a press anywhere on `bar` close the Painel, unless it is on the Painel's own widget.
    /// A press on the bar does not take the keyboard from the Painel, so Koema Comp does not tell.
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
        // GTK destroys the layer surface and Koema Comp gives the keyboard back to the window
        if let Some((widget, window)) = gone {
            OPEN_FROM.take();
            Self::mark_open(&widget, false);
            window.destroy();
            // the Avisos that gave way to it come back once it is inside its Widget again
            crate::avisos::refresh_in(koema_config::movement::NORMAL);
        }
    }

    /// GTK takes the focus ring off 3 s after the last key, which leaves a person using the
    /// keyboard without knowing where it is: from the first key on, the ring stays until a press
    /// of the pointer.
    fn keep_the_focus_ring(window: &gtk::ApplicationWindow) {
        let by_keys = Rc::new(Cell::new(false));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let used = by_keys.clone();
        keys.connect_key_pressed(move |keys, _, _, _| {
            used.set(true);
            // a window that gave its only button the focus by itself, when it was made active,
            // has the focus without the ring: a key shows it
            if let Some(window) = keys.widget().and_downcast::<gtk::Window>() {
                window.set_focus_visible(true);
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        let press = gtk::GestureClick::new();
        press.set_button(0); // any button
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        let used = by_keys.clone();
        press.connect_pressed(move |_, _, _, _| used.set(false));
        window.add_controller(press);
        window.connect_focus_visible_notify(move |window| {
            if by_keys.get() && !window.gets_focus_visible() {
                window.set_focus_visible(true);
            }
        });
    }

    /// The Widget's own state while its Painel is on screen: the Tema's `.open`, and what a
    /// screen reader is told of a button that opens something.
    fn mark_open(widget: &gtk::Widget, open: bool) {
        match open {
            true => widget.add_css_class(OPEN),
            false => widget.remove_css_class(OPEN),
        }
        widget.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
    }

    /// Keeps the Painel open until the returned [`Hold`] is dropped, for what takes the keyboard
    /// from it on purpose (a window that asks for a file), which would close it.
    pub fn hold(&self) -> Hold {
        let holds = self.0.borrow().holds.clone();
        holds.set(holds.get() + 1);
        Hold(holds)
    }

    /// Closes `window` if it is still the Painel shown.
    fn close_if_shown(&self, window: &gtk::ApplicationWindow) {
        let open = self.0.borrow();
        let shown = open.shown.as_ref().is_some_and(|(_, w)| w == window) && open.holds.get() == 0;
        drop(open);
        if shown {
            self.close();
        }
    }

    /// A new window each time: the content starts afresh, and the Desfoque is asked for once per
    /// surface.
    fn show(
        &self,
        widget: &gtk::Widget,
        class: &'static str,
        name: &str,
        place: Place,
        content: gtk::Widget,
    ) {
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
        // Koema Comp gives it the keyboard when it shows
        window.set_keyboard_mode(KeyboardMode::OnDemand);
        // above the Barra de Tarefas, below a bar of the Ilha: Koema Comp keeps it out of the bar's
        // exclusive zone
        match bar.is_anchor(Edge::Top) {
            true => {
                window.set_anchor(Edge::Top, true);
                window.set_margin(Edge::Top, GAP);
            }
            false => {
                window.set_anchor(Edge::Bottom, true);
                window.set_margin(Edge::Bottom, start_menu::GAP);
            }
        }
        window.set_anchor(Edge::Left, true);
        // the content draws everything, as the bar does
        window.remove_css_class("background");
        content.add_css_class(class);
        window.set_child(Some(&content));

        let (_, width, _, _) = window.measure(gtk::Orientation::Horizontal, -1);
        // opens no taller than its monitor has room for
        let (_, height, _, _) = window.measure(gtk::Orientation::Vertical, width);
        window.set_default_size(width, height.min(room(&window)));
        let monitor_width = monitor.geometry().width();
        let left = match place {
            // every Painel floats, with room for its shadow, off the monitor's edges
            Place::Beside => {
                left_beside(widget, &bar, monitor_width, width).expect("the widget is in its bar")
            }
            Place::Monitor => {
                let at_left = super::LAYOUT.with_borrow(|(alignment, ..)| *alignment == Alignment::Left);
                start_menu::left_margin(monitor_width, width, at_left)
            }
        };
        window.set_margin(Edge::Left, left);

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
        // every Painel but the Menu Iniciar, which has its own place and its own search, has
        // controls to reach with the keyboard
        if place == Place::Beside {
            Self::keep_the_focus_ring(&window);
        }
        // a click outside, in a window or on the desktop, or the monitor gone: Koema Comp takes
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
        if let (Some(koema_comp), Some(surface)) = (&self.0.borrow().koema_comp, surface) {
            koema_comp.set_panel_origin(&surface, widget);
        }

        self.0.borrow_mut().shown = Some((widget.clone(), window.clone()));
        OPEN_FROM.set(Some(widget.downgrade()));
        Self::mark_open(widget, true);
        window.present();
        // the Avisos give way to a Painel of the Ilha
        crate::avisos::refresh();
    }
}
