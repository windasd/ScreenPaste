//! The layout of the settings windows: a column of items (text across the width, rows of a
//! label column and controls, button bars), placed top to bottom in physical pixels. It is
//! pure (sizes it cannot know come from a `measure` callback), so it is unit tested; the
//! form turns DIPs into pixels at the window's DPI before calling it.

use screenpaste_core::geom::PixelRect;

/// How wide a cell is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// Exactly this many pixels.
    Fixed(i32),
    /// The rest of its line.
    Fill,
    /// What the control measures (`measure(id, max).0`), at most the rest of its line.
    Natural,
}

/// One control in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell<T> {
    pub id: T,
    pub width: Width,
    pub height: i32,
    /// Space before it on its line (none for the first cell of a line).
    pub gap: i32,
}

/// One item of the column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item<T> {
    /// Text across the whole width, as tall as `measure(id, width).1`: a header, a hint, a
    /// warning, a message.
    Text { id: T, above: i32, below: i32 },
    /// A label column `label_width` wide (kept even with no label) and the cells after it,
    /// left to right; cells that do not fit go on to another line.
    Row {
        label: Option<T>,
        label_width: i32,
        cells: Vec<Cell<T>>,
        above: i32,
        below: i32,
    },
    /// Buttons: `left` from the left edge, `right` against the right edge.
    Buttons {
        left: Vec<Cell<T>>,
        right: Vec<Cell<T>>,
        above: i32,
    },
    /// Empty space.
    Space(i32),
}

/// Space between two lines of wrapped cells.
const LINE_GAP: i32 = 2;

/// Where each item goes, in a column `width` wide whose top-left is (`x`, `y`); and the
/// bottom of the last one. `measure(id, max_width)` gives a control's natural width and its
/// height when it may be at most `max_width` wide (text wraps to fit).
pub fn arrange<T: Copy>(
    items: &[Item<T>],
    x: i32,
    y: i32,
    width: i32,
    measure: &dyn Fn(T, i32) -> (i32, i32),
) -> (Vec<(T, PixelRect)>, i32) {
    let mut placed = Vec::new();
    let mut top = y;
    for item in items {
        top = match item {
            Item::Text { id, above, below } => {
                let h = measure(*id, width).1;
                placed.push((*id, PixelRect::new(x, top + above, width, h)));
                top + above + h + below
            }
            Item::Row {
                label,
                label_width,
                cells,
                above,
                below,
            } => {
                let h = row(
                    &mut placed,
                    *label,
                    *label_width,
                    cells,
                    (x, top + above, width),
                    measure,
                );
                top + above + h + below
            }
            Item::Buttons { left, right, above } => {
                let h = buttons(&mut placed, left, right, (x, top + above, width), measure);
                top + above + h
            }
            Item::Space(h) => top + h,
        };
    }
    (placed, top)
}

/// A row at (`x`, `y`), `width` wide; returns its height.
fn row<T: Copy>(
    placed: &mut Vec<(T, PixelRect)>,
    label: Option<T>,
    label_width: i32,
    cells: &[Cell<T>],
    (x, y, width): (i32, i32, i32),
    measure: &dyn Fn(T, i32) -> (i32, i32),
) -> i32 {
    let left = x + label_width.min(width);
    let right = x + width;
    let lines = wrap(cells, left, right, measure);
    let cells_height = lines_height(&lines);
    let label_height = label.map_or(0, |id| measure(id, label_width.max(1)).1);
    let height = cells_height.max(label_height);

    if let Some(id) = label {
        let top = y + (height - label_height) / 2;
        placed.push((id, PixelRect::new(x, top, label_width, label_height)));
    }
    let mut line_top = y + (height - cells_height) / 2;
    for line in &lines {
        let line_height = line.iter().map(|(c, _, _)| c.height).max().unwrap_or(0);
        for (cell, cx, cw) in line {
            let top = line_top + (line_height - cell.height) / 2;
            placed.push((cell.id, PixelRect::new(*cx, top, *cw, cell.height)));
        }
        line_top += line_height + LINE_GAP;
    }
    height
}

type Line<'a, T> = Vec<(&'a Cell<T>, i32, i32)>;

