//! Where a Tiling layout puts the windows: pure functions from how many windows there are and
//! the area they share to one rectangle each, in the order of the Área de Trabalho's list.
//! Nothing here knows a window or the compositor. The behaviour is Komorebi's, described in its public
//! documentation; no code of it is here (ADR 0003).

use std::sync::Arc;

pub use koema_config::koema_comp::{Column, CustomLayout, TilingLayout};

/// A rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// The layout `step` places after `layout` in the order of [`TilingLayout::VALUES`] and then
/// of `custom`, those of `layouts/` (before it when negative), going round.
pub fn cycle(layout: &TilingLayout, custom: &[Arc<CustomLayout>], step: isize) -> TilingLayout {
    let builtin = TilingLayout::VALUES.into_iter().map(|(l, _)| l);
    let values: Vec<_> = builtin
        .chain(custom.iter().cloned().map(TilingLayout::Custom))
        .collect();
    // by name: one whose file changed is the same layout; one gone starts from the first
    let index = values.iter().position(|l| l.name() == layout.name()).unwrap_or(0);
    values[(index as isize + step).rem_euclid(values.len() as isize) as usize].clone()
}

/// The rectangle of each of `count` windows in `layout`, in the order of the list, with the
/// edges moved as `resized` says for each place of the list (see [`resize`]); the grid ignores
/// them. Moves made with fewer windows stop where a window would get under a tenth of the
/// area, or under its size without them when that is less.
pub fn arrange(layout: &TilingLayout, area: Rect, count: usize, resized: &[[i32; 4]]) -> Vec<Rect> {
    place(layout, area, count, resized, Some((area.w / 10, area.h / 10)))
}

/// [`arrange`], each piece a move cuts kept at least `least` (wide, high) or its size without
/// the moves when that is less; with `None`, each cut goes where the moves say, even past the
/// next one, as [`resize`] measures them.
fn place(
    layout: &TilingLayout,
    area: Rect,
    count: usize,
    resized: &[[i32; 4]],
    least: Option<(i32, i32)>,
) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let (wide, high) = (least.map(|least| least.0), least.map(|least| least.1));
    let moved = |index: usize, side: Direction| moved(layout, count, resized, index, side);
    let columns =
        |area: Rect, pieces: Vec<(i32, i32)>| pieces.into_iter().map(move |(x, w)| Rect { x, w, ..area });
    let rows =
        |area: Rect, pieces: Vec<(i32, i32)>| pieces.into_iter().map(move |(y, h)| Rect { y, h, ..area });
    use Direction::*;
    match layout {
        TilingLayout::Bsp => bsp(area, count, least, moved),
        TilingLayout::Columns => {
            columns(area, equal(area.x, area.w, count, wide, |i| moved(i, Right))).collect()
        }
        TilingLayout::Rows => rows(area, equal(area.y, area.h, count, high, |i| moved(i, Down))).collect(),
        TilingLayout::Custom(custom) => {
            let (heights, primary) = custom_columns(&custom.columns, count);
            let n = heights.len();
            let pieces = match primary.filter(|_| n > 1) {
                Some(q) => {
                    // the file's share only with a window in each column, as in Komorebi
                    let base = match custom.columns[q] {
                        Column::Primary { width: Some(width) } if count >= custom.columns.len() => {
                            area.w * width as i32 / 100
                        }
                        _ => area.w / n as i32,
                    };
                    // the resizes, one number for the primary's width (see `resize`)
                    let others = n as i32 - 1;
                    let mut width = base + resized.first().map_or(0, |edges| edges[Right as usize]) / 2;
                    if let Some(wide) = wide {
                        let least = wide.min((area.w - base) / others);
                        width = width.clamp(wide.min(base), area.w - others * least);
                    }
                    let each = (area.w - width) / others;
                    let widths = (0..n - 1).map(|c| if c == q { width } else { each });
                    let cuts: Vec<_> = widths
                        .scan(0, |x, w| {
                            *x += w;
                            Some(*x)
                        })
                        .collect();
                    cut(area.x, area.w, None, &cuts)
                }
                None => equal(area.x, area.w, n, None, |_| 0),
            };
            columns(area, pieces)
                .zip(heights)
                .flat_map(|(area, count)| rows(area, equal(area.y, area.h, count, None, |_| 0)))
                .collect()
        }
        _ if count == 1 => vec![area],
        TilingLayout::VerticalStack => {
            let [main, stack]: [Rect; 2] =
                columns(area, cut(area.x, area.w, wide, &[area.w / 2 + moved(0, Right)]))
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
            let stack = rows(
                stack,
                equal(area.y, area.h, count - 1, high, |i| moved(i + 1, Down)),
            );
            std::iter::once(main).chain(stack).collect()
        }
        TilingLayout::HorizontalStack => {
            let [main, stack]: [Rect; 2] =
                rows(area, cut(area.y, area.h, high, &[area.h / 2 + moved(0, Down)]))
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
            let stack = columns(
                stack,
                equal(area.x, area.w, count - 1, wide, |i| moved(i + 1, Right)),
            );
            std::iter::once(main).chain(stack).collect()
        }
        // with two the main one is on the right, half wide, and the second on the left
        TilingLayout::UltrawideVerticalStack if count == 2 => {
            let [second, main]: [Rect; 2] = columns(
                area,
                cut(area.x, area.w, wide, &[area.w - area.w / 2 + moved(1, Right)]),
            )
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
            vec![main, second]
        }
        // a quarter on the left for the second, half in the middle for the main one, the rest
        // for the others
        TilingLayout::UltrawideVerticalStack => {
            let [second, main, stack]: [Rect; 3] = columns(
                area,
                cut(
                    area.x,
                    area.w,
                    wide,
                    &[
                        area.w / 4 + moved(1, Right),
                        area.w / 4 + area.w / 2 + moved(0, Right),
                    ],
                ),
            )
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
            let stack = rows(
                stack,
                equal(area.y, area.h, count - 2, high, |i| moved(i + 2, Down)),
            );
            [main, second].into_iter().chain(stack).collect()
        }
        TilingLayout::Grid => {
            let heights = grid(count);
            columns(area, equal(area.x, area.w, heights.len(), None, |_| 0))
                .zip(heights)
                .flat_map(|(area, count)| rows(area, equal(area.y, area.h, count, None, |_| 0)))
                .collect()
        }
    }
}

/// A direction on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

impl Direction {
    fn opposite(self) -> Self {
        match self {
            Direction::Left => Direction::Right,
            Direction::Down => Direction::Up,
            Direction::Up => Direction::Down,
            Direction::Right => Direction::Left,
        }
    }
}

