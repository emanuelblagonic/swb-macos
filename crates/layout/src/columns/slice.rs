//! The slicer: cuts the boxes of a column strip into columns (ADR 0079).
//!
//! A strip is the content of a multi-column container, laid out in one
//! column of unlimited height. The slicer walks it with a position in the
//! columns ([`Pos`]) and applies the rules of CSS Fragmentation 3
//! (<https://www.w3.org/TR/css-break-3/>): where a break is possible (§4.1),
//! `break-*`, `orphans` and `widows` (§3), margins at breaks (§5.2) and the
//! heights of the pieces (§5.4). A box that fits in the rest of its column
//! moves as a whole, without a look inside. A box that does not fit gives
//! one fragment per column.
//!
//! The same code runs without making fragments, to find the height of
//! balanced columns ([`Slicer::measuring`]).

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::Arc;

use swb_style::Display;

use crate::block::{CollapsedMargin, margin_or_zero};
use crate::fragment::{BoxContent, BoxFragment, Fragment};
use crate::geom::{Point, Rect};
use crate::positioned::is_absolute_containing_block;

use super::EPSILON;
use super::facts::{
    Break, ChildKind, FactMap, Items, avoids_breaks, float_top_margin, has_items, is_solid,
    strip_top,
};
use super::floats::{Floats, is_context};
use super::flow::{Around, FlowInfo, Fragmentation, HeightRule, LineBox, Slice, SlicePiece};
use super::items::{Child, Row, group_end, has_blank_end, in_flow_children, spans_rows};
use super::need::{Need, excess};

/// The most boxes that `break-after: avoid` and `break-before: avoid` keep
/// together: a bound for the search from each box.
const MAX_CHAIN: usize = 16;

/// A place in the columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub(super) struct Pos {
    pub(super) column: usize,
    /// The distance from the top of the column.
    pub(super) y: f32,
}

impl Pos {
    /// The later one of two places.
    pub(super) fn later(self, other: Pos) -> Pos {
        if other > self { other } else { self }
    }
}

/// The columns that the slicer fills.
#[derive(Clone, Debug)]
pub(super) struct Columns {
    /// The heights of the first columns.
    pub(super) first: Vec<f32>,
    /// The height of all the others.
    pub(super) rest: f32,
    /// The number of columns; the last one takes all that is left.
    pub(super) limit: usize,
    /// One layout unit (see [`super::Units`]).
    pub(super) unit: f32,
}

impl Columns {
    pub(super) fn height(&self, column: usize) -> f32 {
        if column + 1 >= self.limit {
            return f32::INFINITY;
        }
        self.first.get(column).copied().unwrap_or(self.rest)
    }
}

/// What must follow a box in its last column.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Tail {
    /// The height of all that should follow.
    pub(super) px: f32,
    /// The part of `px` that cannot go to another column alone: the bottom
    /// edges of the boxes that end with the box. The rest are the next
    /// boxes, if a break before them must be avoided.
    pub(super) edge: f32,
    /// True if the next boxes cannot be cut.
    pub(super) whole: bool,
}

/// What a pass over the strip found, for balancing.
#[derive(Clone, Copy, Debug)]
pub(super) struct Report {
    /// The number of columns used.
    pub(super) columns: usize,
    /// True if a break was made where it must be avoided, or something did
    /// not fit in a column.
    pub(super) violated: bool,
    /// The last column with a box that has no break inside and is higher
    /// than the column.
    pub(super) too_high: Option<usize>,
    /// The smallest height that columns must grow by to change a break.
    pub(super) shortage: f32,
}

/// A fragment in a column.
#[derive(Debug)]
pub(super) struct Piece {
    pub(super) column: usize,
    /// Its top in the column.
    pub(super) y: f32,
    pub(super) fragment: Fragment,
}

/// A cut box: its end and its pieces (none while measuring).
#[derive(Debug)]
pub(super) struct Sliced {
    pub(super) end: Pos,
    /// The end of the piece before the last one, if it does not reach the end
    /// of its column: when only the bottom border and padding of the box, or
    /// of its last child, go to the next column.
    pub(super) cut: Option<Pos>,
    pub(super) pieces: Vec<Piece>,
}

/// The cut content of a box.
#[derive(Debug, Default)]
pub(super) struct Content {
    /// The end of the in-flow content and its place in the strip, relative
    /// to the border box.
    pub(super) end: Option<(Pos, f32)>,
    /// [`Sliced::cut`] of the last child.
    pub(super) cut: Option<Pos>,
    /// The pieces with the index of their child.
    pub(super) pieces: Vec<(usize, Piece)>,
    /// The columns with their first and last baselines.
    pub(super) baselines: Vec<(usize, f32, f32)>,
    /// The ends of content that is higher than its column.
    pub(super) tall: Vec<(usize, f32)>,
    /// The column rules of a nested container in each column.
    pub(super) rules: Vec<(usize, Rect)>,
}

/// The slicer of a strip.
pub(super) struct Slicer<'a> {
    pub(super) columns: &'a Columns,
    pub(super) facts: &'a FactMap,
    pub(super) report: Report,
    /// True to make the fragments.
    pub(super) build: bool,
    /// The number of fragments that the slicer may still make.
    pub(super) budget: usize,
    /// The origin of a column.
    pub(super) origin: &'a dyn Fn(usize) -> Point,
    /// The boxes that the measuring walks may still visit.
    pub(super) steps: &'a Cell<usize>,
    /// The places of the table rows cut so far, for the collapsed borders.
    pub(super) rows: Vec<RowPlace>,
    /// The forced breaks: the end in the strip of the content before each,
    /// with its margin, and the start of the content after it.
    pub(super) forced: Vec<(f32, f32)>,
    /// The lowest end in the strip, since the last forced break, of the boxes
    /// that were not cut and of the absolutely positioned boxes.
    pub(super) reached: f32,
    /// True at the top of a box with a fixed height that fits in its column:
    /// its first content stays there and overflows the column, as no break
    /// is possible before it (measured in Chromium 148).
    confined: bool,
    /// The floats of the block formatting context that the slicer is in.
    pub(super) floats: Floats,
}

impl<'a> Slicer<'a> {
    pub(super) fn building(
        columns: &'a Columns,
        facts: &'a FactMap,
        budget: usize,
        origin: &'a dyn Fn(usize) -> Point,
        steps: &'a Cell<usize>,
    ) -> Self {
        Slicer {
            columns,
            facts,
            report: Report {
                columns: 1,
                violated: false,
                too_high: None,
                shortage: f32::INFINITY,
            },
            build: true,
            budget,
            origin,
            steps,
            rows: Vec::new(),
            forced: Vec::new(),
            reached: 0.0,
            confined: false,
            floats: Floats::default(),
        }
    }

