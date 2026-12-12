//! The Monitores page's view over [`Monitors`]: the drawing a monitor is dragged in, a card of
//! controls per monitor and the bar that counts down to going back. What it shows, where a
//! monitor goes and what is written all come from the model.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_painel::{
    Lead,
    monitors::{
        Change, Fit, Monitors, Place, ROTATIONS, refresh_label, resolution_label, rotation_label,
        scale_label, scales,
    },
    query,
};

/// How often the countdown is looked at.
const TICK: Duration = Duration::from_millis(250);

struct View {
    monitors: RefCell<Monitors>,
    window: gtk::ApplicationWindow,
    notice: gtk::Label,
    open: gtk::Button,
    /// Takes this set's entry out of the file, for koemaWM's automatic arrangement.
    reset: gtk::Button,
    countdown: gtk::Box,
    seconds: gtk::Label,
    drawing: gtk::DrawingArea,
    cards: gtk::FlowBox,
    drag: Cell<Option<Drag>>,
    /// Where the monitor dragged would go now.
    dragged: Cell<Option<(i32, i32)>>,
    /// The monitor the arrow keys move.
    selected: Cell<usize>,
    ticking: Cell<bool>,
    reload_pending: Cell<bool>,
    /// koemaWM's last answer about the monitors, to see one plugged, unplugged or changed.
    seen: RefCell<Option<serde_json::Value>>,
    unanswered: query::Unanswered,
    file: RefCell<Vec<gio::FileMonitor>>,
}

/// The monitor dragged, its place when the drag began, and the drawing's fit then: the
/// drawing keeps its scale while a monitor moves.
#[derive(Clone, Copy)]
struct Drag {
    monitor: usize,
    from: (i32, i32),
    fit: Fit,
}

