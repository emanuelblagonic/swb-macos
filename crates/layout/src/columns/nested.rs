//! A multi-column container in the columns of another one. Where the outer
//! column ends, the inner columns go on in the next outer column: the inner
//! container has a row of columns in each outer column (measured in Chromium
//! 148). The last row is balanced.

use std::cell::Cell;

use crate::fragment::{BoxFragment, Fragment};
use crate::geom::Point;

use super::facts::FactMap;
use super::slice::{Columns, Content, Piece, Pos, Slicer, Tail, attach};
use super::split::Part;
use super::{ColumnFill, EPSILON, MAX_COLUMNS, Strip, Units, balance, has_content, margin_or_zero};

/// The heights of columns that are as dear as the visit of a box in the steps
/// of [`super::STEP_BUDGET`].
const COLUMNS_PER_STEP: usize = 64;

/// The rows of inner columns, from the outer column where they start.
struct Rows {
    /// The number of columns in a row.
    count: usize,
    /// The start of the first row.
    start: Pos,
    /// The last row, if the height of the container ends there: columns that
    /// do not fit in it are to the side of it.
    end: Option<usize>,
    columns: Columns,
}

impl Rows {
    /// The row of a column and its place in it.
    fn place(&self, column: usize) -> (usize, usize) {
        match self.end {
            Some(end) if column >= end * self.count => (end, column - end * self.count),
            _ => (column / self.count, column % self.count),
        }
    }

    /// The top of a row in its outer column.
    fn top(&self, row: usize) -> f32 {
        if row == 0 { self.start.y } else { 0.0 }
    }

    /// The same rows, where `row` and the rows after it are `height` px high.
    fn with_last(&self, row: usize, height: f32, steps: &Cell<usize>) -> Columns {
        let before = row * self.count;
        super::charge(steps, 1 + before / COLUMNS_PER_STEP);
        let first = (0..before).map(|c| self.columns.height(c)).collect();
        Columns {
            first,
            rest: height,
            limit: self.columns.limit,
            unit: self.columns.unit,
        }
    }
}