/// The window next to window `index` of `count` in `direction`: a rule on the places in the
/// list for each layout, as in the note's table, not the rectangles on screen; across the
/// grid's columns, the one overlapping it the most.
pub fn neighbour(layout: &TilingLayout, count: usize, index: usize, direction: Direction) -> Option<usize> {
    use Direction::*;
    use TilingLayout::*;
    if count < 2 || index >= count {
        return None;
    }
    let i = index;
    let even = i.is_multiple_of(2);
    let to = match (layout, direction) {
        (Bsp, Left) => i.checked_sub(if even { 2 } else { 1 }),
        (Bsp, Up) => i.checked_sub(if even { 1 } else { 2 }),
        // the split each one makes is to its right when even, below it when odd
        (Bsp, Right) if even => Some(i + 1),
        (Bsp, Down) if !even => Some(i + 1),
        (Columns, Left) | (Rows, Up) => i.checked_sub(1),
        (Columns, Right) | (Rows, Down) => Some(i + 1),
        // from the main one into the stack always lands on its first
        (VerticalStack, Left) | (HorizontalStack, Up) if i >= 1 => Some(0),
        (VerticalStack, Right) | (HorizontalStack, Down) if i == 0 => Some(1),
        (VerticalStack, Up) | (HorizontalStack, Left) if i >= 2 => Some(i - 1),
        (VerticalStack, Down) | (HorizontalStack, Right) if i >= 1 => Some(i + 1),
        (UltrawideVerticalStack, Left) if i != 1 => Some(if i == 0 { 1 } else { 0 }),
        (UltrawideVerticalStack, Right) if i <= 1 => Some(if i == 0 { 2 } else { 0 }),
        (UltrawideVerticalStack, Up) if i >= 3 => Some(i - 1),
        (UltrawideVerticalStack, Down) if i >= 2 => Some(i + 1),
        // in columns of a custom layout, as note 01 (§8) says: across, to the first window of the
        // column beside
        (Grid | Custom(_), _) => {
            let heights = match layout {
                Custom(custom) => custom_columns(&custom.columns, count).0,
                _ => grid(count),
            };
            let (starts, column, row) = column_of(&heights, i);
            // in the grid, the window of the column beside overlapping this one the most, the
            // first on a tie; row r of a column of h spans r/h to (r + 1)/h of the height, here
            // times both heights
            let beside = |to: usize| {
                if let Custom(_) = layout {
                    return starts[to];
                }
                let (high, there) = (heights[column], heights[to]);
                let overlap = |r: usize| {
                    ((row + 1) * there)
                        .min((r + 1) * high)
                        .saturating_sub((row * there).max(r * high))
                };
                // `max_by_key` keeps the last of equals: reversed, that is the first
                starts[to] + (0..there).rev().max_by_key(|&r| overlap(r)).unwrap()
            };
            match direction {
                Up => row.checked_sub(1).map(|_| i - 1),
                Down => (row + 1 < heights[column]).then_some(i + 1),
                Left => column.checked_sub(1).map(beside),
                Right => (column + 1 < heights.len()).then(|| beside(column + 1)),
            }
        }
        _ => None,
    };
    to.filter(|&to| to < count)
}

/// One press of a resize shortcut moves an edge half of it, in pixels, as in Komorebi; in BSP
/// the split's proportion of it, which is a half too.
pub const RESIZE_STEP: i32 = 50;

/// Moves the `side` edge of window `index` of `count` by `step` outward (inward when
/// negative) in `resized`, the moves of each place of the list, by edge in the order of
/// [`Direction`]. Only an edge that [`moves`] moves; in a custom layout it is the primary
/// column's width that moves, kept as the first place's right edge. It moves as much of `step`
/// as leaves every window at least a tenth of the area wide and high, or no smaller than it
/// was when it already was less.
pub fn resize(
    layout: &TilingLayout,
    area: Rect,
    count: usize,
    resized: &mut Vec<[i32; 4]>,
    index: usize,
    side: Direction,
    step: i32,
) {
    let (index, side, step) = match layout {
        TilingLayout::Custom(custom) => match primary_side(&custom.columns, count, index, side) {
            Some(sign) => (0, Direction::Right, sign * step),
            None => return,
        },
        _ if !moves(layout, count, index, side) => return,
        _ => (index, side, step),
    };
    let measured = |resized: &[[i32; 4]]| place(layout, area, count, resized, None);
    let before = measured(resized);
    if resized.len() < count {
        resized.resize(count, [0; 4]);
    }
    let fits = |tiles: Vec<Rect>| {
        let (narrowest, lowest) = (area.w / 10, area.h / 10);
        tiles
            .iter()
            .zip(&before)
            .all(|(tile, was)| tile.w >= narrowest.min(was.w) && tile.h >= lowest.min(was.h))
    };
    for amount in (1..=step.abs()).rev() {
        let mut tried = resized.clone();
        tried[index][side as usize] += amount * step.signum();
        if fits(measured(&tried)) {
            *resized = tried;
            return;
        }
    }
}

/// `area` less `margin` on each side, kept at least 1 pixel wide and high.
pub fn within_margin(area: Rect, margin: i32) -> Rect {
    inset(area, [margin; 4])
}

/// The window's rectangle in `tile`, one of the tiles of `area`: `gap` between it and each tile
/// beside it, half from each, none at the edges of `area`, and room for a `border` all around,
/// kept at least 1 pixel wide and high.
pub fn room(tile: Rect, area: Rect, gap: i32, border: i32) -> Rect {
    let inner = |inside: bool, half: i32| if inside { half } else { 0 } + border;
    inset(
        tile,
        [
            inner(tile.x > area.x, gap / 2),
            inner(tile.y > area.y, gap / 2),
            inner(tile.x + tile.w < area.x + area.w, gap - gap / 2),
            inner(tile.y + tile.h < area.y + area.h, gap - gap / 2),
        ],
    )
}

/// `rect` less `[left, top, right, bottom]`; a side with nothing left is 1 pixel in the middle.
fn inset(rect: Rect, [left, top, right, bottom]: [i32; 4]) -> Rect {
    let span = |start: i32, length: i32, before: i32, after: i32| match length - before - after {
        left if left >= 1 => (start + before, left),
        _ => (start + length / 2, 1),
    };
    let (x, w) = span(rect.x, rect.w, left, right);
    let (y, h) = span(rect.y, rect.h, top, bottom);
    Rect { x, y, w, h }
}

/// How far the user moved the border on the `side` of window `index`: half of what that edge
/// of it was moved outward, less what the edges of the windows across that border were. In
/// the stacks every window of the stack shares the border with the main one.
fn moved(layout: &TilingLayout, count: usize, resized: &[[i32; 4]], index: usize, side: Direction) -> i32 {
    let edge = |i: usize, side: Direction| resized.get(i).map_or(0, |edges| edges[side as usize]);
    let across = side.opposite();
    let theirs: i32 = (0..count)
        .filter(|&i| neighbour(layout, count, i, across) == Some(index))
        .map(|i| edge(i, across))
        .sum();
    (edge(index, side) - theirs) / 2
}

/// Where each column of `heights` windows starts in the list, and the column and the row of
/// window `index` of them.
fn column_of(heights: &[usize], index: usize) -> (Vec<usize>, usize, usize) {
    let starts: Vec<usize> = heights
        .iter()
        .scan(0, |start, high| {
            *start += high;
            Some(*start - high)
        })
        .collect();
    let column = starts.iter().rposition(|&start| start <= index).unwrap();
    let row = index - starts[column];
    (starts, column, row)
}

/// How many windows each column of a custom layout of `columns` shows for `count` windows,
/// from the left, and which of those is the primary column: with fewer windows than columns
/// one each, as in columns (note 01, §8); else each column its number, the last all those left,
/// and a column left with none is left out.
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
        // once the windows run out, the columns after
        heights.filter(|&high| high > 0).collect()
    };
    let primary = primary.filter(|&q| q < heights.len());
    (heights, primary)
}

/// Whether moving the `side` edge of window `index` of `count` outward in a custom layout of
/// `columns` widens its primary column (1) or narrows it (-1); `None` when it is not a divide
/// of the primary column, the only one that moves.
fn primary_side(columns: &[Column], count: usize, index: usize, side: Direction) -> Option<i32> {
    if index >= count {
        return None;
    }
    let (heights, primary) = custom_columns(columns, count);
    let (q, (_, column, _)) = (primary?, column_of(&heights, index));
    match side {
        Direction::Left if column == q && q > 0 => Some(1),
        Direction::Right if column == q && q + 1 < heights.len() => Some(1),
        Direction::Left if column == q + 1 => Some(-1),
        Direction::Right if column + 1 == q => Some(-1),
        _ => None,
    }
}

