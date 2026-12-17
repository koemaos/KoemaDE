//! What Koema Comp tells of the Tiling, through `koema_shell_v1` version 6: the layouts there are,
//! and the Tiling of each Área de Trabalho and of each window. Fed by the real source in
//! `src/koema_comp/`; generic over the handles of an Área (`A`) and of a window (`W`) so the tests
//! feed it plain values.

/// The Tiling of an Área de Trabalho.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaTiling {
    /// In Tiling, and not Flutuante.
    pub tiling: bool,
    /// The name of its layout, kept while it floats; empty where Tiling was never turned on.
    pub layout: String,
    /// One window of its layout is shown alone.
    pub monocle: bool,
}

/// A window's place in the Tiling of its Área de Trabalho.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowTiling {
    /// It floats on an Área in Tiling, out of the layout.
    pub floating: bool,
    /// Its Pilha: 0 for none, else a number the windows of the same Pilha of the same Área
    /// share.
    pub stack: u32,
    /// Its place in the Pilha, from 0.
    pub index: u32,
    /// It is the window of its Pilha that is shown.
    pub shown: bool,
}

/// What Koema Comp told, as of its last `tiling_done` and its last whole list of layouts.
#[derive(Debug)]
pub struct Told<A, W> {
    layouts: Vec<String>,
    layouts_being_told: Vec<String>,
    areas: Vec<(A, AreaTiling)>,
    windows: Vec<(W, WindowTiling)>,
    /// What was told since the last `tiling_done`.
    areas_being_told: Vec<(A, AreaTiling)>,
    windows_being_told: Vec<(W, WindowTiling)>,
}

impl<A, W> Default for Told<A, W> {
    fn default() -> Self {
        Self {
            layouts: Vec::new(),
            layouts_being_told: Vec::new(),
            areas: Vec::new(),
            windows: Vec::new(),
            areas_being_told: Vec::new(),
            windows_being_told: Vec::new(),
        }
    }
}

/// Puts `value` in `list` as `key`'s, in place of the one it had.
fn put<K: PartialEq, V>(list: &mut Vec<(K, V)>, key: K, value: V) {
    match list.iter_mut().find(|(k, _)| *k == key) {
        Some((_, old)) => *old = value,
        None => list.push((key, value)),
    }
}

impl<A: PartialEq, W: PartialEq> Told<A, W> {
    /// `tiling_layout`: one more layout of the list being told.
    pub fn tiling_layout(&mut self, name: String) {
        self.layouts_being_told.push(name);
    }

    /// `tiling_layouts_done`: the list told is whole, in place of the one before.
    pub fn tiling_layouts_done(&mut self) {
        self.layouts = std::mem::take(&mut self.layouts_being_told);
    }

    /// `workspace_tiling`, in force at the next `tiling_done`.
    pub fn workspace_tiling(&mut self, area: A, tiling: AreaTiling) {
        put(&mut self.areas_being_told, area, tiling);
    }

    /// `toplevel_tiling`, in force at the next `tiling_done`.
    pub fn toplevel_tiling(&mut self, window: W, tiling: WindowTiling) {
        put(&mut self.windows_being_told, window, tiling);
    }

    /// `tiling_done`: what was told since the last one is in force, all at once.
    pub fn tiling_done(&mut self) {
        for (area, tiling) in self.areas_being_told.drain(..) {
            put(&mut self.areas, area, tiling);
        }
        for (window, tiling) in self.windows_being_told.drain(..) {
            put(&mut self.windows, window, tiling);
        }
    }

    /// The Área de Trabalho `area` was removed.
    pub fn forget_area(&mut self, area: &A) {
        self.areas.retain(|(a, _)| a != area);
        self.areas_being_told.retain(|(a, _)| a != area);
    }

    /// The window `window` closed.
    pub fn forget_window(&mut self, window: &W) {
        self.windows.retain(|(w, _)| w != window);
        self.windows_being_told.retain(|(w, _)| w != window);
    }