impl Slicer<'_> {
    /// Cuts the content of the nested multi-column container `b`, whose
    /// border box starts at `start`.
    pub(super) fn slice_nested(&mut self, b: &BoxFragment, strip: &Strip, start: Pos) -> Content {
        let left = b.border.left + b.padding.left;
        let mut content = Content::default();
        let mut at = Pos {
            y: start.y + b.border.top + b.padding.top,
            ..start
        };
        let mut limit = strip.limit;
        let count = strip.parts.as_ref().map_or(1, |parts| parts.len());
        let mut use_up = |height: f32| {
            if let Some(limit) = &mut limit {
                *limit = (*limit - height).max(strip.units.device_px());
            }
            limit
        };
        if let Some(parts) = &strip.parts {
            for (index, part) in parts.iter().enumerate() {
                let height = match part {
                    Part::Columns(root, facts) => {
                        let last = index + 1 == count;
                        let limit = use_up(0.0);
                        at = self.nested_rows(
                            strip,
                            (root, facts),
                            at,
                            limit,
                            last,
                            left,
                            &mut content,
                        );
                        root.border_rect.height / strip.sizes.count as f32
                    }
                    Part::Spanner(spanner) => {
                        at = self.nested_spanner(strip, spanner, at, left, &mut content);
                        spanner.border_rect.height
                    }
                };
                let _ = use_up(height);
            }
        } else {
            at = self.nested_rows(
                strip,
                strip.content(),
                at,
                strip.limit,
                true,
                left,
                &mut content,
            );
        }
        let bottom = b.border_rect.height - b.border.bottom - b.padding.bottom;
        content.end = Some((at, bottom));
        self.report.columns = self.report.columns.max(at.column + 1);
        content
    }

    /// Places a box that spans the inner columns at `at`; returns its end.
    fn nested_spanner(
        &mut self,
        strip: &Strip,
        spanner: &BoxFragment,
        at: Pos,
        left: f32,
        content: &mut Content,
    ) -> Pos {
        let margin = |m| margin_or_zero(m, strip.available);
        let mut at = self.skip(at, margin(&spanner.style.margin_top));
        let height = spanner.border_rect.height;
        if height > self.room(at) + EPSILON && at.y > EPSILON {
            self.shorten(height - self.room(at));
            at = self.next_column(at);
        }
        let sliced = self.slice_box(spanner, at, 0.0, Tail::default());
        for mut piece in sliced.pieces {
            piece.fragment.move_by(left, 0.0);
            content.pieces.push((content.pieces.len(), piece));
        }
        self.skip(sliced.end, margin(&spanner.style.margin_bottom))
    }

    /// Cuts the content `root` of the container of `strip` into rows of
    /// columns from `at` on, at most `limit` px high together, and returns
    /// their end. `left` is the left edge of the content box of the
    /// container.
    #[expect(clippy::too_many_arguments, reason = "the state of one walk")]
    fn nested_rows(
        &mut self,
        strip: &Strip,
        (root, facts): (&BoxFragment, &FactMap),
        at: Pos,
        limit: Option<f32>,
        last: bool,
        left: f32,
        content: &mut Content,
    ) -> Pos {
        let total = root.border_rect.height + facts.get(root).overflow;
        if total <= 0.0 && root.children.is_empty() {
            return at;
        }
        let least = strip.units.device_px();
        let mut rows = self.rows(strip.sizes.count, at, limit, (least, total));
        let balance = strip.style.rare().column_fill == ColumnFill::Balance || !last;
        let (end, height) = self.last_row(&rows, root, facts, balance.then_some(strip.units));
        rows.columns = rows.with_last(end, height, self.steps);
        if self.build {
            self.build_rows(strip, (root, facts), &rows, left, content);
        }
        Pos {
            column: at.column + end,
            y: rows.top(end) + height,
        }
    }

    /// The rows with all the height that the outer columns have.
    fn rows(
        &self,
        count: usize,
        start: Pos,
        limit: Option<f32>,
        (least, total): (f32, f32),
    ) -> Rows {
        let height = |row: usize| {
            let room = if row == 0 {
                self.room(start)
            } else {
                self.columns.height(start.column + row)
            };
            room.min(total).max(least)
        };
        let known = self.columns.first.len().saturating_sub(start.column) + 1;
        let mut left = limit.unwrap_or(f32::INFINITY);
        let mut first = Vec::new();
        let mut end = None;
        for row in 0.. {
            let height = height(row);
            if left <= height + EPSILON {
                end = Some(row);
                break;
            }
            if first.len() + count > MAX_COLUMNS || (limit.is_none() && row >= known) {
                break;
            }
            left -= height;
            first.extend(std::iter::repeat_n(height, count));
        }
        super::charge(self.steps, 1 + first.len() / COLUMNS_PER_STEP);
        Rows {
            count,
            start,
            end,
            columns: Columns {
                rest: end.map_or_else(|| height(known), |_| left.max(least)),
                first,
                limit: MAX_COLUMNS,
                unit: self.columns.unit,
            },
        }
    }

    /// The last row with content of `root` and its height: with `balance`
    /// (the layout units), the smallest one that has room for the content in the row.
    fn last_row(
        &mut self,
        rows: &Rows,
        root: &BoxFragment,
        facts: &FactMap,
        balance: Option<Units>,
    ) -> (usize, f32) {
        let mut slicer = Slicer::measuring(&rows.columns, facts, self.steps);
        let sliced = slicer.slice_box(root, Pos::default(), 0.0, Tail::default());
        let report = slicer.report;
        self.report.violated |= report.violated;
        self.shorten(report.shortage);
        let (last, full) = rows.place(report.columns - 1);
        let height = rows.columns.height(report.columns - 1);
        let used = sliced.end.y.min(height);
        let Some(units) = balance else {
            return (last, if full > 0 { height } else { used });
        };
        if report.too_high.is_some_and(|c| rows.place(c).0 == last) {
            return (last, height);
        }
        let allowed = ((last + 1) * rows.count).max(report.columns);
        // The columns before the last one can end with lost space, so only
        // the last one counts.
        let low = used / rows.count as f32;
        let mut measure = |height: f32| {
            let columns = rows.with_last(last, height, self.steps);
            let mut slicer = Slicer::measuring(&columns, facts, self.steps);
            slicer.slice_box(root, Pos::default(), 0.0, Tail::default());
            slicer.report
        };
        let height = balance::search((low, height), units, &mut measure, &|r| {
            r.columns <= allowed && (report.violated || !r.violated)
        });
        (last, height)
    }

    /// Makes the fragments of the rows.
    fn build_rows(
        &mut self,
        strip: &Strip,
        (root, facts): (&BoxFragment, &FactMap),
        rows: &Rows,
        left: f32,
        content: &mut Content,
    ) {
        let outer = self.origin;
        let place = |column: usize| {
            let (row, index) = rows.place(column);
            let x = left + strip.column_x(index);
            (rows.start.column + row, Point::new(x, rows.top(row)))
        };
        let origin = |column: usize| {
            let (column, at) = place(column);
            outer(column) + at
        };
        let mut slicer = Slicer::building(&rows.columns, facts, self.budget, &origin, self.steps);
        let sliced = slicer.slice_box(root, Pos::default(), 0.0, Tail::default());
        self.budget = slicer.budget;
        let mut filled: Vec<Vec<usize>> = Vec::new();
        for piece in sliced.pieces {
            let column = piece.column;
            let Fragment::Box(piece) = attach(piece, 0.0) else {
                continue;
            };
            let (row, index) = rows.place(column);
            if has_content(&piece) {
                if filled.len() <= row {
                    filled.resize_with(row + 1, Vec::new);
                }
                if let Some(filled) = filled.get_mut(row) {
                    filled.push(index);
                }
            }
            let (column, at) = place(column);
            for child in piece.children.iter() {
                let mut fragment = child.clone();
                fragment.move_by(at.x, at.y);
                let y = match &fragment {
                    Fragment::Box(b) => b.border_rect.y,
                    Fragment::Text(t) => t.rect.y,
                };
                let piece = Piece {
                    column,
                    y,
                    fragment,
                };
                content.pieces.push((content.pieces.len(), piece));
            }
        }
        for (row, filled) in filled.iter().enumerate() {
            let mut rules = Vec::new();
            let height = rows.columns.height(row * rows.count);
            strip.add_rules(filled, rows.top(row), height, &mut rules);
            let column = rows.start.column + row;
            content.rules.extend(rules.into_iter().map(|mut rule| {
                rule.x += left;
                (column, rule)
            }));
        }
    }
}
