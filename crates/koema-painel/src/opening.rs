//! The size the Painel de Configurações opens at: nine tenths of what the monitor leaves after
//! the Barra de Tarefas and the Ilha, so that some of the desktop shows all round, between a
//! smallest, which keeps the sidebar and the whole column of a page, and a largest, past which a
//! page only gets empty margins; as tall as the sidebar needs to show all its pages when the
//! monitor has the room for that. Koema Comp puts the window in the middle of the area of the monitor
//! it opens on, and cuts it to that area if the monitor is smaller than this assumes.

/// What a monitor keeps from the window's height, for the Barra de Tarefas and the Ilha's strip.
const KEPT_BELOW: i32 = 96;
/// What it keeps from the width, for a bar at a side.
const KEPT_BESIDE: i32 = 64;
/// What it opens at when there is no monitor to measure.
const FALLBACK: (i32, i32) = (1120, 760);
/// The sidebar (264 px) and the widest column of a page (720) with its margins, and past which a
/// page gets only empty margins.
const WIDTH: (i32, i32) = (1048, 1280);
/// What a page needs to show a few lines, and what it takes to show the whole sidebar.
const HEIGHT: (i32, i32) = (560, 960);
/// The title bar's height and the sidebar's padding, which the window's height has besides what
/// the sidebar's pages measure.
const TITLE_BAR: i32 = 72;
/// The window is as tall as the sidebar when that takes no more than this many hundredths of
/// what the monitor leaves.
const SIDEBAR_SHARE: i32 = 97;

/// The window's size, in pixels, on a monitor of `monitor` (width, height), with the sidebar's
/// pages measuring `sidebar` px in height.
pub fn size(monitor: Option<(i32, i32)>, sidebar: i32) -> (i32, i32) {
    let Some((width, height)) = monitor else {
        return FALLBACK;
    };
    let part = |room: i32, (least, most): (i32, i32)| (room * 9 / 10).clamp(least, most).min(room);
    let room = height - KEPT_BELOW;
    let mut tall = part(room, HEIGHT);
    // the sidebar whole, if the monitor has the room for it; else it scrolls
    let whole = sidebar + TITLE_BAR;
    if whole * 100 <= room * SIDEBAR_SHARE {
        tall = tall.max(whole);
    }
    (part(width - KEPT_BESIDE, WIDTH).max(1), tall.max(1))
}

/// Which of `monitors` (each its width and height) the compositor's `area` belongs to: what it
/// tells a window about to open as the most it may have, which is its monitor's area, less the
/// title bar when it draws one. So the monitor whose size is the nearest above the area's, in
/// both ways at once: the Barra de Tarefas and the Ilha take a few tens of pixels of its height
/// and the title bar some more, and none of its width. Two monitors that are almost the same
/// size are as good as each other for a window sized as a share of them. `None` when none is
/// as big as the area.
pub fn monitor_of(area: (i32, i32), monitors: &[(i32, i32)]) -> Option<usize> {
    monitors
        .iter()
        .enumerate()
        .filter(|(_, (width, height))| *width >= area.0 && *height >= area.1)
        .min_by_key(|(_, (width, height))| (width - area.0) + (height - area.1))
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The area the compositor tells a window it may have is its monitor's, less the bars: the
    /// window goes by the monitor that area is nearest to, whichever the list's order.
    #[test]
    fn the_monitor_is_the_one_the_area_the_compositor_gives_is_nearest_to() {
        let monitors = [(1920, 1080), (1366, 768), (1920, 1200)];
        // each one's area, with the Barra de Tarefas and the Ilha (96 px), and with no bars at
        // all, as a bare compositor tells it
        for (index, (width, height)) in monitors.into_iter().enumerate() {
            assert_eq!(monitor_of((width, height - 96), &monitors), Some(index));
            assert_eq!(monitor_of((width, height), &monitors), Some(index));
        }
        // with a title bar too (32 px), of the two that are as wide the taller one's area is as
        // near the shorter one: the window then goes by the smaller, never by a bigger monitor
        assert_eq!(monitor_of((1920, 1080 - 96 - 32), &monitors), Some(0));
        assert_eq!(monitor_of((1366, 768 - 96 - 32), &monitors), Some(1));
        assert_eq!(monitor_of((1920, 1200 - 96 - 32), &monitors), Some(0));
        // none as big: the window goes by what it would have gone by without the area
        assert_eq!(monitor_of((3840, 2000), &monitors), None);
        assert_eq!(monitor_of((800, 600), &[]), None);
        // the first of two the same size
        assert_eq!(monitor_of((1280, 704), &[(1280, 800), (1280, 800)]), Some(0));
    }

    /// What the sidebar's pages measure: 25 pages in five groups, and the search.
    const SIDEBAR: i32 = 897;

    /// The monitors the Painel is seen on, with what it opens at.
    #[test]
    fn the_size_follows_the_monitor() {
        for (monitor, window) in [
            ((1280, 800), (1094, 633)),
            ((1366, 768), (1171, 604)),
            // the sidebar, 969 px with the title bar, takes more than 97 hundredths of the 984
            // that a 1080 px monitor leaves: it scrolls
            ((1920, 1080), (1280, 885)),
            ((1920, 1200), (1280, 969)),
            ((2560, 1440), (1280, 969)),
            ((3840, 2160), (1280, 969)),
        ] {
            assert_eq!(size(Some(monitor), SIDEBAR), window, "on {monitor:?}");
        }
    }

    /// The sidebar makes the window taller only where the monitor leaves it room: 97 hundredths
    /// of what is left, as in a 1200 px monitor, and not in a 1080 px one.
    #[test]
    fn the_sidebar_sets_the_height_only_where_the_monitor_has_the_room() {
        assert_eq!(size(Some((1920, 1080)), SIDEBAR).1, 885);
        assert_eq!(size(Some((1920, 1200)), SIDEBAR).1, 969);
        // a sidebar that is taller than the window's tallest, in a monitor that has the room
        assert_eq!(size(Some((2560, 1440)), 1000).1, 1072);
        // a short sidebar changes nothing
        assert_eq!(size(Some((1920, 1080)), 100).1, 885);
    }

    /// Whatever the monitor, the window is no bigger than what it leaves for the bars.
    #[test]
    fn it_never_asks_for_more_than_the_monitor_leaves() {
        for monitor in [
            (800, 600),
            (1024, 768),
            (1280, 720),
            (1280, 800),
            (1366, 768),
            (1920, 1080),
        ] {
            let (width, height) = size(Some(monitor), SIDEBAR);
            assert!(width <= monitor.0 - KEPT_BESIDE, "{monitor:?}: {width}");
            assert!(height <= monitor.1 - KEPT_BELOW, "{monitor:?}: {height}");
        }
        assert_eq!(size(Some((800, 600)), SIDEBAR), (736, 504));
        // a monitor with nothing left: a window of a pixel, not a negative size
        assert_eq!(size(Some((32, 32)), SIDEBAR), (1, 1));
    }

    #[test]
    fn without_a_monitor_it_is_the_fixed_size() {
        assert_eq!(size(None, SIDEBAR), (1120, 760));
    }
}
