//! What a table paints besides its children, in the pieces of a table that
//! continues in several columns: the grid box, the collapsed borders and
//! the backgrounds of rows and columns in the cells.

use std::sync::Arc;

use crate::fragment::{
    BoxContent, BoxFragment, CellPaint, CollapsedEdge, PartBackground, TablePaint,
};
use crate::geom::{Point, Rect};

use super::EPSILON;
use super::slice::{Pos, RowPlace, Slicer};

/// The collapsed borders in each column, relative to the column in the
/// vertical axis.
type EdgesByColumn = Vec<Vec<CollapsedEdge>>;

impl Slicer<'_> {
    /// Gives `piece`, a piece of the table or table cell `b`, its part of the
    /// paint data. `edges` are the collapsed borders in its column, relative
    /// to the piece.
    pub(super) fn cut_table_paint(
        b: &BoxFragment,
        piece: &mut BoxFragment,
        edges: Vec<CollapsedEdge>,
    ) {
        let Some(slice) = piece.slice() else { return };
        let (offset, total) = (slice.offset(), slice.total());
        match &b.content {
            BoxContent::Table(paint) => {
                let below = b.border_rect.height - paint.grid.bottom();
                let grid = Rect {
                    y: paint.grid.y - offset,
                    height: (total - paint.grid.y - below).max(0.0),
                    ..paint.grid
                };
                piece.content = BoxContent::Table(Arc::new(TablePaint {
                    grid,
                    collapsed: paint.collapsed.is_some().then_some(edges),
                }));
            }
            BoxContent::TableCell(paint) if !paint.backgrounds.is_empty() => {
                let bottom = piece.border_rect.height;
                let moved = |part: &PartBackground| {
                    // The parts cover the whole cell.
                    let below = b.border_rect.height - part.clip.bottom();
                    PartBackground {
                        area: part.area.translate(Point::new(0.0, -offset)),
                        clip: Rect {
                            height: (bottom - below - part.clip.y).max(0.0),
                            ..part.clip
                        },
                        ..part.clone()
                    }
                };
                piece.content = BoxContent::TableCell(Arc::new(CellPaint {
                    backgrounds: paint.backgrounds.iter().map(moved).collect(),
                    ..(**paint).clone()
                }));
            }
            _ => {}
        }
    }

    /// The collapsed borders of the table `b` in the `count` columns from
    /// `first` on; empty for another box. `strip_y` is the top of `b` in the
    /// strip. The work is that of the parts that come out, not columns times
    /// borders: a long table can be in thousands of columns.
    pub(super) fn cut_edges(
        &mut self,
        b: &BoxFragment,
        (first, count): (usize, usize),
        strip_y: f32,
    ) -> EdgesByColumn {
        let edges = match &b.content {
            BoxContent::Table(paint) => paint.collapsed.as_deref(),
            _ => None,
        };
        let Some(edges) = edges else {
            return Vec::new();
        };
        let mut rows = std::mem::take(&mut self.rows);
        rows.sort_by(|a, b| a.strip.0.total_cmp(&b.strip.0));
        let mut out = vec![Vec::new(); count];
        for edge in edges {
            let mut add = |column: usize, y: f32, height: f32| {
                let list = column.checked_sub(first).and_then(|c| out.get_mut(c));
                if let Some(list) = list {
                    list.push(CollapsedEdge {
                        rect: Rect {
                            y,
                            height,
                            ..edge.rect
                        },
                        ..edge.clone()
                    });
                }
            };
            if edge.vertical {
                self.cut_vertical_edge(edge, &rows, strip_y, &mut add);
            } else {
                cut_horizontal_edge(edge, &rows, strip_y, &mut add);
            }
        }
        out
    }

    /// The parts of a vertical border: one in each column of the rows next to
    /// it. `rows` are in the order of the strip.
    fn cut_vertical_edge(
        &self,
        edge: &CollapsedEdge,
        rows: &[RowPlace],
        strip_y: f32,
        add: &mut dyn FnMut(usize, f32, f32),
    ) {
        let top = strip_y + edge.rect.y;
        let bottom = top + edge.rect.height;
        // The column of the last part and its top and bottom.
        let mut part: Option<(usize, f32, f32)> = None;
        let from = rows.partition_point(|row| row.strip.1 <= top);
        let beside = rows.get(from..).unwrap_or_default().iter();
        for row in beside.take_while(|row| row.strip.0 < bottom) {
            for column in row.start.column..=row.end.column {
                let Some((from, to)) = self.cut_row(row, column) else {
                    continue;
                };
                part = match part {
                    Some((c, a, z)) if c == column => Some((c, a.min(from), z.max(to))),
                    _ => {
                        if let Some((c, a, z)) = part {
                            add(c, a, z - a);
                        }
                        Some((column, from, to))
                    }
                };
            }
        }
        if let Some((c, a, z)) = part {
            add(c, a, z - a);
        }
    }

    /// The top and bottom of a row in a column.
    fn cut_row(&self, row: &RowPlace, column: usize) -> Option<(f32, f32)> {
        if column < row.start.column || column > row.end.column {
            return None;
        }
        let top = if column == row.start.column {
            row.start.y
        } else {
            0.0
        };
        let bottom = if column == row.end.column {
            row.end.y
        } else {
            self.columns.height(column)
        };
        (top < bottom).then_some((top, bottom))
    }
}

/// The parts of a horizontal border. Between two rows in different columns
/// it is below the first and above the second one (measured in Chromium
/// 148). `rows` are in the order of the strip.
fn cut_horizontal_edge(
    edge: &CollapsedEdge,
    rows: &[RowPlace],
    strip_y: f32,
    add: &mut dyn FnMut(usize, f32, f32),
) {
    let top = strip_y + edge.rect.y;
    let height = edge.rect.height;
    let middle = top + height / 2.0;
    let near = height + EPSILON;
    let is_near = |y: f32| (y - middle).abs() <= near;
    let mut place = |at: Pos, from: f32| add(at.column, (at.y + top - from).max(0.0), height);
    let below = rows.partition_point(|row| row.strip.0 < middle - near);
    let below = rows.get(below).filter(|row| is_near(row.strip.0));
    let above = rows.partition_point(|row| row.strip.1 <= middle + near);
    let above = above.checked_sub(1).and_then(|i| rows.get(i));
    let above = above.filter(|row| is_near(row.strip.1));
    if let Some(row) = below {
        place(row.start, row.strip.0);
    }
    // Both are the same border if the rows are in one column.
    if let Some(row) = above
        && below.is_none_or(|below| below.start.column != row.end.column)
    {
        place(row.end, row.strip.1);
    }
}
