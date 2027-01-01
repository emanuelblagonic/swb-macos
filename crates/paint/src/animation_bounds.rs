//! The painted bounds of the boxes of animated elements (ADR 0044 sections 8 and 22;
//! M13 feature 3c): what the visibility test of the frame loop intersects
//! with the viewport. One walk of the fragment tree places every fragment
//! as paint does (`FragmentTree::walk_painted`: scroll offsets, transforms,
//! fixed and sticky offsets at the viewport scroll offset) and adds its
//! painted rectangle, grown by what the box paints outside it (shadows,
//! outlines, filters), to the bounds of the keys that the caller names for
//! it.
//!
//! The same walk gives the [`Pivot`] of each requested node (its border box
//! and the matrix that places it), and [`rotation_bound`] turns a pivot and
//! the painted bounds of a subtree into the bounding square of the disc
//! that the subtree stays in while it rotates about its `transform-origin`
//! (ADR 0044 section 22).

use std::collections::{HashMap, HashSet};

use swb_dom::NodeId;
use swb_layout::{FragmentRef, FragmentTree, Matrix, Point, Rect, ScrollOffsets, transform_box};
use swb_style::{ComputedStyle, DecorationThickness};

use crate::filter::css_output;

/// The rectangle that contains what a box with `style` and the border box
/// `rect` paints: its shadows, its outline and the output of its filters
/// grow it (CSS px).
pub(crate) fn visual_rect(style: &ComputedStyle, rect: Rect) -> Rect {
    let mut grow = 0.0f32;
    for s in style.box_shadow.iter().filter(|s| !s.inset) {
        grow = grow.max(s.x.abs().max(s.y.abs()) + 3.0 * s.blur.max(0.0) + s.spread.max(0.0));
    }
    for s in style.text_shadow.iter() {
        grow = grow.max(s.x.abs().max(s.y.abs()) + 3.0 * s.blur.max(0.0));
    }
    if style.outline_width > 0.0 && style.outline_style != swb_style::OutlineStyle::None {
        grow = grow.max(style.outline_width + style.outline_offset.max(0.0));
    }
    if !style.text_decoration_line.is_empty() {
        grow = grow.max(decoration_reach(style));
    }
    // A `filter` element can draw anywhere.
    let anywhere = style.filter.references().next().is_some();
    let grow = if grow.is_finite() && !anywhere {
        grow
    } else {
        1e9
    };
    let rect = Rect::new(
        rect.x - grow,
        rect.y - grow,
        rect.width + 2.0 * grow,
        rect.height + 2.0 * grow,
    );
    css_output(rect, style.filter.functions())
}

/// How far the lines of `text-decoration` can be from the text, in CSS px: the offset and the
/// thickness of a double line, or of a wave.
fn decoration_reach(style: &ComputedStyle) -> f32 {
    let size = style.font_size;
    let offset = style.rare_inherited().text_underline_offset.as_ref();
    let thickness = match &style.rare().text_decoration_thickness {
        DecorationThickness::Length(length) => length.resolve(size).abs(),
        DecorationThickness::Auto | DecorationThickness::FromFont => size / 10.0,
    };
    offset.map_or(0.0, |o| o.resolve(size).abs()) + size + 6.0 * thickness
}

/// The keys of a fragment for [`animation_bounds`]: (key, grow).
pub type Keys = Vec<(NodeId, bool)>;

/// Where a box with a transform is and how its transform places it: the
/// data for the bound of a rotation about its `transform-origin`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pivot {
    /// The box that `transform-origin` refers to (the border box, or the
    /// content box with `transform-box`) in the coordinates of its parent's
    /// content (before the box's own transform; CSS px).
    pub rect: Rect,
    /// The matrix that maps those coordinates to the document's at the
    /// viewport scroll offset: the box's transform and its ancestors'.
    pub matrix: Matrix,
}

/// The result of [`animation_bounds`].
#[derive(Debug, Default)]
pub struct AnimationBounds {
    /// The painted bounds of the keys (document coordinates).
    pub rects: HashMap<NodeId, Rect>,
    /// The [`Pivot`] of each requested node that has exactly one box
    /// fragment; a node with several (a fragmented box) has `None`.
    pub pivots: HashMap<NodeId, Option<Pivot>>,
}

