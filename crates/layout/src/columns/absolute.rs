//! Absolutely positioned boxes whose containing block is in several
//! columns. The position is that in the whole containing block, as if its
//! pieces were below each other; the box goes on in the next piece where it
//! crosses the end of one (measured in Chrome 159). What is below the end of
//! the containing block stays in the column of its last piece.

use std::collections::HashMap;
use std::sync::Arc;

use crate::LayoutContext;
use crate::fragment::{BoxFragment, Fragment};
use crate::geom::{Point, Rect};

use super::facts::FactMap;
use super::flow::{Slice, SlicePiece};
use super::slice::{Columns, Pos, Slicer, Tail};
use super::{ColumnContext, EPSILON};

/// Lays out a box with `layout` and puts it in the pieces of its containing
/// block: `slice` is the piece of the containing block that the coordinates
/// refer to, `cb` the padding box of the whole containing block. Each
/// result has the index of its piece of the containing block.
pub(crate) fn place_absolute(
    ctx: &mut LayoutContext<'_>,
    slice: &Slice,
    cb: Rect,
    layout: impl FnOnce(&mut LayoutContext<'_>) -> BoxFragment,
) -> Vec<(usize, BoxFragment)> {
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
    let row = cb.y - slice.border.0 + slice.before;
    let top = fragment.border_rect.y - row;
    let ends_above = |p: &&SlicePiece| p.offset + p.height <= top + EPSILON;
    let last = slice.pieces.len().saturating_sub(1);
    let first = slice.pieces.iter().take_while(ends_above).count().min(last);
    let Some(own) = slice.pieces.get(slice.index) else {
        return vec![(slice.index, fragment)];
    };
    // From a place in the row of pieces to one in a piece.
    let shift = |index: usize| {
        slice.pieces.get(index).map_or(Point::default(), |p| {
            Point::new(
                p.origin.x - own.origin.x,
                p.origin.y - own.origin.y - (p.offset - own.offset),
            )
        })
    };
    let bottom = |index: usize| slice.pieces.get(index).map_or(0.0, |p| p.offset + p.height);
    let columns = Columns {
        first: (first..last)
            .map(|i| {
                bottom(i)
                    - if i == first {
                        top
                    } else {
                        bottom(i) - height(slice, i)
                    }
            })
            .collect(),
        rest: f32::INFINITY,
        limit: last - first + 1,
    };
    let origin = |column: usize| {
        let y = if column == 0 {
            fragment.border_rect.y
        } else {
            row + bottom(first + column) - height(slice, first + column)
        };
        shift(first + column) + Point::new(fragment.border_rect.x, y)
    };
    if fragment.border_rect.height <= columns.height(0) + EPSILON {
        let to = shift(first);
        fragment.border_rect.x += to.x;
        fragment.border_rect.y += to.y;
        return vec![(first, fragment)];
    }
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
                    Some((first + piece.column, b))
                }
                Fragment::Text(_) => None,
            }
        })
        .collect();
    ctx.column_budget.fragments = left;
    pieces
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
    /// The fragment, relative to the padding edge on the left and the border
    /// edge at the top of the target.
    fragment: BoxFragment,
}

/// The moved fragments by the list of pieces (its address; the fragments
/// hold the list) and the index in it.
type MovedByPiece = HashMap<(*const SlicePiece, usize), Vec<Moved>>;

impl Moved {
    /// `fragment` in the piece `index` of the containing block; `slice` and
    /// `cb` as in [`place_absolute`].
    pub(crate) fn new(slice: &Slice, cb: Rect, index: usize, mut fragment: BoxFragment) -> Moved {
        let own = slice.pieces.get(slice.index);
        let target = slice.pieces.get(index);
        if let (Some(own), Some(target)) = (own, target) {
            let top = cb.y - slice.border.0 + slice.offset();
            fragment.border_rect.x -= cb.x + target.origin.x - own.origin.x;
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
            let left = b.border.left;
            let put = |mut m: Moved| {
                m.fragment.border_rect.x += left;
                Fragment::Box(m.fragment)
            };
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

/// The height of a piece.
fn height(slice: &Slice, index: usize) -> f32 {
    slice.pieces.get(index).map_or(0.0, |p| p.height)
}