    /// A slicer that makes no fragments.
    pub(super) fn measuring(
        columns: &'a Columns,
        facts: &'a FactMap,
        steps: &'a Cell<usize>,
    ) -> Self {
        let origin = &|_| Point::new(0.0, 0.0);
        Slicer {
            build: false,
            ..Slicer::building(columns, facts, usize::MAX, origin, steps)
        }
    }

    // ----- Positions -----

    pub(super) fn room(&self, at: Pos) -> f32 {
        self.columns.height(at.column) - at.y
    }

    pub(super) fn next_column(&self, at: Pos) -> Pos {
        Pos {
            column: (at.column + 1).min(self.columns.limit.saturating_sub(1)),
            y: 0.0,
        }
    }

    /// The place `gap` px below `at`, where `gap` is a margin or another
    /// distance between boxes: what does not fit in the column is lost
    /// (§5.2).
    pub(super) fn skip(&self, at: Pos, gap: f32) -> Pos {
        if gap > 0.0 && gap >= self.room(at) - EPSILON {
            self.next_column(at)
        } else {
            Pos {
                y: at.y + gap,
                ..at
            }
        }
    }

    /// The place `height` px of content after `at`: it continues in the
    /// next columns.
    pub(super) fn advance(&self, at: Pos, height: f32) -> Pos {
        let mut at = at;
        let mut left = height;
        while left > EPSILON && left > self.room(at) + EPSILON {
            super::charge(self.steps, 1);
            left -= self.room(at).max(0.0);
            at = self.next_column(at);
            let rest = self.columns.rest;
            if at.column >= self.columns.first.len() && rest > 0.0 && left > rest {
                let last = self.columns.limit.saturating_sub(1);
                let whole = ((left - EPSILON) / rest).floor().max(0.0) as usize;
                let whole = whole.min(last.saturating_sub(at.column));
                at.column += whole;
                left -= whole as f32 * rest;
            }
        }
        Pos {
            y: at.y + left,
            ..at
        }
    }

    pub(super) fn shorten(&mut self, shortage: f32) {
        if shortage > 0.0 {
            self.report.shortage = self.report.shortage.min(shortage);
        }
    }

    // ----- Boxes -----

    /// Cuts the box `b`, whose top is at `start` and at `strip_y` in the
    /// strip. `tail` must follow it in its last column. The recursion
    /// depth is bounded by the depth of the box tree.
    pub(super) fn slice_box(
        &mut self,
        b: &BoxFragment,
        start: Pos,
        strip_y: f32,
        tail: Tail,
    ) -> Sliced {
        self.report.columns = self.report.columns.max(start.column + 1);
        let height = b.border_rect.height;
        let facts = self.facts.get(b);
        let room = self.room(start);
        // A box that cannot have both what follows it and its lines together
        // keeps its lines.
        let keeps = avoids_breaks(b) && height + tail.edge <= room + EPSILON;
        let after = if keeps { tail.edge } else { tail.px };
        let whole = height + after.max(facts.overflow);
        let solid = is_solid(b);
        // The walk must meet the containing blocks of positioned boxes that go
        // on around them.
        let inside = facts.reach <= 0.0 && (facts.rise <= 0.0 || !self.build);
        let fits = !facts.forced && inside && whole <= room + EPSILON;
        if !self.build {
            // The loops below visit each child and line of a box that is cut.
            let lines = b.flow().map_or(0, |f| f.lines.len());
            let inside = if solid || fits {
                0
            } else {
                b.children.len() + lines
            };
            if !super::charge(self.steps, 1 + inside) {
                self.report.violated = true;
                return self.whole(b, start);
            }
        }
        if solid || fits || self.budget == 0 {
            if height > room + EPSILON {
                self.report.violated = true;
                self.report.too_high = self.report.too_high.max(Some(start.column));
                self.shorten(height - room);
            }
            self.reached = self.reached.max(strip_y + height + facts.overflow);
            self.note_whole_rows(b, start, strip_y);
            return self.whole(b, start);
        }
        // The rows of this table only.
        let is_table = matches!(b.content, BoxContent::Table(_));
        let outer_rows = is_table.then(|| std::mem::take(&mut self.rows));
        if !facts.forced && height > room + EPSILON && avoids_breaks(b) {
            self.report.violated = true;
            self.shorten(height - room);
        }
        if !facts.forced {
            self.shorten(whole - room);
        }
        let top_edge = b.border.top + b.padding.top;
        if top_edge > room + EPSILON && Items::of(b) != Items::Grid {
            self.report.violated = true;
            self.shorten(top_edge - room);
        }
        let rule = b.flow().map_or_else(|| style_rule(b), |f| f.height);
        let bottom_edge = b.border.bottom + b.padding.bottom;
        let reserve = match rule {
            HeightRule::Content => Tail {
                px: bottom_edge + tail.px,
                edge: bottom_edge + tail.edge,
                whole: tail.whole,
            },
            HeightRule::AtLeast | HeightRule::Exact => Tail::default(),
        };
        let flow = b.flow();
        let confined = self.confined;
        if rule == HeightRule::Exact {
            self.confined = height <= room + EPSILON;
        }
        let content = if let Some(strip) = flow.and_then(|f| f.strip.as_deref()) {
            self.slice_nested(b, strip, start)
        } else if let Some(flow) = flow.filter(|f| !f.lines.is_empty()) {
            self.slice_lines(b, flow, start, strip_y, reserve)
        } else {
            self.slice_children(b, start, strip_y, reserve)
        };
        self.confined = confined;
        let (end, cut) = self.end_of(b, start, rule, &content);
        let over = end.y - self.columns.height(end.column);
        if over > EPSILON {
            self.report.violated = true;
            self.shorten(over);
        }
        if content.end.is_none() || rule == HeightRule::Exact {
            self.shorten_blank(start, end);
        }
        self.report.columns = self.report.columns.max(end.column + 1);
        self.note_places(b, strip_y, start, end);
        let lowest = content.pieces.iter().map(|(_, p)| p.column).max();
        let last = end.column.max(lowest.unwrap_or(0));
        let pieces = if self.build && last - start.column >= self.budget {
            self.budget = 0;
            self.whole(b, start).pieces
        } else if self.build {
            self.pieces(b, start, end, cut, content, strip_y)
        } else {
            Vec::new()
        };
        if let Some(rows) = outer_rows {
            self.rows = rows;
        }
        Sliced { end, cut, pieces }
    }

