//! The rows of items for the slicer (ADR 0079): the children of a flex or
//! grid container or of a table row that start together, where each goes
//! when the row meets the end of a column, and how the row grows. What the
//! specification leaves open is measured in Chromium 148.

use std::collections::HashMap;
use std::sync::Arc;

use crate::block::margin_or_zero;
use crate::fragment::{BoxContent, BoxFragment, Fragment};

use super::EPSILON;
use super::facts::{ChildKind, Items, has_items, is_solid, relative_shift, strip_top};
use super::need::Need;
use super::slice::{Content, Piece, Pos, Slicer, Tail};

/// An in-flow child: its index, and its top and bottom in the strip.
#[derive(Clone, Copy, Debug)]
pub(super) struct Child<'b> {
    pub(super) index: usize,
    pub(super) fragment: &'b BoxFragment,
    pub(super) top: f32,
    pub(super) bottom: f32,
    /// The top and bottom margins of a flex or grid item. Other margins are
    /// between the boxes.
    pub(super) margins: (f32, f32),
}

impl Child<'_> {
    /// The top margin edge.
    pub(super) fn high(&self) -> f32 {
        self.top - self.margins.0
    }

    /// The bottom margin edge.
    pub(super) fn low(&self) -> f32 {
        self.bottom + self.margins.1
    }
}

/// The children of a box that start together: one block, or the boxes next to
/// each other in a flex or grid container or a table row.
pub(super) struct Row<'r, 'b> {
    pub(super) children: &'r [Child<'b>],
    /// The top of the row in the box: of flex and grid items, the highest
    /// margin edge.
    pub(super) top: f32,
    pub(super) items: Items,
    /// The height of the top border and padding of the box.
    pub(super) edge: f32,
}

impl<'r, 'b> Row<'r, 'b> {
    pub(super) fn of(b: &BoxFragment, items: Items, children: &'r [Child<'b>]) -> Self {
        Row {
            children,
            top: children.first().map_or(0.0, Child::high),
            items,
            edge: b.top_edge(),
        }
    }

    /// True if the first row, whose first item is at `first`, moves to the
    /// next column without the top edge of its container (measured in
    /// Chromium 148). Else both move.
    pub(super) fn leaves(&self, first: f32) -> bool {
        match self.items {
            Items::None | Items::Line => false,
            Items::Column => first > EPSILON,
            Items::Grid => self.edge > 0.0,
        }
    }

    /// The bottom margin of a flex item, if it is positive.
    pub(super) fn margin_below(&self, child: &Child<'_>) -> f32 {
        match self.items {
            Items::Line | Items::Column => child.margins.1.max(0.0),
            Items::None | Items::Grid => 0.0,
        }
    }

    /// The height `need` of the first part of `child`, with its bottom margin
    /// if it is a flex item that is not cut: its margin box stays in one
    /// column (measured in Chromium 148).
    pub(super) fn with_margin(&self, child: &Child<'_>, need: f32) -> f32 {
        if need + EPSILON >= child.bottom - child.top {
            need + self.margin_below(child)
        } else {
            need
        }
    }

    /// True for an item below the top of its flex line. The line does not
    /// move for it (measured in Chromium 148).
    pub(super) fn is_lower(&self, child: &Child<'_>) -> bool {
        self.items == Items::Line && child.top > self.top + EPSILON
    }
}

/// The in-flow children of `b`, from top to bottom.
pub(super) fn in_flow_children(b: &BoxFragment, sort: bool) -> Vec<Child<'_>> {
    let items = has_items(b);
    let width = b.content_rect().width;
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
                    margins: if items {
                        let of = |margin| margin_or_zero(margin, width);
                        (of(&child.style.margin_top), of(&child.style.margin_bottom))
                    } else {
                        (0.0, 0.0)
                    },
                })
            }
            _ => None,
        })
        .collect();
    if sort {
        children.sort_by(|a, b| a.high().total_cmp(&b.high()));
    }
    children
}

/// True for a flex or grid container that is higher than its items: a stretched
/// item, or one with `min-height`. The space below its items is cut, not lost
/// as a margin is.
pub(super) fn has_blank_end(b: &BoxFragment) -> bool {
    if !has_items(b) {
        return false;
    }
    let bottom = b.border_rect.height - b.border.bottom - b.padding.bottom;
    let items = in_flow_children(b, false);
    let lowest = items.iter().map(Child::low).reduce(f32::max);
    lowest.is_some_and(|lowest| lowest + EPSILON < bottom)
}