/// The painted bounds (document coordinates at the viewport scroll offset
/// `scroll`, CSS px) of the keys that `keys` gives for the fragments of
/// `tree`: `keys` is called once per fragment and pushes (key, grow) pairs;
/// with `grow` the fragment counts with [`visual_rect`], else with its
/// border box (the clip of a scroll container). A key without fragments is
/// not in the result. The [`Pivot`] of each node of `pivots` that has a
/// box fragment is in the result too.
pub fn animation_bounds<S: std::hash::BuildHasher>(
    tree: &FragmentTree,
    offsets: &dyn ScrollOffsets,
    scroll: Point,
    pivots: &HashSet<NodeId, S>,
    keys: &mut dyn FnMut(FragmentRef<'_>, &mut Keys),
) -> AnimationBounds {
    let mut bounds: HashMap<NodeId, Rect> = HashMap::new();
    let mut found_pivots: HashMap<NodeId, Option<Pivot>> = HashMap::new();
    let mut found = Vec::new();
    tree.walk_painted(offsets, scroll, |fragment, rect, matrix| {
        if let FragmentRef::Box(b) = fragment
            && let Some(node) = b.node
            && b.pseudo.is_none()
            && pivots.contains(&node)
        {
            let pivot = Pivot {
                rect: transform_box(b, rect),
                matrix: *matrix,
            };
            found_pivots
                .entry(node)
                .and_modify(|p| *p = None)
                .or_insert(Some(pivot));
        }
        found.clear();
        keys(fragment, &mut found);
        if found.is_empty() {
            return;
        }
        let style = match fragment {
            FragmentRef::Box(b) => &b.style,
            FragmentRef::Text(t) => &t.style,
        };
        // Column rules that overflow are outside the box.
        let rect = match fragment {
            FragmentRef::Box(b) => b
                .column_rules()
                .iter()
                .fold(rect, |all, rule| all.union(&rule.translate(rect.origin()))),
            FragmentRef::Text(_) => rect,
        };
        let grown = matrix.map_visible(&visual_rect(style, rect));
        let plain = matrix.map_visible(&rect);
        for &(key, grow) in &found {
            let r = if grow { grown } else { plain };
            bounds
                .entry(key)
                .and_modify(|b| *b = b.union(&r))
                .or_insert(r);
        }
    });
    AnimationBounds {
        rects: bounds,
        pivots: found_pivots,
    }
}

/// The area that a box can paint in while an animation turns it about its
/// `transform-origin` (the bound of `Reach::Rotation`, ADR 0044): the
/// bounding box of the disc around the origin in document coordinates
/// that holds `subtree`, the painted bounds of the box's subtree now.
/// `origin_x` and `origin_y` are the resolved `transform-origin`, from the
/// top left of the box of `pivot`.
///
/// A rotation about a point keeps the distance of every point of the
/// subtree to that point, so the farthest corner of `subtree` (the
/// bounding box of the subtree at any angle holds the subtree, so its
/// farthest corner is at least as far as the farthest point) gives a radius
/// that holds at every angle (up to 1.41 times the true one, for a square
/// that `subtree` holds turned by 45 degrees). The matrix of the box (its
/// transform and its ancestors') must keep distances up to one scale: a
/// rotation, a uniform scale and a translation; with a skew or a
/// non-uniform scale in an ancestor a circle is an ellipse and there is no
/// bound (`None`, as for a non-finite number or a singular matrix). When
/// `subtree` holds the bounds of rotating owners below the box, they must
/// be their own bounds of this kind, not their boxes now (each turns too).
pub fn rotation_bound(subtree: &Rect, pivot: &Pivot, origin_x: f32, origin_y: f32) -> Option<Rect> {
    let center = pivot
        .matrix
        .apply(Point::new(pivot.rect.x + origin_x, pivot.rect.y + origin_y));
    let corners = [
        Point::new(subtree.x, subtree.y),
        Point::new(subtree.right(), subtree.y),
        Point::new(subtree.x, subtree.bottom()),
        Point::new(subtree.right(), subtree.bottom()),
    ];
    let radius = corners
        .iter()
        .map(|p| f64::from((p.x - center.x).hypot(p.y - center.y)))
        .fold(0.0f64, f64::max);
    // The margin is for the rounding of the matrix and of the corners.
    let radius = radius * 1.01 + 1.0;
    if !(is_similarity(&pivot.matrix)
        && radius.is_finite()
        && center.x.is_finite()
        && center.y.is_finite())
    {
        return None;
    }
    let reach = radius as f32;
    Some(Rect::new(
        center.x - reach,
        center.y - reach,
        2.0 * reach,
        2.0 * reach,
    ))
}

/// True if `matrix` is a rotation, a uniform scale and a translation: its
/// columns have the same non-zero length and are at right angles (within
/// 0.1 %).
#[allow(clippy::many_single_char_names)]
fn is_similarity(matrix: &Matrix) -> bool {
    let (a, b, c, d) = (
        f64::from(matrix.a),
        f64::from(matrix.b),
        f64::from(matrix.c),
        f64::from(matrix.d),
    );
    let (long, short) = (a * a + b * b, c * c + d * d);
    matrix.is_affine()
        && long > 1e-12
        && (long - short).abs() <= 1e-3 * long
        && (a * c + b * d).abs() <= 1e-3 * long
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_style::BoxShadow;

    /// The disc's bounding box as (center x, center y, radius).
    fn disc(r: &Rect) -> (f32, f32, f32) {
        (r.x + r.width / 2.0, r.y + r.height / 2.0, r.width / 2.0)
    }

    fn pivot(matrix: Matrix) -> Pivot {
        Pivot {
            rect: Rect::new(10.0, 20.0, 100.0, 60.0),
            matrix,
        }
    }

    #[test]
    fn the_bound_of_a_rotation_is_the_disc_through_the_farthest_corner() {
        // The subtree is the border box; the origin is its center (60, 50);
        // the corners are at 58.3 px: x 1.01 + 1.
        let subtree = Rect::new(10.0, 20.0, 100.0, 60.0);
        let b = rotation_bound(&subtree, &pivot(Matrix::IDENTITY), 50.0, 30.0).expect("a bound");
        let (cx, cy, r) = disc(&b);
        assert!((cx - 60.0).abs() < 1e-3 && (cy - 50.0).abs() < 1e-3);
        assert!((r - (58.309_52 * 1.01 + 1.0)).abs() < 1e-2, "{r}");
        // The farthest corner, not the near one: the origin at a corner.
        let (_, _, r) =
            disc(&rotation_bound(&subtree, &pivot(Matrix::IDENTITY), 0.0, 0.0).unwrap());
        assert!((r - (116.619 * 1.01 + 1.0)).abs() < 1e-2, "{r}");
        // A subtree that overflows the box counts: its far corner.
        let wide = Rect::new(10.0, 20.0, 300.0, 60.0);
        let (_, _, r) = disc(&rotation_bound(&wide, &pivot(Matrix::IDENTITY), 50.0, 30.0).unwrap());
        assert!(r > 200.0, "{r}");
    }

    #[test]
    fn the_matrix_of_the_box_moves_and_scales_the_disc() {
        let subtree = Rect::new(0.0, 0.0, 100.0, 60.0);
        // A translation of the ancestors: the center moves.
        let (cx, cy, _) = disc(
            &rotation_bound(&subtree, &pivot(Matrix::translate(500.0, 7.0)), 50.0, 30.0)
                .expect("a bound"),
        );
        assert!((cx - 560.0).abs() < 1e-3 && (cy - 57.0).abs() < 1e-3);
        // A rotation by 90 degrees and a scale by 2 (the box's own transform
        // and its ancestors'): a similarity; the radius is that of the
        // subtree in document pixels (a 100 x 60 box turned about (60, 50)).
        let m = Matrix::new(0.0, 2.0, -2.0, 0.0, 0.0, 0.0);
        let doc_subtree = m.map_rect(&subtree);
        let (cx, cy, r) =
            disc(&rotation_bound(&doc_subtree, &pivot(m), 50.0, 30.0).expect("a bound"));
        let center = m.apply(Point::new(10.0 + 50.0, 20.0 + 30.0));
        assert!((cx - center.x).abs() < 1e-3 && (cy - center.y).abs() < 1e-3);
        assert!(r > 100.0, "{r}");
    }

    #[test]
    fn no_bound_without_a_similarity() {
        let subtree = Rect::new(0.0, 0.0, 100.0, 60.0);
        for m in [
            // A non-uniform scale, a skew, a singular matrix, a non-finite one.
            Matrix::new(2.0, 0.0, 0.0, 1.0, 0.0, 0.0),
            Matrix::new(1.0, 0.0, 0.5, 1.0, 0.0, 0.0),
            Matrix::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            Matrix::new(f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0),
        ] {
            assert_eq!(
                rotation_bound(&subtree, &pivot(m), 50.0, 30.0),
                None,
                "{m:?}"
            );
        }
        let infinite = Rect::new(0.0, 0.0, f32::INFINITY, 60.0);
        assert_eq!(
            rotation_bound(&infinite, &pivot(Matrix::IDENTITY), 50.0, 30.0),
            None
        );
    }

    #[test]
    fn shadows_and_outlines_grow_the_visual_rect() {
        let mut style = (*ComputedStyle::initial()).clone();
        let rect = Rect::new(10.0, 10.0, 20.0, 20.0);
        assert_eq!(visual_rect(&style, rect), rect);
        style.outline_width = 3.0;
        style.outline_offset = 2.0;
        // `outline-style: none` draws nothing.
        assert_eq!(visual_rect(&style, rect), rect);
        style.outline_style = swb_style::OutlineStyle::Solid;
        assert_eq!(visual_rect(&style, rect), Rect::new(5.0, 5.0, 30.0, 30.0));
        style.box_shadow = std::sync::Arc::from(vec![BoxShadow {
            color: swb_style::Color::default(),
            x: 4.0,
            y: -6.0,
            blur: 2.0,
            spread: 1.0,
            inset: false,
        }]);
        // |y| 6 + 3 x blur 2 + spread 1 = 13.
        assert_eq!(visual_rect(&style, rect), Rect::new(-3.0, -3.0, 46.0, 46.0));
    }
}