    /// Notes the shortage of a box whose height was cut without regard to its
    /// content: the growth that takes away the last of its columns.
    fn shorten_blank(&mut self, start: Pos, end: Pos) {
        // Only these columns grow.
        let first = start.column.max(self.columns.first.len());
        let count = end.column.saturating_sub(first);
        if count > 0 {
            self.shorten(end.y / count as f32);
        }
    }

    /// Notes the place of the cut box `b` if it is a table row, and counts the
    /// columns of the absolutely positioned boxes that go on below it if it is
    /// their containing block. It is at `strip_y` in the strip.
    fn note_places(&mut self, b: &BoxFragment, strip_y: f32, start: Pos, end: Pos) {
        if b.style.display == Display::TableRow {
            self.rows.push(RowPlace {
                strip: (strip_y, strip_y + b.border_rect.height),
                start,
                end,
            });
        }
        let facts = self.facts.get(b);
        let reach = facts.reach;
        if reach > 0.0 && (facts.holds || is_absolute_containing_block(b)) {
            let last = self.advance(end, reach);
            if last.column > end.column {
                self.shorten(last.y);
            }
            self.report.columns = self.report.columns.max(last.column + 1);
            self.reached = self.reached.max(strip_y + b.border_rect.height + reach);
        }
    }

    /// The places above the box `b`, which starts at `start`, and below it,
    /// from `end` on, for the absolutely positioned boxes in it. `offset` is
    /// the height of `b` in the columns.
    fn places_around(
        &mut self,
        b: &BoxFragment,
        (start, end): (Pos, Pos),
        offset: f32,
    ) -> Option<Arc<Around>> {
        let facts = self.facts.get(b);
        let is_block = facts.holds || is_absolute_containing_block(b);
        if !is_block || !facts.reaches() {
            return None;
        }
        let first = (self.origin)(start.column) + Point::new(0.0, start.y);
        let place = |slicer: &Self, at: Pos, offset: f32, height: f32| SlicePiece {
            origin: (slicer.origin)(at.column) + Point::new(0.0, at.y) - first,
            offset,
            height,
        };
        let mut around = Around::default();
        let (mut at, mut left, mut above) = (start, facts.rise, 0.0);
        while left > EPSILON && self.budget > 0 {
            self.budget -= 1;
            above -= at.y;
            left -= at.y;
            let top = Pos { y: 0.0, ..at };
            around.above.push(place(self, top, above, at.y));
            let Some(column) = at.column.checked_sub(1) else {
                break;
            };
            let y = self.columns.height(column);
            at = Pos { column, y };
        }
        around.above.reverse();
        let (mut at, mut left, mut below) = (end, facts.reach, offset);
        while left > -EPSILON && self.budget > 0 {
            self.budget -= 1;
            let height = self.room(at).max(0.0);
            around.below.push(place(self, at, below, height));
            left -= height;
            below += height;
            if at.column + 1 >= self.columns.limit {
                break;
            }
            // One column more than the measured height needs: a box can start
            // at the end of the last one.
            at = self.next_column(at);
        }
        Some(Arc::new(around))
    }

    /// Notes the places of the rows in `b`, a row or a row group that is
    /// not cut.
    fn note_whole_rows(&mut self, b: &BoxFragment, start: Pos, strip_y: f32) {
        if !self.build {
            return;
        }
        match b.style.display {
            Display::TableRow => self.rows.push(RowPlace {
                strip: (strip_y, strip_y + b.border_rect.height),
                start,
                end: Pos {
                    y: start.y + b.border_rect.height,
                    ..start
                },
            }),
            _ if is_row_group(b) => {
                for child in b.children.iter() {
                    if let Fragment::Box(row) = child {
                        let y = row.border_rect.y;
                        let at = Pos {
                            y: start.y + y,
                            ..start
                        };
                        self.note_whole_rows(row, at, strip_y + y);
                    }
                }
            }
            _ => {}
        }
    }

    /// A box that moves as a whole.
    fn whole(&mut self, b: &BoxFragment, start: Pos) -> Sliced {
        Sliced {
            end: Pos {
                y: start.y + b.border_rect.height,
                ..start
            },
            cut: None,
            pieces: if self.build {
                vec![Piece {
                    column: start.column,
                    y: start.y,
                    fragment: Fragment::Box(b.clone()),
                }]
            } else {
                Vec::new()
            },
        }
    }

    /// The end of the box `b` after its content, and [`Sliced::cut`].
    fn end_of(
        &self,
        b: &BoxFragment,
        start: Pos,
        rule: HeightRule,
        content: &Content,
    ) -> (Pos, Option<Pos>) {
        let height = b.border_rect.height;
        let top_edge = b.border.top + b.padding.top;
        let bottom_edge = b.border.bottom + b.padding.bottom;
        // The end by the height of the box: the edges are not cut, the area
        // between them is.
        let by_height = || {
            let top = Pos {
                y: start.y + top_edge,
                ..start
            };
            let inner = (height - top_edge - bottom_edge).max(0.0);
            self.advance(top, inner)
        };
        let (at, gap) = match (content.end, rule) {
            (None, _) | (_, HeightRule::Exact) => (by_height(), 0.0),
            (Some((at, bottom)), HeightRule::Content) => (at, height - bottom_edge - bottom),
            (Some((at, _)), HeightRule::AtLeast) => {
                let least = by_height();
                (if least > at { least } else { at }, 0.0)
            }
        };
        let column = self.columns.height(at.column);
        // The margin after the last child is lost at the end of a column.
        let after = Pos {
            y: (at.y + gap).min(column.max(at.y)),
            ..at
        };
        let (mut end, mut cut) = (
            Pos {
                y: after.y + bottom_edge,
                ..after
            },
            None,
        );
        if bottom_edge > 0.0 && end.y > column + EPSILON && at.y > EPSILON {
            // A cell is as long as its row (measured in Chromium 148).
            let is_cell = b.style.display == Display::TableCell;
            cut = (!is_cell).then_some(at);
            end = Pos {
                y: bottom_edge,
                ..self.next_column(at)
            };
        }
        if cut.is_none() && rule == HeightRule::Content {
            cut = content.cut.filter(|cut| cut.column + 1 == end.column);
        }
        (end, cut)
    }