/// The end of the group of children from `first` on: in a flex or grid
/// container or a table row, the boxes next to each other; else one box.
pub(super) fn group_end(flow: &[Child<'_>], first: usize, parallel: bool) -> usize {
    let Some(start) = flow.get(first).filter(|_| parallel) else {
        return first + 1;
    };
    let mut bottom = start.low();
    let mut end = first + 1;
    while let Some(child) = flow.get(end)
        && (child.high() + EPSILON < bottom || child.high() <= start.high() + EPSILON)
    {
        bottom = bottom.min(child.low());
        end += 1;
    }
    end
}

/// True for a table cell that spans rows below its row `row`: it does not
/// make the row higher.
pub(super) fn spans_rows(row: &BoxFragment, child: &Child<'_>) -> bool {
    row.content == BoxContent::TablePart && child.bottom > row.border_rect.height + EPSILON
}

impl Slicer<'_> {
    /// The place of the child `child` of `row`, which starts at `at`. An item
    /// below the top of a flex line breaks for itself.
    pub(super) fn place_item(&mut self, row: &Row<'_, '_>, child: &Child<'_>, at: Pos) -> Pos {
        let own = Pos {
            y: at.y + child.top - row.top,
            ..at
        };
        if row.items == Items::None {
            return own;
        }
        let own = if own.y > self.columns.height(at.column) {
            self.advance(at, child.top - row.top)
        } else {
            own
        };
        let room = self.room(own);
        let height = child.bottom - child.top;
        if row.is_lower(child) && height > room + EPSILON {
            let need = self.need(child.fragment, Tail::default(), Need::PreferredBreak, room);
            if need > room + EPSILON {
                self.shorten(need - room);
                return self.next_column(own);
            }
        }
        own
    }

    /// The end of the row `row`, which starts at `at`, for its child `child`,
    /// which ends at `end` (measured in Chromium 148): a grid row has the
    /// height of the strip and grows with the border boxes, a flex line
    /// follows the margin boxes.
    pub(super) fn row_end(&self, row: &Row<'_, '_>, child: &Child<'_>, at: Pos, end: Pos) -> Pos {
        match row.items {
            Items::None => end,
            Items::Grid if end.y <= self.columns.height(end.column) + EPSILON => {
                let natural = self.advance(at, child.low() - row.top);
                let grew = end > self.advance(at, child.bottom - row.top + EPSILON);
                if grew && end > natural { end } else { natural }
            }
            _ => Pos {
                y: end.y + child.margins.1,
                ..end
            },
        }
    }

    /// Makes the boxes of a row that end at its bottom as long as the
    /// longest one.
    pub(super) fn stretch(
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
            if child.low() + EPSILON < lowest || exact || is_solid(child.fragment) {
                continue;
            }
            if let Some(&(place, _)) = lasts.get(&child.index) {
                let shift = relative_shift(b, child.fragment);
                self.lengthen(child, shift, end, place, content);
            }
        }
    }

    /// Makes `content.pieces[place]`, the last piece of `child`, reach the end `end` of
    /// its row, with more pieces in the columns after it if the row ends there. `shift` is
    /// the relative offset of the child.
    fn lengthen(
        &mut self,
        child: &Child<'_>,
        shift: f32,
        end: Pos,
        place: usize,
        content: &mut Content,
    ) {
        let Some((_, last)) = content.pieces.get_mut(place) else {
            return;
        };
        let column = last.column;
        let Fragment::Box(fragment) = &mut last.fragment else {
            return;
        };
        // Its bottom margin is above the end of the row.
        let mut end = Pos {
            y: end.y - child.margins.1,
            ..end
        };
        if child.margins.1 > 0.0 && end.y <= EPSILON && end.column > column {
            end.column -= 1;
            end.y += self.columns.height(end.column);
        } else if child.margins.1 < 0.0 {
            end.y = end.y.min(self.columns.height(end.column));
        }
        let bottom = |c: usize| {
            if c == end.column {
                end.y
            } else {
                self.columns.height(c)
            }
        };
        if column > end.column {
            return;
        }
        let height = bottom(column) - (last.y - shift);
        if height <= fragment.border_rect.height + EPSILON && column == end.column {
            return;
        }
        fragment.border_rect.height = height.max(fragment.border_rect.height);
        if column == end.column {
            return;
        }
        let extra = end.column - column;
        if extra >= self.budget {
            self.budget = 0;
            return;
        }
        self.budget -= extra;
        // The bottom edge goes to the last column.
        let model = fragment.clone();
        fragment.border.bottom = 0.0;
        fragment.padding.bottom = 0.0;
        for c in column + 1..=end.column {
            let mut fragment = model.clone();
            fragment.children = Arc::default();
            fragment.placeholders = false;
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
