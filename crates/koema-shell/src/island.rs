//! The Ilha's bars on each monitor, as `island.toml` lists them ([`koema_config::island`]).
//! Koema Comp puts the surface made first nearest the edge, so the bars of a monitor are made
//! together, in the file's order, and made anew all together whenever one of them must be; a
//! change that keeps their names, order and widths is made on the surfaces there are.

use koema_config::{
    island::{Bar, Island},
    koema_comp::MonitorId,
};

/// The page of the Painel de Configurações that edits the Ilha: what "Editar a Ilha", in the menu
/// of a right click on a bar, opens.
pub const PAGE: &str = "island";

/// The bars of `island` on the monitor `id`, in the file's order: the first nearest the edge. A
/// bar with `monitors` goes on those it names, compared as the arrangement compares them, and on
/// none while `id` is not known: by its connector alone it could be the wrong monitor.
pub fn bars_on(island: &Island, id: Option<&MonitorId>) -> Vec<Bar> {
    (island.bars.iter())
        .filter(|bar| (bar.monitors.as_ref()).is_none_or(|named| id.is_some_and(|id| named.contains(id))))
        .cloned()
        .collect()
}

/// Whether the bars `shown` on a monitor must all be made anew to be the bars `wanted`: when one
/// comes, goes, moves or changes width. A bar whose Widgets change, all of them gone too, keeps
/// its surface and with it its place and its space.
pub fn remade(shown: &[Bar], wanted: &[Bar]) -> bool {
    let shape = |bars: &[Bar]| {
        bars.iter()
            .map(|bar| (bar.name.clone(), bar.position, bar.width))
            .collect::<Vec<_>>()
    };
    shape(shown) != shape(wanted)
}