    /// The end of the last row of the row group `b` in each column from
    /// `first` on, with the spacing after it: the pieces of the group end
    /// there and not at the end of the column (measured in Chromium 148).
    /// Empty for other boxes.
    fn rows_ends(
        &self,
        b: &BoxFragment,
        first: usize,
        by_column: &[Vec<(usize, Piece)>],
    ) -> Vec<Option<f32>> {
        if !is_row_group(b) {
            return Vec::new();
        }
        let rect = |index: usize| match b.children.get(index) {
            Some(Fragment::Box(row)) => row.border_rect,
            _ => Rect::default(),
        };
        let end = |(index, piece): &(usize, Piece)| match &piece.fragment {
            Fragment::Box(row) => {
                let gap = (rect(index + 1).y - rect(*index).bottom()).max(0.0);
                piece.y + row.border_rect.height + gap
            }
            Fragment::Text(_) => 0.0,
        };
        let ends = (first..).zip(by_column).map(|(column, rows)| {
            let end = rows.iter().map(end).reduce(f32::max)?;
            Some(end.min(self.columns.height(column)))
        });
        ends.collect()
    }

    /// The fragments of the box `b` from `start` to `end` with its content.
    fn pieces(
        &mut self,
        b: &BoxFragment,
        start: Pos,
        end: Pos,
        cut: Option<Pos>,
        content: Content,
        start_strip: f32,
    ) -> Vec<Piece> {
        let last_child = content.pieces.iter().map(|(_, p)| p.column).max();
        let last = end.column.max(last_child.unwrap_or(0));
        let count = (last + 1).saturating_sub(start.column);
        self.budget = self.budget.saturating_sub(count);
        let by_column = pieces_by_column(content.pieces, start.column, count);
        // The end of what is not cut in each column.
        let mut tall = vec![0.0_f32; count];
        if let Some(first) = tall.first_mut() {
            *first = start.y + b.border.top + b.padding.top;
            if Items::of(b) == Items::Grid {
                *first = first.min(self.columns.height(start.column));
            }
        }
        for (column, y) in &content.tall {
            if let Some(tall) = tall.get_mut(column.saturating_sub(start.column)) {
                *tall = tall.max(*y);
            }
        }
        let tall = |column: usize| tall.get(column - start.column).copied().unwrap_or(0.0);
        let rows_end = self.rows_ends(b, start.column, &by_column);
        let extent = |column: usize| {
            let top = if column == start.column { start.y } else { 0.0 };
            let bottom = if column == end.column {
                end.y
            } else if column > end.column {
                top
            } else if let Some(cut) = cut.filter(|c| c.column == column) {
                cut.y
            } else if let Some(end) = rows_end.get(column - start.column).copied().flatten() {
                end
            } else {
                self.columns.height(column).max(tall(column))
            };
            (top, (bottom - top).max(0.0))
        };
        let first = (self.origin)(start.column) + Point::new(0.0, start.y);
        let mut offset = 0.0;
        let places: Arc<[SlicePiece]> = (start.column..=last)
            .map(|column| {
                let (y, height) = extent(column);
                let place = SlicePiece {
                    origin: (self.origin)(column) + Point::new(0.0, y) - first,
                    offset,
                    height,
                };
                offset += height;
                place
            })
            .collect();
        let slice = Slice {
            around: self.places_around(b, (start, end), offset),
            ..whole_slice(b, &places)
        };
        let mut out = Vec::with_capacity(count);
        let edges = self.cut_edges(b, (start.column, count), start_strip);
        let mut edges = edges.into_iter();
        // Both are in the order of the columns.
        let mut content_rules = content.rules.into_iter().peekable();
        let mut baselines = content.baselines.into_iter().peekable();
        for (column, mut children) in (start.column..).zip(by_column) {
            let (y, height) = extent(column);
            children.sort_by_key(|(index, _)| *index);
            let children = children.into_iter().map(|(_, p)| attach(p, y)).collect();
            let place = Slice {
                index: column - start.column,
                pieces: Arc::clone(&places),
                ..slice.clone()
            };
            let mut rules = Vec::new();
            while let Some((_, rule)) = content_rules.next_if(|(c, _)| *c <= column) {
                rules.push(rule.translate(Point::new(0.0, -y)));
            }
            let mut fragment = piece_of(b, height, children, place, rules);
            let mut edges = edges.next().unwrap_or_default();
            for edge in &mut edges {
                edge.rect.y -= y;
            }
            Self::cut_table_paint(b, &mut fragment, edges);
            if column != start.column {
                fragment.border.top = 0.0;
                fragment.padding.top = 0.0;
            }
            if column != end.column {
                fragment.border.bottom = 0.0;
                fragment.padding.bottom = 0.0;
            }
            if let Some((_, a, z)) = baselines.next_if(|(c, ..)| *c <= column) {
                fragment.first_baseline = Some(a - y);
                fragment.last_baseline = Some(z - y);
            }
            out.push(Piece {
                column,
                y,
                fragment: Fragment::Box(fragment),
            });
        }
        out
    }

    // ----- Lines -----

    /// Cuts the lines of the block container `b` (§3.3 `orphans`,
    /// `widows`; the choices beyond the specification are measured in
    /// Chromium 148).
    fn slice_lines(
        &mut self,
        b: &BoxFragment,
        flow: &FlowInfo,
        start: Pos,
        strip_y: f32,
        reserve: Tail,
    ) -> Content {
        let lines = flow.lines.as_slice();
        let runs = self.line_runs(b, flow, start, reserve);
        let mut content = Content::default();
        if let (Some(run), Some(line)) = (runs.last(), lines.last()) {
            content.end = Some((
                Pos {
                    column: run.at.column,
                    y: run.at.y + line.bottom - run.top,
                },
                line.bottom,
            ));
        }
        for run in &runs {
            self.report.columns = self.report.columns.max(run.at.column + 1);
            if let Some(last) = lines.get(run.lines.end - 1) {
                content
                    .tall
                    .push((run.at.column, run.at.y + last.bottom - run.top));
            }
            if !self.build {
                continue;
            }
            let dy = run.at.y - run.top;
            let ends = (lines.get(run.lines.start), lines.get(run.lines.end - 1));
            if let (Some(first), Some(last)) = ends {
                let entry = (run.at.column, first.baseline + dy, last.baseline + dy);
                content.baselines.push(entry);
            }
        }
        self.slice_line_children(b, lines, &runs, start, strip_y, &mut content);
        content
    }

