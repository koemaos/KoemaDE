//! The preview on top of the Animações page: a Widget of the Ilha, and a Painel that grows from it,
//! holds open and goes back in, once, the way the compositor draws it, at the level and the speed
//! the files say. It plays when the page is shown, when the level or the speed is saved and when
//! asked; between plays nothing ticks. The shape at each instant is [`Demo::at`]: this only
//! draws it, so no compositor is needed.
//!
//! `KOEMA_MOTION_PREVIEW_AT` (ms), for the pictures the tests take: the preview is stopped at that
//! instant of its run and does not play.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::{
    Model,
    appearance::{AnimationLevel, Appearance},
    koema_comp::KoemaComp,
    movement::Growth,
};
use koema_painel::animations::Demo;

/// The stage's height, in pixels at a text scale of 1.
const HEIGHT: i32 = 152;
/// The Widget of the Ilha and the Painel at rest, in the same pixels.
const WIDGET: (f64, f64) = (112.0, 28.0);
const PANEL: (f64, f64) = (288.0, 92.0);
/// Between the stage's top and the Widget, and between the Widget and the Painel's place.
const TOP: f64 = 16.0;
const GAP: f64 = 10.0;
/// The Painel's radius, as the Ilha's Painéis have it, and the Widget's.
const PANEL_RADIUS: f64 = 12.0;

struct Preview {
    area: gtk::DrawingArea,
    caption: gtk::Label,
    dir: PathBuf,
    demo: Cell<Demo>,
    /// When the run began, by the frame clock, in µs; `None` before the first frame.
    started: Cell<Option<i64>>,
    /// How far into the run the preview is.
    elapsed: Cell<Duration>,
    ticking: RefCell<Option<gtk::TickCallbackId>>,
    /// Where it is held for a picture, instead of playing.
    frozen: Option<Duration>,
    reload_pending: Cell<bool>,
    monitors: RefCell<Vec<gio::FileMonitor>>,
}

/// Puts the preview on `column`, right after `after` (the page's head).
pub fn attach(column: &gtk::Box, after: &gtk::Widget, dir: &Path) {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let stage = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    stage.add_css_class("bar-stage");
    stage.add_css_class("bar-preview");
    stage.add_css_class("island-stage");
    stage.set_overflow(gtk::Overflow::Hidden);
    let area = gtk::DrawingArea::builder()
        .content_height(HEIGHT)
        .hexpand(true)
        .accessible_role(gtk::AccessibleRole::Img)
        .build();
    area.add_css_class("motion-stage");
    stage.append(&area);
    root.append(&stage);

    let under = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let caption = gtk::Label::builder().xalign(0.0).hexpand(true).wrap(true).build();
    caption.add_css_class("page-about");
    let again = gtk::Button::with_label(&gettext("Ver de novo"));
    again.set_valign(gtk::Align::Center);
    under.append(&caption);
    under.append(&again);
    root.append(&under);
    column.insert_child_after(&root, Some(after));

    let frozen = std::env::var("KOEMA_MOTION_PREVIEW_AT")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map(Duration::from_millis);
    let preview = Rc::new(Preview {
        area,
        caption,
        dir: dir.to_owned(),
        demo: Cell::new(Demo::of(dir)),
        started: Cell::new(None),
        elapsed: Cell::new(frozen.unwrap_or_default()),
        ticking: RefCell::default(),
        frozen,
        reload_pending: Cell::new(false),
        monitors: RefCell::default(),
    });
    preview.describe();
    preview.area.set_draw_func(glib::clone!(
        #[weak]
        preview,
        move |area, cr, width, height| preview.draw(area, cr, width, height)
    ));
    again.connect_clicked(glib::clone!(
        #[weak]
        preview,
        move |_| preview.play()
    ));
    // it plays whenever the page is shown: the page is a child of a stack, mapped each time
    preview.area.connect_map(glib::clone!(
        #[weak]
        preview,
        move |_| preview.play()
    ));
    preview.watch();
    // the handlers above hold it weakly: it lives as long as the page does
    root.connect_destroy(move |_| {
        let _ = &preview;
    });
}