/// The cells on lines between `left` and `right`: each with its x and width.
fn wrap<'a, T: Copy>(
    cells: &'a [Cell<T>],
    left: i32,
    right: i32,
    measure: &dyn Fn(T, i32) -> (i32, i32),
) -> Vec<Line<'a, T>> {
    let mut lines: Vec<Line<'a, T>> = vec![Vec::new()];
    let mut at = left;
    let full = right - left;
    for (i, cell) in cells.iter().enumerate() {
        let rest = &cells[i + 1..];
        let first = lines.last().is_none_or(Vec::is_empty);
        // What it wants (a filling cell takes whatever is left, so it always fits).
        let wanted = match cell.width {
            Width::Fixed(w) => w,
            Width::Natural => measure(cell.id, full.max(1)).0,
            Width::Fill => 0,
        };
        let gap = if first || at + cell.gap + wanted > right {
            if !first {
                lines.push(Vec::new());
                at = left;
            }
            0
        } else {
            cell.gap
        };
        let room = right - at - gap;
        let w = cell_width(cell, room, room - reserved(rest, room, measure), measure);
        push_cell(&mut lines, cell, at + gap, w);
        at += gap + w;
    }
    lines.retain(|l| !l.is_empty());
    lines
}

fn push_cell<'a, T>(lines: &mut [Line<'a, T>], cell: &'a Cell<T>, x: i32, w: i32) {
    if let Some(line) = lines.last_mut() {
        line.push((cell, x, w));
    }
}

/// The width of `cell` with `room` left on its line; a filling cell takes `fill`, the room
/// the cells after it leave.
fn cell_width<T: Copy>(
    cell: &Cell<T>,
    room: i32,
    fill: i32,
    measure: &dyn Fn(T, i32) -> (i32, i32),
) -> i32 {
    match cell.width {
        Width::Fixed(w) => w,
        Width::Fill => fill.max(0),
        Width::Natural => measure(cell.id, room.max(1)).0.min(room.max(0)),
    }
}

/// What the cells after a filling one take on its line (with their gaps), so an edit box
/// that fills leaves room for the button after it.
fn reserved<T: Copy>(rest: &[Cell<T>], room: i32, measure: &dyn Fn(T, i32) -> (i32, i32)) -> i32 {
    rest.iter()
        .map(|c| {
            c.gap
                + match c.width {
                    Width::Fixed(w) => w,
                    Width::Fill => 0,
                    Width::Natural => measure(c.id, room.max(1)).0,
                }
        })
        .sum()
}