    /// The runs of lines between the breaks.
    fn line_runs(
        &mut self,
        b: &BoxFragment,
        flow: &FlowInfo,
        start: Pos,
        reserve: Tail,
    ) -> Vec<LineRun> {
        let lines = flow.lines.as_slice();
        let inherited = b.style.rare_inherited();
        let orphans = usize::try_from(inherited.orphans).unwrap_or(1).max(1);
        let widows = usize::try_from(inherited.widows).unwrap_or(1).max(1);
        let inner_bottom = b.border_rect.height - b.border.bottom - b.padding.bottom;
        let end = lines.last().map_or(0.0, |l| l.bottom);
        let tail = reserve.below((inner_bottom - end).max(0.0));
        let mut runs: Vec<LineRun> = Vec::new();
        let mut next = 0;
        let mut at = self.skip(start, lines.first().map_or(0.0, |l| l.top - flow.shift));
        while let Some(line) = lines.get(next) {
            let top = line.top;
            let room = self.room(at);
            let left = lines.len() - next;
            let rest = lines.get(next..).unwrap_or_default();
            let fits = rest.partition_point(|l| l.bottom - top <= room + EPSILON);
            let first = runs.is_empty();
            // Lines that cannot leave each other without a violation do so
            // only for the edges below them.
            let least = if first { orphans } else { 1 };
            let next_room = self.columns.height(at.column + 1);
            let moved = lines.len().checked_sub(widows).and_then(|i| lines.get(i));
            let fits_next = moved.is_some_and(|l| end - l.top + tail.px <= next_room + EPSILON);
            let after = if left < least + widows && !tail.whole || !fits_next {
                tail.edge
            } else {
                tail.px
            };
            let whole = end - top + after;
            let mut take = fits;
            if fits == left && whole > room + EPSILON {
                // The lines fit, but not what follows them.
                self.shorten(whole - room);
                take = left.saturating_sub(widows).max(least);
                if take >= left {
                    take = left - 1;
                }
            } else if fits < left {
                if let Some(over) = rest.get(fits) {
                    self.shorten(over.bottom - top - room);
                }
                let after = left - fits;
                if after < widows {
                    let pulled = fits.saturating_sub(widows - after);
                    if first || pulled > 0 {
                        take = pulled.max(orphans).min(fits);
                    }
                }
                if first && take < orphans {
                    self.report.violated = true;
                    if let Some(needed) = rest.get(orphans.min(left) - 1) {
                        self.shorten(needed.bottom - top - room);
                    }
                }
            }
            if take == 0 {
                let taller = self.columns.height(at.column + 1) > self.columns.height(at.column);
                let stays = first && self.confined;
                let is_better = at.y > EPSILON || taller && at.column + 1 < self.columns.limit;
                if is_better && !stays {
                    at = self.next_column(at);
                    continue;
                }
                self.report.violated = true;
                self.shorten(line.bottom - top - room);
                take = 1;
            }
            // The last row of an inner container starts in the middle of the
            // lines: its columns have room for as many lines as at the start
            // and the end of a paragraph (measured in Chromium 148).
            let together = orphans.max(widows).min(left);
            if !first
                && at.column == self.columns.first.len()
                && take < together
                && let Some(needed) = rest.get(together - 1)
            {
                self.report.violated = true;
                self.shorten(needed.bottom - top - room);
            }
            runs.push(LineRun {
                lines: next..next + take,
                at,
                top,
            });
            next += take;
            at = self.next_column(at);
        }
        runs
    }

    /// Places the fragments of the lines and the floats and placeholders
    /// among them.
    fn slice_line_children(
        &mut self,
        b: &BoxFragment,
        lines: &[LineBox],
        runs: &[LineRun],
        start: Pos,
        strip_y: f32,
        content: &mut Content,
    ) {
        // The place of `y` of the strip on or after the line above it.
        let place = |slicer: &Self, y: f32, above: f32| {
            let line = lines
                .partition_point(|l| l.top <= y + EPSILON)
                .saturating_sub(1);
            let run = runs.partition_point(|r| r.lines.end <= line);
            match runs.get(run) {
                Some(run) if y + EPSILON >= run.top => Pos {
                    column: run.at.column,
                    y: run.at.y + y - run.top,
                },
                _ => slicer.float_place(start, y, above),
            }
        };
        let mut line = 0;
        for (index, fragment) in b.children.iter().enumerate() {
            while lines.get(line).is_some_and(|l| l.end <= index) {
                line += 1;
            }
            let on_line = lines.get(line).filter(|l| l.start <= index);
            if let Fragment::Box(child) = fragment
                && ChildKind::of(b, child) == ChildKind::Float
            {
                let above = float_top_margin(b, child);
                let at = place(self, strip_top(b, child) - above, above);
                self.slice_float(b, (index, child), at, strip_y, content);
                continue;
            }
            if !self.build {
                continue;
            }
            let rect = match fragment {
                Fragment::Box(child) => child.border_rect,
                Fragment::Text(text) => text.rect,
            };
            let at = match on_line {
                Some(line) => {
                    let at = place(self, line.top, 0.0);
                    Pos {
                        y: at.y + rect.y - line.top,
                        ..at
                    }
                }
                None => place(self, rect.y, 0.0),
            };
            content.pieces.push((
                index,
                Piece {
                    column: at.column,
                    y: at.y,
                    fragment: fragment.clone(),
                },
            ));
        }
    }

    // ----- Children -----

