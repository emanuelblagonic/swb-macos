//! How much of a box must stay together at a break, for the slicer
//! (ADR 0079): the height before the first break in a box, and how much a
//! column must grow to take more of it.

use std::cell::Cell;

use swb_style::Display;

use crate::fragment::BoxFragment;

use super::EPSILON;
use super::facts::{Items, avoids_breaks, has_items, is_solid, line_limits};
use super::flow::{HeightRule, LineBox};
use super::items::{Child, Row, group_end, in_flow_children};
use super::slice::{Slicer, Tail, is_parallel};

/// Which breaks count for [`Slicer::need`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::enum_variant_names,
    reason = "each name says which breaks count"
)]
pub(super) enum Need {
    /// Every possible break: only what cannot be cut stays together, not
    /// `break-inside: avoid`, `orphans` and the boxes in the tail.
    EveryBreak,
    /// The breaks that no property avoids. The last line of a paragraph can
    /// go to the next column with the bottom edge of the box around it.
    AllowedBreak,
    /// As `AllowedBreak`, but that line does not leave the others if that breaks
    /// `orphans` or `widows`: the box has a sibling before it, and the break
    /// between the two is better.
    PreferredBreak,
}

impl Slicer<'_> {
    /// The height that the box `b` needs before the first break in it, or
    /// after it (with `tail`) if it fits in `room` and has no break inside.
    pub(super) fn need(&self, b: &BoxFragment, tail: Tail, mode: Need, room: f32) -> f32 {
        let every = mode == Need::EveryBreak;
        let height = b.border_rect.height;
        let tail = if height > room + EPSILON {
            Tail::default()
        } else if every {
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
        let bottom_edge = b.bottom_edge();
        if mode == Need::PreferredBreak
            && has_items(b)
            && height > room + EPSILON
            && height - bottom_edge <= room + EPSILON
        {
            return whole;
        }
        if is_solid(b) || (!every && avoids_breaks(b)) {
            return whole;
        }
        let top_edge = b.top_edge();
        if !every && let Some(cell) = CellContent::of(b).filter(|cell| cell.is_apart(room)) {
            return cell.end + bottom_edge;
        }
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
        self.need_of_children(b, tail, mode, room, whole)
    }

    /// [`Slicer::need`] of a box without lines and strip: that of its first children.
    /// `tail` is what follows the box, and `whole` the height of both.
    fn need_of_children(
        &self,
        b: &BoxFragment,
        tail: Tail,
        mode: Need,
        room: f32,
        whole: f32,
    ) -> f32 {
        let every = mode == Need::EveryBreak;
        let height = b.border_rect.height;
        let (top_edge, bottom_edge) = (b.top_edge(), b.bottom_edge());
        // The content of a table cell starts at its top.
        let shift = b.flow().map_or(0.0, |f| f.shift);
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
        let kind = Items::of(b);
        let end = group_end(&flow, 0, parallel && kind != Items::Column);
        let row = Row::of(b, kind, flow.get(..end).unwrap_or_default());
        // The items move away from the top edge of their container. The edge
        // of a grid can be cut, that of a flex container cannot.
        if row.leaves(first.top) {
            return if kind == Items::Grid { 0.0 } else { top_edge };
        }
        let exact = b.flow().is_some_and(|f| f.height != HeightRule::Content);
        let reserve = if exact || kind != Items::None {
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
        let mode = if bottom_edge > 0.0 && !every {
            Need::AllowedBreak
        } else {
            mode
        };
        let need = row
            .children
            .iter()
            .filter(|c| !row.is_lower(c))
            .map(|c| {
                let top = c.top - shift;
                top + row.with_margin(c, self.need(c.fragment, tail, mode, room - top))
            })
            .fold(row.top - shift, f32::max);
        if exact { need.min(whole) } else { need }
    }
}

/// The number of lines of `b` that must be together at its start, in `room`
/// px with `tail` after them.
fn lines_needed(b: &BoxFragment, lines: &[LineBox], tail: Tail, mode: Need, room: f32) -> usize {
    let (orphans, widows) = line_limits(&b.style);
    let count = lines.len();
    let least = if mode == Need::EveryBreak { 1 } else { orphans };
    let fit = lines.last().is_some_and(|l| l.bottom <= room + EPSILON);
    if count >= orphans + widows || !fit {
        return least.min(count);
    }
    // The lines fit, but what follows them does not: the last line leaves
    // the others only for a bottom edge.
    let own = b.bottom_edge() > 0.0;
    if own || (tail.edge > 0.0 && mode != Need::PreferredBreak) {
        (count - 1).max(1)
    } else {
        count
    }
}

/// The content of a table cell, without the move of its vertical alignment.
struct CellContent {
    /// The end of the content.
    end: f32,
    /// The empty height below the content.
    blank: f32,
    /// The bottom border and padding.
    edge: f32,
}

impl CellContent {
    /// `None` if `b` is no cell or has no content in flow.
    fn of(b: &BoxFragment) -> Option<Self> {
        if b.style.display != Display::TableCell {
            return None;
        }
        let flow = b.flow()?;
        let bottom = match flow.lines.last() {
            Some(line) => line.bottom,
            None => in_flow_children(b, false).last()?.bottom,
        };
        let end = bottom - flow.shift;
        let edge = b.bottom_edge();
        Some(CellContent {
            end,
            blank: (b.border_rect.height - edge - end).max(0.0),
            edge,
        })
    }

    /// True if the content fits in `room`, but not with the bottom edge: the
    /// edge does not leave the content, so the row goes to the next column.
    /// The columns grow by the empty height then (both measured in Chromium
    /// 148).
    fn is_apart(&self, room: f32) -> bool {
        self.end <= room + EPSILON && self.end + self.edge > room + EPSILON
    }
}

/// How much longer the first part of `b` that does not fit in `room` px
/// would need the column to be.
pub(super) fn excess(b: &BoxFragment, room: f32, steps: &Cell<usize>) -> f32 {
    let over = b.border_rect.height - room;
    let steps_left = super::charge(steps, 1 + b.children.len());
    if over <= EPSILON || is_solid(b) || avoids_breaks(b) || !steps_left {
        return over;
    }
    if let Some(cell) = CellContent::of(b).filter(|cell| cell.is_apart(room)) {
        return if cell.blank > 0.0 {
            cell.blank
        } else {
            cell.end + cell.edge - room
        };
    }
    let shift = b.flow().map_or(0.0, |f| f.shift);
    if let Some(flow) = b.flow().filter(|f| !f.lines.is_empty()) {
        let bottoms = flow.lines.iter().map(|l| l.bottom - shift);
        let bottom = bottoms.into_iter().find(|bottom| *bottom > room + EPSILON);
        return bottom.map_or(over, |bottom| bottom - room);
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
