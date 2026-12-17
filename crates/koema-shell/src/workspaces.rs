//! The Áreas de Trabalho, for the open apps: the Koema protocol tells the Área of each window
//! and Koema Comp's Área list (`ext-workspace`) which Área each monitor shows; tests pass plain lists.
//! And for the Ilha's Widget, each monitor's Áreas in order, from the Área list alone.

use crate::apps::Window;

/// The windows on a visible Área de Trabalho, minimised ones included, in their order. `areas`
/// pairs a window with its Área (`A` tells Áreas apart), `visible` names the Áreas shown. A
/// window not told its Área yet is left out. Each Área is on one monitor, so the windows on one
/// monitor are those of the Área it shows.
pub fn on_visible_areas<H: PartialEq, M, A: PartialEq>(
    windows: Vec<Window<H, M>>,
    areas: &[(H, A)],
    visible: &[A],
) -> Vec<Window<H, M>> {
    let shown = |window: &Window<H, M>| {
        let area = areas.iter().find(|(handle, _)| *handle == window.handle);
        area.is_some_and(|(_, area)| visible.contains(area))
    };
    windows.into_iter().filter(shown).collect()
}

/// Which of `areas` (each with whether it is the one shown) are hidden and have a window that asks
/// for the user's attention, each in its place: the Área shown has its windows' buttons on the
/// bar, and there the request is told. `of_windows` pairs a window with its Área, and `asking`
/// names the windows that ask.
pub fn areas_asking<H: PartialEq, A: PartialEq>(
    areas: &[(A, bool)],
    of_windows: &[(H, A)],
    asking: &[H],
) -> Vec<bool> {
    let asks = |area: &A| {
        of_windows
            .iter()
            .any(|(window, of)| of == area && asking.contains(window))
    };
    areas.iter().map(|(area, shown)| !shown && asks(area)).collect()
}

/// An Área de Trabalho as Koema Comp's Área list tells it; `A` tells Áreas apart, `M` monitors.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed<A, M> {
    pub area: A,
    /// The monitors of its group: Koema Comp gives each monitor a group of its own, and an Área
    /// kept with no monitor is in none.
    pub monitors: Vec<M>,
    /// Its place among its monitor's Áreas, from 0.
    pub place: u32,
    pub visible: bool,
}

/// What the Ilha's Widget of the Áreas de Trabalho shows on `monitor`: its Áreas in their
/// places, each with whether it is the visible one. The list tells them in the order they were
/// made, which is not their order once one is made between two others.
pub fn on_monitor<A: Clone, M: PartialEq>(listed: &[Listed<A, M>], monitor: &M) -> Vec<(A, bool)> {
    let mut on: Vec<_> = listed.iter().filter(|l| l.monitors.contains(monitor)).collect();
    on.sort_by_key(|l| l.place);
    on.into_iter().map(|l| (l.area.clone(), l.visible)).collect()
}