    /// Cuts the children of a box without lines.
    fn slice_children(
        &mut self,
        b: &BoxFragment,
        start: Pos,
        strip_y: f32,
        reserve: Tail,
    ) -> Content {
        let parallel = is_parallel(b);
        let kind = Items::of(b);
        let beside = parallel && kind != Items::Column;
        let flow = in_flow_children(b, parallel);
        // The bottom edge of a flex or grid container goes to the next column
        // alone.
        let reserve = if has_items(b) {
            Tail::default()
        } else {
            reserve
        };
        let mut content = Content::default();
        let mut cursor = Cursor {
            strip: b.flow().map_or(0.0, |f| f.shift),
            at: start,
            open: BinaryHeap::new(),
        };
        // The next child that is not in flow, in document order.
        let mut others = 0;
        let mut previous: Option<(Break, f32)> = None;
        let mut next = 0;
        while next < flow.len() {
            let end = group_end(&flow, next, beside);
            let group = flow.get(next..end).unwrap_or_default();
            let Some(first) = group.first() else { break };
            if !parallel {
                let range = others..first.index;
                self.slice_others(b, range, start, &cursor, strip_y, &mut content);
                others = first.index + 1;
            }
            let tail = self.tail_after(b, &flow, end, reserve);
            Self::fold(&mut cursor, first.high());
            let row = Row::of(b, kind, group);
            let at = self.place_group(&row, &cursor, previous, tail, strip_y);
            let mut group_bottom = at;
            let from = content.pieces.len();
            let lowest = group.iter().map(Child::low).fold(first.low(), f32::max);
            for child in group {
                let own = self.place_item(&row, child, at);
                let tail = if child.low() + EPSILON >= lowest {
                    tail
                } else {
                    Tail::default()
                };
                let outer = (parallel || is_context(child.fragment))
                    .then(|| std::mem::take(&mut self.floats));
                let sliced = self.slice_box(child.fragment, own, strip_y + child.top, tail);
                if let Some(outer) = outer {
                    self.floats = outer;
                }
                content.tall.push((sliced.end.column, sliced.end.y));
                content.cut = sliced.cut.filter(|_| !parallel);
                if !spans_rows(b, child) {
                    let end = self.row_end(&row, child, at, sliced.end);
                    if end > group_bottom {
                        group_bottom = end;
                    }
                    cursor.open.push(OpenEnd {
                        bottom: child.low(),
                        end,
                    });
                }
                push_pieces(&mut content, b, child.index, child.fragment, sliced.pieces);
            }
            self.confined = false;
            if self.build && (parallel && group.len() > 1 || kind == Items::Grid) {
                self.stretch(b, group, lowest, group_bottom, from, &mut content);
            }
            if !parallel {
                self.leave_floats(b, first, strip_y, from, &mut content);
                self.geometry(b, first, from, &mut content);
            }
            if (!parallel || kind == Items::Column)
                && let Some(OpenEnd { bottom, end }) = cursor.open.pop()
            {
                (cursor.strip, cursor.at) = (bottom, end);
            }
            let after = group.iter().map(|c| self.facts.get(c.fragment).after).max();
            let forced = self.facts.get(b).forced;
            previous = after.map(|after| {
                let margin = match group {
                    [child] if forced => edge_margin(child.fragment, false).solve(),
                    _ => 0.0,
                };
                (after, margin)
            });
            next = end;
        }
        Self::fold(&mut cursor, f32::INFINITY);
        let own = flow.iter().filter(|c| !spans_rows(b, c));
        if let Some(last) = own.map(Child::low).reduce(f32::max)
            && content.end.is_none_or(|(_, y)| y <= last + EPSILON)
        {
            content.end = Some((cursor.at, last));
        }
        if parallel {
            others = 0;
        }
        let range = others..b.children.len();
        self.slice_others(b, range, start, &cursor, strip_y, &mut content);
        content
    }

    /// The place of the top of `row`, a group of children that start together,
    /// after the break before it, if there is one. `cursor` is at the end of the
    /// children above the group. `tail` px must follow it.
    fn place_group(
        &mut self,
        row: &Row<'_, '_>,
        cursor: &Cursor,
        previous: Option<(Break, f32)>,
        tail: Tail,
        strip_y: f32,
    ) -> Pos {
        let Some(first) = row.children.first() else {
            return cursor.at;
        };
        let group = row.children;
        let before = group
            .iter()
            .map(|c| self.facts.get(c.fragment).before)
            .max();
        let mut boundary = previous.map(|(after, _)| after.max(before.unwrap_or_default()));
        if previous.is_none() && row.leaves(first.top) {
            boundary = before.map(|b| if b == Break::Forced { b } else { Break::Auto });
        }
        let below = previous.map_or(0.0, |(_, margin)| margin);
        if boundary == Some(Break::Forced) {
            // The margin after a forced break stays (§5.2).
            let margin = if row.items == Items::None {
                edge_margin(first.fragment, true).solve()
            } else {
                0.0
            };
            let above = strip_y + cursor.strip + below;
            let above = above.max(std::mem::take(&mut self.reached));
            self.forced.push((above, strip_y + row.top - margin));
            return Pos {
                y: margin,
                ..self.next_column(cursor.at)
            };
        }
        let distance = row.top - cursor.strip;
        let mut at = if row.items == Items::Grid && previous.is_none() {
            self.advance(cursor.at, distance)
        } else {
            self.skip(cursor.at, distance)
        };
        if first.fragment.style.clear != swb_style::Clear::None
            && let Some((bottom, end)) = self.floats.lowest
            && strip_y + first.top + EPSILON >= bottom
        {
            let cleared = self.skip(end, strip_y + first.top - bottom);
            if cleared > at {
                at = cleared;
            }
        }
        if boundary == Some(Break::Avoid) && at.column > cursor.at.column {
            self.report.violated = true;
        }
        let room = self.room(at);
        let whole = group
            .iter()
            .map(|c| {
                let overflow = self.facts.get(c.fragment).overflow;
                c.bottom - row.top + overflow.max(row.margin_below(c))
            })
            .fold(0.0, f32::max);
        if whole + tail.px <= room + EPSILON {
            return at;
        }
        // Not a piece of one layout unit, which the rounding of the column
        // height leaves.
        let confined = self.confined && previous.is_none();
        if room <= self.columns.unit + EPSILON && whole > room + EPSILON && !confined {
            self.shorten(whole - room);
            self.report.violated |= boundary == Some(Break::Avoid);
            return self.next_column(at);
        }
        self.move_row(row, at, boundary, tail, confined)
    }

    /// The place of `row`, which is not whole in the rest of its column at
    /// `at`: there if its first part fits, else in the next column. `boundary`
    /// is the break before it; a row that is `confined` stays.
    fn move_row(
        &mut self,
        row: &Row<'_, '_>,
        at: Pos,
        boundary: Option<Break>,
        tail: Tail,
        confined: bool,
    ) -> Pos {
        let group = row.children;
        let first = group.first().map_or(row.top, |c| c.top);
        let mut at = at;
        let room = self.room(at);
        // Only what cannot be cut moves away from the top of its parent, not
        // for the bottom edge of the parent, or from a box that it must stay
        // with.
        let (mode, tail) = match boundary {
            None => (Need::Hard, Tail::default()),
            Some(Break::Avoid) => (Need::Hard, tail),
            Some(_) => (Need::Good, tail),
        };
        let needed = group
            .iter()
            .filter(|c| !row.is_lower(c))
            .map(|c| {
                let above = c.top - row.top;
                let need = self.need(c.fragment, tail, mode, room - above);
                above + row.with_margin(c, need)
            })
            .fold(0.0, f32::max);
        // The boxes that should be together do not fit in a column.
        self.shorten(needed - self.columns.height(at.column + 1));
        // The margin of an item that is higher than the rest of the column is
        // cut.
        let is_cut = row.items == Items::Column && first - row.top > room;
        let stays = is_cut || confined;
        if needed > room + EPSILON && !stays {
            let shortage = group
                .iter()
                .map(|c| {
                    let above = c.top - row.top;
                    excess(c.fragment, room - above, self.steps)
                })
                .filter(|excess| *excess > EPSILON)
                .fold(f32::INFINITY, f32::min);
            self.shorten(if shortage.is_finite() {
                shortage
            } else {
                needed - room
            });
            if boundary == Some(Break::Avoid) {
                self.report.violated = true;
            }
            while needed > self.room(at) + EPSILON && at.column + 1 < self.columns.limit {
                let height = self.columns.height(at.column);
                let taller = self.columns.height(at.column + 1) > height;
                if at.y <= EPSILON && !taller {
                    break;
                }
                at = self.next_column(at);
                if row.items == Items::Column {
                    // Its margin goes with the break.
                    at.y = row.top - first;
                }
            }
        }
        at
    }

