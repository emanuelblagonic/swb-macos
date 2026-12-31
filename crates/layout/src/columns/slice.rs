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
use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;

use crate::block::{CollapsedMargin, margin_or_zero};
use crate::fragment::{BoxContent, BoxFragment, Fragment};
use crate::geom::{Point, Rect};

use super::EPSILON;
use super::facts::{Break, ChildKind, FactMap, avoids_breaks, has_items, is_solid, strip_top};
use super::flow::{FlowInfo, Fragmentation, HeightRule, LineBox, Slice, SlicePiece};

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
    px: f32,
    /// The part of `px` that cannot go to another column alone: the bottom
    /// edges of the boxes that end with the box. The rest are the next
    /// boxes, if a break before them must be avoided.
    edge: f32,
    /// True if the next boxes cannot be cut.
    whole: bool,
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
    pub(super) pieces: Vec<Piece>,
}

/// The cut content of a box.
#[derive(Debug, Default)]
pub(super) struct Content {
    /// The end of the in-flow content and its place in the strip, relative
    /// to the border box.
    pub(super) end: Option<(Pos, f32)>,
    /// The pieces with the index of their child.
    pub(super) pieces: Vec<(usize, Piece)>,
    /// The columns with their first and last baselines.
    pub(super) baselines: Vec<(usize, f32, f32)>,
    /// The ends of content that is higher than its column.
    pub(super) tall: Vec<(usize, f32)>,
    /// The column rules of a nested container in each column.
    pub(super) rules: Vec<(usize, Rect)>,
}