fn lines_height<T>(lines: &[Line<'_, T>]) -> i32 {
    let total: i32 = lines
        .iter()
        .map(|l| l.iter().map(|(c, _, _)| c.height).max().unwrap_or(0))
        .sum();
    total + LINE_GAP * (lines.len() as i32 - 1).max(0)
}

/// A button bar at (`x`, `y`), `width` wide; returns its height.
fn buttons<T: Copy>(
    placed: &mut Vec<(T, PixelRect)>,
    left: &[Cell<T>],
    right: &[Cell<T>],
    (x, y, width): (i32, i32, i32),
    measure: &dyn Fn(T, i32) -> (i32, i32),
) -> i32 {
    let height = left
        .iter()
        .chain(right)
        .map(|c| c.height)
        .max()
        .unwrap_or(0);
    let mut at = x;
    for (i, cell) in left.iter().enumerate() {
        let gap = if i == 0 { 0 } else { cell.gap };
        let w = cell_width(cell, width, width, measure);
        placed.push((cell.id, PixelRect::new(at + gap, y, w, cell.height)));
        at += gap + w;
    }
    let mut end = x + width;
    for (i, cell) in right.iter().enumerate().rev() {
        let w = cell_width(cell, width, width, measure);
        placed.push((cell.id, PixelRect::new(end - w, y, w, cell.height)));
        // The gap is the space before a cell, so the next one to the left keeps it.
        end -= w + if i == 0 { 0 } else { cell.gap };
    }
    height
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text of id n is n*10 px wide and wraps to 20 px lines.
    fn measure(id: i32, max: i32) -> (i32, i32) {
        let natural = id * 10;
        let lines = (natural + max - 1) / max.max(1);
        (natural, 20 * lines.max(1))
    }

    fn cell(id: i32, width: Width) -> Cell<i32> {
        Cell {
            id,
            width,
            height: 24,
            gap: 6,
        }
    }

    fn rect_of(placed: &[(i32, PixelRect)], id: i32) -> PixelRect {
        placed
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, r)| *r)
            .expect("placed")
    }

    #[test]
    fn text_spans_the_width_and_wraps() {
        let items = [Item::Text {
            id: 30,
            above: 12,
            below: 6,
        }];
        let (placed, bottom) = arrange(&items, 16, 10, 100, &measure);
        // 300 px of text in 100 px: three lines.
        assert_eq!(rect_of(&placed, 30), PixelRect::new(16, 22, 100, 60));
        assert_eq!(bottom, 10 + 12 + 60 + 6);
    }

    #[test]
    fn a_row_has_a_label_column_and_a_filling_control() {
        let items = [Item::Row {
            label: Some(5),
            label_width: 170,
            cells: vec![cell(1, Width::Fill)],
            above: 3,
            below: 3,
        }];
        let (placed, bottom) = arrange(&items, 0, 0, 500, &measure);
        assert_eq!(rect_of(&placed, 1), PixelRect::new(170, 3, 330, 24));
        // The 20 px label is centred on the 24 px control.
        assert_eq!(rect_of(&placed, 5), PixelRect::new(0, 5, 170, 20));
        assert_eq!(bottom, 30);
    }

    #[test]
    fn a_wrapping_label_makes_the_row_taller() {
        let items = [Item::Row {
            label: Some(30),
            label_width: 100,
            cells: vec![cell(1, Width::Fixed(50))],
            above: 0,
            below: 0,
        }];
        let (placed, bottom) = arrange(&items, 0, 0, 400, &measure);
        assert_eq!(bottom, 60);
        assert_eq!(rect_of(&placed, 1), PixelRect::new(100, 18, 50, 24));
    }

    #[test]
    fn cells_go_left_to_right_and_wrap() {
        let items = [Item::Row {
            label: None,
            label_width: 0,
            cells: vec![
                cell(8, Width::Natural),
                cell(8, Width::Natural),
                cell(9, Width::Natural),
            ],
            above: 0,
            below: 0,
        }];
        let (placed, bottom) = arrange(&items, 0, 0, 200, &measure);
        assert_eq!(placed[0].1, PixelRect::new(0, 0, 80, 24));
        assert_eq!(placed[1].1, PixelRect::new(86, 0, 80, 24));
        // 172 + 90 > 200: the third starts a line.
        assert_eq!(placed[2].1, PixelRect::new(0, 26, 90, 24));
        assert_eq!(bottom, 50);
    }

    #[test]
    fn fill_takes_the_rest_after_fixed_cells() {
        let items = [Item::Row {
            label: None,
            label_width: 100,
            cells: vec![cell(1, Width::Fill), cell(2, Width::Fixed(80))],
            above: 0,
            below: 0,
        }];
        let (placed, _) = arrange(&items, 0, 0, 400, &measure);
        // The edit box fills what the button after it leaves.
        assert_eq!(rect_of(&placed, 1), PixelRect::new(100, 0, 214, 24));
        assert_eq!(rect_of(&placed, 2), PixelRect::new(320, 0, 80, 24));
    }

    #[test]
    fn buttons_sit_at_both_edges() {
        let items = [Item::Buttons {
            left: vec![cell(10, Width::Natural)],
            right: vec![cell(7, Width::Fixed(76)), cell(8, Width::Fixed(76))],
            above: 16,
        }];
        let (placed, bottom) = arrange(&items, 16, 0, 400, &measure);
        assert_eq!(rect_of(&placed, 10), PixelRect::new(16, 16, 100, 24));
        assert_eq!(rect_of(&placed, 8), PixelRect::new(340, 16, 76, 24));
        assert_eq!(rect_of(&placed, 7), PixelRect::new(258, 16, 76, 24));
        assert_eq!(bottom, 40);
    }

    #[test]
    fn space_moves_down() {
        let (placed, bottom) = arrange::<i32>(&[Item::Space(12)], 0, 4, 10, &measure);
        assert!(placed.is_empty());
        assert_eq!(bottom, 16);
    }
}