    /// The layouts there are, in the order Koema Comp's shortcuts go through them: none before
    /// its first list, or from a Koema Comp that does not tell them.
    pub fn layouts(&self) -> &[String] {
        &self.layouts
    }

    /// The Tiling of `area`; `None` until Koema Comp told it.
    pub fn area(&self, area: &A) -> Option<&AreaTiling> {
        self.areas
            .iter()
            .find(|(a, _)| a == area)
            .map(|(_, tiling)| tiling)
    }

    /// Every Área de Trabalho Koema Comp told the Tiling of, with it.
    pub fn areas(&self) -> impl Iterator<Item = (&A, &AreaTiling)> {
        self.areas.iter().map(|(area, tiling)| (area, tiling))
    }
    /// The place of `window` in the Tiling; `None` until Koema Comp told it.
    pub fn window(&self, window: &W) -> Option<WindowTiling> {
        let told = self.windows.iter().find(|(w, _)| w == window);
        told.map(|(_, tiling)| *tiling)
    }
}

/// What the Ilha's Widget of the Tiling layout shows of the Área de Trabalho of its monitor: the
/// layout's name as the user reads it. `None`, not shown, for an Área that floats or that
/// Koema Comp told nothing of.
pub fn layout_shown(area: Option<&AreaTiling>) -> Option<String> {
    let area = area.filter(|area| area.tiling && !area.layout.is_empty())?;
    Some(koema_config::koema_comp::TilingLayout::label(&area.layout))
}

/// The layout `steps` after `current` in `layouts` (before it when negative), going round, as
/// Koema Comp's shortcuts go; the first for one that is not there. `None` with no list, and when
/// that is `current` itself.
pub fn layout_after<'a>(layouts: &'a [String], current: &str, steps: isize) -> Option<&'a str> {
    let at = layouts.iter().position(|name| name == current).unwrap_or(0);
    let to = (at as isize + steps).checked_rem_euclid(layouts.len() as isize)?;
    Some(layouts[to as usize].as_str()).filter(|name| *name != current)
}

/// The Pilha of `active`, for the Ilha's Widget: its windows among `of_its_area`, those of the
/// same Área de Trabalho (a Pilha's number means nothing across Áreas), in the Pilha's order,
/// each with whether it is the one shown. Empty, not shown, when `active` is in no Pilha.
pub fn stack<A: PartialEq, W: PartialEq + Clone>(
    told: &Told<A, W>,
    active: &W,
    of_its_area: &[W],
) -> Vec<(W, bool)> {
    let Some(stack) = told
        .window(active)
        .map(|tiling| tiling.stack)
        .filter(|stack| *stack != 0)
    else {
        return Vec::new();
    };
    let mut members: Vec<(u32, W, bool)> = of_its_area
        .iter()
        .filter_map(|window| {
            let tiling = told.window(window).filter(|tiling| tiling.stack == stack)?;
            Some((tiling.index, window.clone(), tiling.shown))
        })
        .collect();
    members.sort_by_key(|(index, ..)| *index);
    match members.len() {
        0 | 1 => Vec::new(),
        _ => members
            .into_iter()
            .map(|(_, window, shown)| (window, shown))
            .collect(),
    }
}

/// What the Ilha's control Widget shows: each button on or off, and whether it can be pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Control {
    /// Tiling in the Área de Trabalho of the monitor.
    pub tiling: bool,
    /// Its monóculo; `None`, not to be pressed, while it floats.
    pub monocle: Option<bool>,
    /// The active window floats out of the layout; `None`, not to be pressed, with no active
    /// window on the monitor or on an Área that floats.
    pub floating: Option<bool>,
}

/// The control of an Área de Trabalho as Koema Comp told it, with the active window of its
/// monitor, if any; `None`, not shown, before Koema Comp told the Área.
pub fn control(area: Option<&AreaTiling>, active: Option<WindowTiling>) -> Option<Control> {
    let area = area?;
    Some(Control {
        tiling: area.tiling,
        monocle: area.tiling.then_some(area.monocle),
        floating: active.filter(|_| area.tiling).map(|window| window.floating),
    })
}
