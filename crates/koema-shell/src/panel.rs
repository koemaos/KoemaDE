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
/// middle otherwise, where koemaWM puts a bar of the Ilha as wide as its Widgets.
pub fn bar_left(monitor_width: i32, bar_width: i32, anchored_left: bool) -> i32 {
    match anchored_left {
        true => 0,
        false => (monitor_width - bar_width) / 2,
    }
}

/// How far from the monitor's left edge a Painel `width` wide goes, for the widget at `x` from
/// that edge, `widget_width` wide: centred on it, and inside the monitor.
pub fn left_margin(monitor_width: i32, (x, widget_width): (i32, i32), width: i32) -> i32 {
    (x + widget_width / 2 - width / 2)
        .min(monitor_width - width)
        .max(0)
}