    /// The height that must follow the children before `next` in their last
    /// column: the bottom border and padding of the parent after the last
    /// one, or the next children that a break must not separate.
    pub(super) fn tail_after(
        &self,
        b: &BoxFragment,
        flow: &[Child<'_>],
        next: usize,
        reserve: Tail,
    ) -> Tail {
        let Some(last) = next.checked_sub(1).and_then(|i| flow.get(i)) else {
            return Tail::default();
        };
        let bottom = last.bottom;
        if next >= flow.len() {
            let inner = b.border_rect.height - b.border.bottom - b.padding.bottom;
            return reserve.below((inner - bottom).max(0.0));
        }
        let mut total = 0.0;
        let mut whole = false;
        let pairs = flow.get(next - 1..).unwrap_or_default().windows(2);
        for pair in pairs.take(MAX_CHAIN) {
            let [a, z] = pair else { break };
            let (after, before) = (
                self.facts.get(a.fragment).after,
                self.facts.get(z.fragment).before,
            );
            if after.max(before) != Break::Avoid {
                break;
            }
            let need = self.need(z.fragment, Tail::default(), Need::Any, 0.0);
            total = z.top - bottom + need;
            whole = is_solid(z.fragment) || avoids_breaks(z.fragment);
            if need + EPSILON < z.bottom - z.top {
                break;
            }
        }
        Tail {
            px: total,
            edge: 0.0,
            whole,
        }
    }

    /// Joins the ends of the children with a bottom at or above `top` in
    /// the strip to the cursor.
    fn fold(cursor: &mut Cursor, top: f32) {
        while let Some(open) = cursor.open.peek()
            && open.bottom <= top + EPSILON
        {
            if open.end >= cursor.at {
                cursor.at = open.end;
            }
            cursor.strip = cursor.strip.max(open.bottom);
            cursor.open.pop();
        }
    }

    /// Cuts the children with an index in `range` that are not in flow: the
    /// floats and the placeholders.
    fn slice_others(
        &mut self,
        b: &BoxFragment,
        range: std::ops::Range<usize>,
        start: Pos,
        cursor: &Cursor,
        strip_y: f32,
        content: &mut Content,
    ) {
        let children = b.children.get(range.clone()).unwrap_or_default();
        for (index, child) in range.zip(children) {
            let Fragment::Box(child) = child else {
                continue;
            };
            match ChildKind::of(b, child) {
                ChildKind::Float => {
                    let above = float_top_margin(b, child);
                    let gap = strip_top(b, child) - above - cursor.strip;
                    let at = self.float_place(cursor.at, gap, above);
                    self.slice_float(b, (index, child), at, strip_y, content);
                }
                ChildKind::Positioned if self.build => {
                    // In a flex or grid container it is in the first piece
                    // (measured in Chromium 148).
                    let (from, strip) = if has_items(b) {
                        (start, 0.0)
                    } else {
                        (cursor.at, cursor.strip)
                    };
                    let at = Pos {
                        y: from.y + child.border_rect.y - strip,
                        ..from
                    };
                    content.pieces.push((
                        index,
                        Piece {
                            column: at.column,
                            y: at.y,
                            fragment: Fragment::Box(child.clone()),
                        },
                    ));
                }
                ChildKind::Geometry if self.build && matches!(b.content, BoxContent::Table(_)) => {
                    let top = self.skip(start, child.border_rect.y);
                    if cursor.at.column.saturating_sub(top.column) >= self.budget {
                        self.budget = 0;
                        continue;
                    }
                    for piece in
                        self.pieces(child, top, cursor.at, None, Content::default(), strip_y)
                    {
                        content.pieces.push((index, piece));
                    }
                }
                _ => {}
            }
        }
    }

    /// The pieces of the inline boxes around the block `child` (fragments
    /// that only have geometry, right before it): around each piece of it.
    fn geometry(&mut self, b: &BoxFragment, child: &Child<'_>, from: usize, content: &mut Content) {
        if !self.build {
            return;
        }
        let before = b.children.get(..child.index).unwrap_or_default();
        let around = before.iter().enumerate().rev().map_while(|(i, f)| match f {
            Fragment::Box(f) if ChildKind::of(b, f) == ChildKind::Geometry => Some((i, f)),
            _ => None,
        });
        let pieces: Vec<(usize, f32, f32)> = content
            .pieces
            .get(from..)
            .unwrap_or_default()
            .iter()
            .filter(|(i, _)| *i == child.index)
            .filter_map(|(_, p)| match &p.fragment {
                Fragment::Box(f) => Some((p.column, p.y, f.border_rect.height)),
                Fragment::Text(_) => None,
            })
            .collect();
        let count = pieces.len();
        for (index, f) in around {
            if count > self.budget {
                self.budget = 0;
                break;
            }
            self.budget -= count.saturating_sub(1);
            let above = child.top - f.border_rect.y;
            let below = f.border_rect.bottom() - child.bottom;
            for (i, &(column, y, height)) in pieces.iter().enumerate() {
                let top = if i == 0 {
                    (y - above).max(0.0).min(y)
                } else {
                    y
                };
                let end = y + height + if i + 1 == count { below } else { 0.0 };
                let mut fragment = f.clone();
                fragment.border_rect.height = (end - top).max(0.0);
                content.pieces.push((
                    index,
                    Piece {
                        column,
                        y: top,
                        fragment: Fragment::Box(fragment),
                    },
                ));
            }
        }
    }
}

impl Tail {
    /// The tail of a last child that ends `gap` px above the bottom of the
    /// content of its parent, where `self` is the tail from there on. A
    /// margin alone is lost at a break.
    pub(super) fn below(self, gap: f32) -> Self {
        let with = |v: f32| if v > 0.0 { gap + v } else { 0.0 };
        Tail {
            px: with(self.px),
            edge: with(self.edge),
            whole: self.whole,
        }
    }
}

/// The place of a table row.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowPlace {
    /// Its top and bottom in the strip.
    pub(super) strip: (f32, f32),
    pub(super) start: Pos,
    pub(super) end: Pos,
}

