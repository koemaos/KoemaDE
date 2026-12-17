//! The short graph of the Painéis: the last samples of one or two figures as smooth lines over a
//! soft fill and a quiet grid, newest at the right edge. Where the points fall and how the curve
//! runs between them is plain arithmetic; [`Graph`] is the widget that draws it, in the colours
//! the Tema gives it.

use std::{cell::RefCell, rc::Rc, time::Duration};

use gtk4::{self as gtk, cairo, glib, prelude::*};
use koema_config::movement;

use super::HISTORY;

/// A point of the plot, in pixels from the top left of the drawing.
pub type Point = (f64, f64);

/// Where each of `values` (oldest first) falls in a drawing `width` by `height` px whose top is
/// `ceiling`: the newest at the right edge, the others one step to the left each, so that a window
/// of [`HISTORY`] samples fills the width and fewer samples fill the right part of it. A value
/// over the ceiling, or under zero, stays inside.
pub fn points(values: &[f64], ceiling: f64, width: f64, height: f64) -> Vec<Point> {
    let step = width / (HISTORY - 1) as f64;
    let last = values.len().saturating_sub(1) as f64;
    let ceiling = ceiling.max(f64::EPSILON);
    values
        .iter()
        .enumerate()
        .map(|(n, value)| {
            let x = width - (last - n as f64) * step;
            let y = height - (value / ceiling).clamp(0.0, 1.0) * height;
            (x, y)
        })
        .collect()
}

/// A cubic Bézier segment: its two control points and where it ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub first: Point,
    pub second: Point,
    pub to: Point,
}

/// The smooth curve through `points` (left to right), a segment for each pair. The slopes are
/// those of a monotone interpolation, so the curve never rises over the higher of two neighbours
/// or sinks under the lower one: a spike is round and a flat run is flat, with no overshoot to
/// draw under the axis.
pub fn curve(points: &[Point]) -> Vec<Segment> {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    let secant: Vec<f64> = points
        .windows(2)
        .map(|pair| (pair[1].1 - pair[0].1) / (pair[1].0 - pair[0].0).max(f64::EPSILON))
        .collect();
    let mut slope = vec![0.0; n];
    slope[0] = secant[0];
    slope[n - 1] = secant[n - 2];
    for i in 1..n - 1 {
        // a peak or a valley is flat; a slope is the harmonic mean of the two secants
        slope[i] = if secant[i - 1] * secant[i] <= 0.0 {
            0.0
        } else {
            2.0 * secant[i - 1] * secant[i] / (secant[i - 1] + secant[i])
        };
    }
    (0..n - 1)
        .map(|i| {
            let (a, b) = (points[i], points[i + 1]);
            let third = (b.0 - a.0) / 3.0;
            Segment {
                first: (a.0 + third, a.1 + slope[i] * third),
                second: (b.0 - third, b.1 - slope[i + 1] * third),
                to: b,
            }
        })
        .collect()
}

/// The fraction of the way (0 to 1) a `cubic-bezier(x1, y1, x2, y2)` has gone at the fraction `time`
/// of the time, found by bisection on its abscissa.
pub fn eased(time: f64, (x1, y1, x2, y2): movement::Bezier) -> f64 {
    let at =
        |t: f64, a: f64, b: f64| 3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t * t * b + t.powi(3);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        if at(middle, x1, x2) < time.clamp(0.0, 1.0) {
            low = middle;
        } else {
            high = middle;
        }
    }
    at((low + high) / 2.0, y1, y2)
}

/// What is drawn: one line for each series, over `ceiling`, with the line still to slide in.
#[derive(Default)]
struct Data {
    series: Vec<Vec<f64>>,
    ceiling: f64,
    /// How much of a step the lines are still to the right of where they will rest, 1 to 0.
    shift: f64,
    tick: Option<gtk::TickCallbackId>,
}

/// The graph: a drawing area and the nodes that carry the colours of its lines. The Tema colours
/// the grid with the `color` of `.usage-graph` and each line with the `color` of the class it is
/// given (`.usage-line-down`, ...), which the drawing reads as it draws.
#[derive(Clone)]
pub struct Graph {
    root: gtk::Overlay,
    area: gtk::DrawingArea,
    data: Rc<RefCell<Data>>,
}

