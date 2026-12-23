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

impl Slicer<'_> {
    /// Gives `piece`, the piece of the table or table cell `b` in the column
    /// `column` with its top at `y`, its part of the paint data. `strip_y` is
    /// the top of `b` in the strip.
    pub(super) fn cut_table_paint(
        &self,
        b: &BoxFragment,
        piece: &mut BoxFragment,
        (column, y): (usize, f32),
        strip_y: f32,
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
                let edges = paint.collapsed.as_ref().map(|edges| {
                    // Only the rows of this column and the edges at them: a
                    // long table can be in thousands of columns.
                    let rows: Vec<&RowPlace> = self
                        .rows
                        .iter()
                        .filter(|r| (r.start.column..=r.end.column).contains(&column))
                        .collect();
                    let top = rows.iter().map(|r| r.strip.0).fold(f32::INFINITY, f32::min);
                    let bottom = rows
                        .iter()
                        .map(|r| r.strip.1)
                        .fold(f32::NEG_INFINITY, f32::max);
                    let mut cut = Vec::new();
                    for edge in edges {
                        // As far as `cut_edge` looks for a row.
                        let edge_y = strip_y + edge.rect.y;
                        let near = 2.0 * edge.rect.height + EPSILON;
                        let edge_bottom = edge_y + edge.rect.height;
                        if edge_y - near > bottom || edge_bottom + near < top {
                            continue;
                        }
                        let parts = self.cut_edge(edge, &rows, column, strip_y);
                        cut.extend(parts.map(|rect| CollapsedEdge {
                            rect: rect.translate(Point::new(0.0, -y)),
                            ..edge.clone()
                        }));
                    }
                    cut
                });
                piece.content = BoxContent::Table(Arc::new(TablePaint {
                    grid,
                    collapsed: edges,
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

    /// The parts of a collapsed border in a column with `rows`, relative to the column in
    /// the vertical axis. A horizontal border between two rows in different
    /// columns is below the first and above the second one (measured in
    /// Chrome 159).
    fn cut_edge(
        &self,
        edge: &CollapsedEdge,
        rows: &[&RowPlace],
        column: usize,
        strip_y: f32,
    ) -> impl Iterator<Item = Rect> + use<> {
        let top = strip_y + edge.rect.y;
        let bottom = top + edge.rect.height;
        if edge.vertical {
            let parts = rows.iter().filter_map(|row| {
                let from = top.max(row.strip.0);
                let to = bottom.min(row.strip.1);
                (from < to).then(|| self.cut_row(row, column))?
            });
            let part = parts.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            let rect = part.map(|(from, to)| Rect {
                y: from,
                height: to - from,
                ..edge.rect
            });
            return [rect, None].into_iter().flatten();
        }
        let middle = f32::midpoint(top, bottom);
        let near = |y: f32| (y - middle).abs() <= edge.rect.height + EPSILON;
        let place = |(at, from): (Pos, f32)| {
            (at.column == column).then(|| Rect {
                y: (at.y + top - from).max(0.0),
                ..edge.rect
            })
        };
        let below = rows.iter().find(|row| near(row.strip.0));
        let above = rows.iter().rev().find(|row| near(row.strip.1));
        let below = below.and_then(|row| place((row.start, row.strip.0)));
        let above = above.and_then(|row| place((row.end, row.strip.1)));
        // Both are the same border if the rows are in one column.
        let above = above.filter(|_| below.is_none());
        [below, above].into_iter().flatten()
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
