//! The slicer for a box without lines: its children in flow, with the breaks between
//! them (CSS Fragmentation 3 §3 and §4,
//! <https://www.w3.org/TR/css-break-3/#breaking-rules>), the floats, the positioned boxes
//! and the inline boxes among them.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use swb_style::Display;

use crate::block::{CollapsedMargin, margin_or_zero};
use crate::fragment::{BoxContent, BoxFragment, Fragment};

use super::EPSILON;
use super::facts::{
    Break, ChildKind, Items, avoids_breaks, float_top_margin, has_items, is_solid, strip_top,
};
use super::floats::is_context;
use super::items::{Child, Row, group_end, in_flow_children, spans_rows};
use super::need::{Need, excess};
use super::pieces::push_pieces;
use super::slice::{Content, Piece, Pos, Slicer, Tail, is_parallel};

/// The most boxes that `break-after: avoid` and `break-before: avoid` keep
/// together: a bound for the search from each box.
const MAX_CHAIN: usize = 16;

impl Slicer<'_> {
    /// Cuts the children of a box without lines.
    pub(super) fn slice_children(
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
            self.slice_group(b, &row, (at, tail), strip_y, &mut cursor, &mut content);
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

    /// Cuts the items of `row`, a group of children of `b` that start together, at `at`,
    /// with `tail` after the lowest ones: the items, the stretched pieces of the row, and
    /// for boxes in a block flow the floats and the inline boxes around them.
    fn slice_group(
        &mut self,
        b: &BoxFragment,
        row: &Row<'_, '_>,
        (at, tail): (Pos, Tail),
        strip_y: f32,
        cursor: &mut Cursor,
        content: &mut Content,
    ) {
        let parallel = is_parallel(b);
        let group = row.children;
        let Some(first) = group.first() else { return };
        let mut group_bottom = at;
        let from = content.pieces.len();
        let lowest = group.iter().map(Child::low).fold(first.low(), f32::max);
        for child in group {
            let own = self.place_item(row, child, at);
            let tail = if child.low() + EPSILON >= lowest {
                tail
            } else {
                Tail::default()
            };
            let outer =
                (parallel || is_context(child.fragment)).then(|| std::mem::take(&mut self.floats));
            let sliced = self.slice_box(child.fragment, own, strip_y + child.top, tail);
            if let Some(outer) = outer {
                self.floats = outer;
            }
            content.tall.push((sliced.end.column, sliced.end.y));
            content.cut = sliced.cut.filter(|_| !parallel);
            if !spans_rows(b, child) {
                let end = self.row_end(row, child, at, sliced.end);
                if end > group_bottom {
                    group_bottom = end;
                }
                cursor.open.push(OpenEnd {
                    bottom: child.low(),
                    end,
                });
            }
            push_pieces(content, b, child.index, child.fragment, sliced.pieces);
        }
        self.confined = false;
        if self.build && (parallel && group.len() > 1 || row.items == Items::Grid) {
            self.stretch(b, group, lowest, group_bottom, from, content);
        }
        if !parallel {
            self.leave_floats(b, first, strip_y, from, content);
            self.geometry(b, first, from, content);
        }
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
            None => (Need::EveryBreak, Tail::default()),
            Some(Break::Avoid) => (Need::EveryBreak, tail),
            Some(_) => (Need::PreferredBreak, tail),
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
            let need = self.need(z.fragment, Tail::default(), Need::AllowedBreak, 0.0);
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
        let edge = if top { b.top_edge() } else { b.bottom_edge() };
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