/// Puts the page on `column`; closing `window` while a change waits goes back.
pub fn attach(column: &gtk::Box, window: &gtk::ApplicationWindow, dir: &Path) {
    let view = Rc::new(View {
        monitors: RefCell::new(Monitors::read(dir, None, None)),
        window: window.clone(),
        notice: gtk::Label::builder().xalign(0.0).wrap(true).build(),
        open: gtk::Button::with_label(&gettext("Abrir o arquivo")),
        reset: gtk::Button::with_label(&gettext("Voltar ao padrão")),
        countdown: gtk::Box::new(gtk::Orientation::Horizontal, 12),
        seconds: gtk::Label::builder().xalign(0.0).hexpand(true).wrap(true).build(),
        drawing: gtk::DrawingArea::builder()
            .content_height(260)
            .hexpand(true)
            .focusable(true)
            .build(),
        cards: gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(2)
            .column_spacing(12)
            .row_spacing(12)
            .valign(gtk::Align::Start)
            .build(),
        drag: Cell::new(None),
        dragged: Cell::new(None),
        selected: Cell::new(0),
        ticking: Cell::new(false),
        reload_pending: Cell::new(false),
        seen: RefCell::default(),
        unanswered: query::Unanswered::default(),
        file: RefCell::default(),
    });
    view.build(column, dir);
    // the page is asked again each time it is shown: monitors may have come or gone
    column.connect_map(glib::clone!(
        #[weak]
        view,
        move |_| view.ask()
    ));
    // monitors plugged or changed while the page is open show without leaving it
    let weak = Rc::downgrade(&view);
    let page = column.downgrade();
    glib::timeout_add_seconds_local(2, move || {
        let (Some(view), Some(page)) = (weak.upgrade(), page.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if page.is_mapped() && view.monitors_changed() {
            view.ask();
        }
        glib::ControlFlow::Continue
    });
    window.connect_close_request(glib::clone!(
        #[strong]
        view,
        move |_| {
            if let Err(error) = view.monitors.borrow_mut().undo() {
                eprintln!(
                    "{} {error}",
                    gettext("Painel de Configurações: o arranjo anterior não foi gravado:")
                );
            }
            glib::Propagation::Proceed
        }
    ));
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box, dir: &Path) {
        let notice = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        notice.add_css_class("card");
        self.notice.set_hexpand(true);
        self.notice.add_css_class("card-why");
        notice.append(&self.notice);
        self.open.set_valign(gtk::Align::Center);
        notice.append(&self.open);
        self.open.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                let Some(Lead::File(file)) = view
                    .monitors
                    .borrow()
                    .dimmed
                    .as_ref()
                    .and_then(|dimmed| dimmed.leads_to.clone())
                else {
                    return;
                };
                crate::view::open_file(&view.window, &file);
            }
        ));
        column.append(&notice);

        self.countdown.add_css_class("card");
        self.countdown.append(&self.seconds);
        let keep = gtk::Button::with_label(&gettext("Manter"));
        keep.add_css_class("suggested-action");
        let undo = gtk::Button::with_label(&gettext("Desfazer"));
        for button in [&keep, &undo] {
            button.set_valign(gtk::Align::Center);
            self.countdown.append(button);
        }
        keep.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.monitors.borrow_mut().keep();
                view.show();
            }
        ));
        undo.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                let result = view.monitors.borrow_mut().undo();
                view.written(result);
            }
        ));
        column.append(&self.countdown);

        let how = gettext(
            "O arranjo dos monitores: arraste um monitor para junto de outro, ou escolha um com \
             Espaço e mova com as setas.",
        );
        self.drawing.set_tooltip_text(Some(&how));
        self.drawing
            .update_property(&[gtk::accessible::Property::Label(&how)]);
        self.drawing.set_draw_func(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |area, cr, width, height| view.draw(area, cr, width, height)
        ));
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, x, y| view.drag_begin(x, y)
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, dx, dy| {
                view.dragged.set(
                    view.dragged_to(dx, dy)
                        .and_then(|(monitor, x, y)| view.monitors.borrow().snap(monitor, x, y)),
                );
                view.drawing.queue_draw();
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, dx, dy| {
                let to = view.dragged_to(dx, dy).filter(|_| dx != 0.0 || dy != 0.0);
                view.drag.set(None);
                view.dragged.set(None);
                match to {
                    Some((monitor, x, y)) => view.apply(Change::Place { monitor, x, y }),
                    None => view.drawing.queue_draw(),
                }
            }
        ));
        self.drawing.add_controller(drag);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| view.key(key)
        ));
        self.drawing.add_controller(keys);
        let frame = gtk::Frame::builder().child(&self.drawing).build();
        frame.add_css_class("card");
        column.append(&frame);
        column.append(&self.cards);
        self.reset.set_halign(gtk::Align::Start);
        self.reset.set_tooltip_text(Some(&gettext(
            "Tira do arquivo o arranjo destes monitores: o koemaWM volta a arrumá-los sozinho.",
        )));
        self.reset.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                let result = view.monitors.borrow_mut().reset(Instant::now());
                view.written(result);
            }
        ));
        column.append(&self.reset);

        let file = dir.join(<koema_config::koemawm::Koemawm as koema_config::Model>::FILE);
        let monitors: Vec<_> = koema_config::watched(file)
            .into_iter()
            .filter_map(|file| {
                gio::File::for_path(file)
                    .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                    .ok()
            })
            .collect();
        for monitor in &monitors {
            let weak = Rc::downgrade(self);
            monitor.connect_changed(move |_, _, _, _| {
                let Some(view) = weak.upgrade() else { return };
                if !view.reload_pending.replace(true) {
                    let weak = weak.clone();
                    glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                        if let Some(view) = weak.upgrade() {
                            view.reload_pending.set(false);
                            view.ask();
                        }
                    });
                }
            });
        }
        *self.file.borrow_mut() = monitors;
    }

    /// Whether koemaWM's monitors are not what the page shows. Not while a list of a card is
    /// open: the cards made again would close it; the next look finds it.
    fn monitors_changed(&self) -> bool {
        let open = (self.cards.root().and_then(|root| root.focus())).is_some_and(|focus| {
            std::iter::successors(Some(focus), |w| w.parent()).any(|w| w.is::<gtk::Popover>())
        });
        let outputs = query::ask("outputs");
        !open && outputs.is_some() && outputs != *self.seen.borrow()
    }

    /// Asks koemaWM again and reads the file again.
    fn ask(self: &Rc<Self>) {
        let outputs = query::ask("outputs");
        *self.seen.borrow_mut() = outputs.clone();
        self.monitors
            .borrow_mut()
            .answered(query::ask("session"), outputs);
        self.show();
        let weak = Rc::downgrade(self);
        let answered = self.monitors.borrow().place != Place::Outside;
        self.unanswered.ask_again(answered, move || {
            if let Some(view) = weak.upgrade() {
                view.ask();
            }
        });
    }

    /// Shows the model as it is now.
    fn show(self: &Rc<Self>) {
        let monitors = self.monitors.borrow();
        let notice = match &monitors.dimmed {
            Some(dimmed) => Some(dimmed.why.clone()),
            None => monitors.notice(),
        };
        self.notice.set_label(notice.as_deref().unwrap_or_default());
        self.notice.parent().unwrap().set_visible(notice.is_some());
        self.open.set_visible(matches!(
            monitors.dimmed.as_ref().and_then(|d| d.leads_to.as_ref()),
            Some(Lead::File(_))
        ));
        let now = Instant::now();
        self.reset
            .set_sensitive(monitors.dimmed.is_none() && monitors.written());
        self.countdown.set_visible(monitors.seconds_left(now).is_some());
        self.show_seconds(&monitors, now);
        self.drawing
            .parent()
            .unwrap()
            .set_visible(!monitors.layout.is_empty());
        self.drawing.queue_draw();
        drop(monitors);
        self.show_cards();
    }

    fn show_seconds(&self, monitors: &Monitors, now: Instant) {
        if let Some(seconds) = monitors.seconds_left(now) {
            self.seconds.set_label(
                &gettext("Manter esta configuração? Sem resposta, a anterior volta em {n} s.")
                    .replace("{n}", &seconds.to_string()),
            );
        }
    }

    /// A card per monitor plugged in, made again from the model.
    fn show_cards(self: &Rc<Self>) {
        // the control with the keyboard, by its name, to give it back once made again
        let focused = (self.cards.root().and_then(|root| root.focus()))
            .and_then(|widget| {
                std::iter::successors(Some(widget), |w| w.parent())
                    .find(|w| w.widget_name().starts_with("monitor-"))
            })
            .map(|widget| widget.widget_name());
        self.cards.remove_all();
        let monitors = self.monitors.borrow();
        let changeable = monitors.dimmed.is_none();
        let fixed = monitors.fixed();
        for (index, screen) in monitors.layout.iter().enumerate() {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
            card.add_css_class("card");
            let on = gtk::Switch::builder()
                .active(screen.monitor.enabled)
                .valign(gtk::Align::Center)
                .build();
            crate::view::switch_keys(&on);
            let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let names = gtk::Box::new(gtk::Orientation::Vertical, 2);
            names.set_hexpand(true);
            let name = gtk::Label::builder().label(screen.name()).xalign(0.0).build();
            name.add_css_class("card-name");
            names.append(&name);
            let connector = gtk::Label::builder()
                .label(&screen.output.connector)
                .xalign(0.0)
                .build();
            connector.add_css_class("card-description");
            names.append(&connector);
            head.append(&names);
            on.update_property(&[gtk::accessible::Property::Label(&format!(
                "{} {}",
                gettext("Ligado:"),
                screen.name()
            ))]);
            head.append(&on);
            card.append(&head);
            let cannot_turn_off = match (screen.monitor.enabled, monitors.can_turn_off(index)) {
                (true, Err(why)) => Some(why),
                _ => None,
            };
            on.set_sensitive(changeable && !fixed && cannot_turn_off.is_none());
            let why = cannot_turn_off.or_else(|| monitors.lists_why(index));

            let mirrored = monitors.mirrored(index);
            let (width, height, refresh) = screen.mode();
            let resolutions = screen.resolutions();
            let rates = screen.refresh_rates();
            let all_scales = scales();
            let resolution = self.choice(
                &card,
                &gettext("Resolução"),
                resolutions.iter().map(|&size| resolution_label(size)).collect(),
                resolutions.iter().position(|&size| size == (width, height)),
                changeable && !fixed && screen.monitor.enabled,
            );
            let rate = self.choice(
                &card,
                &gettext("Taxa de atualização"),
                rates.iter().map(|&mhz| refresh_label(mhz)).collect(),
                rates.iter().position(|&mhz| mhz == refresh),
                changeable && !fixed && screen.monitor.enabled,
            );
            let scale = self.choice(
                &card,
                &gettext("Escala"),
                all_scales.iter().map(|&scale| scale_label(scale)).collect(),
                all_scales.iter().position(|&scale| scale == screen.monitor.scale),
                changeable && screen.monitor.enabled && mirrored.is_none(),
            );
            let rotation = self.choice(
                &card,
                &gettext("Rotação"),
                ROTATIONS.iter().map(|&degrees| rotation_label(degrees)).collect(),
                ROTATIONS
                    .iter()
                    .position(|&degrees| degrees == screen.monitor.rotation),
                changeable && !fixed && screen.monitor.enabled,
            );
            // "Não", then the monitors it can show the picture of
            let sources = monitors.mirror_choices(index);
            let mut names = vec![gettext("Não")];
            names.extend(sources.iter().map(|&source| {
                let other = &monitors.layout[source];
                format!("{} ({})", other.name(), other.output.connector)
            }));
            let mirror = self.choice(
                &card,
                &gettext("Espelhar"),
                names,
                Some(
                    mirrored
                        .and_then(|of| sources.iter().position(|&s| s == of))
                        .map_or(0, |p| p + 1),
                ),
                changeable && !fixed && (mirrored.is_some() || !sources.is_empty()),
            );
            if let Some(why) = why {
                let label = gtk::Label::builder().label(why).xalign(0.0).build();
                label.add_css_class("card-why");
                card.append(&label);
            }

            let weak = Rc::downgrade(self);
            on.connect_active_notify(move |on| {
                if let Some(view) = weak.upgrade() {
                    view.apply(Change::Enabled {
                        monitor: index,
                        on: on.is_active(),
                    });
                }
            });
            let weak = Rc::downgrade(self);
            resolution.connect_selected_notify(move |list| {
                if let (Some(view), Some(&(width, height))) =
                    (weak.upgrade(), resolutions.get(list.selected() as usize))
                {
                    view.apply(Change::Resolution {
                        monitor: index,
                        width,
                        height,
                    });
                }
            });
            let weak = Rc::downgrade(self);
            rate.connect_selected_notify(move |list| {
                if let (Some(view), Some(&mhz)) = (weak.upgrade(), rates.get(list.selected() as usize)) {
                    view.apply(Change::Refresh { monitor: index, mhz });
                }
            });
            let weak = Rc::downgrade(self);
            scale.connect_selected_notify(move |list| {
                if let (Some(view), Some(&scale)) = (weak.upgrade(), all_scales.get(list.selected() as usize))
                {
                    view.apply(Change::Scale {
                        monitor: index,
                        scale,
                    });
                }
            });
            let weak = Rc::downgrade(self);
            rotation.connect_selected_notify(move |list| {
                if let (Some(view), Some(&rotation)) =
                    (weak.upgrade(), ROTATIONS.get(list.selected() as usize))
                {
                    view.apply(Change::Rotation {
                        monitor: index,
                        rotation,
                    });
                }
            });
            let weak = Rc::downgrade(self);
            mirror.connect_selected_notify(move |list| {
                let selected = list.selected();
                if let (Some(view), true) = (weak.upgrade(), selected != gtk::INVALID_LIST_POSITION) {
                    let of = (selected as usize)
                        .checked_sub(1)
                        .and_then(|i| sources.get(i).copied());
                    view.apply(Change::Mirror { monitor: index, of });
                }
            });
            for (kind, control) in [
                ("on", on.upcast_ref::<gtk::Widget>()),
                ("resolution", resolution.upcast_ref()),
                ("rate", rate.upcast_ref()),
                ("scale", scale.upcast_ref()),
                ("rotation", rotation.upcast_ref()),
                ("mirror", mirror.upcast_ref()),
            ] {
                control.set_widget_name(&format!("monitor-{index}-{kind}"));
            }
            let child = gtk::FlowBoxChild::builder()
                .child(&card)
                .focusable(false)
                .valign(gtk::Align::Start)
                .build();
            self.cards.append(&child);
        }
        if let Some(widget) = focused.and_then(|name| named(self.cards.upcast_ref(), &name)) {
            widget.grab_focus();
        }
    }

    /// A line of `card` with `name` and a list of `labels`, `selected` chosen.
    fn choice(
        &self,
        card: &gtk::Box,
        name: &str,
        labels: Vec<String>,
        selected: Option<usize>,
        sensitive: bool,
    ) -> gtk::DropDown {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let label = gtk::Label::builder()
            .label(name)
            .xalign(0.0)
            .hexpand(true)
            .build();
        line.append(&label);
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let list = gtk::DropDown::from_strings(&labels);
        list.set_selected(selected.map_or(gtk::INVALID_LIST_POSITION, |s| s as u32));
        list.set_sensitive(sensitive);
        list.update_property(&[gtk::accessible::Property::Label(name)]);
        line.append(&list);
        card.append(&line);
        list
    }

    /// Gives the model a change and shows what it wrote.
    fn apply(self: &Rc<Self>, change: Change) {
        let result = self.monitors.borrow_mut().change(change, Instant::now());
        self.written(result);
    }

    /// Shows the model after it wrote, or why it could not; and counts down while a change
    /// waits.
    fn written(self: &Rc<Self>, result: Result<(), koema_config::FileError>) {
        if let Err(error) = result {
            // shortcut: only logged; the page shown again puts the control back, and an error
            // in the file dims the page. Show it on the page if a failed write is ever reported
            eprintln!(
                "{} {error}",
                gettext("Painel de Configurações: o arranjo não foi gravado:")
            );
        }
        // not inside the handler of a widget the cards made again would take away
        let view = self.clone();
        glib::idle_add_local_once(move || view.show());
        if self.ticking.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || {
            let Some(view) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let now = Instant::now();
            let went_back = view.monitors.borrow_mut().tick(now);
            match went_back {
                Ok(true) | Err(_) => view.show(),
                Ok(false) => view.show_seconds(&view.monitors.borrow(), now),
            }
            if let Err(error) = went_back {
                eprintln!(
                    "{} {error}",
                    gettext("Painel de Configurações: o arranjo anterior não foi gravado:")
                );
            }
            let waiting = view.monitors.borrow().seconds_left(now).is_some();
            view.ticking.set(waiting);
            match waiting {
                true => glib::ControlFlow::Continue,
                false => glib::ControlFlow::Break,
            }
        });
    }

    fn draw(&self, area: &gtk::DrawingArea, cr: &gtk::cairo::Context, width: i32, height: i32) {
        let mut monitors = self.monitors.borrow().clone();
        let fit = match (self.drag.get(), self.dragged.get()) {
            (Some(drag), Some(at)) => {
                let screen = &mut monitors.layout[drag.monitor].monitor;
                (screen.x, screen.y) = at;
                drag.fit
            }
            (Some(drag), None) => drag.fit,
            _ => monitors.fit(f64::from(width), f64::from(height)),
        };
        let color = area.color();
        let (r, g, b) = (
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
        );
        let moving = self.drag.get().map(|drag| drag.monitor);
        let focused = area.has_focus().then(|| self.selected.get());
        cr.set_font_size(13.0);
        for drawn in monitors.drawn(&fit) {
            let lit = Some(drawn.monitor) == moving || Some(drawn.monitor) == focused;
            cr.save().ok();
            cr.rectangle(
                drawn.x + 1.0,
                drawn.y + 1.0,
                drawn.width - 2.0,
                drawn.height - 2.0,
            );
            // a mirror is dimmed: it is drawn over its source
            cr.set_source_rgba(
                r,
                g,
                b,
                if drawn.mirror {
                    0.04
                } else if lit {
                    0.25
                } else {
                    0.1
                },
            );
            cr.fill_preserve().ok();
            cr.set_source_rgba(
                r,
                g,
                b,
                if drawn.mirror {
                    0.3
                } else if lit {
                    0.9
                } else {
                    0.5
                },
            );
            cr.set_line_width(2.0);
            cr.stroke_preserve().ok();
            cr.clip();
            cr.set_source_rgba(r, g, b, 1.0);
            // a mirror is a tenth in from its source's top (see `Monitors::drawn`): its lines go
            // below the source's two, not over them
            let (top, first) = match drawn.mirror {
                true => (drawn.y - drawn.height / 8.0, 2.0),
                false => (drawn.y, 0.0),
            };
            for (line, text) in [&drawn.name, &drawn.resolution].into_iter().enumerate() {
                cr.move_to(drawn.x + 10.0, top + 22.0 + 18.0 * (first + line as f64));
                cr.show_text(text).ok();
            }
            cr.restore().ok();
        }
    }

    fn drag_begin(&self, x: f64, y: f64) {
        let monitors = self.monitors.borrow();
        if monitors.dimmed.is_some() || monitors.fixed() {
            return;
        }
        let fit = monitors.fit(f64::from(self.drawing.width()), f64::from(self.drawing.height()));
        if let Some(monitor) = monitors.hit(&fit, x, y) {
            let screen = &monitors.layout[monitor].monitor;
            self.drag.set(Some(Drag {
                monitor,
                from: (screen.x, screen.y),
                fit,
            }));
            self.selected.set(monitor);
            // the arrow keys move the monitor clicked
            self.drawing.grab_focus();
        }
    }

    /// The monitor dragged and where to, in logical pixels, `dx` and `dy` from where it began.
    fn dragged_to(&self, dx: f64, dy: f64) -> Option<(usize, i32, i32)> {
        let Drag {
            monitor,
            from: (x, y),
            fit,
        } = self.drag.get()?;
        let step = |d: f64| (d / fit.factor).round() as i32;
        Some((monitor, x + step(dx), y + step(dy)))
    }

    /// Space chooses the next monitor on; an arrow moves it by its own size that way, and the
    /// snap puts it against the others.
    fn key(self: &Rc<Self>, key: gtk::gdk::Key) -> glib::Propagation {
        let monitors = self.monitors.borrow();
        let on: Vec<usize> = (0..monitors.layout.len())
            .filter(|&index| {
                monitors.layout[index].monitor.enabled && monitors.layout[index].monitor.mirror.is_none()
            })
            .collect();
        let Some(&first) = on.first() else {
            return glib::Propagation::Proceed;
        };
        let selected = Some(self.selected.get())
            .filter(|index| on.contains(index))
            .unwrap_or(first);
        let (dx, dy) = match key {
            gtk::gdk::Key::space => {
                let next = on.iter().position(|&index| index == selected).unwrap_or(0) + 1;
                self.selected.set(on[next % on.len()]);
                self.drawing.queue_draw();
                return glib::Propagation::Stop;
            }
            gtk::gdk::Key::Left => (-1, 0),
            gtk::gdk::Key::Right => (1, 0),
            gtk::gdk::Key::Up => (0, -1),
            gtk::gdk::Key::Down => (0, 1),
            _ => return glib::Propagation::Proceed,
        };
        let screen = &monitors.layout[selected];
        let (width, height) = screen.size();
        let change = Change::Place {
            monitor: selected,
            x: screen.monitor.x + dx * width,
            y: screen.monitor.y + dy * height,
        };
        drop(monitors);
        self.selected.set(selected);
        self.apply(change);
        glib::Propagation::Stop
    }
}

/// The widget named `name`, `widget` or one under it.
fn named(widget: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if widget.widget_name() == name {
        return Some(widget.clone());
    }
    std::iter::successors(widget.first_child(), |w| w.next_sibling()).find_map(|child| named(&child, name))
}
