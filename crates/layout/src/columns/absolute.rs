//! Absolutely positioned boxes whose containing block is in several
//! columns. The position is that in the whole containing block, as if its
//! pieces were below each other; the box goes on in the next piece where it
//! crosses the end of one. It also goes on above and below the pieces, in the
//! columns around them ([`super::flow::Around`]; all measured in Chromium 148).
//!
//! The boxes count for the height of balanced columns, so layout measures them
//! before the cuts (`positioned::measure_in_columns`).

use std::collections::HashMap;
use std::sync::Arc;

use crate::LayoutContext;
use crate::fragment::{BoxFragment, Fragment};
use crate::geom::{Point, Rect};

use super::facts::FactMap;
use super::flow::{Slice, SlicePiece};
use super::slice::{Columns, Pos, Slicer, Tail};
use super::{ColumnContext, EPSILON};

/// A containing block in several columns.
#[derive(Clone, Copy)]
pub(crate) struct CutBlock<'s> {
    /// The piece that the coordinates refer to: the one with the placeholder.
    /// For a positioned inline box, that of the block container around it.
    slice: &'s Slice,
    /// The place of the containing block in the border box of the whole box.
    inset: Point,
}

impl<'s> CutBlock<'s> {
    /// `rect` is the containing block, relative to the border box of the piece
    /// `slice`. `None` if the box is in one column.
    pub(crate) fn of(rect: Rect, slice: Option<&'s Slice>) -> Option<Self> {
        let slice = slice?;
        let inset = rect.origin() + Point::new(0.0, slice.offset());
        Some(CutBlock { slice, inset })
    }

    /// True if `index` is the piece of the coordinates of this block.
    pub(crate) fn is_here(self, index: usize) -> bool {
        self.slice.index == index
    }
}

/// Lays out a box with `layout` and puts it in the pieces of its containing
/// block `cut`, whose padding box is `cb`, as if the pieces were below each
/// other. Each result has the index of its piece of the containing block.
pub(crate) fn place_absolute(
    ctx: &mut LayoutContext<'_>,
    cut: CutBlock<'_>,
    cb: Rect,
    layout: impl FnOnce(&mut LayoutContext<'_>) -> BoxFragment,
) -> Vec<(usize, BoxFragment)> {
    let CutBlock { slice, inset } = cut;
    // The box records its lines; no box in it can span the columns.
    let depth = ctx.columns.map_or(1, |outer| outer.depth);
    let outer = ctx.columns.replace(ColumnContext {
        width: cb.width,
        bfc_depth: usize::MAX,
        depth,
    });
    let mut fragment = layout(ctx);
    ctx.columns = outer;
    // The top of the row of pieces in the coordinates of `cb`.
    let row = cb.y - inset.y + slice.before;
    let top = fragment.border_rect.y - row;
    let places = Places::of(slice);
    let last = places.len().saturating_sub(1);
    let first = places.from(top).min(last);
    let Some(own) = slice.pieces.get(slice.index) else {
        return vec![(slice.index, fragment)];
    };
    // From a place in the row of pieces to one in a piece.
    let shift = |index: usize| {
        places.get(index).map_or(Point::default(), |p| {
            Point::new(
                p.origin.x - own.origin.x,
                p.origin.y - own.origin.y - (p.offset - own.offset),
            )
        })
    };
    let height = |index: usize| places.get(index).map_or(0.0, |p| p.height);
    let bottom = |index: usize| places.get(index).map_or(0.0, |p| p.offset + p.height);
    if first == last || top + fragment.border_rect.height <= bottom(first) + EPSILON {
        let to = shift(first);
        fragment.border_rect.x += to.x;
        fragment.border_rect.y += to.y;
        return vec![(places.piece(first), fragment)];
    }
    let columns = Columns {
        first: (first..last)
            .map(|i| {
                bottom(i)
                    - if i == first {
                        top
                    } else {
                        bottom(i) - height(i)
                    }
            })
            .collect(),
        rest: f32::INFINITY,
        limit: last - first + 1,
        unit: 0.0,
    };
    let origin = |column: usize| {
        let y = if column == 0 {
            fragment.border_rect.y
        } else {
            row + bottom(first + column) - height(first + column)
        };
        shift(first + column) + Point::new(fragment.border_rect.x, y)
    };
    let facts = FactMap::of(&fragment);
    let fragments = ctx.column_budget.fragments;
    let steps = &ctx.column_budget.steps;
    let mut slicer = Slicer::building(&columns, &facts, fragments, &origin, steps);
    let sliced = slicer.slice_box(&fragment, Pos::default(), 0.0, Tail::default());
    let left = slicer.budget;
    let pieces = sliced
        .pieces
        .into_iter()
        .filter_map(|piece| {
            let at = origin(piece.column);
            match piece.fragment {
                Fragment::Box(mut b) => {
                    b.border_rect.x = at.x;
                    b.border_rect.y = at.y + piece.y;
                    Some((places.piece(first + piece.column), b))
                }
                Fragment::Text(_) => None,
            }
        })
        .collect();
    ctx.column_budget.fragments = left;
    pieces
}

/// The places in the columns where the boxes in a containing block can be,
/// from top to bottom, one in each column.
struct Places<'s> {
    /// The columns before that of the first piece.
    before: &'s [SlicePiece],
    /// The place above the first piece in its column.
    above: Option<&'s SlicePiece>,
    /// The pieces of the containing block.
    pieces: &'s [SlicePiece],
    /// The place below the last piece in its column.
    below: Option<&'s SlicePiece>,
    /// The columns after that of the last piece.
    after: &'s [SlicePiece],
}