impl Graph {
    /// A graph of `height` px with a line for each of `classes`, in order.
    pub fn new(classes: &[&'static str], height: i32) -> Self {
        let area = gtk::DrawingArea::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .hexpand(true)
            .content_height(height)
            .build();
        area.add_css_class("usage-graph");
        let root = gtk::Overlay::builder().child(&area).build();
        // nodes of no size that only carry a colour for the drawing to read
        let inks: Vec<gtk::Widget> = classes
            .iter()
            .map(|class| {
                let ink = gtk::Box::builder()
                    .can_target(false)
                    .can_focus(false)
                    .halign(gtk::Align::Start)
                    .valign(gtk::Align::Start)
                    .build();
                ink.add_css_class("usage-ink");
                ink.add_css_class(class);
                root.add_overlay(&ink);
                ink.upcast()
            })
            .collect();
        let data = Rc::new(RefCell::new(Data::default()));
        let shared = data.clone();
        area.set_draw_func(move |area, cairo, width, height| {
            let colours: Vec<_> = inks.iter().map(|ink| ink.color()).collect();
            draw(
                &shared.borrow(),
                area.color(),
                &colours,
                cairo,
                f64::from(width),
                f64::from(height),
            );
        });
        Self { root, area, data }
    }

    pub fn widget(&self) -> &gtk::Overlay {
        &self.root
    }

    /// Draws `series` (oldest first, one for each line) under a top of `ceiling`. A new sample
    /// slides in from the right, unless the person asked for less motion.
    pub fn set(&self, series: Vec<Vec<f64>>, ceiling: f64) {
        let slides = (self.data.borrow().series.iter().zip(&series))
            .any(|(before, now)| !before.is_empty() && now.len() >= before.len() && now != before)
            && self.area.is_mapped()
            && gtk::Settings::default().is_some_and(|settings| settings.is_gtk_enable_animations());
        {
            let mut data = self.data.borrow_mut();
            data.series = series;
            data.ceiling = ceiling;
            if !slides {
                data.shift = 0.0;
            }
        }
        if slides {
            self.slide();
        }
        self.area.queue_draw();
    }

    /// Moves the lines in over [`movement::SLOW`], on the frame clock, which stops when they rest.
    fn slide(&self) {
        let started = Rc::new(std::cell::Cell::new(None));
        let data = self.data.clone();
        if let Some(tick) = data.borrow_mut().tick.take() {
            tick.remove();
        }
        data.borrow_mut().shift = 1.0;
        let tick = self.area.add_tick_callback(move |area, clock| {
            let now = Duration::from_micros(clock.frame_time().max(0) as u64);
            let start = started.get().unwrap_or(now);
            started.set(Some(start));
            let time = (now.saturating_sub(start)).as_secs_f64() / movement::SLOW.as_secs_f64();
            let mut data = data.borrow_mut();
            data.shift = 1.0 - eased(time, movement::CURVE);
            area.queue_draw();
            if time >= 1.0 {
                data.shift = 0.0;
                data.tick = None;
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        self.data.borrow_mut().tick = Some(tick);
    }
}

/// The space the line keeps from the top and the bottom, so that its width is not cut at a peak.
const MARGIN: f64 = 3.0;
/// The width of a line.
const LINE: f64 = 1.5;
/// The lines of the grid between the bottom and the top, with them: five.
const ROWS: u32 = 4;
/// How much of the grid's colour the bottom line is drawn in, and the others: the grid is a
/// whisper under the lines.
const GRID_BOTTOM: f64 = 0.14;
const GRID_QUIET: f64 = 0.085;

fn rgba(colour: &gtk::gdk::RGBA, alpha: f64) -> (f64, f64, f64, f64) {
    (
        f64::from(colour.red()),
        f64::from(colour.green()),
        f64::from(colour.blue()),
        f64::from(colour.alpha()) * alpha,
    )
}

fn draw(
    data: &Data,
    grid: gtk::gdk::RGBA,
    colours: &[gtk::gdk::RGBA],
    cairo: &cairo::Context,
    width: f64,
    height: f64,
) {
    // the grid: hairlines on the pixel, the bottom one a little stronger than the others
    let (top, bottom) = (MARGIN, height - MARGIN);
    for row in 0..=ROWS {
        let y = (top + (bottom - top) * f64::from(row) / f64::from(ROWS)).round() + 0.5;
        let quiet = if row == ROWS { GRID_BOTTOM } else { GRID_QUIET };
        let (r, g, b, a) = rgba(&grid, quiet);
        cairo.set_source_rgba(r, g, b, a);
        cairo.set_line_width(1.0);
        cairo.move_to(0.0, y);
        cairo.line_to(width, y);
        let _ = cairo.stroke();
    }
    // the lines are clipped to the drawing: the one that slides in comes from outside it
    cairo.rectangle(0.0, 0.0, width, height);
    cairo.clip();
    let step = width / (HISTORY - 1) as f64;
    for (values, colour) in data.series.iter().zip(colours) {
        let mut points = points(values, data.ceiling, width, bottom - top);
        for point in &mut points {
            point.0 += data.shift * step;
            point.1 += top;
        }
        let Some(first) = points.first() else { continue };
        let segments = curve(&points);
        let path = |cairo: &cairo::Context| {
            cairo.move_to(first.0, first.1);
            for segment in &segments {
                cairo.curve_to(
                    segment.first.0,
                    segment.first.1,
                    segment.second.0,
                    segment.second.1,
                    segment.to.0,
                    segment.to.1,
                );
            }
        };
        if let Some(last) = points.last().filter(|_| points.len() > 1) {
            // the fill: the colour at the line, fading to nothing at the bottom
            path(cairo);
            cairo.line_to(last.0, bottom);
            cairo.line_to(first.0, bottom);
            cairo.close_path();
            let fade = cairo::LinearGradient::new(0.0, top, 0.0, bottom);
            let (r, g, b, a) = rgba(colour, 0.28);
            fade.add_color_stop_rgba(0.0, r, g, b, a);
            fade.add_color_stop_rgba(1.0, r, g, b, 0.0);
            let _ = cairo.set_source(&fade);
            let _ = cairo.fill();
        }
        path(cairo);
        let (r, g, b, a) = rgba(colour, 1.0);
        cairo.set_source_rgba(r, g, b, a);
        cairo.set_line_width(LINE);
        cairo.set_line_cap(cairo::LineCap::Round);
        cairo.set_line_join(cairo::LineJoin::Round);
        let _ = cairo.stroke();
    }
}