/// The window of the primary column of `layout`, a custom one, of `count` windows and a side
/// of it that is a divide, the one a resize by the keyboard moves from any window, as note 01
/// (§2.4) says; `None` for another layout, or when it has no divide.
pub fn primary_divide(layout: &TilingLayout, count: usize) -> Option<(usize, Direction)> {
    let TilingLayout::Custom(custom) = layout else {
        return None;
    };
    let (heights, primary) = custom_columns(&custom.columns, count);
    let index = heights[..primary?].iter().sum();
    [Direction::Right, Direction::Left]
        .into_iter()
        .find(|&side| primary_side(&custom.columns, count, index, side).is_some())
        .map(|side| (index, side))
}

/// Whether the `side` edge of window `index` of `count` in `layout` is a divide that moves: one
/// with a neighbour, none in the grid, and in a custom layout only those of its primary column.
pub fn moves(layout: &TilingLayout, count: usize, index: usize, side: Direction) -> bool {
    match layout {
        TilingLayout::Grid => false,
        TilingLayout::Custom(custom) => primary_side(&custom.columns, count, index, side).is_some(),
        _ => neighbour(layout, count, index, side).is_some(),
    }
}

/// How many windows each column of the grid of `count` has: as many columns as the square
/// root rounded up, filled in order, the earlier ones with fewer when the count does not divide
/// evenly.
fn grid(count: usize) -> Vec<usize> {
    let wide = (1..).find(|c| c * c >= count).unwrap();
    let mut left = count;
    (0..wide)
        .map(|column| {
            let high = left / (wide - column);
            left -= high;
            high
        })
        .collect()
}

/// BSP: each window but the last takes half of what is left, the left half when its place in
/// the list is even and the top half when odd, and the rest goes on to the next; the last takes
/// all that is left. So the first is the left half and the others wind toward the bottom right.
///
/// A move of a split keeps each side at least `least` or half of what it splits when that is
/// less; `None` lets it go anywhere.
fn bsp(
    area: Rect,
    count: usize,
    least: Option<(i32, i32)>,
    moved: impl Fn(usize, Direction) -> i32,
) -> Vec<Rect> {
    let split = |length: i32, least: Option<i32>, moved: i32| match least {
        Some(least) => {
            let least = least.min(length / 2);
            (length / 2 + moved).clamp(least, length - least)
        }
        None => length / 2 + moved,
    };
    let mut left = area;
    (0..count)
        .map(|index| {
            if index + 1 == count {
                return left;
            }
            let mut taken = left;
            if index % 2 == 0 {
                taken.w = split(left.w, least.map(|least| least.0), moved(index, Direction::Right));
                left.x += taken.w;
                left.w -= taken.w;
            } else {
                taken.h = split(left.h, least.map(|least| least.1), moved(index, Direction::Down));
                left.y += taken.h;
                left.h -= taken.h;
            }
            taken
        })
        .collect()
}

/// `length` from `start` cut into `count` equal pieces, the last taking what the division
/// leaves, the cut after piece i moved by `moved(i)`, each piece kept at least `least` or the
/// equal size when that is less (see [`cut`]); each as (start, length).
fn equal(
    start: i32,
    length: i32,
    count: usize,
    least: Option<i32>,
    moved: impl Fn(usize) -> i32,
) -> Vec<(i32, i32)> {
    let each = length / count as i32;
    let cuts: Vec<_> = (1..count).map(|i| i as i32 * each + moved(i - 1)).collect();
    cut(start, length, least.map(|least| least.min(each)), &cuts)
}

