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
//! This file has the walk over the boxes; `lines.rs` cuts the lines of a box,
//! `children.rs` its children, and `pieces.rs` makes the fragments of a cut box.
//!
//! The same code runs without making fragments, to find the height of
//! balanced columns ([`Slicer::measuring`]).

use std::cell::Cell;

use swb_style::Display;

use crate::fragment::{BoxContent, BoxFragment, Fragment};
use crate::geom::{Point, Rect};
use crate::positioned::is_absolute_containing_block;

use super::facts::{FactMap, Items, avoids_breaks, has_items, is_solid};
use super::floats::Floats;
use super::flow::HeightRule;
use super::items::has_blank_end;
use super::{EPSILON, MAX_COLUMNS};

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
    /// Columns that are all `height` px high.
    pub(super) fn uniform(height: f32, unit: f32) -> Self {
        Columns {
            first: Vec::new(),
            rest: height,
            limit: MAX_COLUMNS,
            unit,
        }
    }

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
    pub(super) confined: bool,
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

    /// Cuts the strip `root` into `columns` without making fragments. Returns the end of
    /// the box and what the pass found.
    pub(super) fn measure(
        columns: &'a Columns,
        facts: &'a FactMap,
        root: &BoxFragment,
        steps: &'a Cell<usize>,
    ) -> (Sliced, Report) {
        let mut slicer = Slicer::measuring(columns, facts, steps);
        let sliced = slicer.slice_box(root, Pos::default(), 0.0, Tail::default());
        (sliced, slicer.report)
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
        let top_edge = b.top_edge();
        if top_edge > room + EPSILON && Items::of(b) != Items::Grid {
            self.report.violated = true;
            self.shorten(top_edge - room);
        }
        let rule = b.flow().map_or_else(|| style_rule(b), |f| f.height);
        let bottom_edge = b.bottom_edge();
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
        let content = if let Some(strip) = b.strip() {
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
        let top_edge = b.top_edge();
        let bottom_edge = b.bottom_edge();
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
}

/// The place of a table row.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowPlace {
    /// Its top and bottom in the strip.
    pub(super) strip: (f32, f32),
    pub(super) start: Pos,
    pub(super) end: Pos,
}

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

/// True for a `tbody`, `thead` or `tfoot`.
pub(super) fn is_row_group(b: &BoxFragment) -> bool {
    matches!(
        b.style.display,
        Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup
    )
}
