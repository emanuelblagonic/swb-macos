//! The pieces of a cut box, one for each column (CSS Fragmentation 3 §5.4,
//! <https://www.w3.org/TR/css-break-3/#break-decoration>): their places and heights, and
//! their fragments.

use std::sync::Arc;

use crate::fragment::{BoxFragment, Fragment, hold_placeholders};
use crate::geom::{Point, Rect};
use crate::positioned::is_absolute_containing_block;

use super::EPSILON;
use super::facts::{ChildKind, Items};
use super::flow::{Around, Fragmentation, Slice, SlicePiece};
use super::slice::{Content, Piece, Pos, Slicer, is_row_group};

impl Slicer<'_> {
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

    /// The places of the pieces of `b` from `start` to `end` ([`Sliced::cut`] is `cut`),
    /// one per column in `by_column`: their tops in the columns, the places, and the height
    /// of all. `tall_content` is [`Content::tall`].
    fn piece_places(
        &self,
        b: &BoxFragment,
        (start, end, cut): (Pos, Pos, Option<Pos>),
        tall_content: &[(usize, f32)],
        by_column: &[Vec<(usize, Piece)>],
    ) -> (Vec<f32>, Arc<[SlicePiece]>, f32) {
        let count = by_column.len();
        // The end of what is not cut in each column.
        let mut tall = vec![0.0_f32; count];
        if let Some(first) = tall.first_mut() {
            *first = start.y + b.top_edge();
            if Items::of(b) == Items::Grid {
                *first = first.min(self.columns.height(start.column));
            }
        }
        for (column, y) in tall_content {
            if let Some(tall) = tall.get_mut(column.saturating_sub(start.column)) {
                *tall = tall.max(*y);
            }
        }
        let rows_end = self.rows_ends(b, start.column, by_column);
        let extent = |(column, tall): (usize, f32)| {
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
                self.columns.height(column).max(tall)
            };
            (top, (bottom - top).max(0.0))
        };
        let first = (self.origin)(start.column) + Point::new(0.0, start.y);
        let mut offset = 0.0;
        let mut tops = Vec::with_capacity(count);
        let places: Arc<[SlicePiece]> = (start.column..)
            .zip(tall)
            .map(|(column, tall)| {
                let (y, height) = extent((column, tall));
                tops.push(y);
                let place = SlicePiece {
                    origin: (self.origin)(column) + Point::new(0.0, y) - first,
                    offset,
                    height,
                };
                offset += height;
                place
            })
            .collect();
        (tops, places, offset)
    }

    /// The fragments of the box `b` from `start` to `end` with its content.
    pub(super) fn pieces(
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
        let (tops, places, offset) =
            self.piece_places(b, (start, end, cut), &content.tall, &by_column);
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
        let extents = tops.into_iter().zip(places.iter().map(|p| p.height));
        for ((column, mut children), (y, height)) in (start.column..).zip(by_column).zip(extents) {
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
        placeholders: hold_placeholders(&children),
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
