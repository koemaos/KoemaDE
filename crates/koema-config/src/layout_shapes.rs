//! The look of a Tiling layout: the piece each window of a sample gets, as fractions of the area
//! they share, drawn by the Koema Shell's layout picker and by the Painel de Configurações. It is
//! the arrangement Koema Comp makes with no gap, no margin and no moved edge, with the same cuts
//! (Koema Comp's own tests compare the two), so that a thumbnail is what the layout does and not a
//! picture of it.
use crate::koema_comp::{Column, TilingLayout};
/// How many windows a thumbnail shows: enough for every layout to show its shape (the grid is
/// two by two, the ultrawide's stack has a window in it).
pub const SAMPLE: usize = 4;
/// The piece of one window: its corner and its size, each from 0 to 1 of the area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
const WHOLE: Tile = Tile {
    x: 0.0,
    y: 0.0,
    w: 1.0,
    h: 1.0,
};
/// `count` pieces of `area` side by side, equal.
fn columns(area: Tile, count: usize) -> Vec<Tile> {
    (0..count)
        .map(|i| Tile {
            x: area.x + area.w * i as f64 / count as f64,
            w: area.w / count as f64,
            ..area
        })
        .collect()
}
/// `count` pieces of `area` one above the other, equal.
fn rows(area: Tile, count: usize) -> Vec<Tile> {
    (0..count)
        .map(|i| Tile {
            y: area.y + area.h * i as f64 / count as f64,
            h: area.h / count as f64,
            ..area
        })
        .collect()
}
/// How many windows each column of a custom layout has for `count` windows, and which one is
/// the primary (Koema Comp's rule: fewer windows than columns, one each).
fn custom_columns(columns: &[Column], count: usize) -> (Vec<usize>, Option<usize>) {
    let primary = columns.iter().position(|c| matches!(c, Column::Primary { .. }));
    let heights = if count < columns.len() {
        vec![1; count]
    } else {
        let mut left = count;
        let heights = columns.iter().map(|column| {
            let high = match *column {
                Column::Primary { .. } => 1,
                Column::Secondary { windows } => windows,
                Column::Rest => left,
            }
            .min(left);
            left -= high;
            high
        });
        heights.filter(|&high| high > 0).collect()
    };
    (heights.clone(), primary.filter(|&q| q < heights.len()))
}
/// The windows in each column of the grid: as many columns as the square root of `count`
/// rounded up, the first columns with fewer windows.
fn grid(count: usize) -> Vec<usize> {
    let wide = (1..).find(|c| c * c >= count).expect("a square is found");
    let mut left = count;
    (0..wide)
        .map(|column| {
            let high = left / (wide - column);
            left -= high;
            high
        })
        .collect()
}
/// The piece of each of `count` windows in `layout`, in the order of the Área de Trabalho's
/// list: the first is the Janela principal.
pub fn shapes(layout: &TilingLayout, count: usize) -> Vec<Tile> {
    if count == 0 {
        return Vec::new();
    }
    let by_columns = |heights: Vec<usize>, widths: Vec<f64>| {
        let mut x = 0.0;
        let mut tiles = Vec::new();
        for (count, w) in heights.into_iter().zip(widths) {
            tiles.extend(rows(Tile { x, w, ..WHOLE }, count));
            x += w;
        }
        tiles
    };
    match layout {
        TilingLayout::Bsp => {
            let mut left = WHOLE;
            (0..count)
                .map(|index| {
                    if index + 1 == count {
                        return left;
                    }
                    let mut taken = left;
                    if index % 2 == 0 {
                        taken.w = left.w / 2.0;
                        left.x += taken.w;
                        left.w -= taken.w;
                    } else {
                        taken.h = left.h / 2.0;
                        left.y += taken.h;
                        left.h -= taken.h;
                    }
                    taken
                })
                .collect()
        }
        TilingLayout::Columns => columns(WHOLE, count),
        TilingLayout::Rows => rows(WHOLE, count),
        TilingLayout::Custom(custom) => {
            let (heights, primary) = custom_columns(&custom.columns, count);
            let n = heights.len();
            let widths = match primary.filter(|_| n > 1) {
                Some(q) => {
                    let base = match custom.columns[q] {
                        Column::Primary { width: Some(width) } if count >= custom.columns.len() => {
                            f64::from(width) / 100.0
                        }
                        _ => 1.0 / n as f64,
                    };
                    let each = (1.0 - base) / (n - 1) as f64;
                    (0..n).map(|c| if c == q { base } else { each }).collect()
                }
                None => vec![1.0 / n as f64; n],
            };
            by_columns(heights, widths)
        }
        _ if count == 1 => vec![WHOLE],
        TilingLayout::VerticalStack => {
            let main = Tile { w: 0.5, ..WHOLE };
            let stack = Tile {
                x: 0.5,
                w: 0.5,
                ..WHOLE
            };
            std::iter::once(main).chain(rows(stack, count - 1)).collect()
        }
        TilingLayout::HorizontalStack => {
            let main = Tile { h: 0.5, ..WHOLE };
            let stack = Tile {
                y: 0.5,
                h: 0.5,
                ..WHOLE
            };
            std::iter::once(main).chain(columns(stack, count - 1)).collect()
        }
        // with two, the main one is on the right, half wide, and the second on the left
        TilingLayout::UltrawideVerticalStack if count == 2 => {
            vec![
                Tile {
                    x: 0.5,
                    w: 0.5,
                    ..WHOLE
                },
                Tile { w: 0.5, ..WHOLE },
            ]
        }
        TilingLayout::UltrawideVerticalStack => {
            let second = Tile { w: 0.25, ..WHOLE };
            let main = Tile {
                x: 0.25,
                w: 0.5,
                ..WHOLE
            };
            let stack = Tile {
                x: 0.75,
                w: 0.25,
                ..WHOLE
            };
            [main, second].into_iter().chain(rows(stack, count - 2)).collect()
        }
        TilingLayout::Grid => {
            let heights = grid(count);
            let n = heights.len();
            by_columns(heights, vec![1.0 / n as f64; n])
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn close(a: Tile, b: Tile) -> bool {
        [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)]
            .iter()
            .all(|(a, b)| (a - b).abs() < 1e-9)
    }
    #[test]
    fn the_seven_layouts_have_their_own_shape_for_four_windows() {
        let shape = |layout: TilingLayout| shapes(&layout, SAMPLE);
        let t = |x, y, w, h| Tile { x, y, w, h };
        let expected = [
            // half on the left, then the right half cut in two, the lower of those in two
            (
                TilingLayout::Bsp,
                vec![
                    t(0.0, 0.0, 0.5, 1.0),
                    t(0.5, 0.0, 0.5, 0.5),
                    t(0.5, 0.5, 0.25, 0.5),
                    t(0.75, 0.5, 0.25, 0.5),
                ],
            ),
            (
                TilingLayout::Columns,
                vec![
                    t(0.0, 0.0, 0.25, 1.0),
                    t(0.25, 0.0, 0.25, 1.0),
                    t(0.5, 0.0, 0.25, 1.0),
                    t(0.75, 0.0, 0.25, 1.0),
                ],
            ),
            (
                TilingLayout::Rows,
                vec![
                    t(0.0, 0.0, 1.0, 0.25),
                    t(0.0, 0.25, 1.0, 0.25),
                    t(0.0, 0.5, 1.0, 0.25),
                    t(0.0, 0.75, 1.0, 0.25),
                ],
            ),
            (
                TilingLayout::VerticalStack,
                vec![
                    t(0.0, 0.0, 0.5, 1.0),
                    t(0.5, 0.0, 0.5, 1.0 / 3.0),
                    t(0.5, 1.0 / 3.0, 0.5, 1.0 / 3.0),
                    t(0.5, 2.0 / 3.0, 0.5, 1.0 / 3.0),
                ],
            ),
            (
                TilingLayout::HorizontalStack,
                vec![
                    t(0.0, 0.0, 1.0, 0.5),
                    t(0.0, 0.5, 1.0 / 3.0, 0.5),
                    t(1.0 / 3.0, 0.5, 1.0 / 3.0, 0.5),
                    t(2.0 / 3.0, 0.5, 1.0 / 3.0, 0.5),
                ],
            ),
            (
                TilingLayout::UltrawideVerticalStack,
                vec![
                    t(0.25, 0.0, 0.5, 1.0),
                    t(0.0, 0.0, 0.25, 1.0),
                    t(0.75, 0.0, 0.25, 0.5),
                    t(0.75, 0.5, 0.25, 0.5),
                ],
            ),
            (
                TilingLayout::Grid,
                vec![
                    t(0.0, 0.0, 0.5, 0.5),
                    t(0.0, 0.5, 0.5, 0.5),
                    t(0.5, 0.0, 0.5, 0.5),
                    t(0.5, 0.5, 0.5, 0.5),
                ],
            ),
        ];
        for (layout, tiles) in expected {
            let name = layout.name().to_owned();
            let got = shape(layout);
            assert_eq!(got.len(), tiles.len(), "{name}");
            for (got, want) in got.iter().zip(&tiles) {
                assert!(close(*got, *want), "{name}: {got:?} is not {want:?}");
            }
        }
    }
    #[test]
    fn a_single_window_takes_the_whole_area_and_none_takes_nothing() {
        for (layout, _) in TilingLayout::VALUES {
            assert_eq!(shapes(&layout, 1), vec![WHOLE], "{}", layout.name());
            assert_eq!(shapes(&layout, 0), vec![], "{}", layout.name());
        }
    }
    #[test]
    fn the_pieces_fill_the_area_without_overlapping_for_every_count() {
        for (layout, _) in TilingLayout::VALUES {
            for count in 1..=9 {
                let tiles = shapes(&layout, count);
                assert_eq!(tiles.len(), count, "{} {count}", layout.name());
                let area: f64 = tiles.iter().map(|tile| tile.w * tile.h).sum();
                assert!((area - 1.0).abs() < 1e-9, "{} {count}: {area}", layout.name());
            }
        }
    }
    #[test]
    fn a_custom_layout_follows_its_columns() {
        let custom = TilingLayout::Custom(std::sync::Arc::new(crate::koema_comp::CustomLayout {
            name: "leitura".into(),
            columns: vec![
                Column::Primary { width: Some(40) },
                Column::Secondary { windows: 2 },
                Column::Rest,
            ],
        }));
        let tiles = shapes(&custom, 4);
        // the primary 40% wide and whole high, a column of two, then the rest (one window)
        assert!(close(
            tiles[0],
            Tile {
                x: 0.0,
                y: 0.0,
                w: 0.4,
                h: 1.0
            }
        ));
        assert!(close(
            tiles[1],
            Tile {
                x: 0.4,
                y: 0.0,
                w: 0.3,
                h: 0.5
            }
        ));
        assert!(close(
            tiles[2],
            Tile {
                x: 0.4,
                y: 0.5,
                w: 0.3,
                h: 0.5
            }
        ));
        assert!(close(
            tiles[3],
            Tile {
                x: 0.7,
                y: 0.0,
                w: 0.3,
                h: 1.0
            }
        ));
    }
}