impl Preview {
    /// What the preview says, to the eyes under it and to a screen reader on it.
    fn describe(&self) {
        let motion = self.demo.get().motion();
        let said = match motion.level {
            AnimationLevel::All => gettext(
                "Um Painel nasce de um Widget da Ilha, passa um pouco do tamanho, assenta e volta para dentro.",
            ),
            AnimationLevel::Reduced => {
                gettext("Um Painel nasce de um Widget da Ilha, sem passar do tamanho, e volta para dentro.")
            }
            AnimationLevel::Off => gettext("Um Painel aparece de uma vez, no lugar, e some de uma vez."),
        };
        self.caption.set_label(&said);
        self.area
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "{} {said}",
                gettext("Prévia das animações.")
            ))]);
    }

    /// Runs it once from the start; a run that is going on begins again.
    fn play(self: &Rc<Self>) {
        self.started.set(None);
        if self.frozen.is_some() {
            self.area.queue_draw();
            return;
        }
        self.elapsed.set(Duration::ZERO);
        self.area.queue_draw();
        if self.ticking.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = self.area.add_tick_callback(move |_, clock| {
            let Some(preview) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            let started = preview.started.get().unwrap_or(now);
            preview.started.set(Some(started));
            let elapsed = Duration::from_micros((now - started).max(0) as u64);
            let length = preview.demo.get().length();
            preview.elapsed.set(elapsed.min(length));
            preview.area.queue_draw();
            if elapsed >= length {
                // the run is over: no more frames until the next one
                preview.ticking.borrow_mut().take();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        *self.ticking.borrow_mut() = Some(id);
    }

    /// Reads the level and the speed again when the file is saved, and plays.
    fn watch(self: &Rc<Self>) {
        let files = [self.dir.join(Appearance::FILE), koema_config::file_in(&self.dir, KoemaComp::FILE)];
        let monitors = files
            .into_iter()
            .flat_map(koema_config::watched)
            .filter_map(|file| {
                let monitor = gio::File::for_path(file)
                    .monitor(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                    .ok()?;
                let weak = Rc::downgrade(self);
                monitor.connect_changed(move |_, _, _, _| {
                    let Some(preview) = weak.upgrade() else { return };
                    if preview.reload_pending.replace(true) {
                        return;
                    }
                    glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                        preview.reload_pending.set(false);
                        let demo = Demo::of(&preview.dir);
                        if demo != preview.demo.replace(demo) {
                            preview.describe();
                            preview.play();
                        }
                    });
                });
                Some(monitor)
            })
            .collect();
        *self.monitors.borrow_mut() = monitors;
    }

    fn draw(&self, area: &gtk::DrawingArea, cr: &gtk::cairo::Context, width: i32, _height: i32) {
        let growth = self.demo.get().at(self.elapsed.get());
        let width = f64::from(width);
        let panel = (PANEL.0.min(width - 48.0).max(WIDGET.0), PANEL.1);
        let widget = rect_centred(width / 2.0, TOP, WIDGET);
        let place = rect_centred(width / 2.0, TOP + WIDGET.1 + GAP, panel);
        let colour = |name: &str| named(area, name);
        let (card, border, text, dimmed) = (
            colour("koema_card"),
            colour("koema_border"),
            colour("koema_text"),
            colour("koema_dimmed"),
        );

        // the Widget of the Ilha, which stays where it is
        rounded(cr, widget, WIDGET.1 / 2.0);
        fill(cr, &card, 1.0);
        rounded(cr, widget, WIDGET.1 / 2.0);
        stroke(cr, &border, 1.0, 1.0);
        for dot in 0..3 {
            let (x, y) = (
                widget.0 + widget.2 / 2.0 + (f64::from(dot) - 1.0) * 14.0,
                widget.1 + widget.3 / 2.0,
            );
            cr.arc(x, y, 3.0, 0.0, std::f64::consts::TAU);
            fill(cr, &dimmed, 0.9);
        }

        // the Painel: from the Widget's size to its own, as the compositor mixes them
        let Growth {
            width: across,
            height: down,
        } = growth;
        if across <= 0.0 && down <= 0.0 {
            return;
        }
        let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
        let size = (mix(widget.2, place.2, across), mix(widget.3, place.3, down));
        let middle = mix(widget.0 + widget.2 / 2.0, place.0 + place.2 / 2.0, across);
        let top = mix(widget.1, place.1, down);
        let shape = (middle - size.0 / 2.0, top, size.0, size.1);
        let alpha = (across.min(1.0) / 0.3).clamp(0.0, 1.0);
        let radius = PANEL_RADIUS.min(shape.2 / 2.0).min(shape.3 / 2.0);
        // a soft shadow, down and out, as the Painéis have: a few layers, each fainter
        for (grow, drop, weight) in [(8.0, 8.0, 0.05), (4.0, 5.0, 0.07), (1.5, 2.0, 0.09)] {
            rounded(
                cr,
                (
                    shape.0 - grow,
                    shape.1 - grow + drop,
                    shape.2 + 2.0 * grow,
                    shape.3 + 2.0 * grow,
                ),
                radius + grow,
            );
            fill(cr, &gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 1.0), weight * alpha);
        }
        rounded(cr, shape, radius);
        fill(cr, &card, alpha);
        rounded(cr, shape, radius);
        stroke(cr, &border, 1.0, alpha);
        // its content, at its own size, hung from the shape's top edge and middle and cut by the
        // shape: the shape reveals it; only the bounce, a few percent, grows it with the shape
        cr.save().ok();
        rounded(cr, shape, radius);
        cr.clip();
        let content = (
            middle - shape.2.max(place.2) / 2.0,
            shape.1,
            shape.2.max(place.2),
            shape.3.max(place.3),
        );
        for (x, y, w, h, tint, weight) in [
            (0.07, 0.14, 0.34, 0.11, &text, 0.55),
            (0.07, 0.38, 0.86, 0.07, &dimmed, 0.45),
            (0.07, 0.54, 0.62, 0.07, &dimmed, 0.45),
            (0.07, 0.76, 0.26, 0.13, &colour("koema_accent"), 0.9),
        ] {
            rounded(
                cr,
                (
                    content.0 + x * content.2,
                    content.1 + y * content.3,
                    w * content.2,
                    h * content.3,
                ),
                (h * content.3 / 2.0).min(4.0),
            );
            fill(cr, tint, weight * alpha);
        }
        cr.restore().ok();
    }
}

