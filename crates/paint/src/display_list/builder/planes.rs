//! The planes of a 3D rendering context (CSS Transforms 2 §4.1,
//! <https://drafts.csswg.org/css-transforms-2/#3d-rendering-contexts>): a
//! box that is a plane paints into its own item list (a [`Plane`]), the
//! planes of the boxes in one 3D space are sorted by depth and appended
//! where the root of the context paints (ADR 0077 section 11).

use swb_layout::{Ancestry, BoxFragment, Rect};

use super::{Builder, Deferred, ItemRope};

/// What a box paints in its own plane of a 3D rendering context (CSS
/// Transforms 2 §4.1,
/// <https://drafts.csswg.org/css-transforms-2/#3d-rendering-contexts>).
pub(super) struct Plane {
    /// How near the plane is ([`Ancestry::depth`]).
    pub(super) depth: f64,
    /// The items with the transform group of the plane, in the coordinates
    /// around the context.
    pub(super) items: ItemRope,
}

/// Sorts the planes of a 3D rendering context for painting: the farthest
/// first, planes at one depth in paint order (a stable sort; measured in
/// Chromium 148). Whole planes, by their centres: planes that cross are
/// not split, a departure (the specification splits them).
fn sort_planes(planes: &mut [Plane]) {
    // Rounding errors do not decide between planes at one place.
    planes.sort_by_cached_key(|p| (p.depth * 1024.0).round() as i64);
}

impl Builder<'_> {
    /// Takes the planes of the boxes in the 3D space of the open stacking
    /// context: those with a negative `z-index`, and the others, in paint
    /// order.
    pub(super) fn take_planes(&mut self) -> (Vec<Plane>, Vec<Plane>) {
        let mut boxes: Vec<Deferred> = self.contexts.last_mut().map_or_else(Vec::new, |c| {
            c.extract_if(.., |d| !d.planes.is_empty()).collect()
        });
        boxes.sort_by_key(|d| (d.z, d.order));
        let split = boxes.partition_point(|d| d.z < 0);
        let front = boxes.split_off(split);
        let planes = |v: Vec<Deferred>| v.into_iter().flat_map(|d| d.planes).collect();
        (planes(boxes), planes(front))
    }

    /// Ends a box of a 3D rendering context ([`Builder::box_contents`]):
    /// its items since `start` become its plane, between the planes of the
    /// boxes in its space (`planes`: behind it and before it). A plane
    /// keeps them for its stacking context; the root of the context paints
    /// them by depth.
    pub(super) fn finish_planes(
        &mut self,
        b: &BoxFragment,
        rect: Rect,
        ancestry: &Ancestry,
        start: usize,
        (behind, before): (Vec<Plane>, Vec<Plane>),
    ) {
        let items = self.list.split_off(start);
        let mut planes = behind;
        if !ancestry.is_turned_away(b, rect) {
            planes.push(Plane {
                depth: ancestry.depth(b, rect),
                items,
            });
        }
        planes.extend(before);
        if ancestry.is_plane(b) {
            self.planes = planes;
            return;
        }
        sort_planes(&mut planes);
        for p in planes {
            self.list.append(p.items);
        }
    }
}