impl<'s> Places<'s> {
    /// The places for the containing block with the piece `slice`. The row of
    /// columns ends at a spanner in the containing block.
    fn of(slice: &'s Slice) -> Self {
        let around = slice.around.as_deref();
        let above = around.filter(|_| slice.before <= 0.0);
        let above = above.and_then(|a| a.above.split_last());
        let below = around.filter(|_| slice.after <= 0.0);
        let below = below.and_then(|a| a.below.split_first());
        Places {
            before: above.map_or(&[], |(_, before)| before),
            above: above.map(|(above, _)| above),
            pieces: &slice.pieces,
            below: below.map(|(below, _)| below),
            after: below.map_or(&[], |(_, after)| after),
        }
    }

    fn len(&self) -> usize {
        self.before.len() + self.pieces.len() + self.after.len()
    }

    fn get(&self, index: usize) -> Option<SlicePiece> {
        let Some(index) = index.checked_sub(self.before.len()) else {
            return self.before.get(index).copied();
        };
        let Some(mut place) = self.pieces.get(index).copied() else {
            return self.after.get(index - self.pieces.len()).copied();
        };
        if index == 0
            && let Some(above) = self.above
        {
            place.origin = above.origin;
            place.offset = above.offset;
            place.height += above.height;
        }
        if index + 1 == self.pieces.len()
            && let Some(below) = self.below
        {
            place.height += below.height;
        }
        Some(place)
    }

    /// The first place that ends below `top`.
    fn from(&self, top: f32) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = low.midpoint(high);
            match self.get(middle) {
                Some(p) if p.offset + p.height <= top + EPSILON => low = middle + 1,
                _ => high = middle,
            }
        }
        low
    }

    /// The piece of the containing block that is nearest to a place: it holds
    /// the fragment there.
    fn piece(&self, index: usize) -> usize {
        let last = self.pieces.len().saturating_sub(1);
        index.saturating_sub(self.before.len()).min(last)
    }
}

/// A piece of an absolutely positioned box that is not in the column of its
/// placeholder: it goes into the piece of its containing block there, so
/// that paint draws it above that piece.
#[derive(Debug)]
pub(crate) struct Moved {
    /// The pieces of the containing block, and the index of the target.
    pieces: Arc<[SlicePiece]>,
    index: usize,
    /// True if the placeholder is in an earlier piece.
    before: bool,
    /// The fragment, relative to the border box of the target.
    fragment: BoxFragment,
}

/// The moved fragments by the list of pieces (its address; the fragments
/// hold the list) and the index in it.
type MovedByPiece = HashMap<(*const SlicePiece, usize), Vec<Moved>>;

impl Moved {
    /// `fragment` in the piece `index` of the containing block; `cut` and
    /// `cb` as in [`place_absolute`].
    pub(crate) fn new(
        cut: CutBlock<'_>,
        cb: Rect,
        index: usize,
        mut fragment: BoxFragment,
    ) -> Moved {
        let CutBlock { slice, inset } = cut;
        let own = slice.pieces.get(slice.index);
        let target = slice.pieces.get(index);
        if let (Some(own), Some(target)) = (own, target) {
            let top = cb.y - inset.y + slice.offset();
            fragment.border_rect.x -= cb.x - inset.x + target.origin.x - own.origin.x;
            fragment.border_rect.y -= top + target.origin.y - own.origin.y;
        }
        Moved {
            pieces: Arc::clone(&slice.pieces),
            index,
            before: slice.index < index,
            fragment,
        }
    }

    /// Puts the fragments `moved` in the pieces of their containing blocks in
    /// the tree of `root`.
    pub(crate) fn insert(moved: Vec<Moved>, root: &mut BoxFragment) {
        let mut by_piece = MovedByPiece::new();
        for m in moved {
            let key = (Arc::as_ptr(&m.pieces).cast(), m.index);
            by_piece.entry(key).or_default().push(m);
        }
        if !by_piece.is_empty()
            && let Some(changed) = Moved::insert_in(&mut by_piece, root)
        {
            *root = changed;
        }
    }

    /// `b` with the fragments that go into it and its descendants; `None` if
    /// there are none. Kept fragments share their children with the tree, so
    /// only what changes is copied. The recursion depth is bounded by the
    /// depth of the box tree.
    fn insert_in(moved: &mut MovedByPiece, b: &BoxFragment) -> Option<BoxFragment> {
        let mut changed = None;
        let key = b.slice().map(|s| (Arc::as_ptr(&s.pieces).cast(), s.index));
        if let Some(found) = key.and_then(|key| moved.remove(&key)) {
            let put = |m: Moved| Fragment::Box(m.fragment);
            let (before, after): (Vec<_>, Vec<_>) = found.into_iter().partition(|m| m.before);
            let mut children: Vec<Fragment> = before.into_iter().map(put).collect();
            children.extend(b.children.iter().cloned());
            children.extend(after.into_iter().map(put));
            changed = Some(children);
        }
        // After the insertion: a moved fragment can hold pieces that others
        // go into.
        let mut i = 0;
        while !moved.is_empty()
            && let Some(child) = changed.as_ref().unwrap_or(&b.children).get(i)
        {
            if let Fragment::Box(child) = child
                && let Some(child) = Moved::insert_in(moved, child)
            {
                let children = changed.get_or_insert_with(|| Vec::clone(&b.children));
                children[i] = Fragment::Box(child);
            }
            i += 1;
        }
        let mut b = BoxFragment {
            children: Arc::new(changed?),
            ..b.clone()
        };
        if let Some(overflow) = b.scrollable_overflow {
            b.scrollable_overflow = Some(crate::scroll::with_out_of_flow(&b, overflow));
        }
        Some(b)
    }
}