/// An in-flow child: its index, and its top and bottom in the strip.
#[derive(Clone, Copy, Debug)]
struct Child<'b> {
    index: usize,
    fragment: &'b BoxFragment,
    top: f32,
    bottom: f32,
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
    /// The lowest end of a float: its bottom in the strip (relative to the
    /// strip) and its place.
    floats: Option<(f32, Pos)>,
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
            floats: None,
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
    fn advance(&self, at: Pos, height: f32) -> Pos {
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
        let fits = !facts.forced && whole <= room + EPSILON;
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
        if top_edge > room + EPSILON {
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
        let content = if let Some(strip) = flow.and_then(|f| f.strip.as_deref()) {
            self.slice_nested(b, strip, start)
        } else if let Some(flow) = flow.filter(|f| !f.lines.is_empty()) {
            self.slice_lines(b, flow, start, strip_y, reserve)
        } else {
            self.slice_children(b, start, strip_y, reserve)
        };
        let (end, cut) = self.end_of(b, start, rule, &content);
        let over = end.y - self.columns.height(end.column);
        if over > EPSILON {
            self.report.violated = true;
            self.shorten(over);
        }
        if b.style.display == swb_style::Display::TableRow {
            self.rows.push(RowPlace {
                strip: (strip_y, strip_y + height),
                start,
                end,
            });
        }
        self.report.columns = self.report.columns.max(end.column + 1);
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
        Sliced { end, pieces }
    }

    /// Notes the places of the rows in `b`, a row or a row group that is
    /// not cut.
    fn note_whole_rows(&mut self, b: &BoxFragment, start: Pos, strip_y: f32) {
        use swb_style::Display;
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
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup => {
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

    /// The end of the box `b` after its content. The second value is the
    /// end of the piece before the last one, if it does not reach the end
    /// of its column: when only the bottom border and padding go to the
    /// next column.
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
            cut = Some(at);
            end = Pos {
                y: bottom_edge,
                ..self.next_column(at)
            };
        }
        (end, cut)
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
        let mut by_column: Vec<Vec<(usize, Piece)>> = Vec::new();
        by_column.resize_with(count, Vec::new);
        for (index, piece) in content.pieces {
            if let Some(list) = by_column.get_mut(piece.column.saturating_sub(start.column)) {
                list.push((index, piece));
            }
        }
        // The end of what is not cut in each column.
        let mut tall = vec![0.0_f32; count];
        if let Some(first) = tall.first_mut() {
            *first = start.y + b.border.top + b.padding.top;
        }
        for (column, y) in &content.tall {
            if let Some(tall) = tall.get_mut(column.saturating_sub(start.column)) {
                *tall = tall.max(*y);
            }
        }
        let tall = |column: usize| tall.get(column - start.column).copied().unwrap_or(0.0);
        let extent = |column: usize| {
            let top = if column == start.column { start.y } else { 0.0 };
            let bottom = if column == end.column {
                end.y
            } else if column > end.column {
                top
            } else if let Some(cut) = cut.filter(|c| c.column == column) {
                cut.y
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
        let slice = whole_slice(b, &places);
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
                if at.y > EPSILON || (taller && at.column + 1 < self.columns.limit) {
                    at = self.next_column(at);
                    continue;
                }
                self.report.violated = true;
                self.shorten(line.bottom - top - room);
                take = 1;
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
        let place = |slicer: &Self, y: f32| {
            let line = lines
                .partition_point(|l| l.top <= y + EPSILON)
                .saturating_sub(1);
            let run = runs.partition_point(|r| r.lines.end <= line);
            match runs.get(run) {
                Some(run) if y + EPSILON >= run.top => Pos {
                    column: run.at.column,
                    y: run.at.y + y - run.top,
                },
                _ => slicer.skip(start, y),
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
                let top = strip_top(b, child);
                let at = place(self, top);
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
                    let at = place(self, line.top);
                    Pos {
                        y: at.y + rect.y - line.top,
                        ..at
                    }
                }
                None => place(self, rect.y),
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

    /// Cuts the float `child` of `b`, whose place in the flow is `at`. It
    /// goes to the next column if its first part does not fit.
    fn slice_float(
        &mut self,
        b: &BoxFragment,
        (index, child): (usize, &BoxFragment),
        at: Pos,
        strip_y: f32,
        content: &mut Content,
    ) {
        let mut at = at;
        let height = child.border_rect.height;
        if height > self.room(at) + EPSILON {
            let need = self.need(child, Tail::default(), Need::Any, 0.0);
            if need > self.room(at) + EPSILON && at.y > EPSILON {
                self.shorten(need - self.room(at));
                at = self.next_column(at);
            }
        }
        let top = strip_top(b, child);
        let sliced = self.slice_box(child, at, strip_y + top, Tail::default());
        let bottom = top + height;
        if self.floats.is_none_or(|(_, end)| end < sliced.end) {
            self.floats = Some((strip_y + bottom, sliced.end));
        }
        // The height of a formatting context root includes its floats.
        let inner_bottom = b.border_rect.height - b.border.bottom - b.padding.bottom;
        if bottom <= inner_bottom + EPSILON
            && content.end.is_none_or(|(_, y)| y + EPSILON < bottom)
            && !matches!(b.flow(), Some(f) if f.height == HeightRule::Exact)
        {
            content.end = Some((sliced.end, bottom));
        }
        push_pieces(content, b, index, child, sliced.pieces);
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
            let end = group_end(&flow, next, parallel);
            let group = flow.get(next..end).unwrap_or_default();
            let Some(first) = group.first() else { break };
            if !parallel {
                let range = others..first.index;
                self.slice_others(b, range, start, &cursor, strip_y, &mut content);
                others = first.index + 1;
            }
            let tail = self.tail_after(b, &flow, end, reserve);
            Self::fold(&mut cursor, first.top);
            let at = self.place_group(group, &cursor, previous, tail, strip_y);
            let mut group_bottom = at;
            let from = content.pieces.len();
            let lowest = group.iter().map(|c| c.bottom).fold(first.bottom, f32::max);
            for child in group {
                let own = Pos {
                    y: at.y + child.top - first.top,
                    ..at
                };
                let tail = if child.bottom + EPSILON >= lowest {
                    tail
                } else {
                    Tail::default()
                };
                let sliced = self.slice_box(child.fragment, own, strip_y + child.top, tail);
                content.tall.push((sliced.end.column, sliced.end.y));
                if !spans_rows(b, child) {
                    if sliced.end > group_bottom {
                        group_bottom = sliced.end;
                    }
                    cursor.open.push(OpenEnd {
                        bottom: child.bottom,
                        end: sliced.end,
                    });
                }
                push_pieces(&mut content, b, child.index, child.fragment, sliced.pieces);
            }
            if parallel && self.build && group.len() > 1 {
                self.stretch(b, group, lowest, group_bottom, from, &mut content);
            }
            if !parallel {
                self.geometry(b, first, from, &mut content);
                if let Some(OpenEnd { bottom, end }) = cursor.open.pop() {
                    (cursor.strip, cursor.at) = (bottom, end);
                }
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
        if let Some(last) = own.map(|c| c.bottom).reduce(f32::max)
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

    /// The place of a group of children that start together, after the
    /// break before it, if there is one. `cursor` is at the end of the
    /// children above the group. `tail` px must follow it.
    fn place_group(
        &mut self,
        group: &[Child<'_>],
        cursor: &Cursor,
        previous: Option<(Break, f32)>,
        tail: Tail,
        strip_y: f32,
    ) -> Pos {
        let Some(first) = group.first() else {
            return cursor.at;
        };
        let before = group
            .iter()
            .map(|c| self.facts.get(c.fragment).before)
            .max();
        let boundary = previous.map(|(after, _)| after.max(before.unwrap_or_default()));
        let below = previous.map_or(0.0, |(_, margin)| margin);
        if boundary == Some(Break::Forced) {
            // The margin after a forced break stays (§5.2).
            let margin = edge_margin(first.fragment, true).solve();
            self.forced
                .push((strip_y + cursor.strip + below, strip_y + first.top - margin));
            return Pos {
                y: margin,
                ..self.next_column(cursor.at)
            };
        }
        let mut at = self.skip(cursor.at, first.top - cursor.strip);
        if first.fragment.style.clear != swb_style::Clear::None
            && let Some((bottom, end)) = self.floats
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
            .map(|c| c.bottom - first.top + self.facts.get(c.fragment).overflow)
            .fold(0.0, f32::max);
        if whole + tail.px <= room + EPSILON {
            return at;
        }
        // Not a piece of one layout unit, which the rounding of the column
        // height leaves.
        if room <= self.columns.unit + EPSILON && whole > room + EPSILON {
            self.shorten(whole - room);
            self.report.violated |= boundary == Some(Break::Avoid);
            return self.next_column(at);
        }
        // Only what cannot be cut moves away from the top of its parent or
        // from a box that it must stay with.
        let mode = match boundary {
            None | Some(Break::Avoid) => Need::Hard,
            Some(_) => Need::Good,
        };
        let need = |slicer: &Self, tail: Tail| {
            group
                .iter()
                .map(|c| {
                    let above = c.top - first.top;
                    above + slicer.need(c.fragment, tail, mode, room - above)
                })
                .fold(0.0, f32::max)
        };
        let needed = need(self, tail);
        // The boxes that should be together do not fit in a column.
        self.shorten(needed - self.columns.height(at.column + 1));
        if needed > room + EPSILON {
            let shortage = group
                .iter()
                .map(|c| {
                    let above = c.top - first.top;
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
            }
        }
        at
    }

    /// The height that must follow the children before `next` in their last
    /// column: the bottom border and padding of the parent after the last
    /// one, or the next children that a break must not separate.
    fn tail_after(&self, b: &BoxFragment, flow: &[Child<'_>], next: usize, reserve: Tail) -> Tail {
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

    /// The height that the box `b` needs before the first break in it, or
    /// after it (with `tail`) if it fits in `room` and has no break inside.
    fn need(&self, b: &BoxFragment, tail: Tail, mode: Need, room: f32) -> f32 {
        let hard = mode == Need::Hard;
        let height = b.border_rect.height;
        let tail = if height > room + EPSILON {
            Tail::default()
        } else if hard {
            Tail {
                px: tail.edge,
                ..tail
            }
        } else {
            tail
        };
        let whole = height + tail.px;
        if !super::charge(self.steps, 1) {
            return whole;
        }
        // The items do not leave each other for the bottom edge of their
        // container.
        let edge = b.border.bottom + b.padding.bottom;
        if mode == Need::Good
            && has_items(b)
            && height > room + EPSILON
            && height - edge <= room + EPSILON
        {
            return whole;
        }
        if is_solid(b) || (!hard && avoids_breaks(b)) {
            return whole;
        }
        let top_edge = b.border.top + b.padding.top;
        let bottom_edge = b.border.bottom + b.padding.bottom;
        // The content of a table cell starts at its top.
        let shift = b.flow().map_or(0.0, |f| f.shift);
        if let Some(flow) = b.flow() {
            if let Some(strip) = &flow.strip {
                let (root, facts) = strip.content();
                let inner = Slicer::measuring(self.columns, facts, self.steps);
                let need = inner.need(root, Tail::default(), mode, room - top_edge);
                return (top_edge + need).min(whole);
            }
            if !flow.lines.is_empty() {
                let lines = lines_needed(b, &flow.lines, tail, mode, room + shift);
                // The empty area below the lines can be cut.
                let blank = flow.height != HeightRule::Content && tail.px <= 0.0;
                return match flow.lines.get(lines - 1) {
                    Some(line) if blank || lines < flow.lines.len() => {
                        (line.bottom - shift).min(whole)
                    }
                    _ => whole,
                };
            }
        }
        let parallel = is_parallel(b);
        super::charge(self.steps, b.children.len());
        let flow = in_flow_children(b, parallel);
        let Some(first) = flow.first() else {
            let empty = height > top_edge + bottom_edge + EPSILON;
            return if empty && tail.px <= 0.0 {
                top_edge
            } else {
                whole
            };
        };
        let end = group_end(&flow, 0, parallel);
        let exact = b.flow().is_some_and(|f| f.height != HeightRule::Content);
        let reserve = if exact {
            Tail::default()
        } else {
            Tail {
                px: bottom_edge + tail.px,
                edge: bottom_edge + tail.edge,
                whole: tail.whole,
            }
        };
        let tail = self.tail_after(b, &flow, end, reserve);
        // The break before the box does not compete with those in it for its
        // own bottom edge.
        let mode = if bottom_edge > 0.0 && !hard {
            Need::Any
        } else {
            mode
        };
        let group = flow.get(..end).unwrap_or_default();
        let need = group
            .iter()
            .map(|c| {
                let top = c.top - shift;
                top + self.need(c.fragment, tail, mode, room - top)
            })
            .fold(first.top - shift, f32::max);
        if exact { need.min(whole) } else { need }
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

    /// Makes the boxes of a row that end at its bottom as long as the
    /// longest one.
    fn stretch(
        &mut self,
        b: &BoxFragment,
        group: &[Child<'_>],
        lowest: f32,
        end: Pos,
        from: usize,
        content: &mut Content,
    ) {
        // The last piece of each child: its place in the list and its column.
        let mut lasts: HashMap<usize, (usize, usize)> = HashMap::with_capacity(group.len());
        for (place, (index, piece)) in content.pieces.iter().enumerate().skip(from) {
            let last = lasts.entry(*index).or_insert((place, piece.column));
            if piece.column >= last.1 {
                *last = (place, piece.column);
            }
        }
        for child in group {
            let exact = !matches!(b.content, BoxContent::TablePart)
                && !child.fragment.style.height.is_auto();
            if child.bottom + EPSILON < lowest || exact {
                continue;
            }
            let last = lasts.get(&child.index).copied();
            let last = last.and_then(|(place, _)| content.pieces.get_mut(place));
            let Some((_, last)) = last else {
                continue;
            };
            let column = last.column;
            let shift = super::facts::relative_shift(b, child.fragment);
            let Fragment::Box(fragment) = &mut last.fragment else {
                continue;
            };
            let bottom = |c: usize| {
                if c == end.column {
                    end.y
                } else {
                    self.columns.height(c)
                }
            };
            if column > end.column {
                continue;
            }
            let height = bottom(column) - (last.y - shift);
            if height <= fragment.border_rect.height + EPSILON && column == end.column {
                continue;
            }
            fragment.border_rect.height = height.max(fragment.border_rect.height);
            if column == end.column {
                continue;
            }
            let extra = end.column - column;
            if extra >= self.budget {
                self.budget = 0;
                continue;
            }
            self.budget -= extra;
            // The bottom edge goes to the last column.
            let model = fragment.clone();
            fragment.border.bottom = 0.0;
            fragment.padding.bottom = 0.0;
            for c in column + 1..=end.column {
                let mut fragment = model.clone();
                fragment.children = Arc::default();
                fragment.border_rect.height = bottom(c);
                fragment.border.top = 0.0;
                fragment.padding.top = 0.0;
                if c != end.column {
                    fragment.border.bottom = 0.0;
                    fragment.padding.bottom = 0.0;
                }
                content.pieces.push((
                    child.index,
                    Piece {
                        column: c,
                        y: shift,
                        fragment: Fragment::Box(fragment),
                    },
                ));
            }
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
                    let at = self.skip(cursor.at, strip_top(b, child) - cursor.strip);
                    self.slice_float(b, (index, child), at, strip_y, content);
                }
                ChildKind::Positioned if self.build => {
                    let at = Pos {
                        y: cursor.at.y + child.border_rect.y - cursor.strip,
                        ..cursor.at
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
    fn below(self, gap: f32) -> Self {
        let with = |v: f32| if v > 0.0 { gap + v } else { 0.0 };
        Tail {
            px: with(self.px),
            edge: with(self.edge),
            whole: self.whole,
        }
    }
}

/// The number of lines of `b` that must be together at its start, in `room`
/// px with `tail` after them.
fn lines_needed(b: &BoxFragment, lines: &[LineBox], tail: Tail, mode: Need, room: f32) -> usize {
    let inherited = b.style.rare_inherited();
    let orphans = usize::try_from(inherited.orphans).unwrap_or(1).max(1);
    let widows = usize::try_from(inherited.widows).unwrap_or(1);
    let count = lines.len();
    let least = if mode == Need::Hard { 1 } else { orphans };
    let fit = lines.last().is_some_and(|l| l.bottom <= room + EPSILON);
    if count >= orphans + widows || !fit {
        return least.min(count);
    }
    // The lines fit, but what follows them does not: the last line leaves
    // the others only for a bottom edge.
    let own = b.border.bottom + b.padding.bottom > 0.0;
    if own || (tail.edge > 0.0 && mode != Need::Good) {
        (count - 1).max(1)
    } else {
        count
    }
}

/// Which breaks count for [`Slicer::need`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// Every possible break: only what cannot be cut stays together, not
    /// `break-inside: avoid`, `orphans` and the boxes in the tail.
    Hard,
    /// The breaks that no property avoids. The last line of a paragraph can
    /// go to the next column with the bottom edge of the box around it.
    Any,
    /// As `Any`, but that line does not leave the others if that breaks
    /// `orphans` or `widows`: the box has a sibling before it, and the break
    /// between the two is better.
    Good,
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
struct OpenEnd {
    /// The bottom of the child in the strip.
    bottom: f32,
    /// The place of the bottom in the columns.
    end: Pos,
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

/// The rule for the height of a box without a record (grids, tables).
fn style_rule(b: &BoxFragment) -> HeightRule {
    if b.style.height.is_auto() || matches!(b.content, BoxContent::TablePart) {
        HeightRule::Content
    } else {
        HeightRule::Exact
    }
}

/// True if the children of the box can be next to each other.
fn is_parallel(b: &BoxFragment) -> bool {
    has_items(b) || matches!(b.content, BoxContent::TablePart | BoxContent::Table(_))
}

/// The in-flow children of `b`, from top to bottom.
fn in_flow_children(b: &BoxFragment, sort: bool) -> Vec<Child<'_>> {
    let mut children: Vec<Child<'_>> = b
        .children
        .iter()
        .enumerate()
        .filter_map(|(index, child)| match child {
            Fragment::Box(child) if ChildKind::of(b, child) == ChildKind::Flow => {
                let top = strip_top(b, child);
                Some(Child {
                    index,
                    fragment: child,
                    top,
                    bottom: top + child.border_rect.height,
                })
            }
            _ => None,
        })
        .collect();
    if sort {
        children.sort_by(|a, b| a.top.total_cmp(&b.top));
    }
    children
}

/// True for a table cell that spans rows below its row `row`: it does not
/// make the row higher.
fn spans_rows(row: &BoxFragment, child: &Child<'_>) -> bool {
    row.content == BoxContent::TablePart && child.bottom > row.border_rect.height + EPSILON
}

/// The end of the group of children from `first` on: in a flex or grid
/// container or a table row, the boxes next to each other; else one box.
fn group_end(flow: &[Child<'_>], first: usize, parallel: bool) -> usize {
    let Some(start) = flow.get(first).filter(|_| parallel) else {
        return first + 1;
    };
    let mut bottom = start.bottom;
    let mut end = first + 1;
    while let Some(child) = flow.get(end)
        && (child.top + EPSILON < bottom || child.top <= start.top + EPSILON)
    {
        bottom = bottom.min(child.bottom);
        end += 1;
    }
    end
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
        let block = matches!(
            b.style.display,
            swb_style::Display::Block | swb_style::Display::ListItem
        );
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
fn push_pieces(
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

/// How much longer the first part of `b` that does not fit in `room` px
/// would need the column to be.
fn excess(b: &BoxFragment, room: f32, steps: &Cell<usize>) -> f32 {
    let over = b.border_rect.height - room;
    let steps_left = super::charge(steps, 1 + b.children.len());
    if over <= EPSILON || is_solid(b) || avoids_breaks(b) || !steps_left {
        return over;
    }
    if let Some(flow) = b.flow().filter(|f| !f.lines.is_empty()) {
        let line = flow.lines.iter().find(|l| l.bottom > room + EPSILON);
        return line.map_or(over, |l| l.bottom - room);
    }
    let parallel = is_parallel(b);
    let flow = in_flow_children(b, parallel);
    let mut below = flow.iter().filter(|c| c.bottom > room + EPSILON);
    let of = |c: &Child<'_>| excess(c.fragment, room - c.top, steps);
    let least = if parallel {
        // The items of a row break each for itself.
        below.map(of).reduce(f32::min)
    } else {
        below.next().map(of)
    };
    least.unwrap_or(over)
}
