//! The Painéis: one open at a time in the whole session, next to the widget of the bar that
//! opened it. A widget stands for itself (`W`, the GTK widget in the shell); the Painel's
//! content is the view's.

/// Which widget's Painel is open, if any, after what the user does.
#[derive(Debug)]
pub struct Panels<W> {
    open: Option<W>,
}

impl<W> Default for Panels<W> {
    fn default() -> Self {
        Self { open: None }
    }
}

impl<W: PartialEq> Panels<W> {
    /// The widget whose Painel is open.
    pub fn open(&self) -> Option<&W> {
        self.open.as_ref()
    }

    /// A click on `widget`: opens its Painel, closing any other, or closes it if it is open.
    pub fn clicked(&mut self, widget: W) {
        self.open = (self.open.as_ref() != Some(&widget)).then_some(widget);
    }

    /// A press anywhere on a bar, `on` telling whether it landed on a widget: closes the
    /// Painel, unless the press is on its own widget, whose click then decides.
    pub fn pressed_on_bar(&mut self, on: impl Fn(&W) -> bool) {
        if !self.open.as_ref().is_some_and(on) {
            self.open = None;
        }
    }

    /// Esc, or the Painel lost the keyboard.
    pub fn close(&mut self) {
        self.open = None;
    }
}

/// How far from the monitor's left edge a bar `bar_width` wide starts: at the edge when anchored
/// to it, as the Barra de Tarefas and a bar of the Ilha as wide as the monitor are; in the
/// middle otherwise, where Koema Comp puts a bar of the Ilha as wide as its Widgets.
pub fn bar_left(monitor_width: i32, bar_width: i32, anchored_left: bool) -> i32 {
    match anchored_left {
        true => 0,
        // as Koema Comp puts it: each half rounded down, so a bar of an odd width is a pixel to the right
        false => monitor_width / 2 - bar_width / 2,
    }
}

/// How tall a Painel may be on a monitor `monitor_height` high with the Barra de Tarefas taking
/// `taskbar_height` at the bottom and the bars of the Ilha `island_height` at the top (none: 0):
/// what is left of the monitor, less `gap` above the Painel and below it.
pub fn max_height(monitor_height: i32, taskbar_height: i32, island_height: i32, gap: i32) -> i32 {
    monitor_height - taskbar_height - island_height - 2 * gap
}

/// How far from the monitor's left edge a Painel `width` wide goes, for the widget at `x` from
/// that edge, `widget_width` wide: centred on it, and inside the monitor.
pub fn left_margin(monitor_width: i32, place: (i32, i32), width: i32) -> i32 {
    left_margin_apart(monitor_width, place, width, 0)
}

/// How far from the monitor's edges a Painel stays, whether the Ilha or the Barra de Tarefas opened
/// it: its shadow has room there.
pub const EDGE: i32 = 12;

/// How far from the monitor's left edge a surface `width` wide goes to hang from the bar that
/// starts `bar_left` from it and is `bar_width` wide, for what it comes from at `place`: centred
/// on that, and no further than the ends of the bar, like a tab of it; centred on the bar when it
/// is not wider than the surface. Always `edge` px inside the monitor.
pub fn left_margin_under(
    monitor_width: i32,
    place: (i32, i32),
    width: i32,
    (bar_left, bar_width): (i32, i32),
    edge: i32,
) -> i32 {
    let under = match bar_width > width {
        true => {
            left_margin_apart(monitor_width, place, width, edge).clamp(bar_left, bar_left + bar_width - width)
        }
        false => bar_left + (bar_width - width) / 2,
    };
    under.min(monitor_width - width - edge).max(edge)
}

/// How wide an Aviso under a bar `bar_width` wide is: as wide as the bar, from `min` to its own
/// `max`. Under a bar narrower than `min` it is wider than the bar.
pub fn width_under(bar_width: i32, min: i32, max: i32) -> i32 {
    bar_width.clamp(min, max)
}

/// [`left_margin`] with the Painel `edge` px from both edges of the monitor, not on them.
pub fn left_margin_apart(monitor_width: i32, (x, widget_width): (i32, i32), width: i32, edge: i32) -> i32 {
    (x + widget_width / 2 - width / 2)
        .min(monitor_width - width - edge)
        .max(edge)
}