/// `length` from `start` cut at each of `cuts`, offsets from `start` in order; each piece as
/// (start, length). With `least`, a cut is put back where it leaves every piece at least that
/// long; without, it stays where it is, even before the one ahead of it.
fn cut(start: i32, length: i32, least: Option<i32>, cuts: &[i32]) -> Vec<(i32, i32)> {
    let mut from = 0;
    let mut pieces: Vec<_> = cuts
        .iter()
        .enumerate()
        .map(|(i, &cut)| {
            let cut = match least {
                // room for this piece and for those after it
                Some(least) => {
                    let most = length - least * (cuts.len() - i) as i32;
                    cut.min(most).max(from + least).clamp(from, length)
                }
                None => cut,
            };
            let piece = (start + from, cut - from);
            from = cut;
            piece
        })
        .collect();
    pieces.push((start + from, length - from));
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    /// The area of the note's tables.
    const AREA: Rect = rect(0, 0, 1200, 600);

    use TilingLayout::*;

    /// A layout of `layouts/` named `name`, of `columns`.
    fn custom(name: &str, columns: &[Column]) -> TilingLayout {
        Custom(Arc::new(CustomLayout {
            name: name.into(),
            columns: columns.to_vec(),
        }))
    }

    /// The documented example: the primary 45 % wide, then a column of two, then the rest.
    fn leitura() -> TilingLayout {
        use Column::*;
        let columns = [Primary { width: Some(45) }, Secondary { windows: 2 }, Rest];
        custom("leitura", &columns)
    }

    /// The primary in the middle, as wide as the others: one window left of it, three right of
    /// it, then the rest.
    fn meio() -> TilingLayout {
        use Column::*;
        let columns = [
            Secondary { windows: 1 },
            Primary { width: None },
            Secondary { windows: 3 },
            Rest,
        ];
        custom("meio", &columns)
    }

    /// The seven and two of `layouts/`, for what holds in every layout.
    fn every() -> Vec<(TilingLayout, &'static str)> {
        let custom = [(leitura(), "leitura"), (meio(), "meio")];
        TilingLayout::VALUES.into_iter().chain(custom).collect()
    }

    #[test]
    fn bsp_puts_the_windows_where_the_note_says() {
        assert_eq!(arrange(&Bsp, AREA, 0, &[]), []);
        assert_eq!(arrange(&Bsp, AREA, 1, &[]), [AREA]);
        assert_eq!(
            arrange(&Bsp, AREA, 2, &[]),
            [rect(0, 0, 600, 600), rect(600, 0, 600, 600)]
        );
        assert_eq!(
            arrange(&Bsp, AREA, 3, &[]),
            [
                rect(0, 0, 600, 600),
                rect(600, 0, 600, 300),
                rect(600, 300, 600, 300)
            ]
        );
        assert_eq!(
            arrange(&Bsp, AREA, 4, &[])[2..],
            [rect(600, 300, 300, 300), rect(900, 300, 300, 300)]
        );
        let five = arrange(&Bsp, AREA, 5, &[]);
        assert_eq!(
            five[2..],
            [
                rect(600, 300, 300, 300),
                rect(900, 300, 300, 150),
                rect(900, 450, 300, 150)
            ]
        );
        let nine = arrange(&Bsp, AREA, 9, &[]);
        assert_eq!(nine[5], rect(1050, 450, 150, 75));
        assert_eq!(nine[8], rect(1125, 562, 75, 38));
    }

    #[test]
    fn columns_and_rows_are_equal_left_to_right_and_top_to_bottom() {
        assert_eq!(arrange(&Columns, AREA, 1, &[]), [AREA]);
        assert_eq!(arrange(&Rows, AREA, 1, &[]), [AREA]);
        assert_eq!(
            arrange(&Columns, AREA, 2, &[]),
            [rect(0, 0, 600, 600), rect(600, 0, 600, 600)]
        );
        assert_eq!(
            arrange(&Rows, AREA, 2, &[]),
            [rect(0, 0, 1200, 300), rect(0, 300, 1200, 300)]
        );
        assert_eq!(
            arrange(&Columns, AREA, 3, &[]),
            [
                rect(0, 0, 400, 600),
                rect(400, 0, 400, 600),
                rect(800, 0, 400, 600)
            ]
        );
        assert_eq!(
            arrange(&Rows, AREA, 3, &[]),
            [
                rect(0, 0, 1200, 200),
                rect(0, 200, 1200, 200),
                rect(0, 400, 1200, 200)
            ]
        );
        assert_eq!(arrange(&Columns, AREA, 4, &[])[3], rect(900, 0, 300, 600));
        assert_eq!(arrange(&Rows, AREA, 4, &[])[3], rect(0, 450, 1200, 150));
        let five = arrange(&Columns, AREA, 5, &[]);
        assert!(
            five.iter()
                .enumerate()
                .all(|(i, t)| *t == rect(240 * i as i32, 0, 240, 600))
        );
        let five = arrange(&Rows, AREA, 5, &[]);
        assert!(
            five.iter()
                .enumerate()
                .all(|(i, t)| *t == rect(0, 120 * i as i32, 1200, 120))
        );
        // the last takes what the division leaves
        let nine = arrange(&Columns, AREA, 9, &[]);
        assert_eq!(nine[0], rect(0, 0, 133, 600));
        assert_eq!(nine[8], rect(1064, 0, 136, 600));
        let nine = arrange(&Rows, AREA, 9, &[]);
        assert_eq!(nine[8], rect(0, 528, 1200, 72));
    }

    #[test]
    fn the_vertical_stack_has_the_main_window_on_the_left_and_the_others_in_rows() {
        assert_eq!(arrange(&VerticalStack, AREA, 1, &[]), [AREA]);
        assert_eq!(
            arrange(&VerticalStack, AREA, 2, &[]),
            [rect(0, 0, 600, 600), rect(600, 0, 600, 600)]
        );
        assert_eq!(
            arrange(&VerticalStack, AREA, 3, &[]),
            [
                rect(0, 0, 600, 600),
                rect(600, 0, 600, 300),
                rect(600, 300, 600, 300)
            ]
        );
        assert_eq!(arrange(&VerticalStack, AREA, 4, &[])[3], rect(600, 400, 600, 200));
        assert_eq!(
            arrange(&VerticalStack, AREA, 5, &[]),
            [
                rect(0, 0, 600, 600),
                rect(600, 0, 600, 150),
                rect(600, 150, 600, 150),
                rect(600, 300, 600, 150),
                rect(600, 450, 600, 150)
            ]
        );
        let nine = arrange(&VerticalStack, AREA, 9, &[]);
        assert_eq!(nine[1], rect(600, 0, 600, 75));
        assert_eq!(nine[8], rect(600, 525, 600, 75));
    }

    #[test]
    fn the_horizontal_stack_has_the_main_window_on_top_and_the_others_in_columns() {
        assert_eq!(arrange(&HorizontalStack, AREA, 1, &[]), [AREA]);
        assert_eq!(
            arrange(&HorizontalStack, AREA, 2, &[]),
            [rect(0, 0, 1200, 300), rect(0, 300, 1200, 300)]
        );
        assert_eq!(
            arrange(&HorizontalStack, AREA, 3, &[]),
            [
                rect(0, 0, 1200, 300),
                rect(0, 300, 600, 300),
                rect(600, 300, 600, 300)
            ]
        );
        assert_eq!(
            arrange(&HorizontalStack, AREA, 4, &[])[3],
            rect(800, 300, 400, 300)
        );
        assert_eq!(
            arrange(&HorizontalStack, AREA, 5, &[]),
            [
                rect(0, 0, 1200, 300),
                rect(0, 300, 300, 300),
                rect(300, 300, 300, 300),
                rect(600, 300, 300, 300),
                rect(900, 300, 300, 300)
            ]
        );
        assert_eq!(
            arrange(&HorizontalStack, AREA, 9, &[])[8],
            rect(1050, 300, 150, 300)
        );
    }

    #[test]
    fn the_ultrawide_stack_has_the_main_window_in_the_middle_and_on_the_right_with_two() {
        assert_eq!(arrange(&UltrawideVerticalStack, AREA, 1, &[]), [AREA]);
        assert_eq!(
            arrange(&UltrawideVerticalStack, AREA, 2, &[]),
            [rect(600, 0, 600, 600), rect(0, 0, 600, 600)]
        );
        assert_eq!(
            arrange(&UltrawideVerticalStack, AREA, 3, &[]),
            [
                rect(300, 0, 600, 600),
                rect(0, 0, 300, 600),
                rect(900, 0, 300, 600)
            ]
        );
        assert_eq!(
            arrange(&UltrawideVerticalStack, AREA, 4, &[])[2..],
            [rect(900, 0, 300, 300), rect(900, 300, 300, 300)]
        );
        assert_eq!(
            arrange(&UltrawideVerticalStack, AREA, 5, &[]),
            [
                rect(300, 0, 600, 600),
                rect(0, 0, 300, 600),
                rect(900, 0, 300, 200),
                rect(900, 200, 300, 200),
                rect(900, 400, 300, 200)
            ]
        );
        assert_eq!(
            arrange(&UltrawideVerticalStack, AREA, 9, &[])[8],
            rect(900, 510, 300, 90)
        );
        // the main one is the half that the division leaves whole
        let odd = rect(0, 0, 1201, 600);
        assert_eq!(
            arrange(&UltrawideVerticalStack, odd, 2, &[]),
            [rect(601, 0, 600, 600), rect(0, 0, 601, 600)]
        );
    }

    #[test]
    fn the_grid_fills_column_by_column_with_fewer_windows_in_the_first_columns() {
        /// The windows of each column, top to bottom, read from the rectangles.
        fn columns(tiles: &[Rect]) -> Vec<Vec<usize>> {
            let mut columns: Vec<(i32, Vec<usize>)> = Vec::new();
            for (index, tile) in tiles.iter().enumerate() {
                match columns.last_mut() {
                    Some((x, column)) if *x == tile.x => column.push(index),
                    _ => columns.push((tile.x, vec![index])),
                }
            }
            columns.into_iter().map(|(_, column)| column).collect()
        }
        let table: [(usize, &[&[usize]]); 7] = [
            (1, &[&[0]]),
            (2, &[&[0], &[1]]),
            (3, &[&[0], &[1, 2]]),
            (4, &[&[0, 1], &[2, 3]]),
            (5, &[&[0], &[1, 2], &[3, 4]]),
            (7, &[&[0, 1], &[2, 3], &[4, 5, 6]]),
            (9, &[&[0, 1, 2], &[3, 4, 5], &[6, 7, 8]]),
        ];
        for (count, expected) in table {
            assert_eq!(
                columns(&arrange(&Grid, AREA, count, &[])),
                expected,
                "{count} windows"
            );
        }
        assert_eq!(arrange(&Grid, AREA, 1, &[]), [AREA]);
        assert_eq!(
            arrange(&Grid, AREA, 3, &[])[0],
            rect(0, 0, 600, 600),
            "full height on the left"
        );
        assert_eq!(
            arrange(&Grid, AREA, 5, &[]),
            [
                rect(0, 0, 400, 600),
                rect(400, 0, 400, 300),
                rect(400, 300, 400, 300),
                rect(800, 0, 400, 300),
                rect(800, 300, 400, 300)
            ]
        );
        assert_eq!(arrange(&Grid, AREA, 7, &[])[6], rect(800, 400, 400, 200));
    }

    #[test]
    fn every_layout_stays_inside_the_area_and_fills_it_whatever_the_count_and_the_place() {
        let area = rect(-30, 17, 1001, 333);
        for (layout, name) in every() {
            assert_eq!(arrange(&layout, area, 0, &[]), [], "{name}");
            for count in 1..40 {
                let tiles = arrange(&layout, area, count, &[]);
                assert_eq!(tiles.len(), count, "{name}");
                // each is inside the area and together they have its size
                let sum: i64 = tiles.iter().map(|t| i64::from(t.w) * i64::from(t.h)).sum();
                assert_eq!(
                    sum,
                    i64::from(area.w) * i64::from(area.h),
                    "{name}, {count} windows"
                );
                for tile in &tiles {
                    assert!(
                        tile.x >= area.x && tile.x + tile.w <= area.x + area.w,
                        "{name}: {tile:?}"
                    );
                    assert!(
                        tile.y >= area.y && tile.y + tile.h <= area.y + area.h,
                        "{name}: {tile:?}"
                    );
                }
            }
        }
    }

    /// Each window of `layout` with `count` in [`AREA`], less `margin`, with `gap` and `border`.
    fn spaced(layout: &TilingLayout, count: usize, margin: i32, gap: i32, border: i32) -> Vec<Rect> {
        let area = within_margin(AREA, margin);
        let tiles = arrange(layout, area, count, &[]);
        tiles
            .into_iter()
            .map(|tile| room(tile, area, gap, border))
            .collect()
    }

    #[test]
    fn with_no_gap_margin_nor_border_the_windows_are_the_layouts_tiles() {
        for (layout, name) in every() {
            for count in 1..12 {
                assert_eq!(
                    spaced(&layout, count, 0, 0, 0),
                    arrange(&layout, AREA, count, &[]),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn the_gap_is_between_two_windows_and_the_margin_and_the_border_around_them_all() {
        let (margin, gap, border) = (30, 21, 4);
        let inside = within_margin(AREA, margin);
        assert_eq!(inside, rect(30, 30, 1140, 540));
        for (layout, name) in every() {
            // with more, the smallest tiles of the BSP have no room left for the gap
            for count in 1..8 {
                let windows = spaced(&layout, count, margin, gap, border);
                let tiles = arrange(&layout, inside, count, &[]);
                for (window, tile) in windows.iter().zip(&tiles) {
                    // with its border, the window keeps the margin from the edge, and the gap
                    // split between it and the tile beside
                    let drawn = rect(
                        window.x - border,
                        window.y - border,
                        window.w + 2 * border,
                        window.h + 2 * border,
                    );
                    let before = |at: i32, edge: i32| if at == edge { 0 } else { gap / 2 };
                    let after = |at: i32, edge: i32| if at == edge { 0 } else { gap - gap / 2 };
                    assert_eq!(drawn.x, tile.x + before(tile.x, inside.x), "{name}, {count}");
                    assert_eq!(drawn.y, tile.y + before(tile.y, inside.y), "{name}, {count}");
                    let right = tile.x + tile.w;
                    let bottom = tile.y + tile.h;
                    assert_eq!(
                        drawn.x + drawn.w,
                        right - after(right, inside.x + inside.w),
                        "{name}"
                    );
                    assert_eq!(
                        drawn.y + drawn.h,
                        bottom - after(bottom, inside.y + inside.h),
                        "{name}"
                    );
                }
            }
        }
        // two side by side: the gap between their borders, the margin out to the area's edges
        let [main, second]: [Rect; 2] = spaced(&Columns, 2, margin, gap, border).try_into().unwrap();
        // half of 1140 is 570, less the border on the left, and the border and 11 of the 21 on
        // the right
        assert_eq!(main, rect(34, 34, 570 - 4 - 15, 532));
        assert_eq!((second.x - border) - (main.x + main.w + border), gap);
        assert_eq!(second.x + second.w + border, 1200 - margin);
    }

    #[test]
    fn with_a_huge_gap_margin_or_border_every_window_keeps_a_pixel_inside_its_tile() {
        for (layout, name) in every() {
            for count in 1..12 {
                for (margin, gap, border) in [(10_000, 0, 0), (0, 10_000, 0), (0, 0, 10_000), (400, 400, 400)]
                {
                    let area = within_margin(AREA, margin);
                    assert!(area.w >= 1 && area.h >= 1, "{area:?}");
                    let tiles = arrange(&layout, area, count, &[]);
                    for (window, tile) in spaced(&layout, count, margin, gap, border).iter().zip(&tiles) {
                        assert!(window.w >= 1 && window.h >= 1, "{name}, {count}: {window:?}");
                        assert!(
                            window.x >= tile.x && window.x + window.w <= tile.x + tile.w.max(1),
                            "{name}, {count}: {window:?} in {tile:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn in_an_area_too_small_every_layout_gives_empty_rectangles_not_negative_ones() {
        for (layout, name) in every() {
            for count in 1..12 {
                for tile in arrange(&layout, rect(0, 0, 3, 1), count, &[]) {
                    assert!(tile.w >= 0 && tile.h >= 0, "{name}, {count} windows: {tile:?}");
                }
            }
        }
    }

    #[test]
    fn the_neighbours_of_five_windows_are_those_of_the_notes_table() {
        use Direction::*;
        const N: Option<usize> = None;
        // for each layout: left, right, up and down of the places 0 to 4
        let table: [(TilingLayout, [[Option<usize>; 5]; 4]); 7] = [
            (
                Bsp,
                [
                    [N, Some(0), Some(0), Some(2), Some(2)],
                    [Some(1), N, Some(3), N, N],
                    [N, N, Some(1), Some(1), Some(3)],
                    [N, Some(2), N, Some(4), N],
                ],
            ),
            (
                Columns,
                [
                    [N, Some(0), Some(1), Some(2), Some(3)],
                    [Some(1), Some(2), Some(3), Some(4), N],
                    [N; 5],
                    [N; 5],
                ],
            ),
            (
                Rows,
                [
                    [N; 5],
                    [N; 5],
                    [N, Some(0), Some(1), Some(2), Some(3)],
                    [Some(1), Some(2), Some(3), Some(4), N],
                ],
            ),
            (
                VerticalStack,
                [
                    [N, Some(0), Some(0), Some(0), Some(0)],
                    [Some(1), N, N, N, N],
                    [N, N, Some(1), Some(2), Some(3)],
                    [N, Some(2), Some(3), Some(4), N],
                ],
            ),
            (
                HorizontalStack,
                [
                    [N, N, Some(1), Some(2), Some(3)],
                    [N, Some(2), Some(3), Some(4), N],
                    [N, Some(0), Some(0), Some(0), Some(0)],
                    [Some(1), N, N, N, N],
                ],
            ),
            (
                UltrawideVerticalStack,
                [
                    [Some(1), N, Some(0), Some(0), Some(0)],
                    [Some(2), Some(0), N, N, N],
                    [N, N, N, Some(2), Some(3)],
                    [N, N, Some(3), Some(4), N],
                ],
            ),
            (
                Grid,
                [
                    [N, Some(0), Some(0), Some(1), Some(2)],
                    [Some(1), Some(3), Some(4), N, N],
                    [N, N, Some(1), N, Some(3)],
                    [N, Some(2), N, Some(4), N],
                ],
            ),
        ];
        for (layout, directions) in table {
            for (direction, expected) in [Left, Right, Up, Down].into_iter().zip(directions) {
                let found: Vec<_> = (0..5).map(|i| neighbour(&layout, 5, i, direction)).collect();
                assert_eq!(found, expected, "{layout:?} {direction:?}");
            }
        }
    }

    /// Across columns of different heights, the window beside is the
    /// one overlapping the current one the most, not the one in the same row.
    #[test]
    fn in_the_grid_the_window_beside_is_the_one_overlapping_most_the_first_on_a_tie() {
        use Direction::*;
        // columns [0, 1], [2, 3] and [4, 5, 6], the last in thirds
        let found = |direction| {
            (0..7)
                .map(|i| neighbour(&Grid, 7, i, direction))
                .collect::<Vec<_>>()
        };
        let n = None;
        assert_eq!(found(Right), [Some(2), Some(3), Some(4), Some(6), n, n, n]);
        // 5 overlaps 2 and 3 as much: the first
        assert_eq!(found(Left), [n, n, Some(0), Some(1), Some(2), Some(2), Some(3)]);
        assert_eq!(found(Up), [n, Some(0), n, Some(2), n, Some(4), Some(5)]);
        assert_eq!(found(Down), [Some(1), n, Some(3), n, Some(5), Some(6), n]);
    }

    #[test]
    fn with_fewer_than_two_there_is_no_neighbour_and_the_ultrawide_two_face_each_other() {
        use Direction::*;
        for (layout, _) in every() {
            for direction in [Left, Down, Up, Right] {
                assert_eq!(neighbour(&layout, 1, 0, direction), None);
                assert_eq!(neighbour(&layout, 0, 0, direction), None);
            }
        }
        // the main one on the right, the second on the left
        let two = |i, direction| neighbour(&UltrawideVerticalStack, 2, i, direction);
        assert_eq!(
            [two(0, Left), two(0, Right), two(1, Left), two(1, Right)],
            [Some(1), None, None, Some(0)]
        );
        assert_eq!([two(0, Up), two(0, Down), two(1, Up), two(1, Down)], [None; 4]);
    }

    #[test]
    fn every_neighbour_is_beside_on_screen_in_its_direction() {
        use Direction::*;
        for (layout, name) in every() {
            for count in 2..20 {
                let tiles = arrange(&layout, AREA, count, &[]);
                for (i, from) in tiles.iter().enumerate() {
                    for direction in [Left, Down, Up, Right] {
                        let Some(to) = neighbour(&layout, count, i, direction) else {
                            continue;
                        };
                        let to = tiles[to];
                        let beside = match direction {
                            Left => to.x + to.w == from.x,
                            Right => from.x + from.w == to.x,
                            Up => to.y + to.h == from.y,
                            Down => from.y + from.h == to.y,
                        };
                        assert!(
                            beside,
                            "{name}, {count} windows, {i} {direction:?}: {from:?} {to:?}"
                        );
                    }
                }
            }
        }
    }

    /// The rectangles of `count` windows in `layout` after each (place, side, step) press.
    fn resized(layout: &TilingLayout, count: usize, presses: &[(usize, Direction, i32)]) -> Vec<Rect> {
        let mut resized = Vec::new();
        for &(index, side, step) in presses {
            resize(layout, AREA, count, &mut resized, index, side, step);
        }
        arrange(layout, AREA, count, &resized)
    }

    fn widths(tiles: &[Rect]) -> Vec<i32> {
        tiles.iter().map(|t| t.w).collect()
    }

    #[test]
    fn a_press_moves_the_shared_edge_half_a_step_as_the_note_measured_in_columns() {
        use Direction::*;
        assert_eq!(
            widths(&resized(&Columns, 3, &[(0, Right, RESIZE_STEP)])),
            [425, 375, 400]
        );
        assert_eq!(
            widths(&resized(&Columns, 3, &[(1, Left, RESIZE_STEP)])),
            [375, 425, 400]
        );
        assert_eq!(
            widths(&resized(&Columns, 3, &[(1, Left, -RESIZE_STEP)])),
            [425, 375, 400]
        );
        assert_eq!(resized(&Columns, 3, &[(1, Left, 50)])[1].x, 375);
        let rows = resized(&Rows, 3, &[(1, Down, 50)]);
        assert_eq!(
            rows.iter().map(|t| (t.y, t.h)).collect::<Vec<_>>(),
            [(0, 200), (200, 225), (425, 175)]
        );
    }

    #[test]
    fn in_bsp_a_press_moves_the_split_by_the_step_times_its_proportion() {
        use Direction::*;
        assert_eq!(
            resized(&Bsp, 2, &[(0, Right, 50)]),
            [rect(0, 0, 625, 600), rect(625, 0, 575, 600)]
        );
        // a left or top edge is the split of the window that made it
        assert_eq!(
            resized(&Bsp, 3, &[(2, Left, 50)]),
            [
                rect(0, 0, 575, 600),
                rect(575, 0, 625, 300),
                rect(575, 300, 625, 300)
            ]
        );
        assert_eq!(
            resized(&Bsp, 3, &[(2, Up, 50)]),
            [
                rect(0, 0, 600, 600),
                rect(600, 0, 600, 275),
                rect(600, 275, 600, 325)
            ]
        );
        let five = resized(&Bsp, 5, &[(3, Down, 50)]);
        assert_eq!(five[3..], [rect(900, 300, 300, 175), rect(900, 475, 300, 125)]);
    }

    #[test]
    fn in_the_stacks_the_stack_shares_the_border_with_the_main_window() {
        use Direction::*;
        // any window of the stack moves the border for the whole stack
        assert_eq!(
            resized(&VerticalStack, 3, &[(2, Left, 50)]),
            [
                rect(0, 0, 575, 600),
                rect(575, 0, 625, 300),
                rect(575, 300, 625, 300)
            ]
        );
        assert_eq!(
            resized(&VerticalStack, 3, &[(1, Down, 50)])[1..],
            [rect(600, 0, 600, 325), rect(600, 325, 600, 275)]
        );
        assert_eq!(
            resized(&HorizontalStack, 3, &[(0, Down, 50)]),
            [
                rect(0, 0, 1200, 325),
                rect(0, 325, 600, 275),
                rect(600, 325, 600, 275)
            ]
        );
        assert_eq!(
            resized(&HorizontalStack, 3, &[(2, Left, 50)])[1..],
            [rect(0, 300, 575, 300), rect(575, 300, 625, 300)]
        );
        assert_eq!(
            resized(&UltrawideVerticalStack, 2, &[(0, Left, 50)]),
            [rect(575, 0, 625, 600), rect(0, 0, 575, 600)]
        );
        assert_eq!(
            widths(&resized(
                &UltrawideVerticalStack,
                4,
                &[(0, Left, 50), (0, Right, 50)]
            )),
            [650, 275, 275, 275]
        );
        assert_eq!(
            resized(&UltrawideVerticalStack, 4, &[(3, Up, 50)])[2..],
            [rect(900, 0, 300, 275), rect(900, 275, 300, 325)]
        );
    }

    #[test]
    fn an_edge_without_a_neighbour_and_the_grid_do_not_move() {
        use Direction::*;
        for (layout, count, index, side) in [
            (Columns, 3, 0, Left),
            (Columns, 3, 2, Right),
            (Columns, 3, 1, Up),
            (Bsp, 3, 0, Up),
            (VerticalStack, 3, 0, Down),
            (UltrawideVerticalStack, 3, 1, Left),
            (Grid, 4, 0, Right),
            (Grid, 4, 0, Down),
            (Bsp, 1, 0, Right),
        ] {
            let mut moved = Vec::new();
            resize(&layout, AREA, count, &mut moved, index, side, RESIZE_STEP);
            assert!(
                moved.iter().all(|edges| *edges == [0; 4]),
                "{layout:?} {index} {side:?}"
            );
        }
    }

    #[test]
    fn no_window_gets_under_a_tenth_of_the_area_growing_or_shrinking() {
        use Direction::*;
        let presses = |press| vec![press; 30];
        // its neighbour shrinks to the limit
        assert_eq!(
            widths(&resized(&Columns, 2, &presses((0, Right, RESIZE_STEP)))),
            [1080, 120]
        );
        // it shrinks to the limit itself
        assert_eq!(
            widths(&resized(&Columns, 2, &presses((0, Right, -RESIZE_STEP)))),
            [120, 1080]
        );
        let rows = resized(&VerticalStack, 3, &presses((1, Down, RESIZE_STEP)));
        assert_eq!((rows[1].h, rows[2].h), (540, 60));
        let rows = resized(&VerticalStack, 3, &presses((2, Up, -RESIZE_STEP)));
        assert_eq!((rows[1].h, rows[2].h), (540, 60));
        // one already under the limit only keeps from getting smaller
        let before = arrange(&Bsp, AREA, 9, &[]);
        let after = resized(&Bsp, 9, &[(0, Right, RESIZE_STEP)]);
        assert!(
            after
                .iter()
                .zip(&before)
                .all(|(a, b)| a.w >= b.w.min(120) && a.h >= b.h.min(60))
        );
    }

    #[test]
    fn moves_made_with_fewer_windows_leave_no_window_under_the_limit_when_one_more_comes() {
        use Direction::*;
        let mut grown = Vec::new();
        for _ in 0..30 {
            resize(&Columns, AREA, 2, &mut grown, 0, Right, RESIZE_STEP);
        }
        assert_eq!(widths(&arrange(&Columns, AREA, 2, &grown)), [1080, 120]);
        assert_eq!(widths(&arrange(&Columns, AREA, 3, &grown)), [880, 120, 200]);
        assert_eq!(widths(&arrange(&VerticalStack, AREA, 2, &grown)), [1080, 120]);
        // and a press back moves them back at once
        resize(&Columns, AREA, 3, &mut grown, 0, Right, -RESIZE_STEP);
        assert_eq!(widths(&arrange(&Columns, AREA, 3, &grown)), [855, 120, 225]);

        let mut low = Vec::new();
        for _ in 0..30 {
            resize(&VerticalStack, AREA, 3, &mut low, 1, Down, RESIZE_STEP);
        }
        let rows = arrange(&VerticalStack, AREA, 4, &low);
        assert!(rows.iter().all(|t| t.h >= 60), "{rows:?}");

        let mut bsp = Vec::new();
        for _ in 0..30 {
            resize(&Bsp, AREA, 2, &mut bsp, 0, Right, RESIZE_STEP);
        }
        for count in 3..6 {
            let tiles = arrange(&Bsp, AREA, count, &bsp);
            assert!(tiles.iter().all(|t| t.w > 0 && t.h > 0), "{count}: {tiles:?}");
        }
    }

    #[test]
    fn whatever_the_moves_every_layout_stays_inside_the_area_and_fills_it() {
        let area = rect(-30, 17, 1001, 333);
        for (layout, name) in every() {
            for count in 1..20 {
                for wild in [-5000, -77, 333, 5000] {
                    let resized: Vec<_> = (0..count)
                        .map(|i| [wild, -wild, wild * (i as i32 % 3 - 1), wild / 2])
                        .collect();
                    let tiles = arrange(&layout, area, count, &resized);
                    let sum: i64 = tiles.iter().map(|t| i64::from(t.w) * i64::from(t.h)).sum();
                    assert_eq!(
                        sum,
                        i64::from(area.w) * i64::from(area.h),
                        "{name}, {count}, {wild}"
                    );
                    // BSP keeps it at each split only, as it halves what is left anyway
                    let unmoved = arrange(&layout, area, count, &[]);
                    let least = |size: fn(&Rect) -> i32, tenth: i32| match layout {
                        Bsp => 0,
                        _ => unmoved.iter().map(size).min().unwrap().min(tenth),
                    };
                    let (narrowest, lowest) = (least(|t| t.w, area.w / 10), least(|t| t.h, area.h / 10));
                    for tile in &tiles {
                        assert!(
                            tile.w >= narrowest && tile.h >= lowest,
                            "{name}, {count}, {wild}: {tile:?}"
                        );
                        assert!(
                            tile.x >= area.x && tile.x + tile.w <= area.x + area.w,
                            "{name}: {tile:?}"
                        );
                        assert!(
                            tile.y >= area.y && tile.y + tile.h <= area.y + area.h,
                            "{name}: {tile:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn cycling_goes_through_the_seven_in_komorebis_order_both_ways_skipping_none() {
        let mut forward = vec![Bsp];
        for _ in 0..7 {
            forward.push(cycle(forward.last().unwrap(), &[], 1));
        }
        assert_eq!(
            forward,
            [
                Bsp,
                Columns,
                Rows,
                VerticalStack,
                HorizontalStack,
                UltrawideVerticalStack,
                Grid,
                Bsp
            ]
        );
        let mut backward = vec![Bsp];
        for _ in 0..7 {
            backward.push(cycle(backward.last().unwrap(), &[], -1));
        }
        backward.reverse();
        assert_eq!(backward, forward);
    }

    /// The divide the pointer drags between two tiles moves with it: the
    /// left or top one's right or bottom edge moved by twice the pointer's move moves the edge
    /// both share by that move, in every layout that takes adjustments.
    #[test]
    fn moving_an_edge_twice_as_far_moves_the_divide_it_shares_as_far() {
        for layout in [
            Bsp,
            Columns,
            Rows,
            VerticalStack,
            HorizontalStack,
            UltrawideVerticalStack,
        ] {
            for count in 2..=6 {
                let tiles = arrange(&layout, AREA, count, &[]);
                for (index, tile) in tiles.iter().enumerate() {
                    for other in &tiles {
                        let beside = other.x == tile.x + tile.w
                            && other.y < tile.y + tile.h
                            && tile.y < other.y + other.h;
                        let below = other.y == tile.y + tile.h
                            && other.x < tile.x + tile.w
                            && tile.x < other.x + other.w;
                        let side = match (beside, below) {
                            (true, _) => Direction::Right,
                            (_, true) => Direction::Down,
                            _ => continue,
                        };
                        let mut resized = Vec::new();
                        resize(&layout, AREA, count, &mut resized, index, side, 2 * 10);
                        let moved = arrange(&layout, AREA, count, &resized);
                        let edge = |t: &Rect| if beside { t.x + t.w } else { t.y + t.h };
                        let start = |t: &Rect| if beside { t.x } else { t.y };
                        let other = tiles.iter().position(|t| t == other).unwrap();
                        let what = format!("{layout:?} of {count}, {index} by {other}");
                        assert_eq!(edge(&moved[index]), edge(tile) + 10, "{what}");
                        assert_eq!(start(&moved[other]), start(&tiles[other]) + 10, "{what}");
                    }
                }
            }
        }
    }

    /// A layout of `layouts/` fills its columns from the left, each with its
    /// number of windows one above the other, the primary at the file's width and the others
    /// sharing the rest; with fewer windows than columns they are plain columns, and a column
    /// with no window left is left out (note 01, §8).
    #[test]
    fn a_custom_layout_fills_its_columns_from_the_left_whatever_the_count() {
        let leitura = leitura();
        assert_eq!(arrange(&leitura, AREA, 0, &[]), []);
        assert_eq!(arrange(&leitura, AREA, 1, &[]), [AREA]);
        assert_eq!(
            arrange(&leitura, AREA, 2, &[]),
            [rect(0, 0, 600, 600), rect(600, 0, 600, 600)],
            "fewer than the columns: plain columns, the file's width left aside"
        );
        assert_eq!(
            arrange(&leitura, AREA, 3, &[]),
            [
                rect(0, 0, 540, 600),
                rect(540, 0, 660, 300),
                rect(540, 300, 660, 300)
            ],
            "as many as the primary and the secondary hold: the rest is left out"
        );
        assert_eq!(
            arrange(&leitura, AREA, 4, &[]),
            [
                rect(0, 0, 540, 600),
                rect(540, 0, 330, 300),
                rect(540, 300, 330, 300),
                rect(870, 0, 330, 600)
            ],
            "one more: the rest takes it"
        );
        let nine = arrange(&leitura, AREA, 9, &[]);
        assert_eq!(nine[..3], arrange(&leitura, AREA, 4, &[])[..3]);
        let rest: Vec<_> = (0..6).map(|i| rect(870, 100 * i, 330, 100)).collect();
        assert_eq!(nine[3..], rest);

        // without a width the primary is as wide as each of the others, wherever it is
        let meio = meio();
        assert_eq!(
            arrange(&meio, AREA, 3, &[]),
            [
                rect(0, 0, 400, 600),
                rect(400, 0, 400, 600),
                rect(800, 0, 400, 600)
            ],
            "fewer than the columns"
        );
        let two_first = [
            Column::Primary { width: None },
            Column::Secondary { windows: 2 },
            Column::Secondary { windows: 1 },
            Column::Rest,
        ];
        assert_eq!(
            arrange(&custom("two", &two_first), AREA, 3, &[]),
            [
                rect(0, 0, 400, 600),
                rect(400, 0, 400, 600),
                rect(800, 0, 400, 600)
            ],
            "fewer than the columns, though the second holds two"
        );
        assert_eq!(
            arrange(&meio, AREA, 4, &[]),
            [
                rect(0, 0, 400, 600),
                rect(400, 0, 400, 600),
                rect(800, 0, 400, 300),
                rect(800, 300, 400, 300)
            ]
        );
        assert_eq!(
            arrange(&meio, AREA, 6, &[]),
            [
                rect(0, 0, 300, 600),
                rect(300, 0, 300, 600),
                rect(600, 0, 300, 200),
                rect(600, 200, 300, 200),
                rect(600, 400, 300, 200),
                rect(900, 0, 300, 600)
            ]
        );
    }

    /// In a layout of `layouts/` the window beside is the first of the
    /// column beside, and up and down stay in the column (note 01, §8); with as many windows as
    /// columns, the columns are those on screen, not one window each as Komorebi's neighbours.
    #[test]
    fn in_a_custom_layout_across_is_the_first_of_the_column_beside_and_up_and_down_in_the_column() {
        use Direction::*;
        let leitura = leitura();
        let five = |i, direction| neighbour(&leitura, 5, i, direction);
        // 0 the primary; 1 and 2 the secondary; 3 and 4 the rest
        let table = [
            ([0, 1, 2, 3, 4], Left, [None, Some(0), Some(0), Some(1), Some(1)]),
            ([0, 1, 2, 3, 4], Right, [Some(1), Some(3), Some(3), None, None]),
            ([0, 1, 2, 3, 4], Up, [None, None, Some(1), None, Some(3)]),
            ([0, 1, 2, 3, 4], Down, [None, Some(2), None, Some(4), None]),
        ];
        for (from, direction, to) in table {
            assert_eq!(from.map(|i| five(i, direction)), to, "{direction:?}");
        }
        // three: the primary and a column of two, nothing right of them
        assert_eq!(neighbour(&leitura, 3, 1, Right), None);
        assert_eq!(neighbour(&leitura, 3, 1, Down), Some(2));
        assert_eq!(neighbour(&leitura, 3, 2, Left), Some(0));
        // two: plain columns
        assert_eq!(neighbour(&leitura, 2, 0, Right), Some(1));
        assert_eq!(neighbour(&leitura, 2, 1, Down), None);
    }

    /// In a layout of `layouts/` only the primary column's width moves: its
    /// own edges widen it, the edges of the windows beside facing it narrow it, by half a step a
    /// press as elsewhere and within the tenth; the other divides and up and down do not move.
    #[test]
    fn in_a_custom_layout_only_the_primary_columns_width_moves_within_the_tenth() {
        use Direction::*;
        let leitura = leitura();
        let step = RESIZE_STEP;
        assert_eq!(
            widths(&resized(&leitura, 4, &[(0, Right, step)])),
            [565, 317, 317, 318]
        );
        assert_eq!(
            widths(&resized(&leitura, 4, &[(1, Left, step)])),
            [515, 342, 342, 343]
        );
        assert_eq!(
            widths(&resized(&leitura, 4, &[(0, Right, -step)])),
            [515, 342, 342, 343]
        );
        for (index, side) in [
            (0, Left),
            (1, Right),
            (3, Left),
            (1, Down),
            (2, Up),
            (3, Down),
            (0, Down),
        ] {
            assert_eq!(
                resized(&leitura, 4, &[(index, side, step)]),
                arrange(&leitura, AREA, 4, &[]),
                "{index} {side:?}"
            );
            assert!(!moves(&leitura, 4, index, side), "{index} {side:?}");
        }
        assert!(moves(&leitura, 4, 0, Right) && moves(&leitura, 4, 2, Left));
        let presses = |press| vec![press; 40];
        assert_eq!(
            widths(&resized(&leitura, 4, &presses((0, Right, step)))),
            [960, 120, 120, 120]
        );
        assert_eq!(
            widths(&resized(&leitura, 4, &presses((0, Right, -step)))),
            [120, 540, 540, 540]
        );

        // in the middle, its left divide moves too, the windows on the left narrowing it
        let meio = meio();
        assert_eq!(widths(&resized(&meio, 4, &[(1, Left, step)]))[..2], [387, 425]);
        assert_eq!(widths(&resized(&meio, 4, &[(0, Right, step)]))[..2], [412, 375]);
        assert!(!moves(&meio, 4, 2, Right) && !moves(&meio, 6, 2, Right));
    }

    /// The resize by the keyboard moves the primary column's divide from any
    /// window (note 01, §2.4): one divide of it, so one step a press.
    #[test]
    fn the_keyboards_resize_in_a_custom_layout_takes_a_divide_of_the_primary() {
        use Direction::*;
        assert_eq!(primary_divide(&leitura(), 4), Some((0, Right)));
        assert_eq!(primary_divide(&meio(), 6), Some((1, Right)));
        assert_eq!(primary_divide(&leitura(), 1), None, "alone");
        // the primary last of what is shown: its left divide
        let late = custom(
            "late",
            &[
                Column::Secondary { windows: 2 },
                Column::Primary { width: None },
                Column::Rest,
            ],
        );
        assert_eq!(primary_divide(&late, 3), Some((2, Left)));
        assert_eq!(primary_divide(&late, 2), Some((1, Left)), "plain columns");
        // a secondary taking every window leaves the primary out
        let wide = custom(
            "wide",
            &[
                Column::Secondary { windows: 5 },
                Column::Primary { width: None },
                Column::Rest,
            ],
        );
        assert_eq!(primary_divide(&wide, 4), None);
        assert_eq!(primary_divide(&Columns, 4), None);
    }

    /// The layouts of `layouts/` come after the seven, in the order given,
    /// both ways; one no longer listed starts from the first.
    #[test]
    fn cycling_goes_through_the_layouts_of_the_folder_after_the_seven() {
        let folder: Vec<Arc<CustomLayout>> = [leitura(), meio()]
            .into_iter()
            .map(|layout| match layout {
                Custom(custom) => custom,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(cycle(&Grid, &folder, 1), leitura());
        assert_eq!(cycle(&leitura(), &folder, 1), meio());
        assert_eq!(cycle(&meio(), &folder, 1), Bsp);
        assert_eq!(cycle(&Bsp, &folder, -1), meio());
        assert_eq!(cycle(&leitura(), &folder, -1), Grid);
        assert_eq!(cycle(&custom("gone", &[]), &folder, 1), Columns);
    }

    /// The thumbnails of the layout pickers (`koema_config::layout_shapes`) are what this module
    /// arranges with no gap, no margin and no moved edge: one rectangle of 1200 by 600 each, to
    /// the pixel, for every layout and every number of windows.
    #[test]
    fn the_thumbnails_are_the_arrangement_itself() {
        for (layout, name) in every() {
            for count in 0..=9 {
                let made = arrange(&layout, AREA, count, &[]);
                let drawn = koema_config::layout_shapes::shapes(&layout, count);
                assert_eq!(made.len(), drawn.len(), "{name} with {count}");
                for (made, drawn) in made.iter().zip(&drawn) {
                    let at = |fraction: f64, whole: i32| (fraction * f64::from(whole)).round() as i32;
                    // the pieces are whole pixels, cut by integer division: a pixel off for each cut at most
                    let (x, y) = (at(drawn.x, AREA.w), at(drawn.y, AREA.h));
                    let (w, h) = (at(drawn.w, AREA.w), at(drawn.h, AREA.h));
                    for (a, b) in [(made.x, x), (made.y, y), (made.w, w), (made.h, h)] {
                        assert!(
                            (a - b).abs() <= count as i32,
                            "{name} with {count}: {made:?} against {drawn:?}"
                        );
                    }
                }
            }
        }
    }
}