/// Lines that stay together in a column.
#[derive(Clone, Debug)]
struct LineRun {
    lines: std::ops::Range<usize>,
    at: Pos,
    /// The top of the first line in the strip.
    top: f32,
}

/// The place where the children so far end.
#[derive(Clone, Debug)]
struct Cursor {
    /// The bottom of the children in the strip, relative to the border box
    /// of the parent.
    strip: f32,
    /// The place of `strip` in the columns.
    at: Pos,
    /// The children that end below the start of the next one. A heap,
    /// because thousands of items can stay open beside thousands of rows.
    open: BinaryHeap<OpenEnd>,
}

/// The end of a child. The one with the highest bottom edge in the strip
/// comes first.
#[derive(Clone, Copy, Debug)]
pub(super) struct OpenEnd {
    /// The bottom of the child in the strip.
    pub(super) bottom: f32,
    /// The place of the bottom in the columns.
    pub(super) end: Pos,
}

impl Ord for OpenEnd {
    fn cmp(&self, other: &Self) -> Ordering {
        other.bottom.total_cmp(&self.bottom)
    }
}

impl PartialOrd for OpenEnd {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for OpenEnd {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for OpenEnd {}

/// The rule for the height of a box without a record (flex and grid
/// containers, tables).
fn style_rule(b: &BoxFragment) -> HeightRule {
    if matches!(b.content, BoxContent::TablePart) {
        return HeightRule::Content;
    }
    if !b.style.height.is_auto() {
        return HeightRule::Exact;
    }
    if has_blank_end(b) {
        HeightRule::AtLeast
    } else {
        HeightRule::Content
    }
}

/// True if the children of the box can be next to each other.
pub(super) fn is_parallel(b: &BoxFragment) -> bool {
    has_items(b) || matches!(b.content, BoxContent::TablePart | BoxContent::Table(_))
}

/// The pieces of children in each of `count` columns from `first` on.
fn pieces_by_column(
    pieces: Vec<(usize, Piece)>,
    first: usize,
    count: usize,
) -> Vec<Vec<(usize, Piece)>> {
    let mut by_column: Vec<Vec<(usize, Piece)>> = Vec::new();
    by_column.resize_with(count, Vec::new);
    for (index, piece) in pieces {
        if let Some(list) = by_column.get_mut(piece.column.saturating_sub(first)) {
            list.push((index, piece));
        }
    }
    by_column
}

/// True for a `tbody`, `thead` or `tfoot`.
fn is_row_group(b: &BoxFragment) -> bool {
    matches!(
        b.style.display,
        Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup
    )
}

/// The top (or bottom) margin of a box collapsed with those of its first
/// (or last) descendants (CSS 2.2 §8.3.1), as far as the fragments show it.
fn edge_margin(b: &BoxFragment, top: bool) -> CollapsedMargin {
    let mut margin = CollapsedMargin::default();
    let mut b = b;
    loop {
        let own = if top {
            &b.style.margin_top
        } else {
            &b.style.margin_bottom
        };
        margin = margin.adjoin(CollapsedMargin::new(margin_or_zero(
            own,
            b.border_rect.width,
        )));
        let block = matches!(b.style.display, Display::Block | Display::ListItem);
        let edge = if top {
            b.border.top + b.padding.top
        } else {
            b.border.bottom + b.padding.bottom
        };
        if !block || edge > 0.0 || is_solid(b) {
            return margin;
        }
        let mut flow = b.children.iter().filter_map(|c| match c {
            Fragment::Box(c) if ChildKind::of(b, c) == ChildKind::Flow => Some(c),
            _ => None,
        });
        let next = if top { flow.next() } else { flow.next_back() };
        match next {
            Some(child) => b = child,
            None => return margin,
        }
    }
}

/// Adds the pieces of the child `index`, with its relative offset.
pub(super) fn push_pieces(
    content: &mut Content,
    parent: &BoxFragment,
    index: usize,
    child: &BoxFragment,
    pieces: Vec<Piece>,
) {
    let shift = super::facts::relative_shift(parent, child);
    content.pieces.extend(pieces.into_iter().map(|mut p| {
        p.y += shift;
        (index, p)
    }));
}

/// The fragment of `piece` as a child of a fragment at `y` in its column.
pub(super) fn attach(piece: Piece, y: f32) -> Fragment {
    let mut fragment = piece.fragment;
    match &mut fragment {
        Fragment::Box(b) => b.border_rect.y = piece.y - y,
        Fragment::Text(t) => t.rect.y = piece.y - y,
    }
    fragment
}

/// What the pieces of `b` share. A part of a box around a spanner has its
/// place in the whole box already.
fn whole_slice(b: &BoxFragment, places: &Arc<[SlicePiece]>) -> Slice {
    match b.slice() {
        Some(part) => part.clone(),
        None => Slice {
            index: 0,
            pieces: Arc::clone(places),
            around: None,
            before: 0.0,
            after: 0.0,
            border: (b.border.top, b.border.bottom),
            padding: (b.padding.top, b.padding.bottom),
        },
    }
}

/// A piece of `b` with `height`.
fn piece_of(
    b: &BoxFragment,
    height: f32,
    children: Vec<Fragment>,
    place: Slice,
    rules: Vec<Rect>,
) -> BoxFragment {
    let (mut first_baseline, mut last_baseline) = (None, None);
    for child in &children {
        if let Fragment::Box(c) = child
            && ChildKind::of(b, c) == ChildKind::Flow
        {
            let y = c.border_rect.y;
            first_baseline = first_baseline.or(c.first_baseline.map(|l| l + y));
            last_baseline = c.last_baseline.map(|l| l + y).or(last_baseline);
        }
    }
    let mut fragment = BoxFragment {
        children: Arc::new(children),
        first_baseline,
        last_baseline,
        fragmentation: Some(Arc::new(Fragmentation {
            slice: Some(place),
            rules,
            flow: None,
        })),
        ..b.clone()
    };
    fragment.border_rect.height = height;
    fragment
}