/// A box of `size` with its top edge at `top` and its middle at `middle`.
fn rect_centred(middle: f64, top: f64, size: (f64, f64)) -> (f64, f64, f64, f64) {
    (middle - size.0 / 2.0, top, size.0, size.1)
}

/// The colour `name` of the style sheet (`@define-color`), or the text colour if it is not there.
#[allow(deprecated)]
fn named(area: &gtk::DrawingArea, name: &str) -> gtk::gdk::RGBA {
    area.style_context()
        .lookup_color(name)
        .unwrap_or_else(|| area.color())
}

fn rounded(cr: &gtk::cairo::Context, (x, y, w, h): (f64, f64, f64, f64), radius: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn fill(cr: &gtk::cairo::Context, colour: &gtk::gdk::RGBA, alpha: f64) {
    cr.set_source_rgba(
        f64::from(colour.red()),
        f64::from(colour.green()),
        f64::from(colour.blue()),
        f64::from(colour.alpha()) * alpha,
    );
    cr.fill().ok();
}

fn stroke(cr: &gtk::cairo::Context, colour: &gtk::gdk::RGBA, width: f64, alpha: f64) {
    cr.set_source_rgba(
        f64::from(colour.red()),
        f64::from(colour.green()),
        f64::from(colour.blue()),
        f64::from(colour.alpha()) * alpha,
    );
    cr.set_line_width(width);
    cr.stroke().ok();
}
